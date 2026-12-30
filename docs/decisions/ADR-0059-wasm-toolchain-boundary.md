# ADR-0059: WASM toolchain boundary for the web renderer — `wasm32-unknown-unknown`, raw exports, no new crates (Phase 13D)

- **Status:** **Accepted — 13D-impl-1 scope only** (2026-12-29, owner; PD-36). Scope: 13D only, and within it solely the impl-1 toolchain posture: crate `runtime/nxr-web` (`cdylib`+`rlib`, rust-version 1.97), raw safe exports + `thread_local!` handoff, zero new crates.io deps (PD-7; `Cargo.lock` byte-identical), zero new unsafe sites (Δ0; `unsafe_code = "forbid"` inherited), local verification via the 1.97.0 wheel (wasm std present; probe observed), CI wasm32 leg via `rustup target add wasm32-unknown-unknown` on the pinned 1.100.1 (PD-38), `rust-toolchain.toml` unchanged, OQ-1 untouched. Reproduction of the ≤8 MiB artifact budget measurement belongs to impl-1; it remains informational (PD-36), not a gate. No other slice of this ADR is authorized.
- **Date:** 2026-12-29 (UTC)
- **Related:** `docs/architecture/PHASE_13_13D_WEB_RENDERER_DESIGN.md` (§2.2/§2.4, §11); ADR-0017 (toolchain policy); ADR-0013 (provisioning); ADR-0058 (architecture); ADR-0057/PD-31 (untouched scopes); PD-7 (no new deps), PD-10 (`nexa fmt` fail-closed — unchanged), PD-11 (freeze default), PD-18 (unsafe ceiling 97/37), PD-13 (universal locking); `docs/tooling/SANDBOX_RUST_SETUP.md`
- **Resolves (proposed):** which target, which toolchain legs, which interop mechanism, which dependency posture the 13D artifact uses
- **Does not resolve:** any new dependency (none); pixel-verification leg policy (D3); the `rust-toolchain.toml` pin (unchanged); OQ-1 (unchanged); any packaging/publication (PD-6/PD-1)

## Context (verified this session)

- **Local wheels (offline PyPI hosts only):** `arena-rust-toolchain[all]==1.97.0` ships `rust-std-wasm32-unknown-unknown` (manifest present); probe `cargo check -p nexa-ui --target wasm32-unknown-unknown --offline` → FINISHED (warnings only, pre-existing vendored text-shaper lints). The 1.100.1 `rustc-bin`/`rustc-bin-driver`/`rustc-bin-llvm` wheels ship host-only std; no wasm std wheel exists on the reachable PyPI hosts (`rust-std*`, `rustc-std*`: no matching distributions).
- **CI (GitHub-hosted ubuntu-latest, network available):** `dtolnay/rust-toolchain` with `targets: wasm32-unknown-unknown` installs the component for the pinned 1.100.1; the OQ-1 job pattern already provisions toolchains this way; a 1.97.0 wasm leg is equally possible (MSRV job installs 1.97.0 today).
- **No clang** locally (`clang: command not found`); plan fallback (a) unavailable; plan fallback (b) (owner-authorized wasm-bindgen/web-sys) explicitly evaluated and **rejected here** (ADR-0058 §Decision 3).
- **npm reachable** (canvas install still fails offline; jsdom no rasterizer) — irrelevant to the Rust boundary; only the optional Leg C depends on npm (D3).
- **Node v22.22.3** present (Leg A; zero deps needed).
- Workspace: `rust-version = "1.97"`, edition 2024, resolver 3, `[workspace.lints.rust] unsafe_code = "forbid"`, lockfile workspace-only (0 registry packages), PD-7 in force, PD-13 locking in force.

## Decision (Proposed)

1. **Target `wasm32-unknown-unknown`**, crate runtime/nxr-web (impl-1, not yet created) (new workspace member; `crate-type = ["cdylib"]`; `publish = false`; inherits workspace lints ⇒ `unsafe_code = "forbid"`).
2. **Toolchain legs:** (i) local/sandbox verification = **1.97.0 wheel** (the only local wasm-std-capable toolchain; already the owner-accepted MSRV posture for verification); (ii) CI = **rustup `targets: wasm32-unknown-unknown` on the pinned 1.100.1** (preferred; reuses OQ-1 provisioning pattern) or a 1.97.0 wasm CI leg — **owner picks in D2**; either satisfies "both baselines" without touching the pin or OQ-1. `rust-toolchain.toml` unchanged.
3. **Interop: raw exports only.** Safe `#[no_mangle] pub extern "C" fn` exports + a `memory` export consumed via the standard `WebAssembly.Memory` object; frame buffer handoff via `thread_local!` `RefCell<Vec<u8>>`; JSON payload (design §6.5) crosses the boundary; **no imports from JS into Rust** in v0.1 (the dispatcher/painter reads artifacts). If a future need arises (e.g. `performance.now()` injection), it enters as host-supplied plain arguments (`now_ms: u64`), never as an import.
4. **No new crates.io dependencies.** Specifically not proposed: `wasm-bindgen`, `web-sys`, `js-sys`, `wasm-pack` (tool only), `console_error_panic_hook`, `wee_alloc`, `getrandom/js`, `serde/serde_json` (canonical JSON is hand-written in-tree, as in `DisplayList::to_json`). `Cargo.lock` stays **byte-identical**; PD-13 holds automatically.
5. **Size posture (measure, don't promise):** artifact budget proposal ≤ **8 MiB** total (wasm + fonts + host js/css/html); impl-1 measures and reports; workspace `release` profile changes (if wanted for `opt-level="s"`/LTO) are additive, separate, and owner-approved in impl-4 (D9); no change proposed here.
6. **Panic = trap** (engine abort policy): host surfaces a labelled `[structural-error]` overlay; no `catch_unwind`; no resume attempt; frame-path panics are forbidden by review and by determinism tests.
7. **Feature use:** only `--target wasm32-unknown-unknown` defaults; no `build-std`; no nightly flags; no atomics/threads/SIMD in v0.1 (recorded; not claimed).
8. **Frozen allowlist: NONE.** New crate + CI job (one job, in impl-1) + docs. No parser/sema/HIR/MIR/codegen edits; `nexa-codegen-c` untouched; generated-C ABI untouched.
9. **Unsafe posture:** zero new unsafe sites; workspace lint `forbid` enforces; `unsafe_inventory.py --check` must remain **97/37**; any required exception ⇒ **STOP → BLOCKED** + new narrow ADR + PD-3/PD-18 disposition (none is anticipated — this ADR exists to make that mechanical).
10. **reproducibility:** `cargo build --locked --release --target wasm32-unknown-unknown` in impl-1 must produce a content-stable `.wasm` on two clean builds (compare `sha256`); recorded in the impl-1 report (no reproducibility claim beyond what is observed).

## Alternatives considered

(A) **wasm-bindgen + web-sys** — rejected: PD-7 (multiple new crates + proc-macro chains), glue codegen to review, version pinning burden, zero functional gain (design decision 3 of ADR-0058 notes the pull boundary is already minimal). If ever needed, it requires its own ADR + per-item PD-7 record — revisit trigger §Revisit.
(B) **emscripten/wasi-sdk C11 path** — rejected: unavailable; out of scope; predicated on ADR-0003 Cranelift/LLVM adjacency we do not have.
(C) **WASI (`wasm32-wasip1/wasip2`)** — rejected for the browser artifact: no in-browser WASI runtime; component-model/WASI-0.3 stays plugin-scoped (PD-4; E0846) — unrelated to this renderer.
(D) **Nightly-only `build-std` + `atomics`** — rejected: policy violation-class complexity for zero gate.
(E) **Keep 1.97.0 as the only wasm leg (no 1.100.1 CI wasm)** — acceptable fallback if rustup target installation is flaky on runners; recorded as D2 option; not preferred (dual-leg is cleaner and matches the two-toolchain pattern).

## Consequences

- The web artifact builds everywhere the workspace builds plus one rustup component (CI) and the 1.97.0 wheel locally — no new org-level tooling.
- The JS surface is intentionally tiny (`instantiateStreaming`, `WebAssembly.Memory`, `TextDecoder`, `FontFace`, Canvas 2D); review of host.js is a docs-chapter-sized task, not a codebase.
- All future 13D impl sessions inherit the mechanical guardrails: lints `forbid` unsafe; lockfile frozen; pin unchanged; unsafe 97/37.

## Revisit criteria

Only via a new ADR + owner PD-7 record for each new crate: (i) `wasm-bindgen` for richer DOM interop or exceptions; (ii) `serde_json` for artifact parity with future non-Rust engines (not wanted today); (iii) sub-4 MiB hard requirement (then `opt-level="s"`/LTO/subsetting proposal with measurements); (iv) atomics/SIMD for a measured hot path (none claimed). None of these is authorized by this ADR.

## Implementation plan

Fold into 13D-impl-1 (crate skeleton, exports, buffer protocol, CI job proposal, `cargo check --target` gate, reproducibility check) — no separate session.


---

**ERRATUM (2026-12-30, PD-40/PD-41/PD-42).** All references to "97/37" in this ADR (clause 9's gate wording and the guardrails note) are superseded by PD-40: the inventory cap is ratified at **104/38**. The 7 `nxr_web_*` FFI export symbols (`#[unsafe(no_mangle)] pub extern "C" fn`, no unsafe bodies) are baselined as FFI exports (`bounded`, `accepted`, PD-41; revisit criterion: host retains pointers / streaming with held references ⇒ re-classify before merge). The construction claim (no `extern "C" {}` import blocks; zero new unsafe operations; `forbid`) is unchanged in substance; the "zero new sites" bookkeeping wording was inaccurate against the repository scanner, which counts export definitions — corrected by PD-40 with owner ratification. Scanner refinement deferred as OQ-INV-01 (PD-42); not BLOCKED. The acceptance scope (impl-1 only) is unchanged.
