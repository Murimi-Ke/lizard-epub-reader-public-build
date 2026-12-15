import { createColorPicker } from "./color-picker.js";
import { openDialog, closeDialog } from "./dialog.js";
import { iconHTML } from "./icons.js";
import {
  BUILTIN_THEMES, MODES, applyTheme, contrastRatio, getActiveTheme, getAllThemes,
  loadCustomThemes, saveCustomThemes, setActiveTheme,
} from "./theme-engine.js";

const $ = (id) => document.getElementById(id);
const STEP_TITLES = ["1. Background color", "2. Accent color", "3. Color mode", "4. Name your theme"];
const LAST = STEP_TITLES.length - 1;

export const isWizardOpen = () => document.getElementById("theme-modal")?.style.display === "flex";

export function initThemeUI() {
  const modal = $("theme-modal");
  const nameInput = $("theme-name-input");
  let draft = null;
  let editingId = null;
  let step = 0;

  const preview = () => { applyTheme(draft); updateNote(); };

  const bgPicker = createColorPicker($("bg-picker"), "#e8ede4", (hex) => { draft.bg = hex; preview(); });
  const accentPicker = createColorPicker($("accent-picker"), "#2a66cf", (hex) => { draft.accent = hex; preview(); });

  modal.querySelectorAll('input[name="theme-mode"]').forEach((radio) =>
    radio.addEventListener("change", () => { draft.mode = radio.value; preview(); })
  );

  nameInput.addEventListener("input", () => nameInput.setCustomValidity(""));
  nameInput.addEventListener("keydown", (e) => { if (e.key === "Enter") $("theme-next-btn").click(); });

  function updateNote() {
    const textRatio = contrastRatio((MODES[draft.mode] ?? MODES.light).text, draft.bg);
    const accentRatio = contrastRatio(draft.accent, draft.bg);
    $("theme-note").textContent =
      textRatio < 4.5 ? "⚠ Text will be hard to read on this background in this mode. Try another mode or background."
      : accentRatio < 3 ? "⚠ The accent color has low contrast against the background."
      : "";
  }

  function showStep(n) {
    step = n;
    modal.querySelectorAll(".wizard-step").forEach((s) => { s.hidden = Number(s.dataset.step) !== n; });
    $("theme-step-title").textContent = STEP_TITLES[n];
    $("theme-back-btn").style.visibility = n === 0 ? "hidden" : "visible";
    $("theme-next-btn").textContent = n === LAST ? "Save & Apply" : "Next";
    $("theme-dots").innerHTML = STEP_TITLES.map((_, i) => `<span class="${i <= n ? "done" : ""}"></span>`).join("");
  }

  function openWizard(theme = null) {
    editingId = theme?.id ?? null;
    draft = theme
      ? { ...theme }
      : { name: "", bg: "#e8ede4", accent: "#2a66cf", mode: "light" };

    bgPicker.setValue(draft.bg);
    accentPicker.setValue(draft.accent);
    modal.querySelector(`input[name="theme-mode"][value="${draft.mode}"]`).checked = true;
    nameInput.value = draft.name;
    nameInput.setCustomValidity("");

    $("settings-sidebar").classList.add("sidebar-hidden");
    document.body.classList.add("theme-editing");
    openDialog(modal, { onEscape: () => closeWizard(true), initialFocus: $("theme-next-btn") });
    showStep(0);
    preview();
  }

  function closeWizard(revert = true) {
    closeDialog(modal);
    document.body.classList.remove("theme-editing");
    if (revert) applyTheme(getActiveTheme()); // discard live preview
  }

  function saveDraft() {
    const name = nameInput.value.trim();
    const customs = loadCustomThemes();

    if (!name) {
      nameInput.setCustomValidity("Please give your theme a name.");
      return nameInput.reportValidity();
    }
    const taken = [...BUILTIN_THEMES, ...customs].some(
      (t) => t.id !== editingId && t.name.toLowerCase() === name.toLowerCase()
    );
    if (taken) {
      nameInput.setCustomValidity("A theme with this name already exists.");
      return nameInput.reportValidity();
    }

    const theme = {
      id: editingId ?? `custom-${Date.now()}`,
      name, bg: draft.bg, accent: draft.accent, mode: draft.mode,
    };
    saveCustomThemes(
      editingId ? customs.map((t) => (t.id === editingId ? theme : t)) : [...customs, theme]
    );
    setActiveTheme(theme);
    closeWizard(false);
    renderThemeList();
  }

  $("theme-next-btn").addEventListener("click", () => (step < LAST ? showStep(step + 1) : saveDraft()));
  $("theme-back-btn").addEventListener("click", () => showStep(step - 1));
  $("theme-close-btn").addEventListener("click", () => closeWizard(true));
  $("new-theme-btn").addEventListener("click", () => openWizard());


  // ---- theme list in Settings ----
  function renderThemeList() {
    const activeId = getActiveTheme().id;
    const list = $("theme-list");
    list.innerHTML = "";

    getAllThemes().forEach((t) => {
      const isActive = t.id === activeId;
      const row = document.createElement("div");
      row.className = "theme-row" + (isActive ? " active" : "");

      // The main row control is a real button; edit/delete sit beside it (buttons can't nest)
      const select = document.createElement("button");
      select.type = "button";
      select.className = "theme-select";
      select.setAttribute("aria-pressed", String(isActive));
      select.dataset.themeId = t.id;

      const swatch = document.createElement("span");
      swatch.className = "theme-swatch";
      swatch.setAttribute("aria-hidden", "true");
      swatch.style.background = `linear-gradient(135deg, ${t.bg} 50%, ${t.accent} 50%)`;

      const name = document.createElement("span");
      name.className = "theme-name";
      name.textContent = t.name; // textContent: user-entered names are never parsed as HTML

      select.append(swatch, name);
      select.addEventListener("click", () => {
        setActiveTheme(t);
        renderThemeList();
        list.querySelector(`[data-theme-id="${CSS.escape(t.id)}"]`)?.focus(); // keep focus after re-render
      });
      row.append(select);

      if (!t.builtin) {
        const edit = document.createElement("button");
        edit.type = "button";
        edit.className = "theme-row-btn";
        edit.innerHTML = iconHTML("pencil");
        edit.title = "Edit";
        edit.setAttribute("aria-label", `Edit theme ${t.name}`);
        edit.addEventListener("click", () => openWizard(t));

        const del = document.createElement("button");
        del.type = "button";
        del.className = "theme-row-btn";
        del.innerHTML = iconHTML("trash");
        del.title = "Delete";
        del.setAttribute("aria-label", `Delete theme ${t.name}`);
        del.addEventListener("click", () => {
          if (!confirm(`Delete theme "${t.name}"?`)) return;
          saveCustomThemes(loadCustomThemes().filter((x) => x.id !== t.id));
          if (t.id === activeId) setActiveTheme(BUILTIN_THEMES[0]);
          renderThemeList();
          $("new-theme-btn").focus();
        });
        row.append(edit, del);
      }
      list.appendChild(row);
    });
  }

  renderThemeList();
  return { renderThemeList };
}
