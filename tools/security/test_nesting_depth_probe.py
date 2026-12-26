#!/usr/bin/env python3
"""Unit tests for `tools/security/nesting_depth_probe.py` (Phase 12F, PD-14).

Run with ``python3 tools/security/test_nesting_depth_probe.py`` (stdlib only).

The probe decides whether PD-14's escalation trigger fired, so the parts that
must not lie are the depth accounting and the corpus scan: an off-by-one in
`bracket_depth` would make normal code look deeper (or the threshold look
safer) than it is.
"""

from __future__ import annotations

import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import nesting_depth_probe as probe  # noqa: E402


class NestedSourceTest(unittest.TestCase):
    def test_generated_source_has_the_requested_depth(self) -> None:
        # The parens sit inside one function body brace, so the file's total
        # bracket nesting is depth + 1; that total is what the probe bisects.
        for depth in (0, 1, 7, 600):
            self.assertEqual(probe.bracket_depth(probe.nested_source(depth)), depth + 1)

    def test_negative_depth_is_rejected(self) -> None:
        with self.assertRaises(ValueError):
            probe.nested_source(-1)

    def test_generated_source_is_a_single_valid_function(self) -> None:
        source = probe.nested_source(3)
        self.assertTrue(source.startswith("fn f() -> I32 {"))
        self.assertEqual(source.count("fn "), 1)


class BracketDepthTest(unittest.TestCase):
    def test_flat_code_has_depth_one_or_zero(self) -> None:
        self.assertEqual(probe.bracket_depth("let x = 1;"), 0)
        self.assertEqual(probe.bracket_depth("fn f() { }"), 1)

    def test_sequential_blocks_do_not_accumulate(self) -> None:
        self.assertEqual(probe.bracket_depth("{ } { } { }"), 1)

    def test_unbalanced_closers_never_go_negative(self) -> None:
        self.assertEqual(probe.bracket_depth(")))"), 0)

    def test_mixed_bracket_kinds_count_together(self) -> None:
        self.assertEqual(probe.bracket_depth("([{a}])"), 3)


class CorpusTest(unittest.TestCase):
    def test_corpus_scan_is_sorted_and_skips_build_dirs(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            (root / "shallow.nx").write_text("fn a() { }\n")
            (root / "deep.nx").write_text("fn b() { if (x) { if (y) { } } }\n")
            skipped = root / "target"
            skipped.mkdir()
            (skipped / "huge.nx").write_text("(" * 50 + ")" * 50)
            depths = probe.corpus_depths(root)
        self.assertEqual(len(depths), 2)
        self.assertEqual(depths[0][1], "deep.nx")
        self.assertEqual(depths[0][0], 3)
        self.assertTrue(all(entry[0] <= depths[0][0] for entry in depths))

    def test_missing_files_do_not_crash_the_scan(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            self.assertEqual(probe.corpus_depths(pathlib.Path(tmp)), [])


if __name__ == "__main__":
    unittest.main(verbosity=2)
