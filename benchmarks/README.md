# Nexa Phase 05 Performance Benchmarks

Reproducible compile-time, peak-memory, artifact-size, and native execution baselines following [`docs/specification/PERFORMANCE_TARGETS.md`](../docs/specification/PERFORMANCE_TARGETS.md).

## Contents

- `run_phase05_baseline.py` — harness running `>= 5` warmup and `>= 30` measured iterations per case, measuring wall time with `time.perf_counter_ns()` and per-child peak RSS with `os.wait4` (`ru_maxrss`), and saving summary statistics (`min`, `median`, `mean`, `p95`, `p99`, `iqr`, `max`) plus full `raw_ms` arrays.
- `workloads/fib30.nx` — recursive `fib(30)` plus arithmetic loop used to compare `-O0`, `-O1`, and `-O2`.
- `results/phase05_baseline.json` — recorded raw baseline results and hardware/toolchain header.

## Reproduction

```bash
cargo build --release -p nexa
python3 benchmarks/run_phase05_baseline.py --warmup 5 --runs 30
```

Override the compiler binary or C toolchain with `--nexa <path>` or `NEXA_CC=<cc>`.

## Measurement notes

- **Page cache**: OS page caches cannot be dropped without root privileges.
  `first_unwarmed_ms` records the first invocation prior to warmups; summary
  statistics (`median`, `p95`, `p99`, `iqr`) reflect warm page-cache runs.
- **Peak RSS floor**: On Linux 6.1, `os.wait4` (`ru_maxrss`) reports a child
  process's high-water RSS inherited from the spawning Python interpreter's
  `mm` (~14.4 MiB in this harness). Measurements above that floor (such as
  `nexa build` invoking `gcc`/`cc1` at ~30–37 MiB) reflect actual child peak
  RSS; measurements pinned at 14.4 MiB (such as executing `01_hello`) indicate
  the child stayed at or below the harness floor.

