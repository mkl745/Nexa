# Nexa Phase 05 Performance Benchmarks

Reproducible compile-time, peak-memory, artifact-size, and native execution baselines following [`docs/specification/PERFORMANCE_TARGETS.md`](../docs/specification/PERFORMANCE_TARGETS.md).

## Contents

- `run_phase05_baseline.py` — harness running `>= 5` warmup and `>= 30` measured iterations per case, measuring wall time with `time.perf_counter_ns()` and per-child peak RSS with `os.wait4` (`ru_maxrss`), and saving summary statistics (`min`, `median`, `mean`, `p95`, `p99`, `iqr`, `max`) plus full `raw_ms` arrays.
- `workloads/fib30.nx` — recursive `fib(30)` plus arithmetic loop used to compare `-O0`, `-O1`, and `-O2`.
- `results/phase05_baseline.json` — recorded raw baseline results and hardware/toolchain header.

## Phase 05 reproduction

```bash
cargo build --release -p nexa
python3 benchmarks/run_phase05_baseline.py --warmup 5 --runs 30
```

Override the compiler binary or C toolchain with `--nexa <path>` or `NEXA_CC=<cc>`.

## Phase 05 measurement notes

- **Page cache**: OS page caches cannot be dropped without root privileges.
  `first_unwarmed_ms` records the first invocation prior to warmups; summary
  statistics (`median`, `p95`, `p99`, `iqr`) reflect warm page-cache runs.
- **Peak RSS floor**: On Linux 6.1, `os.wait4` (`ru_maxrss`) reports a child
  process's high-water RSS inherited from the spawning Python interpreter's
  `mm` (~14.4 MiB in this harness). Measurements above that floor (such as
  `nexa build` invoking `gcc`/`cc1` at ~30–37 MiB) reflect actual child peak
  RSS; measurements pinned at 14.4 MiB (such as executing `01_hello`) indicate
  the child stayed at or below the harness floor.

---

## Phase 10.5j UI/runtime baseline

`run_phase10_5j.py` builds and runs the headless `nexa-ui-perf` workload in
`release` mode. It writes the environment, raw per-process samples, peak RSS,
summary statistics, and artifact metadata to
`results/phase10_5j_ui_runtime.json` by default. The benchmark is intentionally
host-only: it times the Rust UI/runtime functions and does not measure Android
Canvas/Bitmap rasterization, GPU presentation, JNI/ART startup, or a device's
frame loop.

```bash
# Provision and select Rust 1.97.0 as described in
# docs/tooling/SANDBOX_RUST_SETUP.md, then set CARGO_HOME/PATH as documented.
python3 benchmarks/run_phase10_5j.py \
  --repetitions 30 --warmup 5 --iterations 100 \
  --output benchmarks/results/phase10_5j_ui_runtime.json

# Harness tests (no Python packages or registry access required).
python3 -m unittest discover -s benchmarks/tests -v

# Rust-side output-contract smoke test.
cargo test --offline --locked -p nexa-ui --test phase10_5j_perf_contract
```

The runner uses `std::time::Instant` for in-process durations and Linux
`os.wait4` for per-child peak RSS. It launches five discarded startup probes,
then 30 measured fresh-process startup probes; it does **not** clear OS page
cache, so these are warm-cache process starts, not cold-cache Android app
launches. In frame mode, every operation gets five discarded warm-up
iterations and 100 measured iterations in each of 30 independent processes.
Summary `p95`/`p99` use nearest-rank order statistics and IQR is `p75 - p25`;
all raw samples are preserved in the JSON. Use a different output path for a
new host or commit so measurements do not overwrite earlier evidence.

The fixed screen has one `Column`, 10 `Text` rows, one `Button`, one
`TextField`, and a 360×640 dp LTR viewport. Separate schedule cases use one
root plus 32 children sharing a `State<u64>`; the report distinguishes pure
`schedule_compute` from `State::set` plus `schedule_execute`. The frame
pipeline records tree construction, layout, scene construction, display-list
emission, semantics, and the combined headless frame.

For the separately measured backend HTTP case, the existing `nexa-bench`
harness can be run as follows (six 2-second samples match the Phase 08
methodology; repeat count and output should be recorded with the results):

```bash
cargo build --offline --locked --release -p nexa-bench
for run in 1 2 3 4 5 6; do
  ./target/release/nexa-bench http --seconds 2 --clients 8 --workers 4
done
```

This local in-process Nexa HTTP workload is supplemental and is not an
apples-to-apples Flutter/Kotlin comparison. Android emulator CI is correctness
and pixel-evidence validation only; do not interpret its pass status or
artifact-upload size as a timing result. The benchmark report records where
APK byte size, device PSS/startup, and equivalent Flutter/Kotlin workloads are
unavailable.
