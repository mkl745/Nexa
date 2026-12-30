// Browser host for the 13D web renderer verify page (ADR-0058/0059).
//
// Pull boundary: the wasm module exports only safe functions; this file
// pulls the canonical frame artifact out of linear memory once per frame
// and hands it to the painter. No `eval`, no `new Function` — the page is
// CSP-compatible (`script-src 'self'`). No geometry is derived here; every
// number comes from the artifact.

import { paintFrame } from "./painter.mjs";
import { loadArtifactFaces } from "./faces.mjs";

const canvas = document.getElementById("canvas");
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
  const nowMs = BigInt(params.get("now_ms") ?? "0");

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

  exports_.nxr_web_set_scenario(scenario);
  const ok = exports_.nxr_web_frame(nowMs);
  if (ok !== 1) {
    const len = Number(exports_.nxr_web_error_len());
    const ptr = exports_.nxr_web_error_ptr();
    const message = new TextDecoder().decode(new Uint8Array(memory.buffer, ptr, len));
    failVisible(new Error(message || `frame() returned ${ok}`));
    return;
  }

  const artifactLen = Number(exports_.nxr_web_artifact_len());
  const artifactPtr = exports_.nxr_web_artifact_ptr();
  const bytes = new Uint8Array(memory.buffer, artifactPtr, artifactLen).slice();
  let artifact;
  try {
    artifact = JSON.parse(new TextDecoder().decode(bytes));
  } catch (error) {
    failVisible(error);
    return;
  }

  // Faces first (10.5i posture): decode + byte-verify against the artifact's
  // manifest, then register; any failure refuses the frame — never a
  // substitute, never system fonts.
  let facesLoaded = 0;
  try {
    facesLoaded = await loadArtifactFaces(artifact);
  } catch (error) {
    failVisible(error);
    return;
  }

  const ctx = canvas.getContext("2d");
  if (!ctx) {
    failVisible(new Error("2d canvas context unavailable"));
    return;
  }
  const result = paintFrame(ctx, artifact, {
    diagnostics: [],
    onDiagnostic(d) {
      console.info("[nxr-web]", d.kind, d);
    },
  });

  window.__nxa_frame_done = 1;
  window.__nxa_error = null;
  window.__nxa_faces_loaded = facesLoaded;
  window.__nxa_command_count = result.commandCount;
  window.__nxa_diagnostics = result.diagnostics;
  window.__nxa_frame_sequence = Number(exports_.nxr_web_frame_sequence());
  setInfo(
    `scenario=${scenario} frame=${result.frame} list_version=${result.listVersion}\n` +
      `commands=${result.commandCount} ${result.widthPx}x${result.heightPx}px\n` +
      `faces=${facesLoaded}\n` +
      `diagnostics=${result.diagnostics.length} ${JSON.stringify(result.diagnostics.map((d) => d.kind))}\n` +
      `theme=${artifact.theme_id} metrics=${artifact.list.viewport.metrics_id.slice(0, 24)}…`
  );
}

main().catch(failVisible);
