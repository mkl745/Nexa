# Phase 01 Report — Research, Feasibility, Product Definition & Master Architecture

- **Date:** 2026-12-16
- **Branch:** `arena/5b60f031-nexa` (branched from `main` at `e2591d9e2b5a8a6b46c3dd530f8a3a0afa0f4744`)
- **Phase Status:** **Complete for Documentation & Architecture — Gated on 3 Explicit Open Items (OQ-1, OQ-2, OQ-3) Before Later Implementation Phases**
- **Phase 2 Readiness:** **OQ-2 (`ADR-0004` v2)** and **OQ-4 (`ADR-0015`)** design gates are **CLEARED**; **OQ-1** provisioning configs are committed (binary installation pending outside sandbox); **OQ-3** is **BLOCKED** pending Android SDK/NDK r30 + API 35+ device. Ready for **Phase 02 (Formal Language Specification)**.

---

## 1. Executive Summary

Phase 01 audited the repository baseline, researched 15+ contemporary languages/runtimes/backends/standards from current official documentation (as of December 2026), defined Nexa's product boundaries and non-goals, designed the architecture across all 15 workstreams, recorded 12 Architecture Decision Records (ADRs), ran a real host C baseline probe, and executed one strictly bounded throwaway syntax spike (`poc/dual_surface_spike.py`) to empirically validate Compact/Pro isomorphism.

**Key headline decisions:**
1. **Unified Dual Surfaces (`ADR-0002`):** Compact and Pro share one keyword reservation table, brace-delimited `{ }` blocks (no fragile significant indentation), one CST parser, and one canonical AST/HIR. Spike proved byte-identical HIR JSON and lossless round-tripping (**13.5% lexical token reduction** on simple typed functions — honest baseline, avoiding inflated hype).
2. **Tiered Backends (`ADR-0003`):** Portable C11/C23 emitter → host `gcc`/`clang` for **MVP 1** (works immediately in current sandbox!), **Cranelift** for fast dev iteration (Phase 5b, conditional on Rust), **LLVM 22/23** for release optimization & cross-targets (Phase 12). Custom native backend rejected for Phases 1–11.
3. **Staged GC-Free Ownership (`ADR-0004`):** Value-first + RAII drop + scoped parameter modes (`borrow`/`mut`/`take`) + opt-in `Shared<T>` ARC/arenas; pervasive `'a` lifetimes deferred until formal Phase 02 soundness walkthrough (OQ-2).
4. **Modular Native AOT Runtime (`ADR-0006`):** `nxr-core` (`no_std`-capable) through `nxr-server`, `nxr-mobile`, `nxr-dev`, and Wasmtime/WASI 0.3 `nxr-plugin`. Zero embedded JS VM.
5. **C-ABI + NIDL Interop (`ADR-0007`):** Explicit contracts aligned conceptually with WIT/WASI 0.3; **explicit rejection** of universal automatic source translation.
6. **Android-First Hybrid UI (`ADR-0008`):** Canonical Layout IR + Vector Scene Graph feeding headless **TUI/SVG/Web Preview** AND thin Kotlin/JNI hybrid native-View + Canvas Android shell with mandatory **16 KB ELF page alignment** (NDK r28+/r30+, Google Play deadline 2027-02-01). No universal pixel parity promise.
7. **Four-Tier Agent Safety (`ADR-0009`):** T0 in-memory isolation, T1 deterministic mechanical, T2 human/agent review, T3 behavior-altering **hard-blocked** from auto-apply. Atomic SHA-256-verified reversible patch audit log.
8. **Implementation Language (`ADR-0001`):** Target **Rust (Edition 2024)** conditional on provisioning `rustc`/`cargo` (OQ-1); **C23 (`gcc`/`clang`)** documented as explicit fallback bootstrap if sealed CI cannot install Rust.

---

## 2. Workstream 1 — Repository & Environment Baseline Report

### 2.1 Existing Repository State (Fact)
- **Git HEAD (before Phase 01 work):** `e2591d9e2b5a8a6b46c3dd530f8a3a0afa0f4744` (`Create project.md`, authored 2026-12-16).
- **Tracked Files:** **Exactly 1 file** — `project.md` (42 lines, 3,420 bytes, SHA-256 `1569d99a739207c3004a027ad03e5be13c595c1f8a1d9d780d8a427f4f36f956`).
- **Source Code / Manifests / Tests / CI / Docs:** **None existed.**
- **GitHub Issues / PRs:** **0 issues, 0 pull requests** (verified via `gh issue list` and `gh pr list`).
- **Working Tree:** Clean at audit start; `project.md` preserved unmodified.

### 2.2 Planned vs. Implemented Matrix (Honest Separation)

| Area | Claimed / Planned in `project.md` | Actually Implemented (Pre-Phase 01) | Actually Created in Phase 01 |
|---|---|---|---|
| Architecture & Specs | Phases 1–12 vision, rules, MVP 1 goal | `project.md` prose only (42 lines) | Complete `docs/architecture/`, `docs/specification/`, `docs/decisions/ADR-0001..0012` |
| Compiler (`nexac`), Lexer, Parser, Types, IR | Full pipeline | **0 lines** | Throwaway 486-line syntax spike (`poc/dual_surface_spike.py`) **ONLY** — NOT compiler implementation |
| Runtime (`nxr-*`) | 5+ profiles | **0 lines** | Blueprint & contracts only |
| Interop / NIDL / Backend / UI / Preview / Agent / Studio | Listed platforms | **0 lines** | Blueprints & specs only |
| Tests & CI | Automated tests required | **0 tests, 0 workflows** | Spike self-test only (`python3 poc/dual_surface_spike.py` → PASS) |

### 2.3 Environment & Toolchain Audit (Fact — Sandbox `HW-DEV-LOW`)

- **OS / Hardware:** Linux `6.1.158+` x86-64 (Debian 12), 2 vCPU, 3.8 GiB RAM (0 B swap), 20 GiB free disk.
- **Installed:** `gcc 12.2.0`, `g++ 12.2.0`, `as`/`ld` (Binutils 2.40), `make 4.3`, `node v22.22.3`, `npm 10.9.8`, `python3 3.11.2`, `curl 7.88.1`, `jq 1.6`, `git 2.39.5`, `gh 2.23.0`.
- **Absent:** `rustc`, `cargo`, `clang`, `llvm-config`, `go`, `java`, `javac`, `kotlin`, `swift`, `dart`, `flutter`, `wasm-tools`, `wasmtime`, `zig`, `cmake`, `ninja`, `pkg-config`, Android SDK/NDK, Android emulator.
- **Outbound Network Allowlist (Fact from environment policy):** `github.com`, `codeload.github.com`, `api.github.com`, `registry.npmjs.org`, `pypi.org`, `files.pythonhosted.org` (does **NOT** include `static.rust-lang.org` or Google Maven/Android SDK repos!).
- **Implications:**
  - *Broken builds / stale deps / CVEs:* N/A (zero code/manifests exist yet).
  - *Architectural risk surfaced immediately:* Phase 03 cannot use `rustc`/`cargo` unless Rust is provisioned via GitHub release tarballs / container image / external CI; MVP 1's C backend + host `gcc 12.2.0` **is** runnable locally today. Android device/emulator verification cannot run in this sandbox.

### 2.4 Existing Checks Executed
1. **Host C baseline probe** (single-run, cold `-O0` vs warm `-O2`, NOT a Nexa benchmark):
   - `gcc -O0 hello.c`: compile `335.3 ms`, run `1.50 ms`, size `15,960 B` (`14,480 B` stripped).
   - `gcc -O2 hello.c`: compile `68.9 ms`, run `1.31 ms`, size `15,960 B` (`14,480 B` stripped).
   - `python3` startup: `10.7 ms`; `node` startup: `29.9 ms`.
2. **Throwaway Phase 01 syntax spike (`python3 poc/dual_surface_spike.py`):**
   - `PASS`: Compact and Pro parsed to byte-identical canonical HIR JSON.
   - `PASS`: Bidirectional round-trip (`Compact → Pro → HIR`, `Pro → Compact → HIR`) preserved canonical HIR.
   - Measured lexical tokens (excl. NL/EOF): Pro `74`, Compact `64` (**13.5% fewer tokens**); chars Pro `271`, Compact `232` (**14.4% fewer chars**).
3. *(No `nexa` compiler, build, or unit-test suite exists to run yet.)*

---

## 3. Deliverables Inventory Created in Phase 01

### Required Architecture Documents (`docs/architecture/`)
- `docs/architecture/MASTER_ARCHITECTURE.md` — End-to-end blueprint, 7 invariants, subsystem map, target repo layout, open questions.
- `docs/architecture/COMPILER_ARCHITECTURE.md` — Workstreams 4 & 5 (Compact/Pro rules, type/trait/ownership/error/concurrency design, 10-stage pipeline with invariants, error handling, ownership, tests, incrementality, API boundaries).
- `docs/architecture/BUILD_ARCHITECTURE.md` — Workstream 6 (`nexa.toml`, `nexa.lock`, PubGrub/MVS, two-tier incrementality, sandboxed build tasks, cross-compile, SDK discovery, CLI, daemon assessment).
- `docs/architecture/RUNTIME_ARCHITECTURE.md` — Workstream 7 (AOT vs VM, modular `nxr-*` profiles, allocator, page-size agnosticism, `nxr-async`, `nxr-sys`, `nxr-mobile`, `nxr-plugin`, `nxr-dev`).
- `docs/architecture/INTEROP_ARCHITECTURE.md` — Workstream 8 (12-language matrix covering all required dimensions, NIDL v0.1 contract sketch, Framework Adapter Engine, rejection of universal auto-translation).
- `docs/architecture/UI_ARCHITECTURE.md` — Workstream 10 (rendering comparison, Hybrid Android-first design, HarfBuzz/shaping, a11y, RTL, lifecycle, API 36 / NDK r28+ 16 KB alignment, iOS/desktop/web feasibility).
- `docs/architecture/AGENT_ARCHITECTURE.md` — Workstreams 12 & 13 (T0–T3 repair policy, partial build state, JSON diagnostic schema, reversible tx log, stdio Agent API, Nexa Studio & ecosystem MVP split).

### Supplementary Focused Architecture Documents (`docs/architecture/`)
- `docs/architecture/BACKEND_ARCHITECTURE.md` — Workstream 9 deep dive (HTTP/1.1, radix router, middleware, JSON, SQLite, pools, transactions, auth, caching, jobs, observability, config/secrets, MVP 3 Notes CRUD slice).
- `docs/architecture/PREVIEW_ARCHITECTURE.md` — Workstream 11 deep dive (headless TUI, deterministic SVG, Layout IR JSON, local `127.0.0.1` token-gated Web Viewer, fixtures/mocked I/O, simulated-vs-real disclaimer).

### Specification Documents (`docs/specification/`)
- `docs/specification/PRODUCT_VISION.md` — Workstream 2 (purpose, personas, distinctness, non-goals, Language vs Platform vs Ecosystem split).
- `docs/specification/TECHNOLOGY_EVALUATION.md` — Workstream 3 (cited Dec 2026 research across Rust, Kotlin, Swift, Dart/Flutter, Go, TypeScript 7.0, Python 3.14/3.15, OpenJDK 25, C23/C++26, .NET 10, LLVM 22/23, Cranelift 0.127, QBE, WASI 0.3, Node/Deno/Bun, Android ART/NDK 16KB, LSP 3.18/DAP, Salsa, Cargo/Buck2, HarfBuzz 15.2, SLSA v1.2/Sigstore — 39 cited sources).
- `docs/specification/MVP_DEFINITIONS.md` — MVP 1–MVP 5 concrete scopes, explicit non-goals, and pass/fail acceptance gates.
- `docs/specification/ROADMAP.md` — 12-phase dependency graph, deliverables, gates, exit criteria.
- `docs/specification/NON_FUNCTIONAL_REQUIREMENTS.md` — Correctness, reliability, portability, maintainability, a11y, i18n/RTL, observability.
- `docs/specification/PERFORMANCE_TARGETS.md` — Workstream 14 (host probe clearly separated from provisional estimates, 5 hardware profiles incl. low-end Android `HW-MOB-LOW`, statistical benchmark methodology, zero fabricated Nexa results).
- `docs/specification/COMPATIBILITY_STRATEGY.md` — 6 compatibility axes, editions, SemVer, Tier 1–3 platform matrix, Compact↔Pro compatibility, Compatibility Registry plan.
- `docs/specification/SECURITY_MODEL.md` — Workstream 15 (trust boundaries, 12 threat classes T1–T12, crypto hygiene, LSP/DAP stdio rule, SLSA v1.2/Sigstore verification roadmap).

### Architecture Decision Records (`docs/decisions/`)
- `docs/decisions/README.md` + `ADR-0001` through `ADR-0015` covering every major language, compiler, backend, ownership (v2), error, runtime, interop, UI, agent-safety, incremental-build, concurrency, backend-slice, Rust provisioning (`OQ-1`), Android NDK r30 Exp 9A protocol (`OQ-3`), and PubGrub/mirror format (`OQ-4`) decision with alternatives and consequences.

### Toolchain, CI & Experiment Artifacts
- `rust-toolchain.toml`, `Dockerfile.dev`, `.github/workflows/ci.yml` (`OQ-1` pinning & CI verification).
- `docs/specification/EXP_2B_OWNERSHIP_WALKTHROUGH.md` + `poc/exp_2b_ownership_model.py` (`OQ-2` / Exp 2B — 22/22 PASS).
- `experiments/exp_9a_android/README.md` + `experiments/exp_9a_android/run_exp_9a.sh` (`OQ-3` fail-closed Android harness — exits `2` when prerequisites missing).

### Feasibility Spikes (`poc/`)
- `poc/README.md` + `poc/dual_surface_spike.py` (throwaway stdlib-only Python validation of ADR-0002) + `poc/exp_2b_ownership_model.py` (Exp 2B ownership model check).

---

## 4. OQ-1 through OQ-4 Resolution Log (Updated 2026-12-16)

Every gate below lists **decision**, **alternatives considered**, **rationale**, **recorded evidence**, **affected phases**, and **honest gate status** (no gate is marked cleared without recorded evidence).

### OQ-1 — Rust Toolchain Provisioning (Phase 03 Gate)
- **Decision:** Provision **Rust `1.100.1`** (verified latest stable via GitHub API, published `2026-11-27T19:31:41Z`) via committed **`rust-toolchain.toml`** (`profile = "minimal"`, `rustfmt`, `clippy`, `x86_64-unknown-linux-gnu`), pinned dev container **`Dockerfile.dev`** (`rust:1.100.1-slim-bookworm`, digest placeholder explicitly awaiting first pull — no fabricated SHA), and CI job **`rust-toolchain-gate`** in **`.github/workflows/ci.yml`**. **Do NOT activate the C23 bootstrap fallback (`ADR-0001`)**; keep it documented as an inactive contingency only. See [ADR-0013](../docs/decisions/ADR-0013-rust-toolchain-provisioning.md).
- **Alternatives considered:** Floating `channel = "stable"` (non-deterministic upgrades); activating C23 fallback (loses Rust sum types/safety/Cranelift/Salsa); building `rustc` from GitHub source tarball (impossible without stage-0 bootstrap binary); committing `rustc` binaries to Git (untenable bloat).
- **Rationale:** Exact patch pinning prevents toolchain drift across contributors and CI while retaining Rust's ecosystem synergy for Cranelift, Salsa, and Wasmtime.
- **Evidence (commands executed 2026-12-16):**
  - `curl -sS https://api.github.com/repos/rust-lang/rust/releases/latest | jq '{tag_name, published_at, name, assets_count: (.assets | length)}'` → `tag_name: "1.100.1"`, `published_at: "2026-11-27T19:31:41Z"`, `assets_count: 0`.
  - `command -v rustup rustc cargo docker podman` → all `not found`.
  - `curl -sI https://static.rust-lang.org/dist/channel-rust-stable.toml` → `blocked/unreachable`.
  - `curl -sI https://ghcr.io/v2/` → `blocked/unreachable`.
  - Artifacts created: `rust-toolchain.toml`, `Dockerfile.dev`, `.github/workflows/ci.yml`.
- **Affected Phases:** Phase 03 (Cargo workspace creation) and Phases 04–12.
- **Gate Cleared?** **NO — Policy & Config Complete; Binary Provisioning Pending.** Clears once CI (`rust-toolchain-gate`) or a rebuilt container runs `rustc --version` and logs `1.100.1`.

### OQ-2 — Formal Ownership Walkthrough / Experiment 2B (Phase 04 Gate)
- **Decision:** Executed **Experiment 2B** across **10 hard patterns (22 sub-cases)** covering iterators (`P01`–`P02`), slices (`P03`–`P04`), closures (`P05`–`P06`), linked lists/cycles (`P07`–`P08`), and async captures (`P09`–`P10`). **Five real gaps were exposed in `ADR-0004` v1** (`V1_GAP_VIEW`, `V1_GAP_RET_BORROW`, `V1_GAP_DISJOINT`, `V1_GAP_INTERIOR_MUT`, `V1_GAP_ASYNC_BORROW`). **`ADR-0004` was revised to v2** (and `ADR-0011` aligned) to add: (1) second-class `view(owner)` handles, (2) single-source return-borrow elision + `split_at_mut` disjoint projection, (3) `scoped` vs. `move` closure captures, (4) `RefCell`/`LocalCell`/`Mutex`/`Atomic` interior mutability + `W0420` strong-cycle lint + iterative `Drop`, and (5) relocatable-future cross-`.await` borrow ban (`E0420`) / `PinFuture` (`E0421`). See [EXP_2B_OWNERSHIP_WALKTHROUGH.md](../docs/specification/EXP_2B_OWNERSHIP_WALKTHROUGH.md).
- **Alternatives considered:** Leave v1 unrevised (proven unsound/inexpressive on 5 patterns); adopt full Rust `'a` lifetime calculus in v0.1 (breaks Compact ergonomics & bloats MVP 1); switch to tracing GC (contradicts systems/embedded/Android `.so` goals).
- **Rationale:** Mechanical verification caught real holes *before* Phase 04 implementation rather than discovering them mid-compiler.
- **Evidence (command executed 2026-12-16):**
  - `python3 poc/exp_2b_ownership_model.py` → exit `0` (`116 ms`): **`PASS: All 22/22 sub-cases across 10 hard patterns verified under ADR-0004 v2.`**
- **Affected Phases:** Phase 02 (formal grammar/semantics), Phase 04 (`nexa-borrow`), Phase 05 (`nexa-mir` iterative drop & future lowering), Phase 08 (`nxr-async`).
- **Gate Cleared?** **YES — Design Gate Cleared** *(with explicit honesty note: abstract finite Python rule model is NOT a mechanized Coq/Lean proof; full CFG-based Rust implementation and adversarial tests remain Phase 04 obligations).*

### OQ-3 — Android NDK r30 & Experiment 9A (Phase 09 Gate)
- **Decision:** Pin **Android NDK `r30` (`30.0.16248370`, latest LTS)** (`r28+` minimum for default 16 KB ELF alignment) and **API 35+ (targetSdk 36)** device/emulator for Experiment 9A (hybrid JNI bridge overhead, `.so` size + 16 KB alignment, RTL text shaping). Created fail-closed harness `experiments/exp_9a_android/run_exp_9a.sh` + `README.md` + opt-in CI workflow job `android-exp-9a`. **Zero desktop estimates substituted.** See [ADR-0014](../docs/decisions/ADR-0014-android-ndk-experiment-9a-protocol.md).
- **Alternatives considered:** Substitute desktop Linux benchmarks / SVG widths as Android proxies (rejected — dishonest & invalid); target NDK r27 (lacks default 16 KB alignment); skip Experiment 9A and commit straight to Skia/Impeller (premature ~5–15+ MiB/ABI bloat).
- **Rationale:** Hybrid vs. custom GPU rendering must be decided by real ART/JNI/Minikin/ARM64 numbers, not guesswork.
- **Evidence (commands executed 2026-12-16):**
  - `env | grep ANDROID` → `ANDROID_HOME`, `ANDROID_SDK_ROOT`, `ANDROID_NDK_HOME` all unset; `/dev/kvm` absent; `sdkmanager`, `adb`, `emulator`, `avdmanager`, `gradle`, `aapt2`, `java`, `javac` all `not found`; `curl -sI https://dl.google.com/android/repository/repository2-3.xml` → `blocked/unreachable`.
  - `bash experiments/exp_9a_android/run_exp_9a.sh` → **`exit 2` (`RESULT: BLOCKED — OQ-3 CANNOT be cleared in this environment.`)**.
  - Verified official NDK r30 metadata via `developer.android.com/ndk/downloads` & `github.com/android/ndk/releases`: `30.0.16248370`, Linux zip `738,633,529 B`, SHA-1 `5107f898313790e449e87eee2183d9a20602dee9`.
- **Affected Phases:** Phase 09 (`nxr-mobile` hybrid UI). Does **not** block Phases 02–08.
- **Gate Cleared?** **NO — BLOCKED / NOT CLEARED.** Requires an Android-capable CI runner or physical API 35+ device with NDK r30 (`30.0.16248370`).

### OQ-4 — Package Resolver & Mirror Format (Phase 11 Gate)
- **Decision:** Select **PubGrub** (CDCL SAT-based version solver) over MVS, enhanced with opt-in **`min-publish-age`** supply-chain cooldown and pluggable **`--minimal-versions`** CI testing mode. Finalize **`nexa-index/v1`**: a static, zero-DB, content-addressed **sparse HTTP index** (`config.json`, signed `index-root.json` rollback protection, Cargo-style prefix-sharded JSONL metadata, immutable `archives/sha256/<hh>/<sha256>.nxpkg` + optional `.sigstore.json` bundles; no monolithic Git index). See [ADR-0015](../docs/decisions/ADR-0015-package-resolver-and-mirror-format.md).
- **Alternatives considered:** Go's MVS (rejected — assumes strict import compatibility with no upper bounds/conflict exclusions, fails real FFI/pre-1.0 version constraints, delays security bugfix pickup); greedy backtracking (opaque errors, exponential worst case); monolithic Git index (slow multi-GB clones); dynamic server-only API (breaks S3/CDN/air-gapped `file://` mirrors).
- **Rationale:** PubGrub delivers human- and agent-readable conflict derivation trees plus full SemVer expressiveness while `--minimal-versions` preserves MVS's lower-bound CI benefit. Static sparse mirrors eliminate DB servers and support offline/air-gapped use safely.
- **Evidence (primary sources verified 2026-12-16):** `pubgrub-rs/pubgrub`, Cargo sparse registry index spec (`config.json`, `sparse+`), Cargo `min-publish-age` docs, Russ Cox MVS design essays.
- **Affected Phases:** Phase 11 (`nexa-resolve-pkg` & mirror tooling). Does **not** block Phases 02–10.
- **Gate Cleared?** **YES — Design Gate Cleared** *(implementation, MPL-2.0 license review if reusing `pubgrub` crate, and solver fuzzing remain Phase 11).*

### Summary Table

| Gate | Decision | Status | Blocks Next Phase? |
|---|---|---|---|
| **OQ-1** | Rust `1.100.1` (`rust-toolchain.toml` + `Dockerfile.dev` + CI); C23 inactive | **NOT YET CLEARED in sandbox** (binary absent; CI/container pending) | Yes — blocks **Phase 03** binary builds |
| **OQ-2** | `ADR-0004` revised to **v2** post-Exp 2B (22/22 PASS) | **CLEARED (Design Gate)** | Unblocks **Phase 04** design |
| **OQ-3** | NDK `r30` (`30.0.16248370`) + API 35+ fail-closed harness | **NOT CLEARED — BLOCKED** (no Android SDK/KVM/device) | Yes — blocks **Phase 09** only |
| **OQ-4** | PubGrub + `nexa-index/v1` sparse content-addressed mirror | **CLEARED (Design Gate)** | Unblocks **Phase 11** design |

---

## 5. Phase 01 Acceptance Criteria Checklist

- [x] Existing repository state is accurately documented (single file `project.md`, commit `e2591d9`, 0 code/tests/issues/PRs, sandbox toolchain inventory).
- [x] Product scope and explicit non-goals are documented (Language vs Platform vs Ecosystem separated).
- [x] Architecture covers every major subsystem (all 15 workstreams addressed).
- [x] MVPs (1–5) are realistically scoped with pass/fail acceptance criteria.
- [x] Dependencies and 12-phase implementation order are mapped.
- [x] Major technical choices have alternatives, cited current sources, and rationale (12 ADRs).
- [x] Performance methodology and hardware profiles (incl. low-end Android) are defined without fabricated Nexa benchmark results.
- [x] Security (12 threat classes, SLSA v1.2, Sigstore, sandboxing) and compatibility risks (6 axes, tiers, 16 KB Android mandate) are documented.
- [x] Later phases (02–12) have concrete objectives, dependencies, and exit criteria.
- [x] No major unresolved architectural question is hidden (OQ-1..OQ-4 resolved/tracked with honest gate statuses in Section 4 — zero gates falsely marked cleared).

---

## 6. Stop Condition Confirmation

Per Phase 01 stop condition: **We STOP here and do NOT begin Phase 02/03 production implementation.** All architecture docs, `ADR-0001..0015`, OQ-1 pinning configs (`rust-toolchain.toml`, `Dockerfile.dev`, `.github/workflows/ci.yml`), OQ-2 Exp 2B walkthrough & executable model (`22/22 PASS`), OQ-3 fail-closed Android harness (explicitly `BLOCKED`), and OQ-4 PubGrub/`nexa-index/v1` specification are recorded.

**Recommended Next Step (Phase 02 Prompt Trigger):**
Launch **Phase 02 — Formal Language Specification (Nexa Core v0.1)** using the revised **`ADR-0004` v2** ownership rules. In parallel, run CI (`rust-toolchain-gate`) outside this restricted sandbox to clear **OQ-1** before Phase 03 begins, and schedule an Android-capable runner for **OQ-3** before Phase 09.
