#!/usr/bin/env python3
"""Phase 12F interop-overhead measurement (plan §5.5 item 2).

The plan asks 12F to measure "interop overhead". No harness for it existed: the
Phase 07 interop example proves correctness across the C ABI (and for Python and
Node) but times nothing. This script adds a bounded, reproducible measurement of
**one cross-language call** using the example's real, separately compiled C
library and its generated Nexa bindings — nothing is hand-wrapped and nothing is
faked:

* `libmathkit.a` is built from `examples/interop/mathkit/c/mathkit.c`;
* `mk_mathkit.nx` is copied verbatim from the example's generated bindings;
* two Nexa programs run the same bounded loop: one calls the C library through
  the generated `add` binding (status return + out-parameter + `Result`
  lowering), the other calls a pure-Nexa function.

Reported numbers (Contract §12): per-call wall time of the FFI path, the pure
Nexa loop as a **reference floor** (a C compiler may inline or close-form the
native loop, so it is a lower bound, not an equal-work baseline), and the
process-startup floor from the same binaries.

    python3 benchmarks/run_phase12f_interop.py \
        --nexa target/release/nexa --iterations 2000000 \
        --output benchmarks/results/phase12f_interop_overhead.json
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
MATHKIT = REPO_ROOT / "examples" / "interop" / "mathkit"

MANIFEST = """[package]
name = "{name}"
version = "0.1.0"
edition = "2027"
surface = "compact"

[targets]
bin = [{{ name = "{name}", path = "src/main.nx" }}]

[runtime]
profile = "core"
"""

FFI_MAIN = """// FFI path: one cross-language call per iteration through the generated binding.
pub mod mk_mathkit;
use mk_mathkit::{{add}};
use std::console::{{print, IoError}};

fn main() -> Result<(), IoError> {{
    let mut acc: I32 = 0
    let mut i: I32 = 0
    while i < {iterations} {{
        let v = match add(i, 1) {{
            Ok(value) => value,
            Err(_) => 0,
        }}
        acc = acc ^ v
        i += 1
    }}
    print(acc)
}}
"""

NATIVE_MAIN = """// Reference floor: the same loop with an in-language function (no C ABI).
use std::console::{{print, IoError}};

fn local_add(a: I32, b: I32) -> I32 {{
    a + b
}}

fn main() -> Result<(), IoError> {{
    let mut acc: I32 = 0
    let mut i: I32 = 0
    while i < {iterations} {{
        let v = local_add(i, 1)
        acc = acc ^ v
        i += 1
    }}
    print(acc)
}}
"""

STARTUP_MAIN = """// Startup floor: the same program shape with no loop.
use std::console::{print, IoError};

fn main() -> Result<(), IoError> {
    print(0)
}
"""


def run(command: list[str], cwd: Path, env: dict[str, str] | None = None) -> subprocess.CompletedProcess:
    result = subprocess.run(
        command, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE
    )
    if result.returncode != 0:
        sys.stderr.write(result.stdout.decode(errors="replace"))
        sys.stderr.write(result.stderr.decode(errors="replace"))
        raise SystemExit(f"command failed: {' '.join(command)}")
    return result


def measure(command: list[str], cwd: Path, warmups: int, runs: int) -> dict[str, float]:
    for _ in range(warmups):
        run(command, cwd)
    samples = []
    for _ in range(runs):
        start = time.perf_counter_ns()
        run(command, cwd)
        samples.append((time.perf_counter_ns() - start) / 1e6)
    ordered = sorted(samples)
    return {
        "runs": float(runs),
        "min_ms": ordered[0],
        "median_ms": statistics.median(samples),
        "p95_ms": ordered[max(0, min(len(ordered) - 1, round((len(ordered) - 1) * 0.95)))],
        "max_ms": ordered[-1],
        "raw_ms": samples,
    }


def _first_line(command: list[str], default: str = "unknown", cwd: Path | None = None) -> str:
    """First line of a tool's version output, or `default` when unavailable."""
    try:
        completed = subprocess.run(command, cwd=cwd, capture_output=True, text=True)
    except OSError:
        return default
    lines = [line for line in completed.stdout.splitlines() if line.strip()]
    return lines[0] if lines else default


def header(nexa: Path, iterations: int, warmups: int, runs: int) -> dict:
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
        "cargo_profile": "release (default release profile, no explicit opt flags)",
        "backend": "c11",
        "runtime_profile": "core",
        "target": "x86_64-unknown-linux-gnu",
        "os": f"{platform.system()}-{platform.release()} ({platform.libc_ver()[0]} {platform.libc_ver()[1]})",
        "arch": platform.machine(),
        "cpu_model": cpu or "unknown",
        "cpu_count": os.cpu_count(),
        "hardware_profile": "SB-2C4G (sandbox: 2 vCPU, ~3.9 GiB RAM, no KVM) - not HW-DEV-STD",
        "workload": (
            "bounded while-loop of --iterations; one generated-binding C call per "
            "iteration vs one in-language call"
        ),
        "method": "wall time with perf_counter_ns over whole processes; median of --runs after --warmups",
        "tool": "benchmarks/run_phase12f_interop.py",
        "protocol": {"iterations": iterations, "warmups": warmups, "runs": runs},
        "limitations": [
            "Process wall time includes ~1 ms process startup; the startup program in the "
            "same package measures that floor so it can be subtracted.",
            "The pure-Nexa loop is a reference floor, not an equal-work baseline: gcc may "
            "inline or close-form it (observed), so it is a lower bound.",
            "Whole-process timing does not isolate CPU frequency, cache or page-cache state; "
            "OS page cache cannot be dropped without root.",
            "x86-64 Linux only; no macOS/Windows/Android numbers exist (PD-9).",
        ],
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--nexa", default=str(REPO_ROOT / "target" / "release" / "nexa"))
    parser.add_argument("--iterations", type=int, default=2_000_000)
    parser.add_argument("--warmups", type=int, default=5)
    parser.add_argument("--runs", type=int, default=30)
    parser.add_argument(
        "--output",
        type=Path,
        default=REPO_ROOT / "benchmarks" / "results" / "phase12f_interop_overhead.json",
    )
    args = parser.parse_args()
    if args.warmups < 5 or args.runs < 30:
        parser.error("PERFORMANCE_TARGETS.md §3 requires >=5 warmups and >=30 measured runs")
    nexa = Path(args.nexa).resolve()
    if not nexa.is_file():
        raise SystemExit(f"nexa binary not found at {nexa} (cargo build --release -p nexa)")

    with tempfile.TemporaryDirectory(prefix="nexa-interop-overhead-") as tmp:
        root = Path(tmp)
        libdir = root / "lib"
        libdir.mkdir()
        cc = os.environ.get("NEXA_CC") or os.environ.get("CC") or "cc"
        # 1. Real C library from the interop example.
        run(
            [
                cc,
                "-O2",
                "-I",
                str(MATHKIT / "generated"),
                "-c",
                str(MATHKIT / "c" / "mathkit.c"),
                "-o",
                str(libdir / "mathkit.o"),
            ],
            libdir,
        )
        run(["ar", "rcs", str(libdir / "libmathkit.a"), str(libdir / "mathkit.o")], libdir)

        # 2. One package per program (the manifest parser accepts a single
        #    inline-table bin target, so three tiny packages keep it simple).
        env = os.environ.copy()
        env["NEXA_CACHE_DIR"] = str(root / "cache")
        sources = {
            "ffi_bench": FFI_MAIN.format(iterations=args.iterations),
            "native_bench": NATIVE_MAIN.format(iterations=args.iterations),
            "startup_bench": STARTUP_MAIN,
        }
        binaries = {}
        for name, source in sources.items():
            package = root / name
            (package / "src").mkdir(parents=True)
            (package / "nexa.toml").write_text(MANIFEST.format(name=name))
            (package / "src" / "main.nx").write_text(source)
            if name == "ffi_bench":
                shutil.copy(
                    MATHKIT / "generated" / "mk_mathkit.nx",
                    package / "src" / "mk_mathkit.nx",
                )
            output = root / f"{name}.bin"
            run(
                [
                    str(nexa),
                    "build",
                    str(package),
                    "--release",
                    "--no-cache",
                    "--link-arg",
                    f"-L{libdir}",
                    "-o",
                    str(output),
                ],
                package,
                env,
            )
            if not output.is_file():
                raise SystemExit(f"build produced no artifact for {name}")
            binaries[name] = output

        results = {
            "ffi_per_iteration": measure([str(binaries["ffi_bench"])], root, args.warmups, args.runs),
            "native_per_iteration": measure([str(binaries["native_bench"])], root, args.warmups, args.runs),
            "startup": measure([str(binaries["startup_bench"])], root, args.warmups, args.runs),
        }
        iterations = args.iterations
        derived = {
            "ffi_ns_per_call_median": (results["ffi_per_iteration"]["median_ms"] * 1e6) / iterations,
            "native_ns_per_iteration_median": (results["native_per_iteration"]["median_ms"] * 1e6) / iterations,
            "startup_ms_median": results["startup"]["median_ms"],
            "ffi_ns_per_call_net_of_startup": (
                (results["ffi_per_iteration"]["median_ms"] - results["startup"]["median_ms"]) * 1e6
            )
            / iterations,
        }
        document = {
            "header": header(nexa, iterations, args.warmups, args.runs),
            "results": results,
            "derived": derived,
        }
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(document, indent=2, sort_keys=True) + "\n")
        print(json.dumps({"derived": derived, "output": str(args.output)}, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
