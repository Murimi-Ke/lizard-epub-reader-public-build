// End-of-book review: star rating, genre, tags and comments.
// Used when a book is marked completed or reaches 100%, and from the Library details bar.
// Everything typed here is user text: it's only ever inserted with textContent.
import { invoke } from "@tauri-apps/api/core";
import { openDialog, closeDialog } from "./dialog.js";
import { enhanceSelect } from "./select-menu.js";

const $ = (id) => document.getElementById(id);

/** Formats an SQLite UTC timestamp ("YYYY-MM-DD HH:MM:SS") as a local date. */
export function formatDate(sqliteUtc) {
  if (!sqliteUtc) return "";
  const d = new Date(sqliteUtc.replace(" ", "T") + "Z");
  return Number.isNaN(d.getTime()) ? "" : d.toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
}

/**
 * Renders a 1–5 star rating into `el`. Editable: buttons, tap the current rating again to clear.
 * Read-only: a single labelled element.
 */
export function renderStars(el, rating, { editable = false, onChange } = {}) {
  el.replaceChildren();
  el.classList.add("stars");
  if (!editable) {
    el.setAttribute("role", "img");
    el.setAttribute("aria-label", rating ? `${rating} of 5 stars` : "Not rated");
    for (let i = 1; i <= 5; i++) {
      const s = document.createElement("span");
      s.className = "star" + (i <= rating ? " is-on" : "");
      s.textContent = "★";
      s.setAttribute("aria-hidden", "true");
      el.append(s);
    }
    return;
  }
  el.setAttribute("role", "radiogroup");
  el.setAttribute("aria-label", "Rating");
  const buttons = [];
  const paint = (value) => buttons.forEach((b, i) => {
    b.classList.toggle("is-on", i < value);
    b.setAttribute("aria-checked", String(i + 1 === value));
    b.tabIndex = (value ? i + 1 === value : i === 0) ? 0 : -1;
  });
  for (let i = 1; i <= 5; i++) {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "star";
    b.textContent = "★";
    b.setAttribute("role", "radio");
    b.setAttribute("aria-label", `${i} star${i > 1 ? "s" : ""}`);
    b.addEventListener("click", () => {
      rating = rating === i ? 0 : i; // tap the current rating again to clear it
      paint(rating);
      onChange?.(rating);
    });
    b.addEventListener("keydown", (e) => {
      const step = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1 }[e.key];
      if (!step) return;
      e.preventDefault();
      const next = Math.min(5, Math.max(1, (rating || 0) + step));
      rating = next;
      paint(rating);
      buttons[next - 1].focus();
      onChange?.(rating);
    });
    buttons.push(b);
    el.append(b);
  }
  paint(rating);
}

/**
 * Tag editor: chips with a remove button, plus an input (Enter or comma adds).
 * Returns { get(), set(tags) }.
 */
export function createTagEditor(listEl, inputEl, { onChange } = {}) {
  let tags = [];
  const render = () => {
    listEl.replaceChildren(...tags.map((t, i) => {
      const li = document.createElement("li");
      li.className = "tag-chip";
      const label = document.createElement("span");
      label.textContent = t;
      const x = document.createElement("button");
      x.type = "button";
      x.className = "tag-remove";
      x.textContent = "×";
      x.setAttribute("aria-label", `Remove tag ${t}`);
      x.addEventListener("click", () => { tags.splice(i, 1); render(); onChange?.(tags.slice()); inputEl.focus(); });
      li.append(label, x);
      return li;
    }));
  };
  const add = (raw) => {
    const t = raw.trim().replace(/^#+/, "").trim().slice(0, 40);
    if (!t || tags.length >= 20 || tags.some((x) => x.toLowerCase() === t.toLowerCase())) return false;
    tags.push(t);
    render();
    onChange?.(tags.slice());
    return true;
  };
  inputEl.addEventListener("keydown", (e) => {
    if (e.key === "Enter" || e.key === ",") {
      e.preventDefault();
      if (inputEl.value.trim()) { add(inputEl.value); inputEl.value = ""; }
    } else if (e.key === "Backspace" && !inputEl.value && tags.length) {
      tags.pop(); render(); onChange?.(tags.slice());
    }
  });
  // Picking a suggestion from the datalist (or a pasted "a, b") adds it straight away
  inputEl.addEventListener("input", () => {
    if (inputEl.value.includes(",")) {
      inputEl.value.split(",").forEach(add);
      inputEl.value = "";
    }
  });
  inputEl.addEventListener("change", () => { if (inputEl.value.trim()) { add(inputEl.value); inputEl.value = ""; } });
  return {
    get: () => tags.slice(),
    set: (next) => { tags = (next || []).slice(); render(); },
  };
}

// ---------- The review dialog ----------
let modal, genreSelect, tagEditor, starsEl, commentEl, current, rating = 0, genresFilled = false, resolver = null;

function fillGenres(groups) {
  if (genresFilled) return;
  genreSelect.replaceChildren(new Option("No genre", ""));
  for (const group of groups) {
    const og = document.createElement("optgroup");
    og.label = group.label;
    for (const g of group.genres) og.append(new Option(g, g));
    genreSelect.append(og);
  }
  enhanceSelect(genreSelect);
  genresFilled = true;
}

async function refreshSuggestions() {
  try {
    const all = await invoke("get_all_tags");
    $("review-tag-suggestions").replaceChildren(...all.map((t) => new Option(t, t)));
  } catch { /* suggestions are optional */ }
}

function finish(result) {
  closeDialog(modal);
  const done = resolver;
  resolver = null;
  done?.(result);
}

/**
 * Opens the review for `bookId` (null = the book open in the reader).
 * `kicker`: short line above the title, e.g. "Finished!". Resolves with the saved review,
 * "deleted", or null if dismissed.
 */
export async function openReview(bookId = null, { kicker = "" } = {}) {
  modal ??= $("review-modal");
  genreSelect ??= $("review-genre");
  starsEl ??= $("review-stars");
  commentEl ??= $("review-comment");
  tagEditor ??= createTagEditor($("review-tags"), $("review-tag-input"));

  current = await invoke("get_review", { bookId });
  fillGenres(current.genres);
  refreshSuggestions();

  $("review-kicker").textContent = kicker;
  $("review-kicker").hidden = !kicker;
  $("review-title").textContent = current.title;
  $("review-author").textContent = current.author;
  rating = current.rating;
  renderStars(starsEl, rating, { editable: true, onChange: (r) => { rating = r; } });
  genreSelect.value = current.genre || "";
  genreSelect.dispatchEvent(new Event("change"));
  tagEditor.set(current.tags);
  $("review-tag-input").value = "";
  commentEl.value = current.comment;
  const updated = formatDate(current.updated_at);
  $("review-updated").textContent = current.has_review && updated ? `Last updated ${updated}` : "";
  $("review-delete").hidden = !current.has_review;

  return new Promise((resolve) => {
    resolver = resolve;
    openDialog(modal, { onEscape: () => finish(null), initialFocus: starsEl.querySelector('[tabindex="0"]') });
  });
}

export function initReview() {
  $("review-save").addEventListener("click", async () => {
    const pending = $("review-tag-input").value.trim();
    const tags = tagEditor.get();
    if (pending) tags.push(pending); // a tag typed but not yet confirmed still counts
    try {
      const saved = await invoke("save_review", {
        bookId: current.book_id, rating, genre: genreSelect.value, tags, comment: commentEl.value,
      });
      finish(saved);
    } catch (err) {
      alert("Could not save the review: " + err);
    }
  });
  $("review-skip").addEventListener("click", () => finish(null));
  $("review-close").addEventListener("click", () => finish(null));
  $("review-delete").addEventListener("click", async () => {
    if (!confirm("Delete this review? Your reading status stays as it is.")) return;
    try {
      await invoke("delete_review", { bookId: current.book_id });
      finish("deleted");
    } catch (err) {
      alert("Could not delete the review: " + err);
    }
  });
}
