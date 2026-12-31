// Leg A — node recording-shim golden tests (design §10.1, PD-38/PD-39).
// Zero dependencies: `node --test tests/web/` (runs with cwd anywhere).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";

import { RecordingCanvas } from "./recording_canvas.mjs";
import { paintFrame, rectLuToPx, isSupportedCodepoint, PLACEHOLDER_FILL, PLACEHOLDER_OUTLINE } from "../../tools/web/verify/painter.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const fixture = (stem) =>
  JSON.parse(readFileSync(path.join(here, "fixtures", `${stem}.json`), "utf8"));

function paint(artifact) {
  // Default: recording native-leaf manager installed (input-edit requires
  // one; everything else never calls it).
  const canvas = new RecordingCanvas();
  const rec = recordingManager();
  const result = paintFrame(canvas, artifact, { diagnostics: [], nativeLeaves: rec.manager });
  return { canvas, result, rec };
}

// Recording native-leaf manager (a DomNativeLeafManager stand-in): the
// impl-3 contract is exercised without a DOM.
function recordingManager(impl) {
  const calls = { ensure: [], sync: [] };
  const manager = {
    ensure(leaf) {
      calls.ensure.push(leaf);
      if (impl && impl.ensure) impl.ensure(leaf);
    },
    sync(presented) {
      calls.sync.push([...presented]);
      if (impl && impl.sync) impl.sync(presented);
    },
  };
  return { manager, calls };
}

const nativeLeavesPaint = (artifact, impl) => {
  const canvas = new RecordingCanvas();
  const rec = recordingManager(impl);
  const result = paintFrame(canvas, artifact, { diagnostics: [], nativeLeaves: rec.manager });
  return { canvas, result, rec };
};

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
  // The button label ("Save", Latin) is admitted by the impl-2 text port: no diagnostics.
  assert.deepEqual(result.diagnostics, []);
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
  assert.equal(result.diagnostics.length, 0);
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

test("draw-text: admitted run draws per cluster at engine positions", () => {
  const artifact = fixture("draw-text");
  assert.equal(artifact.capabilities.draw_text, "per-cluster-filltext-subset");
  const { canvas, result } = paint(artifact);
  const cmd = artifact.list.commands.find((c) => c.cmd === "draw_text");
  const lines = cmd.lines;
  const baselineY = (cmd.frame.y + lines[0].baseline_y) / 64;
  const fills = canvas.ops.filter((op) => op[0] === "fillText");
  // exact expected values (Hello, Body/400, 16 px)
  assert.deepEqual(
    fills.map((op) => [op[1], op[2], op[3]]),
    [
      ["H", 0, 1094 / 64],
      ["e", 758 / 64, 1094 / 64],
      ["l", 1335 / 64, 1094 / 64],
      ["l", 1599 / 64, 1094 / 64],
      ["o", 1863 / 64, 1094 / 64],
    ],
  );
  assert.equal(fills[0][4], `#${artifact.theme[cmd.paint]}`);
  assert.equal(fills[0][5], 1);
  // engine-computed font, never measured
  assert.ok(canvas.ops.some((op) => op[0] === "font" && op[1] === '400 16px "Nexa Noto Sans"'));
  assert.equal(canvas.ops.filter((op) => op[0] === "measureText").length, 0);
  assert.deepEqual(result.diagnostics, []);
});

test("native-slot: text_input leaf is presented to the host proxy manager", () => {
  const artifact = fixture("native-slot");
  const cmd = artifact.list.commands.find((c) => c.cmd === "present_native_leaf");
  const { canvas, result, rec } = nativeLeavesPaint(artifact);
  // No canvas pixels for the leaf itself; no fail-closed diagnostic.
  assert.deepEqual(result.diagnostics, []);
  assert.equal(rec.calls.ensure.length, 1);
  assert.equal(rec.calls.ensure[0].node, cmd.node);
  assert.equal(rec.calls.ensure[0].slotKind, "text_input");
  assert.deepEqual(rec.calls.ensure[0].rect, rectLuToPx(cmd.rect));
  // The manager learns which leaves are still presented (stale-proxy removal).
  assert.deepEqual(rec.calls.sync, [[cmd.node]]);
  // Nothing drawn for the leaf: the host owns editing mechanics (RND-R-11).
  assert.equal(canvas.ops.filter((op) => op[0] === "fillText").length, 0);
});

test("native-slot: unsupported kind renders labelled placeholder + counted diagnostic", () => {
  const artifact = fixture("native-slot");
  const cmd = artifact.list.commands.find((c) => c.cmd === "present_native_leaf");
  cmd.slot_kind = "secret_field";
  const { canvas, result, rec } = nativeLeavesPaint(artifact);
  assert.deepEqual(result.diagnostics.map((d) => d.kind), ["native_slot_unsupported"]);
  assert.equal(result.diagnostics[0].slot_kind, "secret_field");
  // Magenta body + 4 black outline bars, like the text placeholder precedent.
  const fills = fillRects(canvas);
  assert.equal(fills.length, 5);
  assert.equal(fills[0][5], PLACEHOLDER_FILL);
  // No proxy was established for the unsupported kind.
  assert.equal(rec.calls.ensure.length, 0);
});

test("native-slot: host proxy failure refuses the frame (hard diagnostic)", () => {
  const artifact = fixture("native-slot");
  assert.throws(
    () => nativeLeavesPaint(artifact, { ensure: () => { throw new Error("appendChild failed"); } }),
    /\[structural-error\] present_native_leaf: proxy establish failed/,
  );
});

test("native-slot: missing manager refuses the frame (fail-closed)", () => {
  const artifact = fixture("native-slot");
  const canvas = new RecordingCanvas();
  assert.throws(
    () => paintFrame(canvas, artifact, { diagnostics: [] }),
    /\[structural-error\] present_native_leaf: no native-leaf manager installed/,
  );
});

test("native-slot: host sync failure refuses the frame", () => {
  const artifact = fixture("native-slot");
  assert.throws(
    () => nativeLeavesPaint(artifact, { sync: () => { throw new Error("stale removal failed"); } }),
    /\[structural-error\] present_native_leaf: proxy sync failed/,
  );
});

test("native-slot: non-integer rect refuses the frame", () => {
  const artifact = fixture("native-slot");
  const cmd = artifact.list.commands.find((c) => c.cmd === "present_native_leaf");
  cmd.rect = { ...cmd.rect, w: cmd.rect.w + 0.5 };
  assert.throws(
    () => nativeLeavesPaint(artifact),
    /rect w must be a non-negative integer LU/,
  );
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
  assert.deepEqual(result.diagnostics, []);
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
  assert.deepEqual(result.diagnostics, []);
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
  for (const stem of ["fill-rect", "focus-indicator", "text-placeholder", "draw-text", "native-slot", "clip-balance", "v2-transform-opacity", "text-ligature", "text-arabic-rejection", "text-devanagari-placeholder", "text-bidi-rejection", "input-edit", "disabled-button"]) {
    const artifact = fixture(stem);
    const a = paint(artifact);
    const b = paint(artifact);
    assert.deepEqual(a.canvas.ops, b.canvas.ops, stem);
    assert.deepEqual(a.result, b.result, stem);
  }
});

test("cjk-emoji: draw_text fail-closed with placeholder + no fillText", () => {
  const artifact = fixture("draw-text");
  // Surrogate-pair payload outside the closed subset: the painter refuses
  // the node (script/codepoint gates) and draws the visible placeholder.
  artifact.list.commands = artifact.list.commands.map((c) =>
    c.cmd === "draw_text" ? { ...c, text: "你好 👋 世界" } : c
  );
  const { canvas, result } = paint(artifact);
  assert.deepEqual(result.diagnostics.map((d) => d.kind), ["draw_text_placeholder"]);
  assert.equal(result.diagnostics[0].reason, "web-unsupported-script");
  assert.equal(canvas.ops.filter((op) => op[0] === "fillText").length, 0);
  // Magenta body + 4 black outline bars, nothing else from the text leg.
  assert.ok(canvas.ops.some((op) => op[0] === "fillRect" && op[5] === PLACEHOLDER_FILL));
});

test("fixtures carry no floats: painter inputs are all integer LU", () => {
  for (const stem of ["fill-rect", "focus-indicator", "text-placeholder", "draw-text", "native-slot", "clip-balance", "v2-transform-opacity", "text-ligature", "text-arabic-rejection", "text-devanagari-placeholder", "text-bidi-rejection", "input-edit", "disabled-button"]) {
    const raw = readFileSync(path.join(here, "fixtures", `${stem}.json`), "utf8");
    assert.ok(!/"[a-z_0-9]+":\s*-?\d+\.\d+/.test(raw), `${stem} contains a float token`);
  }
});

test("ligature: cluster map draws 'ffi' as one string at the engine position", () => {
  const artifact = fixture("text-ligature");
  const { canvas, result } = paint(artifact);
  const cmd = artifact.list.commands.find((c) => c.cmd === "draw_text");
  const baselineY = (cmd.frame.y + cmd.lines[0].baseline_y) / 64;
  const fills = canvas.ops.filter((op) => op[0] === "fillText");
  assert.deepEqual(
    fills.map((op) => [op[1], op[2], op[3]]),
    [
      ["o", 0, baselineY],
      ["ffi", 619 / 64, baselineY],
      ["c", 1587 / 64, baselineY],
      ["e", 2078 / 64, baselineY],
    ],
  );
  assert.deepEqual(result.diagnostics, []);
});

test("ligature: metrics mismatch between cmd and viewport refuses the frame", () => {
  const artifact = fixture("text-ligature");
  const cmd = artifact.list.commands.find((c) => c.cmd === "draw_text");
  cmd.metrics_id = `${cmd.metrics_id.slice(0, -2)}ff`;
  assert.throws(() => paint(artifact), /\[structural-error\] draw_text metrics_id does not match viewport/);
});

test("ligature: missing size_lu refuses the frame", () => {
  const artifact = fixture("text-ligature");
  const cmd = artifact.list.commands.find((c) => c.cmd === "draw_text");
  delete cmd.size_lu;
  assert.throws(() => paint(artifact), /size_lu/);
});

test("arabic-rejection: engine-shaped RTL Arabic fails closed to placeholder", () => {
  const artifact = fixture("text-arabic-rejection");
  const { canvas, result } = paint(artifact);
  assert.deepEqual(result.diagnostics.map((d) => d.kind), ["draw_text_placeholder"]);
  assert.equal(result.diagnostics[0].reason, "web-unsupported-script");
  assert.equal(canvas.ops.filter((op) => op[0] === "fillText").length, 0);
  assert.ok(canvas.ops.some((op) => op[0] === "fillRect" && op[5] === PLACEHOLDER_FILL));
});

test("devanagari-placeholder: engine-shaped Devanagari fails closed to placeholder", () => {
  const artifact = fixture("text-devanagari-placeholder");
  const { canvas, result } = paint(artifact);
  assert.deepEqual(result.diagnostics.map((d) => d.kind), ["draw_text_placeholder"]);
  assert.equal(result.diagnostics[0].reason, "web-unsupported-script");
  assert.equal(canvas.ops.filter((op) => op[0] === "fillText").length, 0);
  assert.ok(canvas.ops.some((op) => op[0] === "fillRect" && op[5] === PLACEHOLDER_FILL));
});

test("bidi-rejection: level-1 run in an ltr paragraph fails closed to placeholder", () => {
  const artifact = fixture("text-bidi-rejection");
  const { canvas, result } = paint(artifact);
  assert.deepEqual(result.diagnostics.map((d) => d.kind), ["draw_text_placeholder"]);
  assert.equal(result.diagnostics[0].reason, "web-unsupported-script");
  assert.equal(canvas.ops.filter((op) => op[0] === "fillText").length, 0);
});

test("decomposed Latin (combining mark) falls closed to placeholder", () => {
  const artifact = fixture("draw-text");
  artifact.list.commands = artifact.list.commands.map((c) =>
    c.cmd === "draw_text"
      ? {
          ...c,
          text: "e\u0301", // e + U+0301 COMBINING ACUTE (not in the closed subset)
          lines: [
            {
              baseline_y: c.lines[0].baseline_y,
              advance: c.lines[0].advance,
              runs: [
                {
                  face: 0,
                  script: "Latn",
                  level: 0,
                  advance: c.lines[0].runs[0].advance,
                  span: [0, 3],
                  glyphs: [
                    { id: 70, x: 0, y: 0, cluster: 0 },
                    { id: 1, x: 500, y: 0, cluster: 2 },
                  ],
                },
              ],
            },
          ],
        }
      : c,
  );
  const { canvas, result } = paint(artifact);
  assert.deepEqual(result.diagnostics.map((d) => d.kind), ["draw_text_placeholder"]);
  assert.equal(result.diagnostics[0].reason, "web-unsupported-script");
  assert.equal(canvas.ops.filter((op) => op[0] === "fillText").length, 0);
});

test("precomposed Latin (U+00E9) is admitted", () => {
  const artifact = fixture("draw-text");
  artifact.list.commands = artifact.list.commands.map((c) =>
    c.cmd === "draw_text"
      ? {
          ...c,
          text: "é", // U+00E9 precomposed
          lines: [
            {
              baseline_y: c.lines[0].baseline_y,
              advance: c.lines[0].advance,
              runs: [
                {
                  face: 0,
                  script: "Latn",
                  level: 0,
                  advance: 758,
                  span: [0, 2],
                  glyphs: [{ id: 70, x: 0, y: 0, cluster: 0 }],
                },
              ],
            },
          ],
        }
      : c,
  );
  const { canvas, result } = paint(artifact);
  assert.deepEqual(result.diagnostics, []);
  assert.equal(canvas.ops.filter((op) => op[0] === "fillText").length, 1);
  assert.equal(canvas.ops.find((op) => op[0] === "fillText")[1], "é");
});

test("faces manifest: tampered family refuses the frame", () => {
  const artifact = fixture("draw-text");
  artifact.faces[0] = { ...artifact.faces[0], family: "" };
  assert.throws(() => paint(artifact), /\[structural-error\] faces\[0\]/);
});

test("faces manifest: missing faces_license refuses the frame", () => {
  const artifact = fixture("draw-text");
  delete artifact.faces_license;
  assert.throws(() => paint(artifact), /faces_license/);
});

test("closed subset spot checks", () => {
  assert.equal(isSupportedCodepoint(0x0041), true); // 'A'
  assert.equal(isSupportedCodepoint(0x0020), true); // space
  assert.equal(isSupportedCodepoint(0x00e9), true); // é precomposed
  assert.equal(isSupportedCodepoint(0x4e2d), false); // 中
  assert.equal(isSupportedCodepoint(0x0301), false); // combining acute
  assert.equal(isSupportedCodepoint(0x2019), true); // ’
  assert.equal(isSupportedCodepoint(0x2026), true); // …
  assert.equal(isSupportedCodepoint(0x2500), false); // box drawing
  assert.equal(isSupportedCodepoint(0x0590), false); // Hebrew block edge (not in subset)
});
