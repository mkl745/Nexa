# Compatibility Matrix — Targets, Adapters, Toolchains

> **Document status:** Created in Phase 12B (2026-12-25); refreshed in
> Phase 12H (2026-12-26) with the Phase 12G observed-CI evidence. Rows mirror
> machine-readable sources (`nexa targets`, `adapters/*/adapter.toml`)
> verbatim; promotion of any row needs fresh run evidence (12G did not
> promote anything; nothing here promotes anything either).
> **Machine check:** `tools/release/platform_matrix.py --check` (runs in
> `ci.yml`) fails if this document's snapshot rows drift from the binary.
> **Release claim:** describes the platform matrix as evidenced at the Phase
> 12H head. The release decision is recorded in
> `reports/PHASE_12_REPORT.md` — this document is not itself a release.
> **Related:** `docs/release/SUPPORTED_FEATURES.md`,
> `docs/release/CLAIM_MATRIX.md`, `docs/interop/LANGUAGE_SUPPORT_MATRIX.md`,
> `docs/release/evidence/platform_evidence.json`.

## 1. Host / cross targets (`nexa targets` source of truth)

Captured verbatim from the binary (see
`docs/release/evidence/platform_targets.txt`); tier labels are reproduced
exactly.

| Triple | `nexa targets` tier | Evidence | Notes |
|---|---|---|---|
| `x86_64-unknown-linux-gnu` | **verified** | CI: Nexa CI run `51946205303` job *MSRV floor (1.97.0)* (head `0180b75`), Release Gates run `51946205310` job *Reproducibility*; green at every 12G head (`86d7426`: `51966246878`; `ece6d21`: `51968390960`; `9f875aa`: `51969485011`/`51969492082`); local 1.97.0/1.100.1 baselines re-verified in 12H (1,248/0/128; 1,318/0/164) | Only fresh-verified host. Compile+link+execute on Linux x86-64 only; not a macOS/Windows statement |
| `aarch64-unknown-linux-gnu` | experimental | Descriptor exists; cross-compiler + sysroot required | Unverified end-to-end |
| `x86_64-pc-windows-gnu` | planned | — | Requires MinGW-w64; no runner evidence (PD-9) |
| `x86_64-pc-windows-msvc` | planned | — | Requires MSVC/clang-cl; no runner evidence (PD-9) |
| `x86_64-apple-darwin` | planned | — | Requires Apple Clang/macOS SDK (PD-9) |
| `aarch64-apple-darwin` | planned | — | Requires Apple Clang/macOS SDK (PD-9) |
| `aarch64-linux-android` | planned | Emulator CI green at the 12G head: run `51968395913` and `51969492078` (`Android 9G Integration`, 6/6 jobs, APK ≤6,106,592 B, `android-9g.yml`) | **Tier stays `planned`**: emulator evidence is *not* target verification. One observed input-job flake (A-12G-07) — the row promotion requires the harness fix + device evidence, neither exists (PD-9) |

## 2. Interop adapters (`adapters/*/adapter.toml` source of truth)

Captured verbatim (`docs/release/evidence/platform_adapters.txt`); no
promotion performed.

| Adapter | `verification` | RC claim |
|---|---|---|
| `c-abi` | **verified** | Supported (SysV x86_64 scope in manifest; CI Interop job — run `51946205303` job *Interop example (C, Python, Node)*; local re-runs 12G and 12H: `add=42`, `scale=6,-8`, `checksum=2282810`, exit 0) |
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
| Rust 1.97.0 (MSRV floor, `rust-version = "1.97"`) | `cargo test --workspace --lib --tests --offline --locked` (no rustdoc in the sandbox wheel → doctests via 1.100.1) | **1,248 passed / 0 failed / 128 targets** at the 12G head; re-verified identical in 12H (§2.3 of the 12H report) |
| Rust 1.100.1 (pinned, `rust-toolchain.toml`) | `cargo test --workspace --offline --locked` incl. doctests (`RUSTDOCFLAGS` required in the sandbox — `docs/tooling/SANDBOX_RUST_SETUP.md` §2) | **1,318 passed / 0 failed / 164 targets** at the 12G head; re-verified identical in 12H |

CI (`ci.yml`) exercises both: MSRV job (1.97.0 fmt/clippy/tests) and OQ-1
gate (1.100.1 build/fmt/clippy/tests/doctests) plus the Interop job; all green
at the final 12G heads and on every 12H push (ledger: 12G report §8.3; 12H
CI rows recorded in `reports/PHASE_12_12H_REPORT.md`).

## 4. Per-language interop (observed)

| Boundary | State | Evidence (re-verified 2026-12-26 unless dated otherwise) |
|---|---|---|
| Nexa ↔ C | Verified (C ABI + NIDL, mathkit example) | Interop CI job green at every 12G head; `examples/interop/mathkit/run.sh --check` re-run → **ALL INTEROP CHECKS PASSED**; `c_caller/run.sh` → `add=42`, `scale=6,-8`, `checksum=2282810` |
| Python → Nexa/C (ctypes) | Experimental | `python-embedded` adapter; mathkit Python leg green in the 12H run |
| Node → C (example addon) | Example-grade | mathkit Node leg green in the 12H run |
| JNI / Kotlin / Flutter / React Native / WASM components | Designed | Adapter manifests (`designed`); no verified claim; no support claim may cite them |

## 5. Hardware-profile labels

Sandbox measurements use the PD-12 substitute label **`SB-2C4G`** (2 vCPU,
~3.9 GiB RAM, no KVM). `HW-DEV-STD`, `HW-DEV-LOW` and `HW-MOB-LOW`
remain **unmeasured**; the `PERFORMANCE_TARGETS.md` §2 false
"matches current sandbox = Yes" entry was corrected in 12H (H-2). No
desktop/sandbox number is ever reported as a device result.

## 6. Honest gaps (no silent promotion)

- Android matrix is emulator-only; it was re-run at the 12G head (runs
  `51968395913`, `51969492078`, 6/6) after a red observation at `dcb8123`
  (run `51967486188`, 5/6 — `A-12G-07`, §7.4 of the 12G report). The flake
  is unfixed and documented.
- No Windows/macOS/iOS/physical-device evidence exists (PD-9 BLOCKED); those
  rows stay `planned` until runners/devices are provisioned.
- Independent-rebuild (R3), signing provenance and any publication do not
  exist; PD-1 declares the RC **source-only** (12H records the decision in
  `reports/PHASE_12_REPORT.md`).
- `python-embedded` remains experimental: zero execution evidence at any
  Phase 12 head.
- `aarch64-linux-android` stays `planned` despite the emulator-green Canvas
  renderer — the two are different claims (12G §5.2).
