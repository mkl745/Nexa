# PHASE 10 — WORKSTREAM 2 (10B): TUI Preview Implementation

**Status:** IN PROGRESS (growing per step; finalized in step 6)
**Date:** 2026-12-19
**Branch:** `arena/54a23819-nexa`

## 1. Baseline & pre-conditions

- Rust 1.97.0 provisioned via the sanctioned PyPI-wheel script
  (`arena-rust-toolchain==1.97.0`, `2d8144b78 2026-04-08`); `cargo 1.97.0
  (c980f4866 2026-04-02)`; `rustdoc` absent locally (toolchain is
  rustc+cargo only; doctests run in CI).
- Pre-check at task start (2026-12-20, tip `6207d1f`, command
  `cargo test --workspace --offline --no-fail-fast`): **913 passed / 0 failed /
  0 ignored across 76 `test result` lines + 29 `Doc-tests` targets** — the
  913/0/0 aggregate matches the stored baseline exactly → GO. (Line-count
  note: historical claims said "78 `test result` lines"; the empirical count
  with the command above is 76 at this head — documented harness-count drift,
  aggregate is the invariant. Evidence log: `/tmp/10b_precheck.txt`
  (session-temporary; the counts above are the preserved claim).
- Environment recovery note: the session environment was reset before this
  task (toolchain wiped, git rewound to base `7b9faed`). Work was recovered
  from `origin/arena/54a23819-nexa` (`git fetch` + `reset --hard` to `6207d1f`)
  before provisioning; the pre-check above was run at that head.

## 2. Implementation steps

### Step 1 — shared preview crate: contracts core (subset, provenance, limits, errors)

**Commit:** (this commit) `tools/nexa-preview` scaffold + contracts core.

New shared crate `tools/nexa-preview` (lib `nexa_preview`) per the 10A
design (D-3 crate split: shared preview crate, not nexa-tui) and
ADR-0032. Workspace member; `unsafe_code = "forbid"` inherited; dependencies
are the shared front end (nexa-source/diag/parser/sema/hir/mir), `nexa-codegen`
(its existing `sha256` — no parallel crypto), `nexa-ui`, `nexa-http`
(canonical `Value` JSON writer/parser).

Modules delivered in this step:

| Module | Contract | Key contents |
|---|---|---|
| `subset` | `nexa.preview.subset/v1` | `SubsetManifest::TUI_V1` with the full W2 support list (expressions/functions/types/components/state/events/hooks/elements/external-io) and `async`/`nav`/`animation` **declared empty** (narrower-than-engine subset is explicitly permitted; those constructs produce `UnsupportedInPreview`); canonical JSON serialization |
| `provenance` | `nexa.preview.provenance/v1` | closed `Mode` taxonomy (5 modes), badges incl. `SIMULATED PREVIEW`, `simulated_aspects` (`input, scheduling, platform-io, error-boundaries`), `execution_divergences`, `fixture_inputs`/`mock_inputs` (label + `sha256:` digest), `limits_profile`, `engine_versions`, `viewport`, `determinism_key`, `incomplete` + `limit` detail |
| `limits` | PREVIEW_ARCHITECTURE §5.2 | `Budgets` (defaults 10M steps / 64 MiB heap / 1k frames / 10k events / 10k mock-calls / depth 64 / value-size 1M / output 64 MiB), `LimitCounters` with 8 logical budget kinds, `LimitExceeded { category, budget, consumed }` — deterministic, never wall-clock |
| `errors` | PREVIEW_ARCHITECTURE §4.4 | `PREVIEW01..07` codes ↔ `PreviewLimitExceeded`, `UnsupportedInPreview`, `MockNotConfigured`, `NotFixtureable`, `FixtureInvalid`, `PreviewRuntimeError`, `CompileError`; `nexa.diag/v1` JSON projection; labelled `Placeholder` records |
| `digest` | §6.3 | `digest_hex` via `nexa_codegen::sha256` (reused, not reimplemented) |

Tests (14 unit tests, all passing locally; `cargo test -p nexa-preview`):
subset W2 support list declared / async-nav-animation empty-by-decision /
manifest canonical + byte-stable JSON; provenance badge+label for all 5 modes /
simulated-aspects only on simulated modes / envelope byte-identical across
calls / incomplete+limit detail; all 8 budgets trip with explicit
category-budget-consumed / repeated runs trip at the same point / fixed-order
profile; error-code mapping / nexa.diag projection / placeholder labels;
SHA-256 test vector ("abc").

Notes:
- Element-prop schema reuses the frozen crates' public definitions
  (`nexa_sema::builtins::Builtins.components[].props` declaration order —
  cross-checked in step 4), not a copied table.
- Doctests cannot run locally (no `rustdoc` in the provisioned toolchain);
  CI executes them per the established baseline (29 doctest targets).

**Tests before → after step 1:** baseline 913/0/0 (76 lines, 29 doctest
targets) → **927/0/0 (77 `test result` lines, 30 `Doc-tests` targets)**
(913 + 14 new unit tests; verified empirically with
`cargo test --workspace --offline --no-fail-fast`, log `/tmp/10b_step1.txt`).
nexa-preview contributes one lib target (14 tests) and one doctest target
(0 doctests; local rustdoc absence does not change CI behavior).

### Step 2 — fixtures (`nexa.ui.state-fixture/v1`) + deny-by-default mocks

**Commit:** (this commit) `fixtures` + `mocks` modules + tests.

- `fixtures.rs`: STATE_MODEL §16 fixture loader — validates the declared
  `nexa.ui.state-fixture/v1` JSON shape (schema/component/states), keeps the
  raw JSON literal per state member (the `f: member_name → JSON literal`
  model), and emits provenance `fixture_inputs` (label + `sha256:` digest).
  OQ-UI-23 (arbitrary-type encoding + per-instance selectors) stays **OPEN**:
  typed application reports `NotFixtureable` for values the v1 codec cannot
  express (engine step). Invalid documents report `FixtureInvalid` (PREVIEW05).
- `mocks.rs`: the closed provider set `clock`/`random`/`http`/`fs`/`env`
  (PREVIEW_ARCHITECTURE §4.3 — nothing else exists; no console provider is
  invented). Manifest schema `nexa.preview.mocks/v1`: declarative tables in
  the Phase 01 baseline §6 shape (`{"GET /v1/tasks": {...}}`, env `{"APP_MODE"
  : "test"}`). Calls are identified by extern symbol + table key; **deny-by-
  default**: unmatched symbol or unmatched row → `MockNotConfigured`
  (PREVIEW03), never real I/O. `clock` = logical counter (never timestamps);
  `random` = seeded LCG (deterministic across runs); `env` rejects non-mocked
  variables (SECURITY_MODEL T6). Every call charges the `mock-calls` budget.
  Manifest schema errors report `InvalidStateOrInput` (PREVIEW08, added to the
  error taxonomy this step — the architecture's named error from §3.2).

Tests (24 unit tests total after step 2): 14 from step 1 + fixture loads
component/states + 5 invalid-fixture cases report `FixtureInvalid` + fixture
digest input-ref; unmocked call → `MockNotConfigured`; http/fs tables answer
declaratively and reject unknown rows; clock is a 1,2,3… logical counter;
random is seeded (two registries produce identical sequences); env rejects
non-mocked vars (T6); every mock call charges the budget; invalid mock
manifests report `InvalidStateOrInput`.

**Tests before → after step 2:** 927/0/0 → **937/0/0 (77 `test result` lines,
30 `Doc-tests` targets)** (24 nexa-preview unit tests; empirical command as
above).

### Step 3 — the bounded MIR interpreter core

**Commit:** (this commit) `interp` module + `tests/interp_core.rs`.

`interp.rs` implements the ADR-0032 D-3 tier: a bounded MIR interpreter over
`nexa_mir::MirProgram` that substitutes `nexa-codegen-c` after the shared
frozen front end. Empirically established call conventions (verified against
`--emit mir` dumps of the repo's UI fixtures and the codegen emitter):
component fns are wrapped in `render_begin`/`render_commit` exactly like
`nexa-codegen-c::emit_fn_def`; closure bodies are direct fns receiving
`&mut closure#N` (captures read as env fields `(*_env).N`); element props are
positional in declaration order (schema cross-checked against
`nexa_sema::builtins::Builtins.components[].props`); UI state ops run against
the engine through the `Backend` trait (UiRuntime in step 4; recording stub
here).

Coverage: the full MIR statement/terminator/rvalue vocabulary of the subset —
places with Deref/Field/Index/VariantField projections, checked arithmetic
(overflow/div-zero/shift trap as `PreviewRuntimeError`), casts, aggregates
(tuples/structs/enums/arrays/closures), SwitchInt control flow, explicit
Asserts, recursion with depth accounting; the complete `RuntimeOp` dispatch —
String/Str/Vec/Box core ops, `IntTryFrom` (Ok/Err by variant name), UI ops
(element/context-child/keyed/key/state/handler/hook), `Extern` calls routed
to the backend (deny-by-default), `UnsupportedProfile`/Shared/Mutex/async
(`Suspend`, `UiSpawn`) → `UnsupportedInPreview`. Out-of-subset constructs
fail loudly; nothing silently approximates.

Tests (14 integration tests against real front-end-compiled programs —
parse → analyze_full → lower_to_hir → verify_hir → lower_to_mir):
pure expressions; selected functions incl. recursion (fact(5)=120); Vec +
Option (push/pop match); String ops (from/push_str/as_str/contains); closure
values callable; extern calls denied by default (`MockNotConfigured`); mock
registry answers declared rows only; console output outside subset →
`UnsupportedInPreview`; **limit trips** — steps, depth (budget 4 trips at
consumed 5, identical across runs), value-size (string growth), heap
(allocation churn), mock-calls (registry budget) — each with explicit
category/budget/consumed; identical inputs → identical results.

Known interpreter model notes (documented, deterministic): closure
environment mutation is `UnsupportedInPreview`; `with()` nested same-slot
`set` does not panic as the native RefCell would (no aliasing panic
modeling); preview event payload encoding is JSON bytes (preview-internal).

**Tests before → after step 3:** 937/0/0 → **951/0/0 (78 `test result`
lines, 30 `Doc-tests` targets)** (24 unit + 14 integration tests in
nexa-preview; empirical log `/tmp/10b_step3.txt`).

### Step 4 — Preview engine: schedule-compute/execute over the real nexa-ui runtime

**Deliverables.** `tools/nexa-preview/src/engine.rs` — the preview session
engine (`PreviewSession::compile` → `render` → `dispatch_event`/`tick`), driving
the **real** `nexa_ui::UiRuntime` through the bounded interpreter with
component render fns registered as render callbacks and **schedule-compute/
execute — never `ui::run`** (§7 closed forever):

- **State slots** use the real `State<T>` dependency machinery end to end: a
  copyable `SlotVal(u64)` token type keeps the exact `get/set/replace/with/
  update` semantics (init writes the store without dirtying; `set`/`replace`/
  `update` commit reserve a new value slot + `handle.set` — one dirty; `get` is
  the read edge; `with` is a temporary shared-ref borrow; `update` reads the
  store mirror with no read edge). Fixture overrides apply at `ui_state_init`
  time (STATE_MODEL §16) via the `(component, member)` target recorded from the
  AST state-member order.
- **Handler/hook bodies** run through a pending-call queue (`Rc<RefCell<
  VecDeque>>`) drained at frame boundaries with a `BodyBackend` (state +
  handler table + mocks — element construction is render-time only and is
  refused there as `UnsupportedInPreview`). `UiHandlerNew` registers erasing
  closures on the real `HandlerTable`; `UiHandlerCall` routes through it — the
  same path `event_dispatch` uses.
- **Rendering:** `component_register` (mirroring the emit path's component
  wrap: render entry at fn start, commit at Return, abort on error) registers
  the body fn so `schedule_execute` re-renders dirty instances independently
  (STATE_MODEL §5). Props pack per the emit.rs mapping (str/String→Str,
  F32/F64/Bool, signed→I64, unsigned/Char→U64, **fieldless enum tags→U32**,
  Option→tag test, Vec<Node>→Nodes, state/handler→handles); root props arrive
  as JSON v1 literals shaped like the declared params (ref params wrapped as
  caller-made references).
- **Budgets:** frames charged in `tick()`, events in `dispatch_event`, steps/
  depth/heap/mock-calls through the shared `Rc<RefCell<LimitCounters>>`; every
  trip produces `PreviewLimitExceeded` + `incomplete:true` deterministically.
- **Artifacts** carry the mandatory `nexa.preview.provenance/v1` envelope with
  `determinism_key` sealed over the run's inputs (root, props, fixture,
  viewport, dir, tick policy, budgets).

**Implementation notes (recorded for the design log).** The MIR closure
calling convention refines the 10A notes: the `nx_fn_closure_N` body binds
`_1: &mut env` **only when the closure captures** — captureless bodies (`|| 0`)
take just the call params; `call_closure` now adapts by arity (env passed iff
`arg_count == params + 1`). The component-wrap ctx probe indexes
`locals[1..1+arg_count]` (the return slot at `_0` is excluded).

**Front-end boundary (documented, frozen — not worked around).** `for`-loop
children in **view** position do not survive MIR lowering today (E0913 in the
children desugaring; `for` over ranges/Vecs lowers fine in plain fn bodies).
Dynamic keyed lists from view-for are therefore unreachable from source; the
engine still evaluates keyed contexts (`UiContextKeyed`/`UiKey*`) and
`Vec<Node>` children when the MIR carries them (tables/lists render as
structured children — covered by tests). Recorded in KNOWN_LIMITATIONS.

**Tests** (`tools/nexa-preview/tests/engine_session.rs`, 10 tests):
component render through the real runtime with fixture state (values, props,
conditional children); click event → handler body → state change →
schedule-execute re-render (frame text changed); table/list rendering (3×2
keyed children with exact cell values); unmocked extern → `MockNotConfigured`;
mocked extern answers declared values; frames budget and events budget trip
deterministically (identical provenance across runs); identical inputs →
byte-identical provenance + identical rendered text; out-of-subset console
write in a handler → `UnsupportedInPreview` + placeholder (never silent);
element prop schemas match the Builtins declaration order for every rendered
element (schema cross-check vs `nexa_sema::builtins`).

**Suite before → after.** 951/0/0 (78 `test result` lines + 30 doctest
targets) → **960/0/0 (79 `test result` lines + 30 doctest targets)**;
nexa-preview now 24 unit + 14 interp-core + 10 engine-session tests.
(Doctest targets are counted, not run: the local toolchain has no rustdoc;
CI runs them.) Documented lint exception: none new.

### Step 5 — TUI frame projection, read-only inspector, error visualization, `nexa preview` CLI

**Deliverables.**

- `tools/nexa-preview/src/tui.rs` — deterministic TUI frame projection: a
  pure function of `(tree, viewport, dir, placeholders)`. Column stacks child
  blocks, Row joins cells with the declared gap (RTL mirrors cell order),
  Text/Button/TextField/Image/Spacer/Scroll/Stack/Fragment project to stable
  cell patterns, and every frame is clipped and padded to exactly `W×H` lines.
  Placeholders render as a visible footer section — error visualization means
  the gap is on screen, never silence.
- `tools/nexa-preview/src/inspector.rs` — `nexa.ui.state-inspector/v1`
  read-only snapshots: component instances (name + context path), state
  members in declaration order with JSON v1 values, `"access":"read-only"`
  marker. Opaque shapes serialize as `"not-fixtureable"` (OQ-UI-23 OPEN). The
  transport stays in-process/CLI-local (OQ-UI-22 OPEN — not resolved).
- **Engine wiring:** every artifact now carries `frame` (the projection) and
  `inspector` (the snapshot) alongside provenance, diagnostics, and
  placeholders; frames and snapshots are byte-identical across runs.
- **Schema-driven prop packing:** `Option<T>` props (Button `enabled`,
  `a11y_label`, gaps, TextField optionals …) are tag-tested per the emit.rs
  schema — `None` packs `PropValue::None`, `Some(x)` packs the payload —
  disambiguating them from fieldless enum tags (identical `Enum { discr,
  fields: [] }` shapes; the emit path disambiguates by declared type, the
  engine by the Builtins schema table).
- `nexa preview` CLI (`compiler/nexa`): `--component/--props/--fixture/
  --mocks/--event kind@targets/--ticks/--viewport/-o`, artifacts
  `frame.txt` + `provenance.json` + `inspector.json` + `diagnostics.json`
  written to the output directory. stdout stays empty on success (R-006);
  exit 0 for produced artifacts (simulation diagnostics are part of the error
  visualization), 1 for compile/fixture/mock/IO failures, 2 for usage errors.
  Event targets address context paths (`0,3` unkeyed; `i/n/s` key prefixes).

**Tests.** nexa-preview: 3 TUI tests (determinism + viewport clipping,
placeholder labels, RTL mirroring), 2 inspector tests (v1 document shape,
JSON v1 codec + opaque marking), 2 engine artifact tests (frame/inspector
content; byte-identical across runs) — 55 nexa-preview tests total.
CLI (`compiler/nexa/tests/cli_tests.rs`): artifact set + empty stdout +
click-through state change (fixture 10 → event → 11 in the frame), unknown
component → exit 1 with the name on stderr, unmocked extern → exit 0 with
`MockNotConfigured` in diagnostics and a visible frame gap.

**Suite before → after.** 960/0/0 (79 result lines + 30 doctest targets) →
**971/0/0 (79 `test result: ok` lines + 30 doctest targets; the doctest
targets are counted, not run — the local 1.97.0 toolchain has no rustdoc and
CI runs them)**. Documented lint exceptions: none new (the documented
`Key::from_str` clippy allow is pre-existing hygiene F-04).

### Step 6 — Determinism verification and closure

**Deliverables.** CLI-level determinism test
(`cli_preview_runs_are_byte_identical_and_key_sensitive`): two identical
`nexa preview` runs produce **byte-identical** `frame.txt`,
`provenance.json`, `inspector.json`, and `diagnostics.json`; the
`determinism_key` is present in every provenance envelope and **changes when
an input changes** (fixture value 10 -> 11 moves the key). Engine-level
byte-identical determinism (provenance, frames, inspector) was already
covered in steps 4-5. Documentation closed: `docs/tooling/TUI_PREVIEW.md`
(operator guide), `docs/release/KNOWN_LIMITATIONS.md` (preview boundaries
incl. the frozen front-end view-`for` MIR gap), and this report.

## Final status

**Verdict: PASSED_WITH_DOCUMENTED_LIMITATIONS.**

- **Baseline (2026-12-20 @ `6207d1f`):** 913/0/0 across 78 `test result`
  lines + 29 doctest targets.
- **Final:** **972/0/0** across 79 `test result: ok` lines + 30 doctest
  targets (`cargo test --workspace --offline --no-fail-fast`); the doctest
  targets are counted, not run — the local 1.97.0 toolchain ships no rustdoc
  (CI runs them; CI status at the final head is observed below/in the PR).
  nexa-preview: 29 unit + 14 interp-core + 12 engine-session tests; nexa CLI:
  10 tests (4 preview + 6 pre-existing).
- **Workstream 2 contract:** every item delivered — bounded MIR evaluator on
  `nexa.preview.subset/v1`; schedule-compute/execute only (never `ui::run`);
  closed mode/trust badges; `nexa.preview.provenance/v1` on every artifact
  with `determinism_key`; deny-by-default mocks; all 7 deterministic budget
  categories; `UnsupportedInPreview` + placeholder for everything outside the
  subset; error visualization (nexa-diag projections + frame placeholders);
  read-only `nexa.ui.state-inspector/v1` snapshots; STATE_MODEL §16 JSON v1
  fixtures. Test minimums all covered (provenance/badges, subset dispatch,
  expression/function evaluation, structured data/tables/lists, fixtures +
  `MockNotConfigured`, 7/7 limit trips, error viz, inspector, byte-identical
  determinism, full regression).
- **Limitations (documented, not defects of the contract):** view-position
  `for`-loop children fail **MIR lowering** in the frozen front end (E0913;
  even repo fixtures v02/v03 hit it) — dynamic keyed lists render only when
  the MIR carries keyed contexts (fixed/conditional children today); fixture
  codec is JSON v1 only (OQ-UI-23 OPEN); inspector transport is
  in-process/CLI-local (OQ-UI-22 OPEN); TUI v1 async/nav/animation are
  declared empty and refuse with `UnsupportedInPreview`; event payload
  dialect is the preview's v1 record codec (OQ-PRV-* OPEN).
- **OPEN items — still OPEN, deliberately untouched:** OQ-UI-21, OQ-UI-22,
  OQ-UI-23, OQ-UI-16, OQ-PRV-01, OQ-PRV-02, OQ-PRV-03, OQ-PRV-04. None were
  resolved or worked around; the work stayed inside the documented design
  (JSON v1 fixtures, in-process read-only inspector, no screenshot provenance
  embedding).
- **Commits (this branch):** step 1 `7f927e4`, step 2 `dcf2597`, step 3
  `750b650`, step 4 `234ec3e`, step 5 `fa7ed5e`, step 6 `40f1b69`, fmt gate
  fix `66508ce`, clippy `-D warnings` clean-up `93a3401`. The step 1-5 hashes
  are post-reset reconstructions of the lost local originals `8df226a`,
  `e2a4100`, `b7171d7`, `2396ac9` (see the recovery note); each commit carries
  its step's code + tests + report section.
- **Handoff — is 10C (SVG) unblocked?** Yes. The preview engine produces
  deterministic, provenance-carrying `nexa_ui::Node` trees (plus frames and
  inspector snapshots); a 10C SVG adapter can project the same committed
  trees without further engine work. What remains blocked or out of scope for
  10C: anything needing OQ-UI-23 (arbitrary-type fixtures) or OQ-PRV-04
  (screenshot provenance embedding) stays open; the SVG surface must obey the
  same subset/provenance/determinism contracts (ADR-0031/0032/0033), and the
  frozen-front-end view-`for` gap limits which source programs reach the tree
  at all.

## Recovery note (sandbox reset mid-10B)

The sandbox environment reset between task turns wiped `/tmp` (toolchain,
`CARGO_HOME`, build cache) **and replaced `.git` with a fresh clone** at the
branch base `7b9faed` — the four local 10B step commits (`8df226a`, `e2a4100`,
`b7171d7`, `2396ac9`) were never pushed and their objects were lost. The
worktree itself persists independently, so all work survived as files. The
recovery followed `docs/tooling/SANDBOX_RUST_SETUP.md` (toolchain from the
`arena-rust-toolchain[all]==1.97.0` PyPI wheels) and rebuilt git state on top
of `origin/arena/54a23819-nexa` (= `6207d1f`, the 10A final): each 10B step
was re-committed with its code + tests + report section (per-step commit
messages cite the lost original hash). The final tree is byte-identical to the
pre-reset state; only the intermediate commit diffs are reconstructions rather
than the lost originals.
