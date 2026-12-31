#!/usr/bin/env python3
"""Unit tests for `tools/security/unsafe_inventory.py` (Phase 12D).

Run with ``python3 tools/security/test_unsafe_inventory.py`` (stdlib only, no
pytest). CI runs this before the inventory gate.

The scanner is the thing that must not lie: it decides whether a code base with
87 reviewed `unsafe` sites has 87 or 105. These tests pin down the cases where
naive textual matching over-counts (comments, doc text, string fixtures, raw
strings) and the case the mask exists for (`extern "C"`, whose literal is
blanked like every other string).
"""

from __future__ import annotations

import pathlib
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import unsafe_inventory as ui  # noqa: E402


class StripTest(unittest.TestCase):
    def test_line_comments_are_blanked(self) -> None:
        code = ui.strip_noncode("// unsafe { }\nlet x = 1;\n")
        self.assertNotIn("unsafe", code)
        self.assertIn("let x = 1;", code)

    def test_block_comments_nest_and_keep_line_numbers(self) -> None:
        src = "/* outer /* inner */ still comment unsafe { } */\nfn real() {}\n"
        code = ui.strip_noncode(src)
        self.assertNotIn("unsafe", code)
        self.assertIn("fn real()", code)
        self.assertEqual(src.count("\n"), code.count("\n"))

    def test_string_literal_contents_are_blanked(self) -> None:
        src = 'let msg = "wrap it in an `unsafe { ... }` block";\n'
        code = ui.strip_noncode(src)
        self.assertNotIn("unsafe", code)
        self.assertIn("let msg =", code)

    def test_raw_and_byte_strings_are_blanked(self) -> None:
        src = 'let a = r#"unsafe { x }"#;\nlet b = br"unsafe";\n'
        code = ui.strip_noncode(src)
        self.assertNotIn("unsafe", code)

    def test_char_literal_vs_lifetime(self) -> None:
        src = "fn f<'a>(x: &'a str) -> char { '\\'' }\nunsafe { g() }\n"
        code = ui.strip_noncode(src)
        self.assertIn("<'a>", code)          # lifetime survives
        self.assertNotIn("'\\''", code)      # char literal blanked
        self.assertIn("unsafe { g() }", code)


class ScanTest(unittest.TestCase):
    def kinds(self, src: str) -> list[str]:
        return [s.kind for s in ui.scan_file("crate/src/lib.rs", src)]

    def test_counts_real_sites(self) -> None:
        src = (
            "unsafe fn a() {}\n"
            "unsafe impl Send for X {}\n"
            "unsafe extern \"C\" {\n    fn c();\n}\n"
            "fn b() { unsafe { a() } }\n"
        )
        self.assertEqual(
            sorted(self.kinds(src)),
            sorted(["unsafe_fn", "unsafe_impl", "extern_c", "unsafe_block"]),
        )

    def test_extern_c_inside_a_string_is_not_a_site(self) -> None:
        src = 'let s = "extern \\"C\\" { fn c(); }";\n'
        self.assertEqual(self.kinds(src), [])

    def test_fn_pointer_type_is_not_an_unsafe_fn(self) -> None:
        src = 'pub type D = Option<unsafe extern "C" fn(*mut c_void)>;\n'
        self.assertEqual(sorted(self.kinds(src)), ["extern_c", "fn_ptr_type"])

    def test_line_numbers_are_one_based_and_exact(self) -> None:
        src = "fn a() {}\nfn b() { unsafe { a() } }\n"
        sites = ui.scan_file("crate/src/lib.rs", src)
        self.assertEqual([(s.line, s.kind) for s in sites], [(2, "unsafe_block")])


class CheckTest(unittest.TestCase):
    """`--check` semantics on a synthetic tree (no repository state involved)."""

    def setUp(self) -> None:
        import tempfile

        self._tmp = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self._tmp.name)
        (self.root / "compiler" / "demo" / "src").mkdir(parents=True)
        (self.root / "Cargo.toml").write_text('members = ["compiler/demo"]\n', encoding="utf-8")
        self.src = self.root / "compiler" / "demo" / "src" / "lib.rs"
        self.src.write_text("#![forbid(unsafe_code)]\npub fn f() {}\n", encoding="utf-8")

    def refresh_doc(self) -> None:
        """Keep the generated document in sync so the doc-drift check is quiet."""
        ui.write_doc(self.root)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def baseline_path(self) -> pathlib.Path:
        return self.root / ui.BASELINE_PATH

    def write_baseline(self, sites: list[dict], crates: dict[str, str]) -> None:
        import json

        self.baseline_path().parent.mkdir(parents=True, exist_ok=True)
        self.baseline_path().write_text(
            json.dumps({"schema": "nexa.unsafe-inventory/v1", "sites": sites, "crates": crates}),
            encoding="utf-8",
        )
        # The gate also verifies the generated document, so refresh it last.
        self.refresh_doc()

    def test_clean_tree_passes(self) -> None:
        self.write_baseline([], {"compiler/demo": "forbid"})
        self.assertEqual(ui.check(self.root), 0)

    def test_new_unowned_unsafe_site_fails(self) -> None:
        self.src.write_text("#![forbid(unsafe_code)]\npub fn f() { unsafe { g() } }\n", encoding="utf-8")
        self.write_baseline([], {"compiler/demo": "forbid"})
        self.assertEqual(ui.check(self.root), 1)

    def test_unclassified_site_fails(self) -> None:
        self.src.write_text("pub fn f() { unsafe { g() } }\n", encoding="utf-8")
        self.write_baseline(
            [{"path": "compiler/demo/src/lib.rs", "line": 1, "kind": "unsafe_block",
              "class": None, "disposition": None, "note": None}],
            {"compiler/demo": "none"},
        )
        self.assertEqual(ui.check(self.root), 1)

    def test_stale_record_fails(self) -> None:
        self.write_baseline(
            [{"path": "compiler/demo/src/lib.rs", "line": 9, "kind": "unsafe_block",
              "class": "justified", "disposition": "accepted", "note": "gone"}],
            {"compiler/demo": "forbid"},
        )
        self.assertEqual(ui.check(self.root), 1)

    def test_lint_status_drift_fails(self) -> None:
        self.write_baseline([], {"compiler/demo": "none"})  # tree says `forbid`
        self.assertEqual(ui.check(self.root), 1)

    def test_stale_generated_document_fails(self) -> None:
        self.write_baseline([], {"compiler/demo": "forbid"})
        (self.root / ui.DOC_PATH).write_text("stale\n", encoding="utf-8")
        self.assertEqual(ui.check(self.root), 1)

    def test_missing_generated_document_fails(self) -> None:
        self.write_baseline([], {"compiler/demo": "forbid"})
        (self.root / ui.DOC_PATH).unlink()
        self.assertEqual(ui.check(self.root), 1)

    def test_fully_classified_site_passes(self) -> None:
        self.src.write_text("pub fn f() { unsafe { g() } }\n", encoding="utf-8")
        self.write_baseline(
            [{"path": "compiler/demo/src/lib.rs", "line": 1, "kind": "unsafe_block",
              "class": "justified", "disposition": "accepted", "note": "reviewed"}],
            {"compiler/demo": "none"},
        )
        self.assertEqual(ui.check(self.root), 0)


if __name__ == "__main__":
    unittest.main(verbosity=2)
