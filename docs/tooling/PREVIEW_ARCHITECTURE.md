# Preview Architecture & Trust Model (Phase 10 — W1, normative)

> **Document Status:** Phase 10 Workstream 1 design (2026-12-20). Normative for
> Phase 10 preview consumers W2–W7. Design-only at delivery: no preview
> implementation exists yet.
> **Supersedes-in-part:** [`docs/architecture/PREVIEW_ARCHITECTURE.md`](../architecture/PREVIEW_ARCHITECTURE.md)
> (Phase 01 baseline, 2026-12-16) — see §1.2. The baseline's §3 JSON preview
> shape remains the referenced 9D-consumer adapter example (LAYOUT_ENGINE
> §4.3); where the two documents conflict, **this document wins** (notably the
> fixture format, §5.2).
> **Decisions:** ADR-0031 (trust model & labelling), ADR-0032 (shared preview
> contract), ADR-0033 (sandbox boundary & resource limits).
> **Report:** `reports/PHASE_10_10A_DESIGN_REPORT.md`.

---

## 1. Scope, normative basis, and non-goals

### 1.1 What this document defines

The preview architecture for `nexa preview` / `nexa screenshot` (W4), the TUI
preview engine (W2), the SVG pipeline (W3), the local Web viewer (W5), and
Nexa Studio (W6): preview **modes and trust levels**, the **mandatory
labelling** contract, the **shared preview contract** every consumer implements
(supported subset, fixtures/mocks, execution limits, error visualization,
state/component inspection), **sandboxing and resource limits** for untrusted
input, and **determinism/reproducibility** requirements. It is the
`docs/tooling/PREVIEW_ARCHITECTURE.md` required output of the Phase 10 spec
(NEXA_MASTER_PROMPTS.md, Phase 10 Required outputs).

### 1.2 Normative basis — one pipeline, no parallel semantics

The Phase 10 spec is explicit: *"Reuse the same language and layout contracts.
Do not build a parallel parser or independent UI semantics."* Concretely, the
preview pipeline consumes **the same artifacts** as the native toolchain, at
the same versions:

| Stage | Contract (owner) | Preview use |
|---|---|---|
| Source model, lexer, parser, AST | `nexa-source`/`nexa-lexer`/`nexa-parser`/`nexa-ast` (**frozen**) | Identical parse, including error-recovery `Error` nodes |
| Name/type/ownership checks, diagnostics | `nexa-sema` (**frozen**), `nexa-diag` | Identical codes and spans; diagnostics are preview output too |
| HIR lowering | `nexa-hir` (**frozen**) | UI constructs desugar to ordinary functions (UI_LANGUAGE §9 "P2"; §9.8: "UI constructs reach HIR as ordinary functions … need no UI-specific IR") |
| MIR | `nexa-mir` | **Execution tier of the interpreted/mocked modes** (UI_LANGUAGE §9.8 "the Phase 10 bounded MIR interpreter") |
| Native codegen | `nexa-codegen-c` | Used unchanged by the `native` mode; bypassed (not forked) by `interpreted`/`mocked` |
| Reactive state model | `docs/ui/STATE_MODEL.md` (9B.0) | Same rules: scheduling §5, render counts §11, consistency §12. **Preview drives `schedule-compute`/`execute` directly and does NOT use `ui::run`** (STATE_MODEL §13.2 provisional note; OQ-UI-21 stays OPEN) |
| Layout | `docs/ui/LAYOUT_ENGINE.md` (9C): `layout_committed(committed, viewport, text_metrics, measurements) -> LayoutIr`, integer `LU` (1/64 dp), `model_version = 1` | Byte-identical `LayoutIr` for identical inputs; `metrics_id` recorded in every output envelope (§4.2) |
| Render tree & draw commands | `docs/ui/RENDERING_ARCHITECTURE.md` (9D): `build_scene -> Scene` (`SCENE_VERSION = 1`), `emit_display_list -> DisplayList` (`LIST_VERSION = 1`, command set §6.2) | Preview consumers are stage-⑤ *renderers* of the same `DisplayList` (RENDERING_ARCHITECTURE §3.1: `paint(DisplayList, device) -> pixels / SVG / ANSI cells`) |
| Text | `docs/ui/GRAPHICS_TYPOGRAPHY.md` (9E): `TextPipeline::shape(TextRequest) -> ShapedText`, bundled font stack, bounded cache | Same shaper in `interpreted`/`mocked`/`native`; simulated metric tables allowed **only** in a SIMULATED-labelled mode and never in a parity claim (LAYOUT_ENGINE §8.4, `[Decided]`) |
| Semantics | 9E: `build_semantics(committed, layout_ir, dir, focus, metrics_id) -> SemanticsIr` (`version`, `layout_version`, `viewport_dir`, `root`, `diagnostics`) | Same pure function; feeds preview a11y panels and error surfaces |
| Navigation & animation | `docs/ui/NAVIGATION_ANIMATION.md` (9F): `NavStack` (`NAV_VERSION = 1`), `AnimationClock` (host-supplied `now_ms`), integer permille easing | Preview supplies **logical ticks** to `AnimationClock` — the core never reads wall clocks |
| Input | 9D `input.rs`: `NormalizedInput`, `hit_test`, `dispatch_input -> UiRuntime::event_dispatch` | Synthetic preview events enter at `NormalizedInput`, never as raw handler calls |

The frozen stages are used, never edited. The preview **interpreter**
(W2) executes MIR produced by the existing lowering; it is a substitute for
`nexa-codegen-c` **after** the shared front end — not a second front end.

**Historical baseline.** `docs/architecture/PREVIEW_ARCHITECTURE.md` (Phase 01)
contributed the pipeline sketch, the fixture/mocked-I/O model (§6), the Web
viewer security controls (§5), the deterministic-SVG rules (§4), the
`SIMULATED PREVIEW` table (§7), and the static layout lints (§3). Those remain
directionally normative and are **refined** here: the fixture format is
STATE_MODEL §16's JSON `nexa.ui.state-fixture/v1` (the baseline's TOML example
predates 9B.0 and is superseded), the trust model is formalized (§3), and the
limits/inspector contracts (§5/§7) are new.

### 1.3 Non-goals

- No implementation in this milestone (no TUI evaluator, no SVG renderer, no
  CLI, no viewer, no Studio). W2–W7 deliver their own documents
  (`docs/tooling/TUI_PREVIEW.md`, `docs/ui/SVG_PREVIEW.md`,
  `docs/tooling/STUDIO.md`).
- **On-screen host rendering of `Scene`/`DisplayList`** (the Android/iOS/desktop
  surface renderers) is separate Phase 10 scope and is not preview (PHASE_09
  closure limitation list).
- Android device work, 9B.1g, Core debts, frozen-parser/sema/HIR changes, and
  unrelated open questions are out of scope (§8 records the questions this
  design must live with; it closes none of them).

---

## 2. Pipeline overview

```text
 .nx sources (+ nexa.toml)  +  state fixtures (nexa.ui.state-fixture/v1)  +  mock manifest
        │
        ▼
 ① shared front end (frozen): parse (Error nodes preserved) → sema → HIR → MIR
        │                    diagnostics (nexa-diag) flow out unchanged
        ▼
 ② mode-dependent execution (§3):
      static-analysis   : stop after ① (+ static UI lints over AST/semantics data)
      interpreted       : bounded MIR interpreter, deny-all capabilities (§5)
      mocked            : bounded MIR interpreter + fixture/mock capabilities (§5)
      native            : nexa-codegen-c → host cc → sandboxed subprocess (§5.3)
      production        : not a preview — the reference mode (§3.5)
        │
        ▼
 ③ committed ui::Node tree driven by the 9B state model
        │        preview drives schedule-compute/execute + logical ticks (§6)
        ▼
 ④ layout_committed → LayoutIr (9C, integer LU)
        ▼
 ⑤ build_scene → Scene → emit_display_list → DisplayList (9D)
        ├──► build_semantics → SemanticsIr (9E) ──► a11y panel / lints
        └──► consumer adapters (stage-⑤ renderers only):
              TUI grid (W2) · SVG (W3) · screenshot (W4) · Web viewer (W5) · Studio (W6)
        │
        ▼
 ⑥ every output carries the provenance envelope (§4) + errors/inspection (§6/§7)
```

Consumers are **adapters of stages ⑤–⑥**, never alternative pipelines: a TUI
cell grid is a projection of the same `DisplayList` an SVG renders. The MVP 4
gate's identity requirement ("fixture swap updates rendered state identically
in TUI/SVG/Web", ROADMAP Phase 10) is a direct consequence and is testable
through the determinism key (§6.3).

---

## 3. Preview modes and trust levels

### 3.1 Mode taxonomy

Five modes exist; they are a closed enum in the provenance schema. Every
preview output identifies exactly one.

| Mode | What runs | Native codegen | Real I/O | Trust level | Label |
|---|---|---|---|---|---|
| `static-analysis` | parse + sema (+ AST/semantics-derived lints) | no | none (nothing executes) | **Analysis-only** — no behavioral claim | `STATIC ANALYSIS` |
| `interpreted` | bounded MIR interpreter, deny-all capabilities | no | none — external calls are `UnsupportedInPreview` unless mocked | **Simulated** | `SIMULATED PREVIEW` |
| `mocked` | bounded MIR interpreter + explicit fixtures & mock providers | no | none — I/O is answered by declared mocks only (`MockNotConfigured` otherwise) | **Simulated (fixture/mock inputs listed)** | `SIMULATED PREVIEW` |
| `native` | compiled native binary (`nexa-codegen-c` + host cc) in a restricted harness | yes | real, capability-restricted (§5.3) | **Real execution, preview harness** | `NATIVE PREVIEW — real execution, not device verification` |
| `production` | the real runtime on the real host | yes | real | **Production** (not a preview) | none (preview labels must not appear) |

Rules (normative, ADR-0031):

1. **Every preview output carries the provenance envelope (§4.2)** naming its
   mode, and any output whose mode is `interpreted` or `mocked` renders the
   persistent **`SIMULATED PREVIEW`** badge and lists its fixture/mock inputs
   (STATE_MODEL §16: *"Every preview surface must label the result SIMULATED
   PREVIEW and list fixture/mock inputs; it must not imply that native events,
   OS lifecycle, scheduling latency, network I/O, error boundaries, or
   rendering are real."*).
2. A `static-analysis` output makes **no execution claim** — it is diagnostics,
   structure, and static lints only; it must not show a rendered state tree as
   if evaluated.
3. A `native` output is real execution of user code and is labelled as such;
   it is **not** device verification (no OS lifecycle, IME, GPU, or platform
   APIs are implied; the Phase 9 closure limitations apply to any Android
   claim).
4. `production` is in the taxonomy only as the reference: preview tooling must
   never emit production labels, and production artifacts never carry preview
   labels. A preview must never be presented as production behavior.
5. Simulated-metric tables (TUI monospace, JSON metric stubs) are permitted
   **only** in `interpreted`/`mocked` outputs and must appear in the
   `simulated_aspects` list; they MUST NOT feed the normative layout result or
   any parity claim (LAYOUT_ENGINE §8.4, `[Decided]`).

### 3.2 Simulated-vs-real aspects (the honesty table)

Extends the Phase 01 §7 table to the mode taxonomy. Every consumer renders
this distinction; the `simulated_aspects` field is the machine-readable form.

| Aspect | `static-analysis` | `interpreted` / `mocked` | `native` | production |
|---|---|---|---|---|
| Text shaping & font metrics | not rendered | bundled HarfBuzz pipeline (9E) — real shaping; simulated metric tables only if explicitly enabled and labelled | bundled pipeline | host-integrated pipeline |
| Input / IME / virtual keyboard | n/a | synthetic `NormalizedInput` events only | synthetic harness input | real soft keyboard, IME, clipboard |
| Scheduling latency & performance | n/a | logical ticks; **no timing claims whatsoever** | host-subprocess timing only; no device claim | real hardware timings |
| Platform APIs, permissions, network, filesystem | n/a | mocks only (`MockNotConfigured` on miss) | real OS calls within granted capabilities (§5.3) | real |
| Error boundaries / recovery | diagnostics only | preview error-visualization rules (§7) — not the runtime's | native behavior | native behavior |
| Accessibility | static lints (labels, touch targets) | Semantics IR + lints; **no screen-reader session** | no TalkBack claim | platform a11y |

### 3.3 Execution divergence (preview ahead of / behind native)

Until async codegen lands, native builds report **E0801** for async emission
while the interpreter may execute async handlers (UI_LANGUAGE §7.4 note:
*"the Phase 10 MIR interpreter may execute them in preview earlier"*). Any
construct the `interpreted`/`mocked` modes evaluate whose **native execution
is not currently available** must be listed in the provenance
`execution_divergences` field, and the badge must note "evaluated in preview
only". The reverse direction is forbidden: a preview must never *reject* a
construct the shared front end accepts without an explicit
`UnsupportedInPreview` diagnostic (§5.1).

### 3.4 Static analysis mode contents

`static-analysis` outputs consist only of: front-end diagnostics
(`nexa-diag`), the component/symbol structure (for outline views), and the
**static UI lints** carried forward from the Phase 01 baseline (preview
warnings `P01xx` series, run over AST + semantics + fixed-metric layout where
the user opts into a lint-only layout pass, labelled simulated per §3.1 rule
5): overflow/clip detection, touch targets `< 48×48 dp`, missing a11y labels on
interactive controls, text/background contrast heuristic, hardcoded LTR
assumptions under `dir = rtl` (LAYOUT_ENGINE §451 notes the 48 dp rule is a
**lint**, not a layout rule).

### 3.5 Relationship to production runtime behavior

Production behavior is defined by the runtime contracts (STATE_MODEL,
UI_LANGUAGE §7–§8, NAVIGATION_ANIMATION §6) and is **not simulated by any
preview mode**. The purpose of the taxonomy is that every preview artifact
states exactly which parts of that behavior it does and does not reproduce
(§3.2). "Viewer accurately labels simulated and native behavior" (Phase 10
acceptance) is satisfied by §4.2 + this section.

---

## 4. Shared preview contract (consumers W2–W6)

### 4.1 Supported subset declaration — `nexa.preview.subset/v1`

Each preview consumer/engine publishes a **versioned subset manifest**
consumed by tooling and tests:

```json
{
  "schema": "nexa.preview.subset/v1",
  "engine": "nexa-preview-tui",
  "engine_version": "0.1.0",
  "categories": {
    "expressions": ["literal", "binary", "call", "field", "index", "if", "block"],
    "functions": ["selected", "recursive-with-depth-limit"],
    "types": ["primitives", "struct", "enum", "string", "vec", "option", "result"],
    "components": ["component items", "props", "composition", "conditional", "list/keyed"],
    "state": ["get", "get_clone", "with", "set", "replace", "update", "derived-inline"],
    "events": ["on_click", "on_input", "on_submit"],
    "hooks": ["on_mount", "on_update", "on_unmount"],
    "async": ["ui::spawn (preview-executed; execution_divergence until async codegen)"],
    "elements": ["Column", "Row", "Stack", "Scroll", "Spacer", "Text", "Button", "TextField", "Image"],
    "nav": ["NavStack push/pop/replace"],
    "animation": ["opacity", "translate-x", "translate-y", "Linear", "EaseOutCubic"]
  },
  "unsupported_policy": "diagnostic-and-placeholder"
}
```

Rules:

- The subset is **⊆ what the shared front end accepts**; the preview adds no
  language semantics. A construct outside the subset produces an explicit
  `UnsupportedInPreview` preview diagnostic (code + span from `nexa-diag`) and
  its subtree renders as a labelled placeholder (§7) — never a silent
  approximation.
- W2's TUI engine must publish its manifest as part of its deliverable
  (Phase 10 acceptance criterion: *"TUI preview evaluates the declared
  supported subset"*). W3–W6 declare the same way; a consumer may be narrower
  than the engine subset but never broader.
- The category list above is the **v1 vocabulary** (grounded in UI_LANGUAGE
  §2–§8, LAYOUT_ENGINE §4.2 element kinds, NAVIGATION_ANIMATION §6.1 subset);
  consumers extend it additively with documented reasons.

### 4.2 Provenance envelope — `nexa.preview.provenance/v1`

Every preview artifact (TUI frame, SVG file, screenshot, viewer frame, Studio
panel, JSON snapshot) carries this envelope — as a rendered header/badge in
visual outputs and as machine-readable JSON (sidecar or metadata) for tooling:

```json
{
  "schema": "nexa.preview.provenance/v1",
  "mode": "mocked",
  "badge": "SIMULATED PREVIEW",
  "simulated_aspects": ["input", "scheduling", "platform-io", "error-boundaries"],
  "execution_divergences": ["async handlers executed in preview only (native E0801)"],
  "fixture_inputs": [{"file": "fixtures/counter.json", "digest": "sha256:…"}],
  "mock_inputs": [{"provider": "http", "entries": 2, "digest": "sha256:…"}],
  "limits_profile": {"steps": 10000000, "heap_bytes": 67108864, "frames": 1000, "events": 10000},
  "engine_versions": {"layout_model": 1, "scene": 1, "display_list": 1, "nav": 1,
                       "metrics_id": "nexa-latin-stub/v1", "subset": "nexa.preview.subset/v1"},
  "viewport": {"width": 360, "height": 640, "dir": "ltr"},
  "determinism_key": "sha256:…",
  "incomplete": false
}
```

- `mode`/`badge` per §3.1; `simulated_aspects` per §3.2; `metrics_id` is
  mandatory (LAYOUT_ENGINE §4.3: *"Required so any parity claim names its
  inputs"*).
- `incomplete: true` is set whenever evaluation stopped at a limit or error
  (§5.2/§7); a consumer must not present an incomplete result without this.
- The envelope is **additive-versioned** (v1 fields are stable; new fields are
  additive), mirroring the inspector envelope policy (STATE_MODEL §15).
- Where an artifact format embeds metadata (SVG comment/element, screenshot
  metadata chunks, JSON fields), the consumer contract specifies the
  mechanism; the exact per-format embedding for screenshot binaries is
  **OQ-PRV-01** (§8).

### 4.3 Fixtures and mocked I/O

**State fixtures** follow STATE_MODEL §16 verbatim: JSON document
`nexa.ui.state-fixture/v1`, keyed by fully qualified component type and state
member name, applied only in explicit preview mode, precedence over the
declared initializer for that preview instance, invalid/unknown values are
preview diagnostics (never silently coerced), unsupported/unserializable `T`
stays initializer-driven and is reported `NotFixtureable`. Fixtures are not
Nexa syntax and never rewrite source. (This supersedes the Phase 01 baseline's
TOML fixture example.)

**Mock providers** (the `nxr-dev` capability layer of the Phase 01 baseline §6):
`Clock`, `Random`, `Http`, `Fs`, and `Env`. Rules:

- Default capability set is **deny-all**: in `interpreted` mode every external
  call is `UnsupportedInPreview`; in `mocked` mode only manifest-declared
  mocks answer. An unmatched call returns the explicit `MockNotConfigured`
  error (rendered cleanly), it never falls through to real I/O.
- `Clock` mocks are **logical counters** (STATE_MODEL §12: *"Fixture
  clocks/sequences are logical counters, not timestamps from wall time"*);
  `Random` is seeded; `Http`/`Fs` are declarative response/read fixtures.
- `Env` access is only via fixtures; fixtures **reject non-mocked env vars**
  (SECURITY_MODEL T6) and `Secret<T>` values are always `[REDACTED]` in any
  preview output or inspector value.
- Every applied mock appears in the provenance `mock_inputs` list.

**OPEN (recorded, not resolved here):** OQ-UI-23 — fixture serialization rules
for arbitrary user-defined types and the exact per-instance selector for
repeating/keyed instances. The v1 contract promises only JSON-compatible
scalar/enum/record values. See §8.

### 4.4 Error visualization

- **Partial-build tolerance is preview-owned** (UI_LANGUAGE §806/§9.8):
  a component with errors renders with the failing element replaced by a
  dashed placeholder box labelled with its diagnostic code (`E0204`-style);
  siblings render normally. The real-build rule *"recovered trees refuse
  emission"* is unchanged — preview tolerance is not a language relaxation.
- All diagnostics keep `nexa-diag` codes and spans; error panels, TUI status
  lines, SVG overlays, and Studio problems views are alternate projections of
  the same diagnostic list (never re-worded or re-coded by a consumer).
- Layout/scene failures (`SceneError::InputMismatch`, `SceneError::UnknownKind`,
  `SceneDiagnostic`s, `TextShapeError` placeholders via
  `placeholder_label()`) surface as preview diagnostics with their engine
  codes — a preview never crashes the whole screen for one bad node
  (Phase 01 §4 rule, kept).
- Limit violations render per §5.2 and set `incomplete: true`.

### 4.5 State/component inspection surface

The inspection surface is **exactly** STATE_MODEL §15's
`nexa.ui.state-inspector/v1` envelope: read-only, versioned, deterministic
ordering (tree preorder / slot ordinal / stable-ID sort), session-scoped opaque
IDs, logical `sequence` counters, values **redacted by default** with opt-in
type-directed debug formatting. Preview sessions (TUI panels, Web viewer,
Studio) present this envelope; they cannot mutate state through it
(STATE_MODEL §15: *"Any future edit command requires explicit user approval
and an audit trail"* — see OQ-PRV-02 in §8).

**OPEN (recorded, not resolved here):** OQ-UI-22 — the query transport (CLI,
LSP request, Studio endpoint, or more than one) and the authorization
mechanism. This design commits only to: the wire shape above, read-only
semantics, redaction defaults, and session-local (in-process) embedding of the
envelope inside a preview session. No cross-process transport or authorization
scheme is chosen. See §8.

---

## 5. Sandboxing and resource limits (untrusted preview input)

ADR-0033. Threat basis: SECURITY_MODEL.md T6 (secrets in fixtures/outputs),
T7 (deserialization bombs), T8 (Web viewer XSS/CSRF), T11 (runtime
permissions), and principle 4 (*"Even internal compiler/server inputs … are
treated as untrusted byte streams"*). Project sources, fixtures, and mock data
are all **untrusted input**.

### 5.1 Interpreted/mocked sandbox — the bounded MIR interpreter

The interpreter **is** the sandbox for `interpreted`/`mocked` modes
(ADR-0033):

- No native codegen, no FFI, no direct OS calls, no filesystem, no network, no
  environment reads. The only outward surface is the mocked-provider layer
  (§4.3), itself deny-by-default.
- All inputs (source, fixtures, mocks) pass typed, bounded decoding first
  (T7 rules apply to fixture/mock JSON/TOML: max nesting depth 64, max string
  and array sizes, strict UTF-8, duplicate-key rejection, exact integer range
  checks — zero polymorphic deserialization).
- The trusted computing base for these modes = the shared front end (frozen
  stages), the interpreter, the 9B–9F engine crates, and the mock layer.
  Hostile *native* code cannot exist in these modes by construction.
- Out-of-process execution of the interpreter is a recommended hardening for
  untrusted projects (crash/limit isolation), but in-process bounds are the
  normative contract; W2 may ship in-process first.

### 5.2 Deterministic resource limits

Limits are **logical, deterministic, and enforced identically in CI and
locally** — never wall-clock timers (a wall-clock timeout is not part of the
normative contract because it breaks reproducibility; OS-level timeouts may
exist as a backstop but MUST NOT affect the produced output or its labels).

| Budget | Initial default | Limit diagnostic category |
|---|---|---|
| MIR interpreter steps | 10,000,000 per preview run | `steps` |
| Heap (interpreter allocations) | 64 MiB | `heap` |
| Render frames (schedule-compute/execute cycles) | 1,000 | `frames` |
| Event dispatches | 10,000 | `events` |
| Mock calls | 10,000 | `mock-calls` |
| Expression/recursion depth | 64 (aligns T7 nesting) | `depth` |
| Single string / collection elements | 1 MiB / 100,000 | `value-size` |
| Total output bytes (snapshot/SVG) | 64 MiB | `output` |

- Defaults are **initial values** (this document may adjust them via
  revision); a project/CLI may tighten or raise them, but the active profile
  is recorded in the provenance `limits_profile` and folded into the
  determinism key — raising a limit changes output identity (e.g. a tree that
  previously stopped at `frames` may now complete).
- On limit hit: evaluation stops, the output so far is labelled
  `incomplete: true` with `limit: {category, budget, consumed}` in the
  envelope, the affected region renders a distinct **limit placeholder** (§7),
  and the run exits with the preview-failure exit code (CLI contract: `1`
  source/preview failure; `2` usage/I-O; `101` internal panic — CLI.md
  conventions).
- Infinite-loop tests assert the deterministic limit diagnostic
  (STATE_MODEL §12 pattern: *"infinite-loop tests assert the deterministic
  loop-guard diagnostic"*).

### 5.3 Native preview mode boundary

`native` mode compiles and runs the user's real code (W4's
`nexa preview --mode native` class of flows) and is therefore **not sandboxed
against hostile code** — this is an explicit, recorded non-claim
(ADR-0033). Its contract:

- Runs as a **subprocess** with reduced capabilities: no secrets in the
  environment, working directory scoped to the project, network/permission
  flags per the `nxr-dev` `--permission` capability model (SECURITY_MODEL
  T11 — exact defaults are **OQ-PRV-04**, §8).
- The harness supplies synthetic input and captures stdout/artifacts; the
  provenance label is `NATIVE PREVIEW — real execution, not device
  verification`.
- Preview tooling must never auto-select `native` for untrusted input; the
  user opts in explicitly (trust level is part of the command surface).

### 5.4 Web viewer (W5) boundary

Carried forward from the Phase 01 baseline §5 and SECURITY_MODEL T8:
strictly `127.0.0.1` binding, CSPRNG per-session bearer/query token printed by
the CLI, strict Content-Security-Policy (`default-src 'self'; script-src
'self'; object-src 'none'`), all user/fixture text XML/HTML-escaped, no
`<script>`/on\* attribute content from project data, and preview frames served
as data (SVG/JSON) that the viewer renders — never executable project content.
Viewer security tests are W7 output.

---

## 6. Determinism and reproducibility

### 6.1 Requirement

**Identical inputs produce byte-identical preview outputs.** Inputs = (source
bytes, fixtures, mocks, mode, limits profile, engine versions, `metrics_id`,
viewport, `dir`, theme, font scale, logical tick sequence). This underpins
golden tests (W7), the MVP 4 gate's fixture-swap identity, and agent/CI trust
in previews.

### 6.2 Anchors (all already normative in the shared contracts)

- Integer `LU` geometry and integer-only layout arithmetic (LAYOUT_ENGINE
  §5.3, NFR-LAY-02); integer permille animation with host-supplied
  `AnimationClock` ticks — the preview passes logical ticks, never wall time
  (NAVIGATION_ANIMATION §6.2: *"The core never reads `std::time::Instant::now()`"*).
- Logical `sequence` counters for state events (STATE_MODEL §15); fixture
  clocks are logical counters (§12).
- Canonical serialization: the engine `to_json()` goldens (`ShapedText`,
  `Scene`, `DisplayList`, `SemanticsIr`) are the snapshot vocabulary;
  `SOURCE_DATE_EPOCH` defaults to `0` (BUILD_SYSTEM.md) for any generated
  artifact; SVG output uses sorted attributes, fixed float precision, zero
  timestamps (Phase 01 §4), and full XML escaping.
- Deterministic ordering everywhere: inspector (§4.5), display-list command
  order (RENDERING_ARCHITECTURE §6.2: renderers must not reorder/merge/skip),
  fixture/mock manifest ordering (sorted keys).

### 6.3 Determinism key

`determinism_key = sha256(canonical-json(all §6.1 inputs))` is included in the
provenance envelope (§4.2). Two outputs with equal keys MUST be byte-identical
within one engine version; the key makes the fixture-swap acceptance test
("fixture swap updates rendered state identically in TUI/SVG/Web")
automatable: change the fixture → key changes → all consumers' outputs change
together.

---

## 7. Consumer adapter requirements (W2–W6)

Stage-⑤ renderers and stage-⑥ projections may change **presentation only**.
They may not change geometry, semantics, diagnostics, command order, or
labels.

| Consumer | Must | Must not |
|---|---|---|
| **TUI (W2)** | Quantize the `DisplayList` to a character grid (fixed ratios, e.g. 80×24); render focus indicators (`▶`), truncation (`…`), ASCII degradation under `NO_COLOR`/dumb terminals; drive input as `NormalizedInput` via `dispatch_input`; re-render through schedule-compute/execute | Invent its own evaluator semantics; skip the provenance header; claim device fidelity |
| **SVG (W3)** | Emit from the same `Scene`/`DisplayList` (pipeline `Nexa UI → UI AST → Layout IR → Vector Scene Graph → SVG`); deterministic XML (§6.2); render layout visualization overlays and error placeholders | Re-shape/re-wrap text; approximate geometry differently from 9C; drop the provenance comment/badge |
| **Screenshot CLI (W4)** | Validate dimensions and output paths; deterministic raster/vector output for the supported subset; attach provenance (mechanism: OQ-PRV-01); use the illustrative command shapes `nexa preview ui <target> [--format svg]`, `nexa screenshot <target> --size 390x844` pending final CLI naming | **Claim pixel-perfect native screenshots from a vector approximation** (Phase 10 spec rule); accept unbounded sizes/paths |
| **Web viewer (W5)** | Show SVG canvas, component tree, layout hierarchy, state/properties (inspector envelope), viewport dims, errors/warnings, fixture list, supported-animation info; §5.4 security controls; label every pane by mode | Execute project content in the page; expose real I/O; mutate state (OQ-PRV-02) |
| **Studio (W6)** | Use LSP/structured APIs (not compiler internals); embed TUI/SVG panels and inspector envelope; surface diagnostics, build status, logs | Re-implement parsing/analysis; bypass provenance labels in embedded previews |

Error-visualization (§4.4) and inspection (§4.5) are common requirements for
all five.

---

## 8. OPEN design questions (recorded, not resolved here)

Verbatim questions preserved OPEN per the W1 mandate; this design commits to
the constraints listed, nothing more.

| ID | Exact question | This design's constraints | Owner/when |
|---|---|---|---|
| **OQ-UI-22** | *"Which transport exposes the logical state inspector, and how is user authorization represented?"* (STATE_MODEL §15/§19) | Wire shape `nexa.ui.state-inspector/v1` fixed; read-only; values redacted by default; session-local embedding allowed; **no transport or authorization scheme chosen** (CLI / LSP / Studio endpoint / more than one). | Phase 10 Studio/agent security design |
| **OQ-UI-23** | *"How are arbitrary state types encoded in fixtures and how are repeated/keyed instances targeted?"* (STATE_MODEL §16/§19) | v1 fixture codec covers JSON-compatible scalar/enum/record only; anything else stays initializer-driven and reports `NotFixtureable`; no per-instance selector is defined beyond the documented v1 keying. | Phase 10 preview codec design |
| **OQ-UI-21** | *"What is the exact `ui::run` type, blocking/handle behavior, root multiplicity, and shutdown contract?"* (STATE_MODEL §13.2/§19) | Preview uses schedule-compute/execute directly and never calls `ui::run` (the 9B.4 provisional note); the provisional `UiRuntime::run` shape is not adopted or altered by preview. | 9G/Phase 10 host contract |
| **OQ-UI-16** | erased-closure representation for `Handler<E>`/hooks (UI_LANGUAGE §19) | The interpreter's internal closure representation is an implementation detail of W2 and resolves nothing for the native ABI; codegen ABI stays open. | 9A/codegen spike |
| **OQ-PRV-01** *(new)* | How does each binary screenshot format embed the `nexa.preview.provenance/v1` envelope (PNG/`tEXt` metadata chunk, SVG-as-screenshot, JSON sidecar, or more than one), and which raster representation is normative for `nexa screenshot`? | Provenance must be attached to every artifact (§4.2); SVG comment/element embedding is settled for SVG outputs; binary embedding is not. | W4 design |
| **OQ-PRV-02** *(new)* | May preview surfaces offer **state-mutation triggers** (beyond fixture re-application), and under what approval and audit rules? | Inspector is read-only (STATE_MODEL §15); fixture re-apply is not mutation; any future edit command requires explicit user approval + audit trail. The Phase 01 baseline's "live state store viewer & edit triggers" (§5) is therefore **unapproved** until this question closes. | Phase 10 Studio/agent design (with OQ-UI-22) |
| **OQ-PRV-03** *(new)* | What are the exact **hot-reload** semantics for preview (state preservation across edits, invalidation rules, and relation to the determinism key)? | UI_LANGUAGE §1 scope lists hot reload as Phase 10; no normative semantics exist. W2's `r` reload may restart evaluation from fixtures until this closes (documented as full re-evaluation). | W2/W7 design |
| **OQ-PRV-04** *(new)* | What are the default capability grants (`--permission` surface) for `native`-mode preview harnesses (network, filesystem scopes, env allowlist)? | SECURITY_MODEL T11 plans capability flags for `nxr-dev`; defaults are unspecified. No implicit grants: until decided, `native` preview runs with empty network and project-scoped filesystem. | W4/runtime permissions design |

Unchanged and untouched: OQ-UI-19/20 (derived syntax, async state),
OQ-RND-04/05/10 (native leaf set, `TextField` value, asset policy),
OQ-A11Y-05 (TalkBack), OQ-LAY-06/07/08/11/12 (scroll, wrapping/BiDi,
intrinsics, error policy), OQ-TXT-01/03. OQ-LAY-15 is resolved (9C owns the
canonical Layout IR; preview JSON adapters preserve integer `LU` losslessly
per LAYOUT_ENGINE §4.3).

---

## 9. Acceptance mapping (Phase 10 criteria → this design)

| Phase 10 acceptance criterion | Provided by |
|---|---|
| TUI preview evaluates the declared supported subset | §4.1 subset manifest + §7 TUI row |
| SVG preview is generated from the shared UI representation | §1.2 pipeline + §7 SVG row |
| Screenshot output is deterministic for the supported subset | §6 (determinism key) + §7 W4 row |
| Viewer accurately labels simulated and native behavior | §3 taxonomy + §4.2 envelope |
| Studio uses real compiler/build APIs | §7 W6 row (LSP/structured APIs) |
| Preview failures are visible and diagnosable | §4.4 + §5.2 limit placeholders |

MVP 4 gate (golden TUI & SVG snapshots headless in CI; fixture swap updates
rendered state identically in TUI/SVG/Web) is enabled by §6 with W7's tests.

## Transition projection annotation (ADR-0052, 2026-12-26)

Previews rendering composed transition frames: the SVG preview projects v2
`PushTransform`/`PushOpacity` as nested `<g>` elements with visible
`transition:` XML-comment markers; the TUI preview appends one labelled
`[transition: …]` footer line when the caller opts in
(`render_frame_annotated`). Neither previews animation timing, easing
playback, or motion; both remain static snapshots and carry no timing or
interpolation claim. The web viewer/perf tooling still consume v1 lists only;
v2 lists handed to v1-only consumers fail closed.
