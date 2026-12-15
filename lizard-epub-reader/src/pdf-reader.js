// PDF reading: real pages rendered with pdf.js (bundled, offline), one page at a time.
// PDFs keep their own layout, so fonts, spacing, highlights and the dictionary don't apply.
// main.js owns the reader shell (toolbar, footer, bookmarks, progress); this module owns pages,
// gestures and zoom, and reports page changes through `onPage`.
// Legacy build: same API, with fallbacks for older Android WebViews (e.g. no URL.parse)
import * as pdfjs from "pdfjs-dist/legacy/build/pdf.mjs";
import workerUrl from "pdfjs-dist/legacy/build/pdf.worker.min.mjs?url";
import { invoke } from "@tauri-apps/api/core";

pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;

// Font, character-map, colour-profile and decoder data, copied into the build by vite.config.js
const ASSETS = {
  cMapUrl: "/pdfjs/cmaps/",
  cMapPacked: true,
  standardFontDataUrl: "/pdfjs/standard_fonts/",
  wasmUrl: "/pdfjs/wasm/",
  iccUrl: "/pdfjs/iccs/",
  isEvalSupported: false, // the app's CSP forbids eval
  enableXfa: false,
};

const MAX_SCALE = 4;

// Returns { doc, task }; pdf.js 6 closes documents through the loading task (task.destroy()).
async function loadDocument(data) {
  const task = pdfjs.getDocument({ data, ...ASSETS });
  return { doc: await task.promise, task };
}

/** Title, author and a small cover image (JPEG data URI) of an open document. */
async function documentInfo(doc) {
  let title = "", author = "", cover = "";
  try {
    const { info } = await doc.getMetadata();
    title = (info?.Title || "").trim();
    author = (info?.Author || "").trim();
  } catch (err) { console.warn("PDF metadata:", err); }
  try {
    const page = await doc.getPage(1);
    const base = page.getViewport({ scale: 1 });
    const viewport = page.getViewport({ scale: 360 / base.width });
    const canvas = document.createElement("canvas");
    canvas.width = Math.ceil(viewport.width);
    canvas.height = Math.ceil(viewport.height);
    await page.render({ canvas, viewport }).promise;
    cover = canvas.toDataURL("image/jpeg", 0.8);
  } catch { /* no cover */ }
  return { title, author, cover };
}

/** Plain text of every page, for search: [{ page, text }]. Cached per open document. */
async function pageTexts(doc, cache) {
  if (cache.texts) return cache.texts;
  const texts = [];
  for (let i = 1; i <= doc.numPages; i++) {
    const page = await doc.getPage(i);
    const content = await page.getTextContent();
    texts.push({ page: i - 1, text: content.items.map((it) => it.str || "").join(" ").replace(/\s+/g, " ") });
  }
  cache.texts = texts;
  return texts;
}

/**
 * Opens a PDF into `host`. Returns a controller:
 *   page, pages, next(), prev(), goTo(n), search(q), outline(), info(), close()
 * `onPage(page, pages)` fires after every page change.
 */
export async function openPdf(host, path, startPage, { onPage }) {
  const data = new Uint8Array(await invoke("read_pdf", { path }));
  const { doc, task } = await loadDocument(data);
  const pages = doc.numPages;
  const cache = {};
  let page = Math.min(Math.max(0, startPage || 0), pages - 1);
  let zoom = 1;
  let renderSeq = 0;
  let renderTask = null;

  host.replaceChildren();
  const stage = document.createElement("div");
  stage.className = "pdf-stage";
  host.append(stage);

  async function render() {
    const seq = ++renderSeq;
    renderTask?.cancel();
    const pdfPage = await doc.getPage(page + 1);
    if (seq !== renderSeq) return;
    const base = pdfPage.getViewport({ scale: 1 });
    const fit = Math.min((host.clientWidth - 16) / base.width, (host.clientHeight - 16) / base.height);
    const cssScale = Math.max(0.1, fit) * zoom;
    const dpr = Math.min(window.devicePixelRatio || 1, 3);
    const viewport = pdfPage.getViewport({ scale: cssScale * dpr });
    const canvas = document.createElement("canvas");
    canvas.className = "pdf-page";
    canvas.width = Math.ceil(viewport.width);
    canvas.height = Math.ceil(viewport.height);
    canvas.style.width = `${Math.ceil(viewport.width / dpr)}px`;
    canvas.style.height = `${Math.ceil(viewport.height / dpr)}px`;
    canvas.setAttribute("role", "img");
    canvas.setAttribute("aria-label", `Page ${page + 1} of ${pages}`);
    renderTask = pdfPage.render({ canvas, viewport });
    try {
      await renderTask.promise;
    } catch (err) {
      if (err?.name === "RenderingCancelledException") return;
      throw err;
    }
    if (seq !== renderSeq) return;
    stage.replaceChildren(canvas); // swap only when ready: no blank flash between pages
    stage.classList.toggle("is-zoomed", zoom > 1.01);
    if (zoom <= 1.01) host.scrollTo(0, 0);
  }

  async function goTo(n) {
    const next = Math.min(Math.max(0, n), pages - 1);
    if (next === page && stage.firstChild) return;
    page = next;
    zoom = 1;
    await render();
    onPage(page, pages);
  }

  // ---- gestures: swipe to turn (when not zoomed), pinch to zoom, double-tap to reset ----
  const pointers = new Map();
  let swipe = null, pinch = null, lastTap = 0;
  host.addEventListener("pointerdown", (e) => {
    pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (pointers.size === 1) swipe = { x: e.clientX, y: e.clientY, t: performance.now(), lx: e.clientX, ly: e.clientY };
    host.setPointerCapture?.(e.pointerId);
    if (pointers.size === 2) {
      const [a, b] = [...pointers.values()];
      pinch = { dist: Math.hypot(a.x - b.x, a.y - b.y), zoom };
      swipe = null;
    }
  });
  host.addEventListener("pointermove", (e) => {
    if (!pointers.has(e.pointerId)) return;
    pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (swipe && pointers.size === 1 && zoom > 1.01) {
      // Zoomed in: one finger pans the page
      host.scrollBy(swipe.lx - e.clientX, swipe.ly - e.clientY);
      swipe.lx = e.clientX;
      swipe.ly = e.clientY;
    }
    if (pinch && pointers.size === 2) {
      const [a, b] = [...pointers.values()];
      const scale = Math.min(MAX_SCALE, Math.max(1, pinch.zoom * (Math.hypot(a.x - b.x, a.y - b.y) / pinch.dist)));
      stage.style.transform = `scale(${scale / zoom})`; // live preview; re-rendered sharp on release
      stage.dataset.pending = String(scale);
    }
  });
  const end = async (e) => {
    pointers.delete(e.pointerId);
    if (pinch && pointers.size < 2) {
      const target = Number(stage.dataset.pending || zoom);
      pinch = null;
      stage.style.transform = "";
      delete stage.dataset.pending;
      if (Math.abs(target - zoom) > 0.02) { zoom = target; await render(); }
      return;
    }
    if (!swipe || e.type === "pointercancel") { swipe = null; return; }
    const dx = e.clientX - swipe.x, dy = e.clientY - swipe.y;
    const quick = performance.now() - swipe.t < 600;
    swipe = null;
    if (zoom > 1.01) return; // zoomed: drags pan instead of turning
    if (Math.abs(dx) > 50 && Math.abs(dx) > Math.abs(dy) * 1.5 && quick) {
      dx < 0 ? controller.next() : controller.prev();
      return;
    }
    if (Math.abs(dx) < 10 && Math.abs(dy) < 10) {
      const now = performance.now();
      if (now - lastTap < 300) { zoom = zoom > 1.01 ? 1 : 2; await render(); lastTap = 0; return; }
      lastTap = now;
    }
  };
  host.addEventListener("pointerup", end);
  host.addEventListener("pointercancel", end);

  const onResize = () => render();
  window.addEventListener("resize", onResize);

  const controller = {
    get page() { return page; },
    get pages() { return pages; },
    next: () => goTo(page + 1),
    prev: () => goTo(page - 1),
    goTo,
    info: () => documentInfo(doc),
    async outline() {
      const items = (await doc.getOutline()) || [];
      const out = [];
      for (const it of items.slice(0, 500)) {
        try {
          const dest = typeof it.dest === "string" ? await doc.getDestination(it.dest) : it.dest;
          if (!Array.isArray(dest) || !dest[0]) continue;
          out.push({ label: it.title || "Untitled", page: await doc.getPageIndex(dest[0]) });
        } catch { /* unresolvable entry */ }
      }
      return out;
    },
    async search(query) {
      const q = query.toLowerCase();
      const hits = [];
      for (const { page: p, text } of await pageTexts(doc, cache)) {
        let from = 0, idx;
        while ((idx = text.toLowerCase().indexOf(q, from)) !== -1 && hits.length < 200) {
          const start = Math.max(0, idx - 40);
          hits.push({ page: p, snippet: text.slice(start, idx + q.length + 60), match_start: idx - start, match_end: idx - start + q.length });
          from = idx + q.length;
        }
        if (hits.length >= 200) break;
      }
      return hits;
    },
    close() {
      renderTask?.cancel();
      window.removeEventListener("resize", onResize);
      host.replaceChildren();
      task.destroy().catch(() => {});
    },
  };

  await render();
  onPage(page, pages);
  return controller;
}
