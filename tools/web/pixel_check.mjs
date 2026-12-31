// 13D-impl-2 pixel smoke — CI-AUTHORITATIVE ONLY (PD-38, owner decision D3).
//
// The local sandbox cannot install Playwright browsers (download hosts
// unreachable), so this script is written for the CI job and makes no local
// claim. It:
//   1. stages tools/web/verify/ + the built wasm artifact into a temp dir;
//   2. serves it over 127.0.0.1 (http; instantiateStreaming needs a MIME type);
//   3. loads scenarios 1 (fill_rect), 2 (focus), 6 (clip), 4 (draw_text),
//      8 (ligature), 9 (arabic rejection), 10 (devanagari rejection),
//      11 (bidi rejection), 12 (input-edit), 13 (disabled-button);
//   4. asserts EXACT pixel colors at integer coordinates or whole-region
//      flat-fill presence sampled from the committed fixture artifacts
//      (never font rasterization — PD-38). Scenarios 12/13 additionally
//      assert structural native-leaf facts only (proxy presence/bbox,
//      outcome markers) — never pixels of the DOM overlay;
//   4b. (13D-impl-4) scenarios 2 and 12 additionally assert the a11y shadow
//      layer structurally: canvas aria-hidden, layer presence/visibility,
//      the artifact-focused node holding DOM focus, the proxy carrying the
//      textbox role/tabindex, and the genuine-blur mirror — never pixels,
//      never font rasterization.
//   5. asserts the fail-closed diagnostics for rejected text nodes (magenta
//      placeholder — deterministic) and their absence for admitted ones;
//   6. asserts the faces manifest loads (`window.__nxa_faces_loaded === 10`);
//   7. writes a GITHUB_STEP_SUMMARY section and exits non-zero on any failure.
//
// Run (CI): node tools/web/pixel_check.mjs   (after playwright install)

import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import os from "node:os";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const require_ = createRequire(path.join(repoRoot, "tests/web/package.json"));
const { chromium } = require_("playwright");

const WASM = path.join(repoRoot, "target/wasm32-unknown-unknown/release/nxr_web.wasm");
const FIXTURES = path.join(repoRoot, "tests/web/fixtures");

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".wasm": "application/wasm",
  ".json": "application/json; charset=utf-8",
};

function stage() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nxr-web-verify-"));
  for (const file of ["index.html", "host.js", "painter.mjs", "faces.mjs", "events.mjs", "proxy.mjs", "a11y.mjs", "ids.mjs"]) {
    fs.copyFileSync(path.join(repoRoot, "tools/web/verify", file), path.join(dir, file));
  }
  fs.copyFileSync(WASM, path.join(dir, "nxr_web.wasm"));
  return dir;
}

function serve(dir) {
  const server = http.createServer((req, res) => {
    const url = new URL(req.url, "http://127.0.0.1");
    const file = path.join(dir, url.pathname === "/" ? "index.html" : decodeURIComponent(url.pathname));
    if (!file.startsWith(dir) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) {
      res.writeHead(404);
      res.end("not found");
      return;
    }
    res.writeHead(200, { "content-type": MIME[path.extname(file)] ?? "application/octet-stream" });
    fs.createReadStream(file).pipe(res);
  });
  return new Promise((resolve, reject) => {
    server.listen(0, "127.0.0.1", () => resolve({ server, port: server.address().port }));
    server.on("error", reject);
  });
}

const lu = (v) => Math.floor(v / 64);
const edge = (a, b) => [lu(a), lu(a + b)];
const rectToPx = (r) => {
  const [x, x1] = edge(r.x, r.w);
  const [y, y1] = edge(r.y, r.h);
  return { x, y, w: x1 - x, h: y1 - y };
};

const results = [];
const record = (name, ok, detail) => {
  results.push({ name, ok, detail });
  console.log(`${ok ? "PASS" : "FAIL"}  ${name}${detail ? ` — ${detail}` : ""}`);
};

async function sample(page, points) {
  return page.evaluate((pts) => {
    const canvas = document.getElementById("canvas");
    const ctx = canvas.getContext("2d");
    return pts.map(([x, y]) => Array.from(ctx.getImageData(x, y, 1, 1).data));
  }, points);
}

// Count pixels exactly matching `expected` inside the rect (flat fills only;
// never used on text — PD-38).
async function regionCount(page, rect, expected) {
  return page.evaluate(
    ({ rect, expected }) => {
      const canvas = document.getElementById("canvas");
      const ctx = canvas.getContext("2d");
      const image = ctx.getImageData(rect.x, rect.y, rect.w, rect.h).data;
      let count = 0;
      for (let i = 0; i < image.length; i += 4) {
        if (
          image[i] === expected[0] &&
          image[i + 1] === expected[1] &&
          image[i + 2] === expected[2] &&
          image[i + 3] === expected[3]
        ) {
          count += 1;
        }
      }
      return count;
    },
    { rect, expected },
  );
}

async function diagnostics(page) {
  return (await page.evaluate("window.__nxa_diagnostics")) ?? [];
}

function hexToRgba(v) {
  return [
    parseInt(v.slice(0, 2), 16),
    parseInt(v.slice(2, 4), 16),
    parseInt(v.slice(4, 6), 16),
    parseInt(v.slice(6, 8), 16),
  ];
}

const loadArtifact = (stem) => JSON.parse(fs.readFileSync(path.join(FIXTURES, `${stem}.json`), "utf8"));

async function openScenario(browser, port, id) {
  const page = await browser.newPage({ viewport: { width: 400, height: 560 } });
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.goto(`http://127.0.0.1:${port}/index.html?scenario=${id}`, { waitUntil: "load" });
  await page.waitForFunction("window.__nxa_frame_done === 1", null, { timeout: 15000 });
  return { page, errors };
}

async function main() {
  if (!fs.existsSync(WASM)) {
    console.error(`FAIL  wasm artifact missing at ${WASM} (build it first: cargo build --release --target wasm32-unknown-unknown -p nxr-web --locked)`);
    process.exit(1);
  }
  const dir = stage();
  const { server, port } = await serve(dir);
  const browser = await chromium.launch();
  let failures = 0;
  try {
    // Scenario 1 — fill_rect + draw_text: the button label is admitted by
    // the impl-2 text port (no placeholder); the fill_rect paint itself is
    // asserted here (flat token present in the region), text pixels never
    // asserted (PD-38).
    {
      const { page, errors } = await openScenario(browser, port, 1);
      const artifact = loadArtifact("fill-rect");
      const cmd = artifact.list.commands.find((c) => c.cmd === "fill_rect");
      const px = rectToPx(cmd.rect);
      const outside = [Math.min(px.x + px.w + 4, 319), px.y + Math.floor(px.h / 2)];
      const [outer] = await sample(page, [outside]);
      const fill = hexToRgba(artifact.theme[cmd.paint]);
      const painted = await regionCount(page, px, fill);
      record("scenario=fill-rect: fill token present in the button region", painted > 0, `${painted} px equal to ${artifact.theme[cmd.paint]}`);
      const okClear = outer[3] === 0;
      record("untouched canvas region is transparent", okClear, `alpha=${outer[3]}`);
      const diag = await diagnostics(page);
      const failClosed = diag.some((d) => d.kind === "draw_text_placeholder");
      record("scenario=fill-rect: button label admitted by the text port", !failClosed, `kinds=${JSON.stringify(diag.map((d) => d.kind))}`);
      const facesLoaded = await page.evaluate("window.__nxa_faces_loaded");
      record("scenario=fill-rect: all 10 faces registered", facesLoaded === 10, `faces_loaded=${facesLoaded}`);
      const okErrors = errors.length === 0;
      record("no page errors (scenario=fill-rect)", okErrors, errors.join("; "));
      await page.close();
    }

    // Scenario 2 — focus indicator: top ring bar pixel equals the ring token.
    {
      const { page, errors } = await openScenario(browser, port, 2);
      const artifact = loadArtifact("focus-indicator");
      const ring = artifact.list.commands.find((c) => c.cmd === "focus_indicator");
      const px = rectToPx(ring.rect);
      const [bar] = await sample(page, [[px.x + Math.floor(px.w / 2), px.y + 1]]);
      const expected = hexToRgba(artifact.theme[ring.paint]);
      const ok = JSON.stringify(bar) === JSON.stringify(expected);
      record("focus ring top-bar pixel == FOCUS_RING token", ok, `got ${bar}, want ${expected}`);
      // 13D-impl-4 (design §9; structural only, never pixels): canvas is
      // hidden from AT; the visually-hidden layer carries the semantics;
      // the starting-focused button holds DOM focus with tabindex 1.
      const a11y = await page.evaluate(() => {
        const canvas = document.getElementById("canvas");
        const layer = document.getElementById("nxr-a11y-layer");
        const focused = document.activeElement;
        return {
          canvasHidden: canvas?.getAttribute("aria-hidden") === "true",
          layerPresent: layer !== null,
          layerHidden: layer?.getAttribute("aria-hidden") === "false",
          focusedRole: focused?.getAttribute("role") ?? null,
          focusedNode: focused?.getAttribute("data-nxr-node") ?? null,
          focusedTabindex: focused?.getAttribute("tabindex") ?? null,
          summary: window.__nxa_a11y ?? null,
        };
      });
      record("scenario=focus: canvas is aria-hidden", a11y.canvasHidden, JSON.stringify(a11y));
      record("scenario=focus: ARIA layer present and not aria-hidden", a11y.layerPresent && a11y.layerHidden, JSON.stringify(a11y));
      record(
        "scenario=focus: the initially-focused node holds DOM focus (role=button, tabindex=1)",
        a11y.focusedRole === "button" && a11y.focusedNode !== null && a11y.focusedTabindex === "1",
        JSON.stringify(a11y),
      );
      record(
        "scenario=focus: a11y summary exposed (nodes >= 2, focused set)",
        a11y.summary !== null && a11y.summary.nodes >= 2 && typeof a11y.summary.focusedNode === "string",
        JSON.stringify(a11y.summary),
      );
      record("no page errors (scenario=focus)", errors.length === 0, errors.join("; "));
      await page.close();
    }

    // Scenario 6 — clip: pixel inside the clip is painted; nothing painted
    // far outside it. The fixture's fill does not overflow the clip (clip ==
    // column width), so the clip *conformance* of the painter (save/clip/
    // restore bracketing) is asserted structurally by Leg A, not by pixels.
    {
      const { page, errors } = await openScenario(browser, port, 6);
      const artifact = loadArtifact("clip-balance");
      const fill = artifact.list.commands.find((c) => c.cmd === "fill_rect");
      const fillPx = rectToPx(fill.rect);
      const fillToken = hexToRgba(artifact.theme[fill.paint]);
      const paintedCount = await regionCount(page, fillPx, fillToken);
      const [clear] = await sample(page, [[200, fillPx.y + Math.floor(fillPx.h / 2)]]);
      record("clip: inside fill painted (button visible inside the clip)", paintedCount > 0, `${paintedCount} px equal to the fill token`);
      record("clip: pixel far outside the clip is transparent", clear[3] === 0, `alpha=${clear[3]}`);
      record("no page errors (scenario=clip)", errors.length === 0, errors.join("; "));
      await page.close();
    }

    // Scenario 4 — draw_text "Hello": admitted by the impl-2 subset port; no
    // fail-closed diagnostic; no text pixels are asserted (PD-38).
    {
      const { page, errors } = await openScenario(browser, port, 4);
      const diag = await diagnostics(page);
      const failClosed = diag.some((d) => d.kind === "draw_text_placeholder");
      record("draw_text admitted (no fail-closed diagnostic)", !failClosed, `kinds=${JSON.stringify(diag.map((d) => d.kind))}`);
      const facesLoaded = await page.evaluate("window.__nxa_faces_loaded");
      record("draw_text: all 10 faces registered", facesLoaded === 10, `faces_loaded=${facesLoaded}`);
      record("no page errors (scenario=draw_text)", errors.length === 0, errors.join("; "));
      await page.close();
    }

    // Scenario 8 — ligature ("office"): admitted (ffi/ffi-cluster path); no
    // fail-closed diagnostic; rasterization not asserted (PD-38).
    {
      const { page, errors } = await openScenario(browser, port, 8);
      const diag = await diagnostics(page);
      const failClosed = diag.some((d) => d.kind === "draw_text_placeholder");
      record("ligature admitted (no fail-closed diagnostic)", !failClosed, `kinds=${JSON.stringify(diag.map((d) => d.kind))}`);
      record("no page errors (scenario=ligature)", errors.length === 0, errors.join("; "));
      await page.close();
    }

    // Scenarios 9/10/11 — rejected text (Arabic RTL / Devanagari / BiDi level 1):
    // the deterministic fail-closed placeholder (magenta) is drawn and the
    // diagnostic counter is visible.
    for (const [id, stem] of [
      [9, "arabic-rejection"],
      [10, "devanagari-placeholder"],
      [11, "bidi-rejection"],
    ]) {
      const { page, errors } = await openScenario(browser, port, id);
      const artifact = loadArtifact(`text-${stem}`);
      const cmd = artifact.list.commands.find((c) => c.cmd === "draw_text");
      const px = rectToPx(cmd.frame);
      const center = [px.x + Math.floor(px.w / 2), px.y + Math.floor(px.h / 2)];
      const [dot] = await sample(page, [center]);
      const MAGENTA = [255, 0, 255, 255];
      record(`rejection scenario=${stem}: placeholder visible at center`, JSON.stringify(dot) === JSON.stringify(MAGENTA), `got ${dot}, want ${MAGENTA}`);
      const diag = await diagnostics(page);
      const placeholder = diag.find((d) => d.kind === "draw_text_placeholder");
      record(`rejection scenario=${stem}: diagnostic recorded (web-unsupported-script)`, Boolean(placeholder) && placeholder.reason === "web-unsupported-script", `diag=${JSON.stringify(diag)}`);
      record(`no page errors (scenario=${stem})`, errors.length === 0, errors.join("; "));
      await page.close();
    }
    // Scenario 12 — input-edit: the engine presents a text_input native
    // leaf; the host must surface it as an uncontrolled DOM <input> proxy
    // at the engine rect (integer px). A click on the Go button yields
    // outcome 1 (consumed/dirty) → host re-frames (frame_sequence advances).
    {
      const { page, errors } = await openScenario(browser, port, 12);
      const artifact = loadArtifact("input-edit");
      const leaf = artifact.list.commands.find((c) => c.cmd === "present_native_leaf");
      const leafPx = rectToPx(leaf.rect);
      // Proxy presence
      const proxy = await page.evaluate(() => {
        const el = document.querySelector("input.nxr-native-leaf");
        if (!el) return null;
        return {
          left: el.style.left,
          top: el.style.top,
          width: el.style.width,
          height: el.style.height,
          type: el.type,
        };
      });
      record("scenario=input-edit: DOM proxy present (input.nxr-native-leaf)", proxy !== null, proxy === null ? "no proxy in DOM" : `left=${proxy.left} top=${proxy.top} width=${proxy.width} height=${proxy.height} type=${proxy.type}`);
      if (proxy !== null) {
        record(
          "scenario=input-edit: proxy bbox == engine rect (integer px)",
          proxy.left === `${leafPx.x}px` && proxy.top === `${leafPx.y}px` && proxy.width === `${leafPx.w}px` && proxy.height === `${leafPx.h}px`,
          `proxy=${proxy.left},${proxy.top},${proxy.width},${proxy.height} engine=${leafPx.x},${leafPx.y},${leafPx.w},${leafPx.h}`,
        );
      }
      // Outcome marker: click the Go button center; outcome 1 ⇒ re-frame.
      const fill = artifact.list.commands.find((c) => c.cmd === "fill_rect");
      const fillPx = rectToPx(fill.rect);
      const canvasBox = await page.locator("#canvas").boundingBox();
      const before = await page.evaluate("window.__nxa_frame_sequence");
      await page.mouse.click(canvasBox.x + fillPx.x + Math.floor(fillPx.w / 2), canvasBox.y + fillPx.y + Math.floor(fillPx.h / 2));
      await page.waitForFunction("window.__nxa_outcomes.length >= 1", null, { timeout: 10000 });
      const outcomes = await page.evaluate("window.__nxa_outcomes");
      record(
        "scenario=input-edit: Go click consumed (outcome 1)",
        Array.isArray(outcomes) && outcomes.includes(1),
        `outcomes=${JSON.stringify(outcomes)}`,
      );
      await page.waitForFunction(`window.__nxa_frame_sequence >= ${Number(before) + 1}`, null, { timeout: 10000 });
      const after = await page.evaluate("window.__nxa_frame_sequence");
      record(
        "scenario=input-edit: outcome 1 triggered a host re-frame",
        Number(after) >= Number(before) + 1,
        `frame_sequence ${before} -> ${after}`,
      );
      // 13D-impl-4 (design §9): Tab moves engine focus into the TextField;
      // the proxy carries the textbox role and receives DOM focus. A
      // genuine DOM blur (clicking empty page space) mirrors back as
      // Focus{focused:false} and the projection clears.
      await page.keyboard.press("Tab");
      await page.waitForFunction(
        "document.activeElement && document.activeElement.classList.contains('nxr-native-leaf')",
        null,
        { timeout: 10000 },
      );
      const proxyA11y = await page.evaluate(() => {
        const el = document.querySelector("input.nxr-native-leaf");
        return {
          role: el?.getAttribute("role") ?? null,
          label: el?.getAttribute("aria-label") ?? null,
          tabindex: el?.getAttribute("tabindex") ?? null,
          active: document.activeElement === el,
        };
      });
      record(
        "scenario=input-edit: Tab focuses the proxy (role=textbox, aria-label, tabindex=1)",
        proxyA11y.role === "textbox" && proxyA11y.label === "Search" && proxyA11y.tabindex === "1" && proxyA11y.active,
        JSON.stringify(proxyA11y),
      );
      await page.mouse.click(4, 4); // body padding — blurs the proxy
      await page.waitForFunction("window.__nxa_a11y && window.__nxa_a11y.focusedNode === null", null, {
        timeout: 10000,
      });
      const cleared = await page.evaluate("window.__nxa_a11y.focusedNode");
      record("scenario=input-edit: genuine blur clears engine focus (projection has no focused node)", cleared === null, String(cleared));
      record("no page errors (scenario=input-edit)", errors.length === 0, errors.join("; "));
      record("no structural error (scenario=input-edit)", (await page.evaluate("window.__nxa_error")) === null, String(await page.evaluate("window.__nxa_error")));
      await page.close();
    }

    // Scenario 13 — disabled-button: a click on the disabled button is
    // dropped by the engine (outcome 2, no re-frame, no dispatch).
    {
      const { page, errors } = await openScenario(browser, port, 13);
      const artifact = loadArtifact("disabled-button");
      const fill = artifact.list.commands.find((c) => c.cmd === "fill_rect");
      const fillPx = rectToPx(fill.rect);
      const canvasBox = await page.locator("#canvas").boundingBox();
      const before = await page.evaluate("window.__nxa_frame_sequence");
      await page.mouse.click(canvasBox.x + fillPx.x + Math.floor(fillPx.w / 2), canvasBox.y + fillPx.y + Math.floor(fillPx.h / 2));
      await page.waitForFunction("window.__nxa_outcomes.length >= 1", null, { timeout: 10000 });
      const outcomes = await page.evaluate("window.__nxa_outcomes");
      record(
        "scenario=disabled-button: click dropped (outcome 2)",
        Array.isArray(outcomes) && outcomes.includes(2),
        `outcomes=${JSON.stringify(outcomes)}`,
      );
      const after = await page.evaluate("window.__nxa_frame_sequence");
      record(
        "scenario=disabled-button: dropped click did not re-frame",
        Number(after) === Number(before),
        `frame_sequence ${before} -> ${after}`,
      );
      record("no page errors (scenario=disabled-button)", errors.length === 0, errors.join("; "));
      record("no structural error (scenario=disabled-button)", (await page.evaluate("window.__nxa_error")) === null, String(await page.evaluate("window.__nxa_error")));
      await page.close();
    }
  } finally {
    await browser.close();
    server.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }

  failures = results.filter((r) => !r.ok).length;
  const summary = [
    "## 13D web pixel smoke (CI-authoritative, PD-38, 13D-impl-3)",
    "",
    ...results.map((r) => `- ${r.ok ? "PASS" : "FAIL"} — ${r.name}${r.detail ? ` (${r.detail})` : ""}`),
    "",
    `Pixel assertions: ${results.length - failures}/${results.length} passed. No font rasterization asserted.`,
  ].join("\n");
  if (process.env.GITHUB_STEP_SUMMARY) {
    fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY, summary + "\n");
  }
  console.log(`\n${failures === 0 ? "PASS" : "FAIL"}  pixel smoke: ${results.length - failures}/${results.length} checks passed`);
  process.exit(failures === 0 ? 0 : 1);
}

main().catch((error) => {
  console.error(`FAIL  pixel smoke crashed: ${error && error.stack ? error.stack : error}`);
  process.exit(1);
});
