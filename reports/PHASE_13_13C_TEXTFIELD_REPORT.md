# Phase 13 — 13C-textfield: OQ-RND-05 + TextField value sync to State — Report

- **Head at report time:** `3a7759d` + this report commit (see §7).
- **Branch / PR:** `arena/7debe82d-nexa` · **PR #49 OPEN** (merge is the
  owner's action; never performed by this session).
- **Scope commission (owner, 2026-12-26):** resolve **OQ-RND-05** (the 9E
  `value` semantics gap, `RENDERING_ARCHITECTURE.md` §10 register) per plan
  §5.13C item (2) — controlled `value` reaching semantics, focus/IME
  behavior, two-way sync with `State<String>`. Nothing else: no
  13C-animations (`OQ-ANI-03`), no pending-future work, no X-29, no other
  OPEN OQ.
- **RC tag:** `v0.1.0-rc.1` at `9d9814b` — **untouched** (verified
  `git tag -l` this session).
- **Handoff:** after this report, **STOP**. Next per plan §5.13C order is
  13C-animations (`OQ-ANI-03`), which is **not started** and requires its
  own commission. 13C itself is **not** closed (items (1) pending future,
  (3) animations, (4) async handlers/X-29 all remain open).

## 0. Plan-vs-reality (normative plan, no split found)

The plan (`docs/architecture/PHASE_13_PLAN.md` §5.13C item (2)) defines no
design-first/design+impl split for this item; the commission resolved the
two candidate directions recorded in the OQ register ("runtime/commit layer
exposes the resolved string" (9B) vs "native leaf owns the text" (9G)):
**both, in their lanes.** No ambiguity arose that warranted a STOP; the
ADR process below recorded the decision.

## 1. OQ-RND-05 — resolution (verbatim question + pointer)

**Verbatim (RENDERING_ARCHITECTURE.md §10 register, as recorded in
ADR-0051 §Context):**

> **OQ-RND-05**: *How does the rendering layer obtain a `TextField`'s
> current text without reading a `State<String>` during scene build or
> paint, and who writes the bound state before `on_input` runs?*
> Evidence: `UI_LANGUAGE.md` §4.7 declares `value: State<String>` and
> §7.2 requires the state to be updated before the handler runs; the
> committed node carries a state *handle* (`PropValue::State`), not the
> string; stage ③ may not read state (RND-R-05), and `LAYOUT_ENGINE.md`
> §7.9 leaves TextField intrinsic policy open.
> Owner: 9B + 9G.

**RESOLVED 2026-12-26 by ADR-0051** (`docs/decisions/ADR-0051-textfield-value-sync.md`;
Proposed `6d0beba` → Accepted (this item only) `14c980b`; no carryover to
any other session, ADR, debt, or phase).

**Resolution in one paragraph:** the native host keeps owning the live
edit buffer (9G's half) — no per-keystroke write reaches the committed
tree, Scene, or Layout IR, and RND-R-05 stays in force. The runtime
commit/dispatch layer owns the other half (9B): `dispatch_input` writes the
full new text into the committed target's bound `State<String>` slot
**before** `on_input` is invoked (write-then-dispatch, mirroring
`State::set`: `assert_write_allowed`, shallow-copy semantics, owning
component dirty-marked). On write failure the input is dropped with
`DispatchOutcome::ValueNotWritten(target)` and the handler is **not**
invoked — fail-closed, no partial state; a stale target drops the input
silently (NoOp). Unbound / `Str`-typed `value` dispatches unchanged
(payload = full new text). Scene and Semantics obtain the text through an
explicit one-shot resolution map produced at commit time by
`UiRuntime::resolved_text_values(&committed)` — `build_scene_with_values`
and `build_semantics_with_values` consume it; scene build, display-list
build, paint, and the default `build_semantics`/`build_scene` never read
`State<T>` (purity preserved in the strict sense). The default builders
are byte-for-byte back-compatible (TextField `value: None`).

The §10 register row now reads "OQ-RND-05 — RESOLVED 2026-12-26 (ADR-0051)";
the readiness row ⑥ cites the resolution; UI_LANGUAGE §7.2, STATE_MODEL §7,
ACCESSIBILITY, GRAPHICS_TYPOGRAPHY, KNOWN_LIMITATIONS 9E and
UI_CAPABILITY_INVENTORY UI-09 all carry the pointer. No other OPEN OQ was
resolved or annotated as resolved.

## 2. Implementation summary (strictly within the ADR-0051 allowlist)

- `runtime/nexa-ui/src/render/input.rs` — `DispatchOutcome::ValueNotWritten(NodeId)`;
  pre-dispatch write for `NormalizedInput::TextEdit` (post-context-resolution,
  pre-handler): bound `PropValue::State(handle)` → decode against the state
  arena → write only if live `State<String>`; failure ⇒ `ValueNotWritten`,
  handler not invoked; stale target ⇒ NoOp; `Str`/absent `value` unchanged.
  `bound_state_handle` helper appended. Clippy collapse applied (let-chain,
  1.97.0-compatible).
- `runtime/nexa-ui/src/render/scene.rs` — `Content::TextInput { placeholder,
  bound, value: Option<String> }`; new `build_scene_with_values(committed,
  layout_ir, text_bindings, resolved: &BTreeMap<NodeId, String>)`;
  `build_scene` delegates with an empty map (output unchanged).
- `runtime/nexa-ui/src/a11y/mod.rs` — new `build_semantics_with_values`
  (same resolution input); `visit`/`derive` take `resolved:
  &BTreeMap<NodeId, String>` (final signature, compiles); `build_semantics`
  delegates with an empty map (`value: None` back-compat).
- `runtime/nexa-ui/src/lib.rs` — `TextfieldValueWriteError`;
  `state_prop_handle<T>`; `pub(crate) textfield_value_write` (downcast
  `RefCell<StateCell<String>>`, `assert_write_allowed`, dirty-mark);
  `resolved_text_values(&committed) -> BTreeMap<NodeId, String>` (read-only
  commit-time factory); `Context::from_path` (pub(crate)).
- `runtime/nexa-ui/src/render/mod.rs` — re-export `build_scene_with_values`.
- `runtime/nexa-ui-android/src/lib.rs` — exhaustive `outcome_name` gains
  `ValueNotWritten(_) => "value_not_written"` (status text only — nothing
  else; Android JNI/EditText keystroke wiring remains 10.5i-deferred; no
  new JNI call, no unsafe added).
- `runtime/nexa-ui/tests/textfield_value_sync.rs` — **NEW**, 6 tests:
  write-before-handler ordering; unbound `Str` pass-through; unknown-handle
  fail-closed; wrong-typed slot fail-closed; stale target ⇒ NoOp (no write,
  no handler); semantics+scene with-values snapshots; default-builder
  back-compat (`value: None`).

No frozen-stage edit was needed: no parser/sema/HIR/MIR change, no new
toolchain feature, no new diagnostic, no C ABI change, no `unsafe`
added/removed, no codegen change. **Frozen-stage allowlist: None** (as
ADR-0051 records).

## 3. Tests before → after (per-suite reconciliation)

**1.97.0** (MSRV; `cargo test --workspace --locked --offline --lib --tests`,
`/tmp/rust197` prefix):

| | Suites | Passed | Failed | Log |
|---|---|---|---|---|
| Baseline (pre-impl, this session, verified) | 128 | 1268 | 0 | `/tmp/textfield-baseline-197.log` (`CARGO_EXIT=0`) |
| Final tree (post-impl) | 129 | **1274** | 0 | `/tmp/textfield-post-197b.log` (`CARGO_EXIT=0`) |

Delta = **+6 passed, +1 suite** — exactly the new
`tests/textfield_value_sync.rs` (6 passed). Per-suite comparison
(name-normalized against the baseline log): **all 128 baseline suites
produce identical pass-counts; zero added or missing baseline suites; zero
failing suites.** (Process honesty: the first 1.97.0 workspace attempt
aborted with `CARGO_EXIT=101` — rustc-LLVM `No space left on device` —
after freeing stale `/tmp` target dirs the resumed run completed green; the
counts above come from the green resume log.)

**1.100.1** (`/tmp/venv1100` rustc/cargo 1.100.1; doctests included;
`RUSTFLAGS`/`RUSTDOCFLAGS` = `-C link-self-contained=no -C linker=cc -C
link-arg=-fuse-ld=bfd`; `/tmp/target-1100-textfield`):

| | Suites | Passed | Failed | Log |
|---|---|---|---|---|
| Documented pre-impl baseline (`PHASE_13_13A_IMPL_4_REPORT.md`; not re-run this session — the tree carried this item's impl at session start) | 164 | 1338 | 0 | `/tmp/verify_1100_impl4.log` (per that report) |
| Final tree | 165 | **1344** | 0 | `/tmp/textfield-1100-final2.log` (`CARGO_EXIT=0`) |

Delta = **+6 passed, +1 suite** — the same new `textfield_value_sync`
suite. No other suite changed content; no baseline test was edited,
weakened, or deleted. **Process honesty:** the first final-tree attempt
found one failure — `nexa-async --test async_runtime ::
many_tasks_run_to_completion_on_all_workers` (`199 vs 200` on the
`completed` counter) — in a crate this item does not touch; the assertion
is the codebase's own known racy counter check (the sibling test waits
rather than asserting immediately). In isolation the test passed 3/3; the
full-suite rerun completed green at 1344/0/165 (log above). No source or
test file changed between the failed and the passing attempt.

**Fail-before** (recorded, this session): with the test file present but
base sources (`git stash push` of the src dirs), `cargo test --test
textfield_value_sync` failed at compile time with **10 errors** —
unresolved `build_semantics_with_values` / `build_scene_with_values`
(E0432), `state_prop_handle` / `resolved_text_values` (E0432/E0599),
`DispatchOutcome::ValueNotWritten` (E0599/E0026), and the missing
`Content::TextInput.value` field. `git stash pop` restored the tree; HEAD
unchanged (`14c980b` at the time). No ASan/LSan claim is made — no
`unsafe`, C ABI, or codegen change; 12E sanitizer harnesses untouched.

`cargo fmt` clean (1.97.0, both crates) after collapsing the test-file
tuple; 1.100.1 venv carries no `rustfmt` component (irrelevant — the fmt
gate is the MSRV 1.97.0 job and it is clean there). `cargo clippy -p
nexa-ui [--tests] --locked --offline` clean (one test-file dead-field
warning removed this session). Docs link gate: 292 markdown files, 0
broken relative links. `tools/release/ui_inventory_check.py --check` OK
(13 sections / 89 bullets). `tools/security/unsafe_inventory.py --check`
OK (**87 sites / 36 crates, all classified and dispositioned** — see §6c
for how this was kept green without touching out-of-allowlist files).

## 4. Gates removed / narrowed / retained

- **Gate ledger (ADR-0051):** NONE removed, NONE narrowed, NONE reworded;
  no new gate added; `E0920`/`E0913`/`E0801` untouched.
- **Gate removal this session:** none.
- **No new exception** to semantics-build purity was introduced — the
  one-shot `resolved_text_values` copy is the sanctioned resolution path,
  not a semantics exception.
- **Narrowing avoided:** the first CI run at `3a7759d` was **red** on the
  MSRV-fmt, OQ-1 and Docs/Links jobs (see §6c). Rather than edit
  `tools/security/unsafe_baseline.json` or `docs/release/UNSAFE_INVENTORY.md`
  (both **outside** the ADR-0051 allowlist), the fix removes the drift the
  authorized android edit caused:
  1. one rustfmt-collapsed tuple in `textfield_value_sync.rs`;
  2. **one blank line removed** in `runtime/nexa-ui-android/src/lib.rs`
     (directly above the new match arm), cancelling the +1 line shift so the
     five `extern_c` baseline records (`444/459/477/494/509`) resolve again —
     **no baseline, doc, or gate file was edited; no record was removed or
     re-classified; `unsafe_inventory.py --check` passes**.

## 5. Commits (this session)

| Hash | Subject |
|---|---|
| `6d0beba` | 13C-textfield: ADR-0051 Proposed — resolves OQ-RND-05 (write-then-dispatch + with-values resolution input) |
| `14c980b` | 13C-textfield: ADR-0051 Accepted — for this item only (docs-only; no carryover) |
| `3a7759d` | 13C-textfield: impl — TextField value sync to State (ADR-0051; OQ-RND-05 resolved) — code+tests+docs (15 files, +607/−30), pushed |
| (this report commit) | 13C-textfield: report + CI-fix riders (fmt collapse; one blank line; PHASE_13_PLAN pointer relocation) |

No force-push; RC tag untouched; `.git` verified against
`origin/arena/7debe82d-nexa` after each push.

## 6. Documentation delivered (allowlisted)

- `docs/ui/STATE_MODEL.md` — §7 pre-dispatch write paragraph (ADR-0051 pointer).
- `docs/ui/UI_LANGUAGE.md` — §7.2 input row: write-then-dispatch; resolved by ADR-0051.
- `docs/ui/RENDERING_ARCHITECTURE.md` — §8.3 TextEdit row → write-then-dispatch/fail-closed;
  §8.5 deferral list annotated; §9/§10 register **OQ-RND-05 → RESOLVED 2026-12-26 (ADR-0051)**;
  readiness row ⑥ → Unblocked (ADR-0051).
- `docs/ui/ACCESSIBILITY.md` — intro cross-ref; OQ-A11Y-02 row annotated (no decision change;
  DECIDED not-MVP-4 in force); §3.5/implementation note; §"Unchanged" paragraph rewritten.
- `docs/ui/GRAPHICS_TYPOGRAPHY.md` — cross-ref annotated.
- `docs/release/KNOWN_LIMITATIONS.md` — 9E entry rewritten in place (ADR-0051; with-values
  resolution; default `value: None`; `disabled` unchanged).
- `docs/release/UI_CAPABILITY_INVENTORY.md` — UI-09 limitation 4 + OQ-RND-05 reference →
  "resolved 2026-12-26 ADR-0051"; inventory gate re-checked green.
- `docs/architecture/PHASE_13_PLAN.md` — additive §5.13C status pointer (item (2) delivered;
  items (1)/(3)/(4) pending; 13C not closed).

## 6c. CI at `3a7759d` — observed RED, root-caused, fixed, re-verified

Observed `gh pr checks 49` at `3a7759d` (2026-12-26): **Docs, Links &
Phase 1-2 Spikes — fail**; **MSRV 1.97.0 (fmt, clippy -D warnings) —
fail**; **OQ-1 Rust Toolchain Gate (1.100.1) — fail**; all other jobs
pass (Android API 26/30/31/35, builds, SBOM, sanitizers, supply chain,
reproducibility, coverage grouping; OQ-3 self-skipping by design).

Root causes (from check-run annotations; the workflow log endpoint
returned EOF, so annotations + local reproduction of each gate were used
instead):

1. **MSRV/OQ-1:** `runtime/nexa-ui/tests/textfield_value_sync.rs` tuple
   not rustfmt-collapsing (CI fmt is the 1.97.0 recipe) — fixed with
   `cargo fmt -p nexa-ui`; `--check` clean.
2. **Docs/Links (unsafe inventory sub-step):** the authorized one-line
   `ValueNotWritten` arm shifted the five `nexa-ui-android` `extern_c`
   sites (+1 line), staling the `unsafe_baseline.json` records and the
   generated `UNSAFE_INVENTORY.md` — fixed by removing one blank line
   above the arm (no baseline/doc/gate edits; `unsafe_inventory.py
   --check` = **OK**).
3. No other Docs-job step failed locally (ADR-0002 spike, exp_2B,
   nesting-depth probe, platform matrix, UI inventory, text-shaper probe,
   sanitizer evidence, markdown links — all green, run in this session).

The report commit carries these fixes; the CI state of the report head is
recorded in §11 to the extent observed (PR #49 remains **OPEN**; merge is
the owner's action; merge should wait for green CI).

## 7. Preserved (explicitly NOT resolved / changed)

- **OQ-A11Y-02** (`TextField.disabled`) — remains **DECIDED not-MVP-4**;
  `disabled` is not implemented; 13C-textfield did not reopen it.
- **OQ-A11Y-03** (restoration), **OQ-A11Y-05** — unchanged; **OQ-RND-04 /
  OQ-RND-07 / OQ-RND-10** — unchanged (all still OPEN).
- **OQ-ANI-03** — not started; **13C-animations** — not commissioned here.
- **X-29 / A-12G-07** — OPEN; **B-1** — OPEN; **E0910** — **not fixed**.
- **PD-2, PD-11, PD-14** — untouched; no PD-14 trigger introduced.
- **SECURITY_REVIEW.md** — untouched. **UNSAFE_INVENTORY.md /
  unsafe_baseline.json** — untouched (see §4/§6c).
- **Android JNI / EditText keystroke wiring, IME composition policy,
  clipboard, `enabled` property, per-keystroke committed-tree writes,
  display-list/Layout IR schema** — out of scope, recorded as such; no
  claim otherwise.
- **13C-pending-future, 13B, 13D** — not started.
- **No release / marketing claims; no crates.io dependency added;
  RC tag `v0.1.0-rc.1` untouched at `9d9814b`; PR #49 not merged.**

## 8. Non-claims

- No claim of on-device Android behavior (emulator leg NOT run; JNI path
  untouched). No claim of IME correctness. No claim of clipboard support.
- No performance claim; no ASan/UBSan/LSan claim (no `unsafe`/C ABI/codegen
  change; sanitizer harnesses untouched).
- No claim that 13C is closed; no claim CI is green at the report head
  beyond what §11 records.
- Native-leaf buffer remains host/JNI-owned; the runtime holds no text
  between keystrokes outside the slot.

## 9. Handoff

13C-textfield is **delivered and verified** per the commission. Per plan
§5.13C and the session's explicit instruction, **this report ends the
task**: no 13C-animations, no cleanup, no extra items. Next session, if
commissioned, is **13C-animations (`OQ-ANI-03`)** — owner's call.

## 10. Reproduction

1.97.0 baseline/final: `PATH=/tmp/rust197/prefix/bin:$PATH
CARGO_HOME=/tmp/cargo-home-197 CARGO_TARGET_DIR=<fresh-dir> cargo test
--workspace --locked --offline --lib --tests -j 4` — compare
`grep -E '^test result:' | awk '{s+=$2} END {print s}'` and suite counts;
name-normalize `Running ` lines for per-suite diff.
1.100.1 final: `PATH=/tmp/venv1100/bin:$PATH CARGO_HOME=/tmp/cargo-home-1100-textfield
CARGO_TARGET_DIR=/tmp/target-1100-textfield RUSTFLAGS="-C link-self-contained=no
-C linker=cc -C link-arg=-fuse-ld=bfd" RUSTDOCFLAGS=<same> cargo test
--workspace --locked --offline -j 2` — expect 1344/0/165 with the new suite.
Fail-before: `git stash push runtime/nexa-ui/src runtime/nexa-ui-android/src
&& cargo test --test textfield_value_sync` (expect 10 compile errors)
`&& git stash pop`.
Gates: `python3 tools/release/ui_inventory_check.py --check`;
`python3 tools/security/unsafe_inventory.py --check`; CI docs-job link
recipe (292 md, 0 broken).

## 11. Observed CI at the report head

`gh pr checks 49` at `94beb9a` (the report head, pushed 2026-12-26):
**all checks pass** — MSRV 1.97.0 (fmt, clippy -D warnings, unit+integration
tests) 3m12s; OQ-1 Rust Toolchain Gate (1.100.1) 2m24s; Docs, Links &
Phase 1-2 Spikes 18s; API 26/30/31/35 text-shaping legs, Canvas API 31/35,
Android API-35 build (both), Reproducibility, SBOM, Sanitizers, Supply
chain, Workflow hygiene, Interop — all pass; OQ-3 self-skips by design
(manual/opt-in). PR #49 remains **OPEN**; merge is the owner's action.
CI at `3a7759d` (pre-report-commit) was red on MSRV-fmt / OQ-1 / Docs —
root-caused in §6c, fixed in `94beb9a`, and green at `94beb9a` as recorded
here.

## 12. Bottom line

13C-textfield: **DONE** — OQ-RND-05 RESOLVED via ADR-0051 (Accepted, this
item only); both baselines green on the final tree (1.97.0: 1274/0/129;
1.100.1: 1344/0/165, CARGO_EXIT=0 with doctests); fail-before recorded;
gates kept; 13C not closed; handoff above. Zero commits = BLOCKED was not
entered: commits `6d0beba`, `14c980b`, `3a7759d`, and this report commit.
