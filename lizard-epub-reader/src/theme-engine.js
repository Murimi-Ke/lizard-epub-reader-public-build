import { hexToRgb, rgbToHex } from "./color-picker.js";

const STORE_KEY = "reader-custom-themes";
const ACTIVE_KEY = "reader-theme"; // same key your backup code already exports

// Built-in palettes: Lichen paper / Basalt / Skink blue (see redesign plan)
export const BUILTIN_THEMES = [
  { id: "light", name: "Lichen", bg: "#e8ede4", accent: "#2a66cf", mode: "light", builtin: true },
  { id: "sepia", name: "Sepia", bg: "#f1e7d0", accent: "#245ec2", mode: "sepia", builtin: true },
  { id: "dark",  name: "Night rock", bg: "#1d2622", accent: "#7ea6ef", mode: "dark",  builtin: true },
];

// Mode decides text color and which direction the toolbar shifts from the background
// `ochre` is the secondary accent (current-position scale, highlights in the UI)
export const MODES = {
  light: { text: "#26332e", shift: ["#26332e", 0.07], ochre: "#9a6d12" },
  sepia: { text: "#433422", shift: ["#433422", 0.07], ochre: "#93630f" },
  dark:  { text: "#d5ddd7", shift: ["#ffffff", 0.06], ochre: "#d7a23c" },
};

function mix(a, b, t) {
  const A = hexToRgb(a), B = hexToRgb(b);
  return rgbToHex({
    r: A.r + (B.r - A.r) * t,
    g: A.g + (B.g - A.g) * t,
    b: A.b + (B.b - A.b) * t,
  });
}

function luminance(hex) {
  const { r, g, b } = hexToRgb(hex);
  const f = (c) => { c /= 255; return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4; };
  return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
}

export function contrastRatio(a, b) {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

export function deriveVars({ bg, accent, mode }) {
  const m = MODES[mode] ?? MODES.light;
  if (!hexToRgb(bg)) bg = BUILTIN_THEMES[0].bg;
  if (!hexToRgb(accent)) accent = BUILTIN_THEMES[0].accent;
  return {
    "--bg-color": bg,
    "--text-color": m.text,
    "--toolbar-bg": mix(bg, m.shift[0], m.shift[1]),
    "--accent-color": accent,
    "--accent-hover": mix(accent, "#000000", 0.12),
    // Whichever of dark/white text reads better on the accent
    "--accent-contrast": contrastRatio("#14201b", accent) > contrastRatio("#ffffff", accent) ? "#14201b" : "#ffffff",
    // Derived tones so every theme (built-in or custom) gets the full token set
    "--surface": mix(bg, m.shift[0], m.shift[1] * 0.55),
    "--muted-text": mix(m.text, bg, 0.22),
    "--rule": mix(m.text, bg, 0.82),
    "--hover-bg": mix(bg, m.text, 0.08),
    "--accent-soft": mix(bg, accent, 0.14),
    "--ochre": m.ochre,
  };
}

export function applyTheme(theme) {
  const root = document.documentElement;
  for (const [k, v] of Object.entries(deriveVars(theme))) root.style.setProperty(k, v);
  root.style.colorScheme = theme.mode === "dark" ? "dark" : "light"; // native scrollbars/inputs
  root.dataset.mode = theme.mode === "dark" ? "dark" : "light"; // e.g. darkened PDF pages
  document.querySelector('meta[name="theme-color"]')?.setAttribute("content", theme.bg ?? "#e8ede4");
}

// ---- storage ----
// Drop anything that would crash deriveVars (bad hex, unknown mode, missing id/name),
// e.g. from a hand-edited or corrupted backup.
const isValidTheme = (t) =>
  t && typeof t === "object" &&
  typeof t.id === "string" && t.id &&
  typeof t.name === "string" && t.name.trim() &&
  hexToRgb(t.bg) !== null && hexToRgb(t.accent) !== null &&
  Object.hasOwn(MODES, t.mode);

export function loadCustomThemes() {
  try {
    const list = JSON.parse(localStorage.getItem(STORE_KEY));
    return Array.isArray(list) ? list.filter(isValidTheme) : [];
  } catch { return []; }
}
export const saveCustomThemes = (list) =>
  localStorage.setItem(STORE_KEY, JSON.stringify(list));

export const getAllThemes = () => [...BUILTIN_THEMES, ...loadCustomThemes()];

export function getActiveTheme() {
  let id = "light";
  try { id = localStorage.getItem(ACTIVE_KEY) || "light"; } catch {}
  return getAllThemes().find((t) => t.id === id) ?? BUILTIN_THEMES[0];
}

export function setActiveTheme(theme) {
  localStorage.setItem(ACTIVE_KEY, theme.id);
  fadeThemeChange(() => applyTheme(theme));
}

// Smooth, cheap theme switch: a one-off veil in the old background colour sits over the
// app, the new theme is applied underneath, and the veil fades out. One compositor fade
// instead of transitioning every colour on the page (which repaints each frame).
// The wizard's live preview calls applyTheme() directly, so dragging stays instant.
function fadeThemeChange(apply) {
  const reduceMotion = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
  const oldBg = getComputedStyle(document.body).backgroundColor;
  if (reduceMotion || !document.body) { apply(); return; }

  const veil = document.createElement("div");
  veil.className = "theme-fade";
  veil.style.background = oldBg;
  document.body.append(veil);
  apply();
  void veil.offsetWidth;             // commit the opaque start state
  veil.style.opacity = "0";
  const done = () => veil.remove();
  veil.addEventListener("transitionend", done, { once: true });
  setTimeout(done, 600);              // in case transitionend never fires
}
