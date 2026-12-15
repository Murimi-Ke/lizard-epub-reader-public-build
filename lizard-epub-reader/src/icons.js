// Lizard's interface icons, from Lucide (ISC licence, bundled; nothing is fetched).
// They draw in currentColor, so they follow every theme. The brand leaf stays custom (brand.js).
//
// Usage in markup:  <span class="icon" data-icon="settings" aria-hidden="true"></span>
// then call renderIcons() (on startup, and after rendering dynamic content).
// Only the icons imported here end up in the build (Vite tree-shakes the rest).

import {
  TableOfContents, SlidersHorizontal, ChevronLeft, ChevronRight, ChevronDown,
  Columns2, MoveHorizontal, CircleQuestionMark, Search, Bookmark, BookmarkPlus, Ellipsis,
  FileText, ChartNoAxesColumn, Palette, Pencil, Highlighter, Trash, HardDriveUpload,
  HardDriveDownload, BookOpen, Database, Type, TextAlignStart, Underline, Copy, BookA, X, Plus,
  Minus, BookPlus, BookCheck, Star, Tag,
} from "lucide";

// Lizard's icon names -> Lucide icons (names are used by data-icon and iconHTML across the app)
const ICONS = {
  // toolbar
  contents: TableOfContents,
  settings: SlidersHorizontal,
  text: Type,
  layout: Columns2,
  help: CircleQuestionMark,
  search: Search,
  bookmark: Bookmark,
  "bookmark-filled": Bookmark, // drawn filled, see FILLED
  more: Ellipsis,
  "chevron-left": ChevronLeft,
  "chevron-right": ChevronRight,

  // contents & notes sidebar
  "bookmark-plus": BookmarkPlus,
  note: FileText,
  chart: ChartNoAxesColumn,

  // settings, themes & data
  palette: Palette,
  pencil: Pencil,               // edit (e.g. a custom theme)
  trash: Trash,
  "archive-up": HardDriveUpload,   // create backup
  "archive-down": HardDriveDownload, // restore backup
  book: BookOpen,
  database: Database,

  // text & layout panels
  "text-size": Type,
  "align-left": TextAlignStart,
  margins: MoveHorizontal,

  // selection bar & dictionary
  highlight: Highlighter,
  underline: Underline,
  copy: Copy,
  define: BookA,

  // general
  "chevron-down": ChevronDown,
  close: X,
  plus: Plus,
  minus: Minus,
  "book-plus": BookPlus,

  // reading journal
  "book-check": BookCheck,
  star: Star,
  tag: Tag,
};

const FILLED = new Set(["bookmark-filled"]);

const attrs = (o) => Object.entries(o).map(([k, v]) => `${k}="${v}"`).join(" ");

function svgFor(name) {
  const node = ICONS[name];
  if (!node) return "";
  const fill = FILLED.has(name) ? ' fill="currentColor"' : "";
  const body = node.map(([tag, a]) => `<${tag} ${attrs(a)}${fill}/>`).join("");
  return `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">${body}</svg>`;
}

/** Fills every empty [data-icon] element under `root` with its SVG. Safe to call repeatedly. */
export function renderIcons(root = document) {
  root.querySelectorAll("[data-icon]").forEach((el) => {
    if (el.firstElementChild) return;
    el.innerHTML = svgFor(el.dataset.icon);
  });
}

/** Returns icon markup as a string, for elements built in JS. */
export function iconHTML(name) {
  return `<span class="icon" aria-hidden="true">${svgFor(name)}</span>`;
}
