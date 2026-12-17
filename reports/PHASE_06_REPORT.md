# Phase 06 — Project and Build System

**Status:** implemented on the current development branch; full workspace validation passed locally. This report records the implemented scope and known limits, not a claim of registry or cross-target completeness.

## Delivered

- Added `nexa-build`: a strict TOML manifest subset; package/target declarations; path-dependency and workspace graph resolution; cycle and feature validation; deterministic lockfile generation/drift checks; source-unit/module loading; test discovery and generated harnesses; build pipeline orchestration; content-addressed storage; toolchain doctor/target reporting; project templates.
- Added package-mode CLI commands for `new`, `init`, `check`, `build`, `run`, `test`, `fmt`, `clean`, `doctor`, and `targets`, while preserving single-file frontend/build/run behavior.
- Added cfg/feature filtering and test stripping to semantic analysis. Build keys include selected features so cfg variants cannot reuse an incorrect artifact.
- Added reproducible native compilation defaults and streaming SHA-256 support. Verified outputs across separate source directories during implementation.
- Added package CLI integration coverage and documentation under `docs/tooling/`.

## Validation

With Rust 1.100.1 and the host GCC 12.2.0 toolchain:

- `cargo fmt --all` — passed.
- `cargo clippy --workspace --all-targets -- -D warnings` — passed.
- `cargo test --workspace` — passed, including compiler native tests, frontend/semantic suites, 35 `nexa-build` unit tests, and package CLI integration coverage.
- Manual package flow `new → check → build → run → test`, cache hit, feature-specific builds, path dependencies, library+binary targets, workspace shared lockfile, text emits, doctor, and clean — exercised successfully.
- Failing test harnesses and `--locked` drift are reported as failures. Assertion termination is reflected in the aggregate failure count.

The recorded sandbox run (`target/release/nexa`, 5 warmups / 30 runs, host gcc 12.2.0) measured package check at median 1.883 ms, p95 2.062 ms, IQR 0.088 ms; warm build at median 4.483 ms, p95 5.443 ms, IQR 1.141 ms. Run `python3 benchmarks/run_phase06_benchmarks.py --nexa target/release/nexa` to repeat the protocol. Timings are intentionally host-specific; they are evidence for this sandbox only, not a portable performance guarantee.

## Limits and follow-up

- Package dependencies are local path dependencies only; registry resolution is deferred.
- `server` templates/runtime services, build scripts, daemon builds, NIDL bindings, Android packaging, and cross-compilation toolchain provisioning remain out of scope.
- The local CAS is conservative and hashes package source content; it is not fine-grained incremental compilation.
- Non-host target support remains limited by available backends/toolchains and is reported honestly by `doctor`/`targets`.
