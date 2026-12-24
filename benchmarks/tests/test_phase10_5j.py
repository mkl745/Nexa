"""Unit tests for the Phase 10.5j measurement runner (stdlib only)."""

from __future__ import annotations

import json
import os
import platform
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_phase10_5j as bench


class SummaryTests(unittest.TestCase):
    def test_nearest_rank_and_iqr_are_deterministic(self) -> None:
        values = [float(value) for value in range(1, 31)]
        self.assertEqual(bench.nearest_rank(values, 0.95), 29.0)
        self.assertEqual(bench.nearest_rank(values, 0.99), 30.0)
        self.assertEqual(
            bench.summarize(values),
            {
                "count": 30,
                "min": 1.0,
                "median": 15.5,
                "p95_nearest_rank": 29.0,
                "p99_nearest_rank": 30.0,
                "iqr_nearest_rank": 15.0,
                "max": 30.0,
            },
        )

    def test_summary_rejects_empty_samples_and_bad_percentiles(self) -> None:
        with self.assertRaises(ValueError):
            bench.summarize([])
        with self.assertRaises(ValueError):
            bench.nearest_rank([1.0], 0.0)
        with self.assertRaises(ValueError):
            bench.nearest_rank([1.0], 1.01)


@unittest.skipUnless(platform.system() == "Linux" and hasattr(os, "wait4"), "Linux wait4 only")
class ChildMeasurementTests(unittest.TestCase):
    def test_wait4_runner_captures_json_wall_time_and_peak_rss(self) -> None:
        result = bench.run_child_wait4(
            Path(sys.executable),
            ["-c", "import json; print(json.dumps({'schema': 'nexa.phase10_5j.ui-bench/v1'}))"],
        )
        self.assertGreater(result["process_wall_ns"], 0)
        self.assertGreater(result["peak_rss_kib"], 0)
        self.assertEqual(result["document"]["schema"], "nexa.phase10_5j.ui-bench/v1")

    def test_wait4_runner_rejects_unexpected_schema(self) -> None:
        with self.assertRaisesRegex(RuntimeError, "unexpected benchmark schema"):
            bench.run_child_wait4(
                Path(sys.executable), ["-c", "import json; print(json.dumps({'schema':'bad'}))"]
            )


if __name__ == "__main__":
    unittest.main()
