// ARIA shadow projection for the 13D web verify host (13D-impl-4;
// ADR-0058 amendment; design §9).
//
// The frame artifact carries the engine's canonical Semantics IR document
// (A11Y §3.1: {version, layout_version, viewport_dir, root, diagnostics}).
// This module projects it onto a **visually-hidden** layer: one element per
// semantic node — except `text_input`, which is embodied by the DOM
// <input> proxy (the host-owned editing surface; design §8.4). The canvas
// carries aria-hidden="true" (index.html); the layer is never painted,
// never resized, and is pointer-events:none.
//
// Contract (design §9; WEB_RENDERER.md is normative):
//   * roles mapped 1:1 — button→button, text→text, heading→heading
//     (fixed aria-level="1"), image→img, scroll_view→region
//     (+aria-label when any), container→group (structural);
//     text_input→textbox (realized by the proxy, not a layer element);
//   * labels are the engine-resolved §3.2 strings (full strings — screen
//     readers see words, never per-glyph fragments, design §6.4);
//   * aria-disabled mirrors `state.disabled`; tab order equals the engine
//     `focus_order` preorder (tabindex = focus_order + 1);
//   * DOM focus follows the artifact's `state.focused` node and never
//     steals (focus() is called only when document.activeElement differs);
//   * a DOM blur mirrors back via the injected onBlurNode callback ONLY
//     when the latest held artifact still marks that node focused —
//     synthetic blurs caused by the sync itself are ignored (this class
//     updates `held` before applying DOM focus, which is what makes the
//     distinction);
//   * live regions do not exist in v0.1 — this module never emits
//     aria-live / role="status" / role="alert"; the engine's
//     checked/expanded/busy are always null in v0.1 and are rejected by
//     the artifact validator if not;
//   * engine diagnostics (missing labels etc.) are surfaced via
//     onDiagnostic — never invented, never fatal on their own (the frame
//     was committed by the engine; these are warnings for the host UI).
//
// DOM access goes through the injected `document`/`host` so Leg A can drive
// this against a recording stand-in (node --test) while the verify page uses
// the real document. No globals beyond the injected inputs; no eval; no
// network; no wall clock.

export const A11Y_LAYER_ID = "nxr-a11y-layer";

const ROLE_MAP = new Map([
  ["button", "button"],
  ["text", "text"],
  ["heading", "heading"],
  ["image", "img"],
  ["scroll_view", "region"],
  ["container", "group"],
]);

const KNOWN_ROLES = new Set(["button", "text_input", "text", "heading", "image", "scroll_view", "container"]);

/** ARIA role for a semantics role. text_input maps to "textbox" by
 * contract but is realized by the proxy element, never by a layer element.
 * Throws on unknown roles (fail-closed; the artifact validator has
 * already closed the vocabulary — this is defense in depth). */
export function roleFor(role) {
  if (role === "text_input") return "textbox"; // contract role; realized by the proxy
  const mapped = ROLE_MAP.get(role);
  if (mapped === undefined) {
    throw new Error(`unknown semantics role ${JSON.stringify(role)}`);
  }
  return mapped;
}

/** Flatten the semantics tree into preorder descriptors.
 * Throws on any structural defect (fail-closed). */
export function describeTree(root, depth = 0, out = []) {
  if (depth > 64) {
    throw new Error("semantics tree exceeds 64 levels");
  }
  if (root === null || typeof root !== "object" || Array.isArray(root)) {
    throw new Error("semantics node must be an object");
  }
  const role = root.role;
  if (!KNOWN_ROLES.has(role)) {
    throw new Error(`unknown semantics role ${JSON.stringify(role)}`);
  }
  if (typeof root.id !== "string" || root.id.length === 0) {
    throw new Error("semantics node is missing a non-empty `id`");
  }
  const state = root.state;
  if (state === null || typeof state !== "object") {
    throw new Error(`semantics node ${root.id} is missing \`state\``);
  }
  if (typeof state.disabled !== "boolean" || typeof state.focused !== "boolean") {
    throw new Error(`semantics node ${root.id} state must carry boolean disabled/focused`);
  }
  out.push({
    id: root.id,
    role,
    label: typeof root.label === "string" && root.label.length > 0 ? root.label : null,
    disabled: state.disabled,
    focused: state.focused,
    focusable: root.focusable === true,
    focusOrder: Number.isInteger(root.focus_order) ? root.focus_order : null,
    depth,
  });
  const children = root.children;
  if (!Array.isArray(children)) {
    throw new Error(`semantics node ${root.id} is missing \`children\``);
  }
  for (const child of children) {
    describeTree(child, depth + 1, out);
  }
  return out;
}

/** The id of the single focused node, or null. */
export function findFocused(root) {
  if (root === null || typeof root !== "object") return null;
  if (root.state && root.state.focused === true) return root.id;
  const children = Array.isArray(root.children) ? root.children : [];
  for (const child of children) {
    const found = findFocused(child);
    if (found !== null) return found;
  }
  return null;
}

const VISUALLY_HIDDEN_CSS = [
  "position:absolute",
  "width:1px",
  "height:1px",
  "padding:0",
  "margin:-1px",
  "overflow:hidden",
  "clip:rect(0 0 0 0)",
  "clip-path:inset(50%)",
  "white-space:nowrap",
  "border:0",
  "pointer-events:none",
].join(";");

export class AriaShadowLayer {
  /**
   * @param {object} deps
   * @param {object} deps.document - DOM document (or recording stand-in)
   * @param {object} deps.host - element the layer is appended to (body)
   * @param {(nodeId: string) => object|null} [deps.getProxyEl] - proxy
   *        element for a text_input node (the host-owned editing surface)
   * @param {(nodeId: string) => void} [deps.onBlurNode] - called on DOM blur
   *        of a host element; the callback decides whether the engine still
   *        considers the node focused and mirrors Focus{focused:false}
   * @param {(diagnostic: {kind: string, node: string, message: string}) => void} [deps.onDiagnostic]
   */
  constructor({ document, host, getProxyEl, onBlurNode, onDiagnostic }) {
    if (!document || typeof document.createElement !== "function") {
      throw new TypeError("AriaShadowLayer: a DOM-like document is required");
    }
    if (!host || typeof host.appendChild !== "function") {
      throw new TypeError("AriaShadowLayer: a host element is required");
    }
    this.document = document;
    this.host = host;
    this.getProxyEl = typeof getProxyEl === "function" ? getProxyEl : () => null;
    this.onBlurNode = typeof onBlurNode === "function" ? onBlurNode : () => {};
    this.onDiagnostic = typeof onDiagnostic === "function" ? onDiagnostic : () => {};
    /** @type {Map<string, object>} id → layer element (text_input excluded) */
    this.elements = new Map();
    /** @type {object|null} the last artifact this layer applied (held for blur disambiguation) */
    this.held = null;
    this.layer = null;
    this._wired = new WeakSet();
  }

  /** The single artifact-marked focused node id, or null (held artifact). */
  focusedNodeId() {
    if (!this.held) return null;
    return findFocused(this.held?.semantics?.root);
  }

  ensureLayer() {
    if (this.layer) return this.layer;
    const layer = this.document.createElement("div");
    layer.id = A11Y_LAYER_ID;
    layer.className = "nxr-a11y-layer";
    layer.setAttribute("aria-hidden", "false");
    if (typeof layer.style === "object" && layer.style !== null) {
      layer.style.cssText = VISUALLY_HIDDEN_CSS;
    }
    this.host.appendChild(layer);
    this.layer = layer;
    return layer;
  }

  wireBlur(el, nodeId) {
    if (this._wired.has(el)) return;
    this._wired.add(el);
    if (typeof el.addEventListener !== "function") return;
    el.addEventListener("blur", () => {
      // Only a genuine blur (the held artifact still marks this node
      // focused) may mirror back into the engine; synthetic blurs caused by
      // this class's own focus sync see the fresh artifact and are ignored.
      if (this.focusedNodeId() === nodeId) {
        this.onBlurNode(nodeId);
      }
    });
  }

  setTabStop(el, node) {
    if (node.focusable && Number.isInteger(node.focusOrder)) {
      el.setAttribute("tabindex", String(node.focusOrder + 1));
    } else if (typeof el.removeAttribute === "function") {
      el.removeAttribute("tabindex");
    }
  }

  setLabel(el, node) {
    if (node.label) {
      el.setAttribute("aria-label", node.label);
    } else if (typeof el.removeAttribute === "function") {
      el.removeAttribute("aria-label");
    }
  }

  applyNode(el, node) {
    if (node.role === "heading") {
      el.setAttribute("aria-level", "1");
    } else if (typeof el.removeAttribute === "function") {
      el.removeAttribute("aria-level");
    }
    this.setLabel(el, node);
    el.setAttribute("aria-disabled", node.disabled ? "true" : "false");
    this.setTabStop(el, node);
  }

  /** Sync the proxy element that embodies a text_input node. */
  syncProxy(node) {
    const el = this.getProxyEl(node.id);
    if (!el) return; // proxy not presented this frame — nothing to embody
    el.setAttribute("role", "textbox");
    this.setLabel(el, node);
    el.setAttribute("aria-disabled", node.disabled ? "true" : "false");
    this.setTabStop(el, node);
    this.wireBlur(el, node.id);
  }

  /** Reconcile the layer against `artifact` and sync DOM focus.
   * Throws on any structural defect (the caller refuses the frame). */
  apply(artifact) {
    const sem = artifact?.semantics;
    if (sem === null || typeof sem !== "object" || Array.isArray(sem)) {
      throw new Error("artifact is missing `semantics`");
    }
    if (sem.version !== 1) {
      throw new Error(`unsupported semantics version ${String(sem.version)}`);
    }
    const flat = describeTree(sem.root);
    const byId = new Map(flat.map((entry) => [entry.id, entry]));
    // Update the held artifact BEFORE any DOM focus happens — this is what
    // lets blur handlers distinguish synthetic blurs from genuine ones.
    this.held = artifact;
    const layer = this.ensureLayer();
    const layered = new Set();
    // Nested reconciliation over the raw tree (describeTree stays the flat,
    // testable view). DOM order is rebuilt by appendChild in preorder.
    const walkRaw = (rawNode, parentEl, depth) => {
      if (depth > 64) throw new Error("semantics tree exceeds 64 levels");
      const role = rawNode?.role;
      if (!KNOWN_ROLES.has(role)) {
        throw new Error(`unknown semantics role ${JSON.stringify(role)}`);
      }
      const id = rawNode?.id;
      const node = byId.get(id);
      if (!node) throw new Error(`internal: node ${String(id)} missing from descriptors`);
      const children = Array.isArray(rawNode.children) ? rawNode.children : [];
      if (role === "text_input") {
        this.syncProxy(node);
        for (const child of children) walkRaw(child, parentEl, depth + 1);
        return;
      }
      let el = this.elements.get(node.id);
      if (!el) {
        el = this.document.createElement("span");
        el.className = "nxr-a11y-node";
        el.setAttribute("data-nxr-node", node.id);
        this.wireBlur(el, node.id);
        this.elements.set(node.id, el);
      }
      el.setAttribute("role", roleFor(role));
      this.applyNode(el, node);
      layered.add(node.id);
      parentEl.appendChild(el);
      for (const child of children) walkRaw(child, el, depth + 1);
    };
    walkRaw(sem.root, layer, 0);
    // Remove stale layer elements (unmounted nodes).
    for (const [id, el] of [...this.elements]) {
      if (layered.has(id)) continue;
      if (typeof el.remove === "function") el.remove();
      this.elements.delete(id);
    }
    // Engine diagnostics are surfaced, never invented and never fatal.
    const diagnostics = Array.isArray(sem.diagnostics) ? sem.diagnostics : [];
    for (const d of diagnostics) {
      this.onDiagnostic({ kind: "a11y_diagnostic", node: String(d?.node ?? ""), message: String(d?.message ?? "") });
    }
    // Focus sync (artifact → DOM): never steals — only called when the
    // activeElement is not already the focused node's element.
    const focused = flat.find((entry) => entry.focused);
    if (focused) {
      const target = focused.role === "text_input" ? this.getProxyEl(focused.id) : this.elements.get(focused.id);
      if (target && typeof target.focus === "function" && this.document.activeElement !== target) {
        target.focus({ preventScroll: true });
      }
    }
    return { nodes: flat.length, diagnostics: diagnostics.length, focusedNode: focused ? focused.id : null };
  }
}
