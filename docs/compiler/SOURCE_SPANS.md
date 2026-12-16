# Nexa Source Spans — Phase 03

## Coordinate contract

A `Span` is a half-open byte interval `[start_byte, end_byte)` associated with a `FileId`. The source is retained as original UTF-8; offsets are never computed from normalized text. Byte offsets are authoritative for tools, fixes, incremental queries, and serialization.

`SourceFile::line_column` projects a byte offset to one-based `line` and one-based Unicode scalar `column`. Columns count `char`s from the logical line start. They are not byte columns and not terminal/display columns. Tabs therefore occupy one scalar column. An offset in the middle of a UTF-8 scalar is clamped safely for human display; lexer-generated spans always use code-point boundaries.

LF, CRLF, and lone CR each start one next logical line. The CRLF pair remains two source bytes in all spans. EOF is a valid point span at the original byte length. Multi-file diagnostics carry `FileId`; the diagnostic JSON additionally includes the registered path.

## Stable source management

`SourceMap` assigns monotonically increasing `FileId`s. Updating an already registered path preserves its identity and recomputes line starts. A new path gets a new identity. Source paths are not used as a substitute for file identity because editors can rename or overlay files.

`SourceFile::span_text` returns text only for same-file, in-range UTF-8 boundary spans. It returns `None` rather than panicking on a foreign, out-of-range, or split-code-point span.

## Diagnostics and fixes

Diagnostic JSON schema v1 stores `start_byte`/`end_byte` as the stable span and `line`/`column` as a display projection. Fixes reference byte spans and replacement text. A client must verify the pre-image before applying a fix; parser recovery itself is T0 and never writes a virtual insertion to disk.

## Examples

For source `λx\n🙂z`, `λ` occupies bytes 0–2, `x` occupies 2–3, and the second line starts at byte 4. Byte 4 maps to line 2, column 1; byte 8 maps to line 2, column 2. A span for `λ` is `[0,2)`, not `[0,1)`.
