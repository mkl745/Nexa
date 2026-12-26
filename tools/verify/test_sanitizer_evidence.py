#!/usr/bin/env python3
"""Self-test for tools/verify/sanitizer_evidence.py (Phase 12E).

The gate exists so a future `detect_leaks=0` cannot hide a leak silently. It is
worth testing: a detector that quietly stops detecting is worse than none.
"""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import sanitizer_evidence as evidence  # noqa: E402


def make_tree(root: Path, files: dict[str, str]) -> None:
    for relative, text in files.items():
        path = root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)


class AnalyseTests(unittest.TestCase):
    def test_counts_tests_and_classifies_sites(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            make_tree(
                root,
                {
                    "compiler/demo/tests/a.rs": (
                        '#[test]\nfn one() {}\n#[test]\nfn two() {}\n'
                        '.env("ASAN_OPTIONS", "detect_leaks=1:halt_on_error=1")\n'
                        '// a comment that mentions detect_leaks=0 must not count\n'
                    )
                },
            )
            records = evidence.collect(root)
            self.assertEqual(len(records), 1)
            record = records[0]
            self.assertEqual(record["tests"], 2)
            self.assertEqual(record["asan_sites"], 1)
            self.assertEqual(record["leak_enabled"], 1)
            self.assertEqual(record["leak_suppressed"], 0)

    def test_detects_suppression_in_env_call(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            make_tree(
                root,
                {
                    "runtime/demo/tests/b.rs": (
                        '#[test]\nfn one() {\n'
                        '    run.env(\n        "ASAN_OPTIONS",\n        '
                        '"detect_leaks=0:halt_on_error=1:detect_stack_use_after_return=1",\n    );\n}\n'
                    )
                },
            )
            records = evidence.collect(root)
            self.assertEqual(records[0]["leak_suppressed"], 1)
            self.assertEqual(evidence.suppressed_files(records), ["runtime/demo/tests/b.rs"])

    def test_files_without_sanitizers_are_ignored(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            make_tree(
                root,
                {
                    "compiler/demo/tests/plain.rs": "#[test]\nfn one() {}\n",
                    "compiler/demo/src/lib.rs": '.env("ASAN_OPTIONS", "detect_leaks=0")\n',
                },
            )
            self.assertEqual(evidence.collect(root), [])


class CheckTests(unittest.TestCase):
    def record(self, file: str, suppressed: int, enabled: int = 0) -> dict:
        return {
            "file": file,
            "tests": 1,
            "asan_sites": suppressed + enabled,
            "leak_suppressed": suppressed,
            "leak_enabled": enabled,
            "leak_unset": 0,
            "address_sanitizer": True,
            "undefined_sanitizer": True,
        }

    def test_passes_when_every_suppression_is_justified(self) -> None:
        records = [self.record("a.rs", 1), self.record("b.rs", 0, 1)]
        problems = evidence.check(records, {"a.rs": "documented reason"})
        self.assertEqual(problems, [])

    def test_new_unjustified_suppression_fails(self) -> None:
        records = [self.record("a.rs", 1), self.record("c.rs", 2)]
        problems = evidence.check(records, {"a.rs": "documented reason"})
        self.assertEqual(len(problems), 1)
        self.assertIn("c.rs", problems[0])

    def test_empty_reason_fails(self) -> None:
        records = [self.record("a.rs", 1)]
        problems = evidence.check(records, {"a.rs": "   "})
        self.assertEqual(len(problems), 1)
        self.assertIn("empty justification", problems[0])

    def test_stale_entry_fails(self) -> None:
        records = [self.record("a.rs", 0, 1)]
        problems = evidence.check(records, {"gone.rs": "was suppressed once"})
        self.assertEqual(len(problems), 1)
        self.assertIn("stale", problems[0])


class RenderTests(unittest.TestCase):
    def test_doc_lists_every_suppression_with_its_reason(self) -> None:
        records = [
            {
                "file": "a.rs",
                "tests": 2,
                "asan_sites": 1,
                "leak_suppressed": 0,
                "leak_enabled": 1,
                "leak_unset": 0,
                "address_sanitizer": True,
                "undefined_sanitizer": False,
            },
            {
                "file": "b.rs",
                "tests": 3,
                "asan_sites": 2,
                "leak_suppressed": 2,
                "leak_enabled": 0,
                "leak_unset": 0,
                "address_sanitizer": True,
                "undefined_sanitizer": True,
            },
        ]
        rendered = evidence.render_doc(records, {"b.rs": "arena retention"})
        self.assertIn("| `b.rs` | 3 |", rendered)
        self.assertIn("**suppressed** (2/2 sites)", rendered)
        self.assertIn("arena retention", rendered)

    def test_write_round_trips_and_preserves_reasons(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            make_tree(
                root,
                {
                    "compiler/demo/tests/a.rs": (
                        '#[test]\nfn one() {}\n'
                        '.env("ASAN_OPTIONS", "detect_leaks=0:halt_on_error=1")\n'
                    )
                },
            )
            baseline_path = root / evidence.BASELINE
            doc_path = root / evidence.DOC
            evidence.write(evidence.collect(root), baseline_path, doc_path)
            document = json.loads(baseline_path.read_text())
            self.assertEqual(
                document["entries"][0]["file"], "compiler/demo/tests/a.rs"
            )
            # Simulate a reviewer editing the reason, then regenerating.
            document["entries"][0]["reason"] = "reviewed reason"
            baseline_path.write_text(json.dumps(document))
            evidence.write(evidence.collect(root), baseline_path, doc_path)
            self.assertIn("reviewed reason", doc_path.read_text())
            self.assertEqual(
                evidence.check(evidence.collect(root), evidence.load_baseline(baseline_path)),
                [],
            )


if __name__ == "__main__":
    unittest.main(verbosity=2)
