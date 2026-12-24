# PHASE 10 — 10F: Nexa Studio (Staged Developer Interface) — Implementation Report

**Workstream 6** per `docs/tooling/PREVIEW_ARCHITECTURE.md` (§4 shared
contract, §5 sandbox limits, §7 W6 row), the 10A design contract
(`reports/PHASE_10_10A_DESIGN_REPORT.md` D-10 + handoff), ADR-0031/0032/
0033, and the 10B–10E surfaces (read-only in-process inspector + 10E
bundle/server — the 10E handoff scope).

## Baseline and pre-conditions

- **Pre-condition verified before any code:** the non-doc aggregate matches
  `reports/PHASE_10_10E_REPORT.md`'s final count exactly — **1008/0/0
  across 79 `test result: ok` lines** (+ 30 rustdoc-limited doctest
  targets) from `cargo test --workspace --offline --no-fail-fast` at
  `9abd713`. Toolchain: Rust 1.97.0 per the task recipe (PyPI wheels).
- Normative reading: PREVIEW_ARCHITECTURE §4.1 (subset manifests), §4.2
  (provenance on every artifact incl. **Studio panels**), §4.4
  (diagnostics keep nexa-diag codes/spans; "Studio problems views are
  alternate projections of the same diagnostic list"), §4.5 (inspector =
  `nexa.ui.state-inspector/v1`, read-only, session-local; OQ-UI-22 OPEN),
  §7 W6 row (embed TUI/SVG panels + inspector envelope; surface
  diagnostics, build status, logs; must NOT re-implement parsing/analysis
  or bypass provenance labels), §5.4 (viewer boundary reused);
  `docs/ui/WEB_VIEWER.md` §3 (trust boundary + server hardening pattern);
  10A handoff (Studio unblocked only within read-only in-process inspector
  + bundle/server surfaces). `docs/tooling/STUDIO.md` does not yet exist —
  created in step 3. `docs/tooling/CLI.md` documents the existing
  structured surfaces (`nexa check --diagnostic-format json`,
  `nexa_build::manifest`, `--emit-meta`, preview artifacts).

## Architecture decision (no ambiguity stop)

The mandate fixes the panels and the boundary; the CLI shape is delegated
(as in 10D/10E): **`nexa studio <file.nx> --component <name> [preview
options] -o <dir> [--serve [--port N]]`**. Panels consume *existing
structured surfaces* assembled by the CLI into plain documents —
PREVIEW_ARCHITECTURE §7 W6 "use LSP/structured APIs (not compiler
internals)" where the structured APIs are today's inspect-style outputs
(manifest/build-graph via `nexa_build::manifest::parse_manifest`, frozen
parser item projection for the symbol outline, `nexa-diag` JSON
projections, existing build/CLI outputs); the Studio module
(`tools/nexa-preview/src/studio.rs`) never links parser/sema/HIR. LSP is
Phase 11 and is not faked.

## Step 1 — Studio bundle generator (`tools/nexa-preview/src/studio.rs`)

**Deliverable.** `render_studio_bundle(StudioInput)` builds the
deterministic five-document bundle (`studio.html`, `studio.json`
`nexa.studio.session/v1`, `frame.svg`, `frame.txt`, `style.css`) with all
Workstream-6 panels, every pane labelled by mode (`SIMULATED PREVIEW · …`):

1. **Project explorer** — `nexa.studio.project/v1` (inspect-style):
   package identity, targets (bin/lib), dependency-graph edges, features,
   workspace members; honest single-file fallback + source inventory
   (path/bytes/sha256).
2. **Code view (read-only)** — numbered source listing + symbol outline
   (`nexa.studio.outline/v1`, frozen-parser item projection: kind/name/
   line); explicitly deferred: LSP-backed editor = Phase 11.
3. **Diagnostics** — the `nexa-diag` JSON projection embedded verbatim
   (the same diagnostic list the CLI emits — never re-worded/re-coded).
4. **Build status & build logs** — session steps (load/parse/check/preview
   evaluate/…) with ok/failed + the log transcript of existing CLI outputs.
5. **Preview panel** — 10B TUI frame + 10C/10D SVG side by side.
6. **Component inspector** — `nexa.ui.state-inspector/v1` component
   projection (read-only; OQ-UI-22 note; no mutation triggers).
7. **State inspector** — state entries by component path (read-only;
   Studio surfaces snapshots locally, no network inspector protocol —
   OQ-UI-22 stays OPEN).
8. **TUI output viewer** — full frame text (escaped).
9. **SVG viewer** — 10E consumer contract (sanitized SVG; provenance
   comment + SIMULATED PREVIEW badge preserved).
10. **Recovery history** — honest "Not available — NACR / recovery engine
    is Phase 11", no fabricated history.
11. **Editor (LSP)** — honest Phase 11 deferral, no fake editor.
12. **Provenance & open items** — envelope fields + the OPEN-question
    register (OQ-UI-21/22/23, OQ-PRV-01..04) + Phase 11 deferrals.

**Security (rule 3 — same boundary as 10E):** all strings escaped; SVG
passed through `crate::web::sanitize_svg`; script-free page with no
external loads; strict CSP embedded; bundle size bounded
(`MAX_STUDIO_BYTES`, 64 MiB). Structured payloads canonical
(sorted-key JSON) — determinism with a pinned golden fingerprint.

**Tests (6 new; nexa-preview 54 → 60 unit).** All panels render with real
content from each structured surface (project/outline/diagnostics/build/
preview/inspectors/TUI/SVG + provenance comment + badge); hostile content
(source text, TUI frame, outline names, build-step details, SVG) is
escaped/sanitized on every surface (no raw tags; handler/URL schemes only
in inert escaped form; sanitized SVG carries none); deferred panels are
honestly marked Phase 11 with no fake content (no recovery entries); mode
labels (≥12) + provenance/determinism_key surfaced; bundle byte-identical
across renders with pinned golden sha256
(`d0a9df322545a73c9edcb3aba74c78921d6b2a0beec782a0b353009eda10648c`);
missing/empty inputs (no manifest, no items, no components/states, empty
source, no root) render honest empty panels — never a crash.

**Suite before → after (step 1).** 1008/0/0 → **1014/0/0** predicted
(final count recorded in the closeout after the full-suite run).

## Step 2 — Local server generalization + `nexa studio` CLI

**Deliverable.**

- **Server generalization** (`tools/nexa-preview/src/web.rs`): the §5.4
  server now serves an explicit `ServerDocs` document table (name,
  content-type, body) — the table *is* the fixed routing allowlist (root
  document at `/`, exact names only, anything else 404; never a host file
  read). `ViewerServer::bind` (viewer) delegates to `bind_docs`
  unchanged; all existing viewer tests stay green.
- **CLI `nexa studio <file.nx> --component <name> [PREVIEW OPTIONS]
  -o <dir> [--serve [--port N]] [--manifest <path>]`** — assembles the
  Studio session from *existing structured surfaces*:
  1. source text (read-only code view + sha256 inventory),
  2. frozen parser (`nexa_parser::parse`) item projection → symbol
     outline (`nexa.studio.outline/v1`; kind/name/line — no parallel
     parsing),
  3. `nexa check`'s diagnostics (`nexa_sema::analyze` + the exact
     `--diagnostic-format json` array of stable per-diagnostic envelopes
     — the same list, never re-coded),
  4. project explorer from the existing manifest/build-graph surface
     (`nexa_build::manifest::parse_manifest`: targets, dependency-graph
     edges, features, workspace members; auto-discovers `nexa.toml`
     beside the source or `--manifest`),
  5. preview evaluation through the shared 10B pipeline
     (`evaluate_preview`) + the 10C/10D SVG projection
     (`render_preview_svg`),
  6. build status + build logs = the recorded session steps (load source,
     parse, check, manifest, preview evaluate, svg projection) with their
     details — existing CLI outputs, escaped.
- **Honest failure handling:** `--component` absent → the session runs in
  ADR-0031 **StaticAnalysis** mode ("diagnostics/structure/lints only —
  no behavioral claim"; the panes are labelled `STATIC ANALYSIS`, never
  `SIMULATED PREVIEW`); preview evaluation failure → same static fallback
  with the failed step recorded, bundle still written, exit 1 (the
  problems view is the point); parse/check errors → exit 1 with the
  diagnostics projection in the bundle; missing source/output → exit 2.
  An invalid manifest is reported as a failed `manifest` build step (E0818
  seen in real testing) — never silently ignored.
- **Serve:** `--serve [--port N]` binds `127.0.0.1` through the same
  `ViewerServer` (CSPRNG per-session token printed by the CLI on stderr,
  strict CSP, fixed allowlist incl. `studio.html`/`studio.json`/
  `frame.svg`/`frame.txt`/`style.css`, GET-only, header/body caps,
  timeouts, bounded concurrency) — the 10E boundary reused, not
  reinvented (no new transport; OQ-UI-22 stays OPEN).

**Tests (6 new: 2 server + 4 CLI).** nexa-preview 60 → 62 unit (studio
server: byte-exact serving of the five documents with token + strict CSP +
traversal/method/body/token-leak rejections); nexa CLI 21 → 25
(all panels + real manifest/outline/state content + Phase-11 honesty +
escaping + ≥12 mode labels + structured schemas; flag/missing-input
validation (port/serve/output/file/port-range); static-analysis session
badged `STATIC ANALYSIS` with the skip note and no simulated claim;
broken source exits 1 but writes the bundle with diagnostic codes and
failed steps).

**Suite before → after (step 2).** nexa-preview 60 → 62; cli_tests 21 →
25. Final aggregate recorded below.

## Step 3 — Docs and closeout

**Docs.** New `docs/tooling/STUDIO.md` (the Workstream-6 contract: panels
+ structured feeds table, CLI, trust boundary = 10E's verbatim, mode
honesty incl. the STATIC ANALYSIS badge rule, deferred/OPEN register);
`docs/release/KNOWN_LIMITATIONS.md` gains the 10F section (read-only
local-only Studio; LSP editor / NACR recovery / agent API are Phase 11
and are marked "not available" with no fake content; OQ-UI-22/23 +
OQ-PRV-01/02 OPEN; static sessions never claim simulation).

## Final verification

- Full suite `cargo test --workspace --offline --no-fail-fast` at the 10F
  head: **1020/0/0 across 79 `test result: ok` lines + 30 doctest targets**
  (30 = rustdoc-missing toolchain artifact, recorded since 10B; baseline
  1008 → +12 new tests exactly: 6 bundle/panel + 2 server + 4 CLI). No
  regression in any existing suite (viewer goldens, preview/screenshot
  goldens, all prior suites unchanged).
- `cargo clippy --workspace --all-targets --offline -- -D warnings`: clean.
- fmt policy respected (10F files rustfmt-clean; frozen/vendored
  untouched).
- Manual smoke: `nexa studio app.nx --component Main -o out` renders all
  panels with manifest/dependency-graph/outline/state content; an invalid
  manifest key is honestly reported as a failed `manifest` step (E0818);
  `--serve` reuses the 10E tokenized loopback boundary.

## Commits

| Commit | Step |
|---|---|
| `68e77f6` | s1: Studio bundle generator (panels + sanitizer reuse) + 6 tests |
| `3dffd28` | s2: server doc-table + `nexa studio` CLI + 6 tests |
| `1bb8b2e` | s3: docs (`STUDIO.md`, KNOWN_LIMITATIONS) + this closeout |

CI at the head `1bb8b2e` is observed green on all gates — MSRV floor
(1.97.0: fmt scoped, clippy `-D warnings`, tests), the OQ-1 Rust
Toolchain Provisioning Gate (1.100.1), Interop, Docs/Links, and the
Android 9G integration workflow (push `50669920278`, pull_request
`50669926086`, Android `50669926058`).

## Studio-vs-LSP/recovery deferred items

- **LSP-backed editor integration — Phase 11.** Delivered instead: a
  basic read-only code view (numbered source + sha256) and a symbol
  outline that is a *projection of the frozen parser's item list*
  (kind/name/line) — no language-server protocol, no editing, no
  completion. The Editor (LSP) panel explicitly says "not available".
- **NACR / recovery engine — Phase 11.** Delivered instead: a
  "Recovery history" panel that says "Not available" and fabricates
  nothing (no recovery entries exist in any document).
- **Agent API — Phase 11.** Not implemented; marked in the structured
  data document (`deferred.agent_api`).

## OPEN items — deliberately still OPEN

OQ-UI-21 (workflow), **OQ-UI-22** (inspector transport/authorization —
Studio surfaces session-local snapshots only; no Studio endpoint protocol
or authorization model chosen), **OQ-UI-23** (fixture codecs/selectors —
JSON v1 only), OQ-PRV-01 (PNG), OQ-PRV-02 (mutation triggers), OQ-PRV-03
(hot reload), OQ-PRV-04 (native harness grants). None were resolved or
worked around.

## Handoff

- **Is the Phase 10 closure report next?** Yes — with 10F complete, all
  of Workstreams 2–6 (10B–10F) are implemented per the 10A contract and
  the Phase 10 closure report is the natural next step (it is explicitly
  out of scope for this task; started only on a new mandate).
- What 10F unblocked: the staged Studio shell + its structured documents
  (`nexa.studio.session/v1` / `project/v1` / `outline/v1`) and the
  generalized local server (`ServerDocs`) for future consumers.
- What remains blocked: cross-process inspector transport/authorization
  (OQ-UI-22), fixture codecs/selectors (OQ-UI-23), any preview mutation
  UI (OQ-PRV-02), PNG (OQ-PRV-01), hot reload (OQ-PRV-03), native harness
  grants (OQ-PRV-04), and all Phase-11 items (LSP editor, NACR recovery,
  agent API).

**Status: 10F complete — stopping here per the task ("Stop after the
report. Do NOT start Phase 10 closure or any Phase 11 workstream.").**
