# PROJECT AUDIT — Master Prompt Conformance + Phase 9 Consolidation

- **Type:** Audit-only session (no source/spec/ADR changes; no Phase 10 work)
- **Branch:** `arena/54a23819-nexa` (base `7b9faed` — merge of PR #44 on `main`)
- **Date:** 2026-12-19
- **Environment:** Linux x86_64, Rust 1.97.0 provisioned from PyPI wheels
  (`arena-rust-toolchain[all]==1.97.0` → `/tmp/arena-rust-installed`,
  `CARGO_HOME=/tmp/cargo-home`, all cargo commands `--offline`)
- **Companion deliverable:** `reports/PHASE_09_CONSOLIDATED.md`
- **Method note:** the checkout is a **shallow clone** (depth 1, only the PR #44
  merge commit), so history claims were verified through the GitHub API and by
  **file content**, not local `git diff`. CI claims were verified through
  `gh api repos/mkl745/Nexa/actions/...` (**observed runs**), which upgrades
  several previously "run unverified" statements in the reports.

---

## 0. Audit verdict (short)

1. **Baseline verification: PASS (exact match).** `cargo build --workspace
   --locked` succeeds offline; `cargo test --workspace --offline --no-fail-fast`
   yields **910 passed / 0 failed / 0 ignored** across **75 executable test
   targets**, matching `reports/PHASE_09_REPORT.md` §7 exactly, with the same
   **28 rustdoc-limited doctest targets** failing to launch (`rustdoc` binary
   absent from the PyPI wheel — cause re-verified: ``could not execute process
   `rustdoc` ... No such file or directory``).
2. **The single mandatory Phase 9 acceptance criterion (real Nexa UI app on a
   verified Android environment) is unmet** — the closure report's
   `INCOMPLETE` status is correct and must stand.
3. **New material findings (F-01..F-05), all in CI hygiene:** the main CI
   workflow has been an **invalid workflow file** for every run since
   2026-12-17T09:59 (zero jobs executed, ~88 consecutive 0s failures); the
   Android workflow **has now been observed running and failing 4/4 times**;
   the fmt, clippy, and docs-link gates would all fail even with a valid
   workflow. **No CI check has validated any Phase 9 work after 9B.4.**
4. **Contract conformance is good on honesty and evidence discipline**, with
   documented deviations on status vocabulary (Phases 1–7), report format
   (all phases), and missing Part I §14 root documents.
5. **Phase 10 readiness: partially unblocked** (headless preview consumers can
   proceed today; Android/device work stays blocked on OQ-3), **conditioned on
   restoring CI validity as the first Phase 10 housekeeping action** (recorded
   here as findings only — this audit did not fix them).

---

## 1. Baseline verification (required check)

| Check | Command | Observed | Report claim | Verdict |
|---|---|---|---|---|
| Offline build | `cargo build --workspace --locked --offline` | Finished `dev` profile, 0 errors (2 warnings in vendored `rustybuzz`: dead-code `hb_set_digest_ext::full`) | Builds | **MATCH** |
| Non-doc aggregate tests | `cargo test --workspace --offline --no-fail-fast` | **910 passed / 0 failed / 0 ignored** | 910 / 0 / 0 (after 9J) | **MATCH (exact)** |
| Harness count | `cargo test --workspace --no-run` | **75 executable test targets** | 75 harnesses (9J: 74 + `mobile_perf_9j`) | **MATCH (exact)** |
| Doctest limitation | per-package `--doc` runs | **28 targets fail to launch**; cause = `rustdoc` binary missing (`No such file or directory`), not test failures | 28 rustdoc-limited targets, accepted | **MATCH (exact, cause re-verified)** |
| Test progression coherence | cross-report | 891 (73) → 900 (73) → 905 (73) → 908 (73) → 909 (74) → 910 (75) in §7 vs 9G/9I/9J sub-reports | consistent | **MATCH** |
| Phase 8 crate totals | `cargo test` on the 8 Phase-8 crates | 248 passed / 0 failed (19 harnesses) | "247 of them in the Phase 8 crates" (Phase 8 time) | +1 (informational F-10) |

The 28 doctest targets = 25 first-party lib crates + 3 vendored libs
(`tinyvec`, `unicode-ident`, `unicode-normalization`); the 3 bin-only crates
(`nexa`, `nexa-server`, `nexa-bench`) have no doctest targets. This is exactly
the accepted environment limitation described in the reports.

**No mismatch was found in the headline baseline numbers.**

---

## 2. Findings

Severity: **Critical** (breaks a mandatory contract guarantee) / **High**
(major verification gap or failing gate) / **Medium** (contract deviation or
latent gap) / **Low** / **Info**.

| ID | Finding | Evidence | Severity | Owner / component | Next action | Blocks |
|---|---|---|---|---|---|---|
| **F-01** | **ci.yml is an invalid workflow file** and has been failing at 0s with **zero jobs** for every run since commit `7228214614` (2026-12-17T09:59, "ci: add the MSRV-floor 1.97 job and an explicit doc-test step"). Root cause: the new job key **`msrv-floor-1.97`** contains a dot; GitHub job IDs allow only `[A-Za-z_][A-Za-z0-9_-]*`, so the whole workflow is rejected ("This run likely failed because of a workflow file issue", `jobs: []`). 88 consecutive failures at the time of audit, covering all of 9B.5b–9J and all `main` merges since. | `gh api .../workflows/ci.yml/runs` (124 runs: last success 2026-12-17T08:13; every later run `failure` in 0s); run 50539571141 `jobs` total_count=0; commit diff of `7228214614` adds the dotted job key | **High** | CI / `.github/workflows/ci.yml` | Rename job id (e.g. `msrv-floor-1-97`), re-run workflow, confirm jobs execute | Not Phase 10 engineering scope; **blocks any claim of CI verification**; Contract §10 ("do not claim a workflow is active until it has actually run") |
| **F-02** | **android-9g.yml has now been observed running — and failing 4/4** at step "Cross-check nexa-ui for Android ABIs" (exit code 101); setup steps (JDK/SDK/NDK/Rust+targets) all succeed. The reports' "committed / run unverified" is upgraded to **observed failing**. Candidate root cause (not fully verifiable from this sandbox — run-log host unreachable): `rust-toolchain.toml` pins channel **1.100.1** with `targets = [x86_64-unknown-linux-gnu]`, which as a directory override outranks the step's `dtolnay/rust-toolchain` 1.97.0 + Android targets, so `cargo check --target *-linux-android` runs without Android std (E0463-style failure); alternatively a genuine `cargo check`/test failure in `nexa-ui` on those ABIs. | `gh run list/view` + jobs API for runs 50539572343/50539556347/50539552470/50536266285 (all `Cross-check` step → failure, exit 101); `.github/workflows/android-9g.yml` + `rust-toolchain.toml` content | **High** | CI / 9G Android scaffold | Inspect one run log on GitHub, fix toolchain/target wiring or the underlying check, re-run to green before closing OQ-3 | **Blocks OQ-3 closure and Phase 9 completion**; blocks device-side Phase 10 verification |
| **F-03** | **CI format gate cannot pass: `cargo fmt --all -- --check` exits 1 before formatting** — `cargo metadata` walk fails on `vendor/text-shaper/libm/Cargo.toml`, whose `[workspace].members` names `crates/compiler-builtins-smoke-test` / `crates/libm-bench` that the vendoring patches pruned ("build-only material dropped"). New since 9E vendoring. Separately, the documented **91 pre-existing formatting diff headers** (9C-impl) mean the gate would still fail after the metadata issue is fixed. | Local run: `cargo fmt --all -- --check` → exit 1, "`cargo metadata` exited with an error: failed to load manifest for workspace member .../compiler-builtins-smoke-test"; `reports/PHASE_09_9C_IMPL_REPORT.md` fmt row | **High** | Build/vendor (`vendor/text-shaper`), formatting hygiene | Prune the stale `members` list in `vendor/text-shaper/libm/Cargo.toml` (or restore the member dirs), then reformat first-party code; re-run the gate | Not Phase 10 scope; blocks green CI (F-01 remediation is pointless while this stands) |
| **F-04** | **CI lint gate fails on the MSRV floor: `cargo clippy --workspace --all-targets -- -D warnings` errors on 1.97.0** — 4 × `clippy::large_enum_variant` in `nexa-ast` (`Item::Component(ComponentDecl)`, `ViewNode` variants `Short`/`For`/…), introduced by the 9A.1.1/9A.1.2 UI AST additions, which merged **after** CI broke, so the failure was never surfaced. The 1.100.1 gate could not be checked (no 1.100.1 toolchain obtainable; PyPI offers only 1.97.0). | Local run: `cargo clippy --workspace --all-targets --offline -- -D warnings` → exit 101, "`-D clippy::large-enum-variant` implied by `-D warnings`" ×4 in `compiler/nexa-ast` | **High** | Compiler (`nexa-ast`) / CI | Box the flagged variants or add a documented allow; verify on both pinned toolchains (1.100.1 gate + 1.97.0 MSRV) once F-01 is fixed | Not Phase 10 scope; blocks green CI and the ADR-0017 dual-toolchain policy |
| **F-05** | **CI docs/link job would fail:** the link checker (which scans **all** markdown) reports 6 broken relative links, all inside vendored READMEs pointing at pruned files (`vendor/text-shaper/libm/README.md` → `CONTRIBUTING.md`, `LICENSE-MIT`, `LICENSE-APACHE`; `rustybuzz/README.md` → `./benches/README.md`; `ttf-parser/README.md` → `./c-api`, `./benches/outline/`). First-party docs: 0 broken links. | Local re-run of the CI job's Python snippet (191 md files, 6 broken) | **Medium** | CI docs job / vendor | Exclude `vendor/**` from the link check (or keep the referenced files) | Not Phase 10 scope; blocks green CI |
| **F-06** | **Phase status vocabulary drift (Contract §15).** Required: exactly one primary status from {`PASSED`, `PASSED_WITH_DOCUMENTED_LIMITATIONS`, `INCOMPLETE`, `BLOCKED`}. PHASE_08 uses `PASSED_WITH_DOCUMENTED_LIMITATIONS` and PHASE_09 `INCOMPLETE` (compliant); **PHASE_01–07 use ad-hoc phrasing** ("Complete for Documentation & Architecture — Gated…", "deliverables produced", "Complete for MVP scope", "complete for the verified surface", "implemented on the current development branch"). Sub-session reports use `COMPLETE`/`PARTIAL` etc. Honesty is preserved (all claims are scope-bounded), but the exact vocabulary rule is violated in 7/9 phase reports. | Status lines of `reports/PHASE_01..09_REPORT.md` (reproduced in §5 below) | **Medium** | Reports process | Adopt §15 vocabulary in future phase reports; optionally annotate P1–P7 retroactively (not done here — audit-only) | Neither; conformance debt |
| **F-07** | **Part V report-format drift.** No `PHASE_XX_REPORT.md` uses the mandated 21-section template ("Do not omit sections"). Section counts: P1=6, P2=7, P3=6, P4=6, P5=7, P6=3, P7=10, P8=16, P9 closure=21 (custom titles, near-equivalent coverage). Content is largely present but reorganized; e.g. P6 (3 sections) omits several template sections entirely. | Section headings of each `reports/PHASE_0X_REPORT.md` vs Part V | **Medium** | Reports process | Follow Part V for Phase 10+ reports | Neither; conformance debt |
| **F-08** | **Part I §14 required documents missing at root:** `README.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `SECURITY.md`, `LICENSE`, and `docs/testing/`, `docs/guides/` do not exist. `project.md` acts as a README substitute; `docs/backend/SECURITY.md` exists but not root `SECURITY.md`. `Cargo.toml` declares `license = "MIT OR Apache-2.0"` with no LICENSE files (§14: "do not invent or select a license without documenting the decision" — the dual license is declared in metadata only, undocumented as a decision). | `ls` of repo root and `docs/` | **Medium** | Project docs | Create the six missing artifacts with real content before any release work | Neither (Phase 10 work) but blocks Phase 12 release gates |
| **F-09** | **Baseline exact match** (see §1) — no divergence in headline numbers; the 28-doctest limitation is honestly described everywhere it appears. | §1 | **Info** | — | — | — |
| **F-10** | Phase 8 crate test total is now 248 (19 harnesses) vs "247" claimed at Phase 8 time — +1 drift, consistent with later minor test additions; no failures. | Local per-crate run | **Info** | — | — | — |
| **F-11** | **Frozen-stage verification: PASS with one documented exception (no silent edits).** `compiler/nexa-parser`, `compiler/nexa-sema`, `compiler/nexa-hir` are **content-identical** (43/43 blobs equal) between `f275d5a` (post-9E, base of 9D–9J) and HEAD — matching closure §15. Extending the window to the Part-4 merge finds: `nexa-hir/src/lower.rs` edited **once** in 9B.5b (documented, approved exception: `ui::spawn`→`ui::__spawn(__ctx, f)`, UI_LANGUAGE §7.4 / ADR-0022, comment in-tree), plus **test/fixture-only** edits (9B.6a-spec Q3 empty-pager guard `page_count > 0 && …` in `ui_pro.rs`, `ui_semantic.rs`, `v13_pager_*.nx`). All disclosed in the reports. | GitHub tree comparison at `f275d5a`, `a6a5101e` (PR #14 merge), HEAD; content diffs of `lower.rs`/test files | **Info (pass)** | — | — | — |
| **F-12** | Flaky `nexa-http` test (`tests/server.rs::concurrent_clients_are_all_served`, documented 1-in-4 flake in 9B.1e-impl-a: `left: 79 / right: 80`) **did not reproduce** in this audit (0 failures in 11 runs incl. the full-suite run). It remains a documented reliability debt (timing-sensitive). | 11 local runs | **Low** | `runtime/nexa-http` | Stress-run under load; consider deterministic accounting or retry-on-race policy | Neither |
| **F-13** | Honesty discipline evidence (positive): 9B.1e-impl-a records a prerequisite-input discrepancy (named report `PHASE_09_9B1E_IMPL_REPORT.md` and commit `d3a81855` do not exist) instead of papering over it; 9B.1d-cleanup stopped at a documented STOP rule (`BLOCKED`) rather than forcing a fix into frozen stages; adapter registry self-reports `designed`/`experimental`/`verified` truthfully. | `reports/PHASE_09_9B1E_IMPL_A_REPORT.md` §3, `PHASE_09_9B1D_CLEANUP_REPORT.md`, `nexa adapter list adapters --verify` | **Info (pass)** | — | — | — |
| **F-14** | Master prompt stored at `docs/NEXA_MASTER_PROMPTS.md` instead of the specified `docs/project/NEXA_MASTER_PROMPTS.md`. | Repo tree | **Low** | Docs | Relocate or record the deviation formally | Neither |
| **F-15** | `android-9g.yml` uses deprecated action versions (`actions/setup-java@v4`; Node-20-based actions forced onto Node 24 with deprecation notices on the observed runs). | Run 50539572343 annotations | **Low** | CI | Bump actions when touching the workflow | Neither |
| **F-16** | Vendored `rustybuzz` emits one dead-code warning (`hb_set_digest_ext::full`) under 1.97.0; harmless, but would break a workspace-wide `-D warnings` if applied to vendor (current clippy job scopes `-D warnings` to the workspace incl. path deps — see F-04). | Build log | **Info** | Vendor | — | — |

---

## 3. Claim audit (advertised feature vs real state)

Classification vocabulary per Contract §3: **Implemented** / **Documented
limitation** / **Prototype** / **Mocked** / **Planned** / **Blocked**.
Evidence column shows what this audit executed or inspected (V = verified in
this session; R = reports + tests observed passing in the aggregate run).

| Advertised feature (source) | Classification | Evidence / boundary |
|---|---|---|
| Compact + Pro parsers, AST, error recovery (P3) | **Implemented** | V: `nexa parse`/`nexa tokens` work; parser tests in the 910; dual-surface examples parse (V) |
| Sema, type checker, ownership model MVP (P4) | **Implemented** (bounded) | R: sema suites green; `OWNERSHIP_IMPLEMENTATION.md` boundaries documented |
| HIR/MIR, Backend-0 strict C11 native compilation (P5) | **Implemented** | V: `nexa run examples/native/03_structs_enums_generics.nx` executes natively; smoke project builds a real binary via system cc |
| Build system, CLI, package manifest, cache, reproducible mode (P6) | **Implemented** | V: `nexa new → check → build --locked → test` all pass; `--help` matches `docs/tooling/CLI.md` |
| C ABI interop, binding generation, NIDL, adapter engine (P7) | **Implemented** for the verified surface | V: `examples/interop/mathkit/run.sh --check` → **ALL INTEROP CHECKS PASSED** (C→Nexa, Nexa→C, Python ctypes, Node N-API, contract compat); `nexa nidl check` passes |
| Framework adapters (7 manifests) | **1 Verified** (c-abi), **1 Prototype** (python-embedded `experimental`), **5 Planned** (android-jni, flutter, kotlin-jvm, react-native, wasm-plugin-host all `designed`) | V: `nexa adapter list adapters --verify` — statuses self-reported honestly; matches `docs/interop/LANGUAGE_SUPPORT_MATRIX.md` boundaries |
| Runtime core, async executor, net, TLS, HTTP, DB(SQLite), platform profiles (P8) | **Implemented** with **documented limitations** | V: 248/0 tests; ADR-0016 deviations (no epoll reactor, no `derive(JsonCodec)`, no TLS termination inside HTTP server, no container packaging, direct SQLite FFI) explicitly recorded |
| Backend sample service (`nexa-server` notes service) | **Implemented** (sample scope) | R: real process + real SQLite + SIGTERM tests in the 910; no claim beyond the sample |
| UI language + component model (9A) | **Implemented** (subset) | R+V: Compact/Pro UI parsers, sema, HIR fixtures V-01..V-13, e2e V-01 in the 910 |
| Reactive state/hooks/handlers/`ui::run` (9B) | **Implemented** with **documented limitations** | R: op-by-op Copy/ownership boundaries (E0920 gates), provisional `ui::run`, arena lifetimes — all in `KNOWN_LIMITATIONS.md` |
| Layout engine (9C, integer `LU`) | **Implemented** (host-verified) | R: deterministic fixed-point; cross-host parity **unverified** (documented) |
| Scene/DisplayList/hit-test/Renderer (9D) | **Implemented** (structural) | R: 9/9 render tests; **no pixel output claimed** |
| Text pipeline, themes, Semantics IR (9E) | **Implemented** with **documented limitations** | R: bundled 10 Noto faces + rustybuzz; no platform fonts, no image decode, no emoji/CJK (OQ-TXT-03), theme values placeholders; cross-host text parity **unverified** |
| Navigation + animation (9F) | **Implemented** (deterministic subset) | R: `nav::tests` green |
| Android integration (9G) | **Partial** — code complete (lifecycle map, manifest/Gradle generators, CI workflow) / **verification Blocked-or-Failing** | V: generators tested (`android::tests` in the 910); observed CI runs fail (F-02); no APK ever built/signed/launched |
| iOS/desktop/web plan (9H) | **Planned** (design-only, correctly labeled) | `docs/ui/IOS_AND_OTHER_PLATFORMS.md` |
| Mobile application MVP (9I) | **Prototype** (headless e2e) — explicitly **not** a device app | V: `examples/mobile_mvp_9i/` = README + `tests/mobile_mvp_9i.rs` (1 passing e2e test); network leg is an **injected-completion fixture** (honestly labeled, not mocked-as-real) |
| Perf measurements (9J) | **Implemented** (host-only methodology) | R: release numbers recorded with method; device FPS/APK size **Blocked** (OQ-3) |
| Preview: TUI/SVG/web viewer (Phase 10) | **Planned** — correctly not started | No preview crates exist; Phase 9 reports say "not started" |
| Studio, LSP, agent API (Phase 10–11) | **Planned** | Same |
| Package manager (local) / registry | **Implemented** (local packages) / registry **Planned** | V: smoke flow creates/locks/builds a package |
| Real Android app on verified environment (Phase 9 mandatory criterion) | **Blocked** (OQ-3 + F-02) | Closure `INCOMPLETE` — correct |
| Doctest execution | **Blocked** (environment: no `rustdoc` in PyPI wheel) | V: 28 targets fail to launch, cause confirmed |
| Cross-host pixel/bit parity, WCAG/VPAT claims | **Documented non-claims** | Correctly absent (ACCESSIBILITY.md §12, 9E non-claims) |

No feature was found **mislabelled** (no prototype presented as production; no
mock described as real integration). The strongest claim in the tree — Phase 9
closure `INCOMPLETE` — is the honest one.

---

## 4. Blockers & open-items inventory

### 4.1 Android / platform

| ID | Item | Evidence | Severity | Owner | Next action | Blocks |
|---|---|---|---|---|---|---|
| **OQ-3** | **RESOLVED 2026-12-19** — Android SDK/NDK/emulator/run verified (was: unavailable / CI unverified / observed failing per F-02) | CI runs **50591046306** (push) / **50591050127** (pull_request) / **50591996320** at `d448ed5`/`f65ee4a`: debug APK built from the 9G generators + NDK r28 + Gradle (artifact `nexa-verify-apk`, 5,585,338 B), API 35 x86_64 emulator install → launch → process alive → `NEXA_UI_OK` on-device engine marker (artifact `nexa-verify-evidence`, 719,406 B); plus **owner-reported manual physical-device install (2026-12-19)** — human verification, **not** automated CI. Detail: `reports/PHASE_09_9G_VERIFY_REPORT.md` §5.4, `reports/PHASE_09_CLOSURE_UPDATE_REPORT.md` | resolved | Platform/CI | Closed. Exp 9A **measurements** (bridge overhead, `.so` size, RTL shaping; NDK r30) remain unexecuted — recorded limitation, not a Phase 9 gate | **Unblocked** — Phase 9 closure applied (`reports/PHASE_09_REPORT.md`) |
| OQ-PLAT-01..03 | iOS/macOS runner, Xcode toolchain absent; desktop/web renderers unproven | 9H design report | Medium | Platform | macOS runner when authorized | iOS scope only |
| 9G partial | APK/AAB packaging, signing flow, TalkBack a11y never exercised | Closure §8 | High | Platform | Depends on OQ-3 | Phase 9 criterion |

### 4.2 UI open questions (register: `docs/ui/*`, `STATE_MODEL.md` §13, 9B0 §8)

| ID | Item | Status / resolver | Blocks Phase 10? |
|---|---|---|---|
| OQ-UI-19 | Memoized derived state: language member, library type, or deferred? | OPEN (tied to OQ-UI-3); resolver: language decision + profiling | No |
| OQ-UI-20 | First-class async state beyond enum-backed slots/scoped tasks? | OPEN; resolver: 9B.5 sample evidence + cancellation/error design | No |
| OQ-UI-21 | Exact `ui::run` type, blocking behavior, root multiplicity, shutdown | OPEN (provisional runner shipped in 9B.4); resolver: 9G/Phase 10 host integration | Partly (preview hosts want the final runner API) |
| OQ-UI-22 | State-inspector transport + authorization model | OPEN; resolver: Phase 10 Agent/Studio security design | No (schema is fixed, transport is Phase 10 work) |
| OQ-UI-23 | Fixture value encoding + keyed-instance selectors | OPEN; resolver: Phase 10 preview codec design | No |
| OQ-UI-18 | Interior-mutable state payloads | **Resolved** (rejected, 9B.1e-impl-b) | — |

### 4.3 Layout / rendering / text / gfx (register: `LAYOUT_ENGINE.md`, `RENDERING_ARCHITECTURE.md` §13, `GRAPHICS_TYPOGRAPHY.md`)

| Group | Resolved | Open (per closure §12) | Blocks Phase 10? |
|---|---|---|---|
| OQ-LAY | 01 (metrics source), 02 (host draws measured runs) | 03, 04, 06–08, 10–14 (scroll axis/offset ownership, flex defaults, intrinsic sizing for Button/TextField/Image, Spacer extent…) | Partly — scroll/flex defaults needed for faithful preview of such widgets; structural preview fine |
| OQ-RND | 01 (runtime theme table; no source style syntax — deferral documented), 02/03/06/08/09 (Semantics IR model) | 04 (which leaves are native), 05 (`TextField` value ordering), 07 (scroll↔layout loop), 10 | No for TUI/SVG structural preview |
| OQ-TXT | 01 (measurement log), 02 (vendored rustybuzz — ADR-0028) | 03 (emoji/CJK faces absent), 04/05 (font-stack follow-ups) | No |
| OQ-GFX | — | 02 (custom theme loading), 03 (image decoding), 04 (vector runtime draw) | No |
| OQ-NAV / OQ-ANI | — | NAV-01..06, ANI-01..04 (deep-linking, transition edge cases, timing details) | No |

### 4.4 Core compiler debts (owner: compiler Core sema/HIR/MIR — all require explicit frozen-stage approval)

| Debt | Evidence | Severity | Current mitigation | Blocks |
|---|---|---|---|---|
| **Non-Copy enum double-free** (match binding/ownership lowering), incl. confirmed **builtin `Option<String>`/`Result<String,_>` soundness gap** | ASan reproduction in `PHASE_09_9B1D_CLEANUP_REPORT.md` (7+ probe shapes double-free; wildcard/partial matches leak); `PHASE_09_9B1D_OPTION_RESULT_PROBE.md` | **High** (memory unsoundness in generated code for affected shapes) | Codegen-side `E0920` declaration gate + State structural gate (temporary workaround w/ expiration condition in `KNOWN_LIMITATIONS.md`) | Any "sound ownership" claim; full non-Copy enum support; 9B.1g |
| **Partial-move double-free** (drop-flag defect) | `PHASE_09_9B1E_IMPL_A_REPORT.md` §4.6; KNOWN_LIMITATIONS | **High** | Codegen rejects partial moves into `set`/`replace` (E0920) | Non-Copy State ops for projected-field moves |
| **Reassignment leak** (assign to initialized owned local) | KNOWN_LIMITATIONS; 9B.1 family | Medium | Rejection/gates | 9B.1g (`State::update` non-Copy) |
| **`.clone()` E0801** (ordinary `String`/`Vec`/struct `.clone()` rejected at MIR lowering) | KNOWN_LIMITATIONS (get_clone section) | Medium | `get_clone` uses generated `nx_clone_*` glue instead | Natural clone ergonomics |
| **Owned-event temporary leak** (generated closure bodies don't consume moved args) | KNOWN_LIMITATIONS ("the fifth Core debt"); 9B.2-impl-b ASan finding | Medium | Dispatch drops discarded values; the leak remains for generated closures | Leak-free UI event claim |
| **9B.1g — Core reassignment (non-Copy `State::update`)** | `KNOWN_LIMITATIONS.md` ("`update` remains Copy-only pending 9B.1g"); 9B.1d report | Medium | `update` is Copy-only (E0920 on others) | Feature completeness of state ops |
| **E0412-in-codegen-only** (borrow-across-element-sites check lives in the C emitter, not sema) | KNOWN_LIMITATIONS 9B.6a-spec Q1; ADR-0021 | Low-Medium | Check runs in `CEmitter`; sema element-site check is the target (frozen) | Diagnostic quality (rejects late); freeze means fix needs approval |
| **Node-holding `take` types** (struct wrapping `Vec<ui::Node>`, `Option<ui::Node>` not registered as composed children) | KNOWN_LIMITATIONS 9B.6a-pin | Low | Behavior falls back to parent re-render; no leak/UAF observed in probe | §5.1 composed-child guarantee for those shapes |
| **Pending-future gap (9B.6b)** — every Nexa-source `await` completes on first poll | KNOWN_LIMITATIONS; 9I honest boundary | Medium | Samples use injected-completion fixtures | Real suspending network/IO in Nexa source; OQ-UI-20 |
| **`Handler::new_async` gate** (E0801 "requires nxr-async") | KNOWN_LIMITATIONS | Low | Deliberate profile gate | Async handler ergonomics |
| **Formatting diffs** (91 rustfmt headers) **+ fmt metadata breakage** (F-03) | 9C-impl fmt row; local repro | Medium | None (gate red) | Green CI |
| **Flaky `nexa-http` concurrency test** | 9B.1e-impl-a; not reproduced in audit (F-12) | Low | None | Test-suite determinism |
| **28 rustdoc-limited doctest targets** | Cause verified (F-09) | Accepted env limitation | ADR-0017: doc-tests run where rustdoc exists (CI gate designed but broken — F-01) | Nothing (accepted) |
| **9B1E prerequisite discrepancy** (named report/commit don't exist) | `PHASE_09_9B1E_IMPL_A_REPORT.md` §3 | Low | Recorded honestly at the time | Provenance clarity only |

### 4.5 New blockers found by this audit

F-01..F-05 (see §2) are the net-new items: **CI validity (F-01), Android CI failure (F-02), and three red gates (F-03/04/05)**. They are housekeeping blockers for *verification*, not for Phase 10 engineering scope.

---

## 5. Contract conformance results

| Contract rule | Result | Notes |
|---|---|---|
| §2 Honesty / issue resolution | **PASS** | No fake completions found; workarounds carry expiration conditions (e.g. enum gate); discrepancies recorded (F-13); scope-bounded claims throughout |
| §3 No fake completion / status labels | **PASS with F-06 note** | "designed"/"experimental"/"verified" used truthfully; occasional §3-discouraged "complete" qualified by scope ("complete for the verified surface") |
| §8 Testing discipline | **PASS** | Negative tests present (E0920/E0412/E0801 suites); deterministic where practical; env-dependent limits recorded (doctests, device) |
| §9 Git discipline | **PASS (as observable)** | 44 focused PRs (#1–#44) with feature branches `arena/*` → `main` merges; no secrets in tree (see §5.1); shallow clone prevents deeper local history checks (noted) |
| §10 CI/CD rules | **FAIL → F-01..F-05** | Workflows exist (2 of 8 recommended; "introduced when relevant" applies) but: invalid file (F-01), failing Android runs (F-02), red gates (F-03..05). The rule "do not claim a workflow is active until it has actually run" is technically respected by reports ("committed / run unverified"), but the repo currently has **no functioning CI**. Least-privilege `permissions: contents: read` ✓; actions not SHA-pinned (allowed "where practical") |
| §11 Security / §9 secrets & signing | **PASS** | No credentials/keys/tokens in tracked files (pattern scan clean); no `.env`/`.pem`/keystore tracked; signing wired only via `NEXA_KEYSTORE_PATH`/`NEXA_KEYSTORE_PASSWORD` env refs in generated Gradle (9G) |
| §14 Documentation set | **FAIL → F-08** (plus F-14) | Six root artifacts + 2 doc dirs missing |
| §15 Status vocabulary | **FAIL → F-06** | P8/P9 compliant; P1–P7 not |
| Part V report format | **FAIL → F-07** | All phases deviate to some degree |
| Frozen stages (parser/sema/HIR) | **PASS → F-11** | Content-verified; one documented 9B.5b exception; no silent edits |
| Part VI definition of done | **Mixed** | Per-feature DoD mostly holds (spec+impl+tests+limitations); CI-validation clause of DoD currently unmet (F-01..05) |

### 5.1 Secrets/signing scan (executed)

- Pattern scan (private keys, AWS-style IDs, hardcoded key/password/secret assignments) over all tracked files: **clean**.
- `git ls-files` for `*.env|*.pem|*.key|*.p12|*.jks|*keystore*|credentials`: **none**.
- Signing references: `runtime/nexa-ui/src/android/project.rs` emits Gradle reading `NEXA_KEYSTORE_PATH`/`NEXA_KEYSTORE_PASSWORD` from the environment; `android/tests.rs` asserts the env indirection. Matches closure §10 claim.

### 5.2 CI: committed-workflow vs observed-run ledger

| Workflow | Committed | Observed runs (this audit) | Latest state |
|---|---|---|---|
| `.github/workflows/ci.yml` | Yes (jobs: docs+spikes, toolchain-gate 1.100.1, MSRV 1.97, interop-mathkit, android-exp-9a manual) | 124 runs; last success 2026-12-17T08:13; **88+ consecutive failures** since `7228214614` (0s, zero jobs — invalid file) | **Broken (F-01)** |
| `.github/workflows/android-9g.yml` | Yes (JDK 17, SDK API 35, NDK 28.0.12433566, Rust 1.97.0 + 2 Android targets, `cargo check` ×2 + `android::tests`) | 4 runs, all `failure`, step 6 exit 101 (F-02) | **Failing** |
| Recommended Phase-01 set (compiler/interop/mobile/security/benchmark/docs/release.yml) | Not present | n/a | Not introduced (allowed "when relevant"; recorded here for the ledger) |

Local execution of the CI job contents (where possible without runners): spikes
✓, link check ✗ (F-05), build+test ✓ (F-09), clippy ✗ (F-04), fmt ✗ (F-03),
doctests ✗ (environment), package smoke ✓, adapter verify ✓, NIDL check ✓,
interop matrix ✓.

---

## 6. Divergence check (reports vs actual code/files)

| Spot-check | Report claim | Reality | Verdict |
|---|---|---|---|
| Headline test totals (closure §7) | 910/0/0, 75 harnesses, 28 doctests | Exactly so | Match |
| Frozen stages (closure §15) | Not modified in 9D–9J | Content-identical trees | Match |
| "CI committed / run unverified" (closure §8) | Runs not observable | Runs observable and failing (F-01/02) — claim was honest at cutoff, now outdated | **Upgraded by audit** |
| fmt "91 pre-existing diffs" (9C-impl) | Fails on drift | Still failing; additionally broken earlier (metadata, F-03) | Match + new detail |
| "clippy clean on every crate touched" (Phase 8, 12-17) | True at 12-17 | Now fails on 1.97 (F-04) — regression introduced after CI broke | Time-sliced truth; recorded |
| 9I "sample app" | MVP sample + e2e test | `examples/mobile_mvp_9i/` = README + test file only; honest labeling ("headless", "injected-completion fixture") | Match (scope is narrower than "app" but reports say so) |
| Adapter manifests | mixed statuses | exactly as self-reported | Match |
| CLI docs (CLI.md) | command surface | `nexa --help` + smoke flow match | Match |
| Test progression 891→910 | closure §7 | Consistent across 9G/9I/9J sub-reports and `--no-run` counts | Match |
| Phase 8 "247 Phase-8 tests" | Phase 8 §1 | 248 now | +1 drift (F-10) |
| 9B1E-A prerequisites | named inputs | Don't exist; report says so | Self-consistent honesty |

---

## 7. Phase 10 readiness verdict

**Verdict: PARTIALLY UNBLOCKED — Phase 10 headless work may proceed; Android/device-dependent work remains BLOCKED; CI restoration is a prerequisite for trustworthy Phase 10 merges.**

**Can proceed now, independent of Android / OQ-3:**
- TUI preview, SVG preview, and web-viewer core (Phase 10 workstreams) against
  the verified 9C `LayoutIr`, 9D `Scene`/`DisplayList`/`Renderer`, 9E
  text/theme/a11y, 9F `NavStack`/`AnimationClock` APIs.
- Studio core, agent/inspector API design (schema stable; OQ-UI-22 transport is
  itself Phase 10 work), project inspection, docs, examples.
- Compiler-adjacent Phase 11+ groundwork that does not touch frozen stages.
- **First recommended task of Phase 10: fix F-01 (invalid workflow), then
  F-03/F-04/F-05 gates — otherwise Phase 10 lands with zero CI verification,
  exactly as 9B.5b–9J did.**

**Remains blocked / out of reach until OQ-3 (and F-02) resolve:**
- Device-accurate Android preview, APK/AAB packaging verification, signing
  verification, TalkBack/VoiceOver checks, physical-device perf (FPS/memory/APK
  size), cross-host layout/text bit-parity (NFR-LAY-01/01b).
- iOS anything (OQ-PLAT-01).

**Remains blocked on Core debts (separate, explicit approval required):**
- Non-Copy enum/`State::update` upgrades (9B.1g + enum double-free family),
  E0412 sema-site check, `.clone()` ergonomics, leak-free generated event
  closures.

**Explicitly not claimed:** Phase 9 `INCOMPLETE` status stands; nothing in this
audit resolves any OQ or Core debt; no Phase 10 work was started.

---

## 8. Reproduction instructions

```bash
# Toolchain (as provisioned in this audit)
export PATH=/tmp/arena-rust-installed/prefix/bin:$PATH CARGO_HOME=/tmp/cargo-home
export CARGO_NET_OFFLINE=true

# Baseline
cargo build --workspace --locked --offline
cargo test --workspace --offline --no-fail-fast   # expect 910/0/0; 28 doctest launch failures
cargo test --workspace --offline --no-run | grep -c Executable   # 75

# Gates (observed state)
cargo fmt --all -- --check                        # exit 1 (F-03)
cargo clippy --workspace --all-targets --offline -- -D warnings   # exit 101 (F-04)

# Functional spot-checks
./target/debug/nexa new /tmp/smoke && (cd /tmp/smoke && <repo>/target/debug/nexa check && <repo>/target/debug/nexa build --locked && <repo>/target/debug/nexa test)
./examples/interop/mathkit/run.sh --check         # ALL INTEROP CHECKS PASSED
./target/debug/nexa adapter list adapters --verify
./target/debug/nexa nidl check examples/interop/mathkit/mathkit.nidl

# CI observation (requires GitHub access)
gh api repos/mkl745/Nexa/actions/workflows/ci.yml/runs | head
gh run view 50539572343        # android-9g failure at "Cross-check nexa-ui for Android ABIs"
```

## 9. Final honest assessment

The repository is in substantially better shape than the average handoff: the
headline numbers reproduce exactly, the honesty policy is visibly honored
(INCOMPLETE closure, expired-condition workarounds, self-reported adapter
statuses, recorded prerequisite discrepancies), frozen stages were held, and
the pure-Rust UI stack + interop + runtime slices genuinely work. The serious
problem this audit adds to the record is **verification infrastructure decay**:
CI has not validated anything since 2026-12-17 because of a one-character
workflow bug (a dotted job id), the Android workflow is red on every observed
run, and three local gates (fmt/clippy/links) are currently red as well. Phase
10 can be built, but it should not be merged until F-01..F-05 are cleared — and
Phase 9 must remain `INCOMPLETE` until the Android criterion is met on a real,
green run.

— End of audit. No source, spec, ADR, or runtime code was modified; this file
and `reports/PHASE_09_CONSOLIDATED.md` are the only artifacts of this session.

---

## Addendum (2026-12-19/20) — finding statuses after Hygiene Fixes 1–2, 9G-verify, and the Closure Update

Dated addendum per the Phase 09 Closure Update task; where it differs from the
snapshot tables/paragraphs above, **this addendum supersedes them** (the
snapshot is preserved as the 2026-12-19 audit record). Evidence of record:
`reports/HYGIENE_FIX_REPORT.md`, `reports/HYGIENE_FIX_2_REPORT.md`,
`reports/PHASE_09_9G_VERIFY_REPORT.md`, `reports/PHASE_09_CLOSURE_UPDATE_REPORT.md`.

| ID | Status now | Evidence (commits / runs) |
|---|---|---|
| **F-01** (invalid job id `msrv-floor-1.97`) | **RESOLVED** | `bb1d920` (job id → `msrv-floor-1-97`) + `a2655f1` (MSRV channel forced past the toolchain-file override); all jobs schedule and execute in every observed run since (first: 50543242553 / 50543247246) |
| **F-02** (android-9g.yml observed failing, 4/4 at the cross-check step) | **RESOLVED** | `0a3d1a3` (cross-check targets the active toolchain) → `b6d0ef8` (APK build path) → `d448ed5` (emulator run path): runs **50591046306 / 50591050127 / 50591996320** green including the emulator-verify jobs (156105477714 / 156105518376). See §4.1 OQ-3 |
| **F-03** (fmt gate red on vendor/frozen code; 91 stale diffs) | **RESOLVED (policy applied)** | `bb51eea` (prune vendored `libm` workspace members) + `85849c4` (rustfmt first-party non-frozen crates) + `b80118c` (scoped fmt gate: first-party non-frozen crates only; `vendor/**` + frozen crates excluded and record-only — policy in `docs/release/KNOWN_LIMITATIONS.md` "CI fmt gate scope") |
| **F-04** (`clippy::large_enum_variant` ×5 in nexa-ast + downstream lints) | **RESOLVED (documented exception)** | `5243fd3` (5 documented `allow`s with F-04b carry-over comments — boxing is impossible while the payloads cross frozen stages) + `135bb7e` (all remaining non-frozen lints cleared, `-D warnings` clean there); the audit's frozen remainder (7 lints) was closed by the narrow, documented freeze exception `4540534` (ADR-0030) |
| **F-05** (docs link check fails on `vendor/**`) | **RESOLVED** | `52f8f0b` (link check skips `vendor/` and `target/`, written reason in the workflow); Docs job observed green from runs 50545530282 / 50545534178 (`60dcceb`) onward |
| **F-08** (missing root docs; license undecided) | **RESOLVED** | `60dcceb` — root `README.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `SECURITY.md`, `LICENSE`/`LICENSE-MIT`/`LICENSE-APACHE` + `docs/testing/` + `docs/guides/` added. **License decision: dual `MIT OR Apache-2.0`, recorded in `CHANGELOG.md`** (preserved per the Closure Update constraint) |
| **OQ-3** (Android SDK/NDK/emulator unavailable; CI run unverified) | **RESOLVED 2026-12-19** | §4.1 row (updated by the Closure Update): runs 50591046306 / 50591050127 / 50591996320 (debug APK artifact 5,585,338 B; API 35 x86_64 emulator; `NEXA_UI_OK` on-device marker; evidence artifact 719,406 B) + **owner-reported manual physical-device install** (human verification, **not** automated CI). Exp 9A *measurements* remain unexecuted — an explicit follow-up, not a Phase 9 gate |

**Remaining known items (honest, post-closure):**

1. **Frozen-clippy policy — standing policy, not an open defect.** ADR-0030
   records the narrow freeze exception behind `4540534` (the 7 lint sites are
   closed). The policy stands: any **new** clippy warning in a frozen crate is
   a STOP/BLOCKED condition, and `cargo fmt --all -- --check` remains
   record-only (256 diffs: 223 vendor + 33 frozen) while the scoped gate is
   the enforced one. When the freeze lifts: format the 3 frozen crates,
   re-include them in the gate, and apply the F-04b boxing carry-overs.
2. **Pre-existing `nexa-http` flakes — both root-caused and FIXED
   2026-12-20** (Closure Update step 4 + follow-up):
   (a) `the_per_connection_request_cap_is_enforced`
   (`runtime/nexa-http/tests/reliability.rs:260`; 4 CI flakes `left: 2,
   right: 3` at runs 50587197567 / 50588323441 / 50591992939 / 50595413133;
   never locally reproducible 0/60 pre-fix). Root cause: one `read(512)` per
   request vs the server's two-write responses (boundary straddling orphans
   bytes and desynchronises the served count). Fixed test-side
   (`read_one_response` helper; both assertions unchanged); 40/40 stress.
   (b) `concurrent_clients_are_all_served`
   (`runtime/nexa-http/tests/server.rs:372`; historical stress observation +
   CI run 50596095833 `left: 78/79, right: 80`). Root cause: the test
   asserted the server-side teardown counter `stats.completed` immediately
   after client threads joined, racing worker teardown (all 80 requests were
   served and counted). Reproduced 3/60 under parallel-suite stress; fixed
   test-side with a bounded settle-wait before the unchanged exact assertion
   (60/60 in the reproducing config + 30/30 under load). Full suite
   913/0/0. Neither history erased — run ids retained in
   `docs/testing/TESTING.md` and closure report §6.
3. **Phase 9 status:** the closing paragraph above ("Phase 9 must remain
   `INCOMPLETE` until the Android criterion is met on a real, green run") is
   now satisfied and superseded: the Android criterion IS met on real, green
   runs (rows above). Phase 9 is closed **`PASSED_WITH_DOCUMENTED_LIMITATIONS`**
   — the documented limitations (§11 of `reports/PHASE_09_REPORT.md`: no
   on-screen pixel host renderer until Phase 10; emulator-only automated CI;
   no CI-observed arm64 execution evidence; no TalkBack; no release signing;
   Exp 9A measurements) are exactly what withholds plain `PASSED`.
4. **F-06 / F-07 / F-09** were not re-assessed in this task; the snapshot
   rows above remain their record (repo-level/CI-content findings, none a
   Phase 9 gate).
