// Recording Canvas 2D stand-in for the node recording-shim (Leg A, design §10.1).
//
// Implements exactly the Canvas surface the painter (tools/web/verify/painter.mjs)
// uses and records every call as a flat op array, so goldens assert the exact
// ordered stream without any browser. No rasterization happens here — that is
// Leg C (CI-authoritative Playwright job; PD-38).

export class RecordingCanvas {
  constructor() {
    this.ops = [];
    this._fillStyle = "#000000";
    this._globalAlpha = 1;
    this._stackDepth = 0;
  }

  save() {
    this.ops.push(["save"]);
    this._stackDepth += 1;
  }

  restore() {
    this.ops.push(["restore"]);
    this._stackDepth = Math.max(0, this._stackDepth - 1);
  }

  translate(x, y) {
    this.ops.push(["translate", x, y]);
  }

  clearRect(x, y, w, h) {
    this.ops.push(["clearRect", x, y, w, h]);
  }

  fillRect(x, y, w, h) {
    this.ops.push(["fillRect", x, y, w, h, this._fillStyle, this._globalAlpha]);
  }

  beginPath() {
    this.ops.push(["beginPath"]);
  }

  rect(x, y, w, h) {
    this.ops.push(["rect", x, y, w, h]);
  }

  clip() {
    this.ops.push(["clip"]);
  }

  fillText(text, x, y) {
    this.ops.push(["fillText", text, x, y, this._fillStyle, this._globalAlpha]);
  }

  get font() {
    return this._font ?? "10px sans-serif";
  }

  set font(value) {
    this._font = value;
    this.ops.push(["font", value]);
  }

  get textBaseline() {
    return this._textBaseline ?? "alphabetic";
  }

  set textBaseline(value) {
    this._textBaseline = value;
    this.ops.push(["textBaseline", value]);
  }

  get fillStyle() {
    return this._fillStyle;
  }

  set fillStyle(value) {
    this._fillStyle = value;
    this.ops.push(["fillStyle", value]);
  }

  get globalAlpha() {
    return this._globalAlpha;
  }

  set globalAlpha(value) {
    this._globalAlpha = value;
    this.ops.push(["globalAlpha", value]);
  }

  get stackDepth() {
    return this._stackDepth;
  }
}
