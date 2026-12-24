#!/usr/bin/env python3
"""Build and measure the Phase 10.5j headless Nexa UI/runtime baseline.

The Rust binary times deterministic operations with std::time::Instant.
This Linux runner launches independent processes, records parent-observed
startup-to-exit wall time, and obtains per-child peak RSS from wait4(2).
It deliberately does not invoke an Android emulator or infer device behavior.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import math
import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_OUTPUT = ROOT / "benchmarks" / "results" / "phase10_5j_ui_runtime.json"
BINARY_NAME = "nexa-ui-perf"
EXPECTED_SCHEMA = "nexa.phase10_5j.ui-bench/v1"
BENCHMARKS = (
    "screen_tree_build",
    "schedule_compute",
    "state_write_and_schedule_execute",
    "layout_committed",
    "build_scene",
    "emit_display_list",
    "build_semantics",
    "headless_frame_pipeline",
)


def nearest_rank(values: list[float], percentile: float) -> float:
    """Return the nearest-rank percentile (rank = ceil(p * N), one-based)."""
    if not values:
        raise ValueError("cannot summarize an empty sample")
    if not 0.0 < percentile <= 1.0:
        raise ValueError("percentile must be in (0, 1]")
    ordered = sorted(values)
    return ordered[math.ceil(percentile * len(ordered)) - 1]


def summarize(values: list[float]) -> dict[str, float | int]:
    """Summarize raw samples; p95/p99 use nearest rank and IQR = Q3 - Q1."""
    if not values:
        raise ValueError("cannot summarize an empty sample")
    ordered = sorted(values)
    q1 = nearest_rank(ordered, 0.25)
    q3 = nearest_rank(ordered, 0.75)
    return {
        "count": len(ordered),
        "min": min(ordered),
        "median": float(statistics.median(ordered)),
        "p95_nearest_rank": nearest_rank(ordered, 0.95),
        "p99_nearest_rank": nearest_rank(ordered, 0.99),
        "iqr_nearest_rank": q3 - q1,
        "max": max(ordered),
    }


def linux_memory_kib() -> int | None:
    try:
        for line in Path("/proc/meminfo").read_text().splitlines():
            if line.startswith("MemTotal:"):
                return int(line.split()[1])
    except (OSError, ValueError):
        pass
    return None


def cpu_model() -> str | None:
    try:
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith(("model name", "Hardware")) and ":" in line:
                return line.split(":", 1)[1].strip()
    except OSError:
        pass
    return None


def read_first_line(path: str) -> str | None:
    try:
        return Path(path).read_text().strip().splitlines()[0]
    except (OSError, IndexError):
        return None


def os_release_name() -> str | None:
    try:
        content = Path("/etc/os-release").read_text()
    except OSError:
        return None
    match = re.search(r'^PRETTY_NAME="?(.*?)"?$', content, re.MULTILINE)
    return match.group(1) if match else None


def workspace_filesystem() -> dict[str, str] | None:
    df = shutil.which("df")
    if not df:
        return None
    result = subprocess.run(
        [df, "-T", str(ROOT)], check=False, capture_output=True, text=True
    )
    lines = result.stdout.splitlines()
    if result.returncode != 0 or len(lines) < 2:
        return None
    fields = lines[-1].split()
    if len(fields) < 3:
        return None
    return {"device": fields[0], "type": fields[1], "mount_or_path": fields[-1]}


def command_text(command: list[str]) -> str | None:
    executable = shutil.which(command[0])
    if executable is None:
        return None
    result = subprocess.run(
        [executable, *command[1:]], check=False, capture_output=True, text=True
    )
    text = (result.stdout + result.stderr).strip()
    return text if result.returncode == 0 else f"exit {result.returncode}: {text}"


def git_revision() -> str | None:
    return command_text(["git", "rev-parse", "HEAD"])


def worktree_dirty() -> bool | None:
    status = command_text(["git", "status", "--porcelain"])
    if status is None:
        return None
    return bool(status)


def system_metadata() -> dict[str, Any]:
    return {
        "os_name": os_release_name(),
        "platform": platform.platform(),
        "kernel": platform.release(),
        "machine": platform.machine(),
        "cpu_model": cpu_model(),
        "logical_cpus": os.cpu_count(),
        "memory_total_kib": linux_memory_kib(),
        "cpu_governor": read_first_line(
            "/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor"
        ),
        "cgroup_cpu_max": read_first_line("/sys/fs/cgroup/cpu.max"),
        "cgroup_memory_max": read_first_line("/sys/fs/cgroup/memory.max"),
        "workspace_filesystem": workspace_filesystem(),
    }


def target_directory() -> Path:
    configured = os.environ.get("CARGO_TARGET_DIR")
    if configured:
        path = Path(configured).expanduser()
        return (ROOT / path).resolve() if not path.is_absolute() else path.resolve()
    return ROOT / "target"


def executable_path() -> Path:
    return target_directory() / "release" / BINARY_NAME


def run_child_wait4(executable: Path, arguments: list[str]) -> dict[str, Any]:
    """Exec one child, capture its compact JSON, and retain wait4 RSS/CPU stats."""
    if not hasattr(os, "wait4") or platform.system() != "Linux":
        raise RuntimeError("peak-RSS measurement requires Linux os.wait4")

    read_fd, write_fd = os.pipe()
    started_ns = time.perf_counter_ns()
    pid = os.fork()
    if pid == 0:
        try:
            os.close(read_fd)
            os.dup2(write_fd, 1)
            os.dup2(write_fd, 2)
            if write_fd not in (1, 2):
                os.close(write_fd)
            os.execv(str(executable), [str(executable), *arguments])
        except BaseException as error:  # child must not return into the runner
            try:
                os.write(2, f"child exec failed: {error}\n".encode())
            finally:
                os._exit(127)

    os.close(write_fd)
    try:
        with os.fdopen(read_fd, "rb", closefd=True) as pipe:
            output_bytes = pipe.read()
        waited_pid, status, usage = os.wait4(pid, 0)
    except BaseException:
        try:
            os.kill(pid, 9)
        except ProcessLookupError:
            pass
        try:
            os.wait4(pid, 0)
        except ChildProcessError:
            pass
        raise

    wall_ns = time.perf_counter_ns() - started_ns
    if waited_pid != pid:
        raise RuntimeError(f"wait4 returned unexpected child pid {waited_pid}, expected {pid}")
    if not os.WIFEXITED(status) or os.WEXITSTATUS(status) != 0:
        exit_description = (
            f"exit {os.WEXITSTATUS(status)}"
            if os.WIFEXITED(status)
            else f"signal {os.WTERMSIG(status)}"
        )
        raise RuntimeError(
            f"{executable.name} {arguments!r} failed ({exit_description}):\n"
            + output_bytes.decode("utf-8", errors="replace")
        )
    try:
        document = json.loads(output_bytes)
    except json.JSONDecodeError as error:
        raise RuntimeError(
            "benchmark did not emit one valid JSON document:\n"
            + output_bytes.decode("utf-8", errors="replace")
        ) from error
    if document.get("schema") != EXPECTED_SCHEMA:
        raise RuntimeError(f"unexpected benchmark schema: {document.get('schema')!r}")

    return {
        "process_wall_ns": wall_ns,
        "peak_rss_kib": int(usage.ru_maxrss),
        "user_cpu_s": usage.ru_utime,
        "system_cpu_s": usage.ru_stime,
        "document": document,
    }


def timed_values(runs: list[dict[str, Any]], key: str) -> list[float]:
    return [float(run["document"]["timings_ns"][key]) for run in runs]


def process_values(runs: list[dict[str, Any]], key: str) -> list[float]:
    return [float(run[key]) for run in runs]


def summarize_metric(values: list[float], unit: str) -> dict[str, Any]:
    return {"unit": unit, **summarize(values)}


def run_startup_probes(
    executable: Path, warmup_processes: int, repetitions: int
) -> dict[str, Any]:
    arguments = ["--mode", "startup", "--warmup", "0", "--iterations", "1"]
    for _ in range(warmup_processes):
        run_child_wait4(executable, arguments)  # discarded; warms process/filesystem path

    runs = [run_child_wait4(executable, arguments) for _ in range(repetitions)]
    return {
        "discarded_warmup_processes": warmup_processes,
        "measured_process_repetitions": repetitions,
        "metrics": {
            "process_wall": summarize_metric(
                process_values(runs, "process_wall_ns"), "ns"
            ),
            "main_to_first_frame": summarize_metric(
                timed_values(runs, "main_to_first_frame"), "ns"
            ),
            "text_pipeline_init": summarize_metric(
                timed_values(runs, "text_pipeline_init"), "ns"
            ),
            "screen_tree_build": summarize_metric(
                timed_values(runs, "screen_tree_build"), "ns"
            ),
            "initial_frame_layout_scene_display_list_semantics": summarize_metric(
                timed_values(runs, "initial_frame_layout_scene_display_list_semantics"),
                "ns",
            ),
            "peak_rss": summarize_metric(
                process_values(runs, "peak_rss_kib"), "KiB"
            ),
        },
        "raw_runs": [
            {
                "process_wall_ns": run["process_wall_ns"],
                "peak_rss_kib": run["peak_rss_kib"],
                "user_cpu_s": run["user_cpu_s"],
                "system_cpu_s": run["system_cpu_s"],
                "timings_ns": run["document"]["timings_ns"],
                "outputs": run["document"]["outputs"],
            }
            for run in runs
        ],
    }


def run_frame_probes(
    executable: Path, warmup_iterations: int, iterations: int, repetitions: int
) -> dict[str, Any]:
    arguments = [
        "--mode",
        "frames",
        "--warmup",
        str(warmup_iterations),
        "--iterations",
        str(iterations),
    ]
    runs = [run_child_wait4(executable, arguments) for _ in range(repetitions)]

    per_operation: dict[str, dict[str, Any]] = {}
    for metric in BENCHMARKS:
        samples = []
        for run in runs:
            batch = run["document"]["benchmarks"][metric]
            if batch["iterations"] != iterations:
                raise RuntimeError(
                    f"{metric} reported {batch['iterations']} iterations, expected {iterations}"
                )
            samples.append(batch["total_ns"] / batch["iterations"])
        per_operation[metric] = summarize_metric(samples, "ns/op")

    return {
        "discarded_warmup_iterations_per_operation": warmup_iterations,
        "iterations_per_operation_per_process": iterations,
        "measured_process_repetitions": repetitions,
        "metrics": {
            "process_wall": summarize_metric(
                process_values(runs, "process_wall_ns"), "ns"
            ),
            "peak_rss": summarize_metric(
                process_values(runs, "peak_rss_kib"), "KiB"
            ),
            "operations": per_operation,
        },
        "raw_runs": [
            {
                "process_wall_ns": run["process_wall_ns"],
                "peak_rss_kib": run["peak_rss_kib"],
                "user_cpu_s": run["user_cpu_s"],
                "system_cpu_s": run["system_cpu_s"],
                "timings_ns": run["document"]["timings_ns"],
                "benchmarks": run["document"]["benchmarks"],
                "outputs": run["document"]["outputs"],
            }
            for run in runs
        ],
    }


def artifact_sizes(binary: Path) -> dict[str, Any]:
    release_deps = binary.parent / "deps"
    libraries = sorted(release_deps.glob("libnexa_ui-*.rlib"))
    library = max(libraries, key=lambda path: path.stat().st_size) if libraries else None
    return {
        "benchmark_executable": {
            "filename": binary.name,
            "size_bytes": binary.stat().st_size if binary.exists() else None,
            "is_product_apk": False,
        },
        "nexa_ui_rlib": {
            "filename": library.name if library else None,
            "size_bytes": library.stat().st_size if library else None,
            "is_android_shared_library": False,
        },
    }


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repetitions", type=int, default=30)
    parser.add_argument("--warmup", type=int, default=5, help="discarded iterations per UI operation")
    parser.add_argument("--iterations", type=int, default=100, help="measured iterations per UI operation")
    parser.add_argument("--startup-warmup-processes", type=int, default=5)
    parser.add_argument("--output", type=Path, default=DEFAULT_OUTPUT)
    parser.add_argument("--skip-build", action="store_true", help="use the already-built release executable")
    options = parser.parse_args()
    if options.repetitions < 1:
        parser.error("--repetitions must be at least 1")
    if options.warmup < 0:
        parser.error("--warmup must be non-negative")
    if options.iterations < 1:
        parser.error("--iterations must be at least 1")
    if options.startup_warmup_processes < 0:
        parser.error("--startup-warmup-processes must be non-negative")
    return options


def main() -> int:
    options = parse_args()
    if platform.system() != "Linux" or not hasattr(os, "wait4"):
        print("error: this harness currently requires Linux and os.wait4", file=sys.stderr)
        return 2

    build_command = [
        "cargo",
        "build",
        "--offline",
        "--locked",
        "--release",
        "-p",
        "nexa-ui",
        "--bin",
        BINARY_NAME,
    ]
    if not options.skip_build:
        completed = subprocess.run(build_command, cwd=ROOT, check=False)
        if completed.returncode != 0:
            return completed.returncode

    binary = executable_path()
    if not binary.is_file():
        print(f"error: benchmark executable not found: {binary}", file=sys.stderr)
        print("run cargo build --offline --locked --release -p nexa-ui --bin nexa-ui-perf", file=sys.stderr)
        return 2

    measured_at = dt.datetime.now(dt.timezone.utc).isoformat()
    startup = run_startup_probes(
        binary, options.startup_warmup_processes, options.repetitions
    )
    frames = run_frame_probes(binary, options.warmup, options.iterations, options.repetitions)
    revision = git_revision()
    dirty = worktree_dirty()
    rustc_verbose = command_text(["rustc", "-vV"])
    result = {
        "schema": "nexa.phase10_5j.measurements/v1",
        "measured_at_utc": measured_at,
        "source": {
            "git_revision": revision,
            "worktree_dirty_before_result_write": dirty,
        },
        "toolchain": {
            "rustc": command_text(["rustc", "--version"]),
            "rustc_verbose": rustc_verbose,
            "cargo": command_text(["cargo", "--version"]),
            "python": sys.version,
            "rustflags": os.environ.get("RUSTFLAGS", ""),
            "build_profile": "Cargo release defaults (--release)",
            "build_command": " ".join(build_command),
        },
        "measurement_method": {
            "in_process_timer": "std::time::Instant; total nanoseconds divided by iterations",
            "process_timer": "Python time.perf_counter_ns from immediately before fork until child exit/output EOF",
            "peak_memory": "Linux os.wait4 ru_maxrss per child, KiB",
            "summary_quantiles": "median is the arithmetic median (midpoint for even N); p25/p75/p95/p99 use nearest rank; IQR = nearest-rank p75 - p25",
            "startup_cache_policy": f"fresh process per sample; no page-cache clearing; {options.startup_warmup_processes} discarded startup probes before measured probes",
            "frames_warmup_policy": f"{options.warmup} discarded operations per operation per process, then {options.iterations} measured operations per operation per process",
            "startup_warmup_processes": options.startup_warmup_processes,
            "frame_warmup_iterations_per_operation": options.warmup,
            "frame_iterations_per_operation": options.iterations,
            "process_repetitions_per_mode": options.repetitions,
        },
        "system": system_metadata(),
        "workload": {
            "ui_screen": {
                "description": "one Column; ten Text list rows; one Button; one TextField",
                "screen_nodes": 13,
                "screen_children": 12,
                "viewport_dp": [360, 640],
                "direction": "LTR",
                "text_scale": "FontScale::One",
            },
            "scheduler": {
                "description": "one root component, 32 child components, shared root-owned u64 State read by root and every child",
                "components": 33,
                "shared_state_readers": 33,
                "expected_top_level_schedule_entries": 1,
            },
        },
        "artifact_sizes": artifact_sizes(binary),
        "startup": startup,
        "frames": frames,
        "methodology_minimum_met": (
            options.repetitions >= 30
            and options.warmup >= 5
            and options.startup_warmup_processes >= 5
        ),
    }

    output_path = options.output.expanduser()
    if not output_path.is_absolute():
        output_path = (ROOT / output_path).resolve()
    output_path.parent.mkdir(parents=True, exist_ok=True)
    output_path.write_text(json.dumps(result, indent=2, sort_keys=True) + "\n")

    print(f"Phase 10.5j headless UI/runtime benchmark: {output_path}")
    print(f"source={revision} dirty_before_result_write={dirty} repetitions={options.repetitions}")
    print("startup metrics (median; min..max):")
    for metric, values in startup["metrics"].items():
        scale = 1024.0 if values["unit"] == "KiB" else 1_000_000.0 if values["unit"] == "ns" else 1.0
        unit = "MiB" if values["unit"] == "KiB" else "ms" if values["unit"] == "ns" else values["unit"]
        print(f"  {metric}: {values['median'] / scale:.3f} {unit} ({values['min'] / scale:.3f}..{values['max'] / scale:.3f})")
    print("frame/runtime operation metrics (median; min..max):")
    for metric, values in frames["metrics"]["operations"].items():
        scale = 1000.0 if values["unit"] == "ns/op" else 1.0
        unit = "µs/op" if values["unit"] == "ns/op" else values["unit"]
        print(f"  {metric}: {values['median'] / scale:.3f} {unit} ({values['min'] / scale:.3f}..{values['max'] / scale:.3f})")
    print(
        "peak RSS median: "
        f"startup={startup['metrics']['peak_rss']['median'] / 1024.0:.2f} MiB; "
        f"frames={frames['metrics']['peak_rss']['median'] / 1024.0:.2f} MiB"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
