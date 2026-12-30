// 13D-impl-1 pixel smoke — CI-AUTHORITATIVE ONLY (PD-38, owner decision D3).
//
// The local sandbox cannot install Playwright browsers (download hosts
// unreachable), so this script is written for the CI job and makes no local
// claim. It:
//   1. stages tools/web/verify/ + the built wasm artifact into a temp dir;
//   2. serves it over 127.0.0.1 (http; instantiateStreaming needs a MIME type);
//   3. loads scenarios 1 (fill_rect), 2 (focus), 6 (clip), 4 (draw_text);
//   4. asserts EXACT pixel colors at integer coordinates sampled from the
//      committed fixture artifacts (no font rasterization is asserted);
//   5. asserts the draw_text fail-closed diagnostic counter is visible;
//   6. writes a GITHUB_STEP_SUMMARY section and exits non-zero on any failure.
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
  for (const file of ["index.html", "host.js", "painter.mjs"]) {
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
    // Scenario 1 — fill_rect + draw_text: the draw_text fail-closed
    // placeholder (magenta body) overpaints the button rect by contract, so
    // the assertable painted pixel is the placeholder; the fill_rect paint
    // itself is asserted structurally by Leg A.
    {
      const { page, errors } = await openScenario(browser, port, 1);
      const artifact = loadArtifact("fill-rect");
      const cmd = artifact.list.commands.find((c) => c.cmd === "fill_rect");
      const px = rectToPx(cmd.rect);
      const cx = px.x + Math.floor(px.w / 2);
      const cy = px.y + Math.floor(px.h / 2);
      const outside = [Math.min(px.x + px.w + 4, 319), cy];
      const [[center], [outer]] = await sample(page, [
        [cx, cy],
        outside,
      ]);
      const MAGENTA = [255, 0, 255, 255];
      const okCenter = JSON.stringify(center) === JSON.stringify(MAGENTA);
      record("scenario=fill-rect: draw_text fail-closed placeholder visible at center", okCenter, `got ${center}, want ${MAGENTA}`);
      const okClear = outer[3] === 0;
      record("untouched canvas region is transparent", okClear, `alpha=${outer[3]}`);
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
      const [[bar]] = await sample(page, [[px.x + Math.floor(px.w / 2), px.y + 1]]);
      const expected = hexToRgba(artifact.theme[ring.paint]);
      const ok = JSON.stringify(bar) === JSON.stringify(expected);
      record("focus ring top-bar pixel == FOCUS_RING token", ok, `got ${bar}, want ${expected}`);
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
      const inside = [fillPx.x + Math.floor(fillPx.w / 2), fillPx.y + Math.floor(fillPx.h / 2)];
      const [[painted], [clear]] = await sample(page, [inside, [200, fillPx.y + Math.floor(fillPx.h / 2)]]);
      const MAGENTA = [255, 0, 255, 255]; // placeholder overpaints the button rect
      record("clip: inside pixel painted (placeholder visible)", JSON.stringify(painted) === JSON.stringify(MAGENTA), `got ${painted}`);
      record("clip: pixel far outside the clip is transparent", clear[3] === 0, `alpha=${clear[3]}`);
      record("no page errors (scenario=clip)", errors.length === 0, errors.join("; "));
      await page.close();
    }

    // Scenario 4 — draw_text: fail-closed placeholder diagnostic is visible;
    // no text pixels are asserted (font rasterization is out of scope, PD-38).
    {
      const { page, errors } = await openScenario(browser, port, 4);
      const diag = await page.evaluate("window.__nxa_diagnostics");
      const kinds = (diag ?? []).map((d) => d.kind);
      record("draw_text fail-closed diagnostic visible", kinds.includes("draw_text_placeholder"), `kinds=${JSON.stringify(kinds)}`);
      record("no page errors (scenario=draw_text)", errors.length === 0, errors.join("; "));
      await page.close();
    }
  } finally {
    await browser.close();
    server.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }

  failures = results.filter((r) => !r.ok).length;
  const summary = [
    "## 13D-impl-1 web pixel smoke (CI-authoritative, PD-38)",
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
