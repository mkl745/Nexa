# Phase 09 9E-followup — Resolving the Four 9E-design Findings

- **Date:** 2026-12-19
- **Branch:** `arena/86268be1-nexa`
- **Base:** `3f63bd57e7426ab161e89f4aae0376b4fc88868d` (merge of PR #41; 9C-impl included)
- **Type:** Follow-up to `reports/PHASE_09_9E_DESIGN_REPORT.md`. Code is added only where the
  design asked 9C for it (finding 1); findings 2–4 are decisions, measurements, and
  documentation. No 9E-impl, no 9D-impl.
- **Status:** **COMPLETE.** All four 9E-design findings are closed: OQ-TXT-01 delivered as
  code + tests, OQ-TXT-02 resolved with a vendored shaper and measured sizes (ADR-0028),
  OQ-RND-01's deferral confirmed, NFR-A11Y-01 decided as "not MVP 4". Each step is one commit
  carrying its code or spec change plus its report section. No 9E-impl, no 9D-impl.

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

## 3. Finding 2 — OQ-TXT-02, shaper delivery (RESOLVED: vendored pure-Rust port)

**Finding.** The 9E design could not decide whether the shaper is vendored C++ HarfBuzz with a
narrow `unsafe` FFI wrapper or a pure-Rust equivalent. The constraints that collide: no
crates.io (ADR-0016), a path-only dependency table, `unsafe_code = "forbid"`, a mobile `.so`
budget that *excludes* the shaper, and no Android NDK in the environment.

**Method — the bounded experiment, in the order the brief set.**

**(a) Vendor a pure-Rust shaper.** `rustybuzz` 0.20.1 (a faithful port of the HarfBuzz shaping
algorithm) plus its 11 transitive crates were fetched from GitHub at pinned tags and wired as
path dependencies. The closure builds **offline, with no registry access, and with no C
toolchain**: no build script invokes a compiler, and no crate as built contains C/C++
(`ttf-parser`'s `c-api/`, `testing-tools/`, `benches/` are not needed). Result: **it fits.**

- **Feasible offline**: `cargo build --release --offline` succeeds from `vendor/` alone.
- **`unsafe_code = "forbid"` compiles**: the harness crate sets the lint and builds with the
  shaper linked. The lint is a workspace lint and therefore does not cover path dependencies —
  so the closure's **400 third-party `unsafe` items** (bytemuck 294, smallvec 63, libm 21,
  rustybuzz 14 `unsafe impl bytemuck::{Pod, Zeroable}`, log 6, bitflags 2; `ttf-parser` declares
  `#![forbid(unsafe_code)]`) are recorded instead of glossed over. No first-party `unsafe` and
  no ADR-0018 exception.
- **No NDK for the shaper**: it builds for `wasm32-unknown-unknown`, which is the available
  non-host target. A real `aarch64-linux-android`/iOS build cannot run here (the toolchain
  ships host + wasm32 std only), so cross-compilation is recorded as *9E-impl verification*,
  with the structural evidence (pure Rust, no C sources, no C-invoking build scripts) as the
  basis for expecting it to need no NDK.
- **Size**: measured with `tools/oq-txt-02`, two binaries with identical I/O, one linking the
  shaper and one not, font bytes excluded:

| Profile | `shape` `.text` | `control` `.text` | Δ `.text` | Δ file |
|---|---|---|---|---|
| `opt-level = "z"`, fat LTO, 1 CGU, `panic=abort` | 839,160 | 278,028 | **+561,132 (+548 KiB)** | +715,064 (+698 KiB) |
| `opt-level = 3`, no LTO, 16 CGU, unwind | 1,049,192 | 329,207 | **+719,985 (+703 KiB)** | +870,792 (+850 KiB) |

- **Determinism**: five runs produce a byte-identical glyph dump (`sha256 1dfade08…`,
  `glyphs=45 advance=21940`); the Arabic face shapes an RTL string to 18 glyphs, so complex
  shaping is present rather than assumed.
- **Footprint of the decision**: 12 crates, 4.5 MiB of source, 388 files, all permissive
  licenses (MIT / Apache-2.0 / Zlib / Unicode-3.0 data tables).

**(b) `unsafe` exception for a C shaper — not reached, and not reachable here.** The shaper
fits, so the exception path is unnecessary. It is also not measurable in this environment: no
NDK, no Android target, no C HarfBuzz source available offline. Choosing it would have meant
recording a size claim nobody measured, moving `unsafe` into first-party code, and buying no
budget relief (the `.so` row excludes the shaper either way).

**(c) NFR-LAY-02 revision — not taken.** Parity is not weakened because nothing forced it. The
requirement stands unchanged and unverified-pending.

**Decision.** Vendored pure-Rust `rustybuzz` (`vendor/text-shaper`, path dependencies). Recorded
as **ADR-0028** with the alternatives, the measurements, the `unsafe` audit scope, and the
follow-ups. Feature sub-setting was attempted and rejected on evidence: dropping any of
`glyph-names` / `apple-layout` / `variable-fonts` from `ttf-parser` fails to compile against
`rustybuzz` 0.20.1 (2 / 18 / 21 errors; all three 38), so trimming is a maintained source patch
— recorded as a cost of this path, not hidden.

**What is committed, and what is not.** `vendor/text-shaper/` (pinned sources + `README.md`
with tarball digests, patches, licenses, audit, reproduction commands) and `tools/oq-txt-02/`
(the harness, `unsafe_code = "forbid"`, standalone workspace) are committed. Both are `exclude`d
from the workspace, so **no shipping crate depends on the shaper yet** — wiring it into
`nexa-ui` is 9E-impl. The shipping build and its test counts are therefore unchanged by this
step.

**What this does and does not prove.** Proved: the delivery path builds offline, keeps the
`unsafe` lint for first-party code, needs no NDK structurally, is deterministic, and costs
548–703 KiB of `.text`. Not proved: arm64/iOS binary size, per-ABI compression, runtime
shaping cost, and cross-host bit-identity of shaped output. Those need 9E-impl and real
targets (iOS is Tier 3 per NFR-LAY-01).

**Document updates.** ADR-0028 (new); ADR-0025's status line now points at it;
`GRAPHICS_TYPOGRAPHY.md` §6 and §17 mark OQ-TXT-02 resolved with the measured numbers and the
handoff table moves 9E-impl from Blocked to Unblocked; `PERFORMANCE_TARGETS.md` §4 records the
measured shaper cost beside the (unchanged) `.so` row; NFR-LAY-02 gains a dated delivery note
with the parity requirement untouched; `ROADMAP.md` and `docs/decisions/README.md` updated.

## 4. Finding 3 — OQ-RND-01, the deferral is confirmed (no implementation)

**Finding.** The 9E-design report noted that MVP 4 apps cannot brand themselves. The follow-up
asked whether that is still the recorded decision, and whether the roadmap says so plainly
enough for a later reader (or a product owner) not to discover it by surprise.

**Confirmed, not re-decided.** The deferral stands exactly as ADR-0026 records it, and no code,
parser, sema, or HIR change was made:

| Element of the deferral | Where it is recorded |
|---|---|
| Paint values resolve from a runtime theme table; the source language gains no style syntax in MVP 4 | ADR-0026 decision 1; `GRAPHICS_TYPOGRAPHY.md` §§12–13 |
| Built-in `nexa-light` / `nexa-dark` / high-contrast themes only, selected by the host | ADR-0026 decisions 3–4 |
| Theme/contrast changes are paint-only; a font-scale change relayouts with a new `metrics_id` | ADR-0026 decision 4; ADR-0025 decision 5 |
| A source-level style vocabulary is a later, separately approved increment (single additive token-reference property, §4.7 pairs, sema approval) | ADR-0026 decision 7; `GRAPHICS_TYPOGRAPHY.md` §17 OQ-GFX-01 |
| Custom theme loading (format, surface) stays open for 9G | OQ-GFX-02 |

**One additive gap closed.** ADR-0026 and `GRAPHICS_TYPOGRAPHY.md` §13.1 state the limitation,
but `ROADMAP.md` only said where paint values come from, not what an app *cannot* do. A dated
roadmap note now says it in one sentence ("in MVP 4 an app cannot brand itself"), repeats the
deferred increment's exact scope and frozen-stage approval gate, and names the revisit triggers
(product need for brand colour, a third-party app matching a brand, the 9G theme loader).
That is the only change in this step: documentation, no implementation, no language surface.

## 5. Finding 4 — NFR-A11Y-01, "no source triggers" (DECIDED: option (b), not MVP 4)

**Finding.** The 9E-design accessibility model carries fields no MVP 4 program can produce:
`UI_LANGUAGE.md` §4.7 offers `a11y_label` and nothing else, so `checked`, `expanded`, `busy`,
`hint`, live regions, heading levels above 1, and a disabled `TextField` are unreachable. The
brief offered two options: (a) add an additive `UI_LANGUAGE` a11y syntax (recording the exact
frozen-stage scope for later approval), or (b) mark the fields "not MVP 4" with revisit
criteria.

**Decision: (b)**, as recommended. Nothing is added to the language, and no accessibility
semantics are invented.

| Field / capability | MVP 4 | Revisit criteria |
|---|---|---|
| `role`, `label`, `focusable`, `focus_order`, `disabled` (Button), `value`/`focused` | **Emitted** | — |
| `checked` | always `None` | a checkable/selectable primitive, or an approved `checked` property |
| `expanded` | always `None` | a disclosure primitive (likely with 9F lists/trees) |
| `busy` | always `None` | a progress/loading primitive, or observable async action state |
| `hint` | always `None` | a form needing label + hint, or a second localised string |
| Live regions / announcements | not in the IR | a screen must announce an update (usually 9F async) |
| Heading level > 1 | level is 1 | a document-like screen needing an outline |
| `TextField` `disabled` | always `false` | forms disabling input during validation (OQ-A11Y-02) |
| Container/group labels | pruned | grouping needed for a real screen |

These fields stay in the schema, deliberately: the IR does not churn when a trigger arrives, and
an absent value means "no MVP 4 program can express this", not "the model forgot it".

**The deferred language increment is recorded, not adopted.** If a trigger fires, the increment
is a `UI_LANGUAGE.md` §4.7 addition — one property at a time, each with a Compact and a Pro
surface and an equivalence pair (`STATE_MODEL.md` §17), sema validation, and probably HIR
property lowering. Those stages are frozen, so the increment requires explicit approval before
any code; none is proposed. Ordering follows from the table: `a11y_hint` / heading level first
(they serve existing primitives), state fields later (they need primitives that do not exist).

**Why not (a) now.** An additive property set would be dead vocabulary in MVP 4: there is no
primitive that can be checked, expanded, or busy, so the properties would validate and then map
to fields that stay `None` — a frozen-stage change (sema approval, Compact/Pro pairs, possibly
HIR) bought for no user-visible behaviour. The brief's default was (b), and the evidence
supports it rather than merely permitting it.

**What is not weakened.** NFR-A11Y-01 still requires role, label, state, and focus order for
every node the MVP 4 vocabulary can express, and every such node has them. The scope note is
explicit that the absent values belong to nodes that cannot exist in MVP 4, and it names the
fields; no requirement text was deleted or softened.

**Document updates.** `ACCESSIBILITY.md` gains §3.5 (the per-field scope table, the deferred
increment, and what the decision does *not* do), annotations on the IR comments in §3.1, three
stated limitations in §3.3, decided OQ-A11Y-01/02 rows in §13, and an updated handoff table;
`NON_FUNCTIONAL_REQUIREMENTS.md` NFR-A11Y-01 gains a dated MVP 4 scope note; ADR-0027 gains a
dated addendum recording the (a)/(b) decision. No parser, sema, HIR, or runtime change.

## 6. Decision summary

| # | Finding | Status | Artifact |
|---|---|---|---|
| 1 | OQ-TXT-01 — measurement provenance | **Resolved, implemented** | `MeasuredText`/`TextMeasureLog` + `*_with_text_log` in `runtime/nexa-ui/src/layout.rs`, `layout/engine.rs`; 9 tests; `GRAPHICS_TYPOGRAPHY.md` §8.4; `LAYOUT_ENGINE.md` §8 |
| 2 | OQ-TXT-02 — shaper delivery | **Resolved, vendored** | `vendor/text-shaper` (12 crates, pinned + audited), `tools/oq-txt-02` harness, **ADR-0028**, measured size in `PERFORMANCE_TARGETS.md` §4 and NFR-LAY-02 |
| 3 | OQ-RND-01 — app branding deferral | **Confirmed, no change** | ADR-0026 (unchanged) + dated `ROADMAP.md` note restating the limitation and the deferred increment |
| 4 | NFR-A11Y-01 — no source triggers | **Decided: not MVP 4 (option b)** | `ACCESSIBILITY.md` §3.5 and §13, NFR-A11Y-01 scope note, ADR-0027 addendum |

Frozen surfaces were respected: **no parser, sema, or HIR change**, no Layout IR schema change,
no `model_version` bump, no golden-byte churn. The only code added is the additive 9C output
value the design asked for. Nothing here starts 9E-impl or 9D-impl.

## 7. Verification

| Check | Result |
|---|---|
| Baseline before any change | 73 harnesses / **840 passed** / 0 failed / 0 ignored (exit 101 from doctests; matches the 9E-design report) |
| After finding 1 (9 new tests) | 75 harnesses / **849 passed** / 0 failed / 0 ignored |
| After findings 2–4 (docs + vendored tree, no shipping dependency) | 75 harnesses / **849 passed** / 0 failed / 0 ignored |
| IR byte-identity | `text_measurement_log_is_deterministic_and_leaves_the_ir_unchanged` (canonical JSON compared) |
| Offline build of the vendored shaper | `cargo build --release --offline` in `tools/oq-txt-02` |
| `unsafe_code = "forbid"` with the shaper linked | Passes (the harness sets the lint) |
| Non-host build (no NDK proxy) | `cargo build --offline --target wasm32-unknown-unknown` passes |
| Shaper determinism | identical glyph dump over 5 runs (`sha256 1dfade08…`) |
| Workspace metadata after `exclude` | `cargo metadata --no-deps` succeeds; harness and vendored tree stay out of the shipping build |

The doctest failure is a property of the sandbox toolchain (no `rustdoc` in the wheel) and is
identical before and after this work; only the non-doc aggregate is used as evidence.

## 8. Remaining gaps

Not resolved here, deliberately, because they are owned elsewhere or were out of scope:

- **Text parity is still unverified.** The shaper is vendored and deterministic, but no host
  implements `TextMetrics`/shaping yet, no font stack is bundled, and no Android/iOS run has
  compared geometry. NFR-LAY-01/02 stay **pending 9E-impl** and no parity is claimed.
- **Font stack undecided** (OQ-TXT-03 emoji/CJK, OQ-TXT-04 normalisation, OQ-TXT-05 language).
  `MetricsId`'s digest over vendored bytes + font bytes is specified but not implemented.
- **Size is host-measured only.** arm64 per-ABI and compressed sizes, and runtime shaping cost,
  are 9E-impl measurements; ADR-0028 records them as unclaimed.
- **Feature trimming is unavailable** without source patches (recorded as a cost in ADR-0028).
- **`unsafe` outside the workspace lint**: the closure's 400 items are audited-by-pin, not
  covered by `unsafe_code = "forbid"`. A future supply-chain review (Phase 12) should include
  them.
- Untouched open questions: OQ-LAY-03/04/06/08/10–14, OQ-UI-20/21, OQ-GFX-01/02/03/04,
  OQ-A11Y-03/04/05, OQ-RND-04/05/07/10, 9B.1g, and the Core debts.
- The measurement log counts provider calls but the current pass measures each box once
  (`measurement_calls == len`); the memoizing case is covered by design and by the field, not by
  a test, because no pass produces it today.

## 9. Handoff

**Is 9E-impl unblocked?** **Yes.** Both critical-path findings on the shaper side are closed:
provenance is delivered by 9C (finding 1) and the delivery mechanism is decided, vendored,
buildable offline, and sized (finding 2). What 9E-impl now owns, in order: wire
`vendor/text-shaper` into `[workspace.dependencies]`; implement `TextMetrics` and shaped output
over it; define the `MetricsId` digest including vendored bytes; decide and bundle the font
stack (OQ-TXT-03/04/05); measure the arm64 `.so` delta; add the TXT-INV-5 and cross-host
determinism tests. None of those needs another design pass — they need implementation and
targets.

**Is 9D-impl-partial next?** It remains **unblocked and unchanged**: the structural slice (no
text-bearing rendering) never depended on any of these findings. The 9E-dependent part of
9D-impl (text-bearing scene construction) is still gated on 9E-impl producing shaped bindings,
so 9D-impl-partial can proceed in parallel but cannot absorb the text path.

**Recommended next session.** 9E-impl (shaper wiring + provider + font stack). If the goal is
visible progress without new decisions, 9D-impl-partial's structural slice is the lower-risk
alternative and is unaffected by this report.

**Stop point.** This session ends here: no 9E-impl, no 9D-impl, no 9F/9G/9H, no 9B.1g, no Core
debts. Everything above is committed on `arena/86268be1-nexa`.
