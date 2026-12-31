#!/usr/bin/env python3
"""Build and check the Phase 12 platform/adapter matrix (plan §5.6 items 1–3).

The plan's verify gate for 12G is:

> matrix rows match `nexa targets` and `nexa adapter list`; every "verified" row
> has a run ID

Both halves are mechanical, so they are checked mechanically instead of by eye:

* **capture** (`--capture --nexa target/release/nexa`) writes the authoritative
  target and adapter snapshots straight from the binary, so the matrix cannot
  drift from what the compiler actually reports;
* **check** (`--check`) fails when a snapshot row is missing from the evidence
  file, when evidence exists for something the binary does not report, when an
  evidence row's status disagrees with the snapshot (a promotion), or when a
  row claimed `verified` has no **CI run id** — a local-only measurement can
  never make a row "verified".

The evidence file is deliberately hand-curated (run ids, head SHAs, notes) but
machine-validated: `docs/release/evidence/platform_evidence.json`.

    python3 tools/release/platform_matrix.py --capture --nexa target/release/nexa
    python3 tools/release/platform_matrix.py --check
    python3 tools/release/platform_matrix.py --markdown
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent.parent
EVIDENCE_DIR = REPO_ROOT / "docs" / "release" / "evidence"
DEFAULT_TARGETS = EVIDENCE_DIR / "platform_targets.txt"
DEFAULT_ADAPTERS = EVIDENCE_DIR / "platform_adapters.txt"
DEFAULT_EVIDENCE = EVIDENCE_DIR / "platform_evidence.json"

TIERS = {"verified", "experimental", "planned", "designed"}
SUPPORT_LEVELS = {"verified", "supported", "experimental", "designed", "planned"}


def parse_targets(text: str) -> dict[str, dict]:
    """Parses `nexa targets` output into `{triple: {tier, abi}}`."""
    rows: dict[str, dict] = {}
    for line in text.splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("TARGET"):
            continue
        # `nexa targets` prints `{:<28} {:<14} {}` and the ABI column is free text
        # ("System V AMD64", "AAPCS64 (Android Bionic)"), so split at most twice.
        parts = stripped.split(None, 2)
        if len(parts) < 3:
            continue
        triple, tier, abi = parts
        rows[triple] = {"tier": tier, "abi": abi}
    return rows


def parse_adapters(text: str) -> dict[str, dict]:
    """Parses `nexa adapter list` output into `{id: {strategy, version, verification}}`.

    The CLI prints `id(28) strategy(10) version(18) <n> api(s)  <verification>`,
    but the version column legitimately overflows its width (`>=21 (API level),
    NDK r25+`), so the columns are anchored from both ends: a non-space id, a
    non-space strategy, a free-text version, then `N api(s)` and the
    verification word. `--verify` appends `ok <id> (<strategy>) … N test(s)`
    lines and a `N manifest(s) loaded` trailer; neither is an adapter row.
    """
    rows: dict[str, dict] = {}
    pattern = re.compile(
        r"^(?P<id>\S+)\s+(?P<strategy>\S+)\s+(?P<version>.*?)\s+(?P<apis>\d+)\s+api\(s\)\s+(?P<verification>\w+)\s*$"
    )
    for line in text.splitlines():
        if not line.strip() or line.startswith(" ") or line.startswith("ok "):
            continue
        if line.strip().endswith("manifest(s) loaded"):
            continue
        match = pattern.match(line)
        if not match:
            continue
        rows[match.group("id")] = {
            "strategy": match.group("strategy"),
            "version": match.group("version").strip(),
            "apis": int(match.group("apis")),
            "verification": match.group("verification"),
        }
    return rows


def capture(nexa: Path) -> tuple[str, str]:
    """Runs the binary and returns `(targets_text, adapters_text)` verbatim."""
    targets = subprocess.run([str(nexa), "targets"], capture_output=True, text=True)
    if targets.returncode != 0:
        raise SystemExit(f"`nexa targets` failed: {targets.stderr.strip()}")
    adapters = subprocess.run(
        [str(nexa), "adapter", "list", str(REPO_ROOT / "adapters"), "--verify"],
        capture_output=True,
        text=True,
    )
    if adapters.returncode != 0:
        raise SystemExit(f"`nexa adapter list --verify` failed: {adapters.stderr.strip()}")
    return targets.stdout, adapters.stdout


def check(
    targets: dict[str, dict],
    adapters: dict[str, dict],
    evidence: dict,
) -> list[str]:
    """Returns a list of violations; empty means the matrix is consistent."""
    problems: list[str] = []
    rows = evidence.get("rows", [])
    by_id = {row["id"]: row for row in rows}

    for triple, info in targets.items():
        row = by_id.get(triple)
        if row is None:
            problems.append(f"target `{triple}` is reported by `nexa targets` but has no evidence row")
            continue
        if row.get("kind") != "target":
            problems.append(f"`{triple}`: evidence row kind is {row.get('kind')!r}, expected 'target'")
        reported = info["tier"]
        if row.get("status") != reported:
            problems.append(
                f"`{triple}`: evidence status {row.get('status')!r} does not match `nexa targets` tier {reported!r} "
                "(promotion or stale snapshot)"
            )

    for adapter_id, info in adapters.items():
        row = by_id.get(adapter_id)
        if row is None:
            problems.append(f"adapter `{adapter_id}` is reported by `nexa adapter list` but has no evidence row")
            continue
        if row.get("kind") != "adapter":
            problems.append(f"`{adapter_id}`: evidence row kind is {row.get('kind')!r}, expected 'adapter'")
        if row.get("status") != info["verification"]:
            problems.append(
                f"`{adapter_id}`: evidence status {row.get('status')!r} does not match manifest verification "
                f"{info['verification']!r}"
            )

    for row in rows:
        row_id = row.get("id", "<missing id>")
        if row_id not in targets and row_id not in adapters:
            problems.append(f"evidence row `{row_id}` does not appear in either snapshot")
        if row.get("status") not in TIERS:
            problems.append(f"`{row_id}`: unknown status {row.get('status')!r}")
        if row.get("support_level") not in SUPPORT_LEVELS:
            problems.append(
                f"`{row_id}`: support_level {row.get('support_level')!r} not in {sorted(SUPPORT_LEVELS)}"
            )
        if not str(row.get("limitation", "")).strip():
            problems.append(f"`{row_id}`: a limitation note is required (empty text is not a limitation)")
        entries = row.get("evidence") or []
        for entry in entries:
            if entry.get("observed_status") not in {"success", "failure", "unobserved"}:
                problems.append(
                    f"`{row_id}`: evidence entry has observed_status {entry.get('observed_status')!r}"
                )
            if entry.get("observed_status") == "success" and not (
                entry.get("run_id") or entry.get("command")
            ):
                problems.append(f"`{row_id}`: a 'success' entry needs a run_id or a command")
        if row.get("status") == "verified":
            ci_success = [
                entry
                for entry in entries
                if entry.get("run_id") and entry.get("observed_status") == "success"
            ]
            if not ci_success:
                problems.append(
                    f"`{row_id}`: status 'verified' requires at least one CI evidence entry with a run id and "
                    "observed_status 'success' (local measurements alone cannot verify a row)"
                )
    return problems


def render_markdown(targets: dict[str, dict], adapters: dict[str, dict], evidence: dict) -> str:
    by_id = {row["id"]: row for row in evidence.get("rows", [])}
    lines = ["| Row | Kind | Status | Support level | Evidence | Limitation |", "|---|---|---|---|---|---|"]
    for triple, info in targets.items():
        row = by_id.get(triple, {})
        evidence_text = _evidence_text(row)
        lines.append(
            f"| `{triple}` | target ({info['abi']}) | **{info['tier']}** | {row.get('support_level', '-')} | "
            f"{evidence_text} | {row.get('limitation', '-')} |"
        )
    for adapter_id, info in adapters.items():
        row = by_id.get(adapter_id, {})
        lines.append(
            f"| `{adapter_id}` | adapter ({info['strategy']}) | **{info['verification']}** | "
            f"{row.get('support_level', '-')} | {_evidence_text(row)} | {row.get('limitation', '-')} |"
        )
    return "\n".join(lines)


def _evidence_text(row: dict) -> str:
    parts = []
    for entry in row.get("evidence") or []:
        if entry.get("run_id"):
            parts.append(f"CI {entry['workflow']} run `{entry['run_id']}` ({entry['observed_status']})")
        elif entry.get("command"):
            parts.append(f"local `{entry['command']}` ({entry['observed_status']})")
        else:
            parts.append(f"{entry.get('workflow', 'unrecorded')} ({entry['observed_status']})")
    return "; ".join(parts) if parts else "-"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--capture", action="store_true", help="write the target/adapter snapshots from a binary")
    parser.add_argument("--nexa", type=Path, default=None, help="path to the nexa binary (with --capture)")
    parser.add_argument("--targets-file", type=Path, default=DEFAULT_TARGETS)
    parser.add_argument("--adapters-file", type=Path, default=DEFAULT_ADAPTERS)
    parser.add_argument("--evidence", type=Path, default=DEFAULT_EVIDENCE)
    parser.add_argument("--check", action="store_true", help="validate the evidence file against the snapshots")
    parser.add_argument("--markdown", action="store_true", help="print the matrix as a Markdown table")
    parser.add_argument("--json", action="store_true", help="print the matrix as JSON")
    args = parser.parse_args(argv)

    if args.capture:
        if args.nexa is None:
            parser.error("--capture requires --nexa")
        targets_text, adapters_text = capture(args.nexa.resolve())
        args.targets_file.parent.mkdir(parents=True, exist_ok=True)
        args.targets_file.write_text(targets_text)
        args.adapters_file.write_text(adapters_text)
        print(f"captured {args.targets_file} and {args.adapters_file}")

    targets = parse_targets(args.targets_file.read_text())
    adapters = parse_adapters(args.adapters_file.read_text())
    evidence = json.loads(args.evidence.read_text()) if args.evidence.is_file() else {"rows": []}

    if args.check:
        problems = check(targets, adapters, evidence)
        if problems:
            for problem in problems:
                print(f"VIOLATION: {problem}", file=sys.stderr)
            return 1
        verified = [row for row in evidence.get("rows", []) if row.get("status") == "verified"]
        print(
            f"platform matrix OK: {len(targets)} target(s), {len(adapters)} adapter(s), "
            f"{len(evidence.get('rows', []))} evidence row(s), {len(verified)} verified row(s) "
            "each backed by a CI run id"
        )

    if args.markdown:
        print(render_markdown(targets, adapters, evidence))
    if args.json:
        print(
            json.dumps(
                {
                    "targets": targets,
                    "adapters": adapters,
                    "evidence": evidence.get("rows", []),
                    "verified_without_ci": [
                        row["id"]
                        for row in evidence.get("rows", [])
                        if row.get("status") == "verified"
                        and not any(e.get("run_id") for e in row.get("evidence") or [])
                    ],
                },
                indent=2,
                sort_keys=True,
            )
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
