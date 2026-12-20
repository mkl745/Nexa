# Testing in Nexa

## Test taxonomy

| Kind | Where | Notes |
|---|---|---|
| Unit tests | `#[cfg(test)]` modules in each crate | Majority of the suite |
| Integration tests | `tests/` per crate (e.g. `runtime/nexa-http/tests/server.rs`, `runtime/nexa-ui/tests/*.rs`) | Includes C-ABI smoke tests that compile and run generated C (`*_embedded.c`) |
| End-to-end | `runtime/nexa-ui/tests/mobile_mvp_9i.rs`, `compiler/nexa-codegen-c/tests/sync_reactive_e2e.rs` | Headless; drive real compile/emit/run cycles |
| Frontend conformance | `compiler/nexa-parser/tests/`, `compiler/nexa-sema/tests/`, `compiler/nexa-hir/tests/` | Includes negative (must-fail) fixtures |
| Interop matrix | `examples/interop/mathkit/run.sh --check`, `examples/interop/c_caller/run.sh` | C ↔ Nexa, Python ctypes, Node N-API, NIDL contract compatibility |
| Performance | `runtime/nexa-ui/tests/mobile_perf_9j.rs`, `tools/nexa-bench` | Host-only today; methodology recorded in `reports/PHASE_09_9J_REPORT.md` |
| Sanitizers | 9B state/handler suites | ASan/LSan/UBSan runs are recorded per report; see `reports/PHASE_09_9B*` |

## Running tests

```sh
cargo test --workspace                 # full suite
cargo test --workspace --lib --tests   # without doctests
cargo test -p nexa-ui                  # one crate
cargo test -p nexa-ui --test mobile_mvp_9i
cargo test -p nexa-http --test server
```

Expected on a Linux x86_64 host with Rust 1.97.0+ (as of 2026-12-19):
**910 passed / 0 failed / 0 ignored** across 75 test targets, plus 28
doctest targets described below. The authoritative per-phase numbers are in
`reports/`.

## Environment-dependent limitations (accepted)

- **Doctests need `rustdoc`.** The offline PyPI toolchain used in the sandbox
  ships no `rustdoc`, so the 28 doctest targets fail to *launch* there (not
  test failures). Where `rustdoc` exists (CI's pinned toolchain), run
  `cargo test --workspace --doc`.
- **Timing-sensitive tests in `runtime/nexa-http/tests/server.rs`.**
  `graceful_shutdown_drains_an_in_flight_request` was reproducibly flaky
  under CPU stress (8/24 runs: `ConnectionRefused` — the test slept a fixed
  30 ms before `shutdown()` and raced the client connect; hit in CI run
  50580378743). Fixed 2026-12-20 with an in-flight handshake from the
  handler itself (0/24 under the same stress; no assertion weakened).
  `concurrent_clients_are_all_served` carries one historical stress
  observation (`left: 79 / right: 80`, audit session) but was stable in the
  same 24-run stress; treat any lone failure here as a re-run candidate and
  report repeats as real failures.
- **Device/emulator tests (Android) do not run in the sandbox itself.** Since
  2026-12-19 Android verification runs in CI (OQ-3 resolved): `android-9g.yml`
  builds the debug APK and verifies it on an API 35 x86_64 emulator (runs
  50591046306/50591050127/50591996320); the physical-device install is
  owner-reported manual verification, not automated CI. Layout/text cross-host
  parity is still unverified (no cross-host comparison has been run).
- **Sanitizer runs** need `clang`/ASan runtime; they are executed per-fix
  sessions and recorded in the associated reports rather than being part of
  the default `cargo test` run.

## Conventions

- Negative tests are mandatory for compiler surfaces: a feature is not done
  until invalid programs are rejected with the specified diagnostic code.
- Tests must be deterministic where practical; environment-sensitive tests
  must document the sensitivity (as the flaky HTTP test does).
- Do not weaken or delete a failing test to make a run green — fix the cause
  or record a `BLOCKED` finding with evidence.
