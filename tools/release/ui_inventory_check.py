#!/usr/bin/env python3
"""Check `docs/release/UI_CAPABILITY_INVENTORY.md` against `KNOWN_LIMITATIONS.md`.

Plan §5.6 item 4 requires 12G to list *every* UI limitation from the Phase
09/10/10.5 sections of `KNOWN_LIMITATIONS.md` with an owner and the preview-only
restriction. A list like that rots the moment the source document gains a
section or a bullet, so it is checked rather than trusted:

* every qualifying section in `KNOWN_LIMITATIONS.md` has exactly one inventory
  row, and no inventory row points at a section that is not a UI section;
* the declared bullet count equals the number of bullets the source section
  actually contains, and the row enumerates exactly that many items;
* `Surface`, `Owner` and `Fail-closed behavior` are non-empty, and `Surface` uses
  the documented vocabulary;
* every `OQ-*` id referenced appears somewhere under `docs/` (12G does not
  resolve questions, so an invented id is a defect).

    python3 tools/release/ui_inventory_check.py --check

Additive extension (13D-impl-4, 2026-12-30): the new
"Phase 13D impl-4 addendum …" section of `KNOWN_LIMITATIONS.md` is now a
qualifying section so the web renderer a11y projection is itemised like every
other UI limitation source. The Phase 13D impl-1/impl-2/impl-3 addenda are
deliberately NOT qualified here (unchanged 12G scope); they can join the
enumeration only by owner ratification. `SURFACES` gains `web-renderer` (the
13D wasm Canvas-2D web renderer host). Nothing was removed or relaxed; all
existing rows and self-tests are unchanged.

Additive extension (13F-impl-4, 2026-12-31): the new "Phase 13F impl-4
addendum" section is likewise a qualifying section, so the desktop renderer's
closure non-claims (a11y F6 restated, MIT-SHM deferral, construction-vs-
measurement parity split) are itemised as row UI-15. `SURFACES` gains
`desktop-renderer` (the 13F X11/Linux software desktop renderer host). The
13F impl-1/impl-2/impl-3 addenda are deliberately NOT qualified (unchanged
12G/13D-impl-4 scope). Nothing was removed or relaxed; all existing rows and
self-tests are unchanged.
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent.parent
KNOWN_LIMITATIONS = REPO_ROOT / "docs" / "release" / "KNOWN_LIMITATIONS.md"
INVENTORY = REPO_ROOT / "docs" / "release" / "UI_CAPABILITY_INVENTORY.md"

UI_SECTION = re.compile(r"Phase\s+(09|10|10\.5)|Phase 13D impl-4|Phase 13F impl-4")
SURFACES = {"all-renderers", "preview-only", "device-only", "host-runner", "web-renderer", "desktop-renderer"}
BULLET = re.compile(r"^[-*] ")
# An item marker is "N)" at the start of the cell or right after a "; " separator,
# so a number that merely ends a sentence fragment (… Unicode 15.0.0) is not a marker.
ITEM = re.compile(r"(?:^|;\s)(\d+)\)")


def ui_sections(path: Path) -> list[dict]:
    """`[{title, bullets}]` for every Phase 09/10/10.5 section in the document."""
    lines = path.read_text().splitlines()
    headings: list[tuple[str, int]] = []
    for index, line in enumerate(lines):
        if line.startswith("## "):
            headings.append((line[3:].strip(), index))
    headings.append(("__eof__", len(lines)))
    sections = []
    for (title, start), (_, end) in zip(headings, headings[1:]):
        if title == "__eof__" or not UI_SECTION.search(title):
            continue
        bullets = [line for line in lines[start + 1 : end] if BULLET.match(line)]
        sections.append({"title": title, "bullets": len(bullets)})
    return sections


def inventory_rows(path: Path) -> list[dict]:
    """Parses the inventory table into dicts keyed by the header names."""
    rows: list[dict] = []
    header: list[str] | None = None
    for line in path.read_text().splitlines():
        stripped = line.strip()
        if not stripped.startswith("|"):
            header = None if not stripped else header
            continue
        cells = [cell.strip() for cell in stripped.strip("|").split("|")]
        if header is None:
            header = cells
            continue
        if all(set(cell) <= {"-", ":"} for cell in cells):
            continue
        if len(cells) != len(header):
            continue
        rows.append(dict(zip(header, cells)))
    return rows


def known_oq_ids(root: Path, exclude: Path) -> set[str]:
    """Every `OQ-*` id that appears anywhere under docs/ except the inventory."""
    pattern = re.compile(r"OQ-[A-Z]+-\d+")
    ids: set[str] = set()
    for path in (root / "docs").rglob("*.md"):
        if path.resolve() == exclude.resolve():
            continue
        try:
            ids.update(pattern.findall(path.read_text(errors="replace")))
        except OSError:
            continue
    return ids


def check(inventory_path: Path = INVENTORY, known_path: Path = KNOWN_LIMITATIONS, root: Path = REPO_ROOT) -> list[str]:
    problems: list[str] = []
    sections = ui_sections(known_path)
    rows = inventory_rows(inventory_path)
    known_oqs = known_oq_ids(root, inventory_path)

    if not sections:
        problems.append(f"no Phase 09/10/10.5 sections found in {known_path}")
    if not rows:
        problems.append(f"no inventory rows parsed from {inventory_path}")

    by_source: dict[str, dict] = {}
    for row in rows:
        source = row.get("Source section (`KNOWN_LIMITATIONS.md`)", "")
        if not source:
            problems.append(f"row {row.get('ID', '?')}: empty Source section cell")
            continue
        if source in by_source:
            problems.append(f"row {row.get('ID', '?')}: duplicate row for section `{source}`")
        by_source[source] = row

    section_titles = {section["title"]: section for section in sections}
    for title, section in section_titles.items():
        row = by_source.get(title)
        if row is None:
            problems.append(f"UI section `{title}` ({section['bullets']} bullets) has no inventory row")
            continue
        row_id = row.get("ID", "?")
        try:
            declared = int(row.get("Bullets", ""))
        except ValueError:
            problems.append(f"{row_id}: Bullets cell {row.get('Bullets')!r} is not an integer")
            continue
        if declared != section["bullets"]:
            problems.append(
                f"{row_id}: declares {declared} bullet(s) but `{title}` has {section['bullets']} "
                "(the source changed — re-read the section)"
            )
        items = [int(number) for number in ITEM.findall(row.get("Limitations (one per source bullet)", ""))]
        if sorted(items) != list(range(1, declared + 1)):
            problems.append(
                f"{row_id}: enumeration items {items} do not run 1..{declared} "
                "(one item per source bullet, numbered)"
            )
        surface = row.get("Surface", "")
        if surface not in SURFACES:
            problems.append(f"{row_id}: Surface {surface!r} not in {sorted(SURFACES)}")
        for column in ("Owner", "Fail-closed behavior"):
            if not row.get(column, "").strip():
                problems.append(f"{row_id}: `{column}` is empty")
        for oq in re.findall(r"OQ-[A-Z]+-\d+", row.get("OQs", "")):
            if oq not in known_oqs:
                problems.append(f"{row_id}: references {oq}, which does not appear anywhere in docs/")

    for source, row in by_source.items():
        if source not in section_titles:
            problems.append(
                f"row {row.get('ID', '?')}: source section `{source}` is not a Phase 09/10/10.5 section "
                "in KNOWN_LIMITATIONS.md"
            )
    return problems


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--check", action="store_true", help="validate (default action)")
    parser.add_argument("--inventory", type=Path, default=INVENTORY)
    parser.add_argument("--known-limitations", type=Path, default=KNOWN_LIMITATIONS)
    parser.add_argument("--root", type=Path, default=REPO_ROOT)
    args = parser.parse_args(argv)

    problems = check(args.inventory, args.known_limitations, args.root)
    if problems:
        for problem in problems:
            print(f"VIOLATION: {problem}", file=sys.stderr)
        return 1
    sections = ui_sections(args.known_limitations)
    total = sum(section["bullets"] for section in sections)
    print(
        f"UI inventory OK: {len(sections)} section(s), {total} limitation bullet(s) itemised, "
        "every row carrying a surface, an owner and a fail-closed behaviour"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
