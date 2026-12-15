// Themed dropdown that progressively enhances a native <select>.
//
// The native <select> stays in the page (visually hidden) as the source of truth: choosing an
// item sets select.value and dispatches "change", so existing listeners keep working.
// Supports <optgroup> (shown as labelled groups, optional data-note) and, with
// data-preview="font" on the select, previews each option in its own font.
// Keyboard: arrows, Home/End, type-ahead, Enter/Space to choose, Escape/Tab to close.

let uid = 0;
const EXIT_MS = 140; // matches --dur-fast
const CHEVRON =
  '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false"><path d="M6 9.5l6 6 6-6"/></svg>';

export function enhanceSelect(select) {
  if (select.dataset.enhanced) return select._menu;
  select.dataset.enhanced = "true";
  const id = `select-menu-${++uid}`;
  const previewFonts = select.dataset.preview === "font";

  const wrapper = document.createElement("div");
  wrapper.className = "select-menu";
  select.before(wrapper);
  wrapper.append(select);
  select.classList.add("select-menu-native");
  select.tabIndex = -1;
  select.setAttribute("aria-hidden", "true");

  const button = document.createElement("button");
  button.type = "button";
  button.id = `${id}-button`;
  button.className = "select-menu-button";
  button.setAttribute("aria-haspopup", "listbox");
  button.setAttribute("aria-expanded", "false");
  button.setAttribute("aria-controls", `${id}-list`);
  button.innerHTML = `<span class="select-menu-value"></span><span class="select-menu-chevron">${CHEVRON}</span>`;
  const valueEl = button.querySelector(".select-menu-value");

  // Keep the visible <label for> pointing at the new control
  const label = select.id ? document.querySelector(`label[for="${select.id}"]`) : null;
  if (label) {
    label.id ||= `${id}-label`;
    label.htmlFor = button.id;
    button.setAttribute("aria-labelledby", `${label.id} ${button.id}`);
  }

  const list = document.createElement("div");
  list.id = `${id}-list`;
  list.className = "select-menu-list";
  list.setAttribute("role", "listbox");
  list.tabIndex = -1;
  list.hidden = true;
  if (label) list.setAttribute("aria-labelledby", label.id);

  // Build options (and groups) from the native select
  const items = []; // { el, option }
  const addOption = (option, parent) => {
    const el = document.createElement("div");
    el.id = `${id}-opt-${items.length}`;
    el.className = "select-menu-option";
    el.setAttribute("role", "option");
    el.textContent = option.textContent;
    if (previewFonts) {
      el.style.fontFamily = option.value === "original" ? "var(--font-book)" : option.value;
      if (option.dataset.variation) el.style.fontVariationSettings = option.dataset.variation;
    }
    el.addEventListener("click", () => choose(items.findIndex((it) => it.el === el)));
    el.addEventListener("pointermove", () => setActive(items.findIndex((it) => it.el === el), false));
    parent.append(el);
    items.push({ el, option });
  };
  for (const child of select.children) {
    if (child.tagName === "OPTGROUP") {
      const group = document.createElement("div");
      group.setAttribute("role", "group");
      group.setAttribute("aria-label", child.label);
      group.className = "select-menu-group";
      const heading = document.createElement("div");
      heading.className = "select-menu-group-label";
      heading.setAttribute("aria-hidden", "true");
      heading.textContent = child.label;
      if (child.dataset.note) {
        const note = document.createElement("span");
        note.className = "select-menu-group-note";
        note.textContent = child.dataset.note;
        heading.append(note);
      }
      group.append(heading);
      for (const option of child.children) addOption(option, group);
      list.append(group);
    } else if (child.tagName === "OPTION") {
      addOption(child, list);
    }
  }
  wrapper.append(button, list);

  let active = -1;
  let closeTimer = 0;

  function sync() {
    const i = items.findIndex((it) => it.option.value === select.value);
    const current = items[i]?.option;
    valueEl.textContent = current ? current.textContent : "";
    if (previewFonts && current) {
      valueEl.style.fontFamily = current.value === "original" ? "var(--font-book)" : current.value;
      valueEl.style.fontVariationSettings = current.dataset.variation || "normal";
    }
    items.forEach((it, idx) => it.el.setAttribute("aria-selected", String(idx === i)));
  }

  function setActive(i, scroll = true) {
    if (i < 0 || i >= items.length) return;
    items[active]?.el.classList.remove("is-active");
    active = i;
    items[i].el.classList.add("is-active");
    list.setAttribute("aria-activedescendant", items[i].el.id);
    if (scroll) items[i].el.scrollIntoView({ block: "nearest" });
  }

  const isOpen = () => wrapper.classList.contains("is-open");

  function open() {
    if (isOpen()) return;
    clearTimeout(closeTimer);
    // Fit inside the scrolling panel that contains it (e.g. a sidebar); flip up if needed
    const bounds = (wrapper.closest(".sidebar") ?? document.body).getBoundingClientRect();
    const b = button.getBoundingClientRect();
    const below = bounds.bottom - b.bottom - 8;
    const above = b.top - bounds.top - 8;
    const flipUp = below < 220 && above > below;
    wrapper.classList.toggle("flip-up", flipUp);
    list.style.maxHeight = `${Math.max(140, Math.min(320, flipUp ? above : below))}px`;

    list.hidden = false;
    void list.offsetWidth; // commit start state so the fade/rise animates
    wrapper.classList.add("is-open");
    button.setAttribute("aria-expanded", "true");
    setActive(Math.max(0, items.findIndex((it) => it.option.value === select.value)));
    list.focus({ preventScroll: true });
  }

  function close(restoreFocus = true) {
    if (!isOpen()) return;
    wrapper.classList.remove("is-open");
    button.setAttribute("aria-expanded", "false");
    closeTimer = setTimeout(() => { list.hidden = true; }, EXIT_MS);
    if (restoreFocus) button.focus({ preventScroll: true });
  }

  function choose(i) {
    const item = items[i];
    if (!item) return;
    if (select.value !== item.option.value) {
      select.value = item.option.value;
      select.dispatchEvent(new Event("change", { bubbles: true }));
    }
    sync();
    close();
  }

  button.addEventListener("click", () => (isOpen() ? close() : open()));
  button.addEventListener("keydown", (e) => {
    if (["ArrowDown", "ArrowUp", "Enter", " "].includes(e.key)) {
      e.preventDefault();
      e.stopPropagation(); // arrows here shouldn't turn pages
      open();
    }
  });

  let typed = "";
  let typedTimer = 0;
  list.addEventListener("keydown", (e) => {
    const last = items.length - 1;
    const move = { ArrowDown: Math.min(last, active + 1), ArrowUp: Math.max(0, active - 1), Home: 0, End: last }[e.key];
    if (move !== undefined) {
      e.preventDefault();
      e.stopPropagation();
      setActive(move);
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      e.stopPropagation();
      choose(active);
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "Tab") {
      close(false);
    } else if (e.key.length === 1 && /\S/.test(e.key)) {
      // Type-ahead: jump to the first option starting with what's been typed
      typed += e.key.toLowerCase();
      clearTimeout(typedTimer);
      typedTimer = setTimeout(() => { typed = ""; }, 600);
      const hit = items.findIndex((it) => it.option.textContent.toLowerCase().startsWith(typed));
      if (hit >= 0) setActive(hit);
    }
  });

  // Click or tap outside closes without stealing focus
  document.addEventListener("pointerdown", (e) => {
    if (isOpen() && !wrapper.contains(e.target)) close(false);
  }, true);

  // External changes (e.g. settings restored on startup) keep the button in sync
  select.addEventListener("change", sync);
  sync();

  select._menu = { sync, open, close };
  return select._menu;
}

/** True while any enhanced dropdown is open (so global Escape handlers can defer to it). */
export const isAnySelectMenuOpen = () => !!document.querySelector(".select-menu.is-open");
