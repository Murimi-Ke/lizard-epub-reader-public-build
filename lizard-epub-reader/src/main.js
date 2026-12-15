import "./fonts.js"; // all bundled typefaces (offline)
import { createSwipeEngine } from "./swipe-engine.js";
import { renderIcons, iconHTML } from "./icons.js";
import { enhanceSelect, isAnySelectMenuOpen } from "./select-menu.js";

// Lite effects: on low-end hardware (or when the OS asks for less transparency) use a
// plain dim instead of blur. Decided once at startup, so there's no per-frame cost.
{
  const lowEnd = (navigator.hardwareConcurrency || 4) <= 2 || (navigator.deviceMemory || 4) <= 2;
  const lessTransparency = window.matchMedia?.("(prefers-reduced-transparency: reduce)").matches;
  if (lowEnd || lessTransparency) document.documentElement.classList.add("lite-effects");
}
import { LEAF_SIMPLE, LEAF_FULL } from "./brand.js";
import { createLeafLoader, setButtonBusy, uniqueLeaf, withMinDuration, LOADER_MIN_MS } from "./loader.js";
import { applyTheme, getActiveTheme } from "./theme-engine.js";
import { initThemeUI, isWizardOpen } from "./theme-ui.js";
import { openDialog, closeDialog } from "./dialog.js";
import { initHelp, openHelp } from "./help.js";
import { initReview, openReview, renderStars, createTagEditor } from "./review.js";

// Apply the saved theme as early as possible to avoid a flash of the default colors
applyTheme(getActiveTheme());

// Tauri APIs come in as modules (withGlobalTauri is off), so book content can't reach them
// through a global object.
import { open, save } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import DOMPurify from "dompurify";

// Settings carried in Lizard backups (config.json). Device-specific state (the one-time
// file-access consent, cached counts) is deliberately left out.
const BACKUP_VERSION = 2;
const BACKUP_PREF_KEYS = [
  "reader-theme", "reader-custom-themes",
  "reader-font-size", "reader-font-family", "reader-line-spacing", "reader-text-align",
  "reader-margin", "reader-margin-vertical", "reader-page-view",
  "reader-tap-to-turn", "reader-volume-keys", "reader-volume-swap",
  "library-collapsed-sections", "dict-use-pack",
];

// Book chapters are untrusted HTML (any EPUB from the internet). Strip everything that can
// run code or navigate away; keep text, images (data: URIs), tables, SVG and the book's own
// <style> blocks (already scoped to #epub-content by the Rust side).
function sanitizeChapter(html) {
  return DOMPurify.sanitize(html, {
    FORCE_BODY: true,                 // keep leading <style> blocks
    ADD_TAGS: ["style"],
    FORBID_TAGS: ["script", "iframe", "frame", "frameset", "object", "embed", "form", "input",
                  "button", "textarea", "select", "base", "meta", "link", "audio", "video"],
    FORBID_ATTR: ["srcset", "formaction", "action", "ping"],
    ALLOW_UNKNOWN_PROTOCOLS: false,
  });
}

document.addEventListener("DOMContentLoaded", () => {
  // ---------- ELEMENT REFERENCES ----------
  const $ = (id) => document.getElementById(id);

  renderIcons();
  initThemeUI();

  // Brand leaf in the toolbar and on the empty reader
  document.querySelectorAll(".brand-leaf").forEach((el) => { el.innerHTML = uniqueLeaf(LEAF_SIMPLE); });
  $("leaf-backdrop").innerHTML = uniqueLeaf(LEAF_FULL);

  const readerContainer = $("reader-container");
  const readerArea = $("reader-area");
  const pageSlider = $("page-slider");
  const pageCounter = $("page-counter");
  const openBtn = $("open-book-btn");
  const chapterTitleBtn = $("chapter-title");
  const chapterTitleText = chapterTitleBtn.querySelector(".chapter-title-text");

  const libraryView = $("library-view");
  const libraryGrid = $("library-grid");
  const librarySearchInput = $("library-search-input");
  const libraryToggleBtn = $("library-toggle-btn");

  const menuToggleBtn = $("menu-toggle-btn");
  const settingsToggleBtn = $("settings-toggle-btn");
  const litToggleBtn = $("literature-toggle-btn");
  const unifiedSidebar = $("unified-sidebar");
  const settingsSidebar = $("settings-sidebar");
  const litSidebar = $("literature-sidebar");
  const searchSidebar = $("search-sidebar");
  const layoutSidebar = $("layout-sidebar");
  const layoutToggleBtn = $("layout-toggle-btn");
  const notesToggleBtn = $("notes-toggle-btn");
  const bookmarkToggleBtn = $("bookmark-toggle-btn");
  const searchToggleBtn = $("search-toggle-btn");
  const sidebars = [unifiedSidebar, litSidebar, settingsSidebar, searchSidebar, layoutSidebar];

  const tocList = $("toc-list");
  const bookmarksList = $("bookmarks-list");
  const highlightsList = $("highlights-list");
  const journalList = $("journal-list");
  const addBookmarkBtn = $("add-bookmark-btn");
  const addJournalBtn = $("add-journal-btn");

  const dictPopup = $("dictionary-popup");
  const dictWord = $("dict-word");
  const dictPhonetic = $("dict-phonetic");
  const dictMeaning = $("dict-meaning");

  // ---------- STATE ----------
  let swipeEngine = null;
  let currentSessionId = null;

  // Page turns are counted locally and written in batches instead of one DB write per page
  let pendingTurns = 0;
  const TURN_FLUSH_COUNT = 10;
  async function flushPageTurns() {
    if (!currentSessionId || pendingTurns === 0) return;
    const count = pendingTurns;
    pendingTurns = 0;
    try {
      await invoke("record_page_turns", { sessionId: currentSessionId, count });
    } catch (err) {
      pendingTurns += count; // keep them for the next flush
      console.error("Failed to record page turns:", err);
    }
  }
  function countPageTurn() {
    bookTurned = true; // first page turn: the book counts as started
    scheduleProgress();
    if (!currentSessionId) return;
    if (++pendingTurns >= TURN_FLUSH_COUNT) flushPageTurns();
  }
  setInterval(flushPageTurns, 20000);
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") flushPageTurns();
  });
  window.addEventListener("beforeunload", () => { flushPageTurns(); });
  let currentInternalPage = 0;
  let totalInternalPages = 1;
  let allLibraryBooks = [];

  // ---------- HELPERS ----------
  function sanitizeError(error) {
    if (typeof error === "string") return error;
    if (error && error.message) return error.message;
    if (error && error.toString) return error.toString();
    return "Unknown error occurred";
  }

  // Popups fade out briefly before hiding; showing again cancels a pending hide.
  // (The fade-in is a CSS animation that runs whenever the popup is shown.)
  function showPopup(el) {
    clearTimeout(el._hideTimer);
    el.classList.remove("is-closing");
    el.style.display = "flex";
  }
  function hidePopup(el) {
    if (el.style.display === "none" || el.classList.contains("is-closing")) return;
    el.classList.add("is-closing");
    el._hideTimer = setTimeout(() => {
      el.style.display = "none";
      el.classList.remove("is-closing");
    }, 140);
  }

  function escapeHtml(value) {
    return String(value ?? "").replace(/[&<>"']/g, (c) => ({
      "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;",
    }[c]));
  }

  // ---------- SIDEBARS (overlay the page) ----------
  // One place derives everything from which sidebar is open: toolbar aria-expanded,
  // the click-away scrim, the blur (Contents & Notes only), and inert on the page.
  // Other code may hide sidebars directly via classList; a MutationObserver calls this.
  const sidebarScrim = $("sidebar-scrim");
  let sidebarOpener = null; // toolbar button to return focus to on Escape / click-away

  function syncSidebarToggles() {
    document.querySelectorAll("button[aria-controls]").forEach((btn) => {
      const panel = document.getElementById(btn.getAttribute("aria-controls"));
      if (sidebars.includes(panel)) {
        let open = !panel.classList.contains("sidebar-hidden");
        // Contents and Notes share one panel: each is "expanded" only on its own tab
        if (open && btn.dataset.tab) open = $(btn.dataset.tab)?.getAttribute("aria-selected") === "true";
        btn.setAttribute("aria-expanded", String(open));
      }
    });

    const open = sidebars.find((s) => !s.classList.contains("sidebar-hidden"));
    document.body.classList.toggle("sidebar-open", !!open);
    // Blur only behind Contents & Notes; Text/Settings keep the live preview visible.
    // When closing, the blur stays until the scrim has faded out (see transitionend below).
    if (open === unifiedSidebar) document.body.classList.add("sidebar-blur");
    else if (open) document.body.classList.remove("sidebar-blur");

    // The blurred page shouldn't be clickable or reachable with Tab
    const pageInert = open === unifiedSidebar;
    libraryView.inert = pageInert;
    readerContainer.inert = pageInert;
  }

  sidebarScrim.addEventListener("transitionend", (e) => {
    if (e.propertyName === "opacity" && !document.body.classList.contains("sidebar-open")) {
      document.body.classList.remove("sidebar-blur");
    }
  });

  // will-change only while a sidebar is actually moving
  sidebars.forEach((s) =>
    s.addEventListener("transitionend", (e) => {
      if (e.propertyName === "transform") s.classList.remove("is-animating");
    })
  );

  function toggleSidebar(target, opener = null) {
    const willOpen = target.classList.contains("sidebar-hidden");
    sidebars.forEach((s) => {
      if (!s.classList.contains("sidebar-hidden") || s === target) s.classList.add("is-animating");
      s.classList.add("sidebar-hidden");
    });
    if (willOpen) {
      target.classList.remove("sidebar-hidden");
      sidebarOpener = opener;
      // Move focus into the panel so keyboard users land where they expect
      const first = target.querySelector('button:not([disabled]), select, input, [tabindex="0"]');
      requestAnimationFrame(() => first?.focus({ preventScroll: true }));
    }
    syncSidebarToggles();
  }

  function closeAllSidebars({ restoreFocus = false } = {}) {
    sidebars.forEach((s) => {
      if (!s.classList.contains("sidebar-hidden")) s.classList.add("is-animating");
      s.classList.add("sidebar-hidden");
    });
    syncSidebarToggles();
    if (restoreFocus && sidebarOpener && document.contains(sidebarOpener)) sidebarOpener.focus();
    sidebarOpener = null;
  }

  sidebarScrim.addEventListener("click", () => closeAllSidebars({ restoreFocus: true }));

  // Escape closes an open sidebar from anywhere (library included). Open dialogs and the
  // dictionary popup handle Escape first in their own capture listeners.
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || !document.body.classList.contains("sidebar-open")) return;
    if (isAnySelectMenuOpen()) return; // the open dropdown closes first
    e.preventDefault();
    e.stopImmediatePropagation();
    closeAllSidebars({ restoreFocus: true });
  }, true);
  // Other code also hides sidebars directly via classList; keep the buttons honest
  sidebars.forEach((s) =>
    new MutationObserver(syncSidebarToggles).observe(s, { attributes: true, attributeFilter: ["class"] })
  );

  function showLibrary() {
    flushProgress();
    closePdf();
    libraryView.style.display = "flex";
    readerContainer.style.display = "none";
    document.body.classList.remove("is-reading");
  }

  function showReader() {
    hideBookDetails();
    libraryView.style.display = "none";
    readerContainer.style.display = "flex";
    document.body.classList.add("is-reading");
  }

  // ---------- PHONE "MORE" MENU ----------
  // On phones (CSS hides the toolbar tools while reading) the tools live in this menu.
  // Items just click the real toolbar buttons, so all their behaviour is shared.
  const moreBtn = $("more-toggle-btn");
  const moreMenu = $("more-menu");
  const moreItems = [...moreMenu.querySelectorAll(".more-item")];

  function setMoreOpen(open, { restoreFocus = false } = {}) {
    if (open === !moreMenu.hidden) return;
    moreMenu.hidden = !open;
    moreBtn.setAttribute("aria-expanded", String(open));
    if (open) moreItems[0]?.focus();
    else if (restoreFocus) moreBtn.focus();
  }

  moreBtn.addEventListener("click", (e) => {
    e.stopPropagation();
    setMoreOpen(moreMenu.hidden);
  });
  moreItems.forEach((item) =>
    item.addEventListener("click", (e) => {
      e.stopPropagation();
      setMoreOpen(false);
      $(item.dataset.target)?.click();
    })
  );
  moreMenu.addEventListener("keydown", (e) => {
    const i = moreItems.indexOf(document.activeElement);
    const go = (n) => { e.preventDefault(); moreItems[(n + moreItems.length) % moreItems.length].focus(); };
    if (e.key === "ArrowDown") go(i + 1);
    else if (e.key === "ArrowUp") go(i - 1);
    else if (e.key === "Home") go(0);
    else if (e.key === "End") go(moreItems.length - 1);
    else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      setMoreOpen(false, { restoreFocus: true });
    } else if (e.key === "Tab") setMoreOpen(false);
  });
  document.addEventListener("pointerdown", (e) => {
    if (!moreMenu.hidden && !e.target.closest(".more-wrap")) setMoreOpen(false);
  }, true);

  // Android back gesture (MainActivity calls this first, everywhere): close an open dialog,
  // popup, panel or the ⋯ menu; otherwise leave a book for the library. Returns whether it
  // handled the gesture; false (library, nothing open) lets Android leave the app.
  window.lizardBack = () => {
    try {
      return handleBack();
    } catch (err) {
      // Never let an error turn "back" into "leave the app" while something is open
      console.error("Back:", err);
      if (document.body.classList.contains("is-reading")) { try { showLibrary(); } catch {} return true; }
      return false;
    }
  };
  function handleBack() {
    // A dialog, the definition card or the selection bar: let its own Escape handling close it
    const popupOpen = document.querySelector(".modal-overlay.is-open") ||
      [...document.querySelectorAll(".anchored-popup")].some((p) => p.style.display === "flex");
    if (popupOpen) {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      return true;
    }
    if (document.body.classList.contains("sidebar-open") || !moreMenu.hidden) {
      closeAllSidebars({ restoreFocus: true });
      setMoreOpen(false);
      return true;
    }
    if (document.body.classList.contains("is-reading")) {
      showLibrary();
      loadLibrary();
      return true;
    }
    return false; // nothing open in the library: let Android leave the app
  }

  // ---------- LIBRARY ----------
  const NO_COVER =
    'data:image/svg+xml;utf8,<svg xmlns="http://www.w3.org/2000/svg" width="180" height="270"><rect width="100%" height="100%" fill="%23ddd"/><text x="50%" y="50%" dominant-baseline="middle" text-anchor="middle" font-family="sans-serif" font-size="20" fill="%23666">No Cover</text></svg>';

  // How many books were in the library last time, so the skeleton has the right shape
  const LIBRARY_COUNT_KEY = "library-count";
  const readLibraryCount = () => {
    try { return Number(localStorage.getItem(LIBRARY_COUNT_KEY)) || 0; } catch { return 0; }
  };

  function renderLibrarySkeleton(count) {
    const frag = document.createDocumentFragment();
    for (let i = 0; i < Math.min(count, 12); i++) {
      const card = document.createElement("div");
      card.className = "book-card is-skeleton";
      card.setAttribute("aria-hidden", "true");
      card.innerHTML = '<div class="book-cover"></div><div class="skeleton-line"></div><div class="skeleton-line is-short"></div>';
      frag.append(card);
    }
    libraryGrid.replaceChildren(frag);
    libraryGrid.setAttribute("aria-busy", "true");
  }

  async function loadLibrary() {
    const expected = readLibraryCount();
    let request = invoke("get_library");
    let placeholderTimer = 0;

    if (expected > 0) {
      // Known library: placeholder covers only if loading is slow enough to notice (150 ms),
      // and no minimum time: the books replace them the moment they arrive.
      placeholderTimer = setTimeout(() => renderLibrarySkeleton(expected), 150);
    } else {
      // Empty library or first run: the leaf loader, given time to play
      libraryGrid.classList.add("is-loading");
      libraryGrid.replaceChildren(createLeafLoader({ size: 56, label: "Loading library…", showLabel: true }));
      request = withMinDuration(request, LOADER_MIN_MS.library);
    }

    try {
      allLibraryBooks = await request;
      clearTimeout(placeholderTimer);
      libraryGrid.classList.remove("is-loading");
      libraryGrid.removeAttribute("aria-busy");
      try { localStorage.setItem(LIBRARY_COUNT_KEY, String(allLibraryBooks.length)); } catch { /* storage unavailable */ }
      applyLibraryFilter();
    } catch (err) {
      clearTimeout(placeholderTimer);
      libraryGrid.removeAttribute("aria-busy");
      libraryGrid.classList.remove("is-loading");
      console.error("Failed to load library:", err);
      libraryGrid.innerHTML = `<p class="library-empty">Could not load your library: ${escapeHtml(sanitizeError(err))}</p>`;
    }
  }

  // Library sections, in display order. Completed can be collapsed (remembered, and in backups).
  const LIBRARY_SECTIONS = [
    ["in_progress", "In progress"],
    ["not_started", "Not started"],
    ["completed", "Completed"],
  ];
  const COLLAPSED_KEY = "library-collapsed-sections";
  const readCollapsed = () => {
    try { return new Set(JSON.parse(localStorage.getItem(COLLAPSED_KEY)) || []); } catch { return new Set(); }
  };

  function renderLibraryGrid(books) {
    libraryGrid.replaceChildren();

    if (books.length === 0) {
      libraryGrid.innerHTML = `<div class="library-empty"><p>No books found.</p></div>`;
      return;
    }

    const collapsed = readCollapsed();
    for (const [status, label] of LIBRARY_SECTIONS) {
      const group = books.filter((b) => b.status === status);
      if (!group.length) continue;

      const isCollapsed = collapsed.has(status);
      const heading = document.createElement("h2");
      heading.className = "library-section-title";
      const toggle = document.createElement("button");
      toggle.type = "button";
      toggle.className = "library-section-toggle";
      toggle.setAttribute("aria-expanded", String(!isCollapsed));
      const name = document.createElement("span");
      name.textContent = label;
      const count = document.createElement("span");
      count.className = "library-section-count";
      count.textContent = group.length;
      toggle.append(name, count);
      toggle.addEventListener("click", () => {
        const next = readCollapsed();
        next.has(status) ? next.delete(status) : next.add(status);
        try { localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...next])); } catch {}
        renderLibraryGrid(books);
      });
      heading.append(toggle);
      libraryGrid.append(heading);
      if (isCollapsed) continue;
      group.forEach((book) => libraryGrid.append(createBookCard(book)));
    }
  }

  function createBookCard(book) {
    const card = document.createElement("div");
    card.className = "book-card";
    card.tabIndex = 0;
    card.setAttribute("role", "button");
    card.setAttribute("aria-label", `${book.title} by ${book.author}`);
    card.dataset.bookId = book.id;

    const cover = document.createElement("div");
    cover.className = "book-cover-wrap";
    const img = document.createElement("img");
    img.className = "book-cover";
    img.alt = "";
    img.draggable = false;
    img.src = book.cover_base64 || NO_COVER;
    cover.append(img);
    if (book.status === "in_progress") {
      const bar = document.createElement("div");
      bar.className = "book-progress";
      bar.style.setProperty("--p", `${Math.round(Math.min(1, Math.max(0, book.progress)) * 100)}%`);
      bar.title = `${Math.round(book.progress * 100)}% read`;
      cover.append(bar);
    }

    const title = document.createElement("p");
    title.className = "book-title";
    title.textContent = book.title;

    const author = document.createElement("p");
    author.className = "book-author";
    author.textContent = book.author;

    card.append(cover, title, author);
    if (book.status === "completed" && book.rating > 0) {
      const stars = document.createElement("div");
      stars.className = "book-card-stars";
      renderStars(stars, book.rating);
      card.append(stars);
    }

    // Tap/click opens the book; long-press (phones) or right-click (desktop) shows details
    let pressTimer = 0, pressStart = null, suppressClick = false;
    const cancelPress = () => { clearTimeout(pressTimer); pressTimer = 0; pressStart = null; };
    card.addEventListener("pointerdown", (e) => {
      if (e.pointerType === "mouse") return;
      pressStart = { x: e.clientX, y: e.clientY };
      pressTimer = setTimeout(() => { suppressClick = true; showBookDetails(book, card); }, 500);
    });
    card.addEventListener("pointermove", (e) => {
      if (pressStart && Math.hypot(e.clientX - pressStart.x, e.clientY - pressStart.y) > 10) cancelPress();
    });
    ["pointerup", "pointercancel", "pointerleave"].forEach((t) => card.addEventListener(t, cancelPress));
    card.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      cancelPress();
      suppressClick = e.pointerType !== "mouse"; // a long-press is followed by a click on touch
      showBookDetails(book, card);
    });
    card.addEventListener("click", () => {
      if (suppressClick) { suppressClick = false; return; }
      openBook(book.file_path);
    });
    card.addEventListener("keydown", (e) => {
      if (e.key === "Enter" || e.key === " ") { e.preventDefault(); openBook(book.file_path); }
    });
    return card;
  }

  // ---------- BOOK DETAILS BAR ----------
  const detailsEl = $("book-details");
  let detailsBook = null, detailsReview = null, detailsAnchor = null;
  const detailsTags = createTagEditor($("book-details-tags"), $("book-details-tag-input"), {
    onChange: (tags) => saveDetails({ tags }),
  });
  const STATUS_TEXT = { not_started: "Not started", in_progress: "In progress", completed: "Completed" };

  async function saveDetails(changes) {
    if (!detailsReview) return;
    const r = { ...detailsReview, ...changes };
    try {
      detailsReview = await invoke("save_review", {
        bookId: r.book_id, rating: r.rating, genre: r.genre, tags: r.tags, comment: r.comment,
      });
      paintDetails();
      refreshLibraryQuietly();
    } catch (err) {
      alert("Could not save: " + sanitizeError(err));
    }
  }

  async function refreshLibraryQuietly() {
    try {
      allLibraryBooks = await invoke("get_library");
      applyLibraryFilter();
    } catch (err) { console.warn("Library refresh:", err); }
  }

  function paintDetails() {
    const r = detailsReview;
    $("book-details-title").textContent = r.title;
    $("book-details-author").textContent = r.author;
    const pct = detailsBook && r.status === "in_progress" ? ` · ${Math.round(detailsBook.progress * 100)}% read` : "";
    $("book-details-status").textContent = STATUS_TEXT[r.status] + pct;
    renderStars($("book-details-stars"), r.rating, { editable: true, onChange: (rating) => saveDetails({ rating }) });
    $("book-details-genre").textContent = r.genre ? `Genre: ${r.genre}` : "";
    detailsTags.set(r.tags);
    const comment = (r.comment || "").trim();
    $("book-details-comment").textContent = comment.length > 160 ? comment.slice(0, 160) + "…" : comment;
    $("book-details-complete").textContent = r.status === "completed" ? "Mark as not completed" : "Mark as completed";
  }

  function placeDetails() {
    if (matchMedia("(max-width: 600px)").matches || !detailsAnchor) {
      detailsEl.style.left = detailsEl.style.top = "";
      detailsEl.classList.add("is-sheet");
      return;
    }
    detailsEl.classList.remove("is-sheet");
    const pad = 12;
    const rect = detailsAnchor.getBoundingClientRect();
    const w = detailsEl.offsetWidth, h = detailsEl.offsetHeight;
    let left = rect.right + pad;
    if (left + w > innerWidth - pad) left = Math.max(pad, rect.left - w - pad);
    const top = Math.min(Math.max(pad, rect.top), innerHeight - h - pad);
    detailsEl.style.left = `${left}px`;
    detailsEl.style.top = `${Math.max(pad, top)}px`;
  }

  async function showBookDetails(book, anchor) {
    try {
      detailsReview = await invoke("get_review", { bookId: book.id });
    } catch (err) {
      alert("Could not load details: " + sanitizeError(err));
      return;
    }
    detailsBook = book;
    detailsAnchor = anchor;
    paintDetails();
    detailsEl.style.display = "flex";
    placeDetails();
    $("book-details-close").focus({ preventScroll: true });
  }

  function hideBookDetails({ restoreFocus = false } = {}) {
    if (detailsEl.style.display !== "flex") return;
    detailsEl.style.display = "none";
    const anchorId = detailsBook?.id;
    detailsBook = detailsReview = detailsAnchor = null;
    if (restoreFocus && anchorId != null) libraryGrid.querySelector(`[data-book-id="${anchorId}"]`)?.focus();
  }

  $("book-details-close").addEventListener("click", () => hideBookDetails({ restoreFocus: true }));
  $("book-details-open").addEventListener("click", () => {
    const path = detailsBook?.file_path;
    hideBookDetails();
    if (path) openBook(path);
  });
  $("book-details-review").addEventListener("click", async () => {
    const id = detailsReview?.book_id;
    if (id == null) return;
    const result = await openReview(id);
    if (result) await refreshLibraryQuietly();
    if (detailsEl.style.display === "flex") {
      try { detailsReview = await invoke("get_review", { bookId: id }); paintDetails(); } catch {}
    }
  });
  $("book-details-complete").addEventListener("click", async () => {
    const r = detailsReview;
    if (!r) return;
    const completing = r.status !== "completed";
    try {
      await invoke("set_completed", { bookId: r.book_id, completed: completing });
      detailsReview = await invoke("get_review", { bookId: r.book_id });
      paintDetails();
      await refreshLibraryQuietly();
      if (completing && !detailsReview.has_review) {
        await openReview(r.book_id, { kicker: "Finished!" });
        detailsReview = await invoke("get_review", { bookId: r.book_id });
        paintDetails();
        await refreshLibraryQuietly();
      }
    } catch (err) {
      alert("Could not update: " + sanitizeError(err));
    }
  });
  $("book-details-remove").addEventListener("click", async () => {
    const book = detailsBook;
    if (!book) return;
    const ok = confirm(
      `Remove "${book.title}" from your library?\n\n` +
      "Its bookmarks, highlights, notes, review and reading stats are deleted too. " +
      "Lizard's own copy of the book is removed; files in your own folders aren't touched."
    );
    if (!ok) return;
    try {
      await invoke("remove_book", { bookId: book.id });
      hideBookDetails();
      await refreshLibraryQuietly();
      try { localStorage.setItem(LIBRARY_COUNT_KEY, String(allLibraryBooks.length)); } catch {}
    } catch (err) {
      alert("Could not remove the book: " + sanitizeError(err));
    }
  });

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && detailsEl.style.display === "flex" && !document.querySelector(".modal-overlay.is-open")) {
      e.preventDefault();
      e.stopImmediatePropagation();
      hideBookDetails({ restoreFocus: true });
    }
  }, true);
  document.addEventListener("pointerdown", (e) => {
    if (detailsEl.style.display === "flex" && !detailsEl.contains(e.target) && !e.target.closest(".modal-overlay")) {
      hideBookDetails();
    }
  }, true);
  window.addEventListener("resize", () => { if (detailsEl.style.display === "flex") placeDetails(); });

  // Search matches title, author, genre and tags
  function applyLibraryFilter() {
    const query = librarySearchInput.value.toLowerCase().trim();
    if (!query) return renderLibraryGrid(allLibraryBooks);
    renderLibraryGrid(
      allLibraryBooks.filter((b) =>
        [b.title, b.author, b.genre, ...(b.tags || [])].some((v) => (v || "").toLowerCase().includes(query))
      )
    );
  }
  librarySearchInput.addEventListener("input", applyLibraryFilter);

  libraryToggleBtn.addEventListener("click", () => {
    showLibrary();
    closeAllSidebars();
    loadLibrary();
  });

  // ---------- OPENING A BOOK (shared by library cards and the file picker) ----------
  // ---------- LINKS INSIDE BOOKS ----------
  // Book links (contents pages, footnotes, cross-references) must never navigate the app's
  // window: same-chapter #anchors turn to that page; links to other chapter files open that
  // chapter (then the anchor); external links do nothing (Lizard is offline).
  function pageOfElement(el) {
    const area = readerArea.getBoundingClientRect();
    const left = el.getBoundingClientRect().left - area.left + readerArea.scrollLeft;
    return Math.min(totalInternalPages - 1, Math.max(0, Math.floor((left + 1) / readerArea.clientWidth)));
  }
  function showAnchor(id) {
    if (!id) return;
    const root = getChapterRoot();
    const el = root && [...root.querySelectorAll("[id], a[name]")].find((n) => n.id === id || n.getAttribute("name") === id);
    if (!el) return;
    currentInternalPage = pageOfElement(el);
    updatePagePosition();
  }
  readerArea.addEventListener("click", async (e) => {
    const a = e.target.closest?.("a[href]");
    if (!a || !readerArea.contains(a)) return;
    e.preventDefault();
    e.stopPropagation(); // not a page-turn tap
    const href = a.getAttribute("href") || "";
    if (/^[a-z][a-z0-9+.-]*:/i.test(href)) return; // http:, mailto: and friends
    const [file, frag] = href.split("#");
    const id = frag ? decodeURIComponent(frag) : "";
    try {
      if (file) {
        // Chapter paths are resolved against the book's files (by their end), so drop ./ and ../
        const path = decodeURIComponent(file).replace(/^(\.\.?\/)+/, "");
        await jumpToChapter("goto_chapter", { path });
      }
      showAnchor(id);
    } catch (err) {
      console.warn("Book link:", err);
    }
  }, true);

  // ---------- PDF BOOKS ----------
  // PDFs open in a page viewer (src/pdf-reader.js, loaded on first use). The reader shell
  // (toolbar, footer, bookmarks, progress, journal, stats) is shared with EPUBs; a PDF's
  // "chapter" is a page.
  const pdfArea = $("pdf-area");
  let pdf = null;

  function closePdf() {
    if (!pdf) return;
    pdf.close();
    pdf = null;
    document.body.classList.remove("is-pdf");
  }

  async function openPdfBook(path) {
    const mod = await import("./pdf-reader.js");
    const known = allLibraryBooks.find((b) => b.file_path === path);
    const fileTitle = decodeURIComponent(path.split(/[\\/]/).pop() || "").replace(/\.pdf$/i, "");
    // Registers the book (new ones get the file name for now) and returns the saved page
    const start = await invoke("open_pdf", { path, title: known?.title || fileTitle, author: known?.author || "", cover: "" });
    document.body.classList.add("is-pdf");
    readerArea.replaceChildren();
    pdf = await mod.openPdf(pdfArea, path, start, {
      onPage: (page) => {
        invoke("set_pdf_page", { page }).catch(() => {});
        refreshChapterState();
      },
    });
    let title = known?.title || fileTitle;
    if (!known) {
      // New book: real title, author and a cover from the document itself
      const info = await pdf.info();
      if (info.title) title = info.title;
      await invoke("set_pdf_info", { title, author: info.author, cover: info.cover }).catch(() => {});
    }
    chapterTitleText.textContent = title;
    currentChapterTitle = title;
  }

  async function openBook(filePath) {
    showReader();
    const loading = document.createElement("div");
    loading.id = "loading";
    loading.append(createLeafLoader({ size: 64, label: "Opening book…", showLabel: true }));
    readerArea.replaceChildren(loading);

    await flushProgress(); // save the previous book's position first
    currentBookStatus = null;
    bookTurned = false;
    lastProgress = null;
    completionPrompted = false;
    try {
      // On Android the picker gives a content:// URI; import_book copies it into app storage
      // and returns a real path (it passes plain paths straight through).
      const imported = await invoke("import_book", { path: filePath });
      closePdf();
      // A new book: clear the previous book's search
      lastQuery = "";
      bookSearchInput.value = "";
      bookSearchResults.innerHTML = "";
      bookSearchStatus.textContent = "";
      if (imported.format === "pdf") {
        await withMinDuration(openPdfBook(imported.path), LOADER_MIN_MS.book);
      } else {
        const chapterHtml = await withMinDuration(invoke("open_epub", { path: imported.path }), LOADER_MIN_MS.book);
        await renderChapter(chapterHtml);
      }
      await flushPageTurns(); // close out the previous book's session first
      currentSessionId = await invoke("start_session");
      await refreshBookStatus();
      checkFinished(currentInternalPage + 1, totalInternalPages > 0 ? totalInternalPages : 1);

      chapterTitleBtn.hidden = false;

      await Promise.all([
        loadTableOfContents(),
        loadBookmarks(),
        loadJournal(),
        loadHighlights(),
      ]);
    } catch (err) {
      console.error("Error opening book:", err);
      showLibrary();
      alert("Failed to open book: " + sanitizeError(err));
    }
  }

  // Android only (the native bridge exists there): explain file access before the first
  // picker. Resolves true if the user continues; remembered once accepted.
  const fileConsentModal = $("file-consent-modal");
  function ensureFileConsent() {
    if (!window.LizardAndroid) return Promise.resolve(true);
    try { if (localStorage.getItem("file-access-consent") === "yes") return Promise.resolve(true); } catch {}
    return new Promise((resolve) => {
      const okBtn = $("file-consent-ok");
      const cancelBtn = $("file-consent-cancel");
      const done = (ok) => {
        okBtn.removeEventListener("click", onOk);
        cancelBtn.removeEventListener("click", onCancel);
        closeDialog(fileConsentModal);
        if (ok) { try { localStorage.setItem("file-access-consent", "yes"); } catch {} }
        resolve(ok);
      };
      const onOk = () => done(true);
      const onCancel = () => done(false);
      okBtn.addEventListener("click", onOk);
      cancelBtn.addEventListener("click", onCancel);
      openDialog(fileConsentModal, { onEscape: onCancel, initialFocus: okBtn });
    });
  }

  openBtn.addEventListener("click", async () => {
    try {
      if (!(await ensureFileConsent())) return;
      const selected = await open({
        multiple: false,
        filters: [{ name: "Books", extensions: ["epub", "pdf", "mobi", "azw3", "azw"] }],
      });
      if (selected) await openBook(selected);
    } catch (error) {
      console.error("Failed to open dialog:", error);
      alert("Could not open file picker: " + sanitizeError(error));
    }
  });

  // Launch splash: visible for at least ~400 ms (no flicker), gone as soon as the library is in
  const SPLASH_MIN_MS = 400;
  function hideSplash() {
    const wait = Math.max(0, SPLASH_MIN_MS - performance.now());
    setTimeout(() => {
      $("splash")?.classList.add("is-done");
      try { window.LizardAndroid?.appReady(); } catch {}
    }, wait);
  }
  loadLibrary().finally(hideSplash);

  // ---------- PAGINATION ----------
  function measurePages() {
    const content = document.getElementById("epub-content");
    if (!content || !readerArea.clientWidth) return false;

    const prevTotal = totalInternalPages;
    totalInternalPages = Math.max(
      1,
      Math.ceil(content.scrollWidth / readerArea.clientWidth)
    );
    // When the page count changes (resize, one/two-page switch, margins), stay at the same
    // point in the chapter rather than on the same page number
    if (prevTotal > 1 && prevTotal !== totalInternalPages) {
      currentInternalPage = Math.floor((currentInternalPage / prevTotal) * totalInternalPages);
    }
    currentInternalPage = Math.min(currentInternalPage, totalInternalPages - 1);
    return true;
  }

  function recalculatePagination() {
    if (measurePages()) updatePagePosition();
  }

  const narrowScreen = window.matchMedia("(max-width: 600px)");

  // ---------- READING PROGRESS + FINISHING A BOOK ----------
  let currentBookStatus = null; // "not_started" | "in_progress" | "completed" for the open book
  let bookTurned = false, lastProgress = null, progressTimer = 0;
  let chapterPosFresh = false;  // chapterPos matches the chapter on screen
  let pagesFresh = false;       // page count measured for the chapter on screen
  let completionPrompted = false;

  function scheduleProgress() {
    clearTimeout(progressTimer);
    progressTimer = setTimeout(flushProgress, 1500);
  }
  async function flushProgress() {
    clearTimeout(progressTimer);
    if (lastProgress == null || !document.body.classList.contains("is-reading")) return;
    try { await invoke("save_progress", { progress: lastProgress, turned: bookTurned }); } catch { /* book closed */ }
  }

  function updateCompleteLabels() {
    const text = currentBookStatus === "completed" ? "Edit review" : "Mark as completed";
    document.querySelectorAll(".complete-book-label").forEach((el) => { el.textContent = text; });
  }

  async function refreshBookStatus() {
    try {
      currentBookStatus = (await invoke("get_review", { bookId: null })).status;
    } catch { currentBookStatus = null; }
    updateCompleteLabels();
  }

  async function markCompleted({ auto = false } = {}) {
    try {
      await invoke("set_completed", { bookId: null, completed: true });
      currentBookStatus = "completed";
      updateCompleteLabels();
      await openReview(null, { kicker: auto ? "You finished it!" : "Finished!" });
    } catch (err) {
      alert("Could not mark the book as completed: " + sanitizeError(err));
    }
  }

  // Reaching the last page of the last chapter counts as finishing (once per opening)
  function checkFinished(current, total) {
    if (!chapterPos || !chapterPosFresh || !pagesFresh || completionPrompted) return;
    if (currentBookStatus === null || currentBookStatus === "completed") return;
    if (chapterPos.index === chapterPos.total - 1 && current === total) {
      completionPrompted = true;
      markCompleted({ auto: true });
    }
  }

  $("complete-book-btn").addEventListener("click", () => {
    closeAllSidebars();
    if (currentBookStatus === "completed") openReview(null);
    else markCompleted();
  });

  function updatePagePosition() {
    if (pdf) {
      const fraction = (pdf.page + 1) / pdf.pages;
      pageSlider.max = pdf.pages - 1;
      pageSlider.value = pdf.page;
      pageCounter.textContent = `${pdf.page + 1}/${pdf.pages}\u2009·\u2009${Math.round(fraction * 100)}%`;
      pageSlider.setAttribute("aria-valuetext", `Page ${pdf.page + 1} of ${pdf.pages}`);
      lastProgress = fraction;
      scheduleProgress();
      renderBookmarkToggle();
      checkFinished(1, 1);
      return;
    }
    readerArea.scrollLeft = currentInternalPage * readerArea.clientWidth;

    const current = currentInternalPage + 1;
    const total = totalInternalPages > 0 ? totalInternalPages : 1;

    pageSlider.max = total - 1;
    pageSlider.value = currentInternalPage;
    // Pages are per chapter; the book figure is approximate (each spine file counts equally,
    // and the spine includes cover, title and copyright pages, so it isn't the book's chapter number)
    const fraction = chapterPos ? (chapterPos.index + current / total) / chapterPos.total : null;
    const book = fraction != null ? `\u2009·\u2009${Math.round(fraction * 100)}%` : "";
    if (fraction != null && chapterPosFresh && pagesFresh) { lastProgress = fraction; scheduleProgress(); }
    // Phones get the compact form; the slider's aria-valuetext keeps the full wording
    pageCounter.textContent = narrowScreen.matches
      ? `${current}/${total}${book}`
      : `Page ${current}/${total} (Chapter)${book}`;
    renderBookmarkToggle();
    pageSlider.setAttribute("aria-valuetext", `Page ${current} of ${total} in this chapter`);
    checkFinished(current, total);
  }

  async function renderChapter(html, fromPrevious = false) {
    chapterPosFresh = false;
    pagesFresh = false;
    readerArea.innerHTML = `<div id="epub-content">${sanitizeChapter(html)}</div>`;
    updateChapterTitle();

    readerArea.style.scrollBehavior = "auto";
    readerArea.scrollLeft = 0;

    // Let the browser lay out fonts/columns before measuring
    await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 50)));

    currentInternalPage = 0;
    measurePages();
    pagesFresh = true;
    if (fromPrevious) currentInternalPage = totalInternalPages - 1;

    updatePagePosition();
    setTimeout(() => { readerArea.style.scrollBehavior = "smooth"; }, 50);

    await applyStoredHighlights();
  }

  // Fires on window resize, rotation, AND when a sidebar animates open/closed
  // Coalesced to one layout pass per frame, and skipped when the size hasn't changed
  let resizeFrame = 0;
  let lastReaderSize = "";
  new ResizeObserver(() => {
    if (resizeFrame) return;
    resizeFrame = requestAnimationFrame(() => {
      resizeFrame = 0;
      const content = document.getElementById("epub-content");
      if (!content || !readerArea.clientWidth) return;

      const size = `${readerArea.clientWidth}x${readerArea.clientHeight}`;
      if (size === lastReaderSize) return;
      lastReaderSize = size;

      readerArea.style.scrollBehavior = "auto";
      measurePages();
      updatePagePosition();
      requestAnimationFrame(() => { readerArea.style.scrollBehavior = "smooth"; });
    });
  }).observe(readerArea);

  async function jumpToChapter(command, args = {}, fromPrevious = false) {
    if (pdf) {
      if (command === "goto_chapter_by_index") await pdf.goTo(args.index);
      else if (command === "next_chapter") await advancePage();
      else if (command === "previous_chapter") await retreatPage();
      return;
    }
    try {
      const chapterHtml = await invoke(command, args);
      await renderChapter(chapterHtml, fromPrevious);

      if (command === "next_chapter") countPageTurn();
    } catch (err) {
      console.error("Navigation error:", err);
      throw err;
    }
  }

  async function advancePage() {
    if (pdf) {
      if (pdf.page < pdf.pages - 1) { await pdf.next(); countPageTurn(); }
      return;
    }
    if (currentInternalPage < totalInternalPages - 1) {
      currentInternalPage++;
      updatePagePosition();
      countPageTurn();
    } else {
      await jumpToChapter("next_chapter");
    }
  }

  async function retreatPage() {
    if (pdf) return pdf.prev();
    if (currentInternalPage > 0) {
      currentInternalPage--;
      updatePagePosition();
    } else {
      await jumpToChapter("previous_chapter", {}, true);
    }
  }

  // The page-turn sound was removed; clear its old setting.
  try { localStorage.removeItem("reader-sound-enabled"); } catch {}

  // ---------- CHAPTER POSITION + BOOKMARK TOGGLE ----------
  let currentChapterTitle = "";
  let chapterPos = null; // { index, total }
  let chapterBookmarks = []; // bookmarks in the current chapter

  // Bookmarks store how far into the chapter they are (0..1); map that to a page of the current layout
  const pageOfPosition = (pos) => Math.min(totalInternalPages - 1, Math.max(0, Math.floor((pos ?? 0) * totalInternalPages + 1e-6)));
  const currentPosition = () => (totalInternalPages > 0 ? currentInternalPage / totalInternalPages : 0);
  const bookmarkOnThisPage = () => chapterBookmarks.find((b) => pageOfPosition(b.position) === currentInternalPage) ?? null;

  async function refreshChapterState() {
    if (pdf) {
      chapterPos = { index: pdf.page, total: pdf.pages };
      chapterPosFresh = pagesFresh = true;
      currentInternalPage = 0;
      totalInternalPages = 1;
      try {
        chapterBookmarks = (await invoke("get_bookmarks")).filter((b) => b.spine_index === pdf.page);
      } catch { chapterBookmarks = []; }
      updatePagePosition();
      return;
    }
    try {
      chapterPos = await invoke("chapter_position");
      chapterPosFresh = true;
      const bookmarks = await invoke("get_bookmarks");
      chapterBookmarks = bookmarks.filter((b) => b.spine_index === chapterPos.index);
    } catch {
      chapterPos = null;
      chapterBookmarks = [];
    }
    updatePagePosition(); // also refreshes the bookmark toggle
  }

  function renderBookmarkToggle() {
    const on = bookmarkOnThisPage() !== null;
    if (bookmarkToggleBtn.getAttribute("aria-pressed") === String(on)) return; // unchanged
    bookmarkToggleBtn.setAttribute("aria-pressed", String(on));
    const label = on ? "Remove bookmark from this page" : "Bookmark this page";
    bookmarkToggleBtn.setAttribute("aria-label", label);
    bookmarkToggleBtn.title = label;
    const icon = bookmarkToggleBtn.querySelector(".icon");
    icon.dataset.icon = on ? "bookmark-filled" : "bookmark";
    icon.innerHTML = "";
    renderIcons(bookmarkToggleBtn);
  }

  bookmarkToggleBtn.addEventListener("click", async () => {
    try {
      const existing = bookmarkOnThisPage();
      if (existing) {
        await invoke("delete_bookmark", { id: existing.id });
      } else {
        await invoke("save_bookmark", { label: currentChapterTitle || "Bookmark", position: currentPosition() });
      }
      await refreshChapterState();
      await loadBookmarks();
    } catch (err) {
      console.error(err);
      alert(sanitizeError(err));
    }
  });

  // Chapter title in the toolbar: shows where you are, and jumps to the contents
  async function updateChapterTitle() {
    if (pdf) return;
    try {
      const title = await invoke("current_chapter_title");
      chapterTitleText.textContent = title;
      currentChapterTitle = title;
      refreshChapterState();
      chapterTitleBtn.title = `${title}: open contents`;
      chapterTitleBtn.setAttribute("aria-label", `Current chapter: ${title}. Open contents`);
    } catch {
      chapterTitleBtn.hidden = true;
    }
  }

  chapterTitleBtn.addEventListener("click", () => {
    if (unifiedSidebar.classList.contains("sidebar-hidden")) toggleSidebar(unifiedSidebar, chapterTitleBtn);
    $("tab-toc").click(); // show the Contents tab
  });

  // ---------- SIDEBAR TOGGLES ----------
  // Contents / Notes: open the shared panel on their tab; a second click on the same tab closes it
  function openUnifiedTab(btn) {
    const tab = $(btn.dataset.tab);
    const isOpen = !unifiedSidebar.classList.contains("sidebar-hidden");
    if (isOpen && tab.getAttribute("aria-selected") === "true") {
      closeAllSidebars({ restoreFocus: true });
      return;
    }
    selectTab(tab);
    if (!isOpen) toggleSidebar(unifiedSidebar, btn);
    else syncSidebarToggles();
  }
  menuToggleBtn.addEventListener("click", () => openUnifiedTab(menuToggleBtn));
  notesToggleBtn.addEventListener("click", () => openUnifiedTab(notesToggleBtn));
  searchToggleBtn.addEventListener("click", () => toggleSidebar(searchSidebar, searchToggleBtn));

  // Help & shortcuts (help.js): toolbar "?" button, F1 / "?" keys, and the link in Settings
  initHelp($("help-toggle-btn"));
  initReview();
  $("settings-help-btn").addEventListener("click", () => {
    closeAllSidebars();
    openHelp();
  });
  layoutToggleBtn.addEventListener("click", () => toggleSidebar(layoutSidebar, layoutToggleBtn));
  litToggleBtn.addEventListener("click", () => toggleSidebar(litSidebar, litToggleBtn));
  settingsToggleBtn.addEventListener("click", () => toggleSidebar(settingsSidebar, settingsToggleBtn));

  // Close the settings sidebar when clicking outside of it
  document.addEventListener("click", (e) => {
    if (!settingsSidebar.contains(e.target) && !settingsToggleBtn.contains(e.target)) {
      settingsSidebar.classList.add("sidebar-hidden");
    }
  });

  // Sidebar tabs
  const tabBtns = document.querySelectorAll(".tab-btn");
  const tabPanes = document.querySelectorAll(".tab-pane");

  function selectTab(btn, focus = false) {
    tabBtns.forEach((b) => {
      const selected = b === btn;
      b.classList.toggle("active", selected);
      b.setAttribute("aria-selected", String(selected));
      b.tabIndex = selected ? 0 : -1; // roving tabindex: one Tab stop for the whole tab list
    });
    tabPanes.forEach((p) => p.classList.toggle("active", p.id === btn.dataset.target));
    if (focus) btn.focus();
    syncSidebarToggles();
  }

  tabBtns.forEach((btn, i) => {
    btn.addEventListener("click", () => selectTab(btn));
    btn.addEventListener("keydown", (e) => {
      const last = tabBtns.length - 1;
      const next = { ArrowRight: i === last ? 0 : i + 1, ArrowLeft: i === 0 ? last : i - 1, Home: 0, End: last }[e.key];
      if (next === undefined) return;
      e.preventDefault();
      e.stopPropagation(); // arrow keys here move between tabs, not pages
      selectTab(tabBtns[next], true);
    });
  });

  // ---------- HIGHLIGHTING ENGINE ----------
  // One compact selection bar for drag-selected text: Highlight · Underline · Define · Copy,
  // with the colour behind a single dot (last-used colour applies by default).
  // Double-clicking a word opens the definition card instead (see DICTIONARY), never both.
  const HIGHLIGHT_COLORS = [
    ["#ffeb3b", "Yellow"], ["#a5d6a7", "Green"], ["#90caf9", "Blue"], ["#f48fb1", "Pink"],
    ["#ffcc80", "Orange"], ["#ce93d8", "Purple"], ["#80cbc4", "Teal"],
  ];
  const COLOR_KEY = "highlight-color";
  let highlightColor = (() => {
    try { return localStorage.getItem(COLOR_KEY) || HIGHLIGHT_COLORS[0][0]; } catch { return HIGHLIGHT_COLORS[0][0]; }
  })();
  let activeRange = null;

  const highlightPopup = document.createElement("div");
  highlightPopup.id = "highlight-popup"; // swipe-engine.js ignores taps on this id
  highlightPopup.className = "selection-bar anchored-popup";
  highlightPopup.setAttribute("role", "toolbar");
  highlightPopup.setAttribute("aria-label", "Selected text");
  highlightPopup.innerHTML = `
    <div class="sel-actions">
      <button type="button" class="sel-btn sel-color" data-action="palette" aria-label="Highlight colour" aria-expanded="false">
        <span class="sel-dot" aria-hidden="true"></span>${iconHTML("chevron-down")}
      </button>
      <button type="button" class="sel-btn" data-action="highlight">${iconHTML("highlight")}<span>Highlight</span></button>
      <button type="button" class="sel-btn" data-action="underline">${iconHTML("underline")}<span>Underline</span></button>
      <button type="button" class="sel-btn" data-action="define" hidden>${iconHTML("define")}<span>Define</span></button>
      <button type="button" class="sel-btn" data-action="copy">${iconHTML("copy")}<span>Copy</span></button>
    </div>
    <div class="sel-palette" role="radiogroup" aria-label="Highlight colour" hidden>
      ${HIGHLIGHT_COLORS.map(([c, name]) =>
        `<button type="button" class="color-swatch" role="radio" data-color="${c}" aria-label="${name}" style="background:${c}"></button>`).join("")}
    </div>`;
  document.body.appendChild(highlightPopup);
  const selDot = highlightPopup.querySelector(".sel-dot");
  const selPalette = highlightPopup.querySelector(".sel-palette");
  const selPaletteBtn = highlightPopup.querySelector('[data-action="palette"]');
  const selDefineBtn = highlightPopup.querySelector('[data-action="define"]');

  function setHighlightColor(color) {
    highlightColor = color;
    try { localStorage.setItem(COLOR_KEY, color); } catch { /* storage unavailable */ }
    selDot.style.background = color;
    highlightPopup.querySelectorAll(".color-swatch").forEach((sw) =>
      sw.setAttribute("aria-checked", String(sw.dataset.color === color)));
  }
  setHighlightColor(highlightColor);

  function togglePalette(open = selPalette.hidden) {
    selPalette.hidden = !open;
    selPaletteBtn.setAttribute("aria-expanded", String(open));
  }

  function clearSelection() {
    window.getSelection().removeAllRanges();
    activeRange = null;
  }

  // A single word (letters, apostrophes, hyphens) can be looked up in the dictionary
  const singleWord = (text) => {
    const t = text.trim();
    return /^[A-Za-z][A-Za-z'’-]*$/.test(t) ? t.replace(/[^A-Za-z]/g, "") : null;
  };

  function getChapterRoot() {
    return document.getElementById("epub-content");
  }

  // Node path <-> DOM Range serialization, relative to #epub-content
  function getNodePath(root, node) {
    const path = [];
    let current = node;
    while (current && current !== root) {
      const parent = current.parentNode;
      if (!parent) break;
      path.unshift(Array.prototype.indexOf.call(parent.childNodes, current));
      current = parent;
    }
    return path;
  }

  function getNodeByPath(root, path) {
    let current = root;
    for (const index of path) {
      if (!current || !current.childNodes[index]) return null;
      current = current.childNodes[index];
    }
    return current;
  }

  function serializeRange(root, range) {
    return {
      start_path: JSON.stringify(getNodePath(root, range.startContainer)),
      start_offset: range.startOffset,
      end_path: JSON.stringify(getNodePath(root, range.endContainer)),
      end_offset: range.endOffset,
      text_content: range.toString(),
    };
  }

  function deserializeRange(root, highlight) {
    const startNode = getNodeByPath(root, JSON.parse(highlight.start_path));
    const endNode = getNodeByPath(root, JSON.parse(highlight.end_path));
    if (!startNode || !endNode) return null;

    const range = document.createRange();
    try {
      range.setStart(startNode, highlight.start_offset);
      range.setEnd(endNode, highlight.end_offset);
      return range;
    } catch (err) {
      console.warn("Could not restore highlight range:", err);
      return null;
    }
  }

  function getTextNodesInRange(range) {
    const container = range.commonAncestorContainer;
    const walker = document.createTreeWalker(
      container.nodeType === Node.TEXT_NODE ? container.parentNode : container,
      NodeFilter.SHOW_TEXT
    );
    const nodes = [];
    let node;
    while ((node = walker.nextNode())) {
      if (range.intersectsNode(node)) nodes.push(node);
    }
    return nodes;
  }

  function highlightRange(range, id, color, style = "highlight") {
    getTextNodesInRange(range).forEach((node) => {
      const isStart = node === range.startContainer;
      const isEnd = node === range.endContainer;
      const start = isStart ? range.startOffset : 0;
      const end = isEnd ? range.endOffset : node.length;
      if (start === end) return;

      if (end < node.length) node.splitText(end);
      const middle = start > 0 ? node.splitText(start) : node;

      const mark = document.createElement("mark");
      mark.className = "epub-highlight"; // single class; look is chosen by data-style
      mark.dataset.highlightId = id;
      mark.dataset.style = style === "underline" ? "underline" : "highlight";
      mark.style.setProperty("--highlight-color", color);

      middle.parentNode.insertBefore(mark, middle);
      mark.appendChild(middle);
    });
  }

  function removeHighlightById(root, id) {
    root.querySelectorAll(`mark.epub-highlight[data-highlight-id="${id}"]`).forEach((mark) => {
      const parent = mark.parentNode;
      while (mark.firstChild) parent.insertBefore(mark.firstChild, mark);
      parent.removeChild(mark);
      parent.normalize();
    });
  }

  async function applyStoredHighlights() {
    const root = getChapterRoot();
    if (!root) return;
    try {
      const highlights = await invoke("get_chapter_highlights");
      // Resolve all ranges against the pristine DOM first, then wrap
      highlights
        .map((h) => ({ h, range: deserializeRange(root, h) }))
        .filter((x) => x.range)
        .forEach(({ h, range }) => highlightRange(range, h.id, h.color, h.style));
    } catch (err) {
      console.error("Failed to load highlights:", err);
    }
  }

  // Place an anchored popup above `rect` (or below it if there's no room), centred on it
  // and kept inside the reading area. Popups are position:absolute in <body>.
  function placePopup(el, rect) {
    const pad = 8;
    const bounds = readerArea.getBoundingClientRect();
    el.style.left = "0px";
    el.style.top = "0px";
    showPopup(el);
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    let top = rect.top - h - 10;
    const below = top < bounds.top + pad;
    if (below) top = rect.bottom + 10;
    top = Math.max(bounds.top + pad, Math.min(top, bounds.bottom - h - pad));
    const left = Math.max(bounds.left + pad, Math.min(rect.left + rect.width / 2 - w / 2, bounds.right - w - pad));
    el.style.left = `${left + window.scrollX}px`;
    el.style.top = `${top + window.scrollY}px`;
    el.classList.toggle("is-below", below);
  }

  // Show the bar for the current selection (if it's inside the chapter)
  let suppressBarUntil = 0; // set by double-click: the definition card wins
  function showSelectionBar() {
    if (Date.now() < suppressBarUntil) return;
    const selection = window.getSelection();
    const root = getChapterRoot();
    if (!selection || selection.isCollapsed || selection.rangeCount === 0 || !root || !root.contains(selection.anchorNode)) {
      hidePopup(highlightPopup);
      return;
    }
    activeRange = selection.getRangeAt(0).cloneRange();
    selDefineBtn.hidden = !singleWord(activeRange.toString());
    togglePalette(false);
    placePopup(highlightPopup, activeRange.getBoundingClientRect());
  }

  // Mouse: after the drag ends. A double-click (detail 2) is handled by the dictionary instead.
  readerArea.addEventListener("mouseup", (e) => {
    if (e.detail === 2) return;
    setTimeout(showSelectionBar, 0);
  });
  // Touch / keyboard selection: show once the selection settles
  let selectionTimer = 0;
  let pointerDown = false;
  document.addEventListener("pointerdown", () => { pointerDown = true; }, true);
  document.addEventListener("pointerup", () => { pointerDown = false; }, true);
  // A long-press selection ends with pointercancel, not pointerup
  document.addEventListener("pointercancel", () => { pointerDown = false; }, true);
  document.addEventListener("selectionchange", () => {
    clearTimeout(selectionTimer);
    selectionTimer = setTimeout(() => {
      if (pointerDown || highlightPopup.contains(document.activeElement)) return;
      const sel = window.getSelection();
      if (sel && !sel.isCollapsed && getChapterRoot()?.contains(sel.anchorNode)) showSelectionBar();
    }, 400);
  });

  async function saveAnnotation(range, style, color = highlightColor) {
    const root = getChapterRoot();
    if (!range || !root) return;
    const payload = { ...serializeRange(root, range), color, style, id: null };
    try {
      const id = await invoke("save_highlight", { highlight: payload });
      highlightRange(range, id, color, style);
      await loadHighlights();
    } catch (err) {
      console.error("Failed to save annotation:", err);
      alert("Could not save: " + sanitizeError(err));
    }
  }

  async function copyText(text) {
    try {
      await navigator.clipboard.writeText(text);
    } catch (err) {
      console.error("Failed to copy text:", err);
    }
  }

  highlightPopup.addEventListener("click", async (e) => {
    const swatch = e.target.closest(".color-swatch");
    if (swatch) {
      setHighlightColor(swatch.dataset.color);
      togglePalette(false);
      return;
    }
    const btn = e.target.closest("button[data-action]");
    if (!btn || !activeRange) return;
    const range = activeRange;

    switch (btn.dataset.action) {
      case "palette":
        togglePalette();
        return;
      case "highlight":
      case "underline":
        hidePopup(highlightPopup);
        clearSelection();
        await saveAnnotation(range, btn.dataset.action);
        return;
      case "copy":
        hidePopup(highlightPopup);
        await copyText(range.toString());
        clearSelection();
        return;
      case "define": {
        const word = singleWord(range.toString());
        hidePopup(highlightPopup);
        if (word) showDefinition(word, range);
        return;
      }
    }
  });

  // Arrow keys move between the bar's buttons (it's a toolbar)
  highlightPopup.addEventListener("keydown", (e) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    const buttons = [...highlightPopup.querySelectorAll("button:not([hidden])")].filter((b) => b.offsetParent);
    const i = buttons.indexOf(document.activeElement);
    if (i < 0) return;
    e.preventDefault();
    e.stopPropagation();
    buttons[(i + (e.key === "ArrowRight" ? 1 : buttons.length - 1)) % buttons.length].focus();
  });

  document.addEventListener("mousedown", (e) => {
    if (!highlightPopup.contains(e.target) && !readerArea.contains(e.target)) {
      hidePopup(highlightPopup);
    }
    if (!dictPopup.contains(e.target)) {
      hidePopup(dictPopup);
    }
  });

  // Escape dismisses an open popup (definition card or selection bar) before anything else
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    const open = [dictPopup, highlightPopup].filter((p) => p.style.display === "flex" && !p.classList.contains("is-closing"));
    if (open.length === 0) return;
    e.stopImmediatePropagation();
    open.forEach(hidePopup);
    if (open.includes(highlightPopup)) clearSelection();
  }, true);

  // Click an existing highlight/underline -> remove it
  readerArea.addEventListener("click", async (e) => {
    const mark = e.target.closest("mark.epub-highlight");
    if (!mark) return;

    const id = Number(mark.dataset.highlightId);
    const type = mark.dataset.style === "underline" ? "underline" : "highlight";
    if (!confirm(`Remove this ${type}?`)) return;

    try {
      await invoke("delete_highlight", { id });
      removeHighlightById(getChapterRoot(), id);
      await loadHighlights();
    } catch (err) {
      console.error("Failed to delete highlight:", err);
      alert("Could not remove highlight: " + sanitizeError(err));
    }
  });

  // ---------- TABLE OF CONTENTS ----------
  async function loadTableOfContents() {
    if (pdf) {
      const items = await pdf.outline().catch(() => []);
      tocList.replaceChildren();
      if (!items.length) {
        tocList.innerHTML = "<li class='empty-note'>This PDF has no table of contents.</li>";
        return;
      }
      for (const item of items) {
        const li = document.createElement("li");
        li.className = "list-item";
        li.textContent = item.label;
        li.addEventListener("click", async () => {
          await pdf?.goTo(item.page);
          unifiedSidebar.classList.add("sidebar-hidden");
        });
        tocList.append(li);
      }
      return;
    }
    try {
      const toc = await invoke("get_toc");
      tocList.innerHTML = "";

      if (!toc || toc.length === 0) {
        tocList.innerHTML = "<li class='empty-note'>No table of contents available.</li>";
        return;
      }

      toc.forEach((item) => {
        const li = document.createElement("li");
        li.className = "list-item";
        li.textContent = item.label || "Untitled Chapter";

        li.addEventListener("click", async () => {
          try {
            await jumpToChapter("goto_chapter", { path: item.content });
            unifiedSidebar.classList.add("sidebar-hidden");
          } catch (error) {
            alert("Could not load this chapter: " + sanitizeError(error));
          }
        });

        tocList.appendChild(li);
      });
    } catch (err) {
      console.error("Failed to load TOC:", err);
    }
  }

  // ---------- IN-BOOK SEARCH ----------
  // The backend scans every chapter's text; a result opens its chapter, finds the same
  // occurrence in the rendered text, turns to that page and selects the match.
  const bookSearchForm = $("book-search-form");
  const bookSearchInput = $("book-search-input");
  const bookSearchStatus = $("book-search-status");
  const bookSearchResults = $("book-search-results");
  let searchTimer = 0;
  let searchSeq = 0;
  let lastQuery = "";

  async function runBookSearch() {
    const query = bookSearchInput.value.trim();
    if (query === lastQuery) return;
    lastQuery = query;
    const seq = ++searchSeq;
    bookSearchResults.innerHTML = "";
    if (query.length < 2) {
      bookSearchStatus.textContent = query ? "Type at least two letters." : "";
      return;
    }
    bookSearchStatus.textContent = "Searching…";
    try {
      const hits = pdf
        ? (await pdf.search(query)).map((h) => ({ ...h, spine_index: h.page }))
        : await invoke("search_book", { query });
      if (seq !== searchSeq) return; // a newer search has started
      bookSearchStatus.textContent = hits.length === 0
        ? "No matches."
        : `${hits.length}${hits.length >= 200 ? "+" : ""} match${hits.length === 1 ? "" : "es"}`;
      const frag = document.createDocumentFragment();
      for (const hit of hits) {
        const chars = [...hit.snippet];
        const before = chars.slice(0, hit.match_start).join("");
        const match = chars.slice(hit.match_start, hit.match_end).join("");
        const after = chars.slice(hit.match_end).join("");
        const li = document.createElement("li");
        const btn = document.createElement("button");
        btn.type = "button";
        btn.innerHTML = `<small>${pdf ? "Page" : "Chapter"} ${hit.spine_index + 1}</small>${hit.match_start > 0 ? "…" : ""}${escapeHtml(before)}<mark>${escapeHtml(match)}</mark>${escapeHtml(after)}…`;
        btn.addEventListener("click", () => openSearchHit(hit, query));
        li.append(btn);
        frag.append(li);
      }
      bookSearchResults.append(frag);
    } catch (err) {
      if (seq !== searchSeq) return;
      bookSearchStatus.textContent = "Search failed: " + sanitizeError(err);
    }
  }

  bookSearchInput.addEventListener("input", () => {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(runBookSearch, 300);
  });
  bookSearchForm.addEventListener("submit", (e) => {
    e.preventDefault();
    clearTimeout(searchTimer);
    lastQuery = "";
    runBookSearch();
  });

  /** Finds the n-th case-insensitive occurrence of `query` in the rendered chapter as a Range.
   *  Text is collapsed the same way the backend collapses it, so occurrence counts line up. */
  function findOccurrence(root, query, n) {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
      acceptNode: (node) => (node.parentElement?.closest("style, script, title, head") ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT),
    });
    let text = "";
    const map = []; // map[i] = [node, offset] for each char of `text`
    let lastSpace = true;
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const v = node.nodeValue;
      for (let i = 0; i < v.length; i++) {
        const isSpace = /\s/.test(v[i]);
        if (isSpace && lastSpace) continue;
        text += isSpace ? " " : v[i];
        map.push([node, i]);
        lastSpace = isSpace;
      }
    }
    const hay = text.toLowerCase();
    const needle = query.toLowerCase().replace(/\s+/g, " ");
    let at = -1;
    let first = -1;
    for (let k = 0, from = 0; k <= n; k++) {
      at = hay.indexOf(needle, from);
      if (at < 0) break;
      if (first < 0) first = at;
      from = at + needle.length;
    }
    if (at < 0) at = first; // counts drifted (unusual markup): fall back to the first match
    if (at < 0) return null;
    const [startNode, startOff] = map[at];
    const [endNode, endOff] = map[at + needle.length - 1];
    const range = document.createRange();
    range.setStart(startNode, startOff);
    range.setEnd(endNode, endOff + 1);
    return range;
  }

  async function openSearchHit(hit, query) {
    if (pdf) {
      await pdf.goTo(hit.page);
      if (narrowScreen.matches) closeAllSidebars();
      return;
    }
    try {
      if (!chapterPos || chapterPos.index !== hit.spine_index) {
        await jumpToChapter("goto_chapter_by_index", { index: hit.spine_index });
      }
      const content = $("epub-content");
      const range = content && findOccurrence(content, query, hit.occurrence);
      if (!range) return;
      const rect = range.getBoundingClientRect();
      const areaLeft = readerArea.getBoundingClientRect().left;
      const x = rect.left - areaLeft + readerArea.scrollLeft;
      currentInternalPage = Math.max(0, Math.min(totalInternalPages - 1, Math.floor(x / readerArea.clientWidth)));
      updatePagePosition();
      const sel = window.getSelection();
      sel.removeAllRanges();
      sel.addRange(range);
      if (window.innerWidth < 760) closeAllSidebars(); // the panel covers the page on phones
    } catch (err) {
      console.error(err);
      alert("Could not open this result: " + sanitizeError(err));
    }
  }

  // Ctrl/Cmd+F opens the search panel while reading
  document.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "f" && document.body.classList.contains("is-reading")) {
      e.preventDefault();
      if (searchSidebar.classList.contains("sidebar-hidden")) toggleSidebar(searchSidebar, searchToggleBtn);
      requestAnimationFrame(() => { bookSearchInput.focus(); bookSearchInput.select(); });
    }
  });

  // ---------- BOOKMARKS ----------
  addBookmarkBtn.addEventListener("click", async () => {
    const label = prompt("Name this bookmark:", "My Bookmark");
    if (!label) return;
    try {
      await invoke("save_bookmark", { label, position: currentPosition() });
      await loadBookmarks();
      await refreshChapterState();
    } catch (err) {
      console.error(err);
      alert(sanitizeError(err));
    }
  });

  async function loadBookmarks() {
    try {
      const bookmarks = await invoke("get_bookmarks");
      bookmarksList.innerHTML = "";

      if (bookmarks.length === 0) {
        bookmarksList.innerHTML = "<li class='empty-note'>No bookmarks yet.</li>";
        return;
      }

      bookmarks.forEach((b) => {
        const li = document.createElement("li");
        li.className = "list-item";
        li.innerHTML = `<strong>${escapeHtml(b.label)}</strong><br><small>${Math.round((b.position || 0) * 100)}% into the chapter</small>`;

        li.addEventListener("click", async () => {
          try {
            if (!chapterPos || chapterPos.index !== b.spine_index) {
              await jumpToChapter("goto_chapter_by_index", { index: b.spine_index });
            }
            currentInternalPage = pageOfPosition(b.position);
            updatePagePosition();
          } catch (err) {
            alert("Could not load bookmark.");
          }
        });

        bookmarksList.appendChild(li);
      });
    } catch (err) {
      console.error("Failed to load bookmarks:", err);
    }
  }

  // ---------- JOURNAL ----------
  addJournalBtn.addEventListener("click", async () => {
    const content = prompt("Jot down your thoughts on this chapter:");
    if (!content) return;

    try {
      await invoke("save_journal", { content });
      await loadJournal();
    } catch (err) {
      console.error(err);
      alert(sanitizeError(err));
    }
  });

  async function loadJournal() {
    try {
      const entries = await invoke("get_journals");
      journalList.innerHTML = "";

      if (entries.length === 0) {
        journalList.innerHTML = "<p class='empty-note'>No journal entries yet.</p>";
        return;
      }

      entries.forEach((entry) => {
        const div = document.createElement("div");
        div.className = "journal-entry";

        const dateStr = entry.created_at
          ? new Date(entry.created_at).toLocaleString()
          : "Just now";

        div.innerHTML = `
          <span class="journal-entry-meta">Chapter ${escapeHtml(entry.spine_index)} • ${escapeHtml(dateStr)}</span>
          <div style="white-space: pre-wrap;">${escapeHtml(entry.content)}</div>
        `;

        div.addEventListener("click", async () => {
          try {
            await jumpToChapter("goto_chapter_by_index", { index: entry.spine_index });
          } catch (err) {
            console.error(err);
          }
        });

        journalList.appendChild(div);
      });
    } catch (err) {
      console.error("Failed to load journal:", err);
    }
  }

  // ---------- HIGHLIGHTS LIST ----------
  async function loadHighlights() {
    try {
      const highlights = await invoke("get_all_highlights");
      highlightsList.innerHTML = "";

      if (highlights.length === 0) {
        highlightsList.innerHTML = "<li class='empty-note'>No highlights yet.</li>";
        return;
      }

      highlights.forEach((h) => {
        const li = document.createElement("li");
        li.className = "list-item";
        li.style.borderLeft = `4px solid ${h.color}`;

        li.innerHTML = `
          <div style="font-size:0.9rem; margin-bottom:4px; display:-webkit-box; -webkit-line-clamp:3; -webkit-box-orient:vertical; overflow:hidden; line-height:1.4;">
            "${escapeHtml(h.text_content)}"
          </div>
          <small>Chapter Index: ${escapeHtml(h.spine_index)}</small>
        `;

        li.addEventListener("click", async () => {
          try {
            await jumpToChapter("goto_chapter_by_index", { index: h.spine_index });
          } catch (err) {
            console.error(err);
          }
        });

        highlightsList.appendChild(li);
      });
    } catch (err) {
      console.error("Failed to load highlights:", err);
    }
  }

  // ---------- DICTIONARY ----------
  let lookupId = 0; // only the most recent lookup may update the popup
  let dictRange = null; // the word the card is about (for its Highlight / Copy actions)

  async function showDefinition(word, range) {
    dictRange = range.cloneRange();
    dictWord.textContent = word;
    dictPhonetic.textContent = "";
    dictMeaning.replaceChildren(createLeafLoader({ size: 22, label: "Searching…", showLabel: true }));
    placePopup(dictPopup, range.getBoundingClientRect());

    const thisLookup = ++lookupId;
    try {
      let usePack = true;
      try { usePack = localStorage.getItem("dict-use-pack") !== "off"; } catch {}
      const entries = await withMinDuration(invoke("lookup_word", { word, usePack }), LOADER_MIN_MS.dictionary);
      if (thisLookup !== lookupId) return;
      dictPhonetic.textContent = "Offline dictionary";

      let html = "";
      let formOf = null;
      let source = null;
      const SOURCES = { wiktionary: "Wiktionary", wordnet: "Modern · Open English WordNet", webster: "Webster's 1913" };
      const SHOWN_SENSES = 4; // more sit behind "More meanings"
      entries.forEach((entry) => {
        // Entries reached through a base word: "ran — past tense of run"
        if ((entry.form_of || null) !== formOf) {
          formOf = entry.form_of || null;
          source = null;
          const [label, base] = (formOf || "").split(/ of (?=[^ ]+$)/);
          if (formOf) html += `<div class="dict-form"><em>${escapeHtml(word)}</em> — ${escapeHtml(label)} of <strong>${escapeHtml(base || entry.word.toLowerCase())}</strong></div>`;
        }
        if (entry.source !== source) {
          source = entry.source;
          html += `<div class="dict-src">${escapeHtml(SOURCES[source] || source)}</div>`;
        }
        html += `<div class="dict-pos">${escapeHtml(entry.pos)}</div>`;
        const defs = entry.definitions.map((def) => `<div class="dict-def">${escapeHtml(def)}</div>`);
        html += defs.slice(0, SHOWN_SENSES).join("");
        if (defs.length > SHOWN_SENSES) {
          html += `<details class="dict-more"><summary>More meanings (${defs.length - SHOWN_SENSES})</summary>${defs.slice(SHOWN_SENSES).join("")}</details>`;
        }
        if (entry.synonyms?.length) {
          html += `<div class="dict-syn"><span>Synonyms:</span> ${entry.synonyms.map(escapeHtml).join(", ")}</div>`;
        }
      });
      dictMeaning.innerHTML = html;
    } catch (err) {
      if (thisLookup !== lookupId) return;
      dictPhonetic.textContent = "";
      dictMeaning.innerHTML = `<div class="dict-def"><em>${escapeHtml(sanitizeError(err))}</em></div>`;
    }
    // Re-place once the definitions have changed the card's height
    if (dictPopup.style.display === "flex") placePopup(dictPopup, dictRange.getBoundingClientRect());
  }

  // Double-click a word: the definition card only (the selection bar stays out of the way)
  readerArea.addEventListener("dblclick", () => {
    const selection = window.getSelection();
    if (!selection || selection.rangeCount === 0) return;
    const word = singleWord(selection.toString());
    if (!word) return;
    suppressBarUntil = Date.now() + 600;
    hidePopup(highlightPopup);
    showDefinition(word, selection.getRangeAt(0));
  });

  dictPopup.addEventListener("click", async (e) => {
    const btn = e.target.closest("button[data-action]");
    if (!btn || !dictRange) return;
    const range = dictRange;
    hidePopup(dictPopup);
    if (btn.dataset.action === "highlight") await saveAnnotation(range, "highlight");
    if (btn.dataset.action === "copy") await copyText(range.toString());
    clearSelection();
    dictRange = null;
  });

  // ---------- LITERATURE SETTINGS ----------
  const fontFamilySelector = $("font-family-selector");
  const fontDecreaseBtn = $("font-decrease");
  const fontIncreaseBtn = $("font-increase");
  const fontSizeDisplay = $("font-size-display");
  const lineSpacingSelector = $("line-spacing-selector");
  const textAlignSelector = $("text-align-selector");
  const marginDecreaseBtn = $("margin-decrease");
  const marginIncreaseBtn = $("margin-increase");
  const marginDisplay = $("margin-display");

  const rootStyle = document.documentElement.style;

  // Font size: "original" or a number of px
  const storedSize = localStorage.getItem("reader-font-size");
  let currentFontSize = storedSize && storedSize !== "original" ? parseInt(storedSize, 10) : "original";
  let currentMargin = parseInt(localStorage.getItem("reader-margin"), 10) || 5;

  function applyFontSize() {
    if (currentFontSize === "original") {
      rootStyle.setProperty("--base-font-size", "inherit");
      fontSizeDisplay.textContent = "Original";
    } else {
      rootStyle.setProperty("--base-font-size", `${currentFontSize}px`);
      fontSizeDisplay.textContent = `${currentFontSize}px`;
    }
    localStorage.setItem("reader-font-size", currentFontSize);
    setTimeout(recalculatePagination, 50);
  }

  fontDecreaseBtn.addEventListener("click", () => {
    if (currentFontSize === "original") currentFontSize = 18;
    else if (currentFontSize > 10) currentFontSize -= 2;
    else currentFontSize = "original";
    applyFontSize();
  });

  fontIncreaseBtn.addEventListener("click", () => {
    if (currentFontSize === "original") currentFontSize = 18;
    else if (currentFontSize < 40) currentFontSize += 2;
    applyFontSize();
  });

  function applyFontFamily(fontFamily) {
    // All reading fonts are bundled with the app (fonts.js); nothing is fetched online
    if (fontFamily !== "original") {
      rootStyle.setProperty("--base-font-family", fontFamily);
    } else {
      rootStyle.setProperty("--base-font-family", "inherit");
    }
    // Some options are a variable font with an axis switched on (Recursive Mono = MONO 1)
    const option = [...fontFamilySelector.options].find((o) => o.value === fontFamily);
    rootStyle.setProperty("--base-font-variation", option?.dataset.variation || "normal");
    setTimeout(recalculatePagination, 50);
  }

  function applyLineSpacing(spacing) {
    rootStyle.setProperty("--line-height", spacing === "original" ? "inherit" : spacing);
    setTimeout(recalculatePagination, 50);
  }

  function applyTextAlign(align) {
    rootStyle.setProperty("--text-align", align === "original" ? "inherit" : align);
  }

  function applyMargin() {
    rootStyle.setProperty("--margin-horizontal", `${currentMargin}vw`);
    marginDisplay.textContent = `${currentMargin}%`;
    localStorage.setItem("reader-margin", currentMargin);
    setTimeout(recalculatePagination, 50);
  }

  fontFamilySelector.addEventListener("change", (e) => {
    applyFontFamily(e.target.value);
    localStorage.setItem("reader-font-family", e.target.value);
  });

  lineSpacingSelector.addEventListener("change", (e) => {
    applyLineSpacing(e.target.value);
    localStorage.setItem("reader-line-spacing", e.target.value);
  });

  textAlignSelector.addEventListener("change", (e) => {
    applyTextAlign(e.target.value);
    localStorage.setItem("reader-text-align", e.target.value);
  });

  // Page view: auto (two pages when the reader is >= 1000px wide), one page, or two pages
  const PAGE_VIEWS = ["auto", "single", "spread"];
  function applyPageView(view) {
    if (!PAGE_VIEWS.includes(view)) view = "auto";
    PAGE_VIEWS.forEach((v) => document.body.classList.toggle(`page-view-${v}`, v === view));
    const radio = document.querySelector(`input[name="page-view"][value="${view}"]`);
    if (radio) radio.checked = true;
    try { localStorage.setItem("reader-page-view", view); } catch { /* ignore */ }
    requestAnimationFrame(recalculatePagination);
  }
  document.querySelectorAll('input[name="page-view"]').forEach((r) =>
    r.addEventListener("change", () => applyPageView(r.value))
  );
  applyPageView(localStorage.getItem("reader-page-view") || "auto");

  // Top & bottom margins (px)
  const vmarginDisplay = $("vmargin-display");
  let currentVMargin = parseInt(localStorage.getItem("reader-margin-vertical"), 10) || 40;
  function applyVMargin() {
    rootStyle.setProperty("--margin-vertical", `${currentVMargin}px`);
    vmarginDisplay.textContent = `${currentVMargin}px`;
    localStorage.setItem("reader-margin-vertical", currentVMargin);
    setTimeout(recalculatePagination, 50);
  }
  $("vmargin-decrease").addEventListener("click", () => {
    if (currentVMargin > 8) { currentVMargin -= 8; applyVMargin(); }
  });
  $("vmargin-increase").addEventListener("click", () => {
    if (currentVMargin < 120) { currentVMargin += 8; applyVMargin(); }
  });
  applyVMargin();

  marginDecreaseBtn.addEventListener("click", () => {
    if (currentMargin > 1) { currentMargin -= 1; applyMargin(); }
  });

  marginIncreaseBtn.addEventListener("click", () => {
    if (currentMargin < 30) { currentMargin += 1; applyMargin(); }
  });

  // Restore saved settings
  // Settings saved before the fonts were bundled used the Google Fonts family names
  const LEGACY_FONT_VALUES = {
    "'Merriweather', serif": "'Merriweather Variable', serif",
    "'Lora', serif": "'Lora Variable', serif",
    "'Open Sans', sans-serif": "'Open Sans Variable', sans-serif",
    "'Lexend', sans-serif": "'Lexend Variable', sans-serif",
    // Georgia was a system font (missing on Linux and many devices); it's no longer offered
    "Georgia, serif": "original",
  };
  let savedFontFamily = localStorage.getItem("reader-font-family") || "original";
  if (LEGACY_FONT_VALUES[savedFontFamily]) {
    savedFontFamily = LEGACY_FONT_VALUES[savedFontFamily];
    localStorage.setItem("reader-font-family", savedFontFamily);
  }
  // Unknown value (e.g. from an old backup): fall back to the default rather than a blank menu
  if (![...fontFamilySelector.options].some((o) => o.value === savedFontFamily)) savedFontFamily = "original";
  fontFamilySelector.value = savedFontFamily;
  applyFontFamily(savedFontFamily);

  const savedLineSpacing = localStorage.getItem("reader-line-spacing") || "original";
  lineSpacingSelector.value = savedLineSpacing;
  applyLineSpacing(savedLineSpacing);

  const savedTextAlign = localStorage.getItem("reader-text-align") || "original";
  textAlignSelector.value = savedTextAlign;
  applyTextAlign(savedTextAlign);

  // Themed dropdowns (after saved values are restored, so they show the right choice)
  [fontFamilySelector, lineSpacingSelector, textAlignSelector].forEach(enhanceSelect);

  applyFontSize();
  applyMargin();

  // ---------- READING STATS ----------
  const statsToggleBtn = $("stats-toggle-btn");
  const statsModal = $("stats-modal");
  const closeStatsBtn = $("close-stats-btn");

  statsToggleBtn.addEventListener("click", async () => {
    try {
      await flushPageTurns(); // include unsaved turns in the stats
      const stats = await invoke("get_reading_stats");

      const totalMinutes = Math.floor(stats.total_seconds / 60);
      const hours = Math.floor(totalMinutes / 60);
      const remainingMinutes = totalMinutes % 60;

      let timeDisplay = "0m";
      if (hours > 0) timeDisplay = `${hours}h ${remainingMinutes}m`;
      else if (remainingMinutes > 0) timeDisplay = `${remainingMinutes}m`;
      else if (stats.total_seconds > 0) timeDisplay = "< 1m";

      $("stat-time").textContent = timeDisplay;
      $("stat-pages").textContent = stats.total_pages || 0;
      $("stat-sessions").textContent = stats.total_sessions || 0;
      $("stat-bookmarks").textContent = stats.total_bookmarks || 0;
      $("stat-highlights").textContent = stats.total_highlights || 0;
      $("stat-notes").textContent = stats.total_notes || 0;

      openDialog(statsModal, { onEscape: closeStats, initialFocus: closeStatsBtn });
    } catch (err) {
      console.error(err);
      alert("Could not load stats: " + sanitizeError(err));
    }
  });

  function closeStats() { closeDialog(statsModal); }
  closeStatsBtn.addEventListener("click", closeStats);
  window.addEventListener("click", (e) => {
    if (e.target === statsModal) closeStats();
  });

  // --- BACKUP & RESTORE ENGINE --- //
  const exportBtn = document.getElementById("export-backup-btn");
  const importBtn = document.getElementById("import-backup-btn");

  if (exportBtn && importBtn) {
    exportBtn.addEventListener("click", async () => {
      try {
        const targetPath = await save({
          filters: [{ name: "Lizard Backup", extensions: ["lizardbak"] }],
          defaultPath: "MyLibraryBackup.lizardbak"
        });

        if (targetPath) {
          const restoreExportBtn = setButtonBusy(exportBtn, "Backing up…");
          
          // User settings from localStorage (one shared list for export and restore)
          const config = { backup_version: BACKUP_VERSION };
          for (const key of BACKUP_PREF_KEYS) {
            try { config[key] = localStorage.getItem(key); } catch { config[key] = null; }
          }

          try {
            await withMinDuration(invoke("create_backup", {
              targetPath: targetPath,
              configJson: JSON.stringify(config)
            }), LOADER_MIN_MS.backup);
          } finally {
            restoreExportBtn();
          }
          alert("Backup successfully packaged and saved!");
        }
      } catch (err) {
        console.error(err);
        alert("Export failed: " + sanitizeError(err));
      }
    });

    importBtn.addEventListener("click", async () => {
      try {
        const sourcePath = await open({
          multiple: false,
          filters: [{ name: "Lizard Backup", extensions: ["lizardbak"] }]
        });

        if (sourcePath) {
          if (!confirm("This will overwrite your current library and settings. Are you sure you want to proceed?")) return;
          
          const restoreImportBtn = setButtonBusy(importBtn, "Restoring…");
          let configStr;
          try {
            configStr = await withMinDuration(invoke("import_backup", { archivePath: sourcePath }), LOADER_MIN_MS.backup);
          } finally {
            restoreImportBtn();
          }
          const config = JSON.parse(configStr);

          // Restore settings: only known keys, as strings (the file is untrusted input).
          // Older backups (no backup_version) may carry obsolete keys; they're skipped.
          for (const key of BACKUP_PREF_KEYS) {
            const value = config?.[key];
            if (typeof value === "string") {
              try { localStorage.setItem(key, value); } catch {}
            }
          }

          alert("Backup successfully restored! The app will now reload.");
          window.location.reload();
        }
      } catch (err) {
        console.error(err);
        alert("Import failed: " + sanitizeError(err));
      }
    });
  }

  // --- DICTIONARY PACK (optional, e.g. English Wiktionary; Settings → Dictionary) --- //
  {
    const status = $("dict-pack-status");
    const addBtn = $("dict-pack-add-btn");
    const removeBtn = $("dict-pack-remove-btn");
    const useRow = $("dict-pack-use-row");
    const useToggle = $("dict-pack-toggle");
    try { useToggle.checked = localStorage.getItem("dict-use-pack") !== "off"; } catch {}
    useToggle.addEventListener("change", () => {
      try { localStorage.setItem("dict-use-pack", useToggle.checked ? "on" : "off"); } catch {}
    });

    const show = (info) => {
      status.textContent = info
        ? `${info.name}: ${info.entries.toLocaleString()} entries, ${info.size_mb.toLocaleString()} MB. ${info.licence}`
        : "No dictionary pack added.";
      useRow.hidden = removeBtn.hidden = !info;
    };
    // The pack opens in the background at startup; ask again shortly in case it wasn't ready
    const refresh = () => invoke("dictionary_pack_info").then(show).catch(() => show(null));
    refresh();
    setTimeout(refresh, 4000);

    addBtn.addEventListener("click", async () => {
      try {
        // Android's picker filters by file type, which it doesn't know for .lizdict: show all
        const path = await open(window.LizardAndroid
          ? { multiple: false }
          : { multiple: false, filters: [{ name: "Lizard dictionary pack", extensions: ["lizdict"] }] });
        if (!path) return;
        const restore = setButtonBusy(addBtn, "Adding…");
        try {
          show(await invoke("install_dictionary_pack", { path }));
        } finally {
          restore();
        }
      } catch (err) {
        alert("Couldn't add the dictionary pack: " + sanitizeError(err));
      }
    });

    removeBtn.addEventListener("click", async () => {
      if (!confirm("Remove the dictionary pack? Lookups will use the built-in dictionary.")) return;
      try {
        await invoke("remove_dictionary_pack");
        show(null);
      } catch (err) {
        alert(sanitizeError(err));
      }
    });
  }

  // ---------- SWIPE / TAP NAVIGATION ----------
  swipeEngine = createSwipeEngine({
    readerArea,
    hooks: {
      canGoNext: () => true,
      canGoPrev: () => true,
      advance: async () => {
        try { await advancePage(); } catch (error) { console.warn(error); }
      },
      retreat: async () => {
        try { await retreatPage(); } catch (error) { console.warn(error); }
      },
      getPageWidth: () => readerArea.clientWidth,
    },
  });

  pageSlider.addEventListener("input", (e) => {
    if (pdf) { pdf.goTo(parseInt(e.target.value, 10)); return; }
    currentInternalPage = parseInt(e.target.value, 10);
    updatePagePosition();
  });

    // ---------- KEYBOARD NAVIGATION ----------
  let keyNavBusy = false; // prevents overlapping turns when a key is held down

  function isTypingTarget(el) {
    if (!el) return false;
    const tag = el.tagName;
    return (
      tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" ||
      el.isContentEditable
    );
  }

  function readerIsActive() {
    return readerContainer.style.display !== "none";
  }

  document.addEventListener("keydown", async (e) => {
    // Don't hijack shortcuts, typing, or the library view
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    if (isTypingTarget(e.target)) return;
    if (!readerIsActive()) return;
    if (statsModal.style.display === "flex") return;
    if (isWizardOpen()) return;
    if (!pdf && !document.getElementById("epub-content")) return;

    // Don't turn pages while the user is selecting text with Shift+Arrow
    if (e.shiftKey) return;

    let action = null;
    switch (e.key) {
      case "ArrowRight":
      case "PageDown":
        action = () => advancePage();
        break;
      case "ArrowLeft":
      case "PageUp":
        action = () => retreatPage();
        break;
      case "ArrowDown":
        action = () => jumpToChapter("next_chapter");
        break;
      case "ArrowUp":
        action = () => jumpToChapter("previous_chapter");
        break;
      case "Escape":
        closeAllSidebars();
        return;
      default:
        return;
    }

    e.preventDefault(); // stop the browser from scrolling the container natively
    if (keyNavBusy) return;
    keyNavBusy = true;
    try {
      await action();
    } catch (err) {
      console.warn("Key navigation:", err); // chapter boundary / end of book
    } finally {
      keyNavBusy = false;
    }
  });
  // ---------- SETTINGS TOGGLES ----------
  const tapToggle = $("tap-to-turn-toggle");
  if (tapToggle) {
    tapToggle.checked = swipeEngine.getTapEnabled();
    tapToggle.addEventListener("change", (e) => swipeEngine.setTapEnabled(e.target.checked));
  }

  // ---------- VOLUME BUTTONS (Android) ----------
  // MainActivity consumes the volume keys only while the page says so (a book is open and
  // the setting is on), and calls window.lizardVolumeKey("up" | "down").
  // Default: Volume up = next page, Volume down = previous; "swap" reverses that.
  if (window.LizardAndroid) {
    const readPref = (key, fallback) => { try { return localStorage.getItem(key) ?? fallback; } catch { return fallback; } };
    const writePref = (key, value) => { try { localStorage.setItem(key, value); } catch {} };
    const volumeToggle = $("volume-keys-toggle");
    const swapToggle = $("volume-swap-toggle");
    document.querySelectorAll(".android-only").forEach((el) => { el.hidden = false; });
    volumeToggle.checked = readPref("reader-volume-keys", "on") === "on";
    swapToggle.checked = readPref("reader-volume-swap", "off") === "on";
    swapToggle.disabled = !volumeToggle.checked;

    const syncVolumeKeys = () => {
      const reading = document.body.classList.contains("is-reading");
      try { window.LizardAndroid.setVolumeKeys(volumeToggle.checked && reading); } catch {}
    };
    volumeToggle.addEventListener("change", () => {
      writePref("reader-volume-keys", volumeToggle.checked ? "on" : "off");
      swapToggle.disabled = !volumeToggle.checked;
      syncVolumeKeys();
    });
    swapToggle.addEventListener("change", () => writePref("reader-volume-swap", swapToggle.checked ? "on" : "off"));
    new MutationObserver(syncVolumeKeys).observe(document.body, { attributes: true, attributeFilter: ["class"] });
    syncVolumeKeys();

    window.lizardVolumeKey = async (dir) => {
      if (!readerIsActive() || (!pdf && !document.getElementById("epub-content"))) return;
      if (keyNavBusy) return;
      const next = (dir === "up") !== swapToggle.checked;
      keyNavBusy = true;
      try {
        await (next ? advancePage() : retreatPage());
      } catch (err) {
        console.warn("Volume key navigation:", err); // chapter boundary / end of book
      } finally {
        keyNavBusy = false;
      }
    };
  }
});