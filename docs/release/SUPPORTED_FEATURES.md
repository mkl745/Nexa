# Supported Features — Source-Only Release Candidate Scope

> **Document status:** Created in Phase 12B (2026-12-25) per decision PD-1
> (`docs/release/PHASE_12_DECISIONS.md`). Refreshed in **Phase 12G**
> (evidence ledger: `reports/PHASE_12_12G_REPORT.md` §5–§8) and **Phase
> 12H** (2026-12-26, release decision: `reports/PHASE_12_REPORT.md`).
> **Release claim:** see `reports/PHASE_12_REPORT.md` — this inventory
> describes what the source-only RC claims, row by row, with the evidence
> that backs each claim at the claiming head. If no RC is declared there,
> this document describes the would-be RC scope only.
> **Related:** `docs/release/COMPATIBILITY_MATRIX.md`,
> `docs/release/CLAIM_MATRIX.md`, `docs/release/KNOWN_LIMITATIONS.md`,
> `docs/release/PHASE_12_PLAN.md` §7.3.

## How to read this document

Status vocabulary is Contract §3: *Implemented*, *Partially implemented*,
*Prototype*, *Planned*, *Unsupported*. “Supported (RC)” means inside the
PD-1 source-only scope with an evidence pointer. Anything not listed here
as supported is **not** an RC claim, even if code exists.

## PD-1 scope statement (normative for the RC)

- **Form:** source-only. No signed binary releases; users build from source
  at a recorded revision (checksum manifest for the source tag only).
- **In scope:** Nexa Language Core (Compact + Pro); Backend-0 (C11);
  `nxr-core` + `nxr-server` + `nxr-mobile` (Android pixel renderer verified
  on CI emulators via Canvas); HTTP + SQLite + async (thread-per-connection
  per ADR-0018/0019); C ABI interop; CLI; LSP L1+L2; agent serve (read +
  write methods); NACR; package manager; Studio (headless); TUI/SVG/
  screenshot/Web viewers.
- **Out of scope:** iOS/desktop/web native renderers; public registry;
  Wasmtime/WASI 0.3 execution; LLVM/Cranelift backends; physical-device
  Android verification.

Memory-safety wording is the PD-2 safe-subset claim (see
`docs/specification/SECURITY_MODEL.md` §7): no unqualified
“memory-safe language” claim is made.

## Feature inventory

| Feature | Status (RC) | Evidence pointer | Limitations / owner |
|---|---|---|---|
| Language Core — Compact + Pro surfaces, one semantic model | Implemented (PD-2 wording) | Baselines green at the 12G/12H head (1.97.0: 1,248/0/128; 1.100.1: 1,318/0/164); `reports/PHASE_12_12G_REPORT.md` §12 | Fenced Core debts P0.1/P0.2/P0.3/P1.1 + E0920 gates are explicit non-claims; frozen parser/sema/HIR |
| Backend-0 (C11) native codegen | Implemented — sole RC backend (PD-5) | `compiler/nexa-codegen-c`; Phase 05/11 reports | LLVM/Cranelift out of scope (PD-5) |
| `nxr-core` runtime | Implemented | `runtime/nexa-runtime-core` suites | See `KNOWN_LIMITATIONS.md` |
| `nxr-server` (HTTP/1.1, SQLite, async) | Implemented (bounded) | `backend/nexa-server`, `runtime/nexa-http`/`nexa-db`/`nexa-async` suites | Thread-per-connection (ADR-0018/0019); no load/chaos evidence yet (12E) |
| `nxr-mobile` Android (Canvas renderer) | Partially implemented | `.github/workflows/android-9g.yml` emulator runs at the 12G head — run `51968395913` and `51969492078` (6/6 jobs; APK ≤6,106,592 B); one API 35 input-job flake observed and documented (A-12G-07) | Emulator-only; **no physical-device claim** (PD-1/PD-9); compiler target row stays `planned` |
| C ABI interop + NIDL | Implemented | `adapters/c-abi` (`verification = "verified"`); Interop CI job | SysV x86_64 scope per adapter manifest |
| CLI (`new/init/check/build/run/test/fmt/clean/doctor/targets/…`) | Implemented | `compiler/nexa/tests/cli_tests.rs`; CI smoke flow | Whole-file `nexa fmt` refuses commented files (PD-10 fail-closed; `OQ-EDT-01` remains OPEN) |
| LSP Stages L1+L2 (stdio) | Implemented | `compiler/nexa-lsp`; `docs/tooling/LSP_DEBUGGER_PROFILER.md` | Warm index / native DAP timing open (`OQ-LSP-01/02`); D2 → `E0847` |
| Agent serve (read default, write-gated) | Implemented (v1 bounded) | `compiler/nexa-agent`, `compiler/nexa-edit`; ADR-0009/0034/0041 | `OQ-AGT-01/02/03`, `OQ-EDT-02` preserved OPEN |
| NACR Stages A–E | Implemented (safe subset) | `compiler/nexa-recovery`; `docs/compiler/RECOVERY_ENGINE.md` | `OQ-REC-01/02` preserved OPEN |
| Package manager (local/offline) | Implemented (local only) | `compiler/nexa-pkg`; `docs/tooling/PACKAGE_MANAGER.md` | No public registry (PD-1); `OQ-REG-01/02` OPEN; `OQ-PKG-02` resolved by PD-13 (universal optional-dep locking, 12D) |
| Studio (headless) | Prototype (read-only boundary) | `docs/tooling/STUDIO.md` | Browser mutation / inspector transport not delivered |
| Preview: TUI / SVG / screenshot / Web viewer | Implemented as preview | `tools/nexa-preview`; Phase 10 reports | Screenshot is SVG-only; PNG exits 2 honestly (`OQ-PRV-01` OPEN) |
| Interop adapters beyond C ABI | Experimental / Designed — **not RC-supported claims** | `adapters/*/adapter.toml`; `COMPATIBILITY_MATRIX.md` | `python-embedded` experimental; JNI/Flutter/Kotlin/React-Native/WASM-host designed only |
| Host target `x86_64-unknown-linux-gnu` | Supported-verified | `nexa targets`; baseline evidence in `COMPATIBILITY_MATRIX.md` | Only verified host target |
| Plugin execution | Reference sandbox only | `compiler/nexa-plugin` (`E0846` fail-closed) | Wasmtime/WASI 0.3 **Unsupported** (PD-4); `OQ-PLG-02` OPEN |

## Explicitly not supported (no RC claim)

- Signed/published binary artifacts and any release provenance beyond a
  source-tag checksum manifest (PD-1; provenance machinery is 12C design).
- iOS, Windows, macOS targets (all `planned` in `nexa targets`); aarch64
  Linux is `experimental` only.
- Physical-device Android behaviour (emulator evidence only; PD-9).
- Public package registry or remote publishing (local `file://`/loopback
  fixtures only).
- Wasmtime/WASI 0.3 Component execution; OS secondary plugin sandbox.
- LLVM/Cranelift backends (PD-5: post-RC).
- Whole-file comment-preserving formatting (`OQ-EDT-01` OPEN; PD-10
  fail-closed refusal instead). Localized LSP/agent formatting *does*
  preserve comments (ADR-0042).
- Native UI pixel renderer / PNG screenshots (`OQ-PRV-01`, U1 workstream).
- Heap/UI profilers and native DAP inspection (`E0847`; `OQ-ALLOC-01`
  entry in `KNOWN_LIMITATIONS.md`).

## Amendment rule

A row’s status may rise only with fresh, cited evidence (suite counts at
the claiming head, CI run IDs, or device/rerecorded profiles) recorded in
the Phase 12 reports. Doc-only edits never promote a feature.
