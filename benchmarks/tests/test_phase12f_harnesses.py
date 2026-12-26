#!/usr/bin/env python3
"""Tests for the Phase 12F harnesses (Contract §12 header completeness).

A benchmark whose header silently loses a field is not reproducible, and a
summary function that returns the wrong median is worse than no number at all.
These tests pin both, without needing a built compiler.
"""

from __future__ import annotations

import importlib.util
import sys
import unittest
from pathlib import Path

BENCHMARKS = Path(__file__).resolve().parent.parent

REQUIRED_HEADER_FIELDS = {
    # Contract §12 / plan §5.5 item 1: hardware/OS, toolchain, build profile,
    # workload, method, tool, protocol, limitations (+ provenance).
    "schema_version",
    "git_sha",
    "toolchain",
    "cc",
    "cargo_profile",
    "backend",
    "target",
    "os",
    "arch",
    "cpu_model",
    "cpu_count",
    "hardware_profile",
    "workload",
    "method",
    "tool",
    "protocol",
    "limitations",
}


def load(module_name: str):
    path = BENCHMARKS / f"{module_name}.py"
    spec = importlib.util.spec_from_file_location(f"bench_{module_name}", path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


class HeaderTests(unittest.TestCase):
    def test_interop_header_has_every_contract_field(self) -> None:
        module = load("run_phase12f_interop")
        document = module.header(Path("target/release/nexa"), 2_000_000, 5, 30)
        missing = REQUIRED_HEADER_FIELDS - document.keys()
        self.assertFalse(missing, f"missing header fields: {sorted(missing)}")
        self.assertEqual(document["protocol"]["warmups"], 5)
        self.assertEqual(document["protocol"]["runs"], 30)
        self.assertIn("SB-2C4G", document["hardware_profile"])
        self.assertTrue(document["limitations"])

    def test_cli_extras_header_has_every_contract_field(self) -> None:
        module = load("run_phase12f_cli_extras")
        document = module.header(Path("target/release/nexa"), 5, 30)
        missing = REQUIRED_HEADER_FIELDS - document.keys()
        self.assertFalse(missing, f"missing header fields: {sorted(missing)}")
        self.assertIn("SB-2C4G", document["hardware_profile"])
        self.assertTrue(document["limitations"])

    def test_phase06_header_has_every_contract_field(self) -> None:
        module = load("run_phase06_benchmarks")
        document = module.header("target/release/nexa", 5, 30)
        missing = REQUIRED_HEADER_FIELDS - document.keys()
        self.assertFalse(missing, f"missing header fields: {sorted(missing)}")

    def test_headers_never_claim_a_profile_the_sandbox_is_not(self) -> None:
        for name, args in (
            ("run_phase12f_interop", (Path("x"), 1000, 5, 30)),
            ("run_phase12f_cli_extras", (Path("x"), 5, 30)),
            ("run_phase06_benchmarks", ("x", 5, 30)),
        ):
            document = load(name).header(*args)
            self.assertNotIn("HW-DEV-STD", document["hardware_profile"].replace(
                "not HW-DEV-STD", ""
            ), f"{name} must not present the sandbox as HW-DEV-STD")
            self.assertNotIn("HW-MOB-LOW", document["hardware_profile"])


class ComparatorTests(unittest.TestCase):
    """The tolerance is only documentation unless the checker enforces it."""

    def setUp(self) -> None:
        self.module = load("compare_phase12f_runs")
        self.limits = {"macro": 10.0, "micro": 30.0, "rss": 5.0, "http": 30.0}

    def check(self, before: dict, after: dict, strict: bool = False):
        return self.module.compare(before, after, self.limits, strict)

    def test_small_drift_passes_in_every_band(self) -> None:
        before = {
            "results": {
                "big": {"median_ms": 1000.0, "peak_rss_median_bytes": 50_000_000.0},
                "small": {"median_ms": 2.0},
            }
        }
        after = {
            "results": {
                "big": {"median_ms": 1020.0, "peak_rss_median_bytes": 50_500_000.0},
                "small": {"median_ms": 2.4},
            }
        }
        rows, failures = self.check(before, after)
        self.assertEqual(failures, [])
        bands = {row["metric"]: row["band"] for row in rows}
        self.assertEqual(bands["results/big"], "macro")
        self.assertEqual(bands["results/small"], "micro")

    def test_macro_breach_at_eleven_percent(self) -> None:
        before = {"m": {"median_ms": 1000.0}}
        after = {"m": {"median_ms": 1110.0}}
        _, failures = self.check(before, after)
        self.assertEqual(len(failures), 1)
        self.assertIn("macro band", failures[0])

    def test_micro_band_tolerates_drift_that_macro_would_reject(self) -> None:
        before = {"m": {"median_ms": 3.8}}
        after = {"m": {"median_ms": 2.79}}  # -26.4 %: observed for emit_c_only
        _, failures = self.check(before, after)
        self.assertEqual(failures, [])
        _, strict_failures = self.check(before, after, strict=True)
        self.assertEqual(len(strict_failures), 1)

    def test_rss_band_is_tighter_than_the_ci_gate(self) -> None:
        before = {"m": {"median_ms": 1.0, "peak_rss_median_bytes": 1000.0}}
        after = {"m": {"median_ms": 1.0, "peak_rss_median_bytes": 1100.0}}  # +10 %
        _, failures = self.check(before, after)
        self.assertEqual(len(failures), 1)
        self.assertIn("rss band", failures[0])

    def test_metric_measured_in_only_one_run_is_a_failure(self) -> None:
        before = {"a": {"median_ms": 5.0}, "b": {"median_ms": 6.0}}
        after = {"a": {"median_ms": 5.0}}
        _, failures = self.check(before, after)
        self.assertTrue(any("measured only in the baseline run" in failure for failure in failures))

    def test_unit_suffixed_medians_are_converted(self) -> None:
        before = {"startup": {"metrics": {"rss": {"median": 11_940.0, "unit": "KiB"},
                                          "wall": {"median": 7_158_287.5, "unit": "ns"}}}}
        after = {"startup": {"metrics": {"rss": {"median": 11_950.0, "unit": "KiB"},
                                         "wall": {"median": 7_000_000.0, "unit": "ns"}}}}
        rows, failures = self.check(before, after)
        self.assertEqual(failures, [])
        kinds = {row["metric"]: row["kind"] for row in rows}
        self.assertEqual(kinds["startup/metrics/rss"], "rss")
        self.assertEqual(kinds["startup/metrics/wall"], "wall")
        wall = next(row for row in rows if row["metric"] == "startup/metrics/wall")
        self.assertAlmostEqual(wall["baseline"], 7.1582875)

    def test_http_rates_use_the_same_median_rule_as_the_report(self) -> None:
        import tempfile

        text = "\n".join(
            [
                "http keep-alive: rps=57535 p50_us=52 p95_us=136 p99_us=210 errors=0",
                "http keep-alive: rps=59157 p50_us=50 p95_us=131 p99_us=204 errors=0",
                "http new-connection: rps=23049 p50_us=290 p95_us=582 p99_us=897 errors=0",
            ]
        )
        with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False) as handle:
            handle.write(text)
            path = Path(handle.name)
        try:
            rates = self.module.http_rates(path)
        finally:
            path.unlink()
        self.assertAlmostEqual(rates["keep-alive"], 58346.0)
        self.assertAlmostEqual(rates["new-connection"], 23049.0)

    def test_cli_exit_code_reflects_a_violation(self) -> None:
        import json as json_module
        import tempfile

        before = {"m": {"median_ms": 1000.0}}
        after = {"m": {"median_ms": 1200.0}}
        with tempfile.TemporaryDirectory() as tmp:
            left = Path(tmp) / "a.json"
            right = Path(tmp) / "b.json"
            left.write_text(json_module.dumps(before))
            right.write_text(json_module.dumps(after))
            code = self.module.main(["--baseline", str(left), "--candidate", str(right), "--quiet"])
        self.assertEqual(code, 1)


class SummaryTests(unittest.TestCase):
    def test_summarise_reports_ordered_statistics(self) -> None:
        module = load("run_phase12f_cli_extras")
        samples = [float(value) for value in range(1, 31)]
        summary = module.summarise(samples, 30)
        self.assertEqual(summary["median_ms"], 15.5)
        self.assertEqual(summary["min_ms"], 1.0)
        self.assertEqual(summary["max_ms"], 30.0)
        self.assertEqual(summary["runs"], 30.0)
        self.assertGreaterEqual(summary["p95_ms"], summary["median_ms"])
        self.assertEqual(len(summary["raw_ms"]), 30)

    def test_phase06_percentile_is_nearest_rank(self) -> None:
        module = load("run_phase06_benchmarks")
        values = [float(value) for value in range(1, 11)]
        self.assertEqual(module.percentile(values, 0.0), 1.0)
        # round((10 - 1) * 0.5) == round(4.5) == 4 under Python's
        # round-half-to-even, so the median of an even-length sample picks the
        # lower middle element. Recorded here so a future "fix" is a decision,
        # not an accident: changing it changes every reported p50.
        self.assertEqual(module.percentile(values, 0.5), 5.0)
        self.assertEqual(module.percentile(values, 1.0), 10.0)


class CorpusTests(unittest.TestCase):
    def test_synthetic_corpus_has_the_requested_line_count(self) -> None:
        module = load("run_phase12f_cli_extras")
        for lines in (10, 1_000, 5_000):
            corpus = module.synthetic_corpus(lines)
            self.assertEqual(len(corpus.splitlines()), lines)

    def test_synthetic_corpus_functions_are_distinct(self) -> None:
        module = load("run_phase12f_cli_extras")
        corpus = module.synthetic_corpus(50)
        names = [line.split("(")[0] for line in corpus.splitlines()]
        self.assertEqual(len(names), len(set(names)))


if __name__ == "__main__":
    unittest.main(verbosity=2)
