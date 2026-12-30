// Host-side event normalization for the 13D web renderer verify host
// (ADR-0058 amendment, impl-3; design §8.4).
//
// Turns host/DOM event payloads into the integer-only dispatch_event JSON
// grammar consumed by the wasm module (nxr_web_event_reserve /
// nxr_web_dispatch_event). No floats anywhere; every value is validated
// before an event is emitted. This module is pure: the browser host wires
// DOM events to it (host.js) and the Leg-A node tests exercise it directly
// (zero dependencies).
//
// Grammar (integers only, no floats):
//   {kind:"click", point:{x_px,y_px}, density:{num,den}}
//   {kind:"text_edit", value:"…"}
//   {kind:"submit"}
//   {kind:"focus", focused:true|false}
//   {kind:"key", key:"tab"|"enter"|"space", shift:true|false}

export const EVENT_KEYS = Object.freeze(["tab", "enter", "space"]);

const isInt = (v) => typeof v === "number" && Number.isInteger(v);
const isUInt = (v) => isInt(v) && v >= 0;
const isJSONString = (v) => typeof v === "string";

function assertIntegerPoint(point) {
  if (point == null || typeof point !== "object") {
    throw new TypeError("click point must be an object {x_px, y_px}");
  }
  const { x_px, y_px } = point;
  if (!isInt(x_px) || !isInt(y_px)) {
    throw new TypeError("click point coordinates must be integers (floor rule, RA §6.4)");
  }
  if (x_px < 0 || y_px < 0) {
    throw new TypeError("click point coordinates must be >= 0");
  }
  return { x_px, y_px };
}

function assertDensity(density) {
  if (density == null || typeof density !== "object") {
    throw new TypeError("density must be an object {num, den}");
  }
  const { num, den } = density;
  if (!isUInt(num) || !isUInt(den) || den === 0) {
    throw new TypeError("density must be positive integer num/den (den != 0)");
  }
  return { num, den };
}

/** Build the click event JSON (integers only). x_px/y_px are engine pixels. */
export function clickEvent(point, density) {
  const p = assertIntegerPoint(point);
  const d = assertDensity(density);
  return JSON.stringify({ kind: "click", point: p, density: d });
}

/** Build the text_edit event JSON for the proxy-owned TextField value. */
export function textEditEvent(value) {
  if (!isJSONString(value)) {
    throw new TypeError("text_edit value must be a string");
  }
  return JSON.stringify({ kind: "text_edit", value });
}

/** Build the submit event JSON (target = engine focus; must be a TextField). */
export function submitEvent() {
  return JSON.stringify({ kind: "submit" });
}

/** Build the focus notification JSON (engine-side focus request bookkeeping). */
export function focusEvent(focused) {
  if (typeof focused !== "boolean") {
    throw new TypeError("focus focused must be a boolean");
  }
  return JSON.stringify({ kind: "focus", focused });
}

/** Build the key event JSON. key ∈ {"tab","enter","space"} — everything else
 * is deliberately outside the v0.1 grammar (Escape is not mapped). */
export function keyEvent(key, shift = false) {
  if (!EVENT_KEYS.includes(key)) {
    throw new TypeError(`unmapped key ${JSON.stringify(key)} — supported: tab, enter, space`);
  }
  if (typeof shift !== "boolean") {
    throw new TypeError("shift must be a boolean");
  }
  return JSON.stringify({ kind: "key", key, shift });
}

/** Map a DOM KeyboardEvent-like {key|code, shiftKey} to a grammar key or null.
 * Returns null for anything outside the closed v0.1 set (no guessing). */
export function domKeyToGrammar(key) {
  switch (key) {
    case "Tab":
      return "tab";
    case "Enter":
      return "enter";
    case " ":
    case "Spacebar": // legacy
    case "Space":
      return "space";
    default:
      return null;
  }
}

/** Convert a devicePixelRatio into an exact positive integer fraction.
 * 1 → 1/1, 2 → 2/1, 1.25 → 5/4, 1.5 → 3/2 (exact decimal expansion, gcd
 * reduced; non-finite/negative inputs refuse). */
export function densityFromDevicePixelRatio(dpr) {
  if (typeof dpr !== "number" || !Number.isFinite(dpr) || dpr <= 0) {
    throw new TypeError("devicePixelRatio must be a positive finite number");
  }
  // Exact rational from the decimal expansion (devicePixelRatio is a host
  // hint; v0.1 requires integer-only JSON, so reduce to lowest terms).
  const scale = 1000;
  let num = Math.round(dpr * scale);
  let den = scale;
  const g = gcd(num, den);
  num /= g;
  den /= g;
  return { num, den };
}

function gcd(a, b) {
  let x = Math.abs(a);
  let y = Math.abs(b);
  while (y !== 0) {
    const t = x % y;
    x = y;
    y = t;
  }
  return x === 0 ? 1 : x;
}

/** Floor-rule px coordinate from a canvas-relative client offset. */
export function clientOffsetToEnginePx(point) {
  if (point == null || typeof point !== "object") {
    throw new TypeError("offset must be an object {x, y}");
  }
  const x = Math.floor(point.x);
  const y = Math.floor(point.y);
  if (!isInt(x) || !isInt(y) || x < 0 || y < 0) {
    throw new TypeError("offset must yield non-negative integer engine px");
  }
  return { x_px: x, y_px: y };
}
