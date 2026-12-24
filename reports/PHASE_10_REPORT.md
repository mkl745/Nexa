# Nexa Phase 10 Report — Preview Systems and Nexa Studio

Audit-and-handoff closure report for Phase 10 (sub-milestones 10A–10F),
produced per Master Prompt Part V (exact 21-section format) with the
mandatory honesty checks of the closure mandate. Audit only: no features
were implemented and no debt was fixed while producing this report.

## 1. Executive Summary

Phase 10 delivered the preview stack and the first staged Nexa Studio on
top of the frozen Phase 8/9 front end and UI stack: a normative preview
architecture with a closed trust taxonomy (10A + ADR-0031/0032/0033), a
bounded MIR-interpreter TUI preview with fixtures/mocks/inspector (10B),
a deterministic SVG pipeline + screenshot CLI (10C/10D), a hardened
local web viewer (10E), and the web-based Studio shell with
Workstream-6 panels (10F). The final non-doc aggregate is **1020/0/0
across 79 `test result: ok` lines + 30 rustdoc-limited doctest targets**,
re-verified in this audit session against a clean re-provisioned
toolchain; frozen parser/sema/HIR are byte-untouched across the whole
phase (verified by `git log`/`git diff` over the phase range). All six
Phase 10 acceptance criteria are met with recorded evidence. The
verdict is limited by explicitly documented, bounded, assigned
limitations: the 10B keyed-list E0913 freeze gap, viewer-font SVG
approximation, PNG infeasibility, read-only inspector scope (OPEN OQs),
Phase-11 deferrals (LSP editor / NACR / agent API), and the inherited
Phase 8/9 Core debts. Critically, Phase 10 does **not** deliver the
on-screen native host pixel renderer (deferred from 9G-verify): the
preview stack is vector/TUI/text and must not be read as a real
pixel-rendered graphical UI.

## 2. Phase Status

**`PASSED_WITH_DOCUMENTED_LIMITATIONS`**

Contract §15 basis: all mandatory acceptance criteria are met (§4, with
evidence); remaining limitations are non-blocking, explicit, bounded,
and assigned (§15/§17). Not `PASSED` because documented limitations and
OPEN questions remain (the phase's own mandates required them to stay
OPEN). Not `INCOMPLETE`/`BLOCKED`: no required deliverable is missing
and no unresolved blocker prevents the phase's stated scope.

### Sub-milestone matrix

| Milestone | Status | Final aggregate | Commits | Report |
|---|---|---|---|---|
| 10A Preview architecture (W1) | PASSED (design-only by mandate) | n/a (docs+ADRs) | `da70327`, `34f02b8`, `6207d1f` | `reports/PHASE_10_10A_DESIGN_REPORT.md` |
| 10B TUI preview engine (W2) | PASSED_WITH_DOCUMENTED_LIMITATIONS | 913 → **972**/0/0 @79 + 30 | `7f927e4`, `dcf2597`, `750b650`, `234ec3e`, `fa7ed5e`, `40f1b69`, `66508ce`, `93a3401`, `f8fd3e6` | `reports/PHASE_10_10B_REPORT.md` |
| 10C SVG preview pipeline (W3) | PASSED_WITH_DOCUMENTED_LIMITATIONS | 972 → **988**/0/0 @79 + 30 | `a63cfec`, `c32e358`, `9da417f` | `reports/PHASE_10_10C_REPORT.md` |
| 10D Screenshot command (W4) | PASSED_WITH_DOCUMENTED_LIMITATIONS | 988 → **994**/0/0 @79 + 30 | `8030649`, `8228ed6` | `reports/PHASE_10_10D_REPORT.md` |
| 10E Web viewer (W5) | PASSED_WITH_DOCUMENTED_LIMITATIONS | 994 → **1008**/0/0 @79 + 30 | `8ec5f57`, `bb8051a`, `0b9e7ad`, `634de35`, `9abd713` | `reports/PHASE_10_10E_REPORT.md` |
| 10F Nexa Studio (W6) | PASSED_WITH_DOCUMENTED_LIMITATIONS | 1008 → **1020**/0/0 @79 + 30 | `68e77f6`, `3dffd28`, `1bb8b2e`, `8b5c8bc` | `reports/PHASE_10_10F_REPORT.md` |

(W7 preview tests are distributed across 10B–10F as each surface landed:
golden SVG, layout, TUI evaluation, fixture, invalid-preview,
resource-limit, viewer-security and determinism tests are all in the
final aggregate; cross-version compatibility is covered by the two
toolchain CI gates — see §10/§18.)

## 3. Repository Baseline

- Starting commit: `64503c0` ("docs(reports): closure finalization —
  Phase 10 unblocked confirmed, CI ledger, verdict PASSED" — the last
  pre-Phase-10 commit; first Phase 10 commit `da70327`).
- Branch: `arena/54a23819-nexa` (PR #45, `pr_open`).
- Initial working tree status: clean at the phase boundary. (This audit
  session began after an environment reset left the checkout at the
  branch base `7b9faed` with dirty files; recovered per the standard
  recipe — `git fetch` + `git reset --mixed origin/arena/54a23819-nexa`,
  never `--hard` — to `8b5c8bc` with a clean tree. No user changes were
  lost; all phase commits are on the remote.)
- Environment: Arena sandbox, x86_64 Linux; network limited to
  PyPI/GitHub hosts; `gh` CLI authenticated (runs observed, not just
  committed).
- Toolchain versions: `rustc 1.97.0 (2d8144b78 2026-07-07)` and
  `cargo 1.97.0 (c980f4866 2026-04-02)` per the mandated PyPI-wheel
  provision recipe (`arena-rust-toolchain[all]==1.97.0`, no rustup);
  `rustdoc` is absent from the wheel set locally, so the 30
  `Doc-tests …` targets are rustdoc-limited locally and run in CI
  (accepted, recorded since 10B). CI additionally runs a 1.100.1
  toolchain (OQ-1 provisioning gate).

## 4. Objectives and Acceptance Criteria

Acceptance criteria table (Master Prompt "Phase 10 acceptance
criteria"), each verified against the repository state in this audit:

| # | Requirement | Result | Evidence | Status |
|---|---|---|---|---|
| 1 | TUI preview evaluates the declared supported subset | The `nexa-preview` engine evaluates the `nexa.preview.subset/v1` manifest (TUI_V1) over the bounded MIR interpreter; out-of-subset constructs produce `UnsupportedInPreview` diagnostics + labelled placeholders, never silent approximation | `tools/nexa-preview/src/{subset,interp,engine,tui}.rs`; `tests/interp_core.rs` (14) + `tests/engine_session.rs` (12); `docs/tooling/TUI_PREVIEW.md`; 10B report; final aggregate 1020/0/0 | MET |
| 2 | SVG preview is generated from the shared UI representation | `Nexa UI → committed layout (9C LayoutIr, `layout_committed`) → DisplayList → SVG`; the same committed scene drives TUI and SVG (no parallel UI semantics) | `tools/nexa-preview/src/svg.rs`; golden `0d937f2588dab037001c5663b3a4b14a1633d4c63775801b4fa696ce7621e466`; `docs/ui/SVG_PREVIEW.md` §2; 10C report | MET |
| 3 | Screenshot output is deterministic for the supported subset | `nexa screenshot` writes byte-stable SVG; identical runs produce identical bytes with a pinned golden sha256; dimensions/paths validated | `compiler/nexa/tests/cli_tests.rs` (screenshot golden `e628b2b0ec622877ea65f52ed2f32d7f687de4367eaf42e1032340e35a34ea22` + byte-identity tests); `docs/ui/SVG_PREVIEW.md` §8; 10D report | MET |
| 4 | Viewer accurately labels simulated and native behavior | The ADR-0031 five-mode taxonomy is carried in every artifact's provenance envelope and rendered as pane labels (`STATIC ANALYSIS`, `SIMULATED PREVIEW`, `NATIVE PREVIEW — real execution, not device verification`, `PRODUCTION`); tests enforce labels ≥9 (viewer) / ≥12 (Studio) and the static-session rule (a static session never claims `SIMULATED PREVIEW`) | `tools/nexa-preview/src/provenance.rs` (`Mode::badge`/`as_str`); `web.rs`/`studio.rs` tests incl. `provenance_and_mode_labels_are_surfaced`, `cli_studio_static_analysis_without_component_is_honest`; ADR-0031; `docs/ui/WEB_VIEWER.md` §1 | MET |
| 5 | Studio uses real compiler/build APIs | The `nexa studio` CLI assembles panels from real pipelines/structured APIs: `nexa_parser::parse` (frozen), `nexa_sema::analyze` (frozen), `nexa-diag` JSON projections, `nexa_build::manifest::parse_manifest` (build graph), shared 10B evaluation + 10C/10D SVG; the Studio module never re-implements parsing/analysis and never links compiler internals | `compiler/nexa/src/file_mode.rs::cmd_studio`; `tools/nexa-preview/src/studio.rs`; `docs/tooling/STUDIO.md` §2; 10F tests; code review in this audit | MET |
| 6 | Preview failures are visible and diagnosable | Failures surface as `nexa-diag` codes+spans (never re-coded) in error panels/overlays/Studio problems view; partial-build placeholder tolerance (UI_LANGUAGE §9.8) renders failing elements as labelled boxes; CLI exit-code contract (0/1/2) verified incl. broken-source studio sessions that still write the diagnostics bundle | `cli_studio_broken_source_reports_diagnostics_and_writes_bundle`; 10B error-visualization tests; `nexa preview`/`screenshot` exit-code tests; `docs/tooling/PREVIEW_ARCHITECTURE.md` §4.4 | MET |

**Scope boundary (mandatory honesty note):** Phase 10's mandated
workstreams are preview systems (W1–W5, W7) and the Studio prototype
(W6). The **on-screen native host pixel renderer is NOT part of Phase 10
and is NOT delivered by it.** It was deferred from 9G-verify (the
generated Android app shows the engine result in a `TextView`, not
rasterized pixels — `reports/PHASE_09_9G_VERIFY_REPORT.md` "The Nexa
display list is not rasterized to on-screen pixels"), where it was
penciled for Phase 10; Phase 10's own required outputs contain no
host-renderer workstream, and the Phase 10 preview stack is deliberately
vector/TUI/text. **No real pixel-rendered graphical UI is claimed.** The
SVG preview must not be treated as equivalent to native pixel rendering
(10C/10D honesty rules). See §15/§20/§21.

## 5. Work Completed

- **10A (W1):** `docs/tooling/PREVIEW_ARCHITECTURE.md` — normative
  preview architecture: five-mode trust taxonomy with mandatory mode
  labelling (ADR-0031), shared preview contracts `nexa.preview.subset/v1`
  + `nexa.preview.provenance/v1` (ADR-0032), sandbox boundary + resource
  limits (ADR-0033), the W2–W7 consumer-adapter rows, and the OQ
  register. Design-only by mandate; verdict PASSED.
- **10B (W2):** new `tools/nexa-preview` crate (15 modules): bounded MIR
  interpreter (`interp.rs`), preview engine with schedule-compute/
  execute over the real `nexa-ui` runtime (`engine.rs`), fixtures
  (`nexa.ui.state-fixture/v1`), deny-by-default mocks, resource limits,
  TUI frame projection with the read-only `nexa.ui.state-inspector/v1`
  envelope, error visualization, and the `nexa preview` CLI. Respected
  the frozen-seam E0913 (no fix/retry/workaround).
- **10C (W3):** deterministic SVG pipeline (DisplayList → SVG) with
  device presets, bounds overlays, provenance comment + badge, and the
  consumer contract (`docs/ui/SVG_PREVIEW.md`); `nexa preview` exports
  the five artifacts (frame.txt, frame.svg, provenance.json,
  inspector.json, diagnostics.json).
- **10D (W4):** `nexa screenshot` (deterministic SVG screenshot with
  size/device validation and path-traversal-safe output writing);
  `--format png` rejected honestly (OQ-PRV-01, never faked).
- **10E (W5):** web viewer bundle (`viewer.html`/`viewer.json`/
  `frame.svg`/`style.css`) with all W5 panels, the untrusted-content
  sanitizer, and the hardened local server (127.0.0.1-only, CSPRNG
  per-session token, strict CSP, fixed document allowlist); `docs/ui/
  WEB_VIEWER.md` documents the trust boundary.
- **10F (W6):** `nexa studio` + `tools/nexa-preview/src/studio.rs` —
  Workstream-6 panels from existing structured surfaces (project
  explorer via `nexa_build::manifest`, frozen-parser symbol outline,
  `nexa-diag` projections, build status/logs, 10B/10C/10D previews,
  inspectors, TUI/SVG viewers) with honest Phase-11 "not available"
  panels for LSP editor and NACR recovery; `docs/tooling/STUDIO.md`.
- **W7 (tests, distributed):** golden SVG + screenshot goldens, layout
  cross-checks, TUI evaluation tests, fixture/mocks tests,
  invalid-preview tests, resource-limit tests, viewer/Studio security
  tests (script/injection/escape/traversal/token-leak negatives),
  determinism tests, and two-toolchain CI gates.

### Feature / claim audit (implemented vs documented limitation vs blocked)

| Feature / claim | State | Notes |
|---|---|---|
| Preview modes + trust taxonomy + mandatory labelling | Implemented | ADR-0031; enforced by tests in 10E/10F |
| TUI preview of declared subset | Implemented | with documented limitations below |
| — keyed lists in preview loops (view-position `for`) | **Documented limitation** | unlowerable `E0913/E0915` frozen gap — respected, not worked around (10B) |
| SVG pipeline from shared UI representation | Implemented | viewer-font text approximation + native-slot placeholders (documented) |
| Deterministic screenshot CLI | Implemented | SVG only |
| — PNG rasterization | **Blocked (by decision)** | infeasible without new third-party deps; rejected per OQ-PRV-01 — never faked |
| Web viewer + local server boundary | Implemented | 10E trust boundary; session-local only |
| Studio shell (W6 panels) | Implemented | read-only, structured surfaces only |
| — LSP-backed editor | **Deferred (Phase 11)** | honest "not available" panel; basic read-only code view + outline shipped |
| — NACR recovery history | **Deferred (Phase 11)** | honest "not available" panel; nothing fabricated |
| — agent API | **Deferred (Phase 11)** | marked in `studio.json` `deferred` |
| State inspector | Implemented (read-only) | mutation triggers unapproved (OQ-PRV-02) |
| Inspector transport/authorization | **Blocked (OPEN OQ-UI-22)** | session-local embedding only |
| Fixture codecs beyond JSON v1 | **Blocked (OPEN OQ-UI-23)** | v1 scalar/enum/record usable now |
| On-screen native host pixel renderer | **Not in Phase 10 scope; not delivered** | deferred from 9G-verify; follow-up workstream required (§20) |
| "Better than Flutter/Kotlin" | **Claim NOT made** | not supported by evidence (§21) |

## 6. Architecture and Design Decisions

- **ADR-0031 — Preview trust model and mandatory mode labelling:** five
  modes (StaticAnalysis / Interpreted / Mocked / Native / Production)
  with a closed capability taxonomy; every artifact carries its mode and
  every visual pane is labelled.
- **ADR-0032 — Shared preview contract:** `nexa.preview.subset/v1`
  subset manifests (consumers may be narrower, never broader) +
  `nexa.preview.provenance/v1` envelope (incl. `determinism_key`);
  diagnostics stay `nexa-diag` codes+spans across all projections.
- **ADR-0033 — Preview sandbox boundary and resource limits:** named TCB
  (bounded MIR interpreter, deny-all capabilities), deterministic
  resource-limit table, untrusted-input handling for fixtures/mocks.
- Design-only decision recorded in 10A: CLI naming delegated and
  finalized consistently (`nexa preview`, `nexa screenshot`,
  `nexa studio`, `--web`/`--web-serve`/`--serve`/`--port`).
- 10D decision: PNG rejected (no rasterizer without third-party deps);
  SVG is the honest screenshot format.
- 10E/10F decision: the transport is a local `127.0.0.1` server with a
  per-session token and a fixed document allowlist; the deterministic
  bundles are the machine-readable "Web output"; tokens never enter
  document bytes (determinism invariant).
- 10F decision: Studio panels consume pre-serialized structured surfaces
  (the W6 row's "LSP/structured APIs" where LSP is Phase 11); static
  sessions badge `STATIC ANALYSIS`, never `SIMULATED PREVIEW`.
- ADR-0030 (narrow freeze exception) and F-08 dual MIT OR Apache-2.0
  licensing (CHANGELOG) predate the phase and are preserved.

## 7. Repository Changes

Phase range `64503c0..8b5c8bc` — **26 commits, 41 files changed,
+15,598 / −4 lines**. No files deleted. No third-party dependency
added or removed (`Cargo.lock` gains exactly one new entry: the
`nexa-preview` workspace crate itself).

- **Files created:** `tools/nexa-preview/` (crate: `src/{lib,digest,
  engine,errors,fixtures,inspector,interp,limits,mocks,provenance,
  studio,subset,svg,tui,web}.rs`, `tests/{engine_session,interp_core}.rs`,
  `Cargo.toml`); `docs/tooling/PREVIEW_ARCHITECTURE.md`,
  `docs/tooling/TUI_PREVIEW.md`, `docs/tooling/STUDIO.md`,
  `docs/ui/SVG_PREVIEW.md`, `docs/ui/WEB_VIEWER.md`;
  `docs/decisions/ADR-0031…`, `ADR-0032…`, `ADR-0033…`;
  `reports/PHASE_10_10A_DESIGN_REPORT.md`, `PHASE_10_10B_REPORT.md`,
  `PHASE_10_10C_REPORT.md`, `PHASE_10_10D_REPORT.md`,
  `PHASE_10_10E_REPORT.md`, `PHASE_10_10F_REPORT.md` (and this report).
- **Files modified:** `compiler/nexa/src/main.rs` (+793: `cmd_preview`,
  `cmd_screenshot`, shared `evaluate_preview`, `render_preview_svg`,
  flags), `compiler/nexa/src/file_mode.rs` (+324: `cmd_studio`,
  `outline_items`, `load_project_doc`), `compiler/nexa/tests/cli_tests.rs`
  (+1033: 25 tests incl. two goldens), `compiler/nexa/Cargo.toml`,
  `Cargo.toml`/`Cargo.lock` (workspace member), `docs/architecture/
  PREVIEW_ARCHITECTURE.md` (superseded-in-part marking), `docs/decisions/
  README.md`, `docs/release/KNOWN_LIMITATIONS.md` (+81: 10B–10F
  sections).
- **Modules added:** `nexa-preview` (bounded interpreter + preview
  contracts + TUI/SVG/web/studio adapters); CLI subcommands `preview`,
  `screenshot`, `studio`.
- **Frozen stages untouched:** `compiler/nexa-parser`,
  `compiler/nexa-sema`, `compiler/nexa-hir` — zero commits and zero
  content diff over the phase range (verified in this audit:
  `git log da70327^..HEAD -- compiler/nexa-parser compiler/nexa-sema
  compiler/nexa-hir` empty; `git diff --stat` empty).

## 8. Build and Execution Results

- `cargo build --workspace --offline` — success (local warnings limited
  to vendored `text-shaper` lifetime hints; not `-D` errors per repo
  policy).
- `cargo clippy --workspace --all-targets --offline -- -D warnings` —
  clean at each milestone head and re-verified at `8b5c8bc`.
- `cargo test --workspace --offline --no-fail-fast` — **1020 passed /
  0 failed / 0 ignored across 79 `test result: ok` lines** + 30
  `Doc-tests …` targets that fail locally with `rustdoc: No such file or
  directory` (toolchain wheel set lacks rustdoc; accepted environment
  artifact, executed in CI). Verified twice this session on a
  re-provisioned 1.97.0 toolchain after an environment reset.
- CLI smoke runs (this audit): `nexa preview app.nx --component Main
  --web -o out` writes the 4 viewer documents; `nexa studio app.nx
  --component Main -o out` writes the 5 studio documents with manifest/
  outline/state content; invalid manifest keys surface as failed
  `manifest` build steps (E0818).

## 9. Test Results

Non-doc aggregate (exact, not percentages):

| Milestone | Passed | Failed | Ignored | `test result: ok` lines | Doctest targets |
|---|---|---|---|---|---|
| Pre-10B baseline (`6207d1f`) | 913 | 0 | 0 | 76–78 (harness-count drift recorded in 10B) | 29 |
| 10B final | 972 | 0 | 0 | 79 | 30 |
| 10C final | 988 | 0 | 0 | 79 | 30 |
| 10D final | 994 | 0 | 0 | 79 | 30 |
| 10E final | 1008 | 0 | 0 | 79 | 30 |
| **10F final / closure audit** | **1020** | **0** | **0** | **79** | **30** (rustdoc-limited locally; run in CI) |

- Unit: nexa-preview 62 (interp 14, engine 12, contracts/fixtures/mocks/
  limits/provenance/svg/web/studio modules); nexa CLI 32 (main +
  file_mode); all other crates' pre-existing suites unchanged.
- Integration/E2E: `cli_tests` 25 (preview 13, screenshot 6, web 2,
  studio 4) incl. two byte-exact goldens; `engine_session`/`interp_core`
  preview E2E.
- Regression: zero failures at every milestone; existing suites
  (codegen roundtrip, layout_c_crosscheck, boundary_rules, sqlite,
  reliability, async, HIR/MIR/UI-lowering, …) unchanged and green
  (baseline unchanged).
- Fuzz/property: Not applicable for this phase (no fuzz harnesses
  exist; untrusted inputs are covered by targeted security negatives —
  see Security).
- Platform: x86_64 Linux executed locally; Android CI (API 35 emulator +
  NDK builds) green at the final head; no arm64 host execution observed
  this phase (see §18).
- Security: viewer/Studio negative suites (script tags, event handlers,
  URL schemes, doctype/entities/XXE, traversal, method/body/header caps,
  token non-leakage, byte-stable documents) — all passing.
- Performance: Not applicable — Phase 10 made no performance claims
  (see §11).

## 10. GitHub Actions and CI

- **Workflows:** `ci.yml` (jobs: "MSRV floor (1.97.0) — fmt scoped gate,
  clippy `-D warnings`, unit+integration tests"; "OQ-1 Rust Toolchain
  Provisioning Gate (1.100.1) — build, fmt scoped, clippy, tests incl.
  doctests"; "Interop example (C, Python, Node)"; "Docs, Links & Phase
  1-2 Spikes") and `android-9g.yml` ("Build debug APK from 9G generators
  (API 35)", "Build Nexa UI for Android (API 35+, NDK r28+)"). Triggers:
  `push` and `pull_request` on the branch.
- **Run status at the final head `8b5c8bc` (all OBSERVED, not just
  committed):**
  | Run | Workflow / event | Status |
  |---|---|---|
  | `50670381428` | ci.yml / push (`8b5c8bc`) | **success** (observed) |
  | `50670386154` | ci.yml / pull_request | **success** (observed) |
  | `50670386256` | Android 9G / pull_request | **success** (observed) |
- Per-milestone runs (observed green at each head) are recorded in the
  sub-reports; notable: `50664088186` (push @ `bb8051a`) FAILED on the
  MSRV fmt scoped gate (an unformatted `Debug` impl) and was fixed in
  `634de35` with the runs at `634de35`/`9abd713` green — failure never
  hidden, fix + verification recorded.
- Failed jobs at final head: none. Skipped jobs: none.
- The OQ-1 toolchain-provisioning gate (1.100.1) was added to CI during
  the phase by repository maintenance and passes at every Phase 10 head
  observed since its appearance.

## 11. Performance Results

Not applicable. Phase 10 made no performance claims and shipped no
performance suite; preview latency is developer-ergonomics only and was
exercised as smoke runs (sub-second CLI invocations on the sandbox
class), not measured. The only recorded measurements remain Phase 09
Experiment 9A (interpreter/alloc profiles), which were not re-run and
are not claimed for Phase 10. Any future performance claims require
documented hardware, workloads, and raw results.

## 12. Security Findings

| Finding | Severity | Disposition | Remaining risk |
|---|---|---|---|
| T8-class XSS/CSRF/file-access exposure of preview/Studio web surfaces (project content is untrusted) | High (threat class) | Mitigated by the 10E/10F layered boundary: all strings escaped; SVG sanitizer (doctype/entities/XXE, script/foreignObject/iframe/media/animate, `on*` handlers, `javascript:`/`file:`/host URL attrs, `style` `url()`/`expression()`); script-free pages with strict CSP; 127.0.0.1-only server; CSPRNG per-session token (OS `/dev/urandom` primitive, SECURITY_MODEL §4); fixed document allowlist (traversal → 404, no host file reads); GET-only with header/body caps, timeouts, bounded concurrency; token never in document bytes (tested) | Local single-user tool; token equality is length-checked XOR compare (documented as non-goal for this tool); sanitizer is a defense-in-depth backstop behind the escaping layer |
| Fixture/mock deserialization bombs (T7) | Medium | Bounded JSON v1 codecs + resource-limit table (ADR-0033); deny-by-default mocks | arbitrary codecs blocked on OQ-UI-23 |
| Secrets leaking into fixtures/outputs (T6) | Medium | Provenance envelopes carry digests, not contents; inspector values redacted-by-default per STATE_MODEL §15 | opt-in debug formatting is deliberate |
| Preview execution of untrusted code (W2 mandate) | High (threat class) | Bounded MIR interpreter with deny-all capabilities + explicit budgets; no native execution in preview modes used by default | `Mode::Native` harness grants are OQ-PRV-04 (OPEN) |

Audit verdict: no open security defects found in this audit; all
viewer/Studio security tests pass. Full trust-boundary documentation:
`docs/ui/WEB_VIEWER.md` §3, `docs/tooling/STUDIO.md` §4,
`docs/tooling/PREVIEW_ARCHITECTURE.md` §5, `docs/specification/
SECURITY_MODEL.md` T6/T7/T8/T11.

## 13. Issues Found and Root Causes

- **Frozen-seam gap E0913/E0915 (10B):** view-position (`for`) keyed
  lists are unlowerable through the frozen HIR/MIR seam. Root cause is a
  pre-Phase-10 lowering gap behind the freeze. Disposition: respected
  (explicit diagnostics; no fix/retry/workaround). Still open.
- **10D duplicate-insertion bug:** a report-file anchor string was not
  unique and `str.replace` inserted a block at every occurrence
  (E0428-class fallout). Root cause: unverified anchor uniqueness in the
  doc-edit script. Fixed in-step with a uniqueness check convention.
- **10E fmt-gate failure (CI `50664088186`):** the s2 post-clippy
  `Debug` impl landed unformatted and failed both the MSRV fmt scoped
  gate and the OQ-1 1.100.1 gate. Root cause: code edited after the
  `rustfmt` pass. Fixed in `634de35`; policy reminder recorded.
- **10F mode-label mislabel (caught by test):** static sessions would
  have shown `SIMULATED PREVIEW` from a hardcoded label prefix.
  Root cause: label not derived from `Mode::badge()`. Fixed before the
  step-2 commit; regression test `cli_studio_static_analysis_without_
  component_is_honest` asserts `STATIC ANALYSIS` and the *absence* of
  `SIMULATED PREVIEW`.
- **10F invalid-manifest handling (found in smoke):** a smoke manifest
  with a bad key honestly surfaced as a failed `manifest` step (E0818) —
  confirming invalid-input handling; the smoke input was corrected, no
  product change needed.
- **Test-fixture nuance (10E/10F):** substring checks for handler/URL
  tokens must distinguish inert escaped text from live markup; tests
  were tightened to assert escaped-form presence + absence of raw tags.
- **Environment resets (operational):** the sandbox reset mid-session
  (checkout pointer + `/tmp` toolchain lost) twice across Phase 10; all
  work was recovered from the remote (`git fetch` + `reset --mixed`) and
  the toolchain re-provisioned via the documented recipe. No commits or
  user changes lost.

## 14. Issues Fixed

- The 10D anchor bug, the 10E fmt-gate failure, and the 10F mode-label
  mislabel (see §13) were each fixed at the milestone where they
  appeared, each with a regression check (fmt gate green in CI; the
  static-mode CLI test pins the label semantics; the doc-edit convention
  now verifies anchor uniqueness).
- The 10B arity adapter (`call_closure` env-passing) and interpreter
  defects found during 10B development were fixed in-step with tests
  (details in `reports/PHASE_10_10B_REPORT.md`).
- No debt from §17 was "fixed by the way" during this audit — audit-only
  rule respected.

## 15. Unresolved and Deferred Issues

| # | Description | Severity | Impact | Why unresolved | Workaround | Owner / component | Next action | Blocks next phase? |
|---|---|---|---|---|---|---|---|---|
| U1 | **On-screen native host pixel renderer** (deferred from 9G-verify; app shows engine result in `TextView`, not pixels) | High (product completeness) | No real pixel-rendered graphical UI exists; MVP4 golden-pixel class cannot be met; no Flutter/Kotlin-class claim possible | Out of Phase 10's mandated scope (preview + Studio only) | SVG/TUI/text previews (honest, not equivalent) | Native host/renderer workstream | Dedicated workstream: rasterize the nexa-ui display list to a host surface (Android/iOS), device screenshot capture, golden-pixel CI | **No** for Phase 11 agent work; **Yes** for any UI-fidelity claim or MVP4 |
| U2 | **E0913/E0915 keyed-list `for` lowering gap** (view-position lists) | Medium | Preview + native UI cannot render view-position keyed lists | Frozen parser/sema/HIR seam (Rule 1/2) | Explicit diagnostics + placeholders | Compiler (frozen seam; unfreeze ticket) | Resolve during an authorized freeze-lift with regression tests | No (documented) |
| U3 | **Core debts (inherited from Phase 8/9, unchanged):** non-Copy enum double-free; partial-move defect; reassignment defect; `.clone()` E0801; owned-event temporary leak; pending-future gap; `Handler::new_async` (nxr-async gate); 9B.1g (non-Copy state); node-holding `take` types; E0412-in-codegen | High (memory safety: double-free, leak) | Soundness holes in runtime/codegen; feature gates on handlers/state | Explicitly out of scope for Phase 10 (preview/Studio only; audit-only closure) | Documented limitations (`docs/release/KNOWN_LIMITATIONS.md`) | Core/runtime/codegen | Phase 10.5 (or dedicated debt phase) with per-item regression tests | No for read-only Phase 11 work; **recommended before** semantic-editing/agent writes |
| U4 | **OQ-UI-22** — inspector transport + authorization scheme | Medium | Cross-process inspector delivery (CLI/LSP/Studio endpoint) and authz model cannot ship | Deliberately OPEN (10A handoff; mandate: do not resolve) | Session-local, in-process read-only envelope | Studio/agent security design | Close in Phase 11 design | Yes for cross-process inspector only |
| U5 | **OQ-UI-23** — fixture codecs/selectors for arbitrary state types + per-instance targeting | Medium | Fixtures limited to JSON v1 scalar/enum/record | Deliberately OPEN | Initializer-driven values with `NotFixtureable` reporting | Preview/fixtures | Close in Phase 11 design | No |
| U6 | **OQ-PRV-01** — PNG/raster screenshot format + binary provenance embedding | Medium | No PNG export; `--format png` exits 2 naming the OQ | Infeasible without third-party rasterizer (deliberate zero-dep rule) | SVG screenshots (deterministic, honest) | Preview | Re-evaluate with a sanctioned rasterizer decision | No |
| U7 | **OQ-PRV-02** — state-mutation triggers in preview surfaces | Medium | No editing of state from viewer/Studio | Unapproved without explicit approval + audit design | Fixture re-application (not mutation) | Studio/agent design | Decide with OQ-UI-22 in Phase 11 | No |
| U8 | **OQ-PRV-03 / OQ-PRV-04** — hot-reload semantics; native-preview harness capability grants | Low/Medium | `r` reload = full re-evaluation; `Mode::Native` grants undefined | Deliberately OPEN | Full re-evaluation; interpreted default | Preview | Phase 11 | No |
| U9 | **Phase-11 Studio deferrals:** LSP-backed editor; NACR recovery history; agent API | Medium | Studio panels honestly show "not available" | Out of Phase 10 scope (mandate: do not invent) | Basic read-only code view + outline; no fabricated history | Phase 11 workstreams | Phase 11 | No |
| U10 | Unrelated OPEN OQs (OQ-UI-19/20, OQ-RND-04/05/10, OQ-A11Y-05, OQ-LAY-06/07/08/11/12, OQ-TXT-01/03, GFX/NAV/ANI families per spec OQ registers) | Various | Pre-existing, non-preview questions | Outside Phase 10 scope; untouched by mandate | n/a | Their owning specs | Close per spec processes | No |

## 16. Incomplete or Experimental Features

- Preview evaluation is a **simulated** tier (bounded interpreter) —
  never a behavioral guarantee (ADR-0031 labelling enforces this).
- SVG preview text uses viewer-font shaping with native-font
  substitution; native widget slots are placeholders — explicitly not
  pixel-perfect (`docs/ui/SVG_PREVIEW.md` §5).
- `nexa screenshot` is SVG-only; PNG is not implemented (U6).
- Studio is a **staged prototype**: read-only, local-only, script-free;
  editor/recovery/agent panels are honest "not available" (U9).
- View-position keyed lists are unsupported (U2).
- The 10B interpreter subset is deliberately narrower than the language
  (`nexa.preview.subset/v1`); non-preview semantics remain the frozen
  compiler's.

## 17. Technical Debt

Prioritized (unchanged from Phase 8/9 records — Phase 10 added no
hidden debt; its own carry-over items are minor and named):

1. **Non-Copy enum double-free (memory safety)** — Core; fix first.
2. **Owned-event temporary leak (memory safety)** — Core.
3. **Partial-move / reassignment defects** — Core semantics.
4. **`.clone()` E0801 / non-Copy state (9B.1g) / node-holding `take`
   types / E0412-in-codegen** — Core/codegen feature gaps.
5. **Pending-future gap / `Handler::new_async` (nxr-async gate)** —
   runtime/async profile.
6. **E0913 keyed-list seam** — compiler freeze-lift (U2).
7. Phase-10-local minor items: the `text-shaper` vendored lifetime
   warnings (allowed, record-only), rustdoc-missing local toolchain
   (environment; doctests run in CI), the F-04b `large_enum_variant`
   boxing carry-over in frozen `ItemKind` (documented allow),
   `ViewerServer` token compare is constant-time only in spirit
   (documented non-goal).

## 18. Compatibility Matrix

| Axis | Verified this phase | Notes |
|---|---|---|
| Host platform | x86_64 Linux (sandbox) | All local runs |
| Toolchain (MSRV floor) | rustc/cargo 1.97.0 (PyPI wheel recipe) | CI "MSRV floor" job |
| Toolchain (provisioning gate) | 1.100.1 | CI "OQ-1" job (incl. doctests) |
| Android | API 35 emulator CI + NDK r28+ builds (9G workflow) | Green at final head; **emulator-CI evidence, not physical-device automation** (Phase 9 Closure honesty rule); device installs remain project-owner-reported |
| iOS | Not applicable | no toolchain/runner |
| Language surfaces | compact + pro (+ mixed) | exercised via preview/CLI tests |
| Diagnostics formats | text + JSON | JSON = studio diagnostics feed |
| Screenshot formats | SVG (deterministic) | PNG rejected (U6) |

## 19. Reproduction Instructions

```bash
# 1. Toolchain (PyPI wheels; no rustup):
set -euo pipefail
mkdir -p /tmp/rust-dl /tmp/arena-rust-installed /tmp/cargo-home
python3 -m pip download -d /tmp/rust-dl "arena-rust-toolchain[all]==1.97.0"
cd /tmp/rust-dl
python3 -m zipfile -e arena_rust_toolchain-1.97.0-py3-none-any.whl .
python3 -m zipfile -e arena_rust_toolchain_data1-1.97.0-py3-none-any.whl .
python3 -m zipfile -e arena_rust_toolchain_data2-1.97.0-py3-none-any.whl .
python3 -m zipfile -e arena_rust_toolchain_data3-1.97.0-py3-none-any.whl .
python3 -m pip install -q --target /tmp/pyzstd zstandard
PYTHONPATH=/tmp/pyzstd python3 - <<'PY'
import tarfile, zstandard
from pathlib import Path
parts = [f"/tmp/rust-dl/arena_rust_toolchain_data{i}/part_{i}" for i in (1, 2, 3)]
combined = Path("/tmp/combined.tar.zst")
with open(combined, "wb") as out:
    for p in parts:
        with open(p, "rb") as f:
            while chunk := f.read(1 << 20): out.write(chunk)
with open(combined, "rb") as f, zstandard.ZstdDecompressor().stream_reader(f) as r:
    with tarfile.open(fileobj=r, mode="r|") as t:
        t.extractall("/tmp/arena-rust-installed")
PY
export PATH=/tmp/arena-rust-installed/prefix/bin:$PATH
export CARGO_HOME=/tmp/cargo-home CARGO_NET_OFFLINE=true

# 2. The phase aggregate (expect 1020/0/0 @ 79 ok-lines; 30 doctest
#    targets are rustdoc-limited locally and run in CI):
cd Nexa
cargo test --workspace --offline --no-fail-fast

# 3. Frozen-stage check (expect empty output):
git log --oneline 64503c0..8b5c8bc -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir
git diff --stat 64503c0 8b5c8bc -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir

# 4. Goldens (inside the suite; also spot-checkable):
cargo test -p nexa-preview --offline          # SVG golden + viewer/studio goldens
cargo test -p nexa --offline --test cli_tests # preview/screenshot goldens

# 5. Feature smokes:
cargo build -p nexa --offline
./target/debug/nexa preview app.nx --component Main --web -o out_web
./target/debug/nexa screenshot app.nx --component Main --size 390x844 -o shot.svg
./target/debug/nexa studio  app.nx --component Main -o out_studio   # add --serve for the tokenized local server

# 6. CI evidence: gh run list --branch arena/54a23819-nexa
#    (final head 8b5c8bc: push 50670381428, PR 50670386154,
#     Android 50670386256 — all success, all observed).
```

## 20. Next Phase Handoff

- **Is Phase 11 unblocked? YES** — for its Workstream 1–3 surfaces
  (agent API, context-efficient queries, semantic-editing design) and
  W4 NACR: the structured shapes it needs already exist and are tested
  (`nexa.studio.project/v1`, `nexa.studio.outline/v1`,
  `nexa.ui.state-inspector/v1`, `nexa-diag` JSON projections,
  `nexa.preview.provenance/v1`, build-graph manifest surface), the
  security boundary for any local endpoint is specified (10E/10F), and
  the frozen front end provides the AST/symbol data Phase 11 consumes.
- **Required inputs (all present):** this report; 10A–10F reports;
  PREVIEW_ARCHITECTURE/STUDIO/TUI_PREVIEW/SVG_PREVIEW/WEB_VIEWER;
  STATE_MODEL §15/§16/§19; SECURITY_MODEL; ADR-0031/0032/0033.
- **Completed prerequisites:** preview contracts and provenance
  envelopes; diagnostics projections; inspector envelope; deterministic
  documents; trust boundary.
- **Missing prerequisites:** OQ-UI-22/23 decisions (Phase 11 design
  must close them before cross-process inspector or rich fixtures ship);
  approval+audit design before any mutation trigger (OQ-PRV-02).
- **Risks:** building agent *write* operations on the §17 Core debts
  (double-free/leak classes) compounds risk; the E0913 seam limits what
  previews can show for keyed lists; the pixel-renderer gap (U1) will
  keep every UI-fidelity claim blocked regardless of Phase 11 progress.
- **What should come first — recommendation (ordered):**
  1. **Phase 10.5 Core-debt resolution first** (at least the
     memory-safety subset U3.1–U3.2: non-Copy enum double-free and the
     owned-event leak, plus partial-move/reassignment): Phase 11's
     semantic editing and agent writes sit directly on this runtime; the
     debts are soundness holes with existing documented repros. This is
     the only item whose deferral actively endangers the next phase.
  2. **Native host pixel-renderer workstream (U1) in parallel or next**:
     independent of agent work, required for MVP4 golden-pixel checks and
     for any comparative UI claim; also unblocks real-device visual
     verification.
  3. **Phase 11 proper** (Agent API → context-efficient queries → NACR →
     semantic editing last): its read-only half can start immediately
     alongside (1) since it builds on tested structured surfaces.
- **Files the next agent must read:** `reports/PHASE_10_REPORT.md` (this
  file), `reports/PHASE_10_10A_DESIGN_REPORT.md`,
  `docs/tooling/PREVIEW_ARCHITECTURE.md`, `docs/tooling/STUDIO.md`,
  `docs/ui/WEB_VIEWER.md`, `docs/release/KNOWN_LIMITATIONS.md`,
  `docs/decisions/ADR-0031…/0032…/0033…`,
  `reports/PHASE_09_CLOSURE_UPDATE_REPORT.md`, `reports/PROJECT_AUDIT.md`.

## 21. Final Honest Assessment

**What actually works:** the complete preview feedback loop —
`nexa preview` (TUI + SVG + inspector + provenance of a declared subset,
with fixtures and mocks), `nexa screenshot` (deterministic SVG), the
local web viewer, and `nexa studio` (project/code/diagnostics/build/
preview/inspectors/TUI/SVG panels from real compiler/build APIs) — all
byte-deterministic where claimed, mode-labelled per ADR-0031, tested at
1020/0/0, and green in observed CI on two toolchains. Preview failures
are visible with real diagnostic codes. The trust boundary is enforced
and tested.

**What does not work / is not claimed:** there is **no on-screen native
host pixel renderer** — the deferred 9G-verify item; Phase 10 produced
vector/TUI/text previews only, and this report explicitly refuses to
equate SVG preview with native pixel rendering. PNG screenshots do not
exist. Keyed-list previews hit the frozen E0913 seam. The Studio editor,
recovery history, and agent API are honest "not available" panels
(Phase 11). Inspector transport/authorization and rich fixtures await
OQ-UI-22/23. The Core memory-safety debts (§17) remain open and
unchanged.

**Comparative-claim statement (mandatory):** **no "better than
Flutter/Kotlin" claim is made, and none is supported by evidence.** Per
Part VII Stage 7, that long-term ambition requires the native renderer,
published benchmarks, a compatibility matrix, and production evidence —
none of which exist today. Any such claim would be dishonest.

**What must happen next:** resolve the Core debts (recommended first),
build the native pixel-renderer track (MVP4 golden-pixel + real-device
visual verification), then Phase 11 (agent API/NACR/semantic editing)
on those foundations — closing OQ-UI-22/23 and OQ-PRV-02 in its design
processes.

**Final commit:** `8b5c8bc` (closure report committed on top; see §3).
**Next phase unblocked:** yes, per §20 with the stated ordering.
