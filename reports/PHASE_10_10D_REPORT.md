# PHASE 10 — 10D: Screenshot Command — Implementation Report

**Workstream 4** per `docs/tooling/PREVIEW_ARCHITECTURE.md` (§7 W4 row),
ADR-0031/0032/0033, and the Phase 10 task mandate. Command:
`nexa screenshot` — a deterministic SVG screenshot of the committed UI
state, reusing the 10C SVG pipeline end-to-end.

## Baseline and pre-conditions

- **Pre-condition verified before any code:** the non-doc aggregate matches
  `reports/PHASE_10_10C_REPORT.md`'s final count exactly — **988/0/0 across
  79 `test result: ok` lines** (+ 30 rustdoc-limited doctest targets,
  counted not run locally) from `cargo test --workspace --offline
  --no-fail-fast` at `9da417f`.
- Toolchain: Rust 1.97.0 per the task recipe (PyPI wheels; no rustup).
- Normative reading: PREVIEW_ARCHITECTURE (W4 row: *"Validate dimensions
  and output paths; deterministic raster/vector output for the supported
  subset; attach provenance (mechanism: OQ-PRV-01); … pending final CLI
  naming"*; must-not: *"claim pixel-perfect native screenshots from a vector
  approximation … accept unbounded sizes/paths"*), ADR-0031 (OQ-PRV-01 OPEN),
  ADR-0032 (consumers are adapters of the same DisplayList), the 10C report
  and `docs/ui/SVG_PREVIEW.md` (the settled SVG provenance embedding),
  10B/10A reports.

## Finalized CLI (the W4 row leaves naming "pending final CLI naming")

```
nexa screenshot <file.nx> --component <name>
    [--props <path.json>] [--fixture <path.json>] [--mocks <path.json>]
    [--event <kind@slot:key,...>] [--ticks <n>]
    [--size WxH] [--device <preset|WxH>] [--theme <id>] [--bounds]
    [--format <svg|png>] [-o <path>]
```

Consistent with `nexa preview` (same positional source + `--component`
selection, same evaluation input flags, same `--device`/`--theme`/`--bounds`
semantics from 10C). Additions: `--size WxH` (explicit dp dimensions; when
both `--size` and `--device` are given they **must agree** — conflicting
sizes are a usage error, never silent precedence), `--format <svg|png>`
(default `svg`), and file-granular `-o <path>` (default
`<target-file-name>.screenshot.svg` in the working directory — deterministic).

**Dimension validation** (reject invalid/zero/overflow — never coerced):
reuses the 10C `parse_viewport` rules — integer dp, each side `1..=8192dp`
(`MAX_VIEWPORT_DP`), malformed/overflowing (e.g. `99999999999999999999x100`)
and oversized values rejected as usage errors (exit 2).

**Output-path validation** (must-not: "accept unbounded sizes/paths"): a
path must (1) name a file (no trailing separator, `.`, `..`, empty);
(2) not exist as a non-regular file (directory/device/fifo); (3) resolve
lexically inside the invocation working directory; (4) resolve *canonically*
inside the working directory after parent creation — symlink escapes are
rejected. Rejections are usage errors (exit 2). Existing regular files are
overwritten deterministically (byte-identical re-render).

**Exit codes** (PREVIEW_ARCHITECTURE §5.2 CLI.md conventions): `2` usage/I-O
(invalid size/format/theme/path), `1` source/preview failure (unreadable
target, compile error, unknown component, projection failure of an existing
tree), `0` success (including evaluation that stopped early at an error
boundary — the 10B diagnostics contract; the placeholder document is the
documented error visualization).

**PNG honesty (task rule 3 / §7 must-not):** PNG rasterization is **not
implemented**. A faithful raster needs a font/pixel rasterizer — no such
dependency exists in-tree and adding external rasterizer crates is out of
scope; hand-rolling one would implement the out-of-scope *native host pixel
renderer* and would fake text (the 9E runs have no embedded outlines).
Additionally, choosing a normative raster representation is exactly the
**OPEN question OQ-PRV-01** (PREVIEW_ARCHITECTURE §8: *"which raster
representation is normative for `nexa screenshot`?"*), which must not be
resolved in 10D. `--format png` is therefore rejected with an explicit
message pointing at the documented limitation; `--format svg` is the
screenshot format (SVG-as-screenshot is the **settled** embedding —
§4.2 / docs/ui/SVG_PREVIEW.md §2). No PNG is faked; no native parity is
claimed.

## Step 1 — `nexa screenshot` command (code + tests)

**Deliverable.** `cmd_screenshot` + shared `evaluate_preview` extraction in
`compiler/nexa/src/main.rs`:

- **Reused evaluation:** `evaluate_preview` is the exact former `nexa
  preview` evaluation body (compile → render → events/ticks), now shared by
  both commands — identical semantics, no parallel parser/UI semantics
  (10C pipeline rule preserved).
- **Reused projection:** `render_preview_svg` (10C) projects the committed
  tree through 9C layout → 9E shaped text → 9D scene/display list → SVG,
  with the enriched provenance envelope (SVG viewport/dir, `svg_schema`,
  `text_metrics` via exact observability) and the `SIMULATED PREVIEW ·
  <mode>` badge. Additionally records `svg_theme` and `svg_bounds` in
  `engine_versions` (§6.3: output-identity inputs via observability).
- **Validation before evaluation:** format, theme, dimensions (with the
  `--size`/`--device` agreement rule) and output path are all checked
  first; invalid values never reach the pipeline.
- **All parse sites updated** (struct, defaults, arg loop, `=value` merge,
  `cmd_run`'s `GlobalOpts` literal, help, dispatch, positional-input list).

**Tests (5 new; nexa CLI tests 13 → 18).**
1. `cli_screenshot_svg_deterministic_with_provenance_and_golden_hash` — two
   full runs are byte-identical; golden sha256 pinned
   (`e628b2b0ec622877ea65f52ed2f32d7f687de4367eaf42e1032340e35a34ea22`);
   provenance comment + `nexa.preview.svg/v1` + `SIMULATED PREVIEW` +
   `determinism_key` present; default size phone (390x844dp).
2. `cli_screenshot_validates_size_device_presets_and_conflicts` — tablet
   preset (viewBox 51200x81920), custom `--size 240x320` (15360x20480),
   agreeing dual specification accepted, disagreement rejected; 8 invalid
   size cases (zero/negative/malformed/overflow/oversize) rejected.
3. `cli_screenshot_validates_output_paths` — existing directory, trailing
   separator, `..`, relative escape, absolute-outside and empty paths all
   rejected; nested output dirs created; overwrite of regular file OK;
   symlink escape rejected (unix).
4. `cli_screenshot_rejects_invalid_targets` — missing file, directory
   target, uncompilable source, unknown component all rejected (exit 1).
5. `cli_screenshot_theme_and_bounds_flags_reach_the_projection` —
   `--theme nexa-dark --bounds --size 200x200` reach the output (bounds
   overlay, viewBox, theme recorded in provenance); unknown theme rejected.

**Suite before → after.** 988/0/0 → **993/0/0** (79 → 79 `test result: ok`
lines + the cli_tests target grows 13 → 18; full final count recorded in
step 2 after the complete suite run).

## Step 2 — Format honesty, docs, closeout

**Deliverable.**

- **Format honesty test:** `cli_screenshot_format_svg_default_and_png_honestly_rejected_and_svg_is_default`
  pins the PNG contract — `--format png` exits 2 with a message naming the
  limitation, OQ-PRV-01 and `docs/ui/SVG_PREVIEW.md`; **no PNG file is ever
  written** (asserted); unknown formats rejected; default/explicit `svg`
  write the artifact.
- **Docs:** `docs/ui/SVG_PREVIEW.md` §8 documents the screenshot command
  (syntax, dimension bounds, the bounded output-path rules, determinism,
  PNG limitation + OQ-PRV-01, exit codes); `docs/release/KNOWN_LIMITATIONS.md`
  gains the 10D section (PNG not implemented/never faked, bounded paths,
  simulated-not-pixel-perfect, 10B E0913 limitation preserved).

## Final status

- **Verdict: PASSED_WITH_DOCUMENTED_LIMITATIONS.**
- **Tests before → after:** 988/0/0 → **994/0/0 across 79 `test result: ok`
  lines** (+ 30 rustdoc-limited doctest targets, counted not run locally —
  no rustdoc; CI runs them) from `cargo test --workspace --offline
  --no-fail-fast`. Preview surface unchanged (nexa-preview 68); nexa CLI
  tests 13 → **19**.
- **Commits:** step 1 `8030649` (`nexa screenshot` + validation + 5 tests +
  report), step 2 (this commit: format-honesty test + docs +
  KNOWN_LIMITATIONS + closeout).
- **Determinism:** identical inputs → byte-identical screenshot, tested at
  CLI level (two full runs compared byte-for-byte) with a pinned golden
  sha256 (`e628b2b0ec622877ea65f52ed2f32d7f687de4367eaf42e1032340e35a34ea22`
  for the fixed test component). Provenance (envelope + badge) carried on
  every artifact; `engine_versions` record `svg_schema`/`text_metrics`/
  `svg_theme`/`svg_bounds` via exact observability.
- **Honesty:** no pixel-perfect native claim anywhere; PNG is a documented
  rejection, not a fake; SVG-vs-native differences remain documented in
  `docs/ui/SVG_PREVIEW.md` §5 (10C) and the screenshot inherits them.
- **OPEN items stay OPEN:** OQ-PRV-01 (screenshot provenance embedding /
  normative raster representation — explicitly not resolved by choosing
  SVG-as-screenshot, the already-settled embedding), OQ-PRV-02..04,
  OQ-UI-21/22/23, OQ-GFX-02, and the 10B E0913 keyed `view for` limitation
  (respected, not worked around).
- **Out of scope respected:** 10E web viewer, 10F Studio, native host pixel
  renderer, Android device work, 9B.1g, Core debts, frozen parser/sema/HIR.

## Limitations (summary)

1. PNG rasterization is not implemented (documented rejection; OQ-PRV-01
   OPEN; no new deps; native pixel renderer out of scope).
2. Screenshots are vector approximations with viewer-font text substitution
   at 9E shaped positions (10C §5 differences apply verbatim).
3. Output paths are intentionally bounded to the working directory
   (§7 W4 must-not: no unbounded paths); sizes bounded to `1..=8192dp`.
4. Built-in themes only (OQ-GFX-02 OPEN).

## Handoff — is 10E (web viewer) unblocked?

**Yes.** `nexa screenshot` and `nexa preview` now both emit byte-stable,
provenance-carrying SVG artifacts with a settled consumer contract
(`docs/ui/SVG_PREVIEW.md` §2/§8): the web viewer (W5) can embed the same
SVG documents, must preserve (not crop) the `SIMULATED PREVIEW` badge and
provenance comment, and can reuse the golden-hash determinism guarantee for
its snapshots. The MVP4 gate ("golden TUI & SVG snapshots headless in CI +
fixture swap keeps TUI/SVG/Web outputs identical") keeps its Web consumer
unblocked; PNG support (if ever required) is gated on OQ-PRV-01 resolution,
which remains future work.
