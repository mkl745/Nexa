//! Context-efficient output budgets, deterministic sorting, pagination
//! cursors, and safe truncation (`AGENT_API.md` §5.2, ADR-0041 §2).

use crate::json::Json;

/// Default maximum response payload size (`256 KiB`, `AGENT_API.md` §2.3).
pub const DEFAULT_MAX_BYTES: usize = 256 * 1024;

/// Hard upper cap on `max_bytes` (`4 MiB`, `AGENT_API.md` §2.3).
pub const HARD_MAX_BYTES: usize = 4 * 1024 * 1024;

/// Context-budget limits and pagination options parsed from request `params`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Budget {
    /// Maximum canonical JSON response bytes (defaults to `256 KiB`, clamped to
    /// `1..=4 MiB`).
    pub max_bytes: usize,
    /// Optional maximum array item count requested by caller.
    pub max_items: Option<usize>,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            max_bytes: DEFAULT_MAX_BYTES,
            max_items: None,
        }
    }
}

impl Budget {
    /// Resolves effective `max_bytes` clamped within `1..=HARD_MAX_BYTES`.
    #[must_use]
    pub const fn effective_max_bytes(self) -> usize {
        if self.max_bytes == 0 {
            DEFAULT_MAX_BYTES
        } else if self.max_bytes > HARD_MAX_BYTES {
            HARD_MAX_BYTES
        } else {
            self.max_bytes
        }
    }

    /// Resolves effective item limit given a method default and hard ceiling.
    #[must_use]
    pub fn effective_item_limit(self, default_limit: usize, hard_cap: usize) -> usize {
        let requested = self.max_items.unwrap_or(default_limit);
        requested.min(hard_cap)
    }
}

/// Deterministic truncation metadata emitted both on the envelope (when
/// truncated) and in paginated list responses (`AGENT_API.md` §5.2 #3).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TruncationMeta {
    /// Whether the output was truncated.
    pub truncated: bool,
    /// `"max_items"` or `"max_bytes"` when truncated.
    pub reason: Option<&'static str>,
    /// Total number of items available before truncation.
    pub total_available: usize,
    /// Number of items actually included in `items`.
    pub returned_count: usize,
    /// Opaque deterministic cursor when truncated by item count.
    pub next_cursor: Option<String>,
    /// Concrete guidance explaining how to narrow the query.
    pub refinement_hint: Option<String>,
}

impl TruncationMeta {
    /// Non-truncated metadata for a complete list of `count` items.
    #[must_use]
    pub fn complete(count: usize) -> Self {
        Self {
            truncated: false,
            reason: None,
            total_available: count,
            returned_count: count,
            next_cursor: None,
            refinement_hint: None,
        }
    }

    /// Converts truncation metadata to deterministic JSON object entries.
    #[must_use]
    pub fn to_json_entries(&self) -> Vec<(&'static str, Json)> {
        let mut entries = vec![
            ("truncated", Json::bool(self.truncated)),
            ("total_available", Json::uint(self.total_available as u64)),
            ("returned_count", Json::uint(self.returned_count as u64)),
        ];
        if let Some(r) = self.reason {
            entries.push(("truncation_reason", Json::str(r)));
        }
        if let Some(c) = &self.next_cursor {
            entries.push(("next_cursor", Json::str(c.as_str())));
        }
        if let Some(h) = &self.refinement_hint {
            entries.push(("refinement_hint", Json::str(h.as_str())));
        }
        entries
    }
}

/// Computes a deterministic opaque pagination cursor anchored to a query scope
/// fingerprint and the next item index.
#[must_use]
pub fn make_cursor(scope_key: &str, next_offset: usize) -> String {
    let digest = nexa_codegen::sha256::hex(scope_key.as_bytes());
    let short = &digest[..12];
    format!("cur:{short}:{next_offset}")
}

/// Parses an opaque cursor produced by [`make_cursor`], verifying it matches
/// `scope_key` and returning the starting offset.
pub fn parse_cursor(cursor: &str, scope_key: &str) -> Result<usize, String> {
    let digest = nexa_codegen::sha256::hex(scope_key.as_bytes());
    let expected_prefix = format!("cur:{}:", &digest[..12]);
    let Some(rest) = cursor.strip_prefix(&expected_prefix) else {
        return Err(format!(
            "cursor `{cursor}` does not match this query scope; omit cursor to restart"
        ));
    };
    rest.parse::<usize>()
        .map_err(|_| format!("malformed cursor `{cursor}`"))
}

/// Parameters governing deterministic array truncation and pagination.
#[derive(Clone, Copy, Debug)]
pub struct ArrayBudgetSpec<'a> {
    /// Maximum items allowed in this slice.
    pub item_limit: usize,
    /// Starting offset decoded from `cursor` (0 when omitted).
    pub cursor_offset: usize,
    /// Stable scope key bound into generated pagination cursors.
    pub cursor_scope: &'a str,
    /// Caller `max_bytes` budget.
    pub max_bytes: usize,
    /// Conservative bytes reserved for the outer JSON-RPC envelope.
    pub envelope_overhead_bytes: usize,
    /// Conservative bytes reserved for sibling fields in `data`.
    pub base_data_overhead_bytes: usize,
    /// Actionable refinement hint included when truncated.
    pub refinement_hint: &'a str,
}

/// Applies deterministic pagination (`cursor_offset` + `item_limit`) and
/// byte-budget (`max_bytes`) truncation to a pre-sorted slice of JSON items.
///
/// Each element in `items` MUST already be deterministically sorted by its
/// canonical key BEFORE calling this function (`AGENT_API.md` §5.2 #1).
pub fn truncate_json_array(
    items: Vec<Json>,
    spec: ArrayBudgetSpec<'_>,
) -> (Vec<Json>, TruncationMeta) {
    let ArrayBudgetSpec {
        item_limit,
        cursor_offset,
        cursor_scope,
        max_bytes,
        envelope_overhead_bytes,
        base_data_overhead_bytes,
        refinement_hint,
    } = spec;
    let total_available = items.len();
    let start = cursor_offset.min(total_available);
    let remaining = &items[start..];
    let item_capped = remaining.len() > item_limit;
    let slice_end = remaining.len().min(item_limit);

    // Conservative per-item byte accumulation including commas and overhead.
    let effective_budget =
        max_bytes.saturating_sub(envelope_overhead_bytes + base_data_overhead_bytes + 128);

    let mut kept = Vec::new();
    let mut used_bytes = 0usize;
    let mut byte_truncated = false;

    for item in &remaining[..slice_end] {
        let serialized_len = item.to_canonical_string().len() + 1;
        if !kept.is_empty() && used_bytes + serialized_len > effective_budget {
            byte_truncated = true;
            break;
        }
        kept.push(item.clone());
        used_bytes += serialized_len;
    }

    let returned_count = kept.len();
    let next_offset = start + returned_count;
    let truncated_by_items = item_capped && !byte_truncated;
    let truncated = truncated_by_items || byte_truncated;

    let (reason, next_cursor, hint) = if byte_truncated {
        (
            Some("max_bytes"),
            None,
            Some(format!(
                "response reached max_bytes={max_bytes}; {refinement_hint}"
            )),
        )
    } else if truncated_by_items {
        (
            Some("max_items"),
            Some(make_cursor(cursor_scope, next_offset)),
            Some(format!(
                "showing {returned_count} of {total_available} items; pass next_cursor or {refinement_hint}"
            )),
        )
    } else {
        (None, None, None)
    };

    (
        kept,
        TruncationMeta {
            truncated,
            reason,
            total_available,
            returned_count,
            next_cursor,
            refinement_hint: hint,
        },
    )
}

/// Result of truncating text line-by-line without splitting mid-UTF-8,
/// mid-line, or mid-token (`AGENT_API.md` §5.2 #2).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LineTruncation {
    /// Retained UTF-8 text.
    pub text: String,
    /// End line actually included (1-based inclusive).
    pub end_line: usize,
    /// Whether lines were dropped due to `max_bytes`.
    pub truncated: bool,
    /// Number of lines omitted.
    pub omitted_lines: usize,
}

/// Truncates numbered source lines to fit within `max_bytes`, never cutting a
/// line in half (`AGENT_API.md` §5.2 #2).
#[must_use]
pub fn truncate_source_lines(
    lines: &[(usize, String)],
    max_bytes: usize,
    start_line: usize,
) -> LineTruncation {
    let mut out = String::new();
    let mut last_line = start_line.saturating_sub(1);
    let mut omitted = 0usize;

    for (idx, (line_no, text)) in lines.iter().enumerate() {
        let line_bytes = text.len() + usize::from(!out.is_empty());
        if !out.is_empty() && out.len() + line_bytes > max_bytes {
            omitted = lines.len() - idx;
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        // If even a single line exceeds max_bytes, still avoid mid-UTF-8 split
        // and keep valid UTF-8 bounded at char boundary (or whole first line if empty).
        if out.is_empty() && text.len() > max_bytes && max_bytes >= 4 {
            let mut end = max_bytes.min(text.len());
            while end > 0 && !text.is_char_boundary(end) {
                end -= 1;
            }
            out.push_str(&text[..end]);
            last_line = *line_no;
            omitted = lines.len() - idx - 1;
            if idx + 1 < lines.len() || end < text.len() {
                break;
            }
        } else {
            out.push_str(text);
            last_line = *line_no;
        }
    }

    LineTruncation {
        text: out,
        end_line: last_line.max(start_line),
        truncated: omitted > 0,
        omitted_lines: omitted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_round_trips_and_rejects_scope_mismatch() {
        let c = make_cursor("scope:a", 25);
        assert_eq!(parse_cursor(&c, "scope:a"), Ok(25));
        assert!(parse_cursor(&c, "scope:b").is_err());
        assert!(parse_cursor("bad", "scope:a").is_err());
    }

    #[test]
    fn array_truncation_enforces_max_items_and_max_bytes() {
        let items: Vec<Json> = (0..10)
            .map(|i| {
                Json::object([
                    ("idx", Json::int(i)),
                    ("name", Json::str(format!("sym_{i}"))),
                ])
            })
            .collect();

        let (kept, meta) = truncate_json_array(
            items.clone(),
            ArrayBudgetSpec {
                item_limit: 3,
                cursor_offset: 0,
                cursor_scope: "syms",
                max_bytes: 262_144,
                envelope_overhead_bytes: 512,
                base_data_overhead_bytes: 256,
                refinement_hint: "narrow with scope_path",
            },
        );
        assert_eq!(kept.len(), 3);
        assert!(meta.truncated);
        assert_eq!(meta.reason, Some("max_items"));
        assert_eq!(meta.total_available, 10);
        assert_eq!(meta.returned_count, 3);
        let next = meta.next_cursor.expect("cursor");
        assert_eq!(parse_cursor(&next, "syms"), Ok(3));

        // Now test tight max_bytes budget.
        let big_items: Vec<Json> = (0..20)
            .map(|i| Json::object([("k", Json::str(format!("{i}:{}", "x".repeat(80))))]))
            .collect();
        let (kept_b, meta_b) = truncate_json_array(
            big_items,
            ArrayBudgetSpec {
                item_limit: 20,
                cursor_offset: 0,
                cursor_scope: "big",
                max_bytes: 1200,
                envelope_overhead_bytes: 200,
                base_data_overhead_bytes: 100,
                refinement_hint: "reduce max_symbols",
            },
        );
        assert!(kept_b.len() < 20);
        assert!(meta_b.truncated);
        assert_eq!(meta_b.reason, Some("max_bytes"));
        assert!(meta_b.next_cursor.is_none());
    }

    #[test]
    fn line_truncation_never_splits_mid_line() {
        let lines = vec![
            (1, "fn a() -> I32 = 1".to_string()),
            (2, "fn b() -> I32 = 2".to_string()),
            (3, "fn c() -> I32 = 3".to_string()),
        ];
        let t = truncate_source_lines(&lines, 36, 1);
        assert!(t.truncated);
        assert_eq!(t.text, "fn a() -> I32 = 1\nfn b() -> I32 = 2");
        assert_eq!(t.end_line, 2);
        assert_eq!(t.omitted_lines, 1);
    }
}
