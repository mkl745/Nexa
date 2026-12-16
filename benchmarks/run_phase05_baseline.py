#!/usr/bin/env python3
"""Reproducible Phase 05 performance baseline runner (`PERFORMANCE_TARGETS.md`).

Uses >= 5 warmup runs and >= 30 measured runs by default, per-child peak RSS via
`os.wait4` (`ru_maxrss`), and records raw timings plus summary statistics to JSON.
Zero hardcoded local machine paths.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import math
import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parent.parent


def run_timed(cmd: list[str], cwd: Path = REPO_ROOT) -> tuple[float, int]:
    """Runs `cmd` and returns `(wall_ms, peak_rss_bytes)` using `os.wait4`."""
    t0 = time.perf_counter_ns()
    proc = subprocess.Popen(
        cmd,
        cwd=cwd,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
    )
    _, status, rusage = os.wait4(proc.pid, 0)
    t1 = time.perf_counter_ns()
    stderr_bytes = proc.stderr.read() if proc.stderr is not None else b""
    if proc.stderr is not None:
        proc.stderr.close()
    if not os.WIFEXITED(status) or os.WEXITSTATUS(status) != 0:
        raise RuntimeError(
            f"command failed (status={status}): {' '.join(cmd)}\n"
            f"{stderr_bytes.decode('utf-8', errors='replace')}"
        )
    # On Linux, ru_maxrss is reported in KiB; on macOS, bytes.
    rss_bytes = rusage.ru_maxrss if sys.platform == "darwin" else rusage.ru_maxrss * 1024
    return (t1 - t0) / 1_000_000.0, int(rss_bytes)


def percentile(sorted_vals: list[float], p: float) -> float:
    if not sorted_vals:
        return 0.0
    if len(sorted_vals) == 1:
        return sorted_vals[0]
    k = (len(sorted_vals) - 1) * (p / 100.0)
    f = math.floor(k)
    c = math.ceil(k)
    if f == c:
        return sorted_vals[int(k)]
    return sorted_vals[f] + (sorted_vals[c] - sorted_vals[f]) * (k - f)


def summarize(samples_ms: list[float], rss_bytes: list[int], first_ms: float) -> dict[str, Any]:
    s = sorted(samples_ms)
    return {
        "n": len(s),
        "first_unwarmed_ms": round(first_ms, 3),
        "min_ms": round(s[0], 3),
        "median_ms": round(statistics.median(s), 3),
        "mean_ms": round(statistics.fmean(s), 3),
        "p95_ms": round(percentile(s, 95.0), 3),
        "p99_ms": round(percentile(s, 99.0), 3),
        "iqr_ms": round(percentile(s, 75.0) - percentile(s, 25.0), 3),
        "max_ms": round(s[-1], 3),
        "peak_rss_max_bytes": max(rss_bytes) if rss_bytes else 0,
        "peak_rss_median_bytes": int(statistics.median(rss_bytes)) if rss_bytes else 0,
        "raw_ms": [round(x, 3) for x in samples_ms],
    }


def bench(cmd_fn, warmup: int, runs: int) -> dict[str, Any]:
    first_ms = 0.0
    for i in range(warmup):
        ms, _ = run_timed(cmd_fn(i, True))
        if i == 0:
            first_ms = ms
    samples_ms: list[float] = []
    rss_list: list[int] = []
    for i in range(runs):
        ms, rss = run_timed(cmd_fn(i, False))
        if warmup == 0 and i == 0:
            first_ms = ms
        samples_ms.append(ms)
        rss_list.append(rss)
    return summarize(samples_ms, rss_list, first_ms)


def cmd_first_line(cmd: list[str]) -> str:
    try:
        out = subprocess.check_output(cmd, stderr=subprocess.STDOUT, text=True)
        return out.splitlines()[0].strip() if out else "unknown"
    except Exception:
        return "unknown"


def detect_cpu_model() -> str:
    cpuinfo = Path("/proc/cpuinfo")
    if cpuinfo.is_file():
        for line in cpuinfo.read_text(encoding="utf-8", errors="ignore").splitlines():
            if line.lower().startswith("model name"):
                return line.split(":", 1)[1].strip()
    return platform.processor() or platform.machine()


def detect_ram_bytes() -> int:
    meminfo = Path("/proc/meminfo")
    if meminfo.is_file():
        for line in meminfo.read_text(encoding="utf-8", errors="ignore").splitlines():
            if line.startswith("MemTotal:"):
                parts = line.split()
                return int(parts[1]) * 1024
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description="Run Nexa Phase 05 performance baseline.")
    ap.add_argument(
        "--nexa",
        type=Path,
        default=REPO_ROOT / "target" / "release" / "nexa",
        help="Path to the compiled `nexa` CLI binary.",
    )
    ap.add_argument("--warmup", type=int, default=5)
    ap.add_argument("--runs", type=int, default=30)
    ap.add_argument(
        "--output",
        type=Path,
        default=REPO_ROOT / "benchmarks" / "results" / "phase05_baseline.json",
    )
    args = ap.parse_args()

    if args.warmup < 5 or args.runs < 30:
        print(
            f"warning: PERFORMANCE_TARGETS.md specifies >=5 warmup and >=30 measured runs "
            f"(got warmup={args.warmup}, runs={args.runs})",
            file=sys.stderr,
        )

    nexa = str(args.nexa.resolve())
    if not Path(nexa).is_file():
        print(f"error: nexa binary not found at {nexa}; run `cargo build --release -p nexa`", file=sys.stderr)
        return 2

    cc = os.environ.get("NEXA_CC") or os.environ.get("CC") or shutil.which("cc") or shutil.which("gcc") or shutil.which("clang")
    if not cc:
        print("error: no C compiler found on PATH", file=sys.stderr)
        return 2

    git_sha = cmd_first_line(["git", "-C", str(REPO_ROOT), "rev-parse", "HEAD"])
    header = {
        "schema_version": 1,
        "phase": "05",
        "timestamp_utc": dt.datetime.now(dt.timezone.utc).isoformat(),
        "git_sha": git_sha,
        "nexa_version": cmd_first_line([nexa, "--version"]),
        "rustc_version": cmd_first_line(["rustc", "--version"]),
        "cc_version": cmd_first_line([cc, "--version"]),
        "backend": "c11",
        "runtime_profile": "nxr-core",
        "target": "x86_64-unknown-linux-gnu",
        "os": platform.platform(),
        "kernel": platform.release(),
        "arch": platform.machine(),
        "cpu_model": detect_cpu_model(),
        "cpu_count": os.cpu_count() or 0,
        "ram_bytes": detect_ram_bytes(),
        "warmup_runs": args.warmup,
        "measured_runs": args.runs,
        "cache_note": "OS page caches cannot be dropped without root; `first_unwarmed_ms` is the first invocation before warmups, and statistics reflect warm page-cache runs.",
    }

    results: dict[str, Any] = {
        "check": {},
        "compile": {},
        "artifact_sizes_bytes": {},
        "execute": {},
        "c_reference": {},
    }

    with tempfile.TemporaryDirectory(prefix="nexa_bench_") as td:
        tmp = Path(td)

        # 1. `nexa check`
        for name, rel in [
            ("01_hello", "examples/native/01_hello.nx"),
            ("05_ownership", "examples/native/05_ownership_and_cleanup.nx"),
        ]:
            src = str(REPO_ROOT / rel)
            results["check"][name] = bench(lambda _i, _w, s=src: [nexa, "check", s], args.warmup, args.runs)

        # 2. `nexa build` across profiles/samples
        compile_cases = [
            ("01_hello_debug", "examples/native/01_hello.nx", []),
            ("01_hello_release", "examples/native/01_hello.nx", ["--release"]),
            ("01_hello_release_strip", "examples/native/01_hello.nx", ["--release", "--strip"]),
            ("01_hello_emit_c_only", "examples/native/01_hello.nx", ["--emit", "c"]),
            ("02_control_release", "examples/native/02_arithmetic_and_control.nx", ["--release"]),
            ("05_ownership_release", "examples/native/05_ownership_and_cleanup.nx", ["--release"]),
            ("07_modules_release", "examples/native/07_modules/main.nx", ["--release"]),
        ]
        for label, rel, flags in compile_cases:
            src = str(REPO_ROOT / rel)
            out_path = str(tmp / f"{label}.out")
            results["compile"][label] = bench(
                lambda _i, _w, s=src, o=out_path, fl=flags: [nexa, "build", *fl, "-o", o, s],
                args.warmup,
                args.runs,
            )
            results["artifact_sizes_bytes"][label] = Path(out_path).stat().st_size

        # 3. Host C reference (`hello.c`)
        hello_c = tmp / "hello.c"
        hello_c.write_text('#include <stdio.h>\nint main(void){ puts("Hello from native Nexa!"); return 0; }\n', encoding="utf-8")
        hello_c_bin = str(tmp / "hello_c")
        results["c_reference"]["gcc_hello_o2"] = bench(
            lambda _i, _w: [cc, "-std=c11", "-O2", str(hello_c), "-o", hello_c_bin],
            args.warmup,
            args.runs,
        )
        results["artifact_sizes_bytes"]["c_hello_o2"] = Path(hello_c_bin).stat().st_size
        results["c_reference"]["exec_hello_o2"] = bench(lambda _i, _w: [hello_c_bin], args.warmup, args.runs)

        # 4. Native execution (startup + sample suite)
        for label in ["01_hello_release_strip", "02_control_release", "05_ownership_release"]:
            bin_path = str(tmp / f"{label}.out")
            results["execute"][label] = bench(lambda _i, _w, b=bin_path: [b], args.warmup, args.runs)

        # 5. `fib30` across O0 / O1 / O2 (measures MIR + C optimization impact)
        fib_src = str(REPO_ROOT / "benchmarks/workloads/fib30.nx")
        for opt in ["0", "1", "2"]:
            bin_path = str(tmp / f"fib30_o{opt}")
            subprocess.check_call([nexa, "build", "--opt-level", opt, "-o", bin_path, fib_src], cwd=REPO_ROOT)
            results["artifact_sizes_bytes"][f"fib30_o{opt}"] = Path(bin_path).stat().st_size
            results["execute"][f"fib30_o{opt}"] = bench(lambda _i, _w, b=bin_path: [b], args.warmup, args.runs)

    payload = {"header": header, "results": results}
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")

    print(f"Wrote {args.output}")
    print("\n| Benchmark | First (ms) | Median (ms) | p95 (ms) | IQR (ms) | Peak RSS (MiB) | Size (B) |")
    print("| --- | ---: | ---: | ---: | ---: | ---: | ---: |")
    for group in ["check", "compile", "c_reference", "execute"]:
        for name, st in results[group].items():
            sz = results["artifact_sizes_bytes"].get(name, "-")
            rss_mib = st["peak_rss_max_bytes"] / (1024 * 1024)
            print(
                f"| {group}/{name} | {st['first_unwarmed_ms']:.2f} | {st['median_ms']:.2f} | "
                f"{st['p95_ms']:.2f} | {st['iqr_ms']:.2f} | {rss_mib:.1f} | {sz} |"
            )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
