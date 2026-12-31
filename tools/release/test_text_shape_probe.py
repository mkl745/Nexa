#!/usr/bin/env python3
"""Tests for `tools/release/text_shape_probe.py` (Phase 12G).

The probe is the evidence behind the report's text/i18n claims, so its parsing
rules are pinned here: run order must be visual (RTL is observable only if runs
are sorted by x within a line), the provenance badge must not be counted as a
text run, escaped XML must be unescaped, and a structural-error document must be
recognised as such rather than as "one text run".
"""

from __future__ import annotations

import pathlib
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import text_shape_probe as probe  # noqa: E402

RTL_SVG = """<?xml version="1.0" encoding="UTF-8"?>
<!-- nexa.preview.svg/v1 {&quot;text_metrics&quot;:&quot;nexa-hb/1:deadbeef&quot;} -->
<svg height="844" width="390">
<text fill="#1a1a1aff" font-size="1024" x="0" y="1094">بالعالم</text>
<text fill="#1a1a1aff" font-size="1024" x="2462" y="1094">مرحبا</text>
<text fill="#1a1a1aff" font-size="1024" x="0" y="3398">עולם</text>
<g id="provenance-badge">
<rect height="28" x="4" y="4" width="272"/>
<text fill="#ffffff" font-size="14" x="8" y="20">SIMULATED PREVIEW · interpreted</text>
</g>
</svg>
"""

ERROR_SVG = """<?xml version="1.0" encoding="UTF-8"?>
<svg height="844" width="390">
<text fill="#666666" font-size="11" x="3" y="14">[structural-error] layout failed: UnsupportedCharacter(&apos;你&apos;)</text>
</svg>
"""


class ParseTest(unittest.TestCase):
    def test_runs_are_ordered_by_line_then_visual_x(self) -> None:
        runs = probe.parse_text_runs(RTL_SVG)
        self.assertEqual([run["content"] for run in runs], ["بالعالم", "مرحبا", "עולם"])

    def test_provenance_badge_is_not_a_text_run(self) -> None:
        runs = probe.parse_text_runs(RTL_SVG)
        self.assertFalse(any("SIMULATED PREVIEW" in run["content"] for run in runs))

    def test_run_positions_are_numeric(self) -> None:
        runs = probe.parse_text_runs(RTL_SVG)
        self.assertEqual(runs[0]["x"], 0.0)
        self.assertEqual(runs[1]["x"], 2462.0)
        self.assertEqual(runs[2]["y"], 3398.0)

    def test_rtl_visual_order_is_descending_x_on_the_same_line(self) -> None:
        runs = [run for run in probe.parse_text_runs(RTL_SVG) if run["y"] == 1094.0]
        self.assertGreater(runs[1]["x"], runs[0]["x"])

    def test_parse_text_runs_accepts_unescaped_input(self) -> None:
        import html

        runs = probe.parse_text_runs(html.unescape(ERROR_SVG))
        self.assertIn("你", runs[0]["content"])


class StructuralErrorTest(unittest.TestCase):
    def test_error_document_is_detected(self) -> None:
        import html

        runs = probe.parse_text_runs(html.unescape(ERROR_SVG))
        message = probe.structural_error(runs)
        self.assertIsNotNone(message)
        self.assertIn("UnsupportedCharacter", message)

    def test_clean_document_reports_no_error(self) -> None:
        self.assertIsNone(probe.structural_error(probe.parse_text_runs(RTL_SVG)))


class ProvenanceTest(unittest.TestCase):
    def test_text_metrics_id_is_extracted_from_the_escaped_comment(self) -> None:
        import html

        self.assertEqual(probe.provenance_metrics(html.unescape(RTL_SVG)), "nexa-hb/1:deadbeef")

    def test_missing_provenance_is_none(self) -> None:
        self.assertIsNone(probe.provenance_metrics("<svg></svg>"))


class FrameTest(unittest.TestCase):
    def test_first_content_line_skips_the_border(self) -> None:
        frame = "┌─\n  Hello Nexa\n└─\n"
        self.assertEqual(probe._first_content_line(frame), "Hello Nexa")

    def test_empty_frame_is_none(self) -> None:
        self.assertIsNone(probe._first_content_line(""))


if __name__ == "__main__":
    unittest.main(verbosity=2)
