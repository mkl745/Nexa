# PHASE 10 — 10A-design: Preview Architecture & Trust Model (Design Report)

- **Phase:** 10 · **Task:** 10A-design (Workstream 1: Preview architecture)
- **Branch:** `arena/54a23819-nexa` (base `7b9faed` on `main`; Phase 09 closure
  head `64503c0`)
- **Date:** 2026-12-20 (session 2026-12-19/20)
- **Status (Contract §15 vocabulary):** **`PASSED`**

Verdict vocabulary: PASSED / PASSED_WITH_DOCUMENTED_LIMITATIONS / INCOMPLETE /
BLOCKED. Design-only task: no implementation was produced or claimed.

---

## 1. Task and scope

Design the preview architecture before any Phase 10 implementation (Phase 10
Workstream 1): preview modes and trust levels with mandatory labelling; reuse
of the same language/compiler/layout/UI contracts (no parallel parser or
independent UI semantics); sandboxing/resource limits for untrusted preview
input with explicit simulated-vs-real labelling; the shared contract for TUI
(W2), SVG (W3), screenshot CLI (W4), Web viewer (W5), and Studio (W6)
(supported subset, fixtures model, execution limits, error visualization,
state/component inspection — with OQ-UI-22/23 recorded OPEN); determinism and
reproducibility requirements; unresolved semantics recorded as OPEN with exact
questions; significant decisions in ADRs.

**Out of scope, confirmed untouched:** Phase 10 W2–W7 implementation (no TUI
evaluator, no SVG renderer, no CLI, no viewer, no Studio code), on-screen
host rendering of `Scene`/`DisplayList`, Android device work, 9B.1g, Core
debts, frozen parser/sema/HIR, and unrelated OPEN OQs (none closed; see §6).

## 2. Baseline (pre-check)

Toolchain provisioned per the task script (Rust 1.97.0 from PyPI wheels,
`CARGO_HOME=/tmp/cargo-home`; already present from the closure session, no
re-provision needed). Pre-check gate:

| Reading | Expected | Found | Verdict |
|---|---|---|---|
| Non-doc aggregate (`cargo test --workspace --offline --no-fail-fast`) | **913 passed / 0 failed across 78 `test result` targets** (PHASE_09_CLOSURE_UPDATE_REPORT.md final count) | **913 passed / 0 failed across 78** | **EXACT MATCH → GO** |
| Doctest targets | 29 rustdoc-limited (environment-limited, accepted) | 29 | match |

No mismatch; nothing frozen was edited; the working tree was clean at `64503c0`
before this task's deliverables.

## 3. Inputs read (read-first compliance)

- `reports/PHASE_09_REPORT.md` (closure limitations, §20 handoff) and
  `reports/PHASE_09_CLOSURE_UPDATE_REPORT.md`.
- **Phase 10 spec + Workstreams 1–7:** `docs/NEXA_MASTER_PROMPTS.md`
  (PHASE 10 section, W1–W7, Required outputs, acceptance criteria) +
  `docs/specification/ROADMAP.md` Phase 10 row + MVP 4 gate.
- `docs/ui/`: `UI_LANGUAGE.md` (§1 scope, §7 events, §9 compilation to the
  shared semantic model incl. §9.8 preview/error-tolerance), `STATE_MODEL.md`
  (§11 render counts, §12 deterministic testing, §13 `ui::run`/`ui::spawn`,
  §15 inspector API, §16 preview fixtures, §19 OQs), `LAYOUT_ENGINE.md`
  (§3 inputs, §4 output model, §5 LU arithmetic, §8.3–8.5 metrics),
  `RENDERING_ARCHITECTURE.md` (§3.1 seven stages, §6.2 command set),
  `ACCESSIBILITY.md` (SemanticsIr / OQ-A11Y-05 non-claims),
  `NAVIGATION_ANIMATION.md` (§6 deterministic timing), and
  `IOS_AND_OTHER_PLATFORMS.md`. **Note:** `docs/ui/ANDROID.md` does not exist
  in the tree (the Phase 10 spec's input list names it); Android material
  lives in ADR-0014 + `runtime/nexa-ui-android` — recorded, not created (out
  of scope).
- `docs/architecture/` (`MASTER_ARCHITECTURE.md`, `PREVIEW_ARCHITECTURE.md`
  Phase 01 baseline in full) and `docs/decisions/` (ADR-0008, ADR-0022–0030;
  index).
- `docs/specification/SECURITY_MODEL.md` (full: principles, trust boundaries,
  T1–T12, §4 crypto/token policy).
- `reports/PHASE_09_9C/9D/9E/9F_IMPL_REPORT.md` (contract tables: `TextMetrics`
  + `nexa-latin-stub/v1`, `layout_committed`, `LayoutIr` model_version 1,
  `Scene`/`SCENE_VERSION`, `DisplayList`/`LIST_VERSION` + command set,
  `build_semantics`/`SemanticsIr`, `NavStack`/`NAV_VERSION`,
  `AnimationClock`, `hit_test`/`dispatch_input`).
- `docs/tooling/` existing: `CLI.md`, `BUILD_SYSTEM.md`, `CACHE_DESIGN.md`,
  `PROJECT_MANIFEST.md`, `SANDBOX_RUST_SETUP.md`.

## 4. Deliverables

1. **`docs/tooling/PREVIEW_ARCHITECTURE.md`** (normative design): §1 scope +
   normative basis (the one-pipeline contract table) + non-goals; §2 pipeline
   overview (consumers are stage-⑤ adapters); §3 five-mode trust taxonomy +
   simulated-vs-real honesty table + execution-divergence rule + static-lints
   content; §4 shared contract (`nexa.preview.subset/v1`,
   `nexa.preview.provenance/v1`, fixtures/mocks, error visualization,
   inspector surface); §5 sandbox + deterministic resource-limit table +
   native-mode non-boundary + Web viewer controls; §6 determinism +
   determinism key; §7 consumer adapter requirements (W2–W6 rows incl. the
   W4 "never claim pixel-perfect native screenshots" rule); §8 OPEN questions
   with exact questions; §9 acceptance mapping.
2. **ADR-0031** (preview trust model & mandatory mode labelling),
   **ADR-0032** (shared preview contract — one pipeline, declared subset,
   deterministic envelope), **ADR-0033** (sandbox boundary & deterministic
   resource limits) — the three significant decisions named in the task.
   Registered in `docs/decisions/README.md`.
3. **This report** (status, baseline, decisions, OPEN questions, handoff).

Also (supporting, minimal): `docs/architecture/PREVIEW_ARCHITECTURE.md` gains
a superseded-in-part status pointer to the new normative document (all
existing §-citations to the baseline remain valid).

## 5. Decision ledger

| # | Decision | Where |
|---|---|---|
| D-1 | Five-mode closed trust taxonomy (`static-analysis` / `interpreted` / `mocked` / `native` / `production`) with fixed trust levels and badge rules | ADR-0031; doc §3 |
| D-2 | Mandatory `nexa.preview.provenance/v1` envelope on every preview artifact (mode, badges, `simulated_aspects`, `execution_divergences`, fixture/mock digests, limits profile, engine versions incl. `metrics_id`, `determinism_key`, `incomplete`) | ADR-0031; doc §4.2 |
| D-3 | One pipeline: shared frozen front end → HIR → MIR; interpreted/mocked tiers are a **bounded MIR interpreter** standing in for `nexa-codegen-c` (UI_LANGUAGE §9.8); preview drives schedule-compute/execute, never `ui::run` (STATE_MODEL §13.2) | ADR-0032; doc §1.2/§2 |
| D-4 | Declared subset manifest `nexa.preview.subset/v1`; subset ⊆ front-end-accepted programs; `UnsupportedInPreview` diagnostic + labelled placeholder outside it (never silent approximation) | ADR-0032; doc §4.1 |
| D-5 | Fixtures = STATE_MODEL §16 `nexa.ui.state-fixture/v1` JSON (Phase 01 TOML example superseded); mocks deny-by-default with `MockNotConfigured`; fixture clocks are logical counters; `Secret` redaction; non-mocked env rejected (T6) | ADR-0032; doc §4.3 |
| D-6 | Consumers are adapters: may change presentation only — never geometry, semantics, diagnostics, command order, or labels (RENDERING_ARCHITECTURE §6.2) | ADR-0032; doc §7 |
| D-7 | Determinism contract: identical inputs ⇒ byte-identical outputs; `determinism_key` makes the MVP 4 fixture-swap identity gate automatable; anchors = integer LU, integer permille + logical ticks, logical sequences, canonical `to_json`, `SOURCE_DATE_EPOCH=0`, sorted attributes | ADR-0032; doc §6 |
| D-8 | Sandbox = the bounded interpreter (no codegen/FFI/OS access; T7-bounded decoding of all untrusted inputs; TCB named); deterministic logical budgets (steps/heap/frames/events/mock-calls/depth/size) with `PreviewLimitExceeded` → `incomplete: true` + limit placeholder; wall-clock never affects output | ADR-0033; doc §5.1–5.2 |
| D-9 | `native` mode = opt-in real execution, subprocess, reduced capabilities, **explicitly not a sandbox against hostile code**; label `NATIVE PREVIEW — real execution, not device verification` | ADR-0033; doc §5.3 |
| D-10 | Inspection surface = exactly STATE_MODEL §15 `nexa.ui.state-inspector/v1` (read-only, redacted by default); error visualization = `nexa-diag` projections + preview-owned partial-build placeholder tolerance (real builds unchanged) | ADR-0032; doc §4.4–4.5 |
| D-11 | Execution divergences (e.g. async interpretable before async codegen) are declared in the envelope, never silent | ADR-0031; doc §3.3 |

## 6. OPEN questions (recorded; none resolved)

Preserved OPEN verbatim (task mandate): **OQ-UI-22** (inspector transport +
authorization — design commits only to the wire shape, read-only, redaction,
session-local embedding), **OQ-UI-23** (fixture encoding for arbitrary types +
per-instance selector — v1 limited to JSON-compatible scalar/enum/record),
**OQ-UI-21** (`ui::run` contract — preview side-steps it), **OQ-UI-16**
(erased closures — interpreter-internal representation resolves nothing for
the native ABI). Unrelated OQs untouched (OQ-UI-19/20, OQ-RND-04/05/10,
OQ-A11Y-05, OQ-LAY-06/07/08/11/12, OQ-TXT-01/03; OQ-LAY-15 is already
resolved — 9C owns the canonical LayoutIr).

New OPEN questions surfaced by this design (exact questions in doc §8):
**OQ-PRV-01** (per-format screenshot provenance embedding + normative raster
representation), **OQ-PRV-02** (preview state-mutation triggers vs the
read-only inspector — the Phase 01 baseline's "edit triggers" are unapproved
until closed), **OQ-PRV-03** (hot-reload semantics; W2 `r` reload = full
re-evaluation meanwhile), **OQ-PRV-04** (default capability grants for
`native` preview harnesses).

## 7. Relationship to the Phase 01 baseline

`docs/architecture/PREVIEW_ARCHITECTURE.md` (2026-12-16) is
**superseded-in-part** and marked so. Kept from it: pipeline sketch, Web
viewer security controls (§5 = doc §5.4), deterministic SVG rules (§4 = doc
§6.2), the SIMULATED/real honesty table (§7 = doc §3.2, extended to five
modes), static layout lints (§3 = doc §3.4). Changed: fixture format (TOML →
STATE_MODEL §16 JSON), informal trust prose → closed taxonomy + envelope
(ADR-0031), "bounded MIR interpreter" assertion → normative execution tier
with named TCB and budgets (ADR-0033), no subset/determinism contracts →
`nexa.preview.subset/v1` + `determinism_key` (ADR-0032). Existing §-citations
to the baseline (e.g. LAYOUT_ENGINE §4.3) remain valid.

## 8. Handoff

**Is TUI preview (W2) unblocked? Yes.** W2 can start design/implementation
immediately against this contract: the execution tier (bounded MIR
interpreter) is fixed (D-3), the subset-manifest obligation is fixed (D-4,
and is W2's acceptance criterion), fixtures/mocks/limits/errors/inspection all
have normative shapes (D-5, D-8, D-10), and the deliverable set is known
(`docs/tooling/TUI_PREVIEW.md` + engine + `nexa.preview.subset/v1` manifest +
W7 tests). Nothing about W2 is blocked on OQ-UI-22 or OQ-UI-23:

- **Blocked on OQ-UI-22** (transport/authorization): only the *cross-process*
  inspector delivery (CLI query, LSP request, Studio endpoint) and Studio's
  authorization model. Session-local inspection inside TUI/Web/Studio preview
  panes is fully specified now.
- **Blocked on OQ-UI-23** (fixture encoding/selector): only fixture support
  for arbitrary user-defined state types and precise per-instance targeting of
  repeated/keyed instances. The v1 fixture scope (JSON-compatible
  scalar/enum/record) is usable immediately; everything else is
  initializer-driven with `NotFixtureable` reporting.
- **Blocked on OQ-PRV-02** (new): any preview state-mutation UI; fixture
  re-application is unaffected.
- **Blocked on OQ-PRV-03** (new): hot-reload semantics; W2 ships full
  re-evaluation reload first.

W3/W5/W6 proceed as adapters (doc §7); W4's binary provenance embedding waits
on OQ-PRV-01 (SVG path is settled); W7 can draft golden/limit/security tests
against the envelopes immediately.

## 9. Honesty statements

- **Design-only:** no preview engine, evaluator, renderer, CLI, viewer, or
  Studio code exists; every "must" in the deliverables is a contract for
  future work, not a description of shipped behavior. No Phase 10
  implementation was started (STOP honored).
- The trust taxonomy's `native` mode explicitly does **not** claim safety
  against hostile code (D-9), and no preview mode claims device verification,
  pixel-perfect native screenshots, or production equivalence (doc §3).
- All numbers in the limits table are **initial defaults of this design**,
  adjustable only through documented revision (they fold into output identity
  via `determinism_key`).
- No frozen stage, 9B.1g, or Core debt was touched; no unrelated OQ was
  resolved or weakened.

## 10. Commits

| Commit | Contents |
|---|---|
| (1) | `docs/tooling/PREVIEW_ARCHITECTURE.md` (normative design) + supersession pointer in `docs/architecture/PREVIEW_ARCHITECTURE.md` |
| (2) | ADR-0031/0032/0033 + `docs/decisions/README.md` register rows |
| (3) | this report |

## 11. Sign-off

**`PASSED`** — all W1 deliverables produced; baseline matched exactly
(913/0/0 across 78 `test result` targets; 29 rustdoc-limited doctest targets
remain environment-limited as accepted); significant decisions recorded as
ADR-0031/0032/0033; every unresolved semantic recorded OPEN with its exact
question (4 preserved + 4 new); W2–W7 handoff stated (§8). Nothing is
BLOCKED for the next workstream.

**Stop here as instructed.**
