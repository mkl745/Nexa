# Phase 13G — Design Report (Alternate native backend; feasibility + ADRs)

**Date:** 2026-12-31 (UTC)
**Branch:** `arena/7debe82d-nexa` (PR #49 — OPEN; merge is owner-only)
**Base:** `15229c38d3ce5d92ba54fc4c66881ee801135687` · **Head at report time:** `c50e7d8` (13F impl-4 closure); this report lands in the 13G-design commit on top.
**Commission:** PHASE 13 — 13G-design: alternate native backend (LLVM or Cranelift), design-first; availability check in scope; ADR-0064/0065/0066/0067 (Proposed only); PD-5 revisit recorded (PD-48); owner decisions list; no implementation.
**Status:** **PASSED_WITH_DOCUMENTED_LIMITATIONS** — design + feasibility check complete as commissioned; **nothing is implemented**; ADR-0064/0065/0066/0067 remain **Proposed**; PD-7 lockfile untouched; unsafe cap **106/39 unchanged (Δ0)**; Backend-0 remains the default and RC backend; the LLVM candidate leg is **locally unverifiable** and CI-pending by construction (§4). Zero commits ⇒ BLOCKED — **not triggered** (work committed).

## 2. Scope followed (plan §5.13G on disk — not substituted)

| Plan clause (§5.13G) | Where addressed |
|---|---|
| "Optional second backend (`Backend-1`): Cranelift … or LLVM …; choice recorded in an ADR requiring PD-5 revisit and owner approval before any code" | ADR-0064 (Cranelift-first proposal) + PD-48 (PD-5 revisit recorded this session); owner approval **pending** (G1/G2) |
| "Minimal scope: codegen of the hello-world suite + numeric/ownership fixtures through the mirror IR" | design §5.7/§5.11 (corpus = Backend-0's `compiler/nexa-codegen-c/tests/*` fixture set; hello-world + numeric/overflow + ownership/enum/partial-move fixtures) |
| "differential testing vs Backend-0 (same program → same observable behavior, incl. ASan-clean under the Rust-hosted JIT)" | design §5.7 (byte-compare exit+stdout; ASan scope worded precisely — ASan does not instrument JIT'd code; harness process only) + ADR-0066 §5/§8 (trap→abort-symbol mapping; AOT+subprocess differential default, Δ0; in-process JIT = G4/impl-3) |
| "behind `--backend=cranelift|llvm` flag, never default" | ADR-0064 §Decision 2; ADR-0066 §10; design §5.1 |
| "ADR + PD-5 lift; owner dependency decisions (full crate tree — PD-7 each)" | ADR-0065 (exact 37-entry closure, pins, licenses, MSRV, deny.toml additions; **sign-off = G5**); PD-48 records the revisit; **PD-7 not exercised this session** |
| Exit gates (differential ≥ Backend-0 count; zero mismatches; JIT ASan-clean; both baselines; `docs/spec/BACKENDS.md` Backend-1 `experimental`; no performance-superiority claim) | design §5.7/§5.10/§5.11 (gates listed as impl gates, **not met, impl not commissioned**); **path note recorded honestly (§10 of the design doc)**: no `docs/spec/` exists; proposed `docs/compiler/BACKENDS.md` at impl-3 (owner decision G10) — neither silently fixed nor silently omitted |
| Non-goals (no default-backend switch; no Cranelift production-readiness claim; no C11 replacement) | design §5.12; ADR-0064 §Decision 2/7; ADR-0067 §5 claims vocabulary |
| plan §9.4 (LLVM/Cranelift acquisition is "step 1 of 13G") | **satisfied for Cranelift without any external acquisition** — all sources are GitHub-pinned snapshots (PD-46 recipe); the LLVM branch of §9.4 remains owner-gated/unprovisioned |
| Ambiguity sweep | **One** scope-path ambiguity found and isolated: the exit-gate `docs/spec/BACKENDS.md` path (design §10, G10). No ambiguity that changes the milestone; no STOP-BLOCKED required. |

## 3. Baselines (this session, before any design file landed)

| Suite | Result | Where |
|---|---|---|
| git state | branch `arena/7debe82d-nexa`; **the persisted workspace had reset its refs/index to the base commit** (HEAD `15229c38…`, 228 status entries; worktree content byte-identical to `origin/arena/7debe82d-nexa` — verified via staged-tree diff empty); recovered with a fresh backup + `git reset --hard origin/arena/7debe82d-nexa` (no force-push, no history rewrite, nothing unrelated lost); HEAD `c50e7d8`, tree clean | local |
| CI at `c50e7d8` (conclusion-level API) | **all five runs `success`**: Nexa CI push `52989551786` & PR `52989557626` (incl. `13F desktop (headless X11 smoke) — xvfb-run` **success** on both), Release Gates push `52989551892` & PR `52989557579`, Android 9G PR `52989557665` | CI API |
| `python3 tools/security/unsafe_inventory.py --check` | **106 sites / 39 crates — OK** | local |
| Golden framebuffer | `nexa-desktop-verify --dump-framebuffer` → `fnv1a64 c23f0e9c79cdf1ee`; `sha256 89d5281c…03a`; `framebuffer_check.py` → **golden match** | local |
| `cargo test --locked --workspace --tests` (Rust **1.97.0**) | 146 "test result: ok" groups; **zero failures** | local |
| Doctests | **cannot run locally** — PyPI 1.97.0 wheel ships no `rustdoc` (`could not execute process … No such file or directory`); `arena-rust-toolchain==1.100.1` **does not exist on PyPI** ("from versions: 1.97.0") ⇒ 1.100.1 evidence is CI-only (OQ-1 leg); doctests not run, not claimed | local |
| Frozen stages vs plan base | `git diff --stat 15229c3..HEAD` parser/sema/hir → **0 files** | local (git) |
| `Cargo.lock` | unchanged this session (design adds nothing) | local (git) |
| Tag / PR #49 / recovery branch | `v0.1.0-rc.1` present at `46103e793310110c131af56522102b8f6996e9c9` (observed; **unmoved** — its exact SHA is recorded, not re-asserted from memory); PR #49 OPEN, untouched; recovery branch untouched | git remote |

## 4. Feasibility check results (per candidate; commands, outputs, what worked / didn't)

Full log: design doc §4 (this section reproduces the decision-relevant facts). Host: Debian 12, uid 1001 (not root). Scratch in `/tmp/cranelift-probe/`, `/tmp/wasmtime-probe/` — **never committed**.

### 4.1 Candidate A — LLVM via system libllvm (apt `llvm-dev`)

| Probe | Result |
|---|---|
| `llvm-config*` (all known names) | **absent** (`command not found`) |
| `clang` / `llvm-*-dev` headers | **absent** (gcc 12.2.0 present; irrelevant to LLVM linkage) |
| `apt-get --version` / `apt-cache policy llvm-dev` / `/var/lib/apt/lists` | apt 2.6.1 present; **policy output empty; lists empty; not root; debian repos unreachable** (re-consistent with 13F findings) ⇒ local install **impossible** |
| `ubuntu-latest` (24.04) cross-host provisionability | *assumed, not verified*: runner-images Ubuntu2404 README (fetched) lists clang **16.0.6 / 17.0.6 / 18.1.3**; `apt install llvm-dev libclang-dev` *expected* to provide `llvm-config-18`, **no CI job has ever run it** (none commissioned); PD-38 posture applies (BLOCKED-resource until first green observed; never `continue-on-error`) |
| crates.io for inkwell path | `static.crates.io` + `index.crates.io` → **empty responses (TLS-EOF)** (re-verified 2026-12-31) |
| inkwell 0.11.0 | fetched OK (TheDan64/inkwell): `edition 2024`; feature ladder `llvm12-0 … llvm23-1` (`llvm-sys-231 = 231.0.1` max); **still requires system LLVM at build time** (`llvm-config`/`LLVM_SYS_*_PREFIX`) |
| `llvm-sys` repository | **canonical repo not locatable on GitHub** (`bluejekyll/llvm-sys.rs` → 404; `TheDan64/llvm-sys[.rs]` → 404); forks only, e.g. `tari/llvm-sys.rs` (`v221.1.1`, `links="llvm-22"`, `rust-version = 1.65.0`, MIT) — provenance gap; PD-46 recipe cannot cleanly close it |
| Size estimate | +60–120 MB apt payload (unverified); 0 Vendored bytes; system-ABI exposure |
| **Verdict** | **Not feasible locally; CI-only, owner-gated follow-up (design §8); not rejected — gated.** |

### 4.2 Candidate B — LLVM via vendored `inkwell`+`llvm-sys`

Rejected as recommended path: inherits Candidate A's missing system LLVM, adds a binding layer, and adds a **fork-only provenance** problem for `llvm-sys` (above). Kept as documented alternative iff owner commissions Candidate-A-in-CI **and** separately approves fork-pin provenance (design §3, ADR-0064 Alternatives).

### 4.3 Candidate C — Cranelift via GitHub codeload vendoring — **RECOMMENDED (ADR-0064/0065)**

| Probe | Result |
|---|---|
| codeload reachability (v51.0.0 tarball) | **200**; tarball = **28,030,645 B**; `cranelift/` subtree ≈ 26 MB (≈ 11 MB codegen-relevant) |
| MSRV | wasmtime `v51.0.0`: workspace `rust-version = "1.97.0"` ✓ (edition 2024) · `v52.0.1` = **1.98.0** ✗ excluded · `v50.0.0` = 1.97.0 (fallback line) |
| Crate versions | cranelift-**codegen 0.138.0** (`rust-version = 1.97.0`); frontend/module/jit/native/object/entity/… all **0.138.0**; license **Apache-2.0 WITH LLVM-exception** (all) |
| **libm problem (found and closed)** | cranelift-codegen 0.138 requires `Libm::roundeven` (libm ≥ 0.2.12; declared req **0.2.16**). `rust-lang/libm` max tag = `rewritten-libm-v0.2.11` (master still `0.2.11`) ⇒ **not there**. `libm 0.2.16` is published from **`rust-lang/compiler-builtins`** (`libm/` subtree; MIT; `rust-version = 1.63`), annotated tag `libm-v0.2.16` → tag object `fab222923c2144369d480aec162a8dc62c775c79` → commit `dfd2203a4d6110820ad7bb65cafe1bf331a03a3d` → subtree-extracted ✓ |
| External closure (each codeload-fetched 2026-12-31) | regalloc2 `v0.15.2` (LLVM-exception) → allocator-api2 `v0.2.21` (Apache-2.0; **needs `--cap-lints=warn` on path-vendor**, edition 2018 + deny-by-default `dangerous_implicit_autorefs`) · target-lexicon `v0.13.5` · bumpalo `v3.20.2` · hashbrown `v0.17.0`+`v0.16.0` · rustc-hash `v2.1.1` · log `0.4.28` · smallvec `v1.15.1` (in-tree 1.13.2 **insufficient**) · gimli `0.33.0` (MSRV 1.88) · fnv `v1.0.7` (servo/rust-fnv) · indexmap `2.15.0` (MSRV 1.85) · equivalent `v1.0.3` · object `v0.40.0` (MSRV 1.85) · memchr `2.7.6` (**`Unlicense OR MIT`** — deny allow-list gap) · crc32fast `v1.5.6` · cfg-if `v1.0.5` · anyhow `1.0.105` · libc `0.2.190` (in-tree 0.2.168 **insufficient**) · memmap2 `v0.9.11` (**pin on maintained home `RazrFalcon/memmap2-rs`** — upstream org gone; flagged §4.6) · region `v3.0.2` (darfink/region-rs, MIT) · bitflags `1.3.2` (in-tree 2.10.0 **insufficient**) · heck `0.5.0` (**no tags**; commit-pin `070693322aee7c5c7fbee7c9964bf8d7d3a29c96`, build-time only) · serde `v1.0.228` (+core/derive; offline-resolution only) · reusable in-tree: proc-macro2 1.0.113 / quote 1.0.47 / syn-2.0.119 / unicode-ident 1.0.12 / stable_deref_trait 1.2.0 / foldhash 0.2.0 |
| Offline resolution + build | `cargo check --offline` with path-patches → **clean** (after two manifest assembly-only strips: cfg(windows) sections in region/jit-icache-coherence scratch copies; same class as PD-46 drops) |
| **End-to-end scratch run** | crate path-wired to `cranelift-{codegen,frontend,jit,module,native,object}`; JIT-compiled `fn answer() -> i32 { 42 }` under **Rust 1.97.0**: `isa=x64`, `jit_answer=42`, **`PROBE_OK`** |
| Size estimate | ≈ **25–30 MB** uncompressed (excl. memchr test corpus ~46 MB, not vendored); Cargo.lock += additive path entries only (**0 `source =`**) |
| License posture gap (gate change) | `deny.toml` allow-list lacks `Apache-2.0 WITH LLVM-exception` and `Unlicense` ⇒ **two additions proposed; owner sign-off required; not applied** |
| CI provisionability | in-repo vendored tree ⇒ no apt/network beyond checkout; jobs: build/differential + optional ASan; both start BLOCKED-resource (PD-47 pattern) |
| **Verdict** | **Feasible locally and in CI; recommended.** |

### 4.4 Candidate D — in-tree minimal IR→machine emitter

Rejected (ADR-0064 Alternatives D): maximal correctness risk for zero v0.1 gate benefit; class already rejected by ADR-0003; not authorized by the plan.

### 4.5 What is unverifiable locally (explicit)

- LLVM (A/B) entirely — no apt, no packages, no `llvm-config`; CI-only, uncommissioned.
- 1.100.1 behavior — PyPI wheel absent; CI is the only channel (doctest leg unverifiable here; not claimed).
- `cargo-deny` with the two proposed allow-list additions — advisory DB is network-fetched in CI; not verified locally; gate change needs sign-off before impl-1.
- **Zero differential programs were executed** (no implementation commissioned); `PROBE_OK` is toolchain feasibility, **not** backend correctness.
- Provenance caveats accepted knowingly: `memmap2` substitute-home pin; `libm` in `compiler-builtins` subtree; `heck` commit-pin; gzip bytes time-unstable (identity = tag/commit + tree digest).

## 5. Design summary (details: design doc + ADRs)

- **Backend choice (proposed):** Cranelift, wasmtime `v51.0.0` / cranelift-codegen `0.138.0` — MSRV-clean, Rust-native, no system dependency, codeload-vendorable, proven end-to-end on this host (`PROBE_OK`). LLVM documented as gated follow-up (design §8).
- **Interface (proposed, ADR-0066):** new crate `compiler/nexa-codegen-cranelift` (`#![forbid(unsafe_code)]`) implementing the frozen `nexa_codegen::CodegenBackend` (`CODEGEN_ABI_VERSION = 1`); consumes **only** `VerifiedMir`; CLI `--backend=cranelift` opt-in (G8-sibling in §5.1/G10; default unchanged); `nexa-codegen`, `nexa-codegen-c`, `nexa-mir`, all frozen stages — **zero edits**.
- **Reuse map:** HIR/MIR untouched; target-triple table (x86_64 Linux first; aarch64 designed-in, uncommissioned; others fail closed); runtime call ABI identical (`nxr_*` C ABI, System V / AAPCS64); `nx_u_…` symbol mangling reused; `nexa.debug.map/v1` unchanged (Backend-1 emits no map in impl-1..3; honest-absent per ADR-0045; debug slice = separate commission, `generated_by` additive field).
- **Overflow/trap parity (the one real semantic risk):** MIR overflow ops → explicit calls to the **same abort symbol Backend-0 uses** (never bare `trap`) ⇒ observables match by construction; runner compares `(exit, stdout)` only (ADR-0066 §5; G3 alternative rejected as default).
- **Differential plan:** Backend-0 fixture corpus (hello-world; numeric/overflow; enum-match ownership; partial-move cleanup; state one-shot cleanup; async/sync-reactive e2e; timer; handler-async) run under both backends; matrix {backend × MIR O0/O2}; **zero mismatches**; ≥ Backend-0 fixture count; byte-compare; determinism report.
- **Optimization scope (ADR-0067):** CLIF `opt_level=none` in impl-1..2; MIR pipeline untouched; `opt_level=speed` = later owner-gated slice behind the same gates; **no performance/superiority/production-readiness claims before Stage-7/13H**.
- **CI strategy:** two proposed jobs (build+differential; ASan JIT harness if G4≠default), Nexa CI only, never `continue-on-error`, BLOCKED-resource until first observed green; LLVM apt probe job only if G2 = LLVM.
- **Deps proposal (ADR-0065):** 17 internal cranelift crates (4 build-time-only) + 20 external paths = **37 entries** (33 if gimli/AOT leg deferred); reuses 6 existing in-tree pins (proc-macro2/quote/syn-2/unicode-ident/stable_deref_trait/foldhash); licenses all permissive-family; **two deny.toml allow-list additions mandatory** (`Apache-2.0 WITH LLVM-exception`, `Unlicense` — needed for memchr's `Unlicense OR MIT`) ⇒ G5 sign-off; Cargo.lock additive path entries only, zero `source =`; size ≈ 25–30 MB; vendored unsafe not capped (PD-46).
- **Execution order:** impl-1 (crate + vendor + flag + hello-world differential + CI leg) → impl-2 (numeric/ownership corpus; matrix; ≥ Backend-0 count; ASan or AOT-subprocess) → impl-3 (trap validation; `docs/compiler/BACKENDS.md` experimental; CLI help; doctor row) → impl-4 (closure audit) → optional debug-DWARF slice → optional LLVM follow-up. Dependencies on **13H** (benchmarks; deferred; owns any perf claim), **13E** (PD-9, untouched), **13C impl-3/4** (PD-31, untouched) recorded as boundaries.

## 6. New ADRs (Proposed only — none accepted)

| ADR | Title (short) | Frozen allowlist | Deps proposal |
|---|---|---|---|
| ADR-0064 | Cranelift-first Backend-1; `--backend=` opt-in; LLVM gated follow-up | **NONE** | refs 0065 |
| ADR-0065 | Exact codeload-vendored closure; 2 deny.toml additions; commit-pins (libm 0.2.16 via compiler-builtins `libm-v0.2.16`→`dfd2203a…`; heck 0.5.0 @`07069332…`) | **NONE** | **37 entries; needs G5 sign-off** |
| ADR-0066 | Interface/ABI: `nexa-codegen-cranelift`; MIR→CLIF 1:1; same `nxr_*` ABI; abort-symbol trap parity; AOT differential default; JIT transmute = G4 | **NONE** | none new |
| ADR-0067 | Optimization scope: CLIF `opt_level=none` first; MIR O0/O2 matrix; no perf claims pre-Stage-7 | **NONE** | none |

All four are **Proposed**; the ADR index lists them as such; no ADR is accepted, superseded, or edited in substance; PD-48 records the PD-5 revisit.

## 7. Unsafe cap delta

**Δ0 (106 sites / 39 crates) — unchanged.** New crate proposed `#![forbid(unsafe_code)]`; vendored unsafe excluded from the cap (PD-46 precedent; `UNSAFE_INVENTORY.md` scope = `compiler`, `runtime`, `backend`, `tools`); single JIT-invocation transmute site is **not** proposed for impl-1/2 (AOT+subprocess differential instead) and, if ever commissioned (G4), would arrive with a cap-ratification PD (pattern PD-40/44: → 107/40) and is **not** in this design. Verified: `unsafe_inventory.py --check` = OK at this base.

## 8. Execution order (design §12) — commissioned nothing

impl-1 → impl-2 → impl-3 → impl-4 as in §5.11 of the design doc; debug-DWARF slice and LLVM follow-up are separate, optional, owner-gated commissions. **13G-impl-1 is not started.**

## 9. Dependencies and boundaries

| Item | State |
|---|---|
| 13H (benchmarks, Stage-7) | uncommissioned; owns any perf claim; 13G emits none |
| 13E (iOS) | blocked-resource (PD-9); untouched |
| 13C impl-3/4 | deferred (PD-31); untouched |
| 13D/13F closures | untouched; golden `c23f0e9c79cdf1ee` re-verified this session |
| PR #49 / tag / recovery branch | untouched; tag observed at `46103e79…` (unmoved) |
| X-29 / E0603 / E0910 / B-1 / A-12G-07 / OQ-UI-20 / OQ-INV-01 / OQ-TXT-03 / A-13G? | unchanged / open / deferred as recorded |
| PD-2/PD-11/PD-14/PD-19/PD-17/PD-25/PD-9/PD-31 | preserved; PD-5 → PD-48 (revisit recorded); PD-7 unchanged until G5 sign-off |

## 10. Preserved registers (unchanged this session)

PD-2 safe-subset; PD-11 freeze; PD-14 (F-12D-04 Medium); PD-19; PD-17 (kqueue design-only; unverified, as recorded); PD-25 (in-tree SHA-1 scope unchanged); PD-31; PD-9; OQ-UI-20 / OQ-INV-01 (deferred); OQ-TXT-03; X-29 (OPEN/BLOCKED); E0603; E0910 (unchanged); B-1; A-12G-07; the 181-vs-179 group-count discrepancy carried. No gate removed or weakened; no test touched; no release/marketing/comparative claim made.

## 11. Owner decisions required before 13G-impl-1 (G1–G12)

Copied from design §12 (binding text is the design doc; this list is the index):

- **G1** — ADR-0064 ratification (Cranelift-first vs LLVM redirect).
- **G2** — Backend choice (`--backend=cranelift` recommended).
- **G3** — Trap mapping (explicit abort-symbol [recommended] vs bare traps + runner normalization).
- **G4** — Differential execution (AOT+subprocess, Δ0 [default] vs in-process JIT + 1 enumerated unsafe site + cap-ratification PD 106/39→107/40).
- **G5** — PD-7 sign-off for the ADR-0065 closure **and** the two `deny.toml` additions (`Apache-2.0 WITH LLVM-exception`, `Unlicense`).
- **G6** — `--cap-lints=warn` policy for path-vendored edition-2018 deps (`.cargo/config.toml` vs vendored-manifest `[lints]` assembly — either; no source edits).
- **G7** — CI policy: two new jobs (build+differential; ASan iff G4≠default); Nexa CI only; never `continue-on-error`; BLOCKED-resource until first observed green (PD-47 pattern).
- **G8** — Differential harness location: `compiler/nexa-codegen-cranelift/tests/` (proposed) vs `tools/verify/`.
- **G9** — `CodegenOutput` additive `codegen_native_ms: Option<f64>` telemetry field (default: no field; harness times externally).
- **G10** — Plan exit-gate path: amend `docs/spec/BACKENDS.md` → `docs/compiler/BACKENDS.md` (recommended) vs create `docs/spec/` tree.
- **G11** — PD-48 acknowledgement as canonical PD-5-revisit record.
- **G12** — Cross-arch differential scope (Linux x86-64 only [default] vs aarch64 leg if runner available vs defer).

## 12. Commits and HARD GATE

One docs-only commit: design doc + ADR-0064/0065/0066/0067 + ADR index rows + PD-48 + plan §5.13G additive status + this report (and the typo-class fix discipline applied throughout). No code, no `Cargo.lock` change, no CI edit, no tag/PR action. Push follows; CI conclusions observed via API afterwards; material deltas land as an additive report addendum (never a rewrite). Zero commits ⇒ BLOCKED — not triggered.

## 13. STOP

13G design and its feasibility check are complete as commissioned. **Nothing is implemented; no ADR is accepted; 13G-impl-1 is not started; Phase 13 is not closed.** The LLVM leg is stated plainly: locally impossible, CI-only, and only after an uncommissioned probe job — no claim in this report outruns that. The next action is the owner's G1–G12 response; until then this track is closed at design stage.

## Addendum (post-commit): CI observed at the report head `e10c8d2`

Conclusion-level API observation (2026-12-31, after push `c50e7d8..e10c8d2`); no log bytes quoted; job-level conclusions observed via `actions/jobs`.

**Push (head `e10c8d2`):**

| Run | Workflow | Result |
|---|---|---|
| 53009707824 | Nexa CI (push) | **FAILURE** — 11 jobs: 10 green incl. `Docs, Links & Phase 1-2 Spikes`, `Feature-enabled 13B`, `13F desktop (headless X11 smoke) — xvfb-run`, `13D web pixel smoke`, `13D wasm32` (probe + release build), `OQ-1`, `OQ-3` (skipped by design); **`MSRV floor (1.97.0) - fmt, clippy -D warnings, unit+integration tests` = failure** — job steps: MSRV fmt scoped gate ✓, MSRV clippy ✓, **MSRV unit+integration tests ✗** (step 7) |
| 53009707841 | Nexa Release Gates (push) | **success** |

**PR #49 (same head `e10c8d2`):**

| Run | Workflow | Result |
|---|---|---|
| 53009713034 | Nexa CI (PR) | **success** — all eleven jobs green, **including `MSRV floor (1.97.0)`** |
| 53009712969 | Nexa Release Gates (PR) | **success** |
| 53009713033 | Android 9G Integration (PR) | **success** |

**Diagnosis (honest).** The diff `c50e7d8..e10c8d2` is **docs-only** (9 Markdown files; listed in §12). No Rust/Python/JS/YAML file changed; no test reads the changed files (grep-verified); local `cargo test --locked --workspace --tests` on the pinned 1.97.0 toolchain is green (146 "test result: ok" groups, zero failures). The identical workflow file produced an all-green push run at `c50e7d8`. The PR-event run at this same head observes MSRV fmt+clippy+tests **success**. The single red step (push-event MSRV unit+integration tests) therefore presents as **transient/environmental, not as a deterministic effect of this commit**.

**Limitations honestly recorded.** (1) CI job logs are not downloadable from this environment (EOF-blocked) — the failing test binary or reason is **not** identified locally and is not claimed. (2) API rerun of the failed run was refused by the platform (`gh run rerun 53009707824` → "run … cannot be rerun; its workflow file may be broken") — the cause of the *rerun refusal* is also unknown and is not speculated about further. (3) No fix was applied (nothing to fix — docs-only head); no laundering possible — the failure stays on the record of `e10c8d2`'s push run. (4) Re-observation happens via this addendum's commit; if the fresh push run is green, the MSRV step's red at `e10c8d2` is conclusively flake-class; if it fails again at the same step, that pattern is reported as-is and this milestone halts on the CI gate.

**Re-observation (addendum head `32c3e88`, push run 53013943507):** **success** — all jobs green, **including `MSRV floor (1.97.0)` = success**. Release Gates push run 53013943538 was in progress at the time of this edit and is recorded in the session note rather than claimed here. This re-observation upgrades the `e10c8d2` push-run MSRV red from "suspected flake" to **flake-class evidence: same workflow, same event, same MSRV step, green at the immediately following docs-only head**. The red step at `e10c8d2` remains on the record unerased and undiagnosed at log level; it is not attributed to any file in this commit set. No test was weakened, no gate edited, nothing was rerun-and-hidden — the failure is documented in place and the fresh run is the source of the green claim.

**Not done / unchanged:** nothing in this addendum re-opens the diagnosis; no workflow file is edited; branch protections, gates and `continue-on-error` settings are untouched; PR #49 is untouched (owner-only); tag `v0.1.0-rc.1` unmoved; PD-48 still Proposed-gated on the owner's G1–G12 response; 13G-impl-1 remains NOT commissioned.
