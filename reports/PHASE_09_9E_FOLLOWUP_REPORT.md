# Phase 09 9E-followup — Resolving the Four 9E-design Findings

- **Date:** 2026-12-19
- **Branch:** `arena/86268be1-nexa`
- **Base:** `3f63bd57e7426ab161e89f4aae0376b4fc88868d` (merge of PR #41; 9C-impl included)
- **Type:** Follow-up to `reports/PHASE_09_9E_DESIGN_REPORT.md`. Code is added only where the
  design asked 9C for it (finding 1); findings 2–4 are decisions, measurements, and
  documentation. No 9E-impl, no 9D-impl.
- **Status:** in progress — one section per step, committed with its code or spec change.

## 1. Baseline and gate

| Check | Result |
|---|---|
| Toolchain | Rust 1.97.0 (PyPI wheels), `CARGO_HOME` isolated, everything `--offline` |
| `cargo test --workspace --offline --no-fail-fast` | **73 harnesses / 840 passed / 0 failed / 0 ignored** (28 doctest targets cannot launch: no `rustdoc` in the wheel; aggregate exit 101 is expected and pre-existing) |
| Matches `PHASE_09_9E_DESIGN_REPORT.md` (840/0/0 @ 73)? | **Yes** — gate passed, work proceeded |
| Log | `/tmp/s_9e_fu_baseline.log` |

Only the non-doc aggregate is meaningful; the doctest targets are a packaging limitation of
the sandbox toolchain, not a regression.

## 2. Finding 1 — OQ-TXT-01, measurement provenance (RESOLVED, delivered)

**Finding.** `LayoutIr` records geometry but not the `TextRequest` that produced it. A
renderer that re-shapes at the *frame width* can legitimately break lines differently from the
measurement pass, so `DrawText` could draw text that disagrees with the layout it was placed
with. The design asked 9C for an additive measurement-log output and recorded a Layout IR v2
field only as a fallback.

**Decision: the additive output is implemented. The Layout IR v2 fallback is not adopted.**
This is the option the brief named first, and it is available without touching a frozen
surface: the log is a returned value, not a schema field.

**What shipped** (`runtime/nexa-ui/src/layout.rs`, `runtime/nexa-ui/src/layout/engine.rs`):

```text
MeasuredText { node, text, role, max_width, direction, result }
    fn request(&self, metrics: &MetricsId) -> TextRequest<'_>
TextMeasureLog { metrics, measurement_calls, entries }
    fn get(&self, node: &NodeId) -> Option<&MeasuredText>; len; is_empty
LayoutOutput            { ir: LayoutIr, text: TextMeasureLog }
ConstrainedLayoutOutput { root: LayoutBox, text: TextMeasureLog }
```

Entry points: `layout_with_text_log`, `layout_committed_with_text_log`,
`layout_under_constraints_with_text_log`. `layout`, `layout_committed`, and
`layout_under_constraints` are thin wrappers over them, so callers that do not want
provenance are unchanged.

**Properties, and how they are enforced:**

| Property | How |
|---|---|
| No schema change | `MeasuredText` is produced from the same measure pass; `LayoutIr` is constructed exactly as before. `LAYOUT_MODEL_VERSION` stays `1`; no golden bytes change. |
| IR byte-identical | `text_measurement_log_is_deterministic_and_leaves_the_ir_unchanged` asserts `layout_with_text_log(..).ir == layout(..)` and compares the canonical JSON. |
| Provenance is sufficient | `request()` rebuilds the exact request (text, role, `max_width`, direction, metrics id). `..._entries_reproduce_the_provider_measurement` re-measures every logged request and requires the logged `TextResult` back — the precondition of TXT-INV-5. |
| One entry per text box, layout preorder | `..._records_text_and_button_in_preorder`, `..._covers_every_text_box_in_the_ir` (compares the log against an independent preorder walk of the IR, including text inside `Stack` and `Scroll`). |
| Entries describe the frame that was arranged | `..._agrees_with_arranged_frames`; `..._keeps_the_measurement_when_the_frame_is_clamped` (frame is the measurement clamped into the constraints, the full measurement is retained); `..._tracks_stretch_measurement_constraint` (`Stretch` widens the frame to the tight cross extent while the log keeps the shaped width). |
| Explicit constraints are recorded | `..._records_unbounded_width_and_direction` (unbounded → `max_width: None`; RTL → `TextDirection::Rtl`). |
| No text, no entries | `..._is_empty_without_text` (`measurement_calls == 0`, metrics id still recorded). |
| Provider calls are counted | `measurement_calls` is incremented per `measure_text` call; in the current pass it equals `entries.len()` because every box is measured once, and it is the signal for any future memoizing/re-measuring pass. |

**Design-document updates.** `GRAPHICS_TYPOGRAPHY.md` §8.4 now documents the shipped shape,
its invariants, and the tests; OQ-TXT-01 in §17 is marked RESOLVED with the additive answer
and the v2 fallback recorded as not adopted; the readiness matrix row for 9E-impl drops the
OQ-TXT-01 blocker. `LAYOUT_ENGINE.md` §8 gains the delivered-interface note and keeps the
schema untouched.

**Deliberate non-goals.** The log carries no UTF-16/cluster offsets, no shaped glyph runs, and
no per-line data: shaping belongs to 9E (§9), and duplicating it here would create a second
source of truth. The log is not part of the canonical JSON IR, so it is not committed, hashed,
or diffed — it is an in-process handoff.

**Verification.** `cargo test -p nexa-ui --lib` → 98 passed, 0 failed (9 new tests).
