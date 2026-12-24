# Nexa Phase 10.5j Report — Reproducible UI/Runtime Performance Baseline

- **Status:** **PASSED_WITH_DOCUMENTED_LIMITATIONS** for the scoped host-only UI/runtime methodology and measurements. This is not a Phase 10.5 closure report.
- **Branch:** `arena/54a23819-nexa`
- **Implementation / measurement revision:** `bbee0aa38163007b2d73f2f269cbba72e242eeff`
- **Measurement scope:** Linux x86_64 headless UI/runtime work, plus a separate exploratory local HTTP sample.
- **Non-claims:** No Android-device performance, Flutter/Kotlin comparison, APK byte-size result, or product superiority claim is made.

## 1. Executive Summary

Phase 10.5j adds and exercises a reproducible headless performance harness for the implemented Nexa UI/runtime baseline. It records startup-stage timings, representative tree/scheduler/layout/scene/display-list/semantics timings, process peak RSS, raw per-process samples, toolchain and host metadata, and host artifact sizes. A separate six-run Nexa HTTP sample is retained as exploratory data.

The UI/runtime sample used 30 measured fresh processes after five discarded startup probes. Each frame/scheduler operation used five discarded warm-up iterations and 100 measured iterations in each of 30 processes. The JSON contains all raw samples. The Rust benchmark and output-contract test, Python runner and unit tests, and methodology documentation are committed separately from this report.

These measurements are **headless CPU timings on a constrained Linux x86_64 sandbox**, not Android app launch or rendered-frame timings. Android CI passed build and pixel/correctness checks, but those are not performance evidence. Flutter, Dart, Kotlin, Java, Gradle, and adb were unavailable locally; there is no equivalent Flutter or Kotlin workload result. Product APK size and Android PSS/startup/frame timings remain unavailable. No cross-framework comparison or superiority claim is made.

## 2. Phase Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS** for the bounded 10.5j scope.

| Acceptance criterion | Result | Evidence | Status |
|---|---|---|---|
| Provide a deterministic, reproducible harness for the implemented Nexa UI/runtime baseline | Rust benchmark binary, Python process runner, contract test, and reproduction instructions committed | `runtime/nexa-ui/src/bin/nexa-ui-perf.rs`, `runtime/nexa-ui/tests/phase10_5j_perf_contract.rs`, `benchmarks/run_phase10_5j.py`, `benchmarks/README.md` | **PASS** |
| Record methodology, environment, raw results, and reproducible commands | Thirty-run JSON preserves raw samples and metadata; scripts and exact commands are documented | `benchmarks/results/phase10_5j_ui_runtime.json`; §11 and §19 below | **PASS** |
| Measure applicable UI startup/render-pipeline stages, scheduling/layout/display-list work, memory, and host artifact sizes | Headless CPU stages, wait4 peak RSS, benchmark executable and UI rlib sizes are recorded | JSON artifact; §11 | **PASS, host-only** |
| Include backend measurements only where locally measurable and label their quality | Six local loopback HTTP runs retained with raw output; explicitly exploratory and below the 30-run method | `benchmarks/results/phase10_5j_backend_http.txt`; §11 | **PASS, exploratory only** |
| Distinguish Android CI correctness from performance and compare alternatives only with equivalent evidence | CI pixel checks are reported as correctness; Flutter/Kotlin and Android performance results are unavailable; no comparison is made | §10–§11, §15 | **PASS, with documented unavailable measurements** |
| Commit the harness/tests and the report/evidence | Harness, tests, and docs are in `bbee0aa`; this report and its two raw result artifacts are committed separately | Git history on this branch | **PASS** |

No Phase 10.5 closure or Phase 11 work was started. No open question was resolved or reclassified, and no frozen parser, sema, or HIR code was changed.

## 3. Repository Baseline

- **Starting commit:** `a152f801855a325efbaba2d1e1f0fc803e5fa149b0`.
- **Branch:** `arena/54a23819-nexa`, branched from `7b9faedde13dd510b7a80ec8bfaea07a61bb2ad2` of `main`.
- **Initial working-tree state:** The recovered baseline was clean. Pre-existing drift had been preserved before the fast-forward in `stash@{0}` and `/tmp/nexa-phase10-5j-drift-20261224T125929Z`; it was not staged or included in these changes. The measurement JSON records `worktree_dirty_before_result_write=false` at the benchmark revision.
- **Benchmark source revision:** `bbee0aa38163007b2d73f2f269cbba72e242eeff`.
- **Host:** Debian GNU/Linux 12 (bookworm), Linux `6.1.158+`, x86_64, Intel Xeon @ 2.60 GHz, 2 logical CPUs, 4,034,452 KiB reported RAM, workspace filesystem ext4.
- **Unavailable host controls:** CPU governor and cgroup CPU/memory limits were not exposed. `/usr/bin/time` was unavailable. The runner therefore uses Linux `os.wait4` peak RSS and its own `perf_counter_ns` wall timer.
- **UI benchmark toolchain:** `rustc 1.97.0 (2d8144b78 2026-07-07)`, Cargo `1.97.0 (c980f4866 2026-06-30)`, Python `3.11.2`; Cargo release defaults with empty `RUSTFLAGS`.
- **Toolchain provisioning:** Rust 1.97.0 was provisioned from the PyPI `arena-rust-toolchain[all]==1.97.0` wheels using the manual Section 1 recipe in [`SANDBOX_RUST_SETUP.md`](../docs/tooling/SANDBOX_RUST_SETUP.md). Rust 1.100.1 was also fetched from PyPI (`rustc-bin`, `rustc-bin-driver`, and `rustc-bin-llvm`, all `1.100.1`) and used for the full workspace run including doctests. Its system-linker flags are recorded in §8.
- **Backend sample toolchain:** Rust/Cargo 1.97.0, SQLite `3.40.1`, release profile; the raw file records two logical CPUs, 8 loopback clients, and 4 server workers.
- **Unavailable comparison/platform tools:** Flutter, Dart, Kotlin, Java, Gradle, and adb were not installed. No local Android SDK/NDK/emulator or physical device was available.

The saved JSON reports `measured_at_utc=2026-12-24T13:24:03.830581+00:00`; this timestamp is copied from the artifact as emitted, without independent validation of the sandbox clock.

## 4. Objectives and Acceptance Criteria

The applicable objectives were to establish honest, reproducible measurements for implemented work; to preserve raw evidence and methodology; and to avoid unsupported comparisons.

| Requirement | Result | Evidence | Status |
|---|---|---|---|
| Cover startup/initial render and representative UI/runtime operations | Separate startup stage and operation measurements are included; the sample screen and scheduler inputs are fixed and recorded | §11, `phase10_5j_ui_runtime.json` | **Met, headless only** |
| Record memory and artifact sizes | Peak RSS is measured using `wait4`; host executable and rlib byte sizes are recorded | §11 | **Met for host process/artifacts; Android PSS/APK unavailable** |
| Report backend throughput/latency only when measurable | Six local loopback runs are retained, with limitations explicit | §11, raw text artifact | **Met as exploratory evidence** |
| Compare Flutter/Kotlin only with equivalent workload and environment | No equivalent alternative was available; no comparison or ratio is published | §11 and §15 | **Unavailable; no claim made** |
| Separate Android correctness from performance evidence | CI emulator pixel/build checks are listed separately; no CI timing is treated as a benchmark | §10–§11 | **Met** |
| Supply scripts/tests and a report as separate hard-gate commits | Harness/tests/docs are committed in `bbee0aa`; report and raw result artifacts are in a separate commit | Git history | **Met** |

## 5. Work Completed

1. Added `nexa-ui-perf`, a deterministic headless Rust workload for a fixed screen, a shared-state scheduler graph, and discrete frame-pipeline operations.
2. Added a Linux Python runner that builds the benchmark in locked/offline release mode, launches independent processes, captures process wall time and `wait4` peak RSS, records host/toolchain/workload metadata, summarizes samples, and retains raw runs in JSON.
3. Added the Rust output-contract integration test and four Python unit tests for the runner/statistics contract.
4. Updated `benchmarks/README.md` and `docs/specification/PERFORMANCE_TARGETS.md` to document scope, reproduction, and the still-provisional target status.
5. Generated a 30-process UI/runtime result JSON and saved a separate six-run backend HTTP raw sample.
6. Recorded successful local test/build evidence and the Android CI correctness evidence, while keeping the two evidence types distinct.
7. Added this report; no renderer/platform implementation or performance target value was changed.

## 6. Architecture and Design Decisions

- **No ADR was created, accepted, or amended.** This task adds a measurement harness; it does not alter runtime architecture or platform policy.
- **No numerical target was promoted from provisional to a pass/fail threshold.** The existing performance target ranges remain estimates.
- **No Flutter/Kotlin comparison method was asserted.** The available workload and environment were not equivalent, so a comparison would not be defensible.
- **No OQ status changed.** The report records the separately configured manual/opt-in CI skip without treating it as an experiment result or decision.

## 7. Repository Changes

### Harness/tests/docs commit (`bbee0aa`)

- `runtime/nexa-ui/src/bin/nexa-ui-perf.rs` — headless benchmark workload and output.
- `runtime/nexa-ui/tests/phase10_5j_perf_contract.rs` — output/shape contract test.
- `benchmarks/run_phase10_5j.py` — build, sampling, environment capture, RSS, raw and summary JSON runner.
- `benchmarks/tests/test_phase10_5j.py` — runner/statistics unit tests.
- `benchmarks/README.md` — reproduction and scope notes.
- `docs/specification/PERFORMANCE_TARGETS.md` — status/methodology note; target ranges remain provisional.

### Report/evidence commit

- `benchmarks/results/phase10_5j_ui_runtime.json` — complete raw UI/runtime samples and metadata.
- `benchmarks/results/phase10_5j_backend_http.txt` — raw six-run HTTP output and invocation metadata.
- `reports/PHASE_10_5J_REPORT.md` — this report.

No files were deleted or renamed; no dependencies were added or removed. The pre-existing stash and drift backup remain outside these commits.

## 8. Build and Execution Results

Commands below were run from the repository root with the specified toolchains; they used offline/locked Cargo resolution.

| Command | Observed result |
|---|---|
| `python3 benchmarks/run_phase10_5j.py --repetitions 30 --warmup 5 --iterations 100 --startup-warmup-processes 5 --output benchmarks/results/phase10_5j_ui_runtime.json` | **PASS**; runner built the release benchmark and wrote 30 startup samples plus 30 samples per operation. JSON source revision is `bbee0aa...`; worktree was clean before writing the result. |
| `cargo build --offline --locked --release -p nexa-ui --bin nexa-ui-perf` | **PASS**. |
| `cargo build --offline --locked --release -p nexa-bench` | **PASS**. |
| `python3 -m unittest discover -s benchmarks/tests -v` | **PASS**; 4 tests. |
| `cargo test --offline --locked -p nexa-ui --test phase10_5j_perf_contract --no-fail-fast` | **PASS**; contract test passed. |
| `cargo fmt -p nexa-ui -- --check` | **PASS** for the scoped crate. |
| `cargo clippy --offline --locked -p nexa-ui --all-targets -- -D warnings` | **PASS**; vendored dependency diagnostics were observed, but the command completed successfully. |
| `cargo fmt --all -- --check` | **BLOCKED by a repository/vendor input issue:** `vendor/text-shaper/smallvec/tests/debugger_visualizer.rs` is missing. Workspace-wide formatting also touched unrelated tracked files during the attempt; those unrelated changes were restored. No formatting churn was included. |
| `git diff --check` | **PASS** for the scoped change set. |

Workspace verification on the final code-bearing tree:

| Toolchain | Exact test command | Result |
|---|---|---|
| Rust/Cargo 1.97.0 | `cargo test --offline --locked --workspace --lib --tests --no-fail-fast` | **1,067 passed, 0 failed, 0 ignored**. |
| Rust/Cargo/rustdoc 1.100.1 | `cargo test --offline --locked --workspace --no-fail-fast` | **1,135 passed, 0 failed, 0 ignored**, including doctests. `RUSTFLAGS` and `RUSTDOCFLAGS` were both `-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd`. |

The latest available prior phase report (`PHASE_10_5H_REPORT.md`) records 1,056 tests on Rust 1.97.0 and 1,124 on Rust 1.100.1. The direct Rust 1.97.0 baseline taken at the start of this task was 1,064; the final 1,067 is **+3** against that current-branch starting point. The intervening branch state is already eight tests above the older 10.5h report; that older delta is not attributed to 10.5j. A matching pre-task Rust 1.100.1 count was not recorded, so no 1.100.1 per-task delta is claimed.

## 9. Test Results

| Test class | Result | Notes |
|---|---:|---|
| Python benchmark runner unit tests | **4 passed** | Stdlib-only runner/statistics tests. |
| Rust performance-output contract | **1 passed** | Checks frames output, 13 screen nodes/12 children, 33 scheduler components/readers, and the eight expected operation names. |
| Rust 1.97.0 workspace unit/integration tests | **1,067 passed; 0 failed; 0 ignored** | `--lib --tests`; the provisioned 1.97.0 package has no rustdoc. |
| Rust 1.100.1 full workspace, including doctests | **1,135 passed; 0 failed; 0 ignored** | Doctest-capable PyPI toolchain path was fetchable and used. |
| Android CI build/pixel correctness | **Passed on configured CI matrix** | Detailed evidence in §10; not a performance test. |
| Fuzz/property/security suites | **Not run / not applicable to the benchmark-only change** | No security audit or fuzzing claim is made. |

The final Rust totals were summed from the recorded test logs across their test-result sections. No failures or ignored tests were reported in those aggregates.

## 10. GitHub Actions and CI

The following successful runs were for the code-bearing measurement revision `bbee0aa38163007b2d73f2f269cbba72e242eeff`:

| Workflow | Trigger | Run | Status | Result |
|---|---|---:|---|---|
| Nexa CI | Push | [51594285351](https://github.com/mkl745/Nexa/actions/runs/51594285351) | Completed | **Success** |
| Android 9G Integration | Push | [51594285289](https://github.com/mkl745/Nexa/actions/runs/51594285289) | Completed | **Success** |
| Nexa CI | Pull request #45 | [51594291652](https://github.com/mkl745/Nexa/actions/runs/51594291652) | Completed | **Success** |
| Android 9G Integration | Pull request #45 | [51594291797](https://github.com/mkl745/Nexa/actions/runs/51594291797) | Completed | **Success** |

The PR checks reported passing MSRV floor (Rust 1.97.0) tests/lints, Rust 1.100.1 provisioning gate, docs/links, interop, Android API 35/31 pixel runs, and API 30/26 expected-unsupported-text runs. The **OQ-3 Android NDK r30 Experiment 9A** job was skipped because it is manual/opt-in; it was not run and no result is inferred from that skip. At the recorded code-bearing SHA, PR [#45](https://github.com/mkl745/Nexa/pull/45) was **OPEN** with merge state **CLEAN**, and all displayed checks had passed.

Android evidence is correctness/pixel evidence only:

| CI emulator case | Recorded correctness evidence |
|---|---|
| API 35 and API 31, x86_64 | 320×480 RGBA; 4,259 visible pixels; 338 glyph-ink pixels; 151 focus pixels; 5 glyph runs; 46 glyphs; `nexa-light`; display-list hash `fnv1a64:4063bd516ac76276`; pixel SHA-256 `fac4e43ada799b5ff71dca4d6d9cbc761648c3017a48ae15704f28171cade0a6`. |
| API 30 and API 26, x86_64; shaped text unsupported | 320×480 RGBA; 2,436 visible pixels; 0 glyph-ink pixels; 106 focus pixels; 5 glyph runs; 46 glyphs; `nexa-light`; display-list hash `fnv1a64:0b428dc1058595ea`; pixel SHA-256 `00427acab4d24c3160aa4882d58f43ec4a5c7c585326cf5738d06f4df4a6af93`. |

Relevant artifact metadata from the PR Android run:

| Artifact | ID | GitHub-reported artifact size |
|---|---:|---:|
| `nexa-verify-apk` | `17772306196` | 6,106,602 bytes |
| `nexa-verify-evidence-api-35` | `17770729558` | 247,169 bytes |
| `nexa-verify-evidence-api-31` | `17771951595` | 131,985 bytes |
| `nexa-compat-evidence-api-30` | `17771807918` | 119,332 bytes |
| `nexa-compat-evidence-api-26` | `17772137327` | 57,523 bytes |

The `nexa-verify-apk` number is GitHub Actions artifact metadata, **not a verified APK file size**. A prior APK artifact payload download attempt failed with a blob-host EOF; no product APK byte count is claimed. Emulator pass status, artifact-upload size, and pixel hashes are not startup/frame timing data.

## 11. Performance Results

### 11.1 Method, environment, workload, and comparison policy

- **Hardware/OS:** Debian 12, Linux `6.1.158+`, x86_64, Intel Xeon @ 2.60 GHz, 2 logical CPUs, 4,034,452 KiB RAM, ext4. CPU governor and cgroup CPU/memory limits were unavailable.
- **Build profile/flags:** Cargo `--release` defaults; `cargo build --offline --locked`; empty `RUSTFLAGS` for the measurement binary. No custom target CPU flags were used.
- **Workload:** 360×640 dp, LTR, `FontScale::One`; one `Column`, 10 `Text` rows, one `Button`, and one `TextField` (13 nodes, 12 children). The display-list result has 13 commands. The scheduler case has one root plus 32 children sharing a root-owned `State<u64>` read by all 33 components, with one expected top-level schedule entry.
- **Warm-up/repetitions:** Five discarded fresh-process startup probes, then 30 measured fresh processes. In each frame-mode process, each operation has five discarded iterations and 100 measured iterations. Page cache was not cleared; process starts are warm-cache host probes, not cold Android app launches.
- **Measurement tools:** Rust `std::time::Instant` for in-process operation durations; Python `time.perf_counter_ns` around child process launch through exit/output EOF; Linux `os.wait4` `ru_maxrss` for per-child peak RSS in KiB. The harness records raw values, environment metadata, and summary statistics in the JSON.
- **Statistics:** Median is the arithmetic median (midpoint for even N). p25/p75/p95/p99 use nearest rank; IQR is nearest-rank p75 minus p25. The tables show rounded values; exact raw samples are in the JSON artifact.
- **Artifact timestamp:** The JSON records `2026-12-24T13:24:03.830581+00:00`; it is reproduced verbatim from the artifact and was not independently checked against an external clock.
- **Comparison method:** No Flutter/Kotlin measurement was available and none is substituted from published or non-equivalent data. The older Phase 09 9J single-process/100-frame figures used a different methodology and are not treated as a comparable baseline. No ratios, ranking, or superiority claim is made.

### 11.2 Fresh-process startup and first-frame stages

All rows are 30 measured processes after five discarded startup probes. Timings are milliseconds except peak RSS. “Main to first frame” is an internal headless benchmark stage, **not Android application launch-to-display**.

| Metric | Median | p95 | p99 | IQR | Min–max |
|---|---:|---:|---:|---:|---:|
| Child process wall time (launch through exit/output EOF) | 6.916 ms | 7.410 ms | 7.845 ms | 0.165 ms | 6.764–7.845 ms |
| Main to first headless frame | 4.421 ms | 5.123 ms | 5.542 ms | 0.137 ms | 4.363–5.542 ms |
| Text pipeline initialization | 3.535 ms | 4.187 ms | 4.563 ms | 0.092 ms | 3.445–4.563 ms |
| Initial frame layout + scene + display-list + semantics | 0.871 ms | 0.968 ms | 1.021 ms | 0.050 ms | 0.856–1.021 ms |
| Initial screen-tree build | 0.007 ms | 0.012 ms | 0.014 ms | 0.004 ms | 0.006–0.014 ms |
| Startup-process peak RSS | 11.66 MiB | 11.70 MiB | 11.70 MiB | 0.04 MiB | 11.61–11.70 MiB |

### 11.3 Repeated scheduler and frame-pipeline operations

Each statistic summarizes the 30 process-level per-operation averages; each process measured 100 iterations after five warm-ups. Values are microseconds per operation. This is headless CPU work and does not include Canvas/Bitmap rasterization, GPU work, presentation, JNI, or ART.

| Operation | Median | p95 | p99 | IQR | Min–max |
|---|---:|---:|---:|---:|---:|
| Screen-tree build | 4.980 µs | 5.664 µs | 6.237 µs | 0.279 µs | 4.709–6.237 µs |
| `schedule_compute` | 1.747 µs | 2.537 µs | 2.717 µs | 0.235 µs | 1.663–2.717 µs |
| State write + `schedule_execute` | 60.422 µs | 65.801 µs | 78.179 µs | 1.232 µs | 59.093–78.179 µs |
| Committed layout | 8.234 µs | 9.830 µs | 15.807 µs | 0.552 µs | 7.922–15.807 µs |
| Scene build | 3.613 µs | 4.361 µs | 5.428 µs | 0.246 µs | 3.395–5.428 µs |
| Display-list emission | 1.551 µs | 1.782 µs | 2.219 µs | 0.051 µs | 1.515–2.219 µs |
| Semantics build | 1.356 µs | 1.506 µs | 1.670 µs | 0.046 µs | 1.335–1.670 µs |
| Combined headless frame pipeline | 16.020 µs | 17.397 µs | 22.829 µs | 0.711 µs | 15.323–22.829 µs |
| Frame-mode process peak RSS | 11.74 MiB | 11.82 MiB | 11.82 MiB | 0.06 MiB | 11.71–11.82 MiB |

The frame-mode child process wall time (all benchmark operations plus process overhead) was 17.947 ms median, p95 19.206 ms, p99 20.651 ms, IQR 0.394 ms, min–max 17.535–20.651 ms. This is not a frame duration and is listed only to preserve the process-level measurement context.

### 11.4 Host artifact sizes

| Host release artifact | Size | What it is not |
|---|---:|---|
| `nexa-ui-perf` executable | 2,753,424 bytes | Not an Android app or APK. |
| `libnexa_ui` rlib | 4,914,142 bytes | Not an Android `.so` or packaged mobile library. |

Product APK/AAB size and Android native-library size are unavailable. The GitHub artifact metadata in §10 is not substituted for those figures.

### 11.5 Exploratory backend HTTP sample

This is a supplemental Nexa-only loopback measurement, not a Flutter/Kotlin comparison and not a methodology-conforming 30-run result. Six independent runs used 300 ms sequential warm-up, two seconds per load mode, 8 loopback clients, and 4 server workers. The table reports the median and min–max across six run-level values; p50/p95/p99 are the server harness’s per-run latency percentiles, then summarized across those six runs.

| Mode | Throughput, requests/s (median; range) | p50 latency, µs (median; range) | p95 latency, µs (median; range) | p99 latency, µs (median; range) | Request errors |
|---|---:|---:|---:|---:|---:|
| New connection | 23,565 (22,568–24,707) | 290 (274–298) | 608 (553–636) | 927 (815–1,135) | 0 in all six runs |
| Keep-alive | 59,671.5 (54,391–72,464) | 48.5 (38–55) | 133 (110–148) | 212 (179–260) | 0 in all six runs |

Raw output, request counts, configuration, and all six run results are in `benchmarks/results/phase10_5j_backend_http.txt`. This sample has only six independent repetitions, with two seconds per mode; it is explicitly **exploratory**, below the 30-repetition method, and is not used to claim a target pass, regression, or general throughput ranking.

### 11.6 Limitations and non-claims

- The measured workload is a small deterministic headless sample, not a representative production app or a large scrolling workload.
- There is no physical-device or Android-emulator startup/frame performance result. CI only verifies build, compatibility behavior, and pixel/correctness contracts.
- Headless “main to first frame” and combined frame-pipeline values exclude Android process startup, ART/JNI, Android UI-thread scheduling, native Canvas/Bitmap rasterization, GPU, display compositor, and presentation/vsync.
- RSS is Linux process high-water RSS; it is not Android PSS and does not separate runtime, native library, or graphics allocations.
- Host artifacts are not mobile packages. The actual APK/AAB file byte size was not verified.
- Flutter/Dart/Kotlin/Java/Gradle/adb were unavailable, and no equivalent source workload/build configuration/device existed; therefore no comparative result is available.
- Host cgroup limits and CPU governor were unavailable. Results describe the recorded sandbox, not a controlled physical machine or `HW-MOB-LOW` device.
- The backend sample does not meet the 30-repetition methodology and uses short 2-second mode windows; it is exploratory only.
- No statistical significance test, cross-host repeat, thermal test, or performance regression gate was run. These results do not validate or revise provisional budgets and must not be interpreted as a 60/90/120 Hz frame-budget claim.

## 12. Security Findings

**Not applicable to this performance task.** No security audit or threat-model review was performed, and no security certification or security pass is claimed. The benchmark executes fixed local workloads and the backend sample binds to an ephemeral loopback address as recorded in its raw output.

## 13. Issues Found and Root Causes

1. **Whole-workspace `cargo fmt --all -- --check` could not complete.** The vendored `smallvec` test path `vendor/text-shaper/smallvec/tests/debugger_visualizer.rs` is absent. The attempt also produced unrelated formatting churn; 69 unrelated tracked files were restored. The scoped `cargo fmt -p nexa-ui -- --check` passed.
2. **Android performance and package-size evidence is unavailable locally.** No SDK/NDK/emulator or physical device was present; CI artifacts provide correctness evidence, and the prior artifact payload download failed with a blob-host EOF. The available GitHub artifact metadata is not a verified APK byte count.
3. **No equivalent Flutter/Kotlin baseline could be run.** Required toolchains were absent and the repository did not provide a matched workload/device configuration. No cross-framework result was fabricated.
4. **Host resource controls were not fully observable.** CPU governor and cgroup quota/limit files were unavailable, so resource isolation cannot be asserted.
5. **Backend sample is under-replicated for the formal method.** It contains six independent runs rather than 30; it remains explicitly exploratory.

No benchmark correctness defect was found in the scoped contract tests or CI evidence. No parser, sema, HIR, or other frozen subsystem was modified.

## 14. Issues Fixed

- Added a stable benchmark output contract and runner tests so a malformed benchmark response fails rather than being summarized silently.
- Added per-process raw sample preservation, environment capture, explicit warm-up/repetition policy, and RSS measurement to make the host result reproducible.
- Documented the distinction between the headless measurement, Android CI correctness checks, and unavailable device/framework comparisons.
- The missing vendor formatting input and unavailable platform tools were not modified or worked around by changing unrelated files.

## 15. Unresolved and Deferred Issues

| Issue | Impact / why unresolved | Workaround or next action | Owner/component | Blocks |
|---|---|---|---|---|
| Android startup, PSS, rendered-frame, and product package-size measurements | No local Android runtime/device; emulator CI is correctness-only; the APK payload size was not verified | Run a separately authorized benchmark on a controlled Android device/emulator, capture `dumpsys meminfo`/startup/frame metrics, and measure the actual APK/AAB bytes | Android UI/runtime measurement | Blocks Android performance/package-size claims; does not invalidate the host-only harness |
| Equivalent Flutter/Kotlin reference workload | Toolchains and matching workload environment unavailable | Only compare after a matched workload, release flags, device/host, warm-up, repetition policy, and measurement tools are available | Comparative benchmark owner | Blocks all Flutter/Kotlin ranking or ratio claims |
| Formal backend HTTP repetition count | Current sample has six runs and two seconds per mode | Repeat with the documented comparison policy, at least 30 independent measured runs (or the applicable sustained-throughput protocol), preserving raw output | Backend benchmark | No 10.5j UI result blocked; backend sample remains exploratory |
| Host governor/cgroup controls | Sandbox does not expose controls needed to assert frequency/quota isolation | Record controls when available and rerun on an explicitly controlled host | Benchmark environment | Limits cross-host interpretation only |
| Workspace-wide formatting check | Missing vendored test file prevents full check | Restore/provide the expected vendored input in a separately scoped maintenance task; scoped UI crate check passed here | Vendor/tooling | Does not block this report or focused benchmark checks |

No OPEN OQ was resolved, edited, or reclassified by this work.

## 16. Incomplete or Experimental Features

- `nexa-ui-perf` is a **headless host benchmark**, not a production profiler or Android frame-timing tool.
- The local backend HTTP sample is **exploratory** because it has six short runs.
- Flutter/Kotlin comparisons are **unavailable**, not negative and not a Nexa win/loss.
- Android performance and actual product APK/AAB size are **unmeasured**.
- Android CI results validate correctness/pixels and compatibility behavior only; they do not establish speed, memory, frame rate, or package-size performance.

## 17. Technical Debt

1. Add an Android-side startup/PSS/frame harness that records device/API/build profile, cold/warm launch policy, sample input, frame timing, and APK/AAB size separately from headless Rust timings.
2. Provide an equivalent Flutter and Kotlin workload only when those implementations and toolchains can be run under matched conditions; do not reuse unlike published numbers as local measurements.
3. Extend backend benchmarking to satisfy the formal repetition/steady-state policy, retain raw results, and capture the same host controls.
4. Improve observability of sandbox CPU/memory quotas and governor state, or label the environment limitations on every rerun.
5. Restore or intentionally document the absent vendored `smallvec` debugger-visualizer file so a workspace-wide format check can complete without collateral formatting changes.

## 18. Compatibility Matrix

| Environment / target | Evidence | Scope |
|---|---|---|
| Debian 12, Linux 6.1.158+, x86_64; Rust 1.97.0 | Build, focused contract, workspace `--lib --tests`, and headless benchmark passed | Verified host-only development/performance path. |
| Same host; Rust 1.100.1, rustdoc 1.100.1 | Full locked workspace tests including doctests passed | Toolchain/test compatibility; performance result itself was collected with 1.97.0. |
| Python 3.11.2 on Linux | Runner and four stdlib unit tests passed | Linux `os.wait4` runner path. |
| Android API 35 and API 31, x86_64 CI emulator | Build and pixel/correctness checks passed | Correctness evidence only; no timing/PSS result. |
| Android API 30 and API 26, x86_64 CI emulator | Expected shaped-text-unsupported compatibility checks passed | Correctness/compatibility evidence only; no performance result. |
| Flutter/Dart/Kotlin/Java/Gradle/adb locally | Not installed | No local comparison or app benchmark. |
| Physical Android `HW-MOB-LOW`/`HW-MOB-MID` | Not available | No mobile-device performance claim. |

This table records the tested environments for this work; it does not revise Nexa's supported-platform declaration.

## 19. Reproduction Instructions

### Provision toolchains

Follow [`docs/tooling/SANDBOX_RUST_SETUP.md`](../docs/tooling/SANDBOX_RUST_SETUP.md): use the PyPI wheel recipe in §1 for Rust 1.97.0, and §2 for Rust 1.100.1 plus its system-linker flags. Keep Cargo offline/locked; no crates.io access is required.

### Reproduce the UI/runtime JSON

With Rust 1.97.0 first on `PATH` and Python 3.11 on Linux:

```bash
python3 benchmarks/run_phase10_5j.py \
  --repetitions 30 --warmup 5 --iterations 100 \
  --startup-warmup-processes 5 \
  --output /tmp/phase10_5j_ui_runtime.json
```

The runner builds `nexa-ui-perf` using `cargo build --offline --locked --release -p nexa-ui --bin nexa-ui-perf`. Use a new output path to preserve the checked-in evidence.

Run the runner and Rust contract tests:

```bash
python3 -m unittest discover -s benchmarks/tests -v
cargo test --offline --locked -p nexa-ui --test phase10_5j_perf_contract --no-fail-fast
```

### Reproduce the supplemental backend sample

```bash
cargo build --offline --locked --release -p nexa-bench
for run in 1 2 3 4 5 6; do
  ./target/release/nexa-bench http --seconds 2 --clients 8 --workers 4
done
```

This command reproduces the **exploratory six-run sample**, not the 30-repetition UI methodology; retain all output and host/toolchain metadata when repeating it.

### Reproduce workspace verification

With Rust 1.97.0:

```bash
cargo test --offline --locked --workspace --lib --tests --no-fail-fast
```

With the PyPI Rust 1.100.1 toolchain and the linker flags documented in the setup guide:

```bash
export RUSTFLAGS='-C link-self-contained=no -C linker=cc -C link-arg=-fuse-ld=bfd'
export RUSTDOCFLAGS="$RUSTFLAGS"
cargo test --offline --locked --workspace --no-fail-fast
```

## 20. Next Phase Handoff

- **Required input for a future performance extension:** controlled Android emulator/device access and, for comparative claims, equivalent Flutter/Kotlin workloads with matched build and measurement conditions.
- **Completed prerequisite:** reproducible host-only UI/runtime harness, test contract, raw JSON and HTTP sample, documented limitations, and this report.
- **Missing prerequisite:** Android performance/PSS/package-size measurement and any fair alternative-framework baseline.
- **Risk:** readers may confuse headless CPU timing or Android pixel CI with app-level performance; preserve the distinctions in §11.
- **Files to read:** `benchmarks/README.md`, `benchmarks/run_phase10_5j.py`, `runtime/nexa-ui/src/bin/nexa-ui-perf.rs`, `docs/specification/PERFORMANCE_TARGETS.md`, `docs/tooling/SANDBOX_RUST_SETUP.md`, and this report.
- **Scope boundary:** This report completes the requested 10.5j handoff only. **Phase 10.5 closure and Phase 11 were not started.** No future work was begun automatically.

## 21. Final Honest Assessment

Nexa now has reproducible, raw-backed host measurements for a small implemented UI/runtime path, including process startup stages, scheduling, layout, scene/display-list/semantics work, and Linux peak RSS. The harness and contract tests pass, and both provisioned Rust toolchains pass the final workspace test scopes. The separate HTTP result is useful only as an exploratory local sample.

The evidence does **not** show Android app launch time, device frame rate, GPU/render cost, Android PSS, actual package size, or comparative Flutter/Kotlin performance. Android CI demonstrates build and pixel/correctness behavior, not speed. The result therefore supports a careful host-only baseline and reproducible method; it does not support a mobile-performance, 60-fps, package-size, Flutter/Kotlin ranking, or superiority claim. Phase 10.5 closure and Phase 11 remain outside this report and were not started.
