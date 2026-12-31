#!/usr/bin/env python3
"""Tests for `tools/release/ui_inventory_check.py` (Phase 12G).

The checker exists so the UI limitation inventory cannot drift from
`KNOWN_LIMITATIONS.md`. These tests exercise each rule with small fixtures, in
both directions: a good inventory passes, and every kind of drift fails.
"""

from __future__ import annotations

import pathlib
import sys
import tempfile
import textwrap
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import ui_inventory_check as check  # noqa: E402

KNOWN = """# Known limitations

## Re-render schedule execution (Phase 09 9B.3c-2)

- first bullet
- second bullet

## Core enum match ownership (P0.1, ADR-0034)

- not a UI section

## Phase 10 10B preview evaluator (TUI preview)

- preview bullet
"""

HEADER = (
    "| ID | Source section (`KNOWN_LIMITATIONS.md`) | Bullets | "
    "Limitations (one per source bullet) | Surface | Owner | Fail-closed behavior | OQs |\n"
    "|---|---|---|---|---|---|---|---|\n"
)


def inventory(rows: str) -> str:
    return HEADER + rows


GOOD_ROWS = (
    "| UI-01 | Re-render schedule execution (Phase 09 9B.3c-2) | 2 | 1) one; 2) two | "
    "all-renderers | 12H (release review) | rejects at compile time | OQ-UI-21 |\n"
    "| UI-02 | Phase 10 10B preview evaluator (TUI preview) | 1 | 1) placeholder | "
    "preview-only | 12H (release review) | UnsupportedInPreview | — |\n"
)


class CheckerTest(unittest.TestCase):
    def run_check(self, known: str, inv: str, oq_docs: dict[str, str] | None = None) -> list[str]:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            docs = root / "docs" / "release"
            docs.mkdir(parents=True)
            known_path = docs / "KNOWN_LIMITATIONS.md"
            inv_path = docs / "UI_CAPABILITY_INVENTORY.md"
            known_path.write_text(known)
            inv_path.write_text(inv)
            for name, text in (oq_docs if oq_docs is not None else {"STATE_MODEL.md": "OQ-UI-21"}).items():
                target = root / "docs" / "ui" / name
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text(text)
            return check.check(inv_path, known_path, root)

    def test_complete_inventory_passes(self) -> None:
        self.assertEqual(self.run_check(KNOWN, inventory(GOOD_ROWS)), [])

    def test_missing_section_is_a_violation(self) -> None:
        rows = GOOD_ROWS.replace(
            "| UI-02 | Phase 10 10B preview evaluator (TUI preview) | 1 | 1) placeholder | "
            "preview-only | 12H (release review) | UnsupportedInPreview | — |\n",
            "",
        )
        problems = self.run_check(KNOWN, inventory(rows))
        self.assertTrue(any("Phase 10 10B" in problem and "no inventory row" in problem for problem in problems))

    def test_bullet_count_drift_is_a_violation(self) -> None:
        changed = KNOWN.replace("- second bullet\n", "- second bullet\n- third bullet\n")
        problems = self.run_check(changed, inventory(GOOD_ROWS))
        self.assertTrue(any("declares 2 bullet(s) but" in problem for problem in problems))

    def test_enumeration_must_match_bullet_count(self) -> None:
        rows = GOOD_ROWS.replace("1) one; 2) two", "1) one")
        problems = self.run_check(KNOWN, inventory(rows))
        self.assertTrue(any("do not run 1..2" in problem for problem in problems))

    def test_duplicate_row_is_a_violation(self) -> None:
        rows = GOOD_ROWS + GOOD_ROWS.splitlines()[0] + "\n"
        problems = self.run_check(KNOWN, inventory(rows))
        self.assertTrue(any("duplicate row" in problem for problem in problems))

    def test_row_for_non_ui_section_is_a_violation(self) -> None:
        rows = GOOD_ROWS + (
            "| UI-03 | Core enum match ownership (P0.1, ADR-0034) | 1 | 1) x | all-renderers | "
            "12H | rejects | — |\n"
        )
        problems = self.run_check(KNOWN, inventory(rows))
        self.assertTrue(any("is not a Phase 09/10/10.5 section" in problem for problem in problems))

    def test_unknown_oq_id_is_a_violation(self) -> None:
        problems = self.run_check(KNOWN, inventory(GOOD_ROWS), {"STATE_MODEL.md": "OQ-UI-22"})
        self.assertTrue(any("OQ-UI-21" in problem and "does not appear anywhere" in problem for problem in problems))

    def test_empty_owner_is_a_violation(self) -> None:
        rows = GOOD_ROWS.replace("all-renderers | 12H (release review) |", "all-renderers |  |")
        problems = self.run_check(KNOWN, inventory(rows))
        self.assertTrue(any("`Owner` is empty" in problem for problem in problems))

    def test_unknown_surface_is_a_violation(self) -> None:
        rows = GOOD_ROWS.replace("| all-renderers |", "| everything |")
        problems = self.run_check(KNOWN, inventory(rows))
        self.assertTrue(any("Surface 'everything'" in problem for problem in problems))

    def test_empty_inventory_is_a_violation(self) -> None:
        problems = self.run_check(KNOWN, HEADER)
        self.assertTrue(any("no inventory rows parsed" in problem for problem in problems))

    def test_ui_sections_counts_top_level_bullets_only(self) -> None:
        known = textwrap.dedent(
            """\
            ## Phase 09 9E (text)

            - one
            - two
              - nested, not a top-level bullet
            """
        )
        with tempfile.TemporaryDirectory() as tmp:
            path = pathlib.Path(tmp) / "KNOWN.md"
            path.write_text(known)
            sections = check.ui_sections(path)
        self.assertEqual(len(sections), 1)
        self.assertEqual(sections[0]["bullets"], 2)


if __name__ == "__main__":
    unittest.main(verbosity=2)
