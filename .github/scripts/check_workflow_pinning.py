#!/usr/bin/env python3
"""Workflow supply-chain hygiene gate (Phase 12C, plan §5.2 item 3).

Enforces three reviewable properties over `.github/workflows/*.yml|*.yaml`:

1. **No mutable action refs.** Every external `uses:` reference must pin a
   full 40-character commit SHA (`owner/repo@<sha>`). Major-version tags
   (`@v4`), branches and `@master` are mutable: the referenced code can
   change without any change in this repository, so a pass/fail result
   would not be reproducible from the commit under review. Local actions
   (`./path`) are exempt (they are this repository). Container actions
   must pin a digest (`docker://image@sha256:...`).
2. **Least privilege declared.** Every workflow must declare a top-level
   `permissions:` block, or declare `permissions:` in every job.
3. **No `pull_request_target`.** That trigger runs in the base
   repository's context with a write-capable token; this project has no
   reviewed use for it.

The script is line-based on purpose (no PyYAML dependency in the offline
sandbox or on the runner) and matches only lines whose first non-space
token is `uses:`/`- uses:`, so prose in comments cannot produce false
positives.

Exit code 0 = all workflows conform. Exit code 1 = at least one violation,
printed with `::error` annotations so the failure surfaces in the checks
API (repo F-02 pattern: log storage is not readable by all clients).

Usage: `python3 .github/scripts/check_workflow_pinning.py [--dir .github/workflows]`
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys

SHA_RE = re.compile(r"^[0-9a-f]{40}$")
DOCKER_DIGEST_RE = re.compile(r"@sha256:[0-9a-f]{64}$")
USES_RE = re.compile(r"^-?\s*uses:\s*(?P<target>[^\s#]+)(?:\s+#.*)?$")
JOB_KEY_RE = re.compile(r"^ {2}(?P<name>[A-Za-z0-9_.-]+):\s*$")
JOB_PERMISSIONS_RE = re.compile(r"^ {4}permissions:")


class Report:
    def __init__(self, path: pathlib.Path) -> None:
        self.path = path
        self.violations: list[str] = []
        self.notes: list[str] = []
        self.pinned = 0
        self.local = 0

    def violate(self, lineno: int | None, message: str) -> None:
        where = self.path.name if lineno is None else f"{self.path.name}:{lineno}"
        self.violations.append(f"{where}: {message}")


def scan_file(path: pathlib.Path) -> Report:
    report = Report(path)
    text = path.read_text(encoding="utf-8")
    lines = text.splitlines()

    has_top_level_permissions = any(
        line.startswith("permissions:") for line in lines
    )

    for lineno, raw in enumerate(lines, start=1):
        stripped = raw.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if "pull_request_target" in stripped:
            report.violate(lineno, "`pull_request_target` trigger is not allowed")

        m = USES_RE.match(stripped)
        if not m:
            continue
        target = m.group("target").rstrip("\"'")
        if target.startswith("./"):
            report.local += 1
            continue
        if target.startswith("docker://"):
            if DOCKER_DIGEST_RE.search(target):
                report.pinned += 1
            else:
                report.violate(
                    lineno,
                    f"container action `{target}` is not digest-pinned "
                    f"(needs @sha256:<64 hex>)",
                )
            continue
        if "@" not in target:
            report.violate(lineno, f"`{target}` has no ref at all (mutable)")
            continue
        _action, ref = target.rsplit("@", 1)
        if SHA_RE.match(ref):
            report.pinned += 1
        else:
            report.violate(
                lineno, f"`{target}` is not SHA-pinned (mutable ref `{ref}`)"
            )

    if not has_top_level_permissions:
        # Fallback: accept the stricter per-job form, but require it everywhere.
        job_blocks: list[list[str]] = []
        in_jobs = False
        for raw in lines:
            if raw.startswith("jobs:"):
                in_jobs = True
                continue
            if not in_jobs:
                continue
            if JOB_KEY_RE.match(raw):
                job_blocks.append([raw])
            elif job_blocks:
                job_blocks[-1].append(raw)
        without = [
            block[0].strip().rstrip(":")
            for block in job_blocks
            if not any(JOB_PERMISSIONS_RE.match(line) for line in block)
        ]
        if not job_blocks:
            report.violate(None, "no `permissions:` block and no jobs parsed")
        elif without:
            report.violate(
                None,
                "no top-level `permissions:` block and these jobs declare none: "
                + ", ".join(without),
            )
        else:
            report.notes.append(
                f"no top-level `permissions:`; every job declares its own "
                f"({len(job_blocks)} job(s))"
            )
    return report


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="Workflow supply-chain hygiene gate")
    ap.add_argument(
        "--dir",
        default=".github/workflows",
        help="directory holding workflow files (default: .github/workflows)",
    )
    args = ap.parse_args(argv)

    root = pathlib.Path(args.dir)
    if not root.is_dir():
        print(f"::error title=workflow-hygiene::missing workflow directory {root}")
        return 1
    files = sorted(list(root.glob("*.yml")) + list(root.glob("*.yaml")))
    if not files:
        print(f"::error title=workflow-hygiene::no workflow files under {root}")
        return 1

    violations: list[str] = []
    total_pinned = 0
    total_local = 0
    print(f"workflow supply-chain hygiene: {len(files)} file(s) under {root}")
    for f in files:
        report = scan_file(f)
        total_pinned += report.pinned
        total_local += report.local
        status = "FAIL" if report.violations else "ok"
        print(
            f"  [{status}] {f.name}: SHA-pinned actions={report.pinned}, "
            f"local actions={report.local}"
        )
        for note in report.notes:
            print(f"    note: {note}")
        violations.extend(report.violations)

    for v in violations:
        print(f"::error title=workflow-hygiene::{v}")

    if violations:
        print(f"FAIL: {len(violations)} violation(s)")
        return 1
    print(
        f"PASS: 0 violations; {total_pinned} SHA-pinned action reference(s), "
        f"{total_local} local action reference(s)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
