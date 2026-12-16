#!/usr/bin/env python3
"""
Phase 1 Feasibility Spike (THROWAWAY — NOT Phase 3 Compiler Implementation).

Validates ADR-0002: Dual-Surface Syntax (Compact & Pro) lowering to a single
canonical AST/HIR representation with deterministic bidirectional formatting.

Scope:
  - Module declaration (`mod` vs `module`)
  - Visibility (`pub` vs `public`, default private)
  - Function declarations with params, return types, block vs expression body (`= expr`)
  - Local `let` bindings (explicit type annotation vs inferred)
  - `if` / `else` expressions & statements
  - `return` statements vs implicit tail expression normalization
  - Binary `+`, `==`, string/int literals, identifiers, function calls, optional `;`
  - Error propagation postfix `?`

Explicitly OUT of scope (deferred to Phases 2–4):
  - Full Unicode lexing, span/trivia CST preservation, generics, traits,
    pattern matching, ownership annotations, UI blocks, type inference solver.
"""

from __future__ import annotations

import json
import re
import sys
from dataclasses import dataclass
from typing import Any, List, Optional, Tuple


# ---------------------------------------------------------------------------
# 1. Lexer (shared token kinds; Compact/Pro keyword aliases normalized cleanly)
# ---------------------------------------------------------------------------

KEYWORD_ALIASES = {
    "mod": "MOD",
    "module": "MOD",
    "pub": "PUB",
    "public": "PUB",
    "fn": "FN",
    "let": "LET",
    "if": "IF",
    "else": "ELSE",
    "return": "RET",
    "ret": "RET",
}

TOKEN_SPEC = [
    ("WS", r"[ \t\r]+"),
    ("NL", r"\n"),
    ("COMMENT", r"//[^\n]*"),
    ("EQEQ", r"=="),
    ("ARROW", r"->"),
    ("STR", r'"(?:[^"\\]|\\.)*"'),
    ("INT", r"[0-9]+"),
    ("IDENT", r"[A-Za-z_][A-Za-z0-9_]*"),
    ("OP", r"[+\-*/<>=?;:,.(){}]"),
]
MASTER_RE = re.compile("|".join(f"(?P<{k}>{v})" for k, v in TOKEN_SPEC))


@dataclass(frozen=True)
class Token:
    kind: str
    value: str
    line: int
    col: int


def tokenize(source: str) -> List[Token]:
    tokens: List[Token] = []
    line = 1
    line_start = 0
    for m in MASTER_RE.finditer(source):
        kind = m.lastgroup
        assert kind is not None
        text = m.group()
        col = m.start() - line_start + 1
        if kind == "WS" or kind == "COMMENT":
            continue
        if kind == "NL":
            tokens.append(Token("NL", "\\n", line, col))
            line += 1
            line_start = m.end()
            continue
        if kind == "IDENT":
            kw = KEYWORD_ALIASES.get(text)
            if kw is not None:
                tokens.append(Token(kw, text, line, col))
            else:
                tokens.append(Token("IDENT", text, line, col))
            continue
        if kind == "OP":
            tokens.append(Token(text, text, line, col))
            continue
        tokens.append(Token(kind, text, line, col))
    tokens.append(Token("EOF", "", line, 1))
    return tokens


# ---------------------------------------------------------------------------
# 2. Recursive-descent parser -> Single Canonical AST
# ---------------------------------------------------------------------------

class ParseError(Exception):
    pass


class Parser:
    def __init__(self, tokens: List[Token]) -> None:
        self.tokens = tokens
        self.pos = 0

    def peek(self, offset: int = 0) -> Token:
        idx = min(self.pos + offset, len(self.tokens) - 1)
        return self.tokens[idx]

    def skip_newlines(self) -> None:
        while self.peek().kind == "NL":
            self.pos += 1

    def eat(self, kind: str) -> Token:
        tok = self.peek()
        if tok.kind != kind:
            raise ParseError(f"Expected {kind}, got {tok.kind} ({tok.value!r}) at {tok.line}:{tok.col}")
        self.pos += 1
        return tok

    def match(self, kind: str) -> Optional[Token]:
        if self.peek().kind == kind:
            return self.eat(kind)
        return None

    def eat_stmt_end(self) -> None:
        # Either `;`, one or more newlines, or closing brace / EOF.
        if self.peek().kind == ";":
            self.eat(";")
            self.skip_newlines()
            return
        if self.peek().kind == "NL":
            self.skip_newlines()
            return
        if self.peek().kind in ("}", "EOF"):
            return
        tok = self.peek()
        raise ParseError(f"Expected statement terminator, got {tok.kind} at {tok.line}:{tok.col}")

    def parse_module(self) -> dict[str, Any]:
        self.skip_newlines()
        mod_path: Optional[str] = None
        if self.match("MOD"):
            parts = [self.eat("IDENT").value]
            while self.match("."):
                parts.append(self.eat("IDENT").value)
            mod_path = ".".join(parts)
            self.eat_stmt_end()

        items: List[dict[str, Any]] = []
        while True:
            self.skip_newlines()
            if self.peek().kind == "EOF":
                break
            items.append(self.parse_item())
        return {"kind": "Module", "name": mod_path, "items": items}

    def parse_item(self) -> dict[str, Any]:
        pub = self.match("PUB") is not None
        self.eat("FN")
        name = self.eat("IDENT").value
        self.eat("(")
        params: List[dict[str, Any]] = []
        while self.peek().kind != ")":
            pname = self.eat("IDENT").value
            self.eat(":")
            ptype = self.parse_type()
            params.append({"name": pname, "type": ptype})
            if not self.match(","):
                break
        self.eat(")")
        ret_type: Optional[str] = None
        if self.match("ARROW"):
            ret_type = self.parse_type()

        # Both `= expr` (Compact shorthand) and `{ stmts }` lower to identical Block.
        if self.match("="):
            expr = self.parse_expr()
            self.eat_stmt_end()
            body = {"kind": "Block", "stmts": [{"kind": "Return", "expr": expr}]}
        else:
            body = self.parse_block(normalize_tail_return=True)
        return {
            "kind": "Fn",
            "public": pub,
            "name": name,
            "params": params,
            "return_type": ret_type,
            "body": body,
        }

    def parse_type(self) -> str:
        base = self.eat("IDENT").value
        if self.match("<"):
            args = [self.parse_type()]
            while self.match(","):
                args.append(self.parse_type())
            self.eat(">")
            return f"{base}<{', '.join(args)}>"
        return base

    def parse_block(self, normalize_tail_return: bool = False) -> dict[str, Any]:
        self.eat("{")
        self.skip_newlines()
        stmts: List[dict[str, Any]] = []
        while self.peek().kind != "}":
            stmts.append(self.parse_stmt())
            self.skip_newlines()
        self.eat("}")
        if normalize_tail_return and stmts and stmts[-1]["kind"] == "ExprStmt":
            last_expr = stmts.pop()["expr"]
            stmts.append({"kind": "Return", "expr": last_expr})
        return {"kind": "Block", "stmts": stmts}

    def parse_stmt(self) -> dict[str, Any]:
        tok = self.peek()
        if tok.kind == "LET":
            self.eat("LET")
            name = self.eat("IDENT").value
            ty: Optional[str] = None
            if self.match(":"):
                ty = self.parse_type()
            self.eat("=")
            expr = self.parse_expr()
            self.eat_stmt_end()
            return {"kind": "Let", "name": name, "declared_type": ty, "init": expr}
        if tok.kind == "RET":
            self.eat("RET")
            expr = self.parse_expr()
            self.eat_stmt_end()
            return {"kind": "Return", "expr": expr}
        if tok.kind == "IF":
            self.eat("IF")
            cond = self.parse_expr()
            then_blk = self.parse_block()
            else_blk = None
            if self.match("ELSE"):
                else_blk = self.parse_block()
            self.skip_newlines()
            return {"kind": "If", "cond": cond, "then": then_blk, "else": else_blk}
        expr = self.parse_expr()
        self.eat_stmt_end()
        return {"kind": "ExprStmt", "expr": expr}

    def parse_expr(self) -> dict[str, Any]:
        return self.parse_eq()

    def parse_eq(self) -> dict[str, Any]:
        node = self.parse_add()
        while self.match("EQEQ"):
            rhs = self.parse_add()
            node = {"kind": "BinOp", "op": "==", "left": node, "right": rhs}
        return node

    def parse_add(self) -> dict[str, Any]:
        node = self.parse_postfix()
        while self.peek().kind in ("+", "-"):
            op = self.eat(self.peek().kind).value
            rhs = self.parse_postfix()
            node = {"kind": "BinOp", "op": op, "left": node, "right": rhs}
        return node

    def parse_postfix(self) -> dict[str, Any]:
        node = self.parse_primary()
        while True:
            if self.match("("):
                args: List[dict[str, Any]] = []
                while self.peek().kind != ")":
                    args.append(self.parse_expr())
                    if not self.match(","):
                        break
                self.eat(")")
                node = {"kind": "Call", "callee": node, "args": args}
            elif self.match("?"):
                node = {"kind": "Try", "expr": node}
            else:
                break
        return node

    def parse_primary(self) -> dict[str, Any]:
        tok = self.peek()
        if tok.kind == "INT":
            self.eat("INT")
            return {"kind": "Int", "value": int(tok.value)}
        if tok.kind == "STR":
            self.eat("STR")
            return {"kind": "Str", "value": json.loads(tok.value)}
        if tok.kind == "IDENT":
            self.eat("IDENT")
            return {"kind": "Ident", "name": tok.value}
        if self.match("("):
            expr = self.parse_expr()
            self.eat(")")
            return expr
        raise ParseError(f"Unexpected token {tok.kind} ({tok.value!r}) at {tok.line}:{tok.col}")


# ---------------------------------------------------------------------------
# 3. Simulated trivial type inference strip (demonstrates semantic equivalence)
# ---------------------------------------------------------------------------

def infer_simple_type(expr: dict[str, Any]) -> Optional[str]:
    if expr["kind"] == "Str":
        return "str"
    if expr["kind"] == "Int":
        return "i64"
    return None


def erase_surface_annotations(ast: dict[str, Any]) -> dict[str, Any]:
    """Normalize local type annotations when trivially inferred to prove HIR identity."""
    def norm(node: Any) -> Any:
        if isinstance(node, list):
            return [norm(x) for x in node]
        if not isinstance(node, dict):
            return node
        out = {k: norm(v) for k, v in node.items()}
        if out.get("kind") == "Let":
            inferred = infer_simple_type(out["init"])
            if out["declared_type"] is not None:
                if inferred is not None and out["declared_type"] != inferred:
                    raise TypeError(f"Type mismatch on {out['name']}: {out['declared_type']} vs {inferred}")
                out["resolved_type"] = out["declared_type"]
            else:
                out["resolved_type"] = inferred
            del out["declared_type"]
        return out
    return norm(ast)


# ---------------------------------------------------------------------------
# 4. Canonical Bidirectional Formatter (`compact` vs `pro`)
# ---------------------------------------------------------------------------

def fmt_expr(e: dict[str, Any]) -> str:
    k = e["kind"]
    if k == "Int":
        return str(e["value"])
    if k == "Str":
        return json.dumps(e["value"])
    if k == "Ident":
        return e["name"]
    if k == "BinOp":
        return f"{fmt_expr(e['left'])} {e['op']} {fmt_expr(e['right'])}"
    if k == "Call":
        args = ", ".join(fmt_expr(a) for a in e["args"])
        return f"{fmt_expr(e['callee'])}({args})"
    if k == "Try":
        return f"{fmt_expr(e['expr'])}?"
    raise ValueError(f"Unknown expr kind: {k}")


def fmt_module(hir: dict[str, Any], surface: str) -> str:
    assert surface in ("compact", "pro")
    lines: List[str] = []
    if hir["name"]:
        if surface == "compact":
            lines.append(f"mod {hir['name']}")
        else:
            lines.append(f"module {hir['name']};")
        lines.append("")

    for item in hir["items"]:
        vis = ("pub " if surface == "compact" else "public ") if item["public"] else ""
        params = ", ".join(f"{p['name']}: {p['type']}" for p in item["params"])
        ret = f" -> {item['return_type']}" if item["return_type"] else ""
        stmts = item["body"]["stmts"]
        if surface == "compact" and len(stmts) == 1 and stmts[0]["kind"] == "Return":
            lines.append(f"{vis}fn {item['name']}({params}){ret} = {fmt_expr(stmts[0]['expr'])}")
        else:
            lines.append(f"{vis}fn {item['name']}({params}){ret} {{")
            for idx, st in enumerate(stmts):
                is_last = idx == len(stmts) - 1
                lines.extend(fmt_stmt(st, surface, is_last_in_fn=is_last))
            lines.append("}")
        lines.append("")
    return "\n".join(lines).rstrip() + "\n"


def fmt_stmt(st: dict[str, Any], surface: str, is_last_in_fn: bool = False, indent: int = 4) -> List[str]:
    pad = " " * indent
    semi = ";" if surface == "pro" else ""
    k = st["kind"]
    if k == "Let":
        ty_ann = f": {st['resolved_type']}" if (surface == "pro" and st.get("resolved_type")) else ""
        return [f"{pad}let {st['name']}{ty_ann} = {fmt_expr(st['init'])}{semi}"]
    if k == "Return":
        if surface == "compact" and is_last_in_fn:
            return [f"{pad}{fmt_expr(st['expr'])}"]
        return [f"{pad}return {fmt_expr(st['expr'])}{semi}"]
    if k == "If":
        out = [f"{pad}if {fmt_expr(st['cond'])} {{"]
        for sub in st["then"]["stmts"]:
            out.extend(fmt_stmt(sub, surface, indent=indent + 4))
        if st["else"]:
            out.append(f"{pad}}} else {{")
            for sub in st["else"]["stmts"]:
                out.extend(fmt_stmt(sub, surface, indent=indent + 4))
        out.append(f"{pad}}}")
        return out
    if k == "ExprStmt":
        return [f"{pad}{fmt_expr(st['expr'])}{semi}"]
    raise ValueError(f"Unknown stmt kind: {k}")


# ---------------------------------------------------------------------------
# 5. Self-test: Prove AST/HIR isomorphism and round-trip idempotence
# ---------------------------------------------------------------------------

PRO_SAMPLE = """\
module app.math;

public fn add(left: i64, right: i64) -> i64 {
    return left + right;
}

public fn greet(name: str) -> Result<str, Error> {
    let prefix: str = "hello, ";
    if name == "" {
        return Err("empty");
    }
    return Ok(prefix + check(name)?);
}
"""

COMPACT_SAMPLE = """\
mod app.math

pub fn add(left: i64, right: i64) -> i64 = left + right

pub fn greet(name: str) -> Result<str, Error> {
    let prefix = "hello, "
    if name == "" {
        return Err("empty")
    }
    Ok(prefix + check(name)?)
}
"""


def parse_to_hir(src: str) -> Tuple[dict[str, Any], str]:
    ast = Parser(tokenize(src)).parse_module()
    hir = erase_surface_annotations(ast)
    return hir, json.dumps(hir, sort_keys=True, indent=2)


def main() -> int:
    hir_pro, json_pro = parse_to_hir(PRO_SAMPLE)
    hir_cmp, json_cmp = parse_to_hir(COMPACT_SAMPLE)

    assert json_pro == json_cmp, f"HIR mismatch!\nPRO:\n{json_pro}\nCOMPACT:\n{json_cmp}"

    # Round-trip checks: Compact -> Pro -> HIR, Pro -> Compact -> HIR
    pro_from_cmp = fmt_module(hir_cmp, "pro")
    cmp_from_pro = fmt_module(hir_pro, "compact")

    _, json_pro_rt = parse_to_hir(pro_from_cmp)
    _, json_cmp_rt = parse_to_hir(cmp_from_pro)

    assert json_pro_rt == json_pro, "Pro round-trip drifted!"
    assert json_cmp_rt == json_cmp, "Compact round-trip drifted!"

    # Also verify Compact token count vs Pro token count (excluding NL/EOF)
    pro_toks = [t for t in tokenize(PRO_SAMPLE) if t.kind not in ("NL", "EOF")]
    cmp_toks = [t for t in tokenize(COMPACT_SAMPLE) if t.kind not in ("NL", "EOF")]

    print("PASS: Compact and Pro parsed to byte-identical canonical HIR JSON.")
    print(f"PASS: Bidirectional round-trip formatting preserved canonical HIR.")
    print(f"Lexical tokens (excl. NL/EOF): Pro={len(pro_toks)}, Compact={len(cmp_toks)} "
          f"({(1 - len(cmp_toks)/len(pro_toks))*100:.1f}% fewer tokens)")
    print(f"Characters: Pro={len(PRO_SAMPLE)}, Compact={len(COMPACT_SAMPLE)} "
          f"({(1 - len(COMPACT_SAMPLE)/len(PRO_SAMPLE))*100:.1f}% fewer chars)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
