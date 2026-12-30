// Leg A — recording-DOM proxy tests for the TextField native-leaf manager
// (13D-impl-3; ADR-0058 amendment §4; design §8.4; RND-R-11). The manager is
// driven against a recording DOM stand-in; zero dependencies.
import test from "node:test";
import assert from "node:assert/strict";

import { DomNativeLeafManager, NATIVE_LEAF_SELECTOR } from "../../tools/web/verify/proxy.mjs";

class RecordingElement {
  constructor(tag) {
    this.tagName = tag;
    this.listeners = new Map();
    this.style = {};
    this.className = "";
    this.autocomplete = "";
    this.spellcheck = false;
    this.value = "";
    this.removed = false;
  }
  addEventListener(type, fn) {
    this.listeners.set(type, fn);
  }
  remove() {
    this.removed = true;
  }
  fire(type, event) {
    const fn = this.listeners.get(type);
    assert.ok(fn, `no ${type} listener`);
    fn(event);
  }
}

class RecordingDocument {
  constructor() {
    this.created = [];
  }
  createElement(tag) {
    const el = new RecordingElement(tag);
    this.created.push(el);
    return el;
  }
}

class RecordingStage {
  constructor({ fail } = {}) {
    this.children = [];
    this.fail = fail ?? false;
  }
  appendChild(el) {
    if (this.fail) throw new Error("stage exploded");
    this.children.push(el);
  }
}

const rect = { x: 0, y: 0, w: 160, h: 40 };
const make = ({ stage } = {}) => {
  const document = new RecordingDocument();
  const stageEl = stage ?? new RecordingStage();
  const dispatched = [];
  const outcomes = [];
  const manager = new DomNativeLeafManager({
    document,
    stage: stageEl,
    dispatch: (json) => {
      dispatched.push(json);
      return 1;
    },
    onOutcome: (o) => outcomes.push(o),
  });
  return { document, stage: stageEl, dispatched, outcomes, manager };
};

test("ensure: creates an uncontrolled input positioned at the engine rect", () => {
  const { document, stage, manager } = make();
  const el = manager.ensure({ node: "2:0", slotKind: "text_input", rect });
  assert.equal(el.tagName, "input");
  assert.equal(el.type, "text");
  assert.equal(el.className, "nxr-native-leaf");
  assert.equal(stage.children.length, 1);
  assert.deepEqual(
    { position: el.style.position, left: el.style.left, top: el.style.top, width: el.style.width, height: el.style.height },
    { position: "absolute", left: "0px", top: "0px", width: "160px", height: "40px" },
  );
  assert.equal(document.created[0], el);
  assert.equal(NATIVE_LEAF_SELECTOR, ".nxr-native-leaf");
});

test("ensure: geometry stays engine-owned — content never resizes the proxy", () => {
  const { manager } = make();
  const el = manager.ensure({ node: "2:0", slotKind: "text_input", rect });
  el.value = "a very long line of text that would overflow a content-sized input";
  manager.ensure({ node: "2:0", slotKind: "text_input", rect });
  assert.equal(el.style.width, "160px");
  assert.equal(el.style.height, "40px");
});

test("ensure: verify-host secret hint renders a password input (default text)", () => {
  const plain = make();
  assert.equal(plain.manager.ensure({ node: "n", slotKind: "text_input", rect }).type, "text");
  const hinted = new DomNativeLeafManager({
    document: new RecordingDocument(),
    stage: new RecordingStage(),
    dispatch: () => 1,
    secretHint: true,
  });
  assert.equal(hinted.ensure({ node: "n", slotKind: "text_input", rect }).type, "password");
});

test("ensure: reuses the proxy across frames for the same node", () => {
  const { document, manager } = make();
  const a = manager.ensure({ node: "2:0", slotKind: "text_input", rect });
  const b = manager.ensure({ node: "2:0", slotKind: "text_input", rect });
  assert.equal(a, b);
  assert.equal(document.created.length, 1);
});

test("ensure: rejects non-text_input kinds and bad rects (frame refused)", () => {
  const { manager } = make();
  assert.throws(() => manager.ensure({ node: "n", slotKind: "secret_field", rect }), /unsupported slot_kind/);
  assert.throws(() => manager.ensure({ node: "n", slotKind: "text_input", rect: { ...rect, x: 1.5 } }), /integer/);
  assert.throws(() => manager.ensure({ node: "n", slotKind: "text_input", rect: { ...rect, h: -1 } }), /non-negative/);
});

test("ensure: host failure (appendChild) propagates for the frame to refuse", () => {
  const { manager } = make({ stage: new RecordingStage({ fail: true }) });
  assert.throws(() => manager.ensure({ node: "n", slotKind: "text_input", rect }), /appendChild failed/);
});

test("sync: proxies for leaves no longer presented are removed", () => {
  const { manager } = make();
  const gone = manager.ensure({ node: "gone", slotKind: "text_input", rect });
  const kept = manager.ensure({ node: "kept", slotKind: "text_input", rect });
  manager.sync(["kept"]);
  assert.equal(gone.removed, true);
  assert.equal(kept.removed, false);
});

test("input events dispatch text_edit with the proxy value", () => {
  const { manager, dispatched, outcomes } = make();
  const el = manager.ensure({ node: "2:0", slotKind: "text_input", rect });
  el.value = "hig";
  el.fire("input", {});
  assert.deepEqual(dispatched.map(JSON.parse), [{ kind: "text_edit", value: "hig" }]);
  assert.deepEqual(outcomes, [1]);
});

test("Enter keydown dispatches submit, stops propagation, window never sees it", () => {
  const { manager, dispatched } = make();
  const el = manager.ensure({ node: "2:0", slotKind: "text_input", rect });
  const event = { key: "Enter", stopped: false, stopPropagation() { this.stopped = true; } };
  el.fire("keydown", event);
  assert.deepEqual(dispatched.map(JSON.parse), [{ kind: "submit" }]);
  assert.equal(event.stopped, true);
});

test("Tab keydown passes through to the window-level handler (preorder focus)", () => {
  const { manager, dispatched } = make();
  const el = manager.ensure({ node: "2:0", slotKind: "text_input", rect });
  const event = { key: "Tab", stopped: false, stopPropagation() { this.stopped = true; } };
  el.fire("keydown", event);
  assert.equal(event.stopped, false);
  assert.equal(dispatched.length, 0);
});

test("printable keys stay inside the proxy; nothing is dispatched for them", () => {
  const { manager, dispatched } = make();
  const el = manager.ensure({ node: "2:0", slotKind: "text_input", rect });
  const event = { key: "g", stopped: false, stopPropagation() { this.stopped = true; } };
  el.fire("keydown", event);
  assert.equal(event.stopped, true);
  assert.equal(dispatched.length, 0);
});

test("outcome markers flow through onOutcome for the CI smoke to assert", () => {
  const { manager, outcomes } = make();
  const el = manager.ensure({ node: "2:0", slotKind: "text_input", rect });
  el.value = "x";
  el.fire("input", {});
  el.fire("keydown", { key: "Enter", stopPropagation() {} });
  assert.deepEqual(outcomes, [1, 1]);
});
