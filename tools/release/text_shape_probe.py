#!/usr/bin/env python3
"""Probe what the vendored text shaper actually does, on this host (plan §5.6 item 5).

Plan §5.6 item 5 asks 12G to *"verify only what the vendored shaper path actually
does, on desktop"*, with `OQ-TXT-03/04/05` staying open. "What it actually does"
means: for a given string, does the 9E/10C path produce shaped runs, in which
visual order, and what happens to codepoints the bundled faces do not cover.

This tool answers that from the outside, by running `nexa preview` over the
fixtures in `benchmarks/workloads/i18n/` and reading the SVG it produces:

* shaped runs are the `<text>` elements (one per visual run) with their x
  positions, so right-to-left visual ordering is observable rather than assumed;
* a `[structural-error]` document means the layout/shaping stage rejected the
  text with a typed error (fail-closed) — recorded with the exact message;
* the TUI frame (`frame.txt`) is captured separately because it writes the string
  verbatim, which is a different surface from the shaped SVG.

It also captures the SVG provenance (`text_metrics` id), which is how the report
proves the rustybuzz/9E pipeline — not a system-font fallback — produced the
runs.

    python3 tools/release/text_shape_probe.py --nexa target/release/nexa \
        --output docs/release/evidence/text_shaper_probe.json
"""

from __future__ import annotations

import argparse
import html
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent.parent
DEFAULT_FIXTURES = REPO_ROOT / "benchmarks" / "workloads" / "i18n"
DEFAULT_OUTPUT = REPO_ROOT / "docs" / "release" / "evidence" / "text_shaper_probe.json"

TEXT_ELEMENT = re.compile(r"<text\b(?P<attrs>[^>]*)>(?P<content>[^<]*)</text>")
ATTR = re.compile(r'(?P<name>[\w-]+)="(?P<value>[^"]*)"')
PROVENANCE = re.compile(r'"text_metrics":"(?P<id>[^"]+)"')
BADGE = "provenance-badge"


def parse_text_runs(svg: str) -> list[dict]:
    """Visually ordered `<text>` runs, excluding the provenance badge."""
    runs = []
    badge_start = svg.find('<g id="provenance-badge"')
    body = svg[:badge_start] if badge_start >= 0 else svg
    for match in TEXT_ELEMENT.finditer(body):
        attrs = {name: value for name, value in ATTR.findall(match.group("attrs"))}
        content = match.group("content")
        runs.append(
            {
                "content": content,
                "x": float(attrs.get("x", "0")),
                "y": float(attrs.get("y", "0")),
                "font_size": attrs.get("font-size"),
            }
        )
    runs.sort(key=lambda run: (run["y"], run["x"]))
    return runs


def structural_error(runs: list[dict]) -> str | None:
    for run in runs:
        if "[structural-error]" in run["content"]:
            return run["content"]
    return None


def provenance_metrics(svg: str) -> str | None:
    match = PROVENANCE.search(svg)
    return match.group("id") if match else None


def probe_one(nexa: Path, fixture: Path, workdir: Path) -> dict:
    out = workdir / fixture.stem
    completed = subprocess.run(
        [str(nexa), "preview", str(fixture), "--component", "Screen", "-o", str(out)],
        capture_output=True,
        text=True,
    )
    raw_svg = (out / "preview.svg").read_text(errors="replace") if (out / "preview.svg").is_file() else ""
    # The provenance comment is JSON escaped for XML (`&quot;…`), and text runs
    # escape quotes (`&apos;`), so unescape before extracting either.
    svg = html.unescape(raw_svg)
    frame = (out / "frame.txt").read_text(errors="replace") if (out / "frame.txt").is_file() else ""
    runs = parse_text_runs(svg)
    error = structural_error(runs)
    return {
        "fixture": fixture.name,
        "exit_code": completed.returncode,
        "stderr_tail": completed.stderr.strip().splitlines()[-1] if completed.stderr.strip() else None,
        "svg_text_runs": len(runs),
        "runs": runs,
        "structural_error": error,
        "svg_produced": bool(raw_svg),
        "frame_first_line": _first_content_line(frame),
        "text_metrics": provenance_metrics(svg),
    }


def _first_content_line(frame: str) -> str | None:
    for line in frame.splitlines():
        text = line.strip()
        if text and not set(text) <= set("┌┐└┘─│ "):
            return text
    return None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--nexa", type=Path, required=True)
    parser.add_argument("--fixtures", type=Path, default=DEFAULT_FIXTURES)
    parser.add_argument("--output", type=Path, default=DEFAULT_OUTPUT)
    parser.add_argument("--json", action="store_true", help="print the probe result to stdout")
    args = parser.parse_args(argv)

    nexa = args.nexa.resolve()
    fixtures = sorted(args.fixtures.glob("*.nx"))
    if not fixtures:
        raise SystemExit(f"no .nx fixtures under {args.fixtures}")
    if not nexa.is_file():
        raise SystemExit(f"nexa binary not found: {nexa}")

    results = []
    with tempfile.TemporaryDirectory(prefix="nexa-i18n-") as tmp:
        workdir = Path(tmp)
        for fixture in fixtures:
            results.append(probe_one(nexa, fixture, workdir))

    document = {
        "schema_version": 1,
        "phase": "12G",
        "tool": "tools/release/text_shape_probe.py",
        "nexa": str(nexa),
        "fixtures_dir": str(args.fixtures.relative_to(REPO_ROOT)) if args.fixtures.is_relative_to(REPO_ROOT) else str(args.fixtures),
        "note": (
            "Runs `nexa preview` per fixture and reads the SVG runs. Right-to-left visual order is "
            "observable as descending x within a line; a [structural-error] document means the "
            "layout/shaping stage rejected the text with a typed error."
        ),
        "results": results,
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(document, indent=2, ensure_ascii=False, sort_keys=False) + "\n")

    if args.json:
        print(json.dumps(document, indent=2, ensure_ascii=False))
    else:
        for result in results:
            status = "structural-error" if result["structural_error"] else f"{result['svg_text_runs']} run(s)"
            print(f"{result['fixture']:14} exit={result['exit_code']}  {status}")
        print(f"wrote {args.output}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
