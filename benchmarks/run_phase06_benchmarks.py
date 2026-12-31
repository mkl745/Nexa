#!/usr/bin/env python3
"""Reproducible Nexa Phase 06 CLI microbenchmarks (check and warm build).

Runs at least five warmups and thirty measurements per operation. Results are
informational and include median, p95, and IQR; run on an otherwise idle host.
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import pathlib
import platform
import shutil
import statistics
import subprocess
import tempfile
import time


def percentile(values: list[float], p: float) -> float:
    ordered = sorted(values)
    index = max(0, min(len(ordered) - 1, round((len(ordered) - 1) * p)))
    return ordered[index]


def measure(command: list[str], cwd: pathlib.Path, warmups: int, runs: int, env: dict[str, str]) -> dict[str, float]:
    for _ in range(warmups):
        subprocess.run(command, cwd=cwd, env=env, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    samples = []
    for _ in range(runs):
        start = time.perf_counter_ns()
        subprocess.run(command, cwd=cwd, env=env, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        samples.append((time.perf_counter_ns() - start) / 1e6)
    q1, q3 = percentile(samples, 0.25), percentile(samples, 0.75)
    return {
        "runs": float(runs),
        "median_ms": statistics.median(samples),
        "p95_ms": percentile(samples, 0.95),
        "iqr_ms": q3 - q1,
    }


def _first_line(command: list[str], default: str = "unknown") -> str:
    """First line of a tool's version output, or `default` when unavailable."""
    try:
        completed = subprocess.run(command, capture_output=True, text=True)
    except OSError:
        return default
    lines = [line for line in completed.stdout.splitlines() if line.strip()]
    return lines[0] if lines else default


def header(nexa: str, warmups: int, runs: int) -> dict:
    """Contract §12 methodology header (Phase 12F: this harness emitted none)."""
    rustc = _first_line(["rustc", "--version"])
    cc = os.environ.get("NEXA_CC") or os.environ.get("CC") or "cc"
    cc_version = _first_line([cc, "--version"])
    try:
        cpu_model = next(
            line.split(":", 1)[1].strip()
            for line in pathlib.Path("/proc/cpuinfo").read_text().splitlines()
            if line.startswith("model name")
        )
    except (OSError, StopIteration):
        cpu_model = "unknown"
    git_sha = _first_line(["git", "rev-parse", "HEAD"])
    git_dirty = bool(_first_line(["git", "status", "--porcelain"], default="").strip())
    return {
        "schema_version": 1,
        "phase": "06",
        "recorded_for_phase": "12F",
        "timestamp_utc": dt.datetime.now(dt.timezone.utc).isoformat(),
        "git_sha": git_sha,
        "git_dirty": git_dirty,
        "nexa_binary": nexa,
        "toolchain": rustc,
        "cc": cc_version,
        "cargo_profile": "release",
        "backend": "c11",
        "target": "x86_64-unknown-linux-gnu",
        "os": f"{platform.system()}-{platform.release()}",
        "arch": platform.machine(),
        "cpu_model": cpu_model,
        "cpu_count": os.cpu_count(),
        "hardware_profile": "SB-2C4G (sandbox: 2 vCPU, ~3.9 GiB RAM, no KVM) - not HW-DEV-STD",
        "workload": (
            "nexa new --template cli package: `nexa check` and a fully cached `nexa build`"
        ),
        "method": "wall time with perf_counter_ns over whole CLI processes; median of `runs` after `warmups`",
        "tool": "benchmarks/run_phase06_benchmarks.py",
        "protocol": {"warmups": warmups, "runs": runs},
        "limitations": [
            "Process wall time includes ~1-2 ms process startup.",
            "The 'warm build' case is a fully cached no-op rebuild, not an incremental edit "
            "(see benchmarks/run_phase12f_cli_extras.py for the incremental case).",
            "x86-64 Linux only; OS page cache cannot be dropped without root.",
        ],
    }


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--nexa", default="target/release/nexa", help="path to built Nexa CLI")
    parser.add_argument("--warmups", type=int, default=5)
    parser.add_argument("--runs", type=int, default=30)
    parser.add_argument("--output", type=pathlib.Path, default=None)
    args = parser.parse_args()
    if args.warmups < 5 or args.runs < 30:
        parser.error("Phase 06 protocol requires at least 5 warmups and 30 measured runs")
    candidate = pathlib.Path(args.nexa)
    nexa = str(candidate.resolve()) if candidate.exists() else (shutil.which(args.nexa) or args.nexa)
    with tempfile.TemporaryDirectory(prefix="nexa-phase06-") as tmp:
        root = pathlib.Path(tmp) / "bench"
        subprocess.run([nexa, "new", str(root), "--template", "cli"], check=True, stdout=subprocess.DEVNULL)
        env = os.environ.copy()
        env["NEXA_CACHE_DIR"] = str(pathlib.Path(tmp) / "cache")
        results = {
            "header": header(nexa, args.warmups, args.runs),
            "protocol": {"warmups": args.warmups, "runs": args.runs},
            "check": measure([nexa, "check"], root, args.warmups, args.runs, env),
            "warm_build": measure([nexa, "build"], root, args.warmups, args.runs, env),
        }
        rendered = json.dumps(results, indent=2, sort_keys=True)
        if args.output is not None:
            args.output.parent.mkdir(parents=True, exist_ok=True)
            args.output.write_text(rendered + "\n")
        print(rendered)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
