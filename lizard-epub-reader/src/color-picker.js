export const clamp = (n, min, max) => Math.min(max, Math.max(min, n));

export function hexToRgb(hex) {
  let h = String(hex).trim().replace(/^#/, "");
  if (/^[0-9a-f]{3}$/i.test(h)) h = h.split("").map((c) => c + c).join("");
  if (!/^[0-9a-f]{6}$/i.test(h)) return null;
  const n = parseInt(h, 16);
  return { r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255 };
}

export const rgbToHex = ({ r, g, b }) =>
  "#" + [r, g, b].map((v) => Math.round(v).toString(16).padStart(2, "0")).join("");

export function rgbToHsv({ r, g, b }) {
  r /= 255; g /= 255; b /= 255;
  const max = Math.max(r, g, b), min = Math.min(r, g, b), d = max - min;
  let h = 0;
  if (d) {
    if (max === r) h = ((g - b) / d) % 6;
    else if (max === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
    h *= 60;
    if (h < 0) h += 360;
  }
  return { h, s: max ? d / max : 0, v: max };
}

export function hsvToRgb({ h, s, v }) {
  const c = v * s, x = c * (1 - Math.abs(((h / 60) % 2) - 1)), m = v - c;
  let r = 0, g = 0, b = 0;
  if (h < 60) [r, g, b] = [c, x, 0];
  else if (h < 120) [r, g, b] = [x, c, 0];
  else if (h < 180) [r, g, b] = [0, c, x];
  else if (h < 240) [r, g, b] = [0, x, c];
  else if (h < 300) [r, g, b] = [x, 0, c];
  else [r, g, b] = [c, 0, x];
  return { r: (r + m) * 255, g: (g + m) * 255, b: (b + m) * 255 };
}

export function createColorPicker(container, initialHex, onChange) {
  // HSV is the source of truth (keeps hue stable when dragging to grey/black)
  let hsv = rgbToHsv(hexToRgb(initialHex) ?? { r: 255, g: 255, b: 255 });

  container.classList.add("cp");
  container.innerHTML = `
    <div class="cp-sv" aria-hidden="true"><div class="cp-sv-thumb"></div></div>
    <input class="cp-hue" type="range" min="0" max="360" step="1" aria-label="Hue" />
    <div class="cp-fields">
      <label>R<input class="cp-r" type="number" min="0" max="255" /></label>
      <label>G<input class="cp-g" type="number" min="0" max="255" /></label>
      <label>B<input class="cp-b" type="number" min="0" max="255" /></label>
      <label class="cp-hex-label">Hex<input class="cp-hex" type="text" maxlength="7" spellcheck="false" /></label>
    </div>`;

  const q = (s) => container.querySelector(s);
  const sv = q(".cp-sv"), thumb = q(".cp-sv-thumb"), hue = q(".cp-hue");
  const rIn = q(".cp-r"), gIn = q(".cp-g"), bIn = q(".cp-b"), hexIn = q(".cp-hex");

  // `except` = the field being typed in, so we never rewrite it under the cursor
  function render(except = null) {
    const rgb = hsvToRgb(hsv);
    const hex = rgbToHex(rgb);
    sv.style.background =
      `linear-gradient(to top, #000, transparent), linear-gradient(to right, #fff, hsl(${hsv.h}, 100%, 50%))`;
    thumb.style.left = `${hsv.s * 100}%`;
    thumb.style.top = `${(1 - hsv.v) * 100}%`;
    hue.value = Math.round(hsv.h);
    if (except !== "rgb") {
      rIn.value = Math.round(rgb.r);
      gIn.value = Math.round(rgb.g);
      bIn.value = Math.round(rgb.b);
    }
    if (except !== "hex") hexIn.value = hex;
    return hex;
  }

  const emit = (except) => onChange?.(render(except));

  function setFromRgb(rgb) {
    const next = rgbToHsv(rgb);
    if (next.s === 0 || next.v === 0) next.h = hsv.h; // keep hue for greys/black
    hsv = next;
  }

  // Saturation/Value square
  const pickSV = (e) => {
    const r = sv.getBoundingClientRect();
    hsv.s = clamp((e.clientX - r.left) / r.width, 0, 1);
    hsv.v = 1 - clamp((e.clientY - r.top) / r.height, 0, 1);
    emit();
  };
  const stopSV = () => sv.removeEventListener("pointermove", pickSV);
  sv.addEventListener("pointerdown", (e) => {
    sv.setPointerCapture(e.pointerId);
    pickSV(e);
    sv.addEventListener("pointermove", pickSV);
  });
  sv.addEventListener("pointerup", stopSV);
  sv.addEventListener("pointercancel", stopSV);

  // Hue slider
  hue.addEventListener("input", () => { hsv.h = Number(hue.value); emit(); });

  // RGB number fields
  [rIn, gIn, bIn].forEach((inp) => {
    inp.addEventListener("input", () => {
      setFromRgb({
        r: clamp(Number(rIn.value) || 0, 0, 255),
        g: clamp(Number(gIn.value) || 0, 0, 255),
        b: clamp(Number(bIn.value) || 0, 0, 255),
      });
      emit("rgb");
    });
    inp.addEventListener("change", () => render()); // normalize on blur
  });

  // HEX field (accepts "#abc", "abc", "#aabbcc"; ignores partial input)
  hexIn.addEventListener("input", () => {
    const rgb = hexToRgb(hexIn.value);
    if (!rgb) return;
    setFromRgb(rgb);
    emit("hex");
  });
  hexIn.addEventListener("change", () => render()); // snap back if left invalid

  render();

  return {
    setValue(hex) { // silent: does not call onChange
      const rgb = hexToRgb(hex);
      if (rgb) { setFromRgb(rgb); render(); }
    },
    getValue: () => rgbToHex(hsvToRgb(hsv)),
  };
}