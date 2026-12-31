#!/usr/bin/env python3
"""Measure the parser nesting threshold and the deepest non-crafted source.

PD-14 keeps finding F-12D-04 (unbounded parser recursion → SIGABRT) at Medium,
with a recorded escalation trigger: *if a long-running/network path reaches deep
nesting in a non-crafted way*, the finding is reclassified. That trigger is only
decidable with two numbers, so this tool measures both and prints them:

* ``--nexa target/release/nexa`` — bisects the lowest nesting depth at which the
  given binary aborts, and samples the boundary to show whether it is stable;
* ``--corpus`` — reports the deepest bracket nesting in the repository's own
  `.nx` sources, i.e. the deepest *non-crafted* code that exists in the tree.

    python3 tools/security/nesting_depth_probe.py \
        --nexa target/release/nexa --corpus --json

Read-only: it writes one temporary file per probe and removes it.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent.parent

OPENING = "([{"
CLOSING = ")]}"
SOURCE_TEMPLATE = "fn f() -> I32 {{ {open}{body}{close} }}\n"


def nested_source(depth: int) -> str:
    """A single function whose body has `depth` nested parentheses around `1`.

    The body itself sits inside one function brace, so the file's total bracket
    nesting is ``depth + 1``; the probe bisects on total nesting, which is what
    the recursive parser actually consumes stack on.
    """
    if depth < 0:
        raise ValueError("depth must be non-negative")
    return SOURCE_TEMPLATE.format(open="(" * depth, body="1", close=")" * depth)


def bracket_depth(source: str) -> int:
    """Deepest simultaneous bracket nesting in `source` (ignores string contents)."""
    depth = 0
    deepest = 0
    for char in source:
        if char in OPENING:
            depth += 1
            deepest = max(deepest, depth)
        elif char in CLOSING:
            depth = max(0, depth - 1)
    return deepest


def corpus_depths(root: Path) -> list[tuple[int, str]]:
    """`(depth, relative path)` for every `.nx` file under `root`, deepest first."""
    results = []
    for path in root.rglob("*.nx"):
        if any(part in {"target", "vendor", ".git", "node_modules"} for part in path.parts):
            continue
        try:
            text = path.read_text(errors="replace")
        except OSError:
            continue
        results.append((bracket_depth(text), str(path.relative_to(root))))
    results.sort(reverse=True)
    return results


def aborts(nexa: Path, depth: int, workdir: Path) -> tuple[bool, str]:
    """True when `nexa check` fails on a `depth`-nested source (abort or error)."""
    source = workdir / "probe.nx"
    source.write_text(nested_source(depth))
    completed = subprocess.run(
        [str(nexa), "check", str(source)],
        cwd=workdir,
        capture_output=True,
        text=True,
    )
    return completed.returncode != 0, (completed.stdout + completed.stderr).strip()


def bisect_threshold(nexa: Path, workdir: Path, ceiling: int = 65536) -> dict:
    """Finds the highest depth that passes and the lowest depth that aborts."""
    if aborts(nexa, 1, workdir)[0]:
        raise SystemExit(f"{nexa} already fails at depth 1; not a usable measurement")
    low, high = 1, 2
    while high <= ceiling and not aborts(nexa, high, workdir)[0]:
        low, high = high, high * 2
    if high > ceiling:
        return {"highest_ok_depth": low, "lowest_abort_depth": None, "ceiling": ceiling}
    while low + 1 < high:
        middle = (low + high) // 2
        if aborts(nexa, middle, workdir)[0]:
            high = middle
        else:
            low = middle
    return {"highest_ok_depth": low, "lowest_abort_depth": high, "ceiling": ceiling}


def abort_message(nexa: Path, workdir: Path, depth: int, attempts: int = 5) -> str | None:
    """The message from an actual aborting run at `depth` (None if it never aborts)."""
    for _ in range(attempts):
        aborted, message = aborts(nexa, depth, workdir)
        if aborted:
            return message.splitlines()[-1] if message else ""
    return None


def boundary_stability(nexa: Path, workdir: Path, depth: int, repeats: int = 10) -> dict:
    """How often the boundary depth aborts, to expose ASLR-dependent jitter."""
    outcomes = [aborts(nexa, depth, workdir)[0] for _ in range(repeats)]
    return {"depth": depth, "repeats": repeats, "aborts": sum(outcomes)}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--nexa", type=Path, default=None, help="path to a built nexa binary")
    parser.add_argument("--corpus", action="store_true", help="scan the repository's .nx sources")
    parser.add_argument("--boundary-repeats", type=int, default=10)
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--root", type=Path, default=REPO_ROOT)
    args = parser.parse_args(argv)
    if args.nexa is None and not args.corpus:
        parser.error("nothing to do: pass --nexa and/or --corpus")

    report: dict = {"tool": "tools/security/nesting_depth_probe.py", "schema_version": 1}

    if args.corpus:
        depths = corpus_depths(args.root)
        report["corpus"] = {
            "files": len(depths),
            "deepest": [{"depth": depth, "path": path} for depth, path in depths[:5]],
            "max_depth": depths[0][0] if depths else 0,
        }

    if args.nexa is not None:
        nexa = args.nexa.resolve()
        if not nexa.is_file():
            raise SystemExit(f"nexa binary not found: {nexa}")
        with tempfile.TemporaryDirectory(prefix="nexa-depth-probe-") as tmp:
            workdir = Path(tmp)
            threshold = bisect_threshold(nexa, workdir)
            error = (
                abort_message(nexa, workdir, threshold["lowest_abort_depth"])
                if threshold["lowest_abort_depth"]
                else None
            )
            report["binary"] = {
                "path": str(nexa),
                "protocol": "binary search over `nexa check` on nested parentheses; 1 probe per step",
                **threshold,
                "abort_message_tail": error,
                "boundary": (
                    boundary_stability(nexa, workdir, threshold["lowest_abort_depth"], args.boundary_repeats)
                    if threshold["lowest_abort_depth"]
                    else None
                ),
            }

    if args.json:
        print(json.dumps(report, indent=2, sort_keys=True))
    else:
        if "corpus" in report:
            corpus = report["corpus"]
            print(f"corpus: {corpus['files']} .nx files, max bracket nesting {corpus['max_depth']}")
            for entry in corpus["deepest"]:
                print(f"  {entry['depth']:4}  {entry['path']}")
        if "binary" in report:
            binary = report["binary"]
            print(
                f"binary: {binary['path']}\n"
                f"  highest depth that passes: {binary['highest_ok_depth']}\n"
                f"  lowest depth that aborts:  {binary['lowest_abort_depth']}\n"
                f"  message: {binary['abort_message_tail']}"
            )
            if binary["boundary"]:
                boundary = binary["boundary"]
                print(
                    f"  boundary stability: {boundary['aborts']}/{boundary['repeats']} aborted "
                    f"at depth {boundary['depth']} (ASLR-dependent)"
                )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
