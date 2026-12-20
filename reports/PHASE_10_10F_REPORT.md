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
