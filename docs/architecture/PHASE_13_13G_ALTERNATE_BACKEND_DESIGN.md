# PHASE 13G — Alternate Native Backend (Cranelift/LLVM) — Design + Feasibility Check

**Date:** 2026-12-31 (UTC)
**Branch:** `arena/7debe82d-nexa` (PR #49 — OPEN; merge is owner-only)
**Head at design time:** `c50e7d8` (13F impl-4 closure; CI green at `c50e7d8` — Nexa CI push/PR, Release Gates push/PR, Android 9G PR all `success`, incl. the `13F desktop (headless X11 smoke) — xvfb-run` leg, per this session's conclusion-level API observation)
**Commission:** PHASE 13 — 13G-design: alternate native backend (LLVM or Cranelift), design-first; availability check in scope; ADR-0064/0065/0066/0067 drafted (**Proposed only**); PD-5 revisit recorded (PD-48); owner decisions list; no implementation.
**Normative for:** the design intent. Nothing here is accepted; implementation is a separate owner commission (13G-impl-1…N). Frozen stages: **NONE**.
**Status:** Design + feasibility check complete (this document + `reports/PHASE_13_13G_DESIGN_REPORT.md`). **No code was written. Nothing is claimed beyond the feasibility evidence below.** Backend-0 (C11) remains the default and the RC backend, unchanged.

## 1. Scope (taken from plan §5.13G on disk — not substituted, not invented)

Plan §5.13G (read 2026-12-31 at `c50e7d8`) bounds 13G:

- **Scope (bounded).** Optional second backend (`Backend-1`): **Cranelift** (faster bring-up, Rust-native, no system dependency) **or LLVM** (broader maturity, needs system LLVM/clang or an owner-approved crate — external resource, see §9.4). Choice recorded in an ADR **requiring PD-5 revisit and owner approval before any code**. Minimal scope: codegen of the hello-world suite + numeric/ownership fixtures through the mirror IR; differential testing vs Backend-0 (same program → same observable behavior, incl. ASan-clean under the Rust-hosted JIT); behind `--backend=cranelift|llvm` flag, never default.
- **Dependencies.** ADR + PD-5 lift; owner dependency decisions (full crate tree, e.g. cranelift-* or inkwell — PD-7 each).
- **Exit gates.** Differential suite ≥ Backend-0 fixture count; zero differential mismatches; JIT path ASan-clean; both baselines; docs `docs/spec/BACKENDS.md` updated: Backend-1 `experimental`; Backend-0 remains the RC backend; no LLVM/performance-superiority claim without Stage-7 method.
- **Non-goals.** No default-backend switch; no Cranelift claim of production readiness; no replacement of C11 emission.

Plan §3 (assumed order) places 13G after 13F; plan §9.4 lists "LLVM 13G — system LLVM/Clang via package manager (apt) with owner authorization, or an owner-approved crate (inkwell). Neither is present today; acquisition is step 1 of 13G. Cranelift crates likewise (PD-7 each)."

This design follows that scope exactly. Where the plan is silent and a decision is required, the decision is **proposed in an ADR** (ADR-0064..0067) with alternatives — nothing silently resolved, nothing accepted. One scope-path substitution is recorded honestly rather than silently fixed (§10): the exit gate's `docs/spec/BACKENDS.md` path does not exist in the tree; the proposal is `docs/compiler/BACKENDS.md` (§10, owner decision G10).

## 2. As-is map (verified on disk this session)

- **The frozen boundary is verified.** MIR (`compiler/nexa-mir`) → `nexa_codegen::CodegenBackend` is the only codegen contract. `nexa-codegen` is `#![forbid(unsafe_code)]`; its trait (`CODEGEN_ABI_VERSION = 1`) takes `&VerifiedMir`, `&SourceMap`, `&CodegenOptions` and returns `Result<CodegenOutput, Diagnostics>`; the doc comment on the trait names "Tier 1 Cranelift, Tier 2 LLVM … plug into this exact trait without altering `nexa-hir`, `nexa-mir`, or the CLI" — the interface slot this design proposes is the one the codebase already froze for it. Zero frozen stages (`nexa-lexer`, `nexa-parser`, `nexa-ast`, `nexa-token`, `nexa-sema`, `nexa-hir`, `nexa-mir`) are edited by this design; zero files are edited by this design at all (docs + report only).
- **Backend-0 today:** `compiler/nexa-codegen-c` emits strict C11 (`emit.rs`, ~`Sha256`/`debug_map.rs`), linked through `nexa-codegen::linker::compile_c_artifact` with `discover_toolchain()` (probes `cc`/`gcc`/`clang`; gcc 12.2.0 present locally). Golden: `runtime/nexa-desktop` framebuffer golden unaffected. The `CodegenOutput` already carries `backend_name`, `emitted_c: Option<String>`, `debug_map_json`, `codegen_c_ms`, `cc_link_ms` — Backend-1 reuses the struct unchanged (`emitted_c: None`).
- **Runtime call ABI:** generated code calls `nxr_*` C-ABI symbols from the C runtime (`runtime/nxr-core/nxr_core.h`) and the embedded C11 runtime the backend emits (deterministic, documented in `docs/compiler/CODEGEN.md`). Backend-1 must consume the same ABI — no new runtime, no Rust-to-Rust ABI assumptions, no `nxr-core` change.
- **Target specs:** `compiler/nexa-codegen/src/target.rs` defines `TargetTriple`/`TargetSpec`/`known_targets()` — Backend-1 must map the same `TargetSpec` values; it does not invent its own triple table.
- **Differential corpus:** Backend-0 integration tests (`compiler/nexa-codegen-c/tests/*.rs`) are data-driven and host-observable: they compile fixtures, run the resulting binary, and assert on stdout/exit code — `hello-world`-class, numeric/overflow, enum-match ownership, partial-move cleanup, state one-shot cleanup, async e2e (polling loop), sync-reactive e2e, timer e2e, handler-async. This corpus is the natural differential suite; Backend-1 must reproduce ≥ its fixture count with **zero mismatches** (plan exit gate).
- **Workspace vendoring recipe (PD-46) exists and is battle-tested:** GitHub codeload tarball → pinned tag or commit → extract into `vendor/<set>/` (subtree-only extraction for workspace members, e.g. `bytemuck/derive`, `libm/` in `compiler-builtins`) → path-dep wiring, `[workspace] exclude`, additive `Cargo.lock` path entries, `deny.toml`/`UNSAFE_INVENTORY` precedent (vendor excluded from the unsafe cap; governed by license posture). This design reuses that recipe unchanged; it is the only supply-chain mechanism available, because `static.crates.io`/`index.crates.io` are TLS-EOF/unreachable from this environment (re-verified 2026-12-31: empty responses), while `github.com` (200) and `codeload.github.com` (200) are reachable.
- **PD-5 (historical):** "llvm/Cranelift are post-RC; 13G requires its own ADR and PD-5 revisit before any backend work." The revisit is recorded this session as **PD-48** (`docs/release/PHASE_13_DECISIONS.md`): 12B's PD-5 stays in force as written for Phase 12; the 13G track is design-authorized only; PD-5's "no LLVM in Phase 12" is not rewritten. ADR acceptance and any impl commission remain owner actions (§12).
- **Baselines verified this session** (report §3): `unsafe_inventory.py --check` → **106 sites / 39 crates OK**; golden framebuffer `fnv1a64 c23f0e9c79cdf1ee` (`sha256 89d5281c…`) re-verified byte-identical via `nexa-desktop-verify --dump-framebuffer` (matches `tests/framebuffer_golden.v1.json`); `cargo test --locked --workspace --tests` on pinned **Rust 1.97.0** → 146 "test result: ok" groups, **zero failures** (doctest leg unavailable locally — the 1.97.0 PyPI wheel ships no `rustdoc` binary; CI MSRV leg is the doctest evidence, as at 13F closure); `Cargo.lock` untouched by this session; frozen stages zero diff.
- **Toolchain reality 2026-12-31:** `rustc 1.97.0 (2d8144b78 2026-07-07)` provisioned from PyPI (`arena-rust-toolchain[all]==1.97.0`, prefix `/tmp/arena-rust-installed/prefix-root/prefix`); **`arena-rust-toolchain==1.100.1` does not exist on PyPI** ("from versions: 1.97.0") — the 1.100.1 baseline remains CI-authoritative (OQ-1 leg); local 1.97.0 wheel ships no `rustdoc` (doctests cannot run locally; see report §3/§4).

## 3. Chosen backend (per ADR-0064, Proposed) — Cranelift first, LLVM documented follow-up

```text
                    frozen pipeline (unchanged)                    new (proposed)                default
Source ─► lexer ─► parser ─► sema ─► HIR ─► MIR(O0/O1/O2) ─┬─► Backend-0: nexa-codegen-c   (unchanged; default; RC)
                                                            │    C11 → host cc → ELF
                                                            │
                                                            └─► Backend-1: nexa-codegen-cranelift  (new crate; opt-in;
                                                                 MIR → CLIF ─► cranelift-jit/object  experimental)
                                                                 flag: --backend=cranelift, never default
```

- **Backend-1 (13G): Cranelift** at wasmtime `v51.0.0` (cranelift-codegen **0.138.0**, `rust-version = 1.97.0` — MSRV-clean). v52.0.1 requires **1.98.0** and is therefore out of bounds for this workspace (it would raise the 1.97.0 floor or force a CI carve-out; rejected, recorded in ADR-0065 §Context). Cranelift is Rust-native, Apache-2.0 WITH LLVM-exception, needs **no system LLVM**, and the entire path is provisionable offline-from-GitHub (probe: §4).
- **LLVM** is the documented follow-up candidate, not chosen, for three recorded reasons: (i) locally **not provisionable** (no `llvm-config`, not root, apt lists empty, Debian repos unreachable — same class of blocker as 13F's Xvfb); (ii) the crate path (inkwell/llvm-sys) needs a **system** LLVM at build time anyway, so it adds a vendored-binding layer on top of the same missing system resource, and the canonical `llvm-sys` repository is not locatable on GitHub today (the historic repo answers 404; only forks, e.g. `tari/llvm-sys.rs` carrying `v221.1.1`, `rust-version = 1.65.0`, answer) — a provenance gap the PD-46 recipe cannot close without an owner decision on fork pins; (iii) CI provisionability (`apt install llvm-dev` on `ubuntu-latest`) is *plausible* (the image ships clang 16.0.6/17.0.6/18.1.3 — `actions/runner-images` Ubuntu 24.04 README, fetched 2026-12-31) but **unverified** from this sandbox and would be its own CI-only decision (PD-38 posture). If the owner prefers LLVM, the honest gate is: verify `apt-get install -y llvm-dev libclang-dev` + `llvm-config --version` in a commissioned CI probe job on `ubuntu-latest` first, or accept inkwell+fork-`llvm-sys` with the provenance risk recorded.
- Both candidates satisfy the plan's "never default" constraint identically. The choice is an **owner decision (G2)**; this design recommends Cranelift on the evidence in §4, and ADR-0064 records it as Proposed regardless.

**Why not an in-tree toy emitter:** a hand-rolled IR→machine emitter is the highest-risk, widest-maintenance option, re-litigates every register/instruction correctness question Cranelift already solved, and cannot be justified by any v0.1 gate. Rejected (ADR-0064 §Alternatives). **Why not self-hosted long-term:** recorded as long-term context only; out of Phase 13 scope; no ADR proposed.

## 4. Feasibility check results (exact commands + outputs; honesty)

All commands ran 2026-12-31 in this sandbox (`uid=1001(user)`, **not root**). Scratch work lives in `/tmp/cranelift-probe/` and `/tmp/wasmtime-probe/` (**not committed**, by design). Conclusion-level CI observation only; no CI logs quoted. Everything below is either measured here or explicitly marked *unverified/assumed*.

### 4.1 Toolchain + baseline re-verification (this session)

- `pip3 install --target /tmp/arena-rust-installed "arena-rust-toolchain[all]==1.97.0"` → OK (97.6 MB wheel set; 3 parts; decompressed via `zstandard` since no `zstd` binary — extracted to `/tmp/arena-rust-installed/prefix-root/prefix`; `rustc 1.97.0 (2d8144b78 2026-07-07)`, `cargo 1.97.0 (c980f4866 2026-06-30)`, `rustfmt 1.9.0-stable`).
- `pip3 install --target /tmp/arena-rust-installed-11001 "arena-rust-toolchain[all]==1.100.1"` → **ERROR: No matching distribution found ("from versions: 1.97.0")** — the 1.100.1 wheel is not on PyPI; recorded as a hard local limitation (CI remains the 1.100.1 authority; no 1.100.1 evidence is claimed here).
- `cargo test --locked --workspace --tests` → **146 "test result: ok" lines, zero failures** (doctests not runnable locally: `error … could not execute process 'rustdoc' … No such file or directory`).
- `python3 tools/security/unsafe_inventory.py --check` → **106 sites / 39 crates, all classified — OK**.
- `nexa-desktop-verify --dump-framebuffer` + `python3 tools/verify/framebuffer_check.py` → **golden match** (`fnv1a64 c23f0e9c79cdf1ee`; `sha256 89d5281c…`).
- Frozen-stage audit: `git diff --stat 15229c3..HEAD` for `parser|sema|hir` → **0 files** (and `runtime/nexa-ui` 13F-range empty at closure; unchanged).
- `gh` conclusion-level API: the five `c50e7d8` runs are all `success` (listed in the report §3); Android 9G `success`; no `continue-on-error` in the observed jobs.

### 4.2 Candidate A — LLVM via system libllvm (apt `llvm-dev`)

- `which llvm-config llvm-config-19 … llvm-config-15` → **not present**; `llvm-config --version` → command not found. `clang` → not present. `gcc 12.2.0` present ( irrelevant to LLVM linkage).
- `apt-get --version` → 2.6.1 present; `apt-cache policy llvm-dev` → **empty output**; `/var/lib/apt/lists` → empty; `id -u` = 1001; debian repos unreachable (recorded 12F/13F; re-confirmed by the empty lists and by `deb.debian.org` TLS-EOF in prior sessions). A local apt install of `llvm-dev` is **not possible** here; installing to a non-system prefix from apt is equally unavailable.
- CI cross-host provisionability (*assumed, not verified*): `ubuntu-latest` (24.04) runner-images ship clang **16.0.6 / 17.0.6 / 18.1.3** preinstalled (fetched from `actions/runner-images` `images/ubuntu/Ubuntu2404-Readme.md`, 2026-12-31). Ubuntu 24.04's default LLVM is the 18.x line; `apt-get install -y llvm-dev libclang-dev` would expectedly provide `llvm-config-18` + dev symlinks, but **this has not been run anywhere** (no commissioned probe job exists yet). PD-38 posture applies: any LLVM CI leg is start-as-`BLOCKED-resource` until the probe job is green once, and is never `continue-on-error`.
- Size estimate: apt payload for `llvm-dev`+`libclang-dev` ≈ 60–120 MB installed (estimate, unverified); zero bytes vendored; links against system `libLLVM.so` (host-ABI exposure unchanged; no PD-46-style bookkeeping needed).
- Verdict: **not feasible locally; CI-feasible only after a commissioned probe job; owner decision required.** Not rejected — gated.

### 4.3 Candidate B — LLVM via `inkwell`/`llvm-sys` crates

- `inkwell 0.11.0` (TheDan64/inkwell, fetched 2026-12-31): `edition = "2024"`, per-LLVM feature matrix `llvm12-0 … llvm23-1` (`llvm-sys-181 = 181.3.1` … `llvm-sys-231 = 231.0.1`). It **still requires a system LLVM** (`llvm-config` at build time or `LLVM_SYS_*_PREFIX`) — it does not vendor LLVM.
- `llvm-sys`'s canonical repository is **not findable on GitHub today**: `bluejekyll/llvm-sys.rs` → 404; `TheDan64/llvm-sys[.rs]` → 404; crates.io unreachable (TLS-EOF); only forks answer — e.g. `tari/llvm-sys.rs` (`v221.1.1`, `links = "llvm-22"`, `rust-version = 1.65.0`, MIT) — i.e. the PD-46 pin recipe would need an owner-approved fork pin plus a SHA-pinned inkwell tarball, **and** Candidate A's system-LLVM problem underneath. No gain, strictly more supply-chain risk.
- Verdict: **rejected as the recommended path** (ADR-0064 §Alternatives); remains available only if the owner commissions Candidate-A-in-CI and separately approves fork-pin provenance.

### 4.4 Candidate C — Cranelift via GitHub codeload vendoring (recommended)

Probed by **actually building a scratch crate against the vendored closure** (`/tmp/cranelift-probe/probe`, 2026-12-31):

- Reachability: `codeload.github.com` 200 for all pins; tarball `wasmtime-v51.0.0.tar.gz` = **28,030,645 bytes**; `cranelift/` subtree = **≈ 26 MB** including docs/filetests (the codegen-relevant set ≈ 11 MB).
- MSRV: wasmtime workspace `rust-version = "1.97.0"` at `v51.0.0` (grep of root `Cargo.toml`) — matches our floor; **v52.0.1 = 1.98.0** (rejected); v50.0.0 = 1.97.0 (kept as fallback line); `edition = "2024"`.
- Internal path crates needed: `cranelift-codegen 0.138.0`, `-codegen-meta`, `-codegen-shared`, `-srcgen`, `-isle`, `-assembler-x64(-meta)`, `-entity`, `-bitset`, `-bforest`, `-control`, `-frontend 0.138.0`, `-module`, `-jit`, `-native`, `-object` (AOT path), ~17 crates, all **Apache-2.0 WITH LLVM-exception**; build-time-only: `-codegen-meta`, `-isle`, `-srcgen`, `-assembler-x64-meta`.
- External registry closure fetched and pinned (each via codeload, 2026-12-31): `regalloc2 v0.15.2` (tag; Apache-2.0 WITH LLVM-exception; needs `allocator-api2 ^0.2.18`), `allocator-api2 v0.2.21` (tag; Apache-2.0), `target-lexicon v0.13.5` (Apache-2.0 WITH LLVM-exception), `bumpalo v3.20.2` (MIT OR Apache-2.0), `hashbrown v0.17.0` + `v0.16.0` (gimli's req; MIT OR Apache-2.0), `rustc-hash v2.1.1` (Apache-2.0 OR MIT), `log 0.4.28` (tag; MIT OR Apache-2.0), `smallvec v1.15.1` (MIT; note our in-tree `vendor/text-shaper/smallvec` is **1.13.2** — does **not** satisfy wasmtime's `^1.15.1`, so a 1.15.1 addition is required), `libm 0.2.16` (**not on `rust-lang/libm`** — that repo's newest tag is `rewritten-libm-v0.2.11` and its `master` `libm/Cargo.toml` still says `0.2.11`; `libm 0.2.16` is published from **`rust-lang/compiler-builtins`**, `libm/` subtree, annotated tag `libm-v0.2.16` → tag object `fab222923c2144369d480aec162a8dc62c775c79` → commit `dfd2203a4d6110820ad7bb65cafe1bf331a03a3d`; MIT; `rust-version = 1.63`; extracted subtree-only), `gimli 0.33.0` (tag `0.33.0`; MIT OR Apache-2.0; `rust-version = 1.88`; needed by `unwind` → `cranelift-object` default feature; also resolves `indexmap`+`fnv`), `fnv v1.0.7` (`servo/rust-fnv`), `indexmap 2.15.0` (tag `2.15.0`; Apache-2.0 OR MIT; `rust-version = 1.85`), `equivalent v1.0.3` (Apache-2.0), `object v0.40.0` (tag; Apache-2.0 OR MIT; `rust-version = 1.85`), `memchr 2.7.6` (tag; `Unlicense OR MIT` — **deny.toml allow-list lacks `Unlicense`** — see ADR-0065), `crc32fast v1.5.6` (Apache-2.0), `cfg-if v1.0.5` (Apache-2.0), `anyhow 1.0.105` (Apache-2.0; MIT OR Apache-2.0 upstream; used by `-jit`/`-object` paths), `libc 0.2.190` (tag; MIT OR Apache-2.0; our in-tree `vendor/libc` is **0.2.168** — does not satisfy `^0.2.190`), `memmap2 v0.9.11` (tag on `RazrFalcon/memmap2-rs`; MIT OR Apache-2.0 (manifest); **upstream `memmap2-rs` org is gone from GitHub — the active maintained home is RazrFalcon/memmap2-rs, 672★, pushed 2026-12-28**; provenance note, §4.6), `region v3.0.2` (tag on `darfink/region-rs`; MIT), `bitflags 1.3.2` (tag; `MIT/Apache-2.0` deprecated expression; our in-tree `text-shaper/bitflags` is **2.10.0** — does not satisfy `^1.0`, so 1.3.2 is required), `arbitrary v1.4.2` (tag on `rust-fuzz/arbitrary`; Apache-2.0; only via `cranelift-control`'s default `fuzz` feature — **droppable** by depending with `default-features = false`, dropping the fuzz harness dep entirely), `heck 0.5.0` (**no tags upstream** — pinned by commit `070693322aee7c5c7fbee7c9964bf8d7d3a29c96` "Publish v0.5.0", Apache-2.0, `rust-version = 1.56`; build-time only via `cranelift-codegen-meta`), plus already-vendored `proc-macro2 1.0.113` / `quote 1.0.47` / `syn 2.0.119` / `unicode-ident 1.0.12` / `stable_deref_trait 1.2.0` / `foldhash 0.2.0` / `smallvec-adjacent` crates reusable as-is.
- **Build result with Rust 1.97.0:** after path-wiring the above, `cargo check` (and a real **JIT smoke**: `cranelift-native` → `JITModule` → JIT-compile `fn answer() -> i32 { 42 }` → invoke → `42`) **succeeds**: `isa=x64`, `jit_answer=42`, `PROBE_OK`. Two required environment notes: (a) `allocator-api2` (all versions ≥ 0.2.18) fails `dangerous_implicit_autorefs` (deny-by-default lint in current rustc; the crate is edition 2018) on **path-vendored** builds → builds need `--cap-lints=warn` (registry-resolved builds receive cargo's automatic `--cap-lints=allow`, which is why upstream never sees this); record as impl decision (ADR-0065 §Context, owner decision G6). (b) `--cap-lints=warn` is a lint cap, **not** a source change; no vendored file is edited except `Cargo.toml` assembly-only adjustments already sanctioned by the PD-46 recipe (cfg(windows)/wasi/mach2 dependency sections dropped; `[lints] workspace = true` stripped; workspace-inherited keys resolved).
- Size estimate (uncompressed, excluding `memchr`'s ~46 MB test corpus which would not be vendored): **≈ 25–30 MB**; plus `Cargo.lock` additive path entries (**zero** `source =` lines, PD-7 intact); `[workspace] exclude` gains the new `vendor/cranelift/` dirs; `deny.toml` gains **two** allow-list entries (`Apache-2.0 WITH LLVM-exception`, `Unlicense`) — both are gate changes requiring owner sign-off (ADR-0065; decision G5).
- CI cross-host provisionability: **trivially yes** — the vendored tree is in-repo; no apt, no network beyond checkout; only the Rust toolchain is needed (MSRV leg 1.97.0 covers `rust-version` 1.97.0 crates). JIT/ASan legs are new CI jobs to be commissioned at impl-1 (PD-38-style: start-as-`BLOCKED-resource` until observed once; never `continue-on-error`).

### 4.5 Candidate D — in-tree minimal IR→machine emitter (self-hosted)

- Zero new deps, full control, and exactly the wrong place to spend correctness capital: x86-64 encoding, register allocation, relocations, unwind info, and trap semantics re-implemented from scratch for a v0.1 experimental backend. No plan clause authorizes it; ADR-0003 already rejected the class. **Rejected** (ADR-0064 §Alternatives). Recorded for completeness as the commission required a serious alternative to be considered.

### 4.6 What is unverifiable locally (explicit)

- **LLVM anything** (Candidate A/B): no local tool, no apt, no packages — all LLVM conclusions are CI-pending or owner-preconditioned (§4.2/§4.3). Candidate B additionally carries the `llvm-sys` provenance gap (§4.3).
- **1.100.1 behavior:** not installable locally (PyPI lacks the wheel); CI is the only 1.100.1 evidence channel (OQ-1 leg).
- **CI performance/flake behavior** of a future Cranelift leg — nothing is claimed; impl-1 must observe it.
- **`cargo-deny` re-evaluation** with the two new allow-list entries — cannot run: `cargo audit`/`cargo deny` fetch the advisory DB from the network at CI time (offline locally); the allow-list edit itself is trivial but is a supply-chain gate ⇒ owner sign-off (G5).
- **Provenance residuals accepted by the recipe:** `memmap2`'s home moved (`RazrFalcon/memmap2-rs`, Apache-2.0, active) — the pin is the tag on the maintained home, recorded as such, not as "upstream"; `libm 0.2.16` lives in `compiler-builtins` (not the archived-feeling `rust-lang/libm`), extracted subtree-only; `heck 0.5.0` is a **commit pin** (no tags exist); `allocator-api2` needs the `--cap-lints=warn` note above. Codeload gzip bytes are **not** time-stable (PD-46: tarball sha256 is informational, identity = commit/tag + tree digest).
- **Zero differential programs were executed this session** — by design (no implementation); the probe crate compiled and ran only the arithmetic identity above, which is scratch evidence of toolchain feasibility, **not** evidence of backend correctness.

## 5. Design overview

### 5.1 Where Backend-1 slots in (interface)

- New crate: **`compiler/nexa-codegen-cranelift`** (sibling of `nexa-codegen-c`), `#![forbid(unsafe_code)]`, implementing `nexa_codegen::CodegenBackend` (`CODEGEN_ABI_VERSION = 1`). `nexa-codegen` and `nexa-codegen-c` are **not modified** (except: none). `nexa-mir` is **not modified**. CLI flag wiring (`nexa build --backend=cranelift [--emit …]`) lands in impl-1 as an additive, opt-in option with Backend-0 as the unchanged default (`--backend=c11` implied); no default change; no `--emit` semantics change.
- `CodegenOutput`: `backend_name = "cranelift"`, `emitted_c: None`, `debug_map_json: None` until the debug-info slice (ADR-0066 §6); `codegen_c_ms` repurposed? **No** — new additive fields would break the frozen struct; reuse `cc_link_ms` for "back-end code-generation milliseconds" is **rejected** (semantic drift); impl-1 records timings in the harness, not in `CodegenOutput`, unless the owner commissions an additive `codegen_native_ms` field (a `nexa-codegen` API addition — allowed: not frozen, but it *is* a public-struct change; flagged as owner decision G9).
- **Frozen allowlist: NONE.** The crate is new; `nexa-codegen`'s trait doc already names Cranelift as a Tier-1 plug-in; the trait is consumed, not altered.

### 5.2 Reuse map

| Existing contract / substrate | Reused as | Backend-1 delta |
|---|---|---|
| `nexa-mir::VerifiedMir` (monomorphized, explicit drops) | the **only** codegen input | none — MIR stays the contract; no FIR/CLIF-specific annotations in MIR |
| `nexa-codegen::CodegenBackend` trait (`CODEGEN_ABI_VERSION = 1`) | plug-in point | implemented by the new crate |
| `nexa-codegen::{CodegenOptions, CodegenOutput, ArtifactMetadata, TargetSpec, TargetTriple, known_targets}` | configuration + result | none (except optional codegen-native telemetry field, G9) |
| `nexa-codegen::linker` (host C toolchain discovery) | **not used** by JIT path | AOT path reuses it unchanged (object → `cc` link) — actually reuses the host cc **driver**, not cargo |
| `nexa-mir::optimize_mir` (O0/O1/O2) | runs before backend either way | unchanged; backend opt-level is orthogonal (ADR-0067) |
| Runtime `nxr_*` C ABI (`runtime/nxr-core/nxr_core.h`) | the **same** symbol set generated code calls | none — identical ABI (ADR-0066 §4) |
| C11 fixture corpus (`compiler/nexa-codegen-c/tests/*.rs` fixtures — hello-world, numeric/overflow, enum-match ownership, partial-move cleanup, state one-shot cleanup, async e2e, sync-reactive e2e, timer e2e, handler-async e2e) | **differential corpus** | same binaries, same scenarios, run under both backends |
| `nexa.debug.map/v1` (`nexa-codegen-c/src/debug_map.rs`, `--debug-map`) | stays owned by Backend-0 in impl-1..3 | Backend-1 debug slice (ADR-0066 §6) reuses the format, appends `generated_by: "cranelift"`; format version unchanged |
| `tools/verify/framebuffer_check.py`, `tools/security/unsafe_inventory.py`, 13F's golden machinery | unchanged | none touched this session; impl-1 adds its differential harness under `tools/verify/` or `compiler/nexa-codegen-cranelift/tests/` (proposal: tests dir, G8) |

### 5.3 Target-triple mapping

| `TargetSpec` triple (host path) | Cranelift ISA | Object path (`cranelift-object`) | JIT path (`cranelift-jit`) |
|---|---|---|---|
| `x86_64-unknown-linux-gnu` | `x64` (`cranelift-native`) | `x86_64-unknown-linux-gnu` object | system-v AMD64, `default_call_conv = SystemV` on Linux x86-64 |
| `aarch64-unknown-linux-gnu` | `arm64` | AARCH64 object | AAPCS64 |
| others in `known_targets()` (Windows/macOS/wasm32/…) | `unsupported in impl-1` (fail closed, diagnostic, never silently wrong-arch output) | deferred slice | deferred slice |

Cross-host **behavioral** parity claims are limited to the differential corpus executed on the CI matrix (both baselines on Linux x86-64; aarch64 only if the runner exists — record as unverified, not claimed). Windows/macOS are *design-only* notes; not claimed, not commissioned.

### 5.4 Runtime call ABI + call-convention mapping

- Generated Backend-1 code calls `nxr_*` symbols exactly as Backend-0 does: C ABI, System V AMD64 / AAPCS64, matching the C headers; the generated `main` bridge (Backend-0's `int main(void)`) is emitted in the same shape (or the object path links the same trampoline). No Rust ABI anywhere across the boundary.
- Mangled Nexa symbols (`nx_u_…`) reuse Backend-0's scheme verbatim (including the debug-map correlation in the debug slice) so a debugger shows identical names under both backends.
- `#[repr(C)]` data layouts: MIR types are lowered to the same size/alignment rules the C11 emitter documents (`i*` two's-complement, explicit padding, no bitfield reordering); the verifier (`verify_mir`) already guarantees explicit-drop legality for both.
- **Overflow / trap mapping (the one real semantic risk).** Backend-0 emits explicit overflow checks that call a runtime abort path (deterministic exit). Cranelift instructions trap (`trap`/`trapz`) → the JIT host sees a Cranelift trap; the process must exit **identically** (same code path, same observable exit). The differential runner compares (exit code, stdout bytes) only — trap *payloads* are not compared (Cranelift trap codes ≠ C abort()). impl-1 must map every checked MIR op to an explicit call of the same abort symbol Backend-0 uses (not to a bare Cranelift `trap`), so observables match by construction. Recorded as ADR-0066 §5; if the owner prefers bare traps + normalize-exit-codes in the runner, that is a decision (G3) — it changes failure modes, so it is **not** chosen silently by this design.

### 5.5 nexa.debug.map/v1 integration

- impl-1..3: `debug_map_json: None`; `--debug-map` under `--backend=cranelift` errors honestly (`E0847`-family, exit 1) rather than emit a C-flavored map that lies. This mirrors the Stage-D1 honesty rule (ADR-0045): absent capability is reported absent.
- ADR-0066 §6 proposes the debug slice: Cranelift emits DWARF via `gimli` (already in the proposed closure, `unwind` default feature); the map gains `generated_by: "cranelift"`; `nexa.debug.map/v1` format version stays `v1`; host `gdb`/`lldb` probe unchanged. Debug info is **a separate owner commission**, not impl-1..3 scope.

### 5.6 Optimization scope (ADR-0067)

- **impl-1:** `opt_level = none` in CLIF for the differential parity bring-up (codegen correctness first). **No Nexa-level claims**; `nexa-mir` O0/O1/O2 pipeline unchanged.
- **Later slice (owner-gated):** `opt_level = speed` re-run of the identical differential corpus; any divergence is a bug, not a "tuning opportunity".
- **Deferred (not 13G):** Cranelift egraph/licm pipelines as a *default*; cross-crate LTO (owned by Backend-0's world anyway); PGO/BOLT; autovectorization; SIMD intrinsics claims — all performance-relevant, all Stage-7-method-gated (13H), none claimed here.
- MIR-level optimization parity question (does MIR O2 behave identically when consumed by two backends?) is in-scope for impl-2 as a *differential dimension* (run corpus at O0 and O2 under both backends), not as a benchmark.

### 5.7 Cross-target parity + differential validation

- **Method:** for each fixture in the Backend-0 corpus: build under Backend-0 → run → capture `(exit, stdout)`; build under Backend-1 → run → capture; byte-compare. Matrix: `{backend} × {opt-level(O0,O2)} × {fixture}`; mismatches = **zero tolerance**; harness prints a deterministic report; CI gate = exact-count match, never `continue-on-error`.
- **ASan-clean JIT path (plan requirement):** the JIT harness process runs under ASan (`-Zsanitizer=address` on the harness crate, or system ASan with the JIT mapped RWX region outside instrumentation scope — recorded honestly: **ASan does not instrument JIT-emitted code**; what ASan validates is host-side memory handling in the harness and the runtime calls made *from* JIT'd code via the C ABI). Any UAF/OOB inside the harness ⇒ not clean ⇒ impl blocked. This wording is deliberately precise so no one reads "JIT ASan-clean" as "JIT code is sanitizer-verified".
- **Golden fixture hash untouched:** `tests/framebuffer_golden.v1.json` unaffected (Backend-1 never touches `runtime/nexa-desktop`); re-verified this session.
- **Claims:** behavioral equivalence on the corpus + zero mismatches + ASan-clean harness = the *entire* parity claim. No pixel, no perf, no "production", no cross-host/cross-arch superiority claim (13H + Stage-7 method owns those).

### 5.8 CI verification strategy

| Leg | Provisioning | Status/gate |
|---|---|---|
| MSRV 1.97.0 build+test of `nexa-codegen-cranelift` (Cranelift 0.138.0; `rust-version` 1.97.0 ✓) | in-repo vendored tree; offline | new job in Nexa CI (impl-1); blocking; never `continue-on-error` |
| Differential corpus job (both baselines; matrix {backend×opt}) | in-repo; system `cc` (already required) | new job in Nexa CI (impl-2); blocking |
| ASan JIT harness job | same + sanitizer runtime (`-Zsanitizer=address`, nightly? — **or** ASan via `cc -fsanitize=address` harness shim; decided at impl-2 design detail, G7) | new job; blocking once green; BLOCKED-resource until observed green once |
| LLVM apt-llvm-dev probe job | apt on `ubuntu-latest` (expectedly provisionable; unverified) | **not commissioned this milestone**; only if owner picks LLVM (G2) or commissions the probe |
| cargo-deny re-eval with 2 new allows | CI release-gates workflow | sign-off first (G5), then impl-1 includes it |
| Doctest leg for the new crate | rustdoc present in CI 1.100.1 (OQ-1) | CI-authoritative (local 1.97.0 wheel lacks rustdoc) |

Failure posture: any new leg starts **BLOCKED-resource until it has been observed green once** (PD-38/PD-47 precedent); no auto-fix; never `continue-on-error` (PD-47).

### 5.9 Unsafe cap delta

- **Expected Δ0 for our crates.** `nexa-codegen-cranelift` is `#![forbid(unsafe_code)]`; the Cranelift/Jit invocation boundary is where unsafe would concentrate:
  - JIT path must transmute the finalized `*const u8` into a callable `extern "C" fn` (1 enumerated site) — in the **harness/test-support** crate, not the production crate; or avoided entirely by using the AOT/subprocess path for differential execution in impl-1–2 and gating the in-process JIT invocation behind a separately-commissioned cap ratification.
  - Production crate remains forbid; no new unsafe site proposed by default.
- **Vendored deps:** not scanned into the cap (PD-46 precedent; `UNSAFE_INVENTORY.md` §scope: `compiler`, `runtime`, `backend`, `tools` roots only).
- If impl-2 JIT-invocation is commissioned: exactly **one** enumerated unsafe site (transmute + call) with PD-3-style disposition text + cap-ratification PD (pattern PD-40/PD-44: 106/39 → 107/40). **Default proposal: Δ0** (AOT+subprocess differential for impl-1/2; JIT in-process runner = impl-3, owner-gated, G4).

### 5.10 Parity / performance scope

- Claimable after impl-4: "Cranelift-built Backend-0-corpus programs behave identically on the differential corpus on the CI matrix." **Nothing else.**
- Not claimable: faster/slower than Backend-0; binary size deltas; compile-time deltas; any cross-language comparison; any benchmark number — Stage-7 method (13H, benchmark vs Flutter/Kotlin, separately commissioned, currently uncommissioned and out of scope) owns those.

### 5.11 Execution order (13G-impl-1..N) + dependencies

| Slice | Content | Gate to start |
|---|---|---|
| **13G-impl-1** (after owner sign-offs G1–G10) | `nexa-codegen-cranelift` skeleton; vendored closure (PD-46 recipe, docs `vendor/CRANELIFT.md` with pins/licenses/digests); `--backend=cranelift` flag wiring (opt-in, default untouched); hello-world differential (≈5 fixtures); both baselines; new CI leg (starts BLOCKED-resource, flips after one green); deny.toml 2 allow entries | owner ADR ratification + PD-7 sign-off (G5) + CI policy (G4/G7) |
| **13G-impl-2** | numeric/overflow + ownership/enum/partial-move corpus; matrix {backend×O0,O2}; ≥ Backend-0 fixture count; zero mismatches; harness determinism; unsafe-site PD if JIT in-process path chosen (else AOT only) | impl-1 green at head |
| **13G-impl-3** | trap-mapping verification (§5.4); ASan JIT harness (if G4 chose JIT); `docs/compiler/BACKENDS.md` created (experimental status, Backend-0 = RC default); CLI help/completion text; `nexa doctor` row | impl-2 green |
| **13G-impl-4** | closure audit report; KNOWN_LIMITATIONS addendum; UNSAFE_INVENTORY row if any site ratified; 13G closure + 13H handoff note (13H still needs its own commission) | impl-3 green |
| **Debug-info slice** (optional, owner-gated) | DWARF via gimli; `generated_by` field; host probe | separate commission; not impl-1..4 |
| **LLVM follow-up** (optional, owner-gated) | apt-llvm-dev probe job; inkwell spike **only if** G2=LLVM | separate commission |

Dependencies/boundaries: **13H** (benchmarks vs Flutter/Kotlin — deferred; Stage-7 method; Backend-1 perf claims wait for it); **13E** (iOS — blocked-resource PD-9, untouched); **13C impl-3/4** (deferred PD-31, untouched); **13C/13D/13F** closed surfaces untouched; **PR #49** (owner-only); **tag `v0.1.0-rc.1`** unmoved; **13I/13J** not reached; **X-29**, **E0603**, **E0910** unchanged; **OQ-UI-20 / OQ-INV-01 / OQ-TXT-03** open/deferred as recorded; **PD-19** (thread-per-connection default), **PD-17** (kqueue design-only), **PD-25** (in-tree SHA-1 scope), **PD-2/PD-11/PD-14**, **B-1**, **A-12G-07** preserved.

### 5.12 Non-claims (restated, binding)

No LLVM/performance-superiority claim (plan §5.13G exit gate). No "production readiness" of Backend-1 — `experimental` only. No default-backend switch. No replacement of C11 emission (plan non-goal). No new platform support. No claim that JIT code is ASan-verified (§5.7). No release/marketing/comparative claim (Master Prompt §25; Part VII Stage 7). Phase 13 is **not** closed by this document.

## 6. Data layout & MIR lowering sketch (informative, not normative)

- Lowering walks `VerifiedMir` blocks → CLIF blocks; MIR CFG → CLIF CFG (1:1 for impl-1); MIR locals → CLIF `Variable`s (frontend `Variable`→ allocas; run mem2reg? **no** — impl-1 keeps `opt_level=none` and stores to stack slots; scalar replacement is a later slice).
- Aggregates/enums: MIR enum layouts (niche-less explicit discriminants as today) map to CLIF `i32/i64` payloads loaded/stored at the same offsets the C11 emitter computes — the differential proves byte-level observables, not layout internals.
- Calls: MIR `Call` to Nexa funcs → direct CLIF `call` to the mangled symbol (defined in the same module); calls to runtime (`nxr_*`) → `call` to imported C-ABI symbols (`Linkage::Import`, declared with the shared C signatures) — same linkage discipline as C.

## 7. Honest risk register

| Risk | Severity | Mitigation |
|---|---|---|
| Overflow/trap semantics differ from Backend-0 | **High** (behavioral divergence = differential failure) | §5.4 explicit-abort mapping; zero-mismatch gate; decision G3 |
| libm provenance (0.2.16 lives in `compiler-builtins` subtree; tagged `libm-v0.2.16`) | Medium | subtree-only extraction, commit-pin recorded, tree digest in `vendor/CRANELIFT.md` (G5) |
| `allocator-api2` lint-cap requirement (registry gets automatic cap; path-vendor does not) | Low-Medium | `--cap-lints=warn` in the impl-1 build config **or** vendored-manifest `[lints]` assembly (record choice in impl-1); never edit vendored source |
| CI flakiness of a new leg | Medium | start BLOCKED-resource; single green required to unblock; never `continue-on-error` |
| MSRV drift (Cranelift 0.139+ needs 1.98) | Medium | pin `v51.0.0`; `Cargo.lock` is the tripwire; advisory watch item |
| JIT RWX mapping policy on hardened kernels (dev machines) | Low | CI targets default `ubuntu-latest` (works); local dev notes; no claim beyond CI |
| Differential corpus smaller than Backend-0 corpus at impl-2 exit | Low (process) | gate is "≥ Backend-0 fixture count, zero mismatches"; counted explicitly |
| Owner picks LLVM instead | n/a | then this design pauses; Candidate-A probe job is step 1 (§8, G2) |

## 8. If the owner chooses LLVM instead (alternate path, not chosen)

1. Commission a one-shot `13G-llvm-probe` CI job on `ubuntu-latest`: `apt-get update && apt-get install -y llvm-dev libclang-dev && llvm-config-18 --version` (expectedly ≥ 18.0; unverified from here).
2. If green: inkwell-free path — `llvm-sys` via system `llvm-config`, **zero** vendored LLVM; `inkwell` via PD-46 recipe (commit pin; inkwell itself is clean, 3 crates) — **but** the system-LLVM apt leg becomes a permanent CI dependency of the crate, recorded in the eventual ADR; `deny.toml` unchanged (system lib, not a cargo source); unsafe: inkwell's unsafe is vendor-internal (not capped); our crate stays forbid.
3. If apt cannot provision: **BLOCKED-resource**; this design stands with Cranelift as the only feasible path; owner records the decision.

## 9. Plan §9.4 reconciliation (external resources)

§9.4 item 4 ("LLVM 13G — system LLVM/Clang via package manager … or inkwell; acquisition is step 1 of 13G; Cranelift crates likewise") is **satisfied by this design's Candidate C** without any external acquisition (all sources are pinned GitHub snapshots, PD-46 recipe) — the LLVM branch of §9.4 remains owner-gated and unprovisioned. Item 7 (Second host, R3) untouched.

## 10. Path note (plan exit-gate literalism) — recorded, not silently fixed

The plan's exit gate names `docs/spec/BACKENDS.md`. **No `docs/spec/` directory exists** in the tree (verified 2026-12-31). The nearest normative location is `docs/compiler/CODEGEN.md` (which documents Backend-0). This design proposes the gate path be satisfied by creating **`docs/compiler/BACKENDS.md`** at impl-3 (experimental matrix + Backend-0-remains-RC statement), and that the plan text be amended in the impl-3 commit to point there (owner decision G10). Inventing `docs/spec/BACKENDS.md` silently was rejected; leaving the gate unsatisfiable was equally rejected; the honest disambiguation is owner decision G10.

## 11. What this document does NOT do

No implementation; no crate created; no `Cargo.lock` change; no ADR accepted; no gate removed; no frozen stage touched; no CI workflow edited; no tag moved; no PR action; no release/marketing/comparative claim; Phase 13 **not** closed. PD-5's Phase-12 text unchanged (PD-48 records the revisit as additive history). OQ-UI-20 / OQ-INV-01 / OQ-TXT-03 / X-29 / E0603 / B-1 / A-12G-07 untouched.

## 12. Owner decisions required before 13G-impl-1 (G1–G12)

- **G1 — ADR-0064 ratification** (Cranelift-first Backend-1; or redirect to the LLVM path, §8).
- **G2 — Backend choice** (`--backend=cranelift` vs `--backend=llvm`; recommendation: cranelift per §4).
- **G3 — Trap-mapping semantics** (explicit abort-symbol calls [recommended] vs bare Cranelift traps + runner-normalized exit codes).
- **G4 — JIT in-process runner** (impl-2 defers to AOT+subprocess [default, Δ0]; or commission JIT transmute site + cap-ratification PD 106/39→107/40).
- **G5 — PD-7 sign-off for the proposed closure** (ADR-0065 table: ~30 vendored crates incl. `Apache-2.0 WITH LLVM-exception` + `Unlicense` allow-list additions in `deny.toml`; commit-pins for `heck 0.5.0` and `libm 0.2.16` subtree; `allocator-api2` cap-lints posture).
- **G6 — `--cap-lints=warn` policy** for path-vendored edition-2018 deps (impl-1 `.cargo/config.toml` vs manifest `[lints]` assembly — either is an assembly-only choice; no source edits).
- **G7 — CI policy**: two new jobs (`13G cranelift build+differential`, `13G ASan JIT` if G4≠default), both Nexa CI only, never `continue-on-error`, BLOCKED-resource until first observed green (PD-47 pattern).
- **G8 — Differential harness location**: `compiler/nexa-codegen-cranelift/tests/` (proposed) vs `tools/verify/`.
- **G9 — `CodegenOutput` telemetry**: additive `codegen_native_ms: Option<f64>` field (public struct change, ABI-ABI neutral but API-additive; proposed: yes, tiny) vs harness-side timing (default if declined).
- **G10 — Plan gate path**: amend plan §5.13G gate `docs/spec/BACKENDS.md` → `docs/compiler/BACKENDS.md` (recommended), or create new `docs/spec/` tree (not recommended).
- **G11 — PD-48 acknowledgement** (already recorded this session as the PD-5 revisit record; ratify as the canonical revisit reference).
- **G12 — Cross-arch differential scope**: Linux x86-64 only (default) vs also aarch64 CI leg (if runner available) vs defer entirely to post-13G.

## 13. Commits

This design doc + ADR-0064/0065/0066/0067 + ADR index + plan §5.13G additive status + PD-48 + this report land in **one** docs-only commit on `arena/7debe82d-nexa`; push follows; CI conclusions observed via API afterwards (addendum in the report if materially different from the resting state). Zero commits ⇒ BLOCKED (not triggered).
