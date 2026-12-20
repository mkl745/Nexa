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
