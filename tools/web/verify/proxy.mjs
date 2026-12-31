// DOM native-leaf proxy manager for the 13D web verify host (ADR-0058
// amendment, impl-3; design §8.4; RND-R-11).
//
// The engine owns geometry; the host owns editing mechanics. v0.1 kind is
// `text_input` only: an uncontrolled <input type="text"> absolutely
// positioned at the engine rect in integer px, never content-resized. One
// proxy per presented leaf, reused across frames, removed when the frame no
// longer presents it. Host failure ⇒ throw — the painter turns that into a
// hard diagnostic and refuses the frame.
//
// DOM access goes through the injected `document` so Leg A can drive this
// against a recording DOM stand-in (node --test) while the verify page uses
// the real document.

import { textEditEvent, submitEvent } from "./events.mjs";

export const NATIVE_LEAF_SELECTOR = ".nxr-native-leaf";

export class DomNativeLeafManager {
  /**
   * @param {object} deps
   * @param {object} deps.document - DOM document (or recording stand-in)
   * @param {object} deps.stage - absolute-positioning coordinate parent
   *        (typically a position:relative wrapper around the canvas)
   * @param {(eventJson: string) => number} deps.dispatch - sends one event
   *        through the wasm boundary and returns the outcome code
   * @param {() => void} [deps.onOutcome] - observing hook for outcome
   *        markers (host bookkeeping; optional)
   * @param {boolean} [deps.secretHint] - verify-host hint only (default
   *        false): render `<input type="password">`. The artifact carries no
   *        secrecy signal in v0.1; this hint never reaches the engine.
   */
  constructor({ document, stage, dispatch, onOutcome, secretHint }) {
    if (!document || !stage || typeof dispatch !== "function") {
      throw new TypeError("DomNativeLeafManager: document, stage and dispatch are required");
    }
    this.document = document;
    this.stage = stage;
    this.dispatch = dispatch;
    this.onOutcome = onOutcome ?? (() => {});
    this.secretHint = secretHint === true;
    /** @type {Map<string, { el: object, rect: {x:number,y:number,w:number,h:number} }>} */
    this.proxies = new Map();
  }

  /** Ensure a proxy exists for `leaf` and agrees with the engine rect.
   * Never resizes an existing proxy from content — geometry always comes
   * from the artifact. Throws on host failure (caller refuses the frame).
   * @param {{ node: string, slotKind: string, rect: {x:number,y:number,w:number,h:number} }} leaf */
  ensure(leaf) {
    const { node, slotKind, rect } = leaf;
    if (slotKind !== "text_input") {
      throw new Error(`unsupported slot_kind ${JSON.stringify(slotKind)}`);
    }
    for (const axis of ["x", "y", "w", "h"]) {
      const v = rect[axis];
      if (!Number.isInteger(v) || v < 0) {
        throw new TypeError(`native leaf rect ${axis} must be a non-negative integer px, got ${v}`);
      }
    }
    const existing = this.proxies.get(node);
    if (existing) {
      positionProxy(existing.el, rect); // geometry stays engine-owned
      existing.rect = { ...rect };
      return existing.el;
    }
    const el = this.document.createElement("input");
    el.type = this.secretHint ? "password" : "text";
    el.className = "nxr-native-leaf";
    el.autocomplete = "off";
    el.spellcheck = false;
    positionProxy(el, rect);
    this.wire(el);
    try {
      this.stage.appendChild(el);
    } catch (error) {
      throw new Error(`appendChild failed: ${error && error.message ? error.message : error}`);
    }
    this.proxies.set(node, { el, rect: { ...rect } });
    return el;
  }

  /** Remove proxies whose leaves are no longer presented. */
  sync(presented) {
    const keep = new Set(presented);
    for (const [node, entry] of this.proxies) {
      if (keep.has(node)) continue;
      try {
        entry.el.remove();
      } catch (error) {
        throw new Error(`removing stale proxy for ${node} failed: ${error && error.message ? error.message : error}`);
      }
      this.proxies.delete(node);
    }
  }

  wire(el) {
    el.addEventListener("input", () => {
      const outcome = this.dispatch(textEditEvent(el.value));
      this.onOutcome(outcome);
    });
    el.addEventListener("keydown", (event) => {
      if (event.key === "Enter") {
        const outcome = this.dispatch(submitEvent());
        this.onOutcome(outcome);
        event.stopPropagation();
        return;
      }
      if (event.key === "Tab") {
        // Let Tab reach the window-level handler (preorder focus navigation).
        return;
      }
      // Everything else stays inside the proxy (host owns editing mechanics);
      // the window-level handler never sees raw printable input.
      event.stopPropagation();
    });
  }
}

function positionProxy(el, rect) {
  el.style.position = "absolute";
  el.style.left = `${rect.x}px`;
  el.style.top = `${rect.y}px`;
  el.style.width = `${rect.w}px`;
  el.style.height = `${rect.h}px`;
  el.style.boxSizing = "border-box";
  el.style.margin = "0";
  el.style.padding = "0";
  el.style.zIndex = "1";
}

