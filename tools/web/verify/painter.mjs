// Canvas 2D painter for the Nexa web renderer frame artifact (ADR-0058).
//
// Shared ES module used by the verify page (browser) and by the node
// recording-shim tests (`node --test`). No DOM, no fetch, no globals beyond
// the passed `ctx`; the browser host sets `window.__nxa_*` itself.
//
// Contract (design §3.3/§6):
//  * commands are consumed strictly in order; none may be reordered, merged,
//    or skipped — any unrecognised command throws `[structural-error]`;
//  * all geometry arrives as integer LU (64 LU = 1 dp); pixel edges are
//    absolute-edge floored per RA §6.4; the only continuous value handled is
//    translation scopes (`dx/64`, exact rational → float at draw time);
//  * opacity scopes compose permille with `floor(parent*child/1000)` and
//    never gate hits (engine-side); the painter only multiplies;
//  * `draw_text` draws admitted runs per cluster with the bundled faces
//    (impl-2, ADR-0060 amendment): engine-computed integer LU positions,
//    never `measureText`; out-of-subset runs render as a visible labelled
//    placeholder (reason `web-unsupported-script`) + a diagnostic counter;
//  * a missing/unknown theme token refuses the frame (10.5i posture);
//  * `measureText` is never consulted.
//
// 13D-impl-3 (ADR-0058 amendment): `present_native_leaf` with `slot_kind ==
// "text_input"` ensures a host-owned uncontrolled <input> DOM proxy at the
// engine rect (integer px) via `options.nativeLeaves` (a manager with
// `ensure(leaf)` + `sync(presentedNodes)`); host failure refuses the frame
// ([structural-error]). Any other `slot_kind` renders a labelled placeholder
// (magenta body + outline) and counts a `native_slot_unsupported`
// diagnostic — never silently dropped, never painted as engine pixels.
// The engine owns geometry; the host owns editing mechanics (RND-R-11).

export const PLACEHOLDER_FILL = "#ff00ff";
export const PLACEHOLDER_OUTLINE = "#000000";
export const PLACEHOLDER_STROKE_LU = 64; // 1 dp outline bar

export function luToPxEdge(lu) {
  return Math.floor(lu / 64);
}

export function rectLuToPx(rect) {
  const x0 = luToPxEdge(rect.x);
  const y0 = luToPxEdge(rect.y);
  const x1 = luToPxEdge(rect.x + rect.w);
  const y1 = luToPxEdge(rect.y + rect.h);
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
}

function hexToCss(value, what) {
  if (typeof value !== "string" || !/^[0-9a-f]{8}$/.test(value)) {
    throw new Error(`[structural-error] ${what} must be rrggbbaa hex, got ${JSON.stringify(value)}`);
  }
  return `#${value}`;
}

function requireObject(value, what) {
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw new Error(`[structural-error] ${what} must be an object`);
  }
  return value;
}

function requireArray(value, what) {
  if (!Array.isArray(value)) {
    throw new Error(`[structural-error] ${what} must be an array`);
  }
  return value;
}

function drawPlaceholder(ctx, px, kind, reason) {
  // Distinct visible marker: magenta body + black 1-dp outline (RND-INV-11:
  // never a silent drop, never an "empty box").
  ctx.fillStyle = PLACEHOLDER_FILL;
  ctx.fillRect(px.x, px.y, px.w, px.h);
  const t = Math.max(1, luToPxEdge(PLACEHOLDER_STROKE_LU));
  ctx.fillStyle = PLACEHOLDER_OUTLINE;
  ctx.fillRect(px.x, px.y, px.w, t);
  ctx.fillRect(px.x, px.y + px.h - t, px.w, t);
  ctx.fillRect(px.x, px.y + t, t, px.h - 2 * t);
  ctx.fillRect(px.x + px.w - t, px.y + t, t, px.h - 2 * t);
  return { kind, reason };
}

// --- Subset machinery (v0.1, closed; ADR-0060 amendment §3) ---

/** Closed codepoint ranges admitted by the web subset, inclusive. */
export const SUBSET_RANGES = Object.freeze([
  [0x0020, 0x007e], // printable ASCII (incl. space, digits, punctuation)
  [0x00c0, 0x00d6], // Latin-1 letters (À..Ö)
  [0x00d8, 0x00f6], // Latin-1 letters (Ø..ö)
  [0x00f8, 0x00ff], // Latin-1 letters (ø..ÿ)
  [0x0100, 0x017f], // Latin Extended-A
  [0x0180, 0x024f], // Latin Extended-B letters
  [0x0370, 0x03ff], // Greek
  [0x0400, 0x052f], // Cyrillic + Cyrillic Supplement
]);

/** Closed single codepoints admitted on top of the ranges. */
export const SUBSET_SINGLE = Object.freeze([0x2013, 0x2014, 0x2018, 0x2019, 0x201c, 0x201d, 0x2026]);

const SUBSET_SCRIPTS = new Set(["Latn", "Grek", "Cyrl"]);

/** Is `cp` (a code point) in the v0.1 closed subset? */
export function isSupportedCodepoint(cp) {
  for (const [lo, hi] of SUBSET_RANGES) {
    if (cp >= lo && cp <= hi) return true;
  }
  return SUBSET_SINGLE.includes(cp);
}

const encoder = new TextEncoder();
const decoder = new TextDecoder();

function isInt(value) {
  return typeof value === "number" && Number.isFinite(value) && Number.isInteger(value);
}

function validManifest(artifact) {
  const faces = artifact?.faces;
  if (!Array.isArray(faces) || faces.length !== 10) {
    throw new Error("[structural-error] artifact carries no valid faces manifest");
  }
  const byIndex = new Map();
  for (let index = 0; index < faces.length; index++) {
    const entry = faces[index];
    if (
      typeof entry !== "object" ||
      entry === null ||
      entry.index !== index ||
      typeof entry.slot !== "string" ||
      entry.slot.length === 0 ||
      !isInt(entry.weight) ||
      entry.weight < 100 ||
      entry.weight > 900 ||
      typeof entry.sha256 !== "string" ||
      !/^[0-9a-f]{64}$/.test(entry.sha256) ||
      typeof entry.family !== "string" ||
      entry.family.length === 0 ||
      typeof entry.bytes !== "string"
    ) {
      throw new Error(`[structural-error] faces[${index}] is malformed`);
    }
    byIndex.set(index, { family: entry.family, weight: entry.weight });
  }
  const license = artifact?.faces_license;
  if (typeof license !== "string" || license.length === 0) {
    throw new Error("[structural-error] artifact carries no faces_license (OFL-1.1 text)");
  }
  return byIndex;
}

/**
 * Admit or refuse a `draw_text` command under the v0.1 subset rules.
 *
 * Returns { ok: true, faces } when every line's every run passes the gate
 * (script ∈ {Latn,Grek,Cyrl}, level 0, `ltr`, codepoints in the closed
 * subset, cluster slices contiguous and non-empty, faces in the manifest).
 * Returns { ok: false, reason } otherwise — the caller draws the visible
 * placeholder (never a substitute; RND-INV-11).
 *
 * Throws [structural-error] only on artifact-internal identity defects the
 * host must treat as frame-fatal (metrics mismatch, malformed manifest,
 * malformed payload).
 */
export function admitDrawText(cmd, artifact) {
  const viewportMetrics = artifact?.list?.viewport?.metrics_id;
  if (typeof cmd.metrics_id !== "string" || cmd.metrics_id !== viewportMetrics) {
    throw new Error("[structural-error] draw_text metrics_id does not match viewport");
  }
  if (!isInt(cmd.size_lu) || cmd.size_lu < 0 || cmd.size_lu > 1_000_000) {
    throw new Error("[structural-error] draw_text size_lu is missing or out of range");
  }
  const faces = validManifest(artifact);
  if (cmd.dir !== "ltr") {
    return { ok: false, reason: "web-unsupported-script" };
  }
  if (typeof cmd.text !== "string") {
    throw new Error("[structural-error] draw_text text is missing");
  }
  const utf8 = encoder.encode(cmd.text);
  const lines = Array.isArray(cmd.lines) ? cmd.lines : null;
  if (!lines) {
    throw new Error("[structural-error] draw_text lines payload is missing");
  }
  if (isInt(cmd.line_count) && cmd.line_count !== lines.length) {
    throw new Error("[structural-error] draw_text line_count does not match lines payload");
  }
  for (let lineIndex = 0; lineIndex < lines.length; lineIndex++) {
    const line = lines[lineIndex];
    const baselineY = line?.baseline_y;
    if (!isInt(baselineY)) {
      throw new Error(`[structural-error] draw_text lines[${lineIndex}].baseline_y is not an integer LU`);
    }
    const runs = Array.isArray(line?.runs) ? line.runs : null;
    if (!runs) {
      throw new Error(`[structural-error] draw_text lines[${lineIndex}].runs is missing`);
    }
    for (let runIndex = 0; runIndex < runs.length; runIndex++) {
      const run = runs[runIndex];
      const what = `lines[${lineIndex}].runs[${runIndex}]`;
      if (!isInt(run?.level)) {
        throw new Error(`[structural-error] draw_text ${what}.level is not an integer`);
      }
      if (!SUBSET_SCRIPTS.has(run?.script)) {
        return { ok: false, reason: "web-unsupported-script" };
      }
      if (run.level !== 0) {
        return { ok: false, reason: "web-unsupported-script" };
      }
      const span = run?.span;
      if (
        !Array.isArray(span) ||
        span.length !== 2 ||
        !isInt(span[0]) ||
        !isInt(span[1]) ||
        span[0] < 0 ||
        span[1] < span[0] ||
        span[1] > utf8.length
      ) {
        throw new Error(`[structural-error] draw_text ${what}.span is missing or out of bounds`);
      }
      const [spanStart, spanEnd] = span;
      if (!isInt(run.face) || !faces.has(run.face)) {
        throw new Error(`[structural-error] draw_text ${what}.face is outside the faces manifest`);
      }
      // Every codepoint in the run must be in the closed subset.
      const slice = decoder.decode(utf8.subarray(spanStart, spanEnd));
      for (const ch of slice) {
        const cp = ch.codePointAt(0);
        if (!isSupportedCodepoint(cp)) {
          return { ok: false, reason: "web-unsupported-script" };
        }
      }
      // Glyphs: clusters non-decreasing, slices contiguous and non-empty.
      const glyphs = Array.isArray(run.glyphs) ? run.glyphs : null;
      if (!glyphs) {
        throw new Error(`[structural-error] draw_text ${what}.glyphs is missing`);
      }
      let previous = spanStart;
      for (let glyphIndex = 0; glyphIndex < glyphs.length; glyphIndex++) {
        const glyph = glyphs[glyphIndex];
        if (!isInt(glyph?.id) || !isInt(glyph?.x) || !isInt(glyph?.y) || !isInt(glyph?.cluster)) {
          throw new Error(`[structural-error] draw_text ${what}.glyphs[${glyphIndex}] is malformed`);
        }
        const cluster = glyph.cluster;
        const sliceEnd = glyphIndex + 1 < glyphs.length ? glyphs[glyphIndex + 1].cluster : spanEnd;
        if (cluster < spanStart || cluster < previous || !isInt(sliceEnd) || sliceEnd < cluster || sliceEnd > spanEnd) {
          throw new Error(`[structural-error] draw_text ${what}.glyphs[${glyphIndex}] cluster is out of order`);
        }
        if (sliceEnd === cluster) {
          return { ok: false, reason: "web-unsupported-script" };
        }
        previous = cluster;
      }
    }
  }
  return { ok: true, faces };
}

export function paintFrame(ctx, artifact, options = {}) {
  const diagnostics = Array.isArray(options.diagnostics) ? options.diagnostics : [];
  const note = (d) => {
    diagnostics.push(d);
    if (typeof options.onDiagnostic === "function") options.onDiagnostic(d);
  };

  requireObject(artifact, "artifact");
  if (artifact.artifact_version !== 1) {
    throw new Error(`[structural-error] artifact_version ${JSON.stringify(artifact.artifact_version)} not supported`);
  }
  requireObject(artifact.capabilities, "capabilities");
  if (artifact.capabilities.renderer !== "nxr-web") {
    throw new Error("[structural-error] capabilities.renderer is not nxr-web");
  }
  const theme = requireObject(artifact.theme, "theme");
  const themeId = artifact.theme_id;
  if (typeof themeId !== "string" || themeId.length === 0) {
    throw new Error("[structural-error] theme_id must be a non-empty string");
  }
  for (const [token, rgba] of Object.entries(theme)) {
    hexToCss(rgba, `theme token ${token}`); // validates
  }
  const tokenColor = (token, node) => {
    const value = theme[token];
    if (value === undefined) {
      throw new Error(`[structural-error] node ${node}: theme token ${token} is not resolved in the artifact`);
    }
    return `#${value}`;
  };

  const nativeLeaves = options.nativeLeaves ?? null;
  const presentedNativeLeaves = [];

  const list = requireObject(artifact.list, "list");
  if (list.list_version !== 1 && list.list_version !== 2) {
    throw new Error(`[structural-error] list_version ${JSON.stringify(list.list_version)} not supported`);
  }
  const viewport = requireObject(list.viewport, "list.viewport");
  const pxWidth = luToPxEdge(viewport.width);
  const pxHeight = luToPxEdge(viewport.height);
  const commands = requireArray(list.commands, "list.commands");

  ctx.save();
  ctx.clearRect(0, 0, pxWidth, pxHeight);
  ctx.globalAlpha = 1;

  const alphaStack = [1000];
  let scopeDepth = 0;
  const applyAlpha = () => {
    ctx.globalAlpha = alphaStack[alphaStack.length - 1] / 1000;
  };
  const pushAlpha = (permille) => {
    const parent = alphaStack[alphaStack.length - 1];
    alphaStack.push(Math.floor((parent * permille) / 1000));
    applyAlpha();
  };
  const popAlpha = () => {
    if (alphaStack.length <= 1) {
      throw new Error("[structural-error] pop_opacity with no open opacity scope");
    }
    alphaStack.pop();
    applyAlpha();
  };
  const pushScope = () => {
    scopeDepth += 1;
  };
  const popScope = () => {
    if (scopeDepth === 0) {
      throw new Error("[structural-error] pop with no open scope");
    }
    scopeDepth -= 1;
  };

  for (const cmd of commands) {
    requireObject(cmd, "command");
    const name = cmd.cmd;
    if (typeof name !== "string") {
      throw new Error("[structural-error] command missing `cmd`");
    }
    switch (name) {
      case "fill_rect": {
        const rect = rectLuToPx(cmd.rect);
        ctx.fillStyle = tokenColor(cmd.paint, cmd.node);
        ctx.fillRect(rect.x, rect.y, rect.w, rect.h);
        break;
      }
      case "push_clip": {
        const rect = rectLuToPx(cmd.rect);
        ctx.save();
        ctx.beginPath();
        ctx.rect(rect.x, rect.y, rect.w, rect.h);
        ctx.clip();
        pushScope();
        break;
      }
      case "pop_clip": {
        ctx.restore();
        popScope();
        break;
      }
      case "push_transform": {
        ctx.save();
        ctx.translate(cmd.dx / 64, cmd.dy / 64);
        pushScope();
        break;
      }
      case "pop_transform": {
        ctx.restore();
        popScope();
        break;
      }
      case "push_opacity": {
        if (typeof cmd.opacity_permille !== "number" || cmd.opacity_permille < 0 || cmd.opacity_permille > 1000) {
          throw new Error(`[structural-error] push_opacity permille ${JSON.stringify(cmd.opacity_permille)} out of range`);
        }
        pushAlpha(cmd.opacity_permille);
        pushScope();
        break;
      }
      case "pop_opacity": {
        popAlpha();
        popScope();
        break;
      }
      case "draw_text": {
        const admission = admitDrawText(cmd, artifact);
        if (!admission.ok) {
          // Out-of-subset (or degenerate cluster map): visible labelled
          // placeholder — never a substitute, never tofu (RND-INV-11).
          const rect = rectLuToPx(cmd.frame);
          const d = drawPlaceholder(ctx, rect, "draw_text_placeholder", admission.reason);
          note({ ...d, node: cmd.node });
          break;
        }
        // Engine-computed geometry only; never `measureText`.
        const fontPx = cmd.size_lu / 64;
        const bytes = encoder.encode(cmd.text);
        ctx.fillStyle = tokenColor(cmd.paint, cmd.node);
        ctx.textBaseline = "alphabetic";
        for (const line of cmd.lines) {
          const baselineY = cmd.frame.y + line.baseline_y;
          for (const run of line.runs) {
            const face = admission.faces.get(run.face);
            ctx.font = `${face.weight} ${fontPx}px "${face.family}"`;
            const glyphs = run.glyphs;
            for (let glyphIndex = 0; glyphIndex < glyphs.length; glyphIndex++) {
              const glyph = glyphs[glyphIndex];
              const sliceEnd =
                glyphIndex + 1 < glyphs.length ? glyphs[glyphIndex + 1].cluster : run.span[1];
              ctx.fillText(
                decoder.decode(bytes.subarray(glyph.cluster, sliceEnd)),
                (cmd.frame.x + glyph.x) / 64,
                (baselineY + glyph.y) / 64,
              );
            }
          }
        }
        break;
      }
      case "text_placeholder": {
        const rect = rectLuToPx(cmd.rect);
        const d = drawPlaceholder(ctx, rect, "text_placeholder", cmd.reason);
        note({ ...d, node: cmd.node });
        break;
      }
      case "draw_image_placeholder": {
        const rect = rectLuToPx(cmd.rect);
        ctx.fillStyle = tokenColor(cmd.paint, cmd.node);
        ctx.fillRect(rect.x, rect.y, rect.w, rect.h);
        note({ kind: "image_placeholder", node: cmd.node, source: cmd.source });
        break;
      }
      case "present_native_leaf": {
        // 13D-impl-3: validate kind + rect, then either ensure the host
        // proxy (v0.1 kind: text_input) or fail closed with a labelled
        // placeholder + counted diagnostic (any other kind).
        requireObject(cmd.rect, "present_native_leaf rect");
        const kind = cmd.slot_kind;
        if (typeof kind !== "string" || kind.length === 0) {
          throw new Error("[structural-error] present_native_leaf: slot_kind must be a non-empty string");
        }
        for (const [axis, value] of Object.entries(cmd.rect)) {
          if (!Number.isInteger(value) || value < 0) {
            throw new Error(`[structural-error] present_native_leaf: rect ${axis} must be a non-negative integer LU, got ${JSON.stringify(value)}`);
          }
        }
        const node = cmd.node;
        if (typeof node !== "string" || node.length === 0) {
          throw new Error("[structural-error] present_native_leaf: node must be a non-empty string");
        }
        const rect = rectLuToPx(cmd.rect);
        if (kind !== "text_input") {
          const d = drawPlaceholder(ctx, rect, "native_slot_unsupported", `slot_kind ${JSON.stringify(kind)} not supported in v0.1`);
          note({ ...d, node, slot_kind: kind });
          break;
        }
        if (nativeLeaves === null || typeof nativeLeaves.ensure !== "function") {
          throw new Error("[structural-error] present_native_leaf: no native-leaf manager installed — frame refused");
        }
        try {
          nativeLeaves.ensure({ node, slotKind: kind, rect });
        } catch (error) {
          throw new Error(`[structural-error] present_native_leaf: proxy establish failed for ${node}: ${error && error.message ? error.message : error}`);
        }
        presentedNativeLeaves.push(node);
        break;
      }
      case "focus_indicator": {
        const rect = rectLuToPx(cmd.rect);
        ctx.fillStyle = tokenColor(cmd.paint, cmd.node);
        const t = Math.max(1, luToPxEdge(128)); // GFX-RING width: 2 dp
        ctx.fillRect(rect.x, rect.y, rect.w, t);
        ctx.fillRect(rect.x, rect.y + rect.h - t, rect.w, t);
        ctx.fillRect(rect.x, rect.y + t, t, rect.h - 2 * t);
        ctx.fillRect(rect.x + rect.w - t, rect.y + t, t, rect.h - 2 * t);
        break;
      }
      default:
        throw new Error(`[structural-error] unknown command: ${JSON.stringify(name)}`);
    }
  }

  if (alphaStack.length !== 1 || scopeDepth !== 0) {
    throw new Error("[structural-error] unbalanced scopes at end of command stream");
  }
  if (nativeLeaves !== null && typeof nativeLeaves.sync === "function") {
    try {
      nativeLeaves.sync(presentedNativeLeaves);
    } catch (error) {
      throw new Error(`[structural-error] present_native_leaf: proxy sync failed: ${error && error.message ? error.message : error}`);
    }
  }
  ctx.restore();

  return {
    frame: artifact.frame,
    commandCount: commands.length,
    listVersion: list.list_version,
    widthPx: pxWidth,
    heightPx: pxHeight,
    painter: "canvas2d-impl-1",
    diagnostics,
  };
}
