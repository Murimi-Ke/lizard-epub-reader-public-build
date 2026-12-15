// Offline Help & shortcuts: everything ships with the app, nothing is fetched.
// Opens from the toolbar "?" button, Settings → Help & shortcuts, F1, or "?".
import { openDialog, closeDialog, isDialogOpen } from "./dialog.js";
import { getVersion } from "@tauri-apps/api/app";
import { iconHTML } from "./icons.js";
import { LEAF_SIMPLE } from "./brand.js";
import { uniqueLeaf } from "./loader.js";

const k = (...keys) => keys.map((key) => `<kbd>${key}</kbd>`).join(" ");
const leaf = () => `<span class="icon help-leaf" aria-hidden="true">${uniqueLeaf(LEAF_SIMPLE)}</span>`;
const tool = (icon, name, text) =>
  `<li class="help-tool">${icon === "leaf" ? leaf() : iconHTML(icon)}<div><strong>${name}</strong><span>${text}</span></div></li>`;

// Each section: [id, title, html]. Keep wording short and task-first.
const SECTIONS = [
  ["start", "Getting started", `
    <ol>
      <li>Click <strong>Add New Book</strong> in the Library and choose a book: <code>.epub</code>, <code>.pdf</code>, <code>.mobi</code> or <code>.azw3</code> (Kindle books must be DRM-free). On a computer Lizard opens the file where it is, so leave it in place; on Android it keeps its own copy.</li>
      <li>Click a book's cover to open it. Lizard reopens each book at the chapter you were reading.</li>
      <li>Use the <strong>search box</strong> in the Library to filter books by title or author.</li>
    </ol>
    <p>Everything (books, highlights, notes, bookmarks, the dictionary and fonts) works offline. Nothing is sent anywhere.</p>`],

  ["toolbar", "The toolbar", `
    <p>Hover over any button to see its name. While a book is open, the toolbar reads from left to right:</p>
    <ul class="help-tools">
      ${tool("leaf", "Library", "Go back to your books.")}
      ${tool("contents", "Contents", "The book's table of contents. Click a chapter to jump to it.")}
      ${tool("note", "Notes &amp; highlights", "Your highlights, underlines, bookmarks and journal notes for this book.")}
      ${tool("bookmark", "Bookmark", "Bookmarks the page you're on. It fills in when this page is bookmarked; click again to remove it.")}
      ${tool("contents", "Chapter title (centre)", "Shows where you are. Click it to open the contents.")}
      ${tool("search", "Search", `Finds a word or phrase anywhere in the book (${k("Ctrl", "F")}).`)}
      ${tool("text", "Text &amp; spacing", "Font, text size, line spacing and alignment.")}
      ${tool("layout", "Page &amp; layout", "One or two pages, side margins, and top and bottom margins.")}
      ${tool("settings", "Settings", "Themes, page-turn options, backup and restore, and this help.")}
      ${tool("help", "Help", `This page (${k("F1")} or ${k("?")}).`)}
    </ul>`],

  ["reading", "Reading and turning pages", `
    <ul>
      <li><strong>Turn pages</strong> with ${k("→")} / ${k("←")} (or ${k("PageDown")} / ${k("PageUp")}), by swiping, by dragging the slider at the bottom, or by clicking the narrow strip at the left or right edge of the page.</li>
      <li><strong>Jump chapters</strong> with ${k("↓")} / ${k("↑")}, or use Contents.</li>
      <li>The <strong>footer</strong> shows <em>Page 3/12 (Chapter) · 30%</em>: the page within this chapter, then how far you are through the whole book (approximate).</li>
      <li><strong>Page view</strong> (in Page &amp; layout): <em>Auto</em> shows two pages side by side when the window is wide enough; <em>One page</em> and <em>Two pages</em> fix it.</li>
      <li>Edge clicks can be switched off in Settings → Reading.</li>
    </ul>`],

  ["highlights", "Highlights, underlines and notes", `
    <ol>
      <li><strong>Drag across text</strong> to select it. A small bar appears with <strong>Highlight</strong>, <strong>Underline</strong>, <strong>Define</strong> and <strong>Copy</strong>.</li>
      <li>The <strong>colour dot</strong> picks the colour; your last colour is remembered.</li>
      <li><strong>Click a highlight</strong> to remove it (you'll be asked to confirm).</li>
      <li>Every highlight and underline appears under <strong>Notes &amp; highlights → Highlights</strong>. Click one to go to its chapter.</li>
      <li><strong>Journal notes</strong>: open Notes &amp; highlights → <em>Add Journal Entry</em> to write a note tied to the current chapter.</li>
    </ol>`],

  ["dictionary", "Dictionary", `
    <ul>
      <li><strong>Double-click a word</strong> to see its definition. Only the definition card opens, not the selection bar.</li>
      <li>From the card you can also highlight or copy the word.</li>
      <li>Each word shows <strong>modern</strong> meanings with examples and synonyms (Open English WordNet), then the classic <strong>Webster's 1913</strong> entry. Long entries fold extra meanings under <em>More meanings</em>.</li>
      <li><strong>Dictionary pack:</strong> for far more words (slang, technical and recent terms), add an English Wiktionary pack (a <code>.lizdict</code> file) in <em>Settings → Dictionary</em>. Lizard copies it into its own storage and checks it before use; you can switch it off or remove it there. Wiktionary content is by Wiktionary contributors under CC BY-SA 4.0.</li>
      <li>It recognises word forms: <em>ran</em>, <em>mice</em> or <em>stopped</em> also show the entry for <em>run</em>, <em>mouse</em> or <em>stop</em>.</li>
      <li>The dictionary is built into the app and works fully offline.</li>
    </ul>`],

  ["bookmarks", "Bookmarks", `
    <ul>
      <li>Click the <strong>bookmark</strong> button to mark the page you're on. The bookmark is named after the chapter.</li>
      <li>Find all bookmarks under <strong>Notes &amp; highlights → Bookmarks</strong>. Click one to return to that page.</li>
      <li>A bookmark remembers how far into the chapter it is. If you later change the font size, margins or page view, it opens the closest page.</li>
    </ul>`],

  ["search", "Searching the book", `
    <ul>
      <li>Press ${k("Ctrl", "F")} (${k("⌘", "F")} on a Mac) or click <strong>Search</strong>, then type at least two letters.</li>
      <li>Results show the chapter and the surrounding text, with up to 200 matches. Click one to jump to the page; the match is selected for you.</li>
    </ul>`],

  ["appearance", "Themes, fonts and layout", `
    <ul>
      <li><strong>Themes</strong> (Settings → Appearance): Lichen, Sepia and Night rock are built in. <em>Create theme</em> lets you design your own, and you can edit or delete it later.</li>
      <li><strong>Fonts</strong> (Text &amp; spacing) are grouped into Serif, Sans-serif, Easy reading, Calligraphy &amp; handwriting, and Monospace. Each option is previewed in its own font. <em>Original</em> uses the book's own font.</li>
      <li><strong>Size, line spacing and alignment</strong> are in Text &amp; spacing; <strong>margins and page view</strong> are in Page &amp; layout.</li>
    </ul>`],

  ["data", "Your data and backups", `
    <ul>
      <li>Your library, highlights, notes, bookmarks and reading stats are stored on this device only.</li>
      <li><strong>Back up</strong> (Settings → Your data) saves one file containing your library, books, highlights, notes, bookmarks and settings.</li>
      <li><strong>Restore</strong> loads a backup file. It <em>replaces</em> your current library and settings, so you'll be asked to confirm first.</li>
      <li><strong>Reading stats</strong> (Notes &amp; highlights → <em>View Stats</em>) show your time spent reading and pages turned.</li>
    </ul>`],

  ["shortcuts", "Keyboard and touch shortcuts", `
    <table class="help-shortcuts">
      <thead><tr><th scope="col">Action</th><th scope="col">Keyboard</th><th scope="col">Mouse / touch</th></tr></thead>
      <tbody>
        <tr><td>Next / previous page</td><td>${k("→")} / ${k("←")}, ${k("PageDown")} / ${k("PageUp")}</td><td>Swipe, or click the page edge</td></tr>
        <tr><td>Next / previous chapter</td><td>${k("↓")} / ${k("↑")}</td><td>Contents</td></tr>
        <tr><td>Search this book</td><td>${k("Ctrl", "F")} / ${k("⌘", "F")}</td><td>Search button</td></tr>
        <tr><td>Define a word</td><td>—</td><td>Double-click the word</td></tr>
        <tr><td>Highlight or underline</td><td>—</td><td>Drag-select, then use the bar</td></tr>
        <tr><td>Close a panel, popup or dialog</td><td>${k("Esc")}</td><td>Click outside it</td></tr>
        <tr><td>Open this help</td><td>${k("F1")} or ${k("?")}</td><td>Help button</td></tr>
        <tr><td>Switch sidebar tabs</td><td>${k("←")} / ${k("→")} on a tab</td><td>Click the tab</td></tr>
        <tr><td>Dropdown menus</td><td>${k("↑")} ${k("↓")} ${k("Home")} ${k("End")}, type to jump, ${k("Enter")}</td><td>Click</td></tr>
        <tr><td>Move between controls</td><td>${k("Tab")} / ${k("Shift", "Tab")}</td><td>—</td></tr>
      </tbody>
    </table>`],

  ["formats", "Book formats", `
    <ul>
      <li><strong>EPUB</strong>: the full experience: themes, fonts, spacing, highlights, notes, dictionary and search.</li>
      <li><strong>MOBI and AZW3</strong> (Kindle): converted to EPUB when you add them, then read just like EPUB. Copy-protected (DRM) Kindle books can't be opened.</li>
      <li><strong>PDF</strong>: shown as real pages. Swipe, use the arrow or volume keys, or drag the slider to turn pages; pinch or double-tap to zoom. Bookmarks, notes, search, progress and reviews work; fonts, spacing, highlights and the dictionary don't, because PDF pages have a fixed layout. Dark themes soften bright pages.</li>
    </ul>`],

  ["finishing", "Finishing a book", `
    <ul>
      <li>When you reach the last page, or choose <strong>Mark as completed</strong> (in the ⋯ menu on phones, or in Contents on a computer), Lizard asks for a quick review: a star rating, a genre, tags and your thoughts. Everything is optional and stays on your device.</li>
      <li>Your Library is split into <strong>In progress</strong>, <strong>Not started</strong> and <strong>Completed</strong>. Tap a section's name to fold it away.</li>
      <li><strong>Long-press</strong> a cover (phones) or <strong>right-click</strong> it (computers) for details: change the rating, add or remove tags, edit the review, or mark the book completed or not.</li>
      <li>You can change a review at any time. Reviews are included in Lizard backups.</li>
      <li>To remove a book (for example one added by mistake), open its details and choose <strong>Remove from library</strong>. Its bookmarks, highlights, notes, review and stats are deleted too.</li>
      <li>The Library search also finds books by genre and tag.</li>
    </ul>`],

  ["faq", "Troubleshooting", `
    <dl class="help-faq">
      <dt>A book won't open.</dt>
      <dd>Lizard reads standard <code>.epub</code> files. Books with DRM (copy protection) from some stores can't be opened.</dd>
      <dt>The text looks odd or too small.</dt>
      <dd>Try another font in Text &amp; spacing, or choose <em>Original</em> to use the book's own styling. Text size and spacing apply to every book.</dd>
      <dt>Pages look cut off after resizing the window.</dt>
      <dd>Turn the page once, or reopen the chapter from Contents, and the layout recalculates.</dd>
      <dt>A bookmark opens a page or so away.</dt>
      <dd>This happens after the font size, margins or page view change. Bookmarks remember a position in the chapter, not a fixed page number.</dd>
    </dl>`],

  ["about", "About &amp; licences", `
    <p><strong>Lizard</strong> <span class="help-version"></span>: an offline EPUB reader. Copyright © 2026 Victor Murimi.</p>
    <p>Lizard is free software, released under the <strong>GNU General Public License, version 3</strong>.
      You may use, study, share and modify it under that licence. It comes with no warranty.</p>
    <p>Source code: <code class="help-source">https://github.com/Murimi-Ke/lizard-epub-reader</code></p>
    <p>Lizard is built with open-source fonts, icons and libraries; their licences are listed in full below.</p>
    <p>Dictionary: Webster's Revised Unabridged Dictionary (1913, public domain); modern definitions and synonyms from <strong>Open English WordNet</strong> (2025 edition, <code class="help-source">https://github.com/globalwordnet/english-wordnet</code>), used under CC BY 4.0 and converted for Lizard; word forms from AGID (Kevin Atkinson) and WordNet 3.1 (Princeton University).</p>
    <p>Leaf illustration by <strong>Icons 8 Ouch!</strong> (<code class="help-source">https://icons8.com/illustrations/author/zD2oqC8lLBBA</code>), used under the Icons8 licence.</p>
    <div class="help-license-actions">
      <button type="button" class="lit-btn" data-license="gpl-3.0.txt">GNU GPL v3 licence</button>
      <button type="button" class="lit-btn" data-license="third-party-licenses.txt">Third-party licences</button>
    </div>
    <pre class="help-license" hidden tabindex="0" aria-label="Licence text"></pre>`],
];

let built = false;
let overlay, body, filterInput, emptyNote, tocLinks, sections, tocSelect;

function build() {
  overlay = document.getElementById("help-modal");
  body = overlay.querySelector(".help-body");
  const toc = overlay.querySelector(".help-toc");
  tocSelect = overlay.querySelector("#help-toc-select");

  body.innerHTML = SECTIONS.map(([id, title, html]) =>
    `<section class="help-section" id="help-${id}" aria-labelledby="help-${id}-title"><h3 id="help-${id}-title">${title}</h3>${html}</section>`
  ).join("") + `<p class="help-empty" hidden>No help topics match. Try another word.</p>`;
  toc.innerHTML = SECTIONS.map(([id, title]) => `<a href="#help-${id}" data-id="${id}">${title}</a>`).join("");
  tocSelect.innerHTML = SECTIONS.map(([id, title]) => `<option value="${id}">${title}</option>`).join("");

  // About: app version, and licence texts loaded on demand from the bundled files
  getVersion().then((v) => { body.querySelector(".help-version").textContent = `v${v}`; }).catch(() => {});
  const licenseBox = body.querySelector(".help-license");
  body.querySelectorAll("[data-license]").forEach((btn) => btn.addEventListener("click", async () => {
    try {
      const res = await fetch(`/${btn.dataset.license}`);
      // Reflow hard-wrapped paragraphs so the text fits narrow screens
      licenseBox.textContent = (await res.text()).replace(/([^\n])\n(?=[^\n])/g, "$1 ").replace(/ {2,}/g, " ");
    } catch {
      licenseBox.textContent = "Could not load the licence text.";
    }
    licenseBox.hidden = false;
    licenseBox.scrollTop = 0;
    licenseBox.focus();
  }));

  sections = [...body.querySelectorAll(".help-section")];
  tocLinks = [...toc.querySelectorAll("a")];
  emptyNote = body.querySelector(".help-empty");
  filterInput = overlay.querySelector("#help-filter");

  const goTo = (id) => {
    const el = document.getElementById(`help-${id}`);
    if (!el || el.hidden) return;
    el.scrollIntoView({ block: "start", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
    setCurrent(id);
  };
  tocLinks.forEach((a) => a.addEventListener("click", (e) => { e.preventDefault(); goTo(a.dataset.id); }));
  tocSelect.addEventListener("change", () => goTo(tocSelect.value));

  // Filter: hide sections that don't mention every typed word
  filterInput.addEventListener("input", () => {
    const words = filterInput.value.toLowerCase().split(/\s+/).filter(Boolean);
    let shown = 0;
    sections.forEach((s, i) => {
      const match = words.every((w) => s.textContent.toLowerCase().includes(w));
      s.hidden = !match;
      tocLinks[i].hidden = !match;
      tocSelect.options[i].hidden = !match;
      if (match) shown++;
    });
    emptyNote.hidden = shown > 0;
  });

  // Mark the section in view in the TOC (cheap: runs at most once per frame)
  let frame = 0;
  body.addEventListener("scroll", () => {
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      const top = body.getBoundingClientRect().top + 24;
      const current = sections.filter((s) => !s.hidden && s.getBoundingClientRect().top <= top).pop() ?? sections.find((s) => !s.hidden);
      if (current) setCurrent(current.id.slice(5));
    });
  }, { passive: true });

  overlay.querySelector(".help-close").addEventListener("click", closeHelp);
  overlay.addEventListener("click", (e) => { if (e.target === overlay) closeHelp(); });
  built = true;
}

function setCurrent(id) {
  tocLinks.forEach((a) => a.toggleAttribute("aria-current", a.dataset.id === id));
  if (tocSelect.value !== id) tocSelect.value = id;
}

export function openHelp(sectionId) {
  if (!built) build();
  if (isDialogOpen(overlay)) return;
  // Touch screens: don't focus the filter (it would pop the keyboard over Help)
  const touch = matchMedia("(pointer: coarse)").matches;
  openDialog(overlay, { onEscape: closeHelp, initialFocus: touch ? overlay.querySelector(".help-body") : filterInput });
  body.scrollTop = 0;
  setCurrent(SECTIONS[0][0]);
  if (sectionId) requestAnimationFrame(() => document.getElementById(`help-${sectionId}`)?.scrollIntoView());
}

export function closeHelp() {
  closeDialog(overlay);
}

const isTyping = (el) => !!el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.isContentEditable);

/** Wires the Help buttons and the F1 / "?" shortcuts. */
export function initHelp(...buttons) {
  buttons.filter(Boolean).forEach((b) => b.addEventListener("click", () => openHelp()));
  document.addEventListener("keydown", (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const f1 = e.key === "F1";
    if (!f1 && (e.key !== "?" || isTyping(e.target))) return;
    if (document.querySelector('.modal-overlay.is-open:not(#help-modal)')) return; // another dialog is up
    e.preventDefault();
    openHelp();
  });
}
