//! Localized UTF-8-safe byte patch engine, LF/CRLF preservation, and verified inverse-patch generation.

use nexa_recovery::codes::{
    AGT_APPROVAL_REQUIRED, AGT_CORE_WRITE_GATED, AGT_INVALID_PROPOSAL, AGT_INVALID_REQUEST,
    AGT_PATH_ESCAPE, AGT_PREIMAGE_MISMATCH, AGT_SECRET_REDACTED, AGT_TIER3_BLOCKED,
    AGT_WRITES_DISABLED,
};

/// `AGENT_API.md` §3.3 stable error code for missing target symbol.
pub const AGT_SYMBOL_NOT_FOUND: &str = "AGT_SYMBOL_NOT_FOUND";

use crate::schema::AppliedEdit;
use crate::source_index::LineEnding;

/// Structured error returned by `nexa-edit` operations and gates.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditError {
    /// Stable `AGT_*` error code (`AGENT_API.md` §3.3).
    pub code: &'static str,
    /// Deterministic human-readable explanation.
    pub message: String,
    /// Optional canonical JSON details payload (e.g., diff hint, gate flags, affected symbols).
    pub details_json: Option<String>,
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for EditError {}

impl EditError {
    /// Invalid request / invalid UTF-8 boundary / invalid identifier / syntax error.
    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self {
            code: AGT_INVALID_REQUEST,
            message: message.into(),
            details_json: None,
        }
    }

    /// Invalid or stale proposal / malformed patch.
    pub fn invalid_proposal(message: impl Into<String>) -> Self {
        Self {
            code: AGT_INVALID_PROPOSAL,
            message: message.into(),
            details_json: None,
        }
    }

    /// Pre-image SHA-256 or expected byte text mismatch.
    pub fn preimage_mismatch(message: impl Into<String>) -> Self {
        Self {
            code: AGT_PREIMAGE_MISMATCH,
            message: message.into(),
            details_json: None,
        }
    }

    /// Pre-image mismatch with structured details (e.g. rollback diff hint).
    pub fn preimage_mismatch_with_details(
        message: impl Into<String>,
        details_json: String,
    ) -> Self {
        Self {
            code: AGT_PREIMAGE_MISMATCH,
            message: message.into(),
            details_json: Some(details_json),
        }
    }

    /// Target symbol not found in workspace.
    pub fn symbol_not_found(message: impl Into<String>) -> Self {
        Self {
            code: AGT_SYMBOL_NOT_FOUND,
            message: message.into(),
            details_json: None,
        }
    }

    /// `ADR-0034` Core ownership/safety fence refusal.
    pub fn core_write_gated(message: impl Into<String>, details_json: Option<String>) -> Self {
        Self {
            code: AGT_CORE_WRITE_GATED,
            message: message.into(),
            details_json,
        }
    }

    /// `ADR-0009` Tier 2 edit missing explicit user approval.
    pub fn approval_required(message: impl Into<String>, details_json: Option<String>) -> Self {
        Self {
            code: AGT_APPROVAL_REQUIRED,
            message: message.into(),
            details_json,
        }
    }

    /// `ADR-0009` Tier 3 behavior-sensitive edit hard-blocked.
    pub fn tier3_blocked(message: impl Into<String>, details_json: Option<String>) -> Self {
        Self {
            code: AGT_TIER3_BLOCKED,
            message: message.into(),
            details_json,
        }
    }

    /// Workspace path containment violation.
    pub fn path_escape(message: impl Into<String>) -> Self {
        Self {
            code: AGT_PATH_ESCAPE,
            message: message.into(),
            details_json: None,
        }
    }

    /// Secret file denylist hit.
    pub fn secret_redacted(message: impl Into<String>) -> Self {
        Self {
            code: AGT_SECRET_REDACTED,
            message: message.into(),
            details_json: None,
        }
    }

    /// Session is read-only (`--allow-writes` not passed).
    pub fn writes_disabled(message: impl Into<String>) -> Self {
        Self {
            code: AGT_WRITES_DISABLED,
            message: message.into(),
            details_json: None,
        }
    }
}

/// A single localized byte-range replacement in a UTF-8 source buffer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BytePatch {
    /// Inclusive UTF-8 byte offset start in original source.
    pub start_byte: usize,
    /// Exclusive UTF-8 byte offset end in original source.
    pub end_byte: usize,
    /// Expected exact original slice `[start_byte..end_byte)`.
    pub expected_old_text: String,
    /// Replacement text (line endings normalized to source convention during apply).
    pub new_text: String,
    /// Short rationale describing why this byte range is edited.
    pub reason: String,
}

impl BytePatch {
    /// Convenience constructor for an insertion at `offset`.
    pub fn insert_at(
        offset: usize,
        new_text: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            start_byte: offset,
            end_byte: offset,
            expected_old_text: String::new(),
            new_text: new_text.into(),
            reason: reason.into(),
        }
    }

    /// Converts to schema `AppliedEdit`.
    pub fn to_applied_edit(&self) -> AppliedEdit {
        AppliedEdit {
            start_byte: self.start_byte,
            end_byte: self.end_byte,
            expected_old_text: self.expected_old_text.clone(),
            new_text: self.new_text.clone(),
            reason: self.reason.clone(),
        }
    }
}

/// Result of applying a validated `BytePatchSet` in memory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PatchedBuffer {
    /// Resulting UTF-8 source string.
    pub new_source: String,
    /// SHA-256 hex digest of original source bytes.
    pub preimage_sha256: String,
    /// SHA-256 hex digest of `new_source` bytes.
    pub postimage_sha256: String,
    /// Sorted, non-overlapping edits applied.
    pub applied_edits: Vec<AppliedEdit>,
    /// Exact inverse edits that restore `original_source` byte-for-byte when applied to `new_source`.
    pub inverse_edits: Vec<AppliedEdit>,
    /// True iff inverse patch round-trip verified byte-exact restoration of original source.
    pub inverse_verified: bool,
}

/// Applies a set of `BytePatch`es to `source` with full UTF-8 boundary validation,
/// pre-image verification, non-overlap enforcement, LF/CRLF preservation, and
/// verified inverse-patch construction.
pub fn apply_byte_patches(
    source: &str,
    patches: &[BytePatch],
    line_ending: LineEnding,
) -> Result<PatchedBuffer, EditError> {
    let preimage_sha256 = nexa_codegen::sha256::hex(source.as_bytes());

    // 1. Validate UTF-8 boundaries, bounds, and exact expected_old_text.
    for p in patches {
        if p.start_byte > p.end_byte || p.end_byte > source.len() {
            return Err(EditError::invalid_request(format!(
                "edit range [{}, {}) is out of bounds for source length {}",
                p.start_byte,
                p.end_byte,
                source.len()
            )));
        }
        if !source.is_char_boundary(p.start_byte) {
            return Err(EditError::invalid_request(format!(
                "edit start byte {} splits a multi-byte UTF-8 character boundary",
                p.start_byte
            )));
        }
        if !source.is_char_boundary(p.end_byte) {
            return Err(EditError::invalid_request(format!(
                "edit end byte {} splits a multi-byte UTF-8 character boundary",
                p.end_byte
            )));
        }
        let actual = &source[p.start_byte..p.end_byte];
        if actual != p.expected_old_text {
            return Err(EditError::preimage_mismatch(format!(
                "pre-image text mismatch at [{}..{}): expected {:?}, found {:?}",
                p.start_byte, p.end_byte, p.expected_old_text, actual
            )));
        }
    }

    // 2. Sort deterministically by (start_byte, end_byte) and verify non-overlap.
    let mut sorted = patches.to_vec();
    sorted.sort_by(|a, b| {
        a.start_byte
            .cmp(&b.start_byte)
            .then_with(|| a.end_byte.cmp(&b.end_byte))
    });

    for pair in sorted.windows(2) {
        let a = &pair[0];
        let b = &pair[1];
        if a.end_byte > b.start_byte || (a.start_byte == b.start_byte && a.end_byte == b.end_byte) {
            return Err(EditError::invalid_proposal(format!(
                "overlapping edits detected: [{}..{}) overlaps [{}..{})",
                a.start_byte, a.end_byte, b.start_byte, b.end_byte
            )));
        }
    }

    // 3. Splice in forward order, preserving LF/CRLF convention and recording exact inverse offsets.
    let mut out = String::with_capacity(source.len() + 64);
    let mut cursor = 0usize;
    let mut applied_edits = Vec::with_capacity(sorted.len());
    let mut inverse_edits = Vec::with_capacity(sorted.len());

    for p in &sorted {
        out.push_str(&source[cursor..p.start_byte]);
        let new_start = out.len();
        let normalized_new = line_ending.normalize(&p.new_text);
        out.push_str(&normalized_new);
        let new_end = out.len();
        cursor = p.end_byte;

        applied_edits.push(AppliedEdit {
            start_byte: p.start_byte,
            end_byte: p.end_byte,
            expected_old_text: p.expected_old_text.clone(),
            new_text: normalized_new.clone(),
            reason: p.reason.clone(),
        });
        inverse_edits.push(AppliedEdit {
            start_byte: new_start,
            end_byte: new_end,
            expected_old_text: normalized_new,
            new_text: p.expected_old_text.clone(),
            reason: format!("inverse: {}", p.reason),
        });
    }
    out.push_str(&source[cursor..]);

    let postimage_sha256 = nexa_codegen::sha256::hex(out.as_bytes());

    // 4. Verify exact inverse patch round-trip restores original source byte-for-byte.
    let inverse_verified = verify_inverse_roundtrip(&out, &inverse_edits, &preimage_sha256)?;

    Ok(PatchedBuffer {
        new_source: out,
        preimage_sha256,
        postimage_sha256,
        applied_edits,
        inverse_edits,
        inverse_verified,
    })
}

fn verify_inverse_roundtrip(
    patched_source: &str,
    inverse_edits: &[AppliedEdit],
    expected_preimage_sha256: &str,
) -> Result<bool, EditError> {
    let mut out = String::with_capacity(patched_source.len());
    let mut cursor = 0usize;
    for inv in inverse_edits {
        if inv.start_byte > inv.end_byte || inv.end_byte > patched_source.len() {
            return Err(EditError::invalid_proposal(
                "generated inverse patch range out of bounds",
            ));
        }
        if !patched_source.is_char_boundary(inv.start_byte)
            || !patched_source.is_char_boundary(inv.end_byte)
        {
            return Err(EditError::invalid_proposal(
                "generated inverse patch splits UTF-8 boundary",
            ));
        }
        if patched_source[inv.start_byte..inv.end_byte] != inv.expected_old_text {
            return Err(EditError::invalid_proposal(
                "generated inverse patch pre-image verification failed",
            ));
        }
        out.push_str(&patched_source[cursor..inv.start_byte]);
        out.push_str(&inv.new_text);
        cursor = inv.end_byte;
    }
    out.push_str(&patched_source[cursor..]);
    let restored_sha = nexa_codegen::sha256::hex(out.as_bytes());
    if restored_sha != expected_preimage_sha256 {
        return Err(EditError::invalid_proposal(
            "generated inverse patch did not restore original source byte-for-byte",
        ));
    }
    Ok(true)
}
