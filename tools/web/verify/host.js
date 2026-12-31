// Browser host for the 13D web renderer verify page (ADR-0058/0059,
// amended for 13D-impl-3).
//
// Pull boundary: the wasm module exports only safe functions; this file
// pulls the canonical frame artifact out of linear memory once per frame
// and hands it to the painter. No `eval`, no `new Function` — the page is
// CSP-compatible (`script-src 'self'`). No geometry is derived here; every
// number comes from the artifact.
//
// 13D-impl-3: the page implements
//   * the rAF → `now_ms` host clock (rAF floored via `Math.floor(ts)`;
//     `?now_ms=<int>` pins the clock for deterministic replay instead);
//     frames re-request only when a dispatch returns outcome 1 (consumed /
//     dirty) — idle stop per 9F §6.3;
//   * the event boundary: canvas click → `click`, window keydown
//     (Tab/Enter/Space only; everything else unmapped) → `key`, proxy
//     `input` → `text_edit`, proxy `Enter` → `submit`;
//   * the TextField DOM native-leaf proxy manager (uncontrolled
//     <input type="text"> absolutely positioned at the engine rect in
//     integer px; never content-resized; engine owns geometry, host owns
//     editing mechanics — RND-R-11);
//   * outcome markers on `window.__nxa_outcomes` / `__nxa_last_outcome`
//     (the CI pixel smoke asserts these structurally for scenarios
//     12/13; font rasterization is never asserted — PD-38);
// ---------------------------------------------------------------------------
// 13D-impl-4 (design §9):
//   * the visually-hidden ARIA shadow layer (a11y.mjs) — one element per
//     semantic node except text_input (embodied by the proxy),
//     canvas aria-hidden="true", roles/labels/aria-disabled per §9, tab
//     order = engine focus_order via tabindex = focus_order + 1;
//   * focus sync both ways — artifact → DOM focus() on the focused
//     node's element; DOM blur → the engine via focusEvent(false) only
//     while the held artifact still marks the node focused.

import { paintFrame } from "./painter.mjs";
import { loadArtifactFaces } from "./faces.mjs";
import {
  clickEvent,
  keyEvent,
  focusEvent,
  domKeyToGrammar,
  densityFromDevicePixelRatio,
  clientOffsetToEnginePx,
} from "./events.mjs";
import { DomNativeLeafManager } from "./proxy.mjs";
import { AriaShadowLayer } from "./a11y.mjs";
import { semanticsIdToSceneNodeId } from "./ids.mjs";

const canvas = document.getElementById("canvas");
const stage = document.getElementById("stage");
const info = document.getElementById("info");
const overlay = document.getElementById("overlay");

function failVisible(error) {
  overlay.textContent = `[structural-error] ${error && error.message ? error.message : String(error)}`;
  overlay.style.display = "block";
  window.__nxa_frame_done = 1;
  window.__nxa_error = String(error && error.message ? error.message : error);
  info.textContent = "frame refused (fail-visible)";
}

function setInfo(text) {
  info.textContent = text;
}

async function main() {
  const params = new URLSearchParams(location.search);
  const scenario = Number(params.get("scenario") ?? "1");
  const pinnedNow = params.has("now_ms");
  let nowMs = BigInt(params.get("now_ms") ?? "0");

  let instance;
  try {
    const response = await fetch("./nxr_web.wasm");
    if (!response.ok) throw new Error(`nxr_web.wasm fetch failed: HTTP ${response.status}`);
    if (typeof WebAssembly.instantiateStreaming === "function") {
      ({ instance } = await WebAssembly.instantiateStreaming(response, {}));
    } else {
      ({ instance } = await WebAssembly.instantiate(await response.arrayBuffer(), {}));
    }
  } catch (error) {
    failVisible(error);
    return;
  }

  const exports_ = instance.exports;
  const memory = exports_.memory;
  if (!memory) {
    failVisible(new Error("nxr_web.wasm does not export its memory"));
    return;
  }

  // Select the scenario once (it builds the live session); re-frames pull
  // the session's current list instead of rebuilding it.
  exports_.nxr_web_set_scenario(scenario);

  const outcomes = [];
  window.__nxa_outcomes = outcomes;
  window.__nxa_last_outcome = null;

  const recordOutcome = (o) => {
    outcomes.push(o);
    window.__nxa_last_outcome = o;
    if (o === 1) {
      reframe(); // consumed / dirty — host re-frames
    }
  };

  const dispatchEventJson = (eventJson) => {
    const bytes = new TextEncoder().encode(eventJson);
    const offset = exports_.nxr_web_event_reserve(bytes.length);
    if (offset === 0) {
      console.error("[nxr-web] event_reserve failed (event refused)");
      recordOutcome(6);
      return 6;
    }
    new Uint8Array(memory.buffer, offset, bytes.length).set(bytes);
    const outcome = exports_.nxr_web_dispatch_event(bytes.length);
    recordOutcome(outcome);
    return outcome;
  };

// Verify-host-only hint (default false): renders password proxies.
// The artifact carries no secrecy signal in v0.1.
const manager = new DomNativeLeafManager({
  document,
  stage,
  dispatch: dispatchEventJson,
  secretHint: params.get("secret") === "1",
});

// 13D-impl-4: the visually-hidden ARIA shadow layer (design §9). One
// element per semantic node, except text_input nodes — those are embodied
// by the proxy (the host-owned editing surface). A DOM blur on a host
// element mirrors back into the engine only while the latest held artifact
// still marks that node focused (no synthetic focus stealing).
const a11y = new AriaShadowLayer({
  document,
  host: document.body,
  // The proxy manager keys TextField leaves by the DisplayList spelling
  // (present_native_leaf `node`); the semantics tree uses the
  // `context:...` spelling. Bridge the two serializations of the same
  // committed-node identity (host-side codec; the artifact is untouched).
  getProxyEl: (nodeId) => {
    const sceneId = semanticsIdToSceneNodeId(nodeId);
    return sceneId === null ? null : manager.proxies.get(sceneId)?.el ?? null;
  },
  onBlurNode: (nodeId) => {
    if (a11y.focusedNodeId() === nodeId) {
      dispatchEventJson(focusEvent(false));
    }
  },
  onDiagnostic: (diagnostic) => {
    console.info("[nxr-web] a11y diagnostic", diagnostic);
  },
});

  async function buildFrame() {
    const ok = exports_.nxr_web_frame(nowMs);
    if (ok !== 1) {
      const len = Number(exports_.nxr_web_error_len());
      const ptr = exports_.nxr_web_error_ptr();
      const message = new TextDecoder().decode(new Uint8Array(memory.buffer, ptr, len));
      throw new Error(message || `frame() returned ${ok}`);
    }
    const artifactLen = Number(exports_.nxr_web_artifact_len());
    const artifactPtr = exports_.nxr_web_artifact_ptr();
    const bytes = new Uint8Array(memory.buffer, artifactPtr, artifactLen).slice();
    const artifact = JSON.parse(new TextDecoder().decode(bytes));

    // Faces first (10.5i posture): decode + byte-verify against the artifact's
    // manifest, then register; any failure refuses the frame — never a
    // substitute, never system fonts.
    const facesLoaded = await loadArtifactFaces(artifact);

    const ctx = canvas.getContext("2d");
    if (!ctx) {
      throw new Error("2d canvas context unavailable");
    }
    const diagnostics = [];
    const result = paintFrame(ctx, artifact, {
      diagnostics,
      nativeLeaves: manager,
      onDiagnostic(d) {
        console.info("[nxr-web]", d.kind, d);
      },
    });
    // 13D-impl-4: project the semantics into the visually-hidden ARIA
    // layer and sync DOM focus (design §9). Throws on any structural
    // defect — the caller refuses the frame (fail-closed).
    const a11yStats = a11y.apply(artifact);

    window.__nxa_frame_done = 1;
    window.__nxa_error = null;
    window.__nxa_faces_loaded = facesLoaded;
    window.__nxa_command_count = result.commandCount;
    window.__nxa_diagnostics = result.diagnostics;
    window.__nxa_a11y = {
      nodes: a11yStats.nodes,
      diagnostics: a11yStats.diagnostics,
      focusedNode: a11yStats.focusedNode,
    };
    window.__nxa_frame_sequence = Number(exports_.nxr_web_frame_sequence());
    setInfo(
      `scenario=${scenario} frame=${result.frame} list_version=${result.listVersion}\n` +
        `commands=${result.commandCount} ${result.widthPx}x${result.heightPx}px\n` +
        `faces=${facesLoaded}\n` +
        `diagnostics=${result.diagnostics.length} ${JSON.stringify(result.diagnostics.map((d) => d.kind))}\n` +
        `a11y=${a11yStats.nodes} nodes (focused=${a11yStats.focusedNode ?? "none"})\n` +
        `theme=${artifact.theme_id} metrics=${artifact.list.viewport.metrics_id.slice(0, 24)}…`
    );
  }

  let framing = false;
  let reframeRequested = false;
  let rafPending = false;

  // Host clock: when unpinned, re-frames are rAF-driven
  // (`now_ms = Math.floor(ts)`); when pinned (`?now_ms=`), re-frames reuse
  // the pinned value for deterministic replay. Frames are built once at
  // load and then only when a dispatch dirties the engine (outcome 1) —
  // idle stop per 9F §6.3 (restarted on event).
  async function drainReframes() {
    if (framing) return;
    framing = true;
    try {
      while (reframeRequested) {
        reframeRequested = false;
        try {
          await buildFrame();
        } catch (error) {
          failVisible(error);
          return;
        }
      }
    } finally {
      framing = false;
    }
  }

  function reframe() {
    reframeRequested = true;
    if (pinnedNow || typeof requestAnimationFrame !== "function") {
      void drainReframes();
      return;
    }
    if (rafPending) return;
    rafPending = true;
    requestAnimationFrame((ts) => {
      rafPending = false;
      nowMs = BigInt(Math.floor(ts));
      void drainReframes();
    });
  }

  try {
    await buildFrame();
  } catch (error) {
    failVisible(error);
    return;
  }

  // Window-level input: clicks land on the canvas (engine px); Tab/Enter/
  // Space are mapped; everything else is deliberately unmapped (impl-3).
  canvas.addEventListener("click", (event) => {
    const rect = canvas.getBoundingClientRect();
    const point = clientOffsetToEnginePx({
      x: event.clientX - rect.left,
      y: event.clientY - rect.top,
    });
    const density = densityFromDevicePixelRatio(window.devicePixelRatio ?? 1);
    dispatchEventJson(clickEvent(point, density));
  });
  window.addEventListener("keydown", (event) => {
    const grammar = domKeyToGrammar(event.key);
    if (grammar === null) return; // unmapped — no preventDefault, no dispatch
    if (grammar === "tab" || grammar === "enter" || grammar === "space") {
      event.preventDefault();
      dispatchEventJson(keyEvent(grammar, event.shiftKey));
    }
  });
}

main().catch(failVisible);
