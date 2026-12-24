# ADR-0030: Narrow Freeze Exception — Clippy `-D warnings` Remediation in Frozen Front-End Crates

- **Status:** Accepted (implemented in Hygiene Fix 2)
- **Date:** 2026-12-19
- **Related:** PROJECT_AUDIT F-04 / HYGIENE_FIX_REPORT.md §F-04 (frozen
  remainder `BLOCKED`); ADR-0022 (precedent: recorded narrow HIR exception);
  the Permanent Project Contract Part I (frozen stages; honesty rules)
- **Resolves:** how the workspace `cargo clippy --workspace --all-targets
  -- -D warnings` gate can go green while the front-end freeze on
  `nexa-parser`, `nexa-sema`, and HIR lowering (`nexa-hir`) is in force
- **Does not resolve:** the freeze itself (stays in force for everything
  outside this exception); the F-04b carry-over (Box-ing the five
  `large_enum_variant` payloads in `nexa-ast` once the freeze lifts);
  any other lint or behavior change in frozen crates
- **Evidence:** `reports/HYGIENE_FIX_2_REPORT.md`; per-crate clippy logs
  recorded there

## Context

The hygiene audit (F-04) found clippy `-D warnings` red across the workspace.
All non-frozen crates were cleaned in Hygiene Fix 1; **7 lints remained in
frozen code** and were recorded as a `BLOCKED` gap with minimal fix plans. The
owner has now approved a **narrow freeze exception limited to exactly those 7
lints** ("HYGIENE FIX 2"), with two hard constraints: no semantic change, and
no reformat of frozen files.

None of the 7 are `large_enum_variant` (those were the five `nexa-ast` enums,
already handled by documented allows in Hygiene Fix 1); they are one
`collapsible_if`, one dead `const`, one `type_complexity`, one `let_and_return`,
two `while_let_loop`, and one `too_many_arguments` — so the "box the offending
variants" fix shape does not apply; each lint gets its equivalent minimal,
behavior-identical fix as recorded below.

## Decision

The freeze is lifted **only** for the following mechanical edits (one commit,
`reports/HYGIENE_FIX_2_REPORT.md` §1):

| # | Site | Lint | Fix |
|---|---|---|---|
| 1 | `compiler/nexa-parser/tests/ui_pro.rs:649` | `collapsible_if` | merge the nested `if let` into the `else if` branch as a let-chain |
| 2 | `compiler/nexa-sema/src/diag_codes.rs:123` | dead code | delete the unused `W1002` const + its doc line (referenced nowhere; the code string may be reintroduced when its check lands) |
| 3 | `compiler/nexa-sema/src/builtins.rs:2140` | `type_complexity` | introduce fn-local row aliases `PropRow`/`ElementRow` for the element registration table |
| 4 | `compiler/nexa-sema/src/check/ui.rs:366` | `while_let_loop` | mechanical `loop { match … }` → `while let` rewrite |
| 5 | `compiler/nexa-hir/src/lower.rs:656` | `let_and_return` | return the constructed `HirExpr` directly instead of via a binding |
| 6 | `compiler/nexa-hir/src/lower.rs:951` | `too_many_arguments` (9/7) | drop the unused `&self` and group `(receiver, receiver_mode)` into one pair parameter; the built `HirExpr` is byte-identical |
| 7 | `compiler/nexa-hir/src/lower.rs:1899` | `while_let_loop` | mechanical `loop { match … }` → `while let` rewrite |

Everything else in frozen code remains frozen: no reformatting (the pre-existing
rustfmt drift in these crates is untouched and is excluded from the fmt gate by
policy — see `docs/release/KNOWN_LIMITATIONS.md`), no lint allows, no behavior
change.

## Consequences

- `cargo clippy --workspace --all-targets -- -D warnings` exits 0 (verified on
  Rust 1.97.0 locally and in CI); the gate is genuinely green, not waived.
- #6 changes a private helper's signature and its four in-file call sites
  (verified behavior-identical construction); this is the largest of the seven
  diffs and the reason the exception is recorded as an ADR rather than a note.
- Any future lint appearing in frozen code is again `BLOCKED` under the normal
  freeze rule; this ADR does not extend to it.
- When the freeze lifts, the F-04b Box-ing plan for `nexa-ast` proceeds and the
  five documented `#[allow(clippy::large_enum_variant)]` attributes can be
  removed (HYGIENE_FIX_REPORT.md §F-04).
