// Monstera leaf loader: the leaf's holes appear one by one along the midrib
// while the leaf sways from its stem. Styles live in styles.css ("Loaders").
import { LEAF_LOADER } from "./brand.js";

let count = 0;

// Minimum time each loader stays up, so the leaf animation can actually play
// (one full cycle is 1.6s). Tune here.
export const LOADER_MIN_MS = {
  book: 1600,
  library: 1200,
  dictionary: 800,
  backup: 1600,
};

/** Resolves/rejects like `promise`, but never sooner than `ms` milliseconds. */
export async function withMinDuration(promise, ms) {
  const [result] = await Promise.allSettled([promise, new Promise((r) => setTimeout(r, ms))]);
  if (result.status === "rejected") throw result.reason;
  return result.value;
}

/** Returns an inline leaf SVG with its mask id made unique, so several copies can coexist
 *  (an SVG mask defined inside a hidden view can otherwise break every copy that shares its id). */
export function uniqueLeaf(svg) {
  const id = svg.match(/<mask id="([^"]+)"/)?.[1];
  return id ? svg.replaceAll(id, `${id}-${++count}`) : svg;
}

/**
 * @param {object} [opts]
 * @param {number} [opts.size=48]       leaf size in px
 * @param {string} [opts.label]         text announced to screen readers (and shown if showLabel)
 * @param {boolean} [opts.showLabel]    show the label under the leaf
 * @param {boolean} [opts.decorative]   inside a control that already says what's happening
 *                                      (e.g. a button reading "Backing up…"): hidden from screen readers
 * @returns {HTMLElement}
 */
export function createLeafLoader({ size = 48, label = "Loading…", showLabel = false, decorative = false } = {}) {
  const el = document.createElement("span");
  el.className = "leaf-loader" + (showLabel ? " leaf-loader--labelled" : "");
  el.style.setProperty("--leaf-size", `${size}px`);

  el.innerHTML = uniqueLeaf(LEAF_LOADER);

  if (decorative) {
    el.setAttribute("aria-hidden", "true");
  } else {
    el.setAttribute("role", "status"); // implies aria-live="polite"
    const text = document.createElement("span");
    text.className = showLabel ? "leaf-loader-label" : "visually-hidden";
    text.textContent = label;
    el.append(text);
  }
  return el;
}

/** Puts a small leaf loader inside a button and marks it busy; returns a function that restores it. */
export function setButtonBusy(button, busyText) {
  const original = button.innerHTML;
  button.disabled = true;
  button.setAttribute("aria-busy", "true");
  button.textContent = busyText;
  button.prepend(createLeafLoader({ size: 16, decorative: true }));
  return () => {
    button.innerHTML = original;
    button.disabled = false;
    button.removeAttribute("aria-busy");
  };
}
