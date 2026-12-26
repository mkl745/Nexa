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
