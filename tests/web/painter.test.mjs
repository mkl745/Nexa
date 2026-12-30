// Leg A — node recording-shim golden tests (design §10.1, PD-38/PD-39).
// Zero dependencies: `node --test tests/web/` (runs with cwd anywhere).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";

import { RecordingCanvas } from "./recording_canvas.mjs";
import { paintFrame, rectLuToPx, PLACEHOLDER_FILL, PLACEHOLDER_OUTLINE } from "../../tools/web/verify/painter.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const fixture = (stem) =>
  JSON.parse(readFileSync(path.join(here, "fixtures", `${stem}.json`), "utf8"));

function paint(artifact) {
  const canvas = new RecordingCanvas();
  const result = paintFrame(canvas, artifact, { diagnostics: [] });
  return { canvas, result };
}

const fillRects = (canvas) => canvas.ops.filter((op) => op[0] === "fillRect");

test("fill-rect: button fill painted with token css, edges floored per RA §6.4", () => {
  const artifact = fixture("fill-rect");
  assert.equal(artifact.artifact_version, 1);
  assert.equal(artifact.list.list_version, 1);
  const { canvas, result } = paint(artifact);
  const cmd = artifact.list.commands.find((c) => c.cmd === "fill_rect");
  const px = rectLuToPx(cmd.rect);
  const fills = fillRects(canvas);
  const match = fills.find((op) => op[1] === px.x && op[2] === px.y && op[3] === px.w && op[4] === px.h);
  assert.ok(match, "the fill_rect command produced its fill");
  assert.equal(match[5], `#${artifact.theme[cmd.paint]}`);
  assert.equal(match[6], 1);
  // draw_text is fail-closed in impl-1: exactly one draw_text_placeholder diagnostic.
  assert.deepEqual(result.diagnostics.map((d) => d.kind), ["draw_text_placeholder"]);
  assert.equal(canvas.stackDepth, 0);
});

test("focus-indicator: appended after fill children, 2 dp ring bars", () => {
  const artifact = fixture("focus-indicator");
  const { canvas, result } = paint(artifact);
  const cmds = artifact.list.commands.map((c) => c.cmd);
  assert.deepEqual(cmds, ["fill_rect", "draw_text", "focus_indicator"]);
  const ring = artifact.list.commands.find((c) => c.cmd === "focus_indicator");
  const px = rectLuToPx(ring.rect);
  const css = `#${artifact.theme[ring.paint]}`;
  const ringOps = fillRects(canvas).filter((op) => op[5] === css);
  assert.equal(ringOps.length, 4);
  // Top bar spans the full ring width at y.
  assert.deepEqual(ringOps[0].slice(1, 5), [px.x, px.y, px.w, 2]);
  assert.equal(result.diagnostics.length, 1);
  assert.equal(result.diagnostics[0].kind, "draw_text_placeholder");
  assert.equal(canvas.stackDepth, 0);
});

test("text-placeholder: engine placeholder command, visible marker + counter", () => {
  const artifact = fixture("text-placeholder");
  const { canvas, result } = paint(artifact);
  const kinds = result.diagnostics.map((d) => d.kind);
  assert.deepEqual(kinds, ["text_placeholder"]);
  assert.equal(result.diagnostics[0].reason, "no shaped text binding");
  const fills = fillRects(canvas);
  // 1 magenta body + 4 black outline bars.
  assert.equal(fills.length, 5);
  assert.equal(fills[0][5], PLACEHOLDER_FILL);
  assert.equal(fills[1][5], PLACEHOLDER_OUTLINE);
  // No text was drawn.
  assert.equal(canvas.ops.filter((op) => op[0] === "fillText").length, 0);
});

test("draw-text: impl-1 fails closed with placeholder, never fillText", () => {
  const artifact = fixture("draw-text");
  assert.equal(artifact.capabilities.draw_text, "fail-closed-placeholder-until-impl-2");
  const { canvas, result } = paint(artifact);
  const kinds = result.diagnostics.map((d) => d.kind);
  assert.deepEqual(kinds, ["draw_text_placeholder"]);
  assert.equal(result.diagnostics[0].reason, "web-text-port-impl-2-pending");
  assert.equal(canvas.ops.filter((op) => op[0] === "fillText").length, 0);
});

test("native-slot: fail-closed diagnostic + outline placeholder, no DOM proxy", () => {
  const artifact = fixture("native-slot");
  const { canvas, result } = paint(artifact);
  const kinds = result.diagnostics.map((d) => d.kind);
  assert.deepEqual(kinds, ["native_slot_fail_closed"]);
  assert.equal(result.diagnostics[0].slot_kind, "text_input");
  const outlineOps = fillRects(canvas);
  assert.equal(outlineOps.length, 4);
  // No fillText, no crash: the frame refuses the leaf, not the user.
  assert.equal(canvas.ops.filter((op) => op[0] === "fillText").length, 0);
});

test("clip-balance: save/clip/restore brackets the child fill", () => {
  const artifact = fixture("clip-balance");
  const { canvas, result } = paint(artifact);
  const names = canvas.ops.map((op) => op[0]);
  const clipIndex = names.indexOf("clip");
  const fillIndex = names.findIndex((n, i) => n === "fillRect" && i > clipIndex);
  const restoreIndex = names.lastIndexOf("restore");
  assert.ok(clipIndex >= 0, "clip recorded");
  assert.ok(fillIndex > clipIndex, "child painted inside the clip");
  assert.ok(restoreIndex > fillIndex, "clip scope closed after the fill");
  assert.equal(canvas.stackDepth, 0);
  assert.deepEqual(result.diagnostics.map((d) => d.kind), ["draw_text_placeholder"]);
});

test("v2-transform-opacity: scope pairs balanced, engine permille math recorded", () => {
  const artifact = fixture("v2-transform-opacity");
  assert.equal(artifact.list.list_version, 2);
  const { canvas, result } = paint(artifact);
  const names = canvas.ops.map((op) => op[0]);
  assert.equal(names[0], "save");
  assert.equal(names[names.length - 1], "restore");
  assert.equal(names.filter((n) => n === "save").length, names.filter((n) => n === "restore").length);
  const alphas = canvas.ops.filter((op) => op[0] === "globalAlpha").map((op) => op[1]);
  for (const a of alphas) {
    assert.ok(a >= 0 && a <= 1, `alpha ${a} within [0,1]`);
  }
  // Fade at 100/200 ms: both layers mid-transition; permille compose 500.
  assert.deepEqual(alphas, [1, 0.5, 1, 0.5, 1]);
  assert.equal(canvas.stackDepth, 0);
  assert.deepEqual(
    result.diagnostics.map((d) => d.kind),
    ["draw_text_placeholder", "draw_text_placeholder"],
  );
});

test("unknown command throws [structural-error]", () => {
  const artifact = fixture("fill-rect");
  artifact.list.commands = [{ cmd: "warp_grid", node: "n" }];
  assert.throws(() => paint(artifact), /\[structural-error\] unknown command: "warp_grid"/);
});

test("unbalanced scopes in the command stream refuse the frame", () => {
  const artifact = fixture("v2-transform-opacity");
  artifact.list.commands.splice(artifact.list.commands.findIndex((c) => c.cmd === "pop_opacity"), 1);
  assert.throws(() => paint(artifact), /\[structural-error\]/);
});

test("missing theme token refuses the frame", () => {
  const artifact = fixture("fill-rect");
  delete artifact.theme[Object.keys(artifact.theme)[0]];
  const cmds = artifact.list.commands;
  const token = cmds.find((c) => c.cmd === "fill_rect").paint;
  delete artifact.theme[token];
  assert.throws(() => paint(artifact), /theme token/);
});

test("determinism: painting twice yields byte-identical op streams", () => {
  for (const stem of ["fill-rect", "focus-indicator", "text-placeholder", "draw-text", "native-slot", "clip-balance", "v2-transform-opacity"]) {
    const artifact = fixture(stem);
    const a = paint(artifact);
    const b = paint(artifact);
    assert.deepEqual(a.canvas.ops, b.canvas.ops, stem);
    assert.deepEqual(a.result, b.result, stem);
  }
});

test("cjk-emoji: draw_text fail-closed with placeholder + no fillText", () => {
  const artifact = fixture("draw-text");
  // Substitute the surrogate-pair payload the bundled fonts cannot cover;
  // the painter must not consult content — it fails every draw_text closed.
  artifact.list.commands = artifact.list.commands.map((c) =>
    c.cmd === "draw_text" ? { ...c, text: "你好 👋 世界" } : c
  );
  const { canvas, result } = paint(artifact);
  assert.deepEqual(result.diagnostics.map((d) => d.kind), ["draw_text_placeholder"]);
  assert.equal(result.diagnostics[0].reason, "web-text-port-impl-2-pending");
  assert.equal(canvas.ops.filter((op) => op[0] === "fillText").length, 0);
  // Magenta body + 4 black outline bars, nothing else from the text leg.
  assert.ok(canvas.ops.some((op) => op[0] === "fillRect" && op[5] === PLACEHOLDER_FILL));
});

test("fixtures carry no floats: painter inputs are all integer LU", () => {
  for (const stem of ["fill-rect", "focus-indicator", "text-placeholder", "draw-text", "native-slot", "clip-balance", "v2-transform-opacity"]) {
    const raw = readFileSync(path.join(here, "fixtures", `${stem}.json`), "utf8");
    assert.ok(!/"[a-z_0-9]+":\s*-?\d+\.\d+/.test(raw), `${stem} contains a float token`);
  }
});
