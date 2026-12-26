#!/usr/bin/env python3
"""Tests for `tools/release/platform_matrix.py` (Phase 12G).

The matrix is a claim-bearing artifact: it says which targets are verified and
which adapters exist. These tests pin the rules that keep it honest — a row
cannot be promoted without CI evidence, a stale snapshot cannot pass, and an
evidence row for something the compiler does not report is a violation rather
than a harmless extra.
"""

from __future__ import annotations

import pathlib
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import platform_matrix as pm  # noqa: E402

# Verbatim `nexa targets` output captured at 12G (7 rows, free-text ABI column).
TARGETS_TEXT = """TARGET                       TIER           ABI
x86_64-unknown-linux-gnu     verified       System V AMD64
aarch64-unknown-linux-gnu    experimental   AAPCS64
x86_64-pc-windows-gnu        planned        Win64
x86_64-pc-windows-msvc       planned        Win64
x86_64-apple-darwin          planned        System V AMD64 (Darwin)
aarch64-apple-darwin         planned        Apple ARM64 (AAPCS64)
aarch64-linux-android        planned        AAPCS64 (Android Bionic)
"""

# Verbatim `nexa adapter list adapters --verify` output captured at 12G. The
# version column overflows its 18-char field for some manifests, and the
# `--verify` trailer is not a row — both are pinned here on purpose.
ADAPTERS_TEXT = """android-jni                  direct     >=21 (API level), NDK r25+ 1 api(s)  designed
c-abi                        binding-generator C11, SysV x86_64 (verified) 4 api(s)  verified
flutter                      runtime-bridge >=3.10, <4.0       1 api(s)  designed
kotlin-jvm                   source-transformer >=1.9, <2.1        1 api(s)  designed
python-embedded              runtime-bridge >=3.8, <3.14       1 api(s)  experimental
react-native                 binding-generator >=0.72, <0.78      1 api(s)  designed
wasm-plugin-host             wasm-component >=0.3.0 (preview 3) 1 api(s)  designed
ok   android-jni (direct) designed — 0 test(s)
ok   c-abi (binding-generator) verified — 1 test(s)
ok   flutter (runtime-bridge) designed — 0 test(s)
ok   kotlin-jvm (source-transformer) designed — 0 test(s)
ok   python-embedded (runtime-bridge) experimental — 0 test(s)
ok   react-native (binding-generator) designed — 0 test(s)
ok   wasm-plugin-host (wasm-component) designed — 0 test(s)
7 manifest(s) loaded
"""


def evidence_row(row_id: str, kind: str, status: str, **overrides) -> dict:
    row = {
        "id": row_id,
        "kind": kind,
        "status": status,
        "support_level": status,
        "limitation": "documented boundary",
        "evidence": [{"workflow": "Nexa CI", "run_id": 1, "observed_status": "success"}],
    }
    row.update(overrides)
    return row


def full_evidence() -> dict:
    """One row per snapshot entry, with the status the snapshot itself reports."""
    rows = [
        evidence_row(triple, "target", info["tier"])
        for triple, info in pm.parse_targets(TARGETS_TEXT).items()
    ] + [
        evidence_row(adapter_id, "adapter", info["verification"])
        for adapter_id, info in pm.parse_adapters(ADAPTERS_TEXT).items()
    ]
    return {"rows": rows}


class ParseTest(unittest.TestCase):
    def test_targets_are_parsed_with_tier_and_abi(self) -> None:
        targets = pm.parse_targets(TARGETS_TEXT)
        self.assertEqual(len(targets), 7)
        self.assertEqual(targets["x86_64-unknown-linux-gnu"]["tier"], "verified")
        self.assertEqual(targets["aarch64-unknown-linux-gnu"]["tier"], "experimental")
        self.assertEqual(targets["aarch64-linux-android"]["tier"], "planned")

    def test_free_text_abi_column_is_kept_whole(self) -> None:
        targets = pm.parse_targets(TARGETS_TEXT)
        self.assertEqual(targets["x86_64-unknown-linux-gnu"]["abi"], "System V AMD64")
        self.assertEqual(targets["aarch64-linux-android"]["abi"], "AAPCS64 (Android Bionic)")

    def test_header_and_blank_lines_are_ignored(self) -> None:
        self.assertNotIn("TARGET", pm.parse_targets(TARGETS_TEXT))

    def test_adapters_are_parsed_with_verification(self) -> None:
        adapters = pm.parse_adapters(ADAPTERS_TEXT)
        self.assertEqual(len(adapters), 7)
        self.assertEqual(adapters["c-abi"]["verification"], "verified")
        self.assertEqual(adapters["c-abi"]["apis"], 4)
        self.assertEqual(adapters["c-abi"]["strategy"], "binding-generator")
        self.assertEqual(adapters["python-embedded"]["verification"], "experimental")
        self.assertEqual(adapters["flutter"]["verification"], "designed")

    def test_version_column_that_overflows_its_field_is_kept(self) -> None:
        adapters = pm.parse_adapters(ADAPTERS_TEXT)
        self.assertEqual(adapters["android-jni"]["version"], ">=21 (API level), NDK r25+")
        self.assertEqual(adapters["wasm-plugin-host"]["version"], ">=0.3.0 (preview 3)")

    def test_verify_trailer_lines_are_not_rows(self) -> None:
        adapters = pm.parse_adapters(ADAPTERS_TEXT)
        self.assertNotIn("ok", adapters)
        self.assertEqual(len(adapters), ADAPTERS_TEXT.count(" api(s)"))

    def test_loaded_line_is_not_an_adapter(self) -> None:
        self.assertNotIn("manifest(s)", pm.parse_adapters(ADAPTERS_TEXT))


class CheckTest(unittest.TestCase):
    def check(self, evidence: dict | None = None) -> list[str]:
        return pm.check(
            pm.parse_targets(TARGETS_TEXT),
            pm.parse_adapters(ADAPTERS_TEXT),
            evidence or full_evidence(),
        )

    def test_complete_evidence_passes(self) -> None:
        self.assertEqual(self.check(), [])

    def test_missing_target_row_is_a_violation(self) -> None:
        data = full_evidence()
        data["rows"] = [row for row in data["rows"] if row["id"] != "x86_64-apple-darwin"]
        problems = self.check(data)
        self.assertTrue(any("x86_64-apple-darwin" in problem and "no evidence row" in problem for problem in problems))

    def test_missing_adapter_row_is_a_violation(self) -> None:
        data = full_evidence()
        data["rows"] = [row for row in data["rows"] if row["id"] != "kotlin-jvm"]
        problems = self.check(data)
        self.assertTrue(any("kotlin-jvm" in problem and "no evidence row" in problem for problem in problems))

    def test_unknown_evidence_row_is_a_violation(self) -> None:
        data = full_evidence()
        data["rows"].append(evidence_row("zig-embedded", "adapter", "designed"))
        problems = self.check(data)
        self.assertTrue(any("zig-embedded" in problem and "does not appear" in problem for problem in problems))

    def test_status_promotion_is_a_violation(self) -> None:
        data = full_evidence()
        for row in data["rows"]:
            if row["id"] == "aarch64-unknown-linux-gnu":
                row["status"] = "verified"
                row["support_level"] = "supported"
        problems = self.check(data)
        self.assertTrue(any("aarch64-unknown-linux-gnu" in problem and "does not match" in problem for problem in problems))

    def test_verified_row_without_ci_run_id_is_a_violation(self) -> None:
        data = full_evidence()
        for row in data["rows"]:
            if row["id"] == "c-abi":
                row["evidence"] = [
                    {"workflow": "local", "run_id": None, "command": "run.sh", "observed_status": "success"}
                ]
        problems = self.check(data)
        self.assertTrue(any("c-abi" in problem and "CI evidence entry" in problem for problem in problems))

    def test_verified_row_with_failed_ci_run_is_a_violation(self) -> None:
        data = full_evidence()
        for row in data["rows"]:
            if row["id"] == "c-abi":
                row["evidence"] = [{"workflow": "Nexa CI", "run_id": 7, "observed_status": "failure"}]
        problems = self.check(data)
        self.assertTrue(any("c-abi" in problem and "CI evidence entry" in problem for problem in problems))

    def test_success_entry_without_provenance_is_a_violation(self) -> None:
        data = full_evidence()
        for row in data["rows"]:
            if row["id"] == "flutter":
                row["evidence"] = [{"workflow": "desk", "observed_status": "success"}]
        problems = self.check(data)
        self.assertTrue(any("flutter" in problem and "run_id or a command" in problem for problem in problems))

    def test_missing_limitation_is_a_violation(self) -> None:
        data = full_evidence()
        data["rows"][0]["limitation"] = "   "
        problems = self.check(data)
        self.assertTrue(any("limitation note is required" in problem for problem in problems))

    def test_unknown_support_level_is_a_violation(self) -> None:
        data = full_evidence()
        data["rows"][0]["support_level"] = "great"
        problems = self.check(data)
        self.assertTrue(any("support_level" in problem for problem in problems))


class MarkdownTest(unittest.TestCase):
    def test_matrix_lists_every_row_with_its_evidence(self) -> None:
        table = pm.render_markdown(
            pm.parse_targets(TARGETS_TEXT), pm.parse_adapters(ADAPTERS_TEXT), full_evidence()
        )
        self.assertIn("`x86_64-unknown-linux-gnu`", table)
        self.assertIn("`c-abi`", table)
        self.assertIn("run `1`", table)
        self.assertEqual(table.count("\n"), len(pm.parse_targets(TARGETS_TEXT)) + len(pm.parse_adapters(ADAPTERS_TEXT)) + 1)


if __name__ == "__main__":
    unittest.main(verbosity=2)
