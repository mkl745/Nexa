# Nexa AST Specification — Phase 03

## Validity model

`Program` is the root. It records a file span, ordered `Item`s, and `recovered`. A tree with `recovered = true` is an editor/preview tree, not a valid program. Error nodes are explicit and never silently replaced by a guessed declaration or expression.

All owned syntax nodes carry a `Span` and parser-created expression/block/statement/item nodes carry a local monotonic `NodeId`. Spans include source delimiters where the node owns them. AST equality used by future Compact/Pro equivalence tests must ignore spans, trivia, and node IDs but must compare all semantic shape and raw literal spellings.

## Node families

- `ItemKind`: function, struct, enum, trait, impl, type alias, const, module, use, extern, error.
- `FunctionBody`: braced block or Compact expression body; trait signatures have no body.
- `ConstDecl`: name and optional type, with an optional initializer; associated-constant signatures intentionally have no initializer rather than an artificial error expression. Trait/impl member modifiers and attributes remain on the declaration node; top-level modifiers remain on `Item`.
- `StmtKind`: let, local const, defer, expression, error.
- `ExprKind`: literals, paths, tuple/array/struct construction, calls/index/field, await/try/cast, unary/binary/assignment/range, blocks, conditionals, match, loops, return/break/continue, closures, optionally-move async blocks, unsafe blocks, error.
- `TypeKind`: never/path/reference/pointer/function/tuple/array/slice/error.
- `PatternKind`: wildcard/binding/literal/tuple/path/struct/or/error.

Paths and generic arguments remain structural AST data; this phase does not assign `DefId`s or resolve nominal identity. `Literal` keeps the original token spelling; decoding and numeric typing belong to semantic analysis.

## Invariants

1. Child spans are contained in their parent span except synthetic recovery spans, which are zero-width at the current source position.
2. Lists preserve source order and do not contain separator tokens.
3. A function parameter always has a parsed type; a missing type is represented by `TypeKind::Error` and a diagnostic, never by an inferred placeholder.
4. A Compact omitted return type is `None`; this means “semantic inference is permitted later,” not unit return.
5. A block has zero or more statements and at most one tail expression. A semicolon-terminated expression is a statement, never a tail.
6. `StructExprField::shorthand` records source notation while its value is an explicit path node, allowing canonical formatting without changing meaning.
7. `PathKind`/type nodes do not perform name lookup. No unsupported grammar is converted into an `Error` node without a diagnostic.
8. Formatter input must have `recovered = false`; recovered trees are not valid compilation inputs.

## Traversal and inspection

The public enums give stable exhaustive node kinds for visitors. `Debug` output is deterministic because all vectors preserve source order and no hash maps are used. `nexa tokens` displays token kind, byte range, and exact lexeme. `nexa parse` displays the AST including spans and node IDs. `nexa fmt` emits canonical source only for non-recovered trees.
