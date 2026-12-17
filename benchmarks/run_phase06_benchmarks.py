#!/usr/bin/env python3
"""Reproducible Nexa Phase 06 CLI microbenchmarks (check and warm build).

Runs at least five warmups and thirty measurements per operation. Results are
informational and include median, p95, and IQR; run on an otherwise idle host.
"""
from __future__ import annotations

import argparse
import json
import os
import pathlib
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


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--nexa", default="target/release/nexa", help="path to built Nexa CLI")
    parser.add_argument("--warmups", type=int, default=5)
    parser.add_argument("--runs", type=int, default=30)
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
            "protocol": {"warmups": args.warmups, "runs": args.runs},
            "check": measure([nexa, "check"], root, args.warmups, args.runs, env),
            "warm_build": measure([nexa, "build"], root, args.warmups, args.runs, env),
        }
        print(json.dumps(results, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
