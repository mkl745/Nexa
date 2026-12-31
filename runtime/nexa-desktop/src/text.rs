//! Real rasterization of engine-shaped text (ADR-0063, 13F-impl-2).
//!
//! Contract (binding; `docs/decisions/ADR-0063-linux-text-pipeline.md`):
//!
//! * The rasterizer is `swash` (vendored, `vendor/swash`) over the **same
//!   bundled faces** the engine measured with — same bytes, same cmap, same
//!   glyph IDs. Nothing re-shapes; glyph IDs/advances are never recomputed.
//! * Subset admission is the closed ADR-0060/ADR-0063 Latin/Greek/Cyrillic
//!   rule: `Latn`/`Grek`/`Cyrl` script tags, bidi level 0, paragraph base
//!   direction LTR, every codepoint in the run span inside the closed
//!   codepoint set, and cluster slices contiguous and non-empty. Any policy
//!   failure ⇒ the node paints a visible labelled placeholder and increments
//!   the `desktop-unsupported-script` diagnostic; the frame proceeds.
//! * Structural failures (metrics mismatch, out-of-bounds spans,
//!   out-of-order clusters, out-of-range face index, rasterization failure)
//!   are **fail-closed**: the frame errors, nothing is presented.
//! * Face identity is gated at startup: every bundled face's SHA-256 is
//!   checked against the committed `vendor/fonts/noto` record; drift ⇒
//!   [`FaceGateError`], the process refuses to start.
//! * Font substitution/fallback: none. Ever.
//!
//! Hinting posture (ADR-0063 §8, recorded): outlines are scaled and
//! rasterized by swash with `.hint(false)` — no grid fitting, no hinting
//! program execution, default outline scaling. The `metrics_id` is
//! unaffected (shaping is unchanged). No parity claim of any kind is made
//! against Android/web rasterizers.

use std::fmt;

use nexa_ui::layout::TextDirection;
use nexa_ui::text::{FontSlot, FontStack, ShapedText};

/// The single diagnostic code for subset-admission failure (RND-INV-11).
pub const UNSUPPORTED_SCRIPT: &str = "desktop-unsupported-script";

/// Committed face digests from `vendor/fonts/README.md` (`noto/` subset),
/// in `FontStack::bundled()` order. This table is the startup gate's
/// reference; it must change only together with the committed faces.
pub const EXPECTED_FACE_SHA256: [&str; 10] = [
    "e07f719176365ad0f9b360ef0744fb515a86a2d3312526c384af1af1248d4d65", // sans-latin 400
    "287ac9bd0534731e4725565a9a1c0216242cbc181fab3d462e473af524a5c38d", // sans-latin 600
    "866e55bd34196cf1a45a0366d51a098e862abfa2325694f1f7c3aa40d1ca90fe", // sans-arabic 400
    "b18106d929625c8aa6ab43b67aeb0667eae85b262bdc1b1ecb26626f1254c7ea", // sans-arabic 600
    "1dc7a81f65d3f7a053ca1a1618c06c0dcc14b5327704bd29cc44cf83d8efd795", // sans-hebrew 400
    "21caa0af74c59950423ee0bae3b900fbf28fbb29ad9ba8e18c17012f1df58240", // sans-hebrew 600
    "68fd130eb2ae0dbb651401c526f867b1e92021cb15d11df492228ec50aebb55c", // sans-devanagari 400
    "2b973d1fcc406914304849000f4a7356ea6867a13ec30a1c3fe7becf12859860", // sans-devanagari 600
    "c25066a895a2ad4ccc27ca48499994033a67f0fabe25abaa0a8303ef5d93b411", // sans-thai 400
    "0f8af9ad6c7bfcd5fb88ff668cda9093f5208f67d05eb3b207b4c0c48ed3f6b4", // sans-thai 600
];

/// Startup failure: a bundled face's bytes do not match the committed record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FaceGateError {
    /// The stack does not carry exactly the recorded faces.
    StackSize {
        /// Number of faces in the loaded stack.
        got: usize,
    },
    /// A face's SHA-256 differs from the committed record.
    Drift {
        /// Stack index of the face.
        index: usize,
        /// Family slot of the face.
        slot: FontSlot,
        /// Nominal weight of the face.
        weight: u16,
        /// Committed digest.
        expected: String,
        /// Digest of the loaded bytes.
        actual: String,
    },
}

impl fmt::Display for FaceGateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StackSize { got } => write!(
                f,
                "bundled font stack has {got} faces; the committed record pins {}",
                EXPECTED_FACE_SHA256.len()
            ),
            Self::Drift {
                index,
                slot,
                weight,
                expected,
                actual,
            } => write!(
                f,
                "bundled font face {index} ({}/{}) failed the sha256 startup gate: expected {expected}, got {actual}",
                slot.as_str(),
                weight
            ),
        }
    }
}

impl std::error::Error for FaceGateError {}

/// The `vendor/fonts/noto` startup gate (ADR-0063 §5): compares each loaded
/// face's SHA-256 against [`EXPECTED_FACE_SHA256`], in stack order.
///
/// # Errors
/// [`FaceGateError`] on any mismatch — the caller must refuse to start.
pub fn assert_faces_match_committed_record(stack: &FontStack) -> Result<(), FaceGateError> {
    let faces = stack.faces();
    if faces.len() != EXPECTED_FACE_SHA256.len() {
        return Err(FaceGateError::StackSize { got: faces.len() });
    }
    verify_face_digests(faces, &EXPECTED_FACE_SHA256)
}

/// Pure digest verification shared by the startup gate and tests.
///
/// # Errors
/// [`FaceGateError::Drift`] on the first mismatching face.
pub fn verify_face_digests(
    faces: &[nexa_ui::text::BundledFace],
    expected: &[&str],
) -> Result<(), FaceGateError> {
    for (index, want) in expected.iter().enumerate() {
        if faces[index].sha256 != *want {
            let face = &faces[index];
            return Err(FaceGateError::Drift {
                index,
                slot: face.slot,
                weight: face.weight,
                expected: (*want).to_owned(),
                actual: face.sha256.clone(),
            });
        }
    }
    Ok(())
}

/// Outcome of subset admission for one `DrawText` command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AdmitFailure {
    /// Policy failure: render the labelled placeholder, count the diagnostic,
    /// frame proceeds (RND-INV-11).
    Unsupported,
    /// Structural failure: fail the frame, present nothing.
    Structural(&'static str),
}

/// Closed codepoint ranges admitted by the subset, inclusive
/// (mirrors `tools/web/verify/painter.mjs` `SUBSET_RANGES`).
const SUBSET_RANGES: &[(u32, u32)] = &[
    (0x0020, 0x007e), // printable ASCII (incl. space, digits, punctuation)
    (0x00c0, 0x00d6), // Latin-1 letters (À..Ö)
    (0x00d8, 0x00f6), // Latin-1 letters (Ø..ö)
    (0x00f8, 0x00ff), // Latin-1 letters (ø..ÿ)
    (0x0100, 0x017f), // Latin Extended-A
    (0x0180, 0x024f), // Latin Extended-B letters
    (0x0370, 0x03ff), // Greek
    (0x0400, 0x052f), // Cyrillic + Cyrillic Supplement
];

/// Closed single codepoints admitted on top of the ranges
/// (mirrors `SUBSET_SINGLE` in the web painter).
const SUBSET_SINGLE: &[u32] = &[0x2013, 0x2014, 0x2018, 0x2019, 0x201c, 0x201d, 0x2026];

/// ISO 15924 tags admitted as runs (`Latn`, `Grek`, `Cyrl`).
const SUBSET_SCRIPTS: &[[u8; 4]] = &[*b"Latn", *b"Grek", *b"Cyrl"];

/// Whether `cp` is in the closed subset.
#[must_use]
pub const fn is_supported_codepoint(cp: u32) -> bool {
    let mut index = 0;
    while index < SUBSET_RANGES.len() {
        let (lo, hi) = SUBSET_RANGES[index];
        if cp >= lo && cp <= hi {
            return true;
        }
        index += 1;
    }
    let mut index = 0;
    while index < SUBSET_SINGLE.len() {
        if SUBSET_SINGLE[index] == cp {
            return true;
        }
        index += 1;
    }
    false
}

/// Subset admission for one `DrawText` command (ADR-0063 §3).
///
/// `text` is the exact UTF-8 payload of the command; `shaped` is its
/// engine-shaped runs. Policy failures return [`AdmitFailure::Unsupported`];
/// engine-structural failures return [`AdmitFailure::Structural`]. Both are
/// decided **before any pixel is written** for the node.
pub(crate) fn admit_draw_text(text: &str, shaped: &ShapedText) -> Result<(), AdmitFailure> {
    if shaped.base_dir != TextDirection::Ltr {
        return Err(AdmitFailure::Unsupported);
    }
    let bytes = text.as_bytes();
    for line in &shaped.lines {
        for run in &line.runs {
            if !SUBSET_SCRIPTS.contains(&run.script.as_str()) {
                return Err(AdmitFailure::Unsupported);
            }
            if run.level != 0 {
                return Err(AdmitFailure::Unsupported);
            }
            let start = run.span.start;
            let end = run.span.end;
            if start > end || end > bytes.len() {
                return Err(AdmitFailure::Structural("run span out of bounds"));
            }
            let slice = std::str::from_utf8(&bytes[start..end])
                .map_err(|_| AdmitFailure::Structural("run span is not valid UTF-8"))?;
            for ch in slice.chars() {
                if !is_supported_codepoint(ch as u32) {
                    return Err(AdmitFailure::Unsupported);
                }
            }
            // Cluster slices contiguous and non-empty; clusters non-decreasing.
            let mut previous = start;
            for (glyph_index, glyph) in run.glyphs.iter().enumerate() {
                let cluster = usize::try_from(glyph.cluster)
                    .map_err(|_| AdmitFailure::Structural("cluster offset overflow"))?;
                let slice_end = run.glyphs.get(glyph_index + 1).map_or(end, |next| {
                    usize::try_from(next.cluster).unwrap_or(usize::MAX)
                });
                if cluster < start || cluster < previous || slice_end > end {
                    return Err(AdmitFailure::Structural("glyph cluster out of order"));
                }
                if slice_end == cluster {
                    // Empty cluster slice: the shaper admitted nothing here.
                    return Err(AdmitFailure::Unsupported);
                }
                previous = cluster;
            }
        }
    }
    Ok(())
}
