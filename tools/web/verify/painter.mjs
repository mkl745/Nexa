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
//  * `draw_text` is fail-closed in 13D-impl-1 (per-cluster text port is
//    13D-impl-2): a visible labelled placeholder + a diagnostic counter;
//  * a missing/unknown theme token refuses the frame (10.5i posture);
//  * `measureText` is never consulted.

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
        // impl-1 fail-closed: the per-cluster text port is 13D-impl-2.
        const rect = rectLuToPx(cmd.frame);
        const d = drawPlaceholder(ctx, rect, "draw_text_placeholder", "web-text-port-impl-2-pending");
        note({ ...d, node: cmd.node });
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
        // impl-1 fail-closed: the DOM native-leaf proxy is 13D-impl-3.
        const rect = rectLuToPx(cmd.rect);
        if (theme["outline"] === undefined) {
          throw new Error("[structural-error] present_native_leaf: `outline` theme token is not resolved in the artifact");
        }
        const t = Math.max(1, luToPxEdge(64));
        ctx.fillStyle = `#${theme["outline"]}`;
        ctx.fillRect(rect.x, rect.y, rect.w, t);
        ctx.fillRect(rect.x, rect.y + rect.h - t, rect.w, t);
        ctx.fillRect(rect.x, rect.y + t, t, rect.h - 2 * t);
        ctx.fillRect(rect.x + rect.w - t, rect.y + t, t, rect.h - 2 * t);
        note({ kind: "native_slot_fail_closed", node: cmd.node, slot_kind: cmd.slot_kind });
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
