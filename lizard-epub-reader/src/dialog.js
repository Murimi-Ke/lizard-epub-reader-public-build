// Accessible dialog behaviour for the app's overlay modals:
// moves focus in, keeps Tab inside, closes on Escape, and returns focus on close.

const FOCUSABLE =
  'button:not([disabled]), [href], input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

let active = null; // { overlay, panel, returnTo, onEscape }

function visibleFocusables(panel) {
  return [...panel.querySelectorAll(FOCUSABLE)].filter(
    (el) => !el.closest("[hidden]") && el.getClientRects().length > 0
  );
}

document.addEventListener(
  "keydown",
  (e) => {
    if (!active) return;

    if (e.key === "Escape") {
      e.preventDefault();
      e.stopImmediatePropagation(); // don't also close sidebars / turn pages
      active.onEscape();
      return;
    }

    if (e.key === "Tab") {
      const items = visibleFocusables(active.panel);
      if (items.length === 0) {
        e.preventDefault();
        active.panel.focus();
        return;
      }
      const first = items[0];
      const last = items[items.length - 1];
      const inside = active.panel.contains(document.activeElement);
      if (e.shiftKey && (document.activeElement === first || !inside)) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && (document.activeElement === last || !inside)) {
        e.preventDefault();
        first.focus();
      }
    }
  },
  true
);

/**
 * Show an overlay as a modal dialog.
 * @param {HTMLElement} overlay  the .modal-overlay element
 * @param {object} opts
 * @param {() => void} opts.onEscape  called on Escape (usually the dialog's close function)
 * @param {HTMLElement} [opts.initialFocus]  element to focus first (defaults to first focusable)
 */
export function openDialog(overlay, { onEscape, initialFocus } = {}) {
  const panel = overlay.querySelector('[role="dialog"]') ?? overlay;
  if (!panel.hasAttribute("tabindex")) panel.setAttribute("tabindex", "-1");

  active = {
    overlay,
    panel,
    returnTo: active?.returnTo ?? document.activeElement,
    onEscape: onEscape ?? (() => closeDialog(overlay)),
  };

  clearTimeout(overlay._closeTimer);
  overlay.classList.remove("is-closing");
  overlay.style.display = "flex";
  // Commit the hidden starting state (one reflow), then start the enter transition
  // so it animates (opacity/transform only, see styles.css)
  void overlay.offsetWidth;
  overlay.classList.add("is-open");
  requestAnimationFrame(() => {
    (initialFocus ?? visibleFocusables(panel)[0] ?? panel).focus();
  });
}

// Matches --dur-fast in styles.css (exit is quicker than enter)
const EXIT_MS = 140;

export function closeDialog(overlay) {
  // Play the exit transition, then hide. Reduced motion shortens it to near zero in CSS.
  overlay.classList.remove("is-open");
  overlay.classList.add("is-closing");
  clearTimeout(overlay._closeTimer);
  overlay._closeTimer = setTimeout(() => {
    overlay.style.display = "none";
    overlay.classList.remove("is-closing");
  }, EXIT_MS);
  if (active?.overlay !== overlay) return;
  const { returnTo } = active;
  active = null;
  if (returnTo && document.contains(returnTo)) returnTo.focus();
}

export const isDialogOpen = (overlay) => active?.overlay === overlay;
