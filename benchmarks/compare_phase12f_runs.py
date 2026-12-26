#!/usr/bin/env python3
"""Compare two Phase 12F benchmark runs against the documented tolerance.

Plan §5.5 asks 12F to *propose* a rerun tolerance, and its verify gate is
"rerun reproduces medians within a documented tolerance". Prose in a report
cannot be checked by anyone; this script can, and exits non-zero when a metric
drifts outside its band.

    python3 benchmarks/compare_phase12f_runs.py \
        --baseline benchmarks/results/phase12f_phase05_baseline.json \
        --candidate /tmp/rerun/phase05.json

Tolerance bands (justified by the observed rerun drift in
`reports/PHASE_12_12F_REPORT.md` §6):

* ``macro``   medians >= 100 ms           ±10 %   (matches the CI regression gate
                                                   in PERFORMANCE_TARGETS.md §3.6;
                                                   observed worst drift 3.7 %)
* ``micro``   medians < 100 ms            ±30 %   (process startup and shared-host
                                                   scheduling dominate; observed
                                                   worst drift 27 %)
* ``rss``     peak RSS                   ±5 %    (observed worst drift 1 %)
* ``http``    loopback request rate       ±30 %   (observed cross-session drift
                                                   -16 %; p99 latency is reported
                                                   but never gated)

Override with ``--macro-percent`` / ``--micro-percent`` / ``--rss-percent`` /
``--http-percent``. ``--strict`` applies the macro band to every wall-clock
metric regardless of magnitude.
"""

from __future__ import annotations

import argparse
import json
import re
import statistics
import sys
from pathlib import Path

MACRO_THRESHOLD_MS = 100.0

UNIT_TO_MS = {"ns": 1e-6, "us": 1e-3, "ms": 1.0}
UNIT_TO_BYTES = {"B": 1.0, "KiB": 1024.0, "MiB": 1024.0 * 1024.0}

SKIP_KEYS = {"raw_ms", "raw", "samples", "raw_samples", "raw_bytes"}


def extract(node, path: str = "", out: dict | None = None) -> dict:
    """Flattens a harness JSON into ``{path: (kind, value)}`` in base units."""
    if out is None:
        out = {}
    if isinstance(node, dict):
        median_ms = node.get("median_ms")
        if isinstance(median_ms, (int, float)) and not isinstance(median_ms, bool):
            out[path] = ("wall", float(median_ms))
        median = node.get("median")
        unit = node.get("unit")
        if isinstance(median, (int, float)) and isinstance(unit, str):
            if unit in UNIT_TO_MS:
                out[path] = ("wall", float(median) * UNIT_TO_MS[unit])
            elif unit in UNIT_TO_BYTES:
                out[path] = ("rss", float(median) * UNIT_TO_BYTES[unit])
        for key in ("peak_rss_median_bytes", "peak_rss_max_bytes"):
            value = node.get(key)
            if isinstance(value, (int, float)) and not isinstance(value, bool):
                out[f"{path}/{key}"] = ("rss", float(value))
        for key, value in node.items():
            if key in SKIP_KEYS or key == "header":
                continue
            if isinstance(value, (dict, list)):
                extract(value, f"{path}/{key}" if path else key, out)
    elif isinstance(node, list):
        for index, value in enumerate(node):
            if isinstance(value, (dict, list)):
                extract(value, f"{path}[{index}]", out)
    return out


def http_rates(path: Path) -> dict[str, float]:
    """Median rps per mode from `nexa-bench http` console output."""
    samples: dict[str, list[float]] = {}
    pattern = re.compile(r"http (keep-alive|new-connection):.*rps=(\d+)")
    for line in path.read_text(errors="replace").splitlines():
        match = pattern.search(line)
        if match:
            samples.setdefault(match.group(1), []).append(float(match.group(2)))
    # statistics.median (mean of the two middle values for an even count) so
    # these figures match the ones quoted in the report, which also use it.
    return {mode: statistics.median(values) for mode, values in samples.items() if values}


def band(kind: str, baseline: float, limits: dict[str, float], strict: bool) -> tuple[str, float]:
    if kind == "rss":
        return "rss", limits["rss"]
    if strict or baseline >= MACRO_THRESHOLD_MS:
        return "macro", limits["macro"]
    return "micro", limits["micro"]


def compare(baseline: dict, candidate: dict, limits: dict[str, float], strict: bool) -> tuple[list[dict], list[str]]:
    """Returns per-metric rows and a list of failures."""
    left = extract(baseline)
    right = extract(candidate)
    rows = []
    failures = []
    for path in sorted(set(left) & set(right)):
        kind_left, value_left = left[path]
        kind_right, value_right = right[path]
        if kind_left != kind_right:
            failures.append(f"{path}: metric kind changed ({kind_left} -> {kind_right})")
            continue
        if value_left == 0:
            continue
        drift = (value_right - value_left) / value_left * 100.0
        name, percent = band(kind_left, value_left, limits, strict)
        ok = abs(drift) <= percent
        rows.append(
            {
                "metric": path.lstrip("/"),
                "kind": kind_left,
                "band": name,
                "tolerance_percent": percent,
                "baseline": value_left,
                "candidate": value_right,
                "drift_percent": drift,
                "ok": ok,
            }
        )
        if not ok:
            failures.append(
                f"{path.lstrip('/')}: {value_left:g} -> {value_right:g} "
                f"({drift:+.1f}%, {name} band ±{percent:g}%)"
            )
    missing = sorted(set(left) ^ set(right))
    for path in missing:
        side = "baseline" if path in left else "candidate"
        failures.append(f"{path.lstrip('/')}: measured only in the {side} run (not comparable)")
    return rows, failures


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--http-baseline", type=Path, default=None)
    parser.add_argument("--http-candidate", type=Path, default=None)
    parser.add_argument("--macro-percent", type=float, default=10.0)
    parser.add_argument("--micro-percent", type=float, default=30.0)
    parser.add_argument("--rss-percent", type=float, default=5.0)
    parser.add_argument("--http-percent", type=float, default=30.0)
    parser.add_argument("--strict", action="store_true", help="apply the macro band to every wall-clock metric")
    parser.add_argument("--json", action="store_true", help="emit the comparison as JSON")
    parser.add_argument("--quiet", action="store_true", help="only print failures")
    args = parser.parse_args(argv)

    limits = {
        "macro": args.macro_percent,
        "micro": args.micro_percent,
        "rss": args.rss_percent,
        "http": args.http_percent,
    }
    rows, failures = compare(
        json.loads(args.baseline.read_text()),
        json.loads(args.candidate.read_text()),
        limits,
        args.strict,
    )

    http_rows = []
    if (args.http_baseline is None) != (args.http_candidate is None):
        parser.error("--http-baseline and --http-candidate must be given together")
    if args.http_baseline is not None:
        before = http_rates(args.http_baseline)
        after = http_rates(args.http_candidate)
        for mode in sorted(set(before) & set(after)):
            drift = (after[mode] - before[mode]) / before[mode] * 100.0
            ok = abs(drift) <= args.http_percent
            http_rows.append(
                {
                    "metric": f"http/{mode}",
                    "kind": "rps",
                    "band": "http",
                    "tolerance_percent": args.http_percent,
                    "baseline": before[mode],
                    "candidate": after[mode],
                    "drift_percent": drift,
                    "ok": ok,
                }
            )
            if not ok:
                failures.append(
                    f"http/{mode}: {before[mode]:.0f} -> {after[mode]:.0f} rps ({drift:+.1f}%, "
                    f"http band ±{args.http_percent:g}%) — loopback throughput is not a release gate (§6)"
                )
        missing = sorted(set(before) ^ set(after))
        for mode in missing:
            failures.append(f"http/{mode}: present in only one HTTP run")

    all_rows = rows + http_rows
    if args.json:
        print(json.dumps({"rows": all_rows, "failures": failures, "limits": limits}, indent=2, sort_keys=True))
    elif not args.quiet:
        header = f"{'metric':58} {'band':6} {'±%':>5} {'baseline':>12} {'candidate':>12} {'drift':>9}"
        print(header)
        print("-" * len(header))
        for row in all_rows:
            marker = "ok" if row["ok"] else "FAIL"
            print(
                f"{row['metric'][:58]:58} {row['band']:6} {row['tolerance_percent']:5g} "
                f"{row['baseline']:12.2f} {row['candidate']:12.2f} {row['drift_percent']:+8.1f}% {marker}"
            )
        print(f"\n{len(all_rows)} metrics compared, {len(failures)} outside tolerance")
    if failures:
        for failure in failures:
            print(f"VIOLATION: {failure}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
