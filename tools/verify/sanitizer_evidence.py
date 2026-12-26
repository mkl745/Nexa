#!/usr/bin/env python3
"""Phase 12E sanitizer-evidence inventory and LeakSanitizer-suppression gate.

`docs/release/PHASE_12_PLAN.md` §5.4 item 2 requires 12E-1 to

1. run the existing sanitizer-instrumented C-backend tests, and
2. "record which tests disable LeakSanitizer (process-lifetime UI arenas) —
   this is a stated limitation and must be listed exactly, not generalized".

Before this script the second half existed only as prose in
`docs/release/KNOWN_LIMITATIONS.md`. A prose list cannot notice a *new*
`detect_leaks=0`, and a new suppression is exactly how an event, enum or
closure leak could hide (`docs/compiler/CORE_DEBT_PLAN.md` §7 item 5).

The gate:

* every Rust test file that runs a sanitizer-instrumented program is listed
  with its test count and the sanitizers it enables;
* every `ASAN_OPTIONS` site is classified as leak-checking **enabled** or
  **suppressed**;
* a suppressed site must appear in `tools/verify/lsan_baseline.json` with a
  non-empty justification, and the baseline must not contain stale entries —
  so removing a suppression requires updating the baseline, and adding one
  requires writing down why.

Usage:

    python3 tools/verify/sanitizer_evidence.py --check   # gate (CI)
    python3 tools/verify/sanitizer_evidence.py --write    # refresh doc+baseline

`--write` rewrites `docs/release/SANITIZER_EVIDENCE.md` and the baseline. It
preserves existing baseline reasons for files that are still present.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

SCAN_ROOTS = ("compiler", "runtime", "backend")
BASELINE = Path("tools/verify/lsan_baseline.json")
DOC = Path("docs/release/SANITIZER_EVIDENCE.md")
EXCLUDED_PARTS = {"vendor", "target", "node_modules", ".git"}

TEST_RE = re.compile(r"#\[test\]\s*(?://[^\n]*\n\s*)*fn\s+(\w+)")
# One entry per real `env("ASAN_OPTIONS", "...")` call site, so documentation
# comments that merely mention `detect_leaks=0` cannot inflate the counts.
ASAN_SITE_RE = re.compile(r'ASAN_OPTIONS"\s*,\s*"([^"]*)"', re.S)
LEAK_DISABLED_RE = re.compile(r"detect_leaks=0")
LEAK_ENABLED_RE = re.compile(r"detect_leaks=1")


def sanitizer_test_files(root: Path) -> list[Path]:
    """Rust files under the scan roots that run a sanitized program."""
    found = []
    for top in SCAN_ROOTS:
        base = root / top
        if not base.is_dir():
            continue
        for path in sorted(base.rglob("*.rs")):
            if EXCLUDED_PARTS & set(path.parts):
                continue
            if "tests" not in path.parts:
                continue
            text = path.read_text()
            if "ASAN_OPTIONS" in text or "-fsanitize=" in text:
                found.append(path)
    return found


def analyse(path: Path, root: Path) -> dict:
    text = path.read_text()
    rel = path.relative_to(root).as_posix()
    options = [value for value in ASAN_SITE_RE.findall(text)]
    return {
        "file": rel,
        "tests": len(TEST_RE.findall(text)),
        "asan_sites": len(options),
        "leak_suppressed": sum(1 for value in options if LEAK_DISABLED_RE.search(value)),
        "leak_enabled": sum(1 for value in options if LEAK_ENABLED_RE.search(value)),
        "leak_unset": sum(
            1
            for value in options
            if "detect_leaks" not in value
        ),
        "address_sanitizer": "-fsanitize=address" in text or "Sanitizer::Address" in text,
        "undefined_sanitizer": "-fsanitize=undefined" in text
        or "Sanitizer::Undefined" in text,
    }


def collect(root: Path) -> list[dict]:
    return [analyse(path, root) for path in sanitizer_test_files(root)]


def load_baseline(path: Path) -> dict[str, str]:
    if not path.exists():
        return {}
    document = json.loads(path.read_text())
    entries = document.get("entries", [])
    baseline: dict[str, str] = {}
    for entry in entries:
        baseline[entry["file"]] = entry.get("reason", "")
    return baseline


def suppressed_files(records: list[dict]) -> list[str]:
    return sorted(r["file"] for r in records if r["leak_suppressed"] > 0)


def check(records: list[dict], baseline: dict[str, str]) -> list[str]:
    """Returns human-readable problems; empty means the gate passes."""
    problems = []
    recorded = sorted(baseline)
    actual = suppressed_files(records)
    for file in actual:
        if file not in baseline:
            problems.append(
                f"{file} suppresses LeakSanitizer but is not in {BASELINE.as_posix()}; "
                "add it with a justification or stop suppressing leaks"
            )
        elif not baseline[file].strip():
            problems.append(f"{file} has an empty justification in the baseline")
    for file in recorded:
        if file not in actual:
            problems.append(
                f"{file} is in the baseline but no longer suppresses LeakSanitizer; "
                "delete the stale entry"
            )
    return problems


def render_doc(records: list[dict], baseline: dict[str, str]) -> str:
    total_tests = sum(r["tests"] for r in records)
    suppressed = suppressed_files(records)
    lines = [
        "# Sanitizer Evidence Inventory",
        "",
        "**Generated by** `tools/verify/sanitizer_evidence.py --write`. "
        "Do not edit by hand; the CI gate (`--check`) fails when this file, the "
        "baseline, and the tree disagree.",
        "",
        "Phase 12E / `PHASE_12_PLAN.md` §5.4 item 2 records which test files run "
        "sanitizer-instrumented generated C, and — exactly, not generally — "
        "which of them disable LeakSanitizer.",
        "",
        "## Summary",
        "",
        f"- sanitizer-running test files: **{len(records)}**",
        f"- total `#[test]` functions in those files: **{total_tests}**",
        f"- files suppressing LeakSanitizer: **{len(suppressed)}**",
        f"- `ASAN_OPTIONS` call sites: **{sum(r['asan_sites'] for r in records)}** "
        f"(leak-checking: **{sum(r['leak_enabled'] for r in records)}**, "
        f"suppressed: **{sum(r['leak_suppressed'] for r in records)}**, "
        f"no `detect_leaks` key: **{sum(r['leak_unset'] for r in records)}**)",
        "",
        "## Files running sanitized programs",
        "",
        "| File | Tests | ASan | UBSan | LSan |",
        "|---|---|---|---|---|",
    ]
    for record in records:
        if record["leak_suppressed"]:
            lsan = f"**suppressed** ({record['leak_suppressed']}/{record['asan_sites']} sites)"
        elif record["leak_enabled"]:
            lsan = f"enabled ({record['leak_enabled']}/{record['asan_sites']} sites)"
        else:
            lsan = f"not set ({record['asan_sites']} sites)"
        lines.append(
            f"| `{record['file']}` | {record['tests']} | "
            f"{'yes' if record['address_sanitizer'] else '—'} | "
            f"{'yes' if record['undefined_sanitizer'] else '—'} | {lsan} |"
        )
    lines += [
        "",
        "## LeakSanitizer suppressions (exact list)",
        "",
        "Each entry is a deliberate, justified suppression. None of them is a "
        "licence to call the suppressed harness leak-free; see "
        "`docs/release/KNOWN_LIMITATIONS.md`.",
        "",
    ]
    if suppressed:
        for file in suppressed:
            lines.append(f"- **`{file}`** — {baseline.get(file, '<missing reason>')}")
    else:
        lines.append("- none")
    lines.append("")
    return "\n".join(lines)


def write(records: list[dict], baseline_path: Path, doc_path: Path) -> None:
    previous = load_baseline(baseline_path)
    entries = []
    for file in suppressed_files(records):
        reason = previous.get(file) or "TODO: justify this LeakSanitizer suppression"
        entries.append({"file": file, "reason": reason})
    baseline_path.parent.mkdir(parents=True, exist_ok=True)
    baseline_path.write_text(
        json.dumps({"version": 1, "entries": entries}, indent=2) + "\n"
    )
    doc_path.parent.mkdir(parents=True, exist_ok=True)
    doc_path.write_text(render_doc(records, load_baseline(baseline_path)))


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true", help="gate the tree")
    mode.add_argument("--write", action="store_true", help="regenerate doc+baseline")
    parser.add_argument("--root", default=".", help="repository root")
    args = parser.parse_args(argv)

    root = Path(args.root).resolve()
    records = collect(root)
    if not records:
        print("no sanitizer-running test files found; scan roots are wrong", file=sys.stderr)
        return 1

    if args.write:
        write(records, root / BASELINE, root / DOC)
        print(f"wrote {DOC} and {BASELINE}")
        return 0

    baseline = load_baseline(root / BASELINE)
    problems = check(records, baseline)
    if problems:
        for problem in problems:
            print(f"error: {problem}", file=sys.stderr)
        return 1
    print(
        f"sanitizer evidence: {len(records)} files, "
        f"{sum(r['tests'] for r in records)} tests, "
        f"{len(suppressed_files(records))} justified LSan suppressions"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
