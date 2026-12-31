// Leg A — host event-normalization grammar tests (13D-impl-3; ADR-0058
// amendment §1; design §8.4). Zero dependencies: `node --test`.
import test from "node:test";
import assert from "node:assert/strict";

import {
  clickEvent,
  textEditEvent,
  submitEvent,
  focusEvent,
  keyEvent,
  domKeyToGrammar,
  densityFromDevicePixelRatio,
  clientOffsetToEnginePx,
  EVENT_KEYS,
} from "../../tools/web/verify/events.mjs";

test("click: integer px point + integer density fraction", () => {
  const json = clickEvent({ x_px: 10, y_px: 54 }, { num: 2, den: 1 });
  assert.deepEqual(JSON.parse(json), {
    kind: "click",
    point: { x_px: 10, y_px: 54 },
    density: { num: 2, den: 1 },
  });
});

test("click: floats in the point are refused (floor rule is the host's job)", () => {
  assert.throws(() => clickEvent({ x_px: 10.5, y_px: 54 }, { num: 1, den: 1 }), /integers/);
  assert.throws(() => clickEvent({ x_px: 10, y_px: 54.25 }, { num: 1, den: 1 }), /integers/);
});

test("click: negative coordinates are refused", () => {
  assert.throws(() => clickEvent({ x_px: -1, y_px: 54 }, { num: 1, den: 1 }), />= 0/);
});

test("click: density den == 0 is refused", () => {
  assert.throws(() => clickEvent({ x_px: 1, y_px: 1 }, { num: 1, den: 0 }), /den/);
});

test("click: non-integer density is refused at the boundary", () => {
  // 2.0 is exactly integral (Number.isInteger(2.0) === true) and is accepted;
  // a fractional density is not — it would smuggle a float token into JSON.
  assert.doesNotThrow(() => clickEvent({ x_px: 1, y_px: 1 }, { num: 2.0, den: 1 }));
  assert.throws(() => clickEvent({ x_px: 1, y_px: 1 }, { num: 2.5, den: 1 }), /integer/);
  assert.throws(() => clickEvent({ x_px: 1, y_px: 1 }, { num: 1, den: 1.5 }), /integer/);
});

test("text_edit: value travels as a JSON string, integers untouched", () => {
  const json = textEditEvent("hello");
  assert.deepEqual(JSON.parse(json), { kind: "text_edit", value: "hello" });
  assert.throws(() => textEditEvent(42), /string/);
});

test("submit/focus/key: exact grammar shapes", () => {
  assert.deepEqual(JSON.parse(submitEvent()), { kind: "submit" });
  assert.deepEqual(JSON.parse(focusEvent(true)), { kind: "focus", focused: true });
  assert.deepEqual(JSON.parse(focusEvent(false)), { kind: "focus", focused: false });
  assert.deepEqual(JSON.parse(keyEvent("tab", true)), { kind: "key", key: "tab", shift: true });
  assert.deepEqual(JSON.parse(keyEvent("enter")), { kind: "key", key: "enter", shift: false });
  assert.deepEqual(JSON.parse(keyEvent("space", false)), { kind: "key", key: "space", shift: false });
});

test("key: anything outside tab/enter/space is refused (Escape stays unmapped)", () => {
  for (const bad of ["escape", "Escape", "backspace", "", "Tab", "arrowleft"]) {
    assert.throws(() => keyEvent(bad), /unmapped key/);
  }
  assert.throws(() => keyEvent("tab", "yes"), /boolean/);
  assert.deepEqual(EVENT_KEYS, ["tab", "enter", "space"]);
});

test("focus: non-boolean refused", () => {
  assert.throws(() => focusEvent(1), /boolean/);
});

test("domKeyToGrammar: closed mapping, case-sensitive DOM names", () => {
  assert.equal(domKeyToGrammar("Tab"), "tab");
  assert.equal(domKeyToGrammar("Enter"), "enter");
  assert.equal(domKeyToGrammar(" "), "space");
  assert.equal(domKeyToGrammar("Spacebar"), "space");
  assert.equal(domKeyToGrammar("Escape"), null);
  assert.equal(domKeyToGrammar("a"), null);
  assert.equal(domKeyToGrammar("F5"), null);
});

test("densityFromDevicePixelRatio: exact reduced integer fractions", () => {
  assert.deepEqual(densityFromDevicePixelRatio(1), { num: 1, den: 1 });
  assert.deepEqual(densityFromDevicePixelRatio(2), { num: 2, den: 1 });
  assert.deepEqual(densityFromDevicePixelRatio(1.5), { num: 3, den: 2 });
  assert.deepEqual(densityFromDevicePixelRatio(1.25), { num: 5, den: 4 });
  assert.deepEqual(densityFromDevicePixelRatio(3), { num: 3, den: 1 });
  for (const bad of [0, -1, Number.NaN, Number.POSITIVE_INFINITY, "2"]) {
    assert.throws(() => densityFromDevicePixelRatio(bad), /positive finite number/);
  }
});

test("clientOffsetToEnginePx: floor rule, non-negative", () => {
  assert.deepEqual(clientOffsetToEnginePx({ x: 10.9, y: 54.1 }), { x_px: 10, y_px: 54 });
  assert.deepEqual(clientOffsetToEnginePx({ x: 0, y: 0 }), { x_px: 0, y_px: 0 });
  assert.throws(() => clientOffsetToEnginePx({ x: -0.5, y: 0 }), /non-negative/);
  assert.throws(() => clientOffsetToEnginePx(null), /object/);
});

test("grammar JSON never carries a float token", () => {
  const samples = [
    clickEvent({ x_px: 1, y_px: 2 }, { num: 5, den: 4 }),
    textEditEvent("v"),
    submitEvent(),
    focusEvent(true),
    keyEvent("space"),
  ];
  for (const s of samples) {
    assert.ok(!/"\s*:\s*-?\d+\.\d+/.test(s), s);
  }
});
