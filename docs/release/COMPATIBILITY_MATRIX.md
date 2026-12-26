# Compatibility Matrix — Targets, Adapters, Toolchains

> **Document status:** Created in Phase 12B (2026-12-25) per decision PD-1
> (`docs/release/PHASE_12_DECISIONS.md`). Rows mirror machine-readable
> sources (`nexa targets`, `adapters/*/adapter.toml`) verbatim; promotion
> of any row needs fresh run evidence (12G/12H).
> **Release claim:** **none.** Nothing here certifies a platform beyond the
> cited evidence. Phase 12 is `INCOMPLETE`.
> **Related:** `docs/release/SUPPORTED_FEATURES.md`,
> `docs/release/CLAIM_MATRIX.md`, `docs/interop/LANGUAGE_SUPPORT_MATRIX.md`.

## 1. Host / cross targets (`nexa targets` source of truth)

Source: `compiler/nexa-codegen/src/target.rs` (`known_targets()`), surfaced
by `nexa targets` and `nexa doctor` check 2. Tier labels are reproduced
exactly; this document does not promote any row.

| Triple | `nexa targets` tier | Evidence | Notes |
|---|---|---|---|
| `x86_64-unknown-linux-gnu` | verified | Baseline suites green at the 12B head on Rust 1.97.0 (1,228/0/123) and 1.100.1 (1,298/0/159) — see `reports/PHASE_12_12B_REPORT.md` §2; Phase 05 gcc-12/ASan+UBSan history in the doctor note | Only verified host. Doctor note is a *dated Phase 05* claim, not a current-head certification (claim matrix C-07) |
| `aarch64-unknown-linux-gnu` | experimental | Descriptor exists; cross-compiler + sysroot required | Unverified end-to-end |
| `x86_64-pc-windows-gnu` | planned | — | Requires MinGW-w64; no runner evidence (PD-9) |
| `x86_64-pc-windows-msvc` | planned | — | Requires MSVC/clang-cl; no runner evidence (PD-9) |
| `x86_64-apple-darwin` | planned | — | Requires Apple Clang/macOS SDK (PD-9) |
| `aarch64-apple-darwin` | planned | — | Requires Apple Clang/macOS SDK (PD-9) |
| `aarch64-linux-android` | planned | Renderer evidence is separate: `nxr-mobile` Canvas pixel renderer verified on x86_64 **emulators** in CI (`android-9g.yml`, older head 2e24431; refresh at RC head is 12G) | Tier stays `planned`; emulator evidence does **not** promote it. No physical-device claim (PD-1/PD-9) |

## 2. Interop adapters (`adapters/*/adapter.toml` source of truth)

| Adapter | `verification` | RC claim |
|---|---|---|
| `c-abi` | verified | Supported (SysV x86_64 scope in manifest; `tests[].verified = true`) |
| `python-embedded` | experimental | Not a verified claim; never reported verified-compatible |
| `android-jni` | designed | No support claim |
| `flutter` | designed | No support claim |
| `kotlin-jvm` | designed | No support claim |
| `react-native` | designed | No support claim |
| `wasm-plugin-host` | designed | No support claim; WASI 0.3 execution unavailable, fails closed `E0846` (PD-4) |

`nexa adapter compat --require-verified` enforces the same boundary in CLI.

## 3. Toolchain matrix (workspace development)

| Toolchain | Suites that run | Evidence |
|---|---|---|
| Rust 1.97.0 (MSRV floor, `rust-version = "1.97"`) | `cargo test --workspace --lib --tests --offline --locked` (no rustdoc in the sandbox wheel → doctests via 1.100.1) | 1,228 passed / 0 failed / 123 suites at 12B start (12B report §2) |
| Rust 1.100.1 (pinned, `rust-toolchain.toml`) | `cargo test --workspace --offline --locked` incl. doctests (requires `RUSTDOCFLAGS` in the sandbox, see `docs/tooling/SANDBOX_RUST_SETUP.md` §2) | 1,298 passed / 0 failed / 159 suites full; `nexa*` subset 1,232/0/156 by the Phase 11 counting method (12B report §2) |

CI (`ci.yml`) exercises both: MSRV job (1.97.0 fmt/clippy/tests) and OQ-1
gate (1.100.1 build/fmt/clippy/tests/doctests) plus the Interop job.

## 4. Per-language interop (observed)

| Boundary | State | Evidence |
|---|---|---|
| Nexa ↔ C | Verified (C ABI + NIDL, mathkit example) | Interop CI job; `examples/interop/mathkit/run.sh --check` |
| Python → Nexa/C (ctypes) | Experimental | `python-embedded` adapter; mathkit Python leg |
| Node → C (example addon) | Example-grade | mathkit Node leg in Interop job |
| JNI / Kotlin / Flutter / React Native / WASM components | Designed | Adapter manifests (`designed`); no verified claim |

## 5. Hardware-profile labels

Sandbox measurements (if any in 12F) use the PD-12 substitute label
`SB-2C4G` (2 vCPU, ~3.9 GiB RAM, no KVM). `HW-DEV-STD` and `HW-MOB-LOW`
remain **unmeasured**; desktop/sandbox numbers are never reported as
device results (Master W8).

## 6. Honest gaps (no silent promotion)

- Android emulator evidence predates the 12B head (2e24431); re-run at the
  RC head belongs to 12G (manual dispatch authorized under PD-6).
- No Windows/macOS/iOS/physical-device evidence exists (PD-9 BLOCKED).
- Independent-rebuild and signing provenance do not exist yet (12C design,
  PD-6); the RC publishes no binaries (PD-1).
