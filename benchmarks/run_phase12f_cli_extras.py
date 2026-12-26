#!/usr/bin/env python3
"""Phase 12F CLI-side measurements: preview, cold/incremental build, cache hits.

Plan §5.5 item 2 lists dimensions that no existing harness covers:

* **cold and incremental compile times** for a *package* build (the Phase 05
  harness covers single-file cold compiles; "warm build" in the Phase 06 harness
  is a fully cached no-op rebuild),
* **cache hit rate**,
* **preview generation** (the deterministic TUI preview and the SVG screenshot).

Each measurement keeps the contract's cold/warm distinction explicit
(`PERFORMANCE_TARGETS.md` §3 item 3): a cold build gets a fresh cache directory
and a fresh package copy, an incremental build edits exactly one function body
in an existing package, and a cache-hit build changes nothing at all.

    python3 benchmarks/run_phase12f_cli_extras.py --nexa target/release/nexa \
        --output benchmarks/results/phase12f_cli_extras.json
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent

COUNTER = """use std::collections::Vec;
use ui::{State, ClickEvent};

pub component Counter(label: borrow str, start: I32) {
    let initial = *start
    state count = initial
    view {
        Row(gap: 8.0) {
            Text(text: label)
            Text(text: count.get())
            Button(label: "+", on_click: move |_| count.set(count.get() + 1))
        }
    }
}
"""

PROPS = '{"label":"hi","start":0}'


def run(command: list[str], cwd: Path, env: dict[str, str] | None = None) -> subprocess.CompletedProcess:
    result = subprocess.run(command, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if result.returncode != 0:
        sys.stderr.write(result.stdout.decode(errors="replace"))
        sys.stderr.write(result.stderr.decode(errors="replace"))
        raise SystemExit(f"command failed: {' '.join(command)}")
    return result


def summarise(samples: list[float], runs: int) -> dict:
    ordered = sorted(samples)
    return {
        "runs": float(runs),
        "min_ms": ordered[0],
        "median_ms": statistics.median(samples),
        "p95_ms": ordered[max(0, min(len(ordered) - 1, round((len(ordered) - 1) * 0.95)))],
        "max_ms": ordered[-1],
        "raw_ms": samples,
    }


def measure(command: list[str], cwd: Path, warmups: int, runs: int, env: dict[str, str] | None = None) -> dict:
    for _ in range(warmups):
        run(command, cwd, env)
    samples = []
    for _ in range(runs):
        start = time.perf_counter_ns()
        run(command, cwd, env)
        samples.append((time.perf_counter_ns() - start) / 1e6)
    return summarise(samples, runs)


def run_timed(command: list[str], cwd: Path, env: dict[str, str] | None = None) -> tuple[float, str]:
    start = time.perf_counter_ns()
    result = run(command, cwd, env)
    elapsed = (time.perf_counter_ns() - start) / 1e6
    return elapsed, (result.stdout + result.stderr).decode(errors="replace")


def run_timed_rss(command: list[str], cwd: Path, env: dict[str, str] | None = None) -> tuple[float, int]:
    """Runs `command` and returns `(wall_ms, peak_rss_bytes)` via `os.wait4`."""
    start = time.perf_counter_ns()
    process = subprocess.Popen(
        command, cwd=cwd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE
    )
    _, status, usage = os.wait4(process.pid, 0)
    elapsed = (time.perf_counter_ns() - start) / 1e6
    stderr = process.stderr.read() if process.stderr is not None else b""
    if process.stderr is not None:
        process.stderr.close()
    if not os.WIFEXITED(status) or os.WEXITSTATUS(status) != 0:
        sys.stderr.write(stderr.decode(errors="replace"))
        raise SystemExit(f"command failed (status={status}): {' '.join(command)}")
    return elapsed, usage.ru_maxrss * 1024


def synthetic_corpus(lines: int) -> str:
    """A synthetic single-file corpus of `lines` lines of distinct tiny functions.

    Labelled synthetic in the report: the repository holds 1,416 lines of Nexa
    in total, so there is no real 10k-line project to measure.
    """
    body = "fn f{index}(a: I32) -> I32 {{ a + {index} }}\n"
    out = []
    index = 0
    total = 0
    while total < lines:
        line = body.format(index=index)
        out.append(line)
        total += 1
        index += 1
    return "".join(out)


def _first_line(command: list[str], default: str = "unknown", cwd: Path | None = None) -> str:
    """First line of a tool's version output, or `default` when unavailable."""
    try:
        completed = subprocess.run(command, cwd=cwd, capture_output=True, text=True)
    except OSError:
        return default
    lines = [line for line in completed.stdout.splitlines() if line.strip()]
    return lines[0] if lines else default


def header(nexa: Path, warmups: int, runs: int) -> dict:
    rustc = _first_line(["rustc", "--version"])
    cc = os.environ.get("NEXA_CC") or os.environ.get("CC") or "cc"
    cc_version = _first_line([cc, "--version"])
    cpu = ""
    try:
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                cpu = line.split(":", 1)[1].strip()
                break
    except OSError:
        pass
    git_sha = _first_line(["git", "rev-parse", "HEAD"], cwd=REPO_ROOT)
    dirty = bool(_first_line(["git", "status", "--porcelain"], default="", cwd=REPO_ROOT).strip())
    return {
        "schema_version": 1,
        "phase": "12F",
        "timestamp_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "git_sha": git_sha,
        "git_dirty": dirty,
        "toolchain": rustc,
        "cc": cc_version,
        "cargo_profile": "release (default release profile)",
        "backend": "c11",
        "runtime_profile": "core (package template) / ui preview (host)",
        "target": "x86_64-unknown-linux-gnu",
        "os": f"{platform.system()}-{platform.release()} ({platform.libc_ver()[0]} {platform.libc_ver()[1]})",
        "arch": platform.machine(),
        "cpu_model": cpu or "unknown",
        "cpu_count": os.cpu_count(),
        "hardware_profile": "SB-2C4G (sandbox: 2 vCPU, ~3.9 GiB RAM, no KVM) - not HW-DEV-STD",
        "workload": (
            "nexa new --template cli package: cold build (fresh cache+package copy per run), "
            "incremental build (one function-body edit per run), fully-cached rebuild; "
            "nexa preview / nexa screenshot of a fixed 4-widget counter component"
        ),
        "method": (
            "wall time with perf_counter_ns over whole CLI processes; median of --runs after "
            "--warmups; cold/warm distinguished per PERFORMANCE_TARGETS.md §3 item 3"
        ),
        "tool": "benchmarks/run_phase12f_cli_extras.py",
        "protocol": {"warmups": warmups, "runs": runs},
        "limitations": [
            "Single-host, single-toolchain; x86-64 Linux only (PD-9 blocks other hosts).",
            "Process wall time includes ~1-2 ms process startup and the host gcc invocation for "
            "builds; the host C compiler dominates a cold package build.",
            "OS page cache cannot be dropped without root, so 'cold' here means a cold build "
            "cache, not a cold page cache.",
            "The counter component is a synthetic minimum-size UI screen; it measures preview "
            "generation cost, not preview usability on large UI trees.",
            "The scale probe uses a SYNTHETIC corpus (repeated tiny functions). The repository "
            "contains 1,416 lines of Nexa in total, so PERFORMANCE_TARGETS.md's 10k-LOC "
            "workloads are not measurable here; those targets stay unmeasured.",
        ],
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--nexa", default=str(REPO_ROOT / "target" / "release" / "nexa"))
    parser.add_argument("--warmups", type=int, default=5)
    parser.add_argument("--runs", type=int, default=30)
    parser.add_argument("--hit-probe-builds", type=int, default=10)
    parser.add_argument(
        "--output",
        type=Path,
        default=REPO_ROOT / "benchmarks" / "results" / "phase12f_cli_extras.json",
    )
    args = parser.parse_args()
    if args.warmups < 5 or args.runs < 30:
        parser.error("PERFORMANCE_TARGETS.md §3 requires >=5 warmups and >=30 measured runs")
    nexa = Path(args.nexa).resolve()
    if not nexa.is_file():
        raise SystemExit(f"nexa binary not found at {nexa} (cargo build --release -p nexa)")

    with tempfile.TemporaryDirectory(prefix="nexa-phase12f-cli-") as tmp:
        root = Path(tmp)

        # --- preview / screenshot ---------------------------------------
        ui_dir = root / "ui"
        ui_dir.mkdir()
        (ui_dir / "counter.nx").write_text(COUNTER)
        (ui_dir / "props.json").write_text(PROPS)
        preview_out = ui_dir / "preview"
        preview = measure(
            [str(nexa), "preview", "counter.nx", "--component", "Counter",
             "--props", "props.json", "-o", str(preview_out)],
            ui_dir,
            args.warmups,
            args.runs,
        )
        screenshot = measure(
            [str(nexa), "screenshot", "counter.nx", "--component", "Counter",
             "--props", "props.json", "-o", str(ui_dir / "shot.svg")],
            ui_dir,
            args.warmups,
            args.runs,
        )

        # --- package builds --------------------------------------------
        template = root / "template"
        run([str(nexa), "new", str(template), "--template", "cli"], root, os.environ.copy())
        main_nx = template / "src" / "main.nx"
        original = main_nx.read_text()

        # Cold: fresh package copy + fresh cache for every measured run, so the
        # number includes codegen, gcc and a cold build cache.
        cold_samples = []
        for index in range(args.runs + args.warmups):
            workspace = root / f"cold_{index}"
            shutil.copytree(template, workspace)
            env = os.environ.copy()
            env["NEXA_CACHE_DIR"] = str(root / f"cold_cache_{index}")
            elapsed, _ = run_timed([str(nexa), "build"], workspace, env)
            shutil.rmtree(workspace, ignore_errors=True)
            if index >= args.warmups:
                cold_samples.append(elapsed)
        cold = summarise(cold_samples, args.runs)

        # Warm-cache no-op rebuild and incremental body edit.
        warm_env = os.environ.copy()
        warm_env["NEXA_CACHE_DIR"] = str(root / "warm_cache")
        run([str(nexa), "build"], template, warm_env)
        noop = measure([str(nexa), "build"], template, args.warmups, args.runs, warm_env)

        incremental_samples = []
        for index in range(args.runs + args.warmups):
            main_nx.write_text(original.replace("Hello from Nexa", f"Hello from Nexa {index}"))
            elapsed, _ = run_timed([str(nexa), "build"], template, warm_env)
            if index >= args.warmups:
                incremental_samples.append(elapsed)
        main_nx.write_text(original)
        incremental = summarise(incremental_samples, args.runs)

        # --- synthetic scale probe (nexa check) -----------------------
        # PERFORMANCE_TARGETS.md §4 states its incremental-check and peak-RAM
        # targets for a 10k-LOC project. The tree has 1,416 lines of Nexa total,
        # so the *stated workload* is unmeasured; this probe measures full
        # `nexa check` on a synthetic corpus purely to record how the current
        # front end scales, and is reported as synthetic everywhere.
        scaling = {}
        for lines in (1_000, 5_000, 10_000):
            corpus_dir = root / f"scale_{lines}"
            corpus_dir.mkdir()
            corpus = corpus_dir / "scale.nx"
            corpus.write_text(synthetic_corpus(lines))
            samples = []
            rss = []
            for index in range(args.runs + args.warmups):
                elapsed, peak = run_timed_rss([str(nexa), "check", str(corpus)], corpus_dir)
                if index >= args.warmups:
                    samples.append(elapsed)
                    rss.append(peak)
            summary = summarise(samples, args.runs)
            summary["peak_rss_max_bytes"] = max(rss)
            summary["peak_rss_median_bytes"] = statistics.median(rss)
            scaling[f"synthetic_{lines}_lines"] = summary

        # --- cache hit rate -------------------------------------------
        hit_root = root / "hit"
        run([str(nexa), "new", str(hit_root), "--template", "cli"], root, os.environ.copy())
        hit_env = os.environ.copy()
        hit_env["NEXA_CACHE_DIR"] = str(root / "hit_cache")
        hits = 0
        attempts = 0
        for _ in range(args.hit_probe_builds):
            _, output = run_timed([str(nexa), "build"], hit_root, hit_env)
            attempts += 1
            if "(cached)" in output:
                hits += 1
        cas_entries = len(list((Path(hit_env["NEXA_CACHE_DIR"]) / "cas" / "entries").rglob("*")))
        # One edit must miss, and reverting must hit again (content-addressed).
        (hit_root / "src" / "main.nx").write_text(
            original.replace("Hello from Nexa", "Hello from Nexa (edited)")
        )
        _, edited_output = run_timed([str(nexa), "build"], hit_root, hit_env)
        (hit_root / "src" / "main.nx").write_text(original)
        _, reverted_output = run_timed([str(nexa), "build"], hit_root, hit_env)

        document = {
            "header": header(nexa, args.warmups, args.runs),
            "results": {
                "preview_generation": preview,
                "screenshot_generation": screenshot,
                "cold_package_build": cold,
                "incremental_body_edit_build": incremental,
                "fully_cached_noop_rebuild": noop,
                "synthetic_check_scaling": scaling,
            },
            "cache": {
                "probe_builds": attempts,
                "hits": hits,
                "hit_rate": hits / attempts if attempts else 0.0,
                "cas_entry_files_after_probe": cas_entries,
                "edit_missed": "(cached)" not in edited_output,
                "revert_hit": "(cached)" in reverted_output,
            },
        }
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(document, indent=2, sort_keys=True) + "\n")
        print(
            json.dumps(
                {
                    "preview_median_ms": preview["median_ms"],
                    "screenshot_median_ms": screenshot["median_ms"],
                    "cold_package_build_median_ms": cold["median_ms"],
                    "incremental_body_edit_median_ms": incremental["median_ms"],
                    "fully_cached_noop_median_ms": noop["median_ms"],
                    "synthetic_check_10k_median_ms": scaling["synthetic_10000_lines"]["median_ms"],
                    "synthetic_check_10k_peak_rss_bytes": scaling["synthetic_10000_lines"]["peak_rss_max_bytes"],
                    "cache": document["cache"],
                    "output": str(args.output),
                },
                indent=2,
                sort_keys=True,
            )
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
