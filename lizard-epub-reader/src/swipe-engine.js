// swipe-engine.js
//
// Replaces the WebGL page-curl engine (flip-engine-webgl.js, now
// unused -- see conversation) with the simplest thing that actually
// works well: dragging the reader's own horizontal scroll position.
//
// #reader-area already scrolls horizontally through #epub-content's
// CSS-column layout, one clientWidth at a time, with
// `scroll-behavior: smooth` doing the animation (see
// updatePagePosition() in main.js). That IS a carousel-style slide
// already -- there's no separate visual system to build. This module
// just adds:
//
//   1. Drag-to-follow: while a pointer is down, scrollLeft tracks the
//      pointer 1:1 instead of jumping in whole-page increments, so
//      the page visibly slides with the finger rather than only
//      snapping after a full swipe.
//   2. Release logic: past a distance/velocity threshold, finish the
//      turn (call the host's advance/retreat, which recalculates the
//      correct scrollLeft and lets CSS smooth-scroll finish the
//      motion); otherwise smooth-scroll back to where the page
//      started.
//   3. Optional tap-to-turn: when enabled, tapping the left or right
//      third of the reader also advances/retreats -- gated so it
//      never fires on top of an actual drag, and never fires when the
//      tap landed on a highlight <mark> (which has its own click
//      handler in main.js for removing the highlight) or on any of
//      the reader's floating UI (highlight color-picker, dictionary
//      popup), since main.js appends those as children of body/
//      readerArea and a tap-to-turn zone should not swallow clicks
//      meant for them.
//
// No canvas, no shader, no texture capture, no html2canvas dependency
// -- this module touches only readerArea.scrollLeft and CSS.

export function createSwipeEngine({ readerArea, hooks }) {
  // hooks: { advance, retreat, canGoNext, canGoPrev, getPageWidth }
  //   advance()/retreat() -> Promise<void>  (calls the host's
  //     advancePage/retreatPage -- already handles sound, stats,
  //     chapter-boundary jumps; this module never duplicates that
  //     logic, only decides WHEN to call it)
  //   canGoNext()/canGoPrev() -> bool  (best-effort; a wrong guess
  //     here just means a drag that springs back instead of committing
  //     at a chapter boundary -- advance()/retreat() still throws
  //     safely in that case since main.js's jumpToChapter does)
  //   getPageWidth() -> number  (readerArea.clientWidth at drag time --
  //     asked fresh each drag rather than cached, since window resize
  //     can happen between gestures)

  let tapEnabled = localStorage.getItem("reader-tap-to-turn") !== "off"; // on by default

  let dragging = false;
  let dragStartX = 0;
  let lastX = 0;
  let dragStartScrollLeft = 0;
  let pointerId = null;

  // Elements a tap-to-turn zone must never intercept: an existing
  // highlight mark (has its own remove-on-click handler in main.js)
  // or any floating popup the reader renders (highlight color-picker,
  // dictionary popup) which are appended outside #reader-area's normal
  // flow but can still visually sit over it.
  function isNonTurnTarget(target) {
    if (target.closest("mark.epub-highlight")) return true;
    if (target.closest("#highlight-popup")) return true;
    if (target.closest("#dictionary-popup")) return true;
    return false;
  }

  let lastPointerType = "mouse";

  function onPointerDown(e) {
    lastPointerType = e.pointerType || "mouse";
    // Only the primary button/touch, and only when not already mid-drag.
    if (dragging || (e.button !== undefined && e.button !== 0)) return;
    if (isNonTurnTarget(e.target)) return;

    dragging = true;
    dragStartX = e.clientX;
    lastX = e.clientX;
    dragStartScrollLeft = readerArea.scrollLeft;
    pointerId = e.pointerId;
    readerArea.style.scrollBehavior = "auto"; // manual tracking during drag, no CSS easing fighting the pointer
    readerArea.setPointerCapture?.(e.pointerId);
  }

  function onPointerMove(e) {
    if (!dragging || e.pointerId !== pointerId) return;
    // A text selection (e.g. touch long-press, then dragging the handles) owns the gesture
    if (selectionActive()) return;
    lastX = e.clientX;
    const dx = lastX - dragStartX;
    readerArea.scrollLeft = dragStartScrollLeft - dx;
  }

  function selectionActive() {
    const sel = window.getSelection();
    return !!sel && !sel.isCollapsed;
  }

  function endDrag() {
    dragging = false;
    readerArea.releasePointerCapture?.(pointerId);
    pointerId = null;
  }

  // The browser took over the gesture (scroll, selection, system gesture). Its clientX is
  // unreliable (often 0, which used to read as a long left swipe), so never turn: snap back.
  function onPointerCancel(e) {
    if (!dragging || e.pointerId !== pointerId) return;
    endDrag();
    readerArea.style.scrollBehavior = "smooth";
    readerArea.scrollLeft = dragStartScrollLeft;
  }

  async function onPointerUp(e) {
    if (!dragging || e.pointerId !== pointerId) return;
    endDrag();

    // Use the last tracked position rather than trusting the up event's coordinates
    const dx = lastX - dragStartX;
    if (selectionActive()) {
      readerArea.style.scrollBehavior = "smooth";
      readerArea.scrollLeft = dragStartScrollLeft;
      return;
    }
    const pageWidth = hooks.getPageWidth();
    const threshold = Math.min(120, pageWidth * 0.2);

    readerArea.style.scrollBehavior = "smooth";

    if (Math.abs(dx) < 4) {
      // Treated as a tap, not a drag -- handled by the separate click
      // listener below (which also re-checks tapEnabled/isNonTurnTarget),
      // so just restore position here and let that handler decide.
      readerArea.scrollLeft = dragStartScrollLeft;
      return;
    }

    if (dx < -threshold && hooks.canGoNext()) {
      try {
        await hooks.advance();
      } catch (err) {
        // Chapter boundary or other navigation error -- snap back to
        // where the drag started rather than leaving the view mid-slide.
        readerArea.scrollLeft = dragStartScrollLeft;
      }
    } else if (dx > threshold && hooks.canGoPrev()) {
      try {
        await hooks.retreat();
      } catch (err) {
        readerArea.scrollLeft = dragStartScrollLeft;
      }
    } else {
      // Didn't clear the threshold -- spring back to the page we started on.
      readerArea.scrollLeft = dragStartScrollLeft;
    }
  }

  async function onClick(e) {
    if (!tapEnabled) return;
    if (isNonTurnTarget(e.target)) return;

    // Finishing a text selection with a click shouldn't turn the page
    const sel = window.getSelection();
    if (sel && !sel.isCollapsed) return;

    // Turn zones are narrow strips at the edges (roughly the page margins), so clicking
    // or double-clicking words near the sides selects/defines them instead of turning.
    // Touch gets a wider strip, since fingers are less precise than a mouse.
    const r = readerArea.getBoundingClientRect();
    const x = e.clientX - r.left;
    const touch = lastPointerType === "touch" || lastPointerType === "pen";
    const zone = touch
      ? Math.min(r.width * 0.2, 140)
      : Math.min(Math.max(r.width * 0.06, 48), 110);

    if (x < zone) {
      if (hooks.canGoPrev()) {
        try {
          await hooks.retreat();
        } catch (err) {
          /* at beginning of book -- host already alerts via its own catch, nothing to do here */
        }
      }
    } else if (x > r.width - zone) {
      if (hooks.canGoNext()) {
        try {
          await hooks.advance();
        } catch (err) {
          /* end of book */
        }
      }
    }
    // Middle third is intentionally inert -- reserved for future use
    // (e.g. toggling the toolbar), and keeps a tap dead-zone so
    // selecting/double-clicking text for highlights/dictionary in the
    // center of the page doesn't also turn a page.
  }

  function setTapEnabled(next) {
    tapEnabled = !!next;
    localStorage.setItem("reader-tap-to-turn", tapEnabled ? "on" : "off");
  }

  readerArea.addEventListener("pointerdown", onPointerDown);
  readerArea.addEventListener("pointermove", onPointerMove);
  readerArea.addEventListener("pointerup", onPointerUp);
  readerArea.addEventListener("pointercancel", onPointerCancel);
  readerArea.addEventListener("click", onClick);

  return {
    setTapEnabled,
    getTapEnabled: () => tapEnabled,
    dispose: () => {
      readerArea.removeEventListener("pointerdown", onPointerDown);
      readerArea.removeEventListener("pointermove", onPointerMove);
      readerArea.removeEventListener("pointerup", onPointerUp);
      readerArea.removeEventListener("pointercancel", onPointerCancel);
      readerArea.removeEventListener("click", onClick);
    },
  };
}