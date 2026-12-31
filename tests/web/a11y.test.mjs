// Leg A — recording-DOM a11y projection tests (13D-impl-4; ADR-0058
// amendment; design §9). The projection is driven against a recording DOM
// stand-in; zero dependencies. Committed fixtures (regenerated in this
// slice) supply the engine-authored semantics payload.
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import {
  A11Y_LAYER_ID,
  AriaShadowLayer,
  describeTree,
  findFocused,
  roleFor,
} from "../../tools/web/verify/a11y.mjs";

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const fixture = (stem) => JSON.parse(fs.readFileSync(path.join(repoRoot, "tests/web/fixtures", `${stem}.json`), "utf8"));

class RecordingElement {
  constructor(tag, document) {
    this.tagName = tag.toUpperCase();
    this.ownerDocument = document;
    this.listeners = new Map();
    this.children = [];
    this.parent = null;
    this.attributes = new Map();
    this.style = {};
    this.className = "";
    this.id = "";
    this.removed = false;
    this.focusCalls = 0;
    this.value = "";
  }
  addEventListener(type, fn) {
    this.listeners.set(type, fn);
  }
  setAttribute(k, v) {
    this.attributes.set(k, String(v));
  }
  getAttribute(k) {
    return this.attributes.has(k) ? this.attributes.get(k) : null;
  }
  removeAttribute(k) {
    this.attributes.delete(k);
  }
  appendChild(el) {
    if (el.parent) {
      el.parent.children = el.parent.children.filter((child) => child !== el);
    }
    this.children.push(el);
    el.parent = this;
    return el;
  }
  remove() {
    this.removed = true;
    if (this.parent) {
      this.parent.children = this.parent.children.filter((child) => child !== this);
      this.parent = null;
    }
  }
  focus() {
    this.focusCalls += 1;
    this.ownerDocument.applyFocus(this);
  }
  blur() {
    this.ownerDocument.applyBlur(this);
  }
  fire(type, event) {
    const fn = this.listeners.get(type);
    if (fn) fn(event ?? {});
  }
  attrSnapshot() {
    return Object.fromEntries([...this.attributes].sort(([a], [b]) => (a < b ? -1 : 1)));
  }
}

class RecordingDocument {
  constructor() {
    this.created = [];
    this.body = new RecordingElement("body", this);
    this.body.ownerDocument = this;
    this.activeElement = this.body;
  }
  createElement(tag) {
    const el = new RecordingElement(tag, this);
    this.created.push(el);
    return el;
  }
  applyFocus(el) {
    if (this.activeElement === el) return;
    const previous = this.activeElement;
    this.activeElement = el;
    if (previous && previous !== this.body) previous.fire("blur", { target: previous });
  }
  applyBlur(el) {
    if (this.activeElement === el) {
      this.activeElement = this.body;
    }
    el.fire("blur", { target: el });
  }
}

const makeLayer = ({ onBlurNode, onDiagnostic, proxies = new Map() } = {}) => {
  const document = new RecordingDocument();
  const proxyElements = new Map();
  const blurLog = [];
  const diagnosticLog = [];
  const layer = new AriaShadowLayer({
    document,
    host: document.body,
    getProxyEl: (id) => {
      let el = proxyElements.get(id);
      if (!el && proxies.has(id)) {
        el = document.createElement("input");
        el.type = "text";
        proxyElements.set(id, el);
        proxies.set(id, el);
      }
      return el ?? null;
    },
    onBlurNode: (id) => {
      blurLog.push(id);
      onBlurNode?.(id);
    },
    onDiagnostic: (d) => {
      diagnosticLog.push(d);
      onDiagnostic?.(d);
    },
  });
  return { document, layer, proxyElements, blurLog, diagnosticLog };
};

// A minimal, engine-shaped artifact carrying one node of each interesting
// role; `focus` names the node id that starts focused (or null).
const makeArtifact = ({ focus = null } = {}) => ({
  artifact_version: 1,
  list_version: 1,
  semantics: {
    version: 1,
    layout_version: 1,
    viewport_dir: "ltr",
    root: {
      id: "context:0@0",
      role: "container",
      label: null,
      hint: null,
      value: null,
      state: { disabled: false, focused: focus === "context:0@0", checked: null, expanded: null, busy: null },
      focusable: false,
      focus_order: null,
      children: [
        {
          id: "context:1@0",
          role: "heading",
          label: "Settings",
          hint: null,
          value: null,
          state: { disabled: false, focused: focus === "context:1@0", checked: null, expanded: null, busy: null },
          focusable: false,
          focus_order: null,
          children: [],
        },
        {
          id: "context:2@0",
          role: "button",
          label: "Save",
          hint: null,
          value: null,
          state: { disabled: false, focused: focus === "context:2@0", checked: null, expanded: null, busy: null },
          focusable: true,
          focus_order: 0,
          children: [],
        },
        {
          id: "context:3@0",
          role: "text_input",
          label: "Search",
          hint: null,
          value: null,
          state: { disabled: false, focused: focus === "context:3@0", checked: null, expanded: null, busy: null },
          focusable: true,
          focus_order: 1,
          children: [],
        },
        {
          id: "context:4@0",
          role: "image",
          label: null,
          hint: null,
          value: null,
          state: { disabled: false, focused: false, checked: null, expanded: null, busy: null },
          focusable: false,
          focus_order: null,
          children: [],
        },
        {
          id: "context:5@0",
          role: "scroll_view",
          label: "Messages",
          hint: null,
          value: null,
          state: { disabled: false, focused: false, checked: null, expanded: null, busy: null },
          focusable: false,
          focus_order: null,
          children: [
            {
              id: "context:6@0",
              role: "button",
              label: null,
              hint: null,
              value: null,
              state: { disabled: true, focused: false, checked: null, expanded: null, busy: null },
              focusable: false,
              focus_order: null,
              children: [],
            },
          ],
        },
      ],
    },
    diagnostics: [{ node: "context:4@0", message: "image is missing a label" }],
  },
});

const focusedIds = (document) =>
  document.created.filter((el) => document.activeElement === el).map((el) => el.getAttribute("data-nxr-node"));

test("describeTree flattens the tree in preorder with engine flags", () => {
  const flat = describeTree(makeArtifact().semantics.root);
  assert.deepEqual(
    flat.map((n) => n.id),
    ["context:0@0", "context:1@0", "context:2@0", "context:3@0", "context:4@0", "context:5@0", "context:6@0"],
  );
  const button = flat.find((n) => n.id === "context:2@0");
  assert.equal(button.role, "button");
  assert.equal(button.focusOrder, 0);
  assert.equal(button.focusable, true);
  assert.equal(button.disabled, false);
  const disabled = flat.find((n) => n.id === "context:6@0");
  assert.equal(disabled.disabled, true);
  assert.equal(disabled.focusable, false);
  assert.equal(disabled.focusOrder, null);
});

test("describeTree fails closed on an unknown role", () => {
  const artifact = makeArtifact();
  artifact.semantics.root.role = "widget";
  assert.throws(() => describeTree(artifact.semantics.root), /unknown semantics role/);
});

test("findFocused returns the single focused node or null", () => {
  assert.equal(findFocused(makeArtifact().semantics.root), null);
  assert.equal(findFocused(makeArtifact({ focus: "context:2@0" }).semantics.root), "context:2@0");
  assert.equal(findFocused(makeArtifact({ focus: "context:3@0" }).semantics.root), "context:3@0");
});

test("roleFor maps the closed v1 vocabulary", () => {
  assert.equal(roleFor("button"), "button");
  assert.equal(roleFor("text"), "text");
  assert.equal(roleFor("heading"), "heading");
  assert.equal(roleFor("image"), "img");
  assert.equal(roleFor("scroll_view"), "region");
  assert.equal(roleFor("container"), "group");
  assert.equal(roleFor("text_input"), "textbox");
  assert.throws(() => roleFor("slider"), /unknown semantics role/);
});

test("apply builds a visually-hidden, aria-hidden=false layer (canvas irrelevant here)", () => {
  const { document, layer } = makeLayer();
  layer.apply(makeArtifact());
  const layerEl = document.body.children.find((el) => el.id === A11Y_LAYER_ID);
  assert.ok(layerEl, "layer element exists");
  assert.equal(layerEl.getAttribute("aria-hidden"), "false");
  assert.match(layerEl.style.cssText ?? "", /clip:rect\(0 0 0 0\)|clip-path/);
  assert.equal(layerEl.parent, document.body);
});

test("apply maps roles: heading(level 1), img, region(+label), text, group, button", () => {
  const { layer } = makeLayer();
  layer.apply(makeArtifact());
  const byNode = new Map([...layer.elements].map(([id, el]) => [id, el]));
  const heading = byNode.get("context:1@0");
  assert.equal(heading.getAttribute("role"), "heading");
  assert.equal(heading.getAttribute("aria-level"), "1");
  assert.equal(heading.getAttribute("aria-label"), "Settings");
  assert.equal(byNode.get("context:2@0").getAttribute("role"), "button");
  const image = byNode.get("context:4@0");
  assert.equal(image.getAttribute("role"), "img");
  assert.equal(image.getAttribute("aria-label"), null, "no label attribute when missing");
  const region = byNode.get("context:5@0");
  assert.equal(region.getAttribute("role"), "region");
  assert.equal(region.getAttribute("aria-label"), "Messages");
  assert.equal(byNode.get("context:0@0").getAttribute("role"), "group");
  assert.equal(byNode.get("context:6@0").getAttribute("aria-disabled"), "true");
});

test("non-text_input nodes get tabindex = focus_order + 1; others none", () => {
  const { layer } = makeLayer();
  layer.apply(makeArtifact());
  assert.equal(layer.elements.get("context:2@0").getAttribute("tabindex"), "1");
  assert.equal(layer.elements.get("context:6@0").getAttribute("tabindex"), null);
  assert.equal(layer.elements.get("context:1@0").getAttribute("tabindex"), null);
});

test("text_input is embodied by the proxy, never by a layer element", () => {
  const { layer, proxyElements } = makeLayer({ proxies: new Map([["context:3@0", true]]) });
  layer.apply(makeArtifact());
  assert.equal(layer.elements.has("context:3@0"), false, "no layer element for text_input");
  const proxy = proxyElements.get("context:3@0");
  assert.ok(proxy, "proxy exists");
  assert.equal(proxy.getAttribute("role"), "textbox");
  assert.equal(proxy.getAttribute("aria-label"), "Search");
  assert.equal(proxy.getAttribute("aria-disabled"), "false");
  assert.equal(proxy.getAttribute("tabindex"), "2");
});

test("tab order across layer and proxies equals the engine preorder", () => {
  const { layer, proxyElements } = makeLayer({ proxies: new Map([["context:3@0", true]]) });
  layer.apply(makeArtifact());
  const button = layer.elements.get("context:2@0");
  const proxy = proxyElements.get("context:3@0");
  assert.equal(button.getAttribute("tabindex"), "1");
  assert.equal(proxy.getAttribute("tabindex"), "2");
});

test("focused node receives DOM focus on apply (never a steal otherwise)", () => {
  const { document, layer } = makeLayer();
  layer.apply(makeArtifact({ focus: "context:2@0" }));
  assert.equal(document.activeElement, layer.elements.get("context:2@0"));
  assert.equal(document.activeElement.focusCalls, 1);
  // A re-apply of the same artifact must not re-focus.
  layer.apply(makeArtifact({ focus: "context:2@0" }));
  assert.equal(layer.elements.get("context:2@0").focusCalls, 1);
  // No focused node ⇒ nothing is stolen; body keeps focus.
  const { document: doc2, layer: layer2 } = makeLayer();
  layer2.apply(makeArtifact());
  assert.equal(doc2.activeElement, doc2.body);
});

test("focused text_input focuses the proxy, not a layer element", () => {
  const { document, layer, proxyElements } = makeLayer({ proxies: new Map([["context:3@0", true]]) });
  layer.apply(makeArtifact({ focus: "context:3@0" }));
  const proxy = proxyElements.get("context:3@0");
  assert.equal(document.activeElement, proxy);
  assert.equal(layer.elements.has("context:3@0"), false);
});

test("synthetic blur during focus sync is not mirrored back; genuine blur is", () => {
  const { layer, blurLog, proxyElements } = makeLayer({ proxies: new Map([["context:3@0", true]]) });
  // Frame 1: focus on the button — activeElement becomes the layer button.
  layer.apply(makeArtifact({ focus: "context:2@0" }));
  assert.deepEqual(blurLog, []);
  // Frame 2: the engine moved focus to the text_input (proxy). The blur of
  // the button is synthetic (the artifact already says otherwise) — the
  // layer must not mirror it back to the engine.
  layer.apply(makeArtifact({ focus: "context:3@0" }));
  assert.deepEqual(blurLog, [], "synthetic blur must not reach onBlurNode");
  // Genuine blur: DOM focus leaves the text_input proxy while the held
  // artifact still marks it focused (e.g. the user clicked empty space).
  const proxy = proxyElements.get("context:3@0");
  proxy.blur();
  assert.deepEqual(blurLog, ["context:3@0"], "genuine blur mirrors back");
});

test("stale layer elements are removed when nodes unmount", () => {
  const { layer } = makeLayer();
  layer.apply(makeArtifact());
  const before = new Set(layer.elements.keys());
  assert.ok(before.has("context:4@0"));
  // Apply a smaller tree (image gone).
  const artifact = makeArtifact();
  const rootChildren = artifact.semantics.root.children;
  artifact.semantics.root.children = rootChildren.filter((node) => node.id !== "context:4@0");
  layer.apply(artifact);
  assert.equal(layer.elements.has("context:4@0"), false, "unmounted node removed");
  assert.equal(layer.elements.get("context:4@0"), undefined);
});

test("engine diagnostics are surfaced, never invented", () => {
  const { layer, diagnosticLog } = makeLayer();
  layer.apply(makeArtifact());
  assert.equal(diagnosticLog.length, 1);
  assert.deepEqual(diagnosticLog[0], {
    kind: "a11y_diagnostic",
    node: "context:4@0",
    message: "image is missing a label",
  });
});

test("apply throws on a missing or malformed semantics key (fail-closed)", () => {
  const { layer } = makeLayer();
  assert.throws(() => layer.apply({}), /missing `semantics`/);
  assert.throws(() => layer.apply({ semantics: { version: 2 } }), /unsupported semantics version/);
});

test("apply is attribute-deterministic across replays", () => {
  const { layer } = makeLayer();
  const artifact = makeArtifact();
  layer.apply(artifact);
  const first = new Map([...layer.elements].map(([id, el]) => [id, el.attrSnapshot()]));
  layer.apply(artifact);
  const second = new Map([...layer.elements].map(([id, el]) => [id, el.attrSnapshot()]));
  assert.deepEqual([...second], [...first]);
});

test("fixture: disabled-button carries disabled button semantics (aria-disabled)", () => {
  const artifact = fixture("disabled-button");
  const flat = describeTree(artifact.semantics.root);
  const button = flat.find((n) => n.role === "button");
  assert.equal(button.disabled, true);
  const { layer } = makeLayer();
  layer.apply(artifact);
  const el = [...layer.elements.values()].find((candidate) => candidate.getAttribute("role") === "button");
  assert.equal(el.getAttribute("aria-disabled"), "true");
});

test("fixture: focus-indicator starts focused and grabs DOM focus on load", () => {
  const artifact = fixture("focus-indicator");
  const { document, layer } = makeLayer();
  layer.apply(artifact);
  const focused = findFocused(artifact.semantics.root);
  assert.ok(focused, "fixture has a focused node");
  const el = layer.elements.get(focused);
  assert.equal(document.activeElement, el);
  assert.equal(el.getAttribute("role"), "button");
  assert.equal(el.getAttribute("tabindex"), "1");
});

test("fixture: input-edit projects text_input to the proxy (no layer element)", () => {
  const artifact = fixture("input-edit");
  const flat = describeTree(artifact.semantics.root);
  const textInput = flat.find((n) => n.role === "text_input");
  assert.ok(textInput, "fixture has a text_input");
  const { layer, proxyElements } = makeLayer({ proxies: new Map([[textInput.id, true]]) });
  layer.apply(artifact);
  assert.equal(layer.elements.has(textInput.id), false);
  assert.equal(layer.focusedNodeId(), null, "session fixture starts unfocused");
  const proxy = proxyElements.get(textInput.id);
  assert.equal(proxy.getAttribute("role"), "textbox");
  assert.equal(proxy.getAttribute("aria-label"), "Search");
});

// The verify host bridges the two NodeId serializations (semantics IR
// `context:…` vs scene/DisplayList `slot:key`) with a fail-closed codec
// (tools/web/verify/ids.mjs). These tests pin that bridge.
import { semanticsIdToSceneNodeId } from "../../tools/web/verify/ids.mjs";

test("semanticsIdToSceneNodeId maps a single frame", () => {
  assert.equal(semanticsIdToSceneNodeId("context:1@0"), "1:0");
  assert.equal(semanticsIdToSceneNodeId("context:12@345"), "12:345");
});

test("semanticsIdToSceneNodeId maps nested frames", () => {
  assert.equal(semanticsIdToSceneNodeId("context:1@0/2@3/4@5"), "1:0/2:3/4:5");
});

test("semanticsIdToSceneNodeId maps the synthetic root", () => {
  assert.equal(semanticsIdToSceneNodeId("synthetic:root"), "synthetic_root");
});

test("semanticsIdToSceneNodeId fails closed on everything else", () => {
  for (const bad of [
    "context:root",
    "context:",
    "context:",
    "context:@0",
    "context:1@",
    "context:1",
    "context:a@b",
    "context:1@b",
    "context:-1@0",
    "context:1@0//2@0",
    "1:0",
    "synthetic_root",
    "garbage",
    "CONTEXT:1@0",
    "",
  ]) {
    assert.equal(semanticsIdToSceneNodeId(bad), null, `expected null for ${JSON.stringify(bad)}`);
  }
  assert.equal(semanticsIdToSceneNodeId(null), null);
  assert.equal(semanticsIdToSceneNodeId(undefined), null);
  assert.equal(semanticsIdToSceneNodeId(42), null);
});
