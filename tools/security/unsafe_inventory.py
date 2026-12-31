#!/usr/bin/env python3
"""Nexa unsafe / FFI inventory (Phase 12D, plan §5.3 item 1).

Single source of truth: ``tools/security/unsafe_baseline.json`` — one record
per `unsafe` site with its reviewer classification and disposition. This tool
scans the tracked Rust sources, reconciles them against that baseline, and can
regenerate ``docs/release/UNSAFE_INVENTORY.md`` from it.

Why a stripper instead of ``grep``: the Phase 12A seed counts were produced by
textual matching and overcounted — comments and string fixtures mention
``extern "C"`` and ``unsafe {`` (e.g. diagnostics text, doc comments). This
scanner removes line/block comments (nested, Rust rule), normal strings, raw
strings, byte strings and char literals first, so only real code counts.

Site kinds
----------
``unsafe_block``  ``unsafe { … }`` expression / block (incl. `unsafe fn` bodies)
``unsafe_fn``     ``unsafe fn`` item
``fn_ptr_type``   ``unsafe extern "C" fn`` function-pointer *type* (e.g. SQLite's
                  `Destructor` alias) — a type-level FFI contract, not an item
``unsafe_impl``   ``unsafe impl`` (auto-trait / trait impl assertions)
``extern_c``      ``extern "C"`` item (FFI boundary declaration)

Classification
--------------
``justified``  the soundness argument is local and complete at the site
``bounded``    sound only under a documented caller/design invariant
``unbounded``  no soundness argument available (finding; needs disposition)

Usage
-----
``python3 tools/security/unsafe_inventory.py --summary``
    per-crate / per-file counts + ``forbid(unsafe_code)`` status.
``python3 tools/security/unsafe_inventory.py --check``
    CI gate: every scanned site must exist in the baseline with a valid
    classification, and every baseline record must still exist in the tree
    (stale records are an error, not a warning).
``python3 tools/security/unsafe_inventory.py --emit``
    reconcile: keep reviewed records for sites that still exist (``--update``
    also refreshes line numbers), add new sites with ``class: null`` so the
    next ``--check`` fails until a reviewer classifies them.
``python3 tools/security/unsafe_inventory.py --doc``
    rewrite ``docs/release/UNSAFE_INVENTORY.md`` from the baseline.
"""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import sys
from dataclasses import dataclass

REPO_ROOT = pathlib.Path(__file__).resolve().parents[2]
BASELINE_PATH = pathlib.Path("tools/security/unsafe_baseline.json")
DOC_PATH = pathlib.Path("docs/release/UNSAFE_INVENTORY.md")

#: Scanned source roots (first-party code). ``vendor/`` is third-party and is
#: reported separately in the doc from its licenses/`deny.toml`, not audited
#: site-by-site here.
SOURCE_ROOTS = ("compiler", "runtime", "backend", "tools")

KINDS = ("unsafe_block", "unsafe_fn", "fn_ptr_type", "unsafe_impl", "extern_c")

CLASSES = ("justified", "bounded", "unbounded")
DISPOSITIONS = ("fixed", "accepted", "deferred", "out-of-scope")


@dataclass(frozen=True, order=True)
class Site:
    path: str
    line: int
    kind: str

    def key(self) -> str:
        return f"{self.path}:{self.line}:{self.kind}"


# --------------------------------------------------------------------------
# Scanner
# --------------------------------------------------------------------------

def _blank(out: list[str], mask: list[str], text: str, kind: str) -> None:
    """Append ``text`` to ``out`` blanked out, recording ``kind`` in ``mask``.

    Newlines are preserved (in both) so offsets keep their line numbers.
    ``kind`` is ``"s"`` for string/char literals and ``"k"`` for comments.
    """
    out.append("".join(ch if ch == "\n" else " " for ch in text))
    mask.append("".join(ch if ch == "\n" else kind for ch in text))


def strip_noncode(src: str) -> str:
    """Return ``src`` with comments and string/char literals blanked out."""
    return strip_impl(src)[0]


def strip_impl(src: str) -> tuple[str, str]:
    """Return ``(code, mask)`` for ``src``.

    ``code`` has comments and string/char literals blanked (same length, same
    newlines); ``mask`` marks each byte as ``"c"`` (code), ``"s"``
    (string/char literal), ``"k"`` (comment) or ``"\n"``.

    Newlines are preserved so byte offsets keep their line numbers. Handles
    nested block comments, raw strings with ``#`` fences, byte strings and the
    lifetime-vs-char-literal ambiguity (``'a`` is a lifetime, ``'a'`` is a
    char literal, ``'\\''`` is an escaped quote).
    """
    out: list[str] = []
    mask: list[str] = []
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        nxt = src[i + 1] if i + 1 < n else ""

        # Line comment.
        if c == "/" and nxt == "/":
            j = src.find("\n", i)
            j = n if j < 0 else j
            _blank(out, mask, src[i:j], "k")
            i = j
            continue

        # Block comment (nesting allowed).
        if c == "/" and nxt == "*":
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth += 1
                    j += 2
                elif src.startswith("*/", j):
                    depth -= 1
                    j += 2
                else:
                    j += 1
            _blank(out, mask, src[i:j], "k")
            i = j
            continue

        # Raw string / raw byte string: r"…", r#"…"#, br"…", br#"…"#.
        if c in "rb":
            m = re.match(r'b?r(#{0,255})"', src[i:])
            if m and (c == "r" or (c == "b" and nxt == "r")):
                fence = '"' + m.group(1)
                start_body = i + m.end()
                end = src.find(fence, start_body)
                end = n if end < 0 else end + len(fence)
                _blank(out, mask, src[i:end], "s")
                i = end
                continue

        # Normal / byte string.
        if c == '"' or (c == "b" and nxt == '"'):
            j = i + (2 if c == "b" else 1)
            while j < n:
                if src[j] == "\\":
                    j += 2
                    continue
                if src[j] == '"':
                    j += 1
                    break
                j += 1
            _blank(out, mask, src[i:j], "s")
            i = j
            continue

        # Char literal vs lifetime.
        if c == "'":
            # '\\''  or 'x'  -> char literal; '\n', '\u{1F600}'
            lit = re.match(r"'(?:\\.|\\u\{[0-9a-fA-F]+\}|[^\\'])'", src[i:])
            if lit:
                _blank(out, mask, lit.group(0), "s")
                i += lit.end()
                continue
            # Lifetime: leave as-is (`'a`), it carries no literal payload.
            out.append(c)
            mask.append("c")
            i += 1
            continue

        out.append(c)
        mask.append("c")
        i += 1
    return "".join(out), "".join(mask)


_UNSAFE_BLOCK = re.compile(r"\bunsafe\s*\{")
_UNSAFE_FN = re.compile(r"\bunsafe\s+(?:const\s+)?(?:extern\s+)?fn\b")
_UNSAFE_IMPL = re.compile(r"\bunsafe\s+impl\b")
_EXTERN_C = re.compile(r"\bextern\s+\"C\"")
_FORBID = re.compile(r"#!\[\s*forbid\s*\(\s*unsafe_code\s*\)\s*\]")
_DENY = re.compile(r"#!\[\s*deny\s*\(\s*unsafe_code\s*\)\s*\]")
_ALLOW = re.compile(r"\ballow\s*\(\s*unsafe_code\s*\)")


def scan_file(rel: str, text: str) -> list[Site]:
    code, mask = strip_impl(text)
    sites: list[Site] = []
    for kind, rx in (
        ("unsafe_block", _UNSAFE_BLOCK),
        ("unsafe_fn", _UNSAFE_FN),
        ("unsafe_impl", _UNSAFE_IMPL),
        ("extern_c", _EXTERN_C),
    ):
        for m in rx.finditer(code):
            line = code.count("\n", 0, m.start()) + 1
            site_kind = kind
            if kind == "unsafe_fn":
                # `type Destructor = Option<unsafe extern "C" fn(...)>;` is a
                # function-pointer *type*, not an `unsafe fn` item.
                line_start = code.rfind("\n", 0, m.start()) + 1
                prefix = code[line_start:m.start()]
                if re.search(r"\btype\b[^=]*=\s*(?:Option\s*<\s*)?$", prefix):
                    site_kind = "fn_ptr_type"
            sites.append(Site(rel, line, site_kind))

    # `extern "C"` needs the mask: the string literal is blanked in `code`, so
    # match `extern` in code and confirm the literal is really next to it.
    for m in re.finditer(r"\bextern\b", code):
        j = m.end()
        # Skip only real source whitespace; a blanked literal is spaces too, so
        # the mask decides where the literal starts.
        while j < len(code) and mask[j] == "c" and text[j] in " \t\r\n":
            j += 1
        if not text.startswith('"C"', j) or mask[j] != "s":
            continue
        line = code.count("\n", 0, m.start()) + 1
        sites.append(Site(rel, line, "extern_c"))
    return sites


def workspace_members(root: pathlib.Path) -> set[str] | None:
    """Workspace members from `Cargo.toml` (plan: inventory covers every crate)."""
    cargo = root / "Cargo.toml"
    if not cargo.is_file():
        return None
    text = cargo.read_text(encoding="utf-8", errors="replace")
    if "members = [" not in text:
        return None
    body = text.split("members = [", 1)[1].split("]", 1)[0]
    members = {m for m in re.findall(r'"([^"]+)"', body) if "*" not in m}
    return members or None


def rust_files(root: pathlib.Path) -> list[pathlib.Path]:
    files: list[pathlib.Path] = []
    members = workspace_members(root)
    for top in SOURCE_ROOTS:
        base = root / top
        if not base.is_dir():
            continue
        for path in sorted(base.rglob("*.rs")):
            if any(part in {"target", "node_modules"} for part in path.parts):
                continue
            if members is not None:
                rel = path.relative_to(root).as_posix()
                if crate_of(rel) not in members:
                    continue  # not a workspace crate (spikes/scratch dirs)
            files.append(path)
    return files


def crate_of(rel: str) -> str:
    parts = rel.split("/")
    return "/".join(parts[:2]) if len(parts) > 2 else rel


def scan_repo(root: pathlib.Path) -> tuple[list[Site], dict[str, str]]:
    sites: list[Site] = []
    for path in rust_files(root):
        rel = path.relative_to(root).as_posix()
        sites.extend(scan_file(rel, path.read_text(encoding="utf-8", errors="replace")))
    sites.sort()
    return sites, crate_lint_status(root)


def crate_lint_status(root: pathlib.Path) -> dict[str, str]:
    """`forbid` / `deny` / `allow` / `none` for `unsafe_code` per crate."""
    status: dict[str, str] = {}
    dirs = set()
    for path in rust_files(root):
        rel = path.relative_to(root).as_posix()
        dirs.add(crate_of(rel))
    for crate in sorted(dirs):
        base = root / crate
        found = "none"
        for root_file in ("src/lib.rs", "src/main.rs"):
            candidate = base / root_file
            if not candidate.is_file():
                continue
            head = candidate.read_text(encoding="utf-8", errors="replace")
            head = strip_noncode(head)
            if _FORBID.search(head):
                found = "forbid"
                break
            if _DENY.search(head):
                found = "deny"
                break
        else:
            # Fallback: any allow(unsafe_code) is worth surfacing.
            for candidate in sorted(base.rglob("*.rs")):
                if _ALLOW.search(strip_noncode(candidate.read_text(encoding="utf-8", errors="replace"))):
                    found = "allow"
                    break
        status[crate] = found
    return status


# --------------------------------------------------------------------------
# Baseline handling
# --------------------------------------------------------------------------

def load_baseline(root: pathlib.Path) -> dict:
    path = root / BASELINE_PATH
    if not path.is_file():
        return {"schema": "nexa.unsafe-inventory/v1", "sites": [], "crates": {}}
    return json.loads(path.read_text(encoding="utf-8"))


def save_baseline(root: pathlib.Path, data: dict) -> None:
    path = root / BASELINE_PATH
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, indent=2, sort_keys=False) + "\n", encoding="utf-8")


def baseline_index(data: dict) -> dict[str, dict]:
    return {f"{s['path']}:{s['line']}:{s['kind']}": s for s in data.get("sites", [])}


def emit(root: pathlib.Path, update_lines: bool) -> int:
    sites, crates = scan_repo(root)
    data = load_baseline(root)
    old = baseline_index(data)
    # Reconcile by (path, kind) when line numbers moved: allow a single
    # unmatched old record to follow a moved site.
    by_path_kind: dict[tuple[str, str], list[dict]] = {}
    for rec in data.get("sites", []):
        by_path_kind.setdefault((rec["path"], rec["kind"]), []).append(rec)

    records: list[dict] = []
    for site in sites:
        rec = old.get(site.key())
        if rec is None:
            candidates = [
                c for c in by_path_kind.get((site.path, site.kind), [])
                if c not in records and c.get("_matched") is not True
            ]
            if update_lines and len(candidates) == 1:
                rec = dict(candidates[0])
                rec["line"] = site.line
            else:
                rec = {
                    "path": site.path,
                    "line": site.line,
                    "kind": site.kind,
                    "class": None,
                    "disposition": None,
                    "note": None,
                }
        records.append({k: v for k, v in rec.items() if not k.startswith("_")})
    data["sites"] = records
    data["crates"] = crates
    save_baseline(root, data)
    new = [r for r in records if r["class"] is None]
    print(f"inventory: {len(records)} sites ({len(new)} unreviewed) across {len(crates)} crates")
    if new:
        for rec in new:
            print(f"  UNREVIEWED {rec['path']}:{rec['line']}:{rec['kind']}")
        print("Classify every unreviewed site in the baseline, then re-run --check.")
        return 1
    return 0


def check(root: pathlib.Path) -> int:
    sites, crates = scan_repo(root)
    data = load_baseline(root)
    old = baseline_index(data)
    errors: list[str] = []

    scanned = {site.key() for site in sites}
    for site in sites:
        rec = old.get(site.key())
        if rec is None:
            errors.append(f"unowned unsafe site (not in baseline): {site.key()}")
            continue
        if rec.get("class") not in CLASSES:
            errors.append(f"site has no valid class: {site.key()} ({rec.get('class')!r})")
        if rec.get("disposition") not in DISPOSITIONS:
            errors.append(
                f"site has no valid disposition: {site.key()} ({rec.get('disposition')!r})"
            )
        if not (rec.get("note") or "").strip():
            errors.append(f"site has no reviewer note: {site.key()}")

    for key, rec in old.items():
        if key not in scanned:
            errors.append(
                "stale baseline record (site no longer in tree; remove it with "
                f"evidence): {key}"
            )

    for crate, status in sorted(crates.items()):
        if data.get("crates", {}).get(crate) != status:
            errors.append(
                f"crate lint status drift for {crate}: baseline "
                f"{data.get('crates', {}).get(crate)!r} vs tree {status!r} "
                "(run --emit after reviewing)"
            )

    doc = root / DOC_PATH
    if not doc.is_file():
        errors.append(f"missing generated document {DOC_PATH} (run --doc)")
    elif doc.read_text(encoding="utf-8") != render_doc(root):
        errors.append(f"{DOC_PATH} is out of date (run --doc and commit the result)")

    if errors:
        print(f"unsafe inventory: {len(errors)} problem(s)")
        for err in errors:
            print(f"  - {err}")
        return 1
    print(
        f"unsafe inventory OK: {len(sites)} sites / {len(crates)} crates, "
        "all classified and dispositioned"
    )
    return 0


def summary(root: pathlib.Path) -> int:
    sites, crates = scan_repo(root)
    per_crate: dict[str, dict[str, int]] = {}
    for site in sites:
        bucket = per_crate.setdefault(crate_of(site.path), {})
        bucket[site.kind] = bucket.get(site.kind, 0) + 1
    print(f"{'crate':<26} {'blk':>4} {'fn':>3} {'impl':>4} {'ffi':>4}  unsafe_code")
    for crate in sorted(per_crate):
        b = per_crate[crate]
        print(
            f"{crate:<26} {b.get('unsafe_block', 0):>4} {b.get('unsafe_fn', 0):>3} "
            f"{b.get('unsafe_impl', 0):>4} {b.get('extern_c', 0):>4}  {crates.get(crate, 'none')}"
        )
    total = {k: sum(1 for s in sites if s.kind == k) for k in KINDS}
    forbid = sum(1 for v in crates.values() if v == "forbid")
    print(
        f"\ntotal: {len(sites)} sites — unsafe_block={total['unsafe_block']} "
        f"unsafe_fn={total['unsafe_fn']} unsafe_impl={total['unsafe_impl']} "
        f"extern_c={total['extern_c']}; crates={len(crates)} "
        f"forbid(unsafe_code)={forbid}"
    )
    return 0


# --------------------------------------------------------------------------
# Document generation
# --------------------------------------------------------------------------

DOC_HEADER = """# Unsafe / FFI Inventory (Phase 12D)

> **Generated file — do not edit by hand.** `python3
> tools/security/unsafe_inventory.py --doc` rewrites this document from
> `tools/security/unsafe_baseline.json`, which is the authoritative per-site
> record (one row per `unsafe` site with the reviewer classification and
> disposition). `python3 tools/security/unsafe_inventory.py --check` is the CI
> gate: it fails on any `unsafe` site that is missing from the baseline, on a
> stale baseline record whose site no longer exists, and on a
> `forbid(unsafe_code)` status change (§5.3 item 1 of
> `docs/release/PHASE_12_PLAN.md`).
>
> **Scanner note (12A overcount reconciliation).** The 12A seed counts were
> produced by textual matching (87 `unsafe {`, 28 files containing
> `extern "C"`). Those numbers include comments, doc strings and diagnostic
> fixtures. This inventory blanks comments and string/char literals first, so
> its counts are the ones to cite.
>
> **Not in scope here:** `vendor/**` (third-party code, governed by
> `deny.toml`/license review), generated files, and `unsafe` inside
> `#[cfg(test)]` test modules is counted as code (it is still `unsafe`).
"""


def render_doc(root: pathlib.Path) -> str:
    sites, crates = scan_repo(root)
    data = load_baseline(root)
    index = baseline_index(data)
    lines: list[str] = [DOC_HEADER]

    totals = {k: sum(1 for s in sites if s.kind == k) for k in KINDS}
    forbid = [c for c, v in crates.items() if v == "forbid"]
    lines.append("## 1. Totals\n")
    lines.append(f"- Crates scanned: **{len(crates)}** (`{'`, `'.join(SOURCE_ROOTS)}` roots)")
    lines.append(f"- `unsafe {{ }}` blocks: **{totals['unsafe_block']}**")
    lines.append(f"- `unsafe fn`: **{totals['unsafe_fn']}**")
    lines.append(f"- `unsafe extern \"C\" fn` pointer *types*: **{totals['fn_ptr_type']}**")
    lines.append(f"- `unsafe impl`: **{totals['unsafe_impl']}**")
    lines.append(f"- `extern \"C\"` items: **{totals['extern_c']}**")
    lines.append(
        f"- Crates with `#![forbid(unsafe_code)]`: **{len(forbid)} / {len(crates)}** "
        f"({', '.join(f'`{c}`' for c in forbid)})"
    )
    lines.append("")

    lines.append("## 2. Per-crate status\n")
    lines.append("| Crate | unsafe blocks | unsafe fn | unsafe impl | extern \"C\" | `unsafe_code` lint |")
    lines.append("|---|---|---|---|---|---|")
    per_crate: dict[str, dict[str, int]] = {}
    for site in sites:
        bucket = per_crate.setdefault(crate_of(site.path), {})
        bucket[site.kind] = bucket.get(site.kind, 0) + 1
    for crate in sorted(set(per_crate) | set(crates)):
        b = per_crate.get(crate, {})
        lines.append(
            f"| `{crate}` | {b.get('unsafe_block', 0)} | {b.get('unsafe_fn', 0)} | "
            f"{b.get('unsafe_impl', 0)} | {b.get('extern_c', 0)} | "
            f"{crates.get(crate, 'none')} |"
        )
    lines.append("")

    lines.append("## 3. Per-site records\n")
    lines.append("| Site | Class | Disposition | Reviewer note |")
    lines.append("|---|---|---|---|")
    for site in sites:
        rec = index.get(site.key(), {})
        note = (rec.get("note") or "*unreviewed*").replace("|", "\\|")
        lines.append(
            f"| `{site.path}:{site.line}` ({site.kind}) | "
            f"{rec.get('class') or '**unreviewed**'} | {rec.get('disposition') or '—'} | {note} |"
        )
    lines.append("")
    return "\n".join(lines)


def write_doc(root: pathlib.Path) -> int:
    path = root / DOC_PATH
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(render_doc(root), encoding="utf-8")
    print(f"wrote {DOC_PATH}")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--summary", action="store_true", help="print per-crate counts")
    group.add_argument("--check", action="store_true", help="CI gate: baseline must match the tree")
    group.add_argument("--emit", action="store_true", help="reconcile the baseline with the tree")
    group.add_argument("--doc", action="store_true", help="regenerate the inventory document")
    parser.add_argument("--update", action="store_true",
                        help="with --emit: also refresh line numbers of reviewed records")
    args = parser.parse_args(argv)
    root = REPO_ROOT
    if args.summary:
        return summary(root)
    if args.check:
        return check(root)
    if args.emit:
        rc = emit(root, args.update)
        if rc == 0:
            rc = write_doc(root)
        return rc
    return write_doc(root)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
