#!/usr/bin/env python3
"""Regression tests for `.github/scripts/check_workflow_pinning.py` (Phase 12C).

The hygiene gate is only meaningful if it actually fails on the conditions it
claims to detect, so each case below pins one behaviour: mutable refs, missing
`permissions:`, `pull_request_target`, comment immunity, local actions,
container digest pinning, and the per-job permissions fallback.

Run directly (`python3 .github/scripts/test_check_workflow_pinning.py`) or via
`python3 -m unittest discover -s .github/scripts -p 'test_*.py'`.
"""

from __future__ import annotations

import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import check_workflow_pinning as gate  # noqa: E402

SHA = "11d5960a326750d5838078e36cf38b85af677262"

PINNED_OK = f"""name: Example
on:
  push:
permissions:
  contents: read
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@{SHA} # v4
      - uses: ./.github/actions/local
      - name: prose
        run: |
          echo "uses: actions/checkout@v4 in a shell string"
"""


class WorkflowPinningTests(unittest.TestCase):
    def scan(self, text: str):
        with tempfile.TemporaryDirectory() as tmp:
            path = pathlib.Path(tmp) / "wf.yml"
            path.write_text(text, encoding="utf-8")
            return gate.scan_file(path)

    def test_pinned_workflow_passes(self) -> None:
        report = self.scan(PINNED_OK)
        self.assertEqual(report.violations, [])
        self.assertEqual(report.pinned, 1)
        self.assertEqual(report.local, 1)

    def test_mutable_tag_is_a_violation(self) -> None:
        report = self.scan(
            PINNED_OK.replace(
                f"actions/checkout@{SHA} # v4", "actions/checkout@v4"
            )
        )
        self.assertEqual(len(report.violations), 1)
        self.assertIn("not SHA-pinned", report.violations[0])
        self.assertIn("mutable ref `v4`", report.violations[0])

    def test_master_ref_is_a_violation(self) -> None:
        report = self.scan(
            PINNED_OK.replace(
                f"actions/checkout@{SHA} # v4", "dtolnay/rust-toolchain@master"
            )
        )
        self.assertTrue(any("mutable ref `master`" in v for v in report.violations))

    def test_missing_permissions_is_a_violation(self) -> None:
        report = self.scan(PINNED_OK.replace("permissions:\n  contents: read\n", ""))
        self.assertTrue(
            any("no top-level `permissions:`" in v for v in report.violations),
            report.violations,
        )

    def test_per_job_permissions_fallback_is_accepted(self) -> None:
        text = PINNED_OK.replace("permissions:\n  contents: read\n", "").replace(
            "    runs-on: ubuntu-latest",
            "    runs-on: ubuntu-latest\n    permissions:\n      contents: read",
        )
        report = self.scan(text)
        self.assertEqual(report.violations, [])
        self.assertTrue(any("every job declares its own" in n for n in report.notes))

    def test_pull_request_target_is_a_violation(self) -> None:
        report = self.scan(PINNED_OK.replace("  push:", "  pull_request_target:"))
        self.assertTrue(
            any("pull_request_target" in v for v in report.violations),
            report.violations,
        )

    def test_comment_lines_are_immune(self) -> None:
        text = PINNED_OK + (
            "      # legacy note: uses: actions/checkout@v4 was the old form\n"
        )
        report = self.scan(text)
        self.assertEqual(report.violations, [])
        self.assertEqual(report.pinned, 1)

    def test_container_action_requires_digest(self) -> None:
        tag_only = "sha256:" + "0" * 64
        report = self.scan(
            PINNED_OK.replace(
                "      - uses: ./.github/actions/local",
                "      - uses: docker://alpine:3.20",
            )
        )
        self.assertTrue(any("not digest-pinned" in v for v in report.violations))

        report = self.scan(
            PINNED_OK.replace(
                "      - uses: ./.github/actions/local",
                f"      - uses: docker://alpine@{tag_only}",
            )
        )
        self.assertEqual(report.violations, [])
        self.assertEqual(report.pinned, 2)

    def test_repository_workflows_conform(self) -> None:
        root = pathlib.Path(__file__).resolve().parents[2] / ".github" / "workflows"
        files = sorted(root.glob("*.yml"))
        self.assertTrue(files, f"no workflows under {root}")
        for f in files:
            report = gate.scan_file(f)
            self.assertEqual(report.violations, [], f"{f.name}: {report.violations}")


if __name__ == "__main__":
    unittest.main(verbosity=2)
