//! The bundled font stack of `GRAPHICS_TYPOGRAPHY.md` §4.1: fixed fallback
//! order, content digests, weight selection, and codepoint coverage.
//!
//! Bytes are embedded at compile time (`include_bytes!`) so a shipping binary
//! carries exactly the faces whose digests feed `MetricsId` (§10.1) and no host
//! font is ever consulted (TXT-R-01/TXT-R-02). Loading parses each face once
//! into an immutable [`ttf_parser::Face`]; a parse failure is a startup error
//! naming the face digest (§4.2), never a silent fallback.

use std::fmt;

use rustybuzz::ttf_parser;

/// Number of faces in the bundled stack.
pub const FONT_COUNT: usize = 10;

/// Stack slot of a bundled face family (`GRAPHICS_TYPOGRAPHY.md` §4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontSlot {
    /// Latin/Greek/Cyrillic UI text.
    SansLatin,
    /// Arabic/Persian/Urdu.
    SansArabic,
    /// Hebrew.
    SansHebrew,
    /// Devanagari.
    SansDevanagari,
    /// Thai.
    SansThai,
}

impl FontSlot {
    /// Stable slot name used in digests and diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SansLatin => "sans-latin",
            Self::SansArabic => "sans-arabic",
            Self::SansHebrew => "sans-hebrew",
            Self::SansDevanagari => "sans-devanagari",
            Self::SansThai => "sans-thai",
        }
    }
}

/// One immutable bundled face.
pub struct BundledFace {
    /// Family slot in the fallback stack.
    pub slot: FontSlot,
    /// Nominal weight (400 or 600 for the MVP 4 stack).
    pub weight: u16,
    /// Embedded file bytes (the exact bytes a host must draw with, TXT-R-03).
    pub bytes: &'static [u8],
    /// Lowercase hex SHA-256 of `bytes`; the §10.1 content digest.
    pub sha256: String,
    /// Parsed font (hhea metrics, cmap coverage).
    pub ttf: ttf_parser::Face<'static>,
}

impl fmt::Debug for BundledFace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BundledFace")
            .field("slot", &self.slot)
            .field("weight", &self.weight)
            .field("sha256", &self.sha256)
            .finish_non_exhaustive()
    }
}

/// Startup failure while loading the bundled stack (§4.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontLoadError {
    /// A face failed to parse; the digest names the committed bytes.
    Unreadable {
        /// Family slot of the face.
        slot: FontSlot,
        /// Nominal weight of the face.
        weight: u16,
        /// SHA-256 of the bytes that failed to parse.
        sha256: String,
    },
}

impl fmt::Display for FontLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable {
                slot,
                weight,
                sha256,
            } => write!(
                f,
                "bundled font face {}/{} failed to load (digest {})",
                slot.as_str(),
                weight,
                sha256
            ),
        }
    }
}

impl std::error::Error for FontLoadError {}

/// The fixed, versioned fallback stack in order (§4.1 rules 1–2).
///
/// Selection per codepoint: among faces whose cmap covers the character, the
/// face whose weight best matches the requested weight wins (exact match, else
/// nearest lower, else nearest higher); ties keep the earlier stack position.
pub struct FontStack {
    faces: Vec<BundledFace>,
}

impl fmt::Debug for FontStack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FontStack")
            .field("faces", &self.faces)
            .finish_non_exhaustive()
    }
}

impl FontStack {
    /// Parses the ten embedded MVP 4 faces in fallback order.
    ///
    /// # Errors
    ///
    /// Returns [`FontLoadError::Unreadable`] naming the face digest when a
    /// committed face no longer parses (a startup error, §4.2).
    pub fn bundled() -> Result<Self, FontLoadError> {
        // (slot, weight, bytes) in the fallback order of vendor/fonts/README.md.
        static RAW: [(FontSlot, u16, &[u8]); FONT_COUNT] = [
            (
                FontSlot::SansLatin,
                400,
                include_bytes!("../../../../vendor/fonts/noto/NotoSans-Regular.ttf"),
            ),
            (
                FontSlot::SansLatin,
                600,
                include_bytes!("../../../../vendor/fonts/noto/NotoSans-SemiBold.ttf"),
            ),
            (
                FontSlot::SansArabic,
                400,
                include_bytes!("../../../../vendor/fonts/noto/NotoNaskhArabic-Regular.ttf"),
            ),
            (
                FontSlot::SansArabic,
                600,
                include_bytes!("../../../../vendor/fonts/noto/NotoNaskhArabic-SemiBold.ttf"),
            ),
            (
                FontSlot::SansHebrew,
                400,
                include_bytes!("../../../../vendor/fonts/noto/NotoSansHebrew-Regular.ttf"),
            ),
            (
                FontSlot::SansHebrew,
                600,
                include_bytes!("../../../../vendor/fonts/noto/NotoSansHebrew-SemiBold.ttf"),
            ),
            (
                FontSlot::SansDevanagari,
                400,
                include_bytes!("../../../../vendor/fonts/noto/NotoSansDevanagari-Regular.ttf"),
            ),
            (
                FontSlot::SansDevanagari,
                600,
                include_bytes!("../../../../vendor/fonts/noto/NotoSansDevanagari-SemiBold.ttf"),
            ),
            (
                FontSlot::SansThai,
                400,
                include_bytes!("../../../../vendor/fonts/noto/NotoSansThai-Regular.ttf"),
            ),
            (
                FontSlot::SansThai,
                600,
                include_bytes!("../../../../vendor/fonts/noto/NotoSansThai-SemiBold.ttf"),
            ),
        ];

        let mut faces = Vec::with_capacity(FONT_COUNT);
        for (slot, weight, bytes) in RAW {
            let sha256 = crate::text::sha256::hex(&crate::text::sha256::sha256(bytes));
            let ttf = ttf_parser::Face::parse(bytes, 0).map_err(|_| FontLoadError::Unreadable {
                slot,
                weight,
                sha256: sha256.clone(),
            })?;
            faces.push(BundledFace {
                slot,
                weight,
                bytes,
                sha256,
                ttf,
            });
        }
        Ok(Self { faces })
    }

    /// Faces in fallback order.
    #[must_use]
    pub fn faces(&self) -> &[BundledFace] {
        &self.faces
    }

    /// Index of the first face covering `ch` with weight best matching `weight`.
    ///
    /// Returns `None` when no bundled face covers `ch` — the TXT-R-08
    /// unsupported-text condition (never a system font, never `.notdef`).
    #[must_use]
    pub fn select(&self, ch: char, weight: u16) -> Option<usize> {
        let mut best: Option<(i32, usize)> = None;
        for (index, face) in self.faces.iter().enumerate() {
            if !covers(&face.ttf, ch) {
                continue;
            }
            let distance = weight_distance(face.weight, weight);
            if best.is_none_or(|(best_distance, _)| distance < best_distance) {
                best = Some((distance, index));
            }
        }
        best.map(|(_, index)| index)
    }

    /// Whether the face at `index` covers `ch` (used for contextual Common /
    /// Inherited attachment in itemisation).
    #[must_use]
    pub fn covers_at(&self, index: usize, ch: char) -> bool {
        self.faces
            .get(index)
            .is_some_and(|face| covers(&face.ttf, ch))
    }

    /// The role face for `weight`: the first `sans-latin` face at the nearest
    /// weight. Its hhea ascent defines the first baseline (§8.2).
    #[must_use]
    pub fn primary_face(&self, weight: u16) -> &BundledFace {
        let mut best: Option<(i32, usize)> = None;
        for (index, face) in self.faces.iter().enumerate() {
            if face.slot != FontSlot::SansLatin {
                continue;
            }
            let distance = weight_distance(face.weight, weight);
            if best.is_none_or(|(best_distance, _)| distance < best_distance) {
                best = Some((distance, index));
            }
        }
        &self.faces[best.expect("sans-latin faces are bundled").1]
    }
}

/// Whether the face's cmap maps `ch` to a real glyph (glyph 0 is `.notdef`
/// and counts as uncovered: TXT-R-08 forbids silently drawing `.notdef`).
fn covers(face: &ttf_parser::Face<'_>, ch: char) -> bool {
    face.glyph_index(ch)
        .is_some_and(|glyph| glyph.0 != 0)
}

/// Weight preference: exact match 0; otherwise prefer the nearest lower weight
/// (distance `weight - candidate`), then the nearest higher (distance
/// `10_000 + candidate - weight` so lower weights win ties).
fn weight_distance(candidate: u16, requested: u16) -> i32 {
    if candidate == requested {
        0
    } else if candidate < requested {
        i32::from(requested - candidate)
    } else {
        10_000 + i32::from(candidate - requested)
    }
}

#[cfg(test)]
mod tests {
    use super::{FontSlot, FontStack};

    #[test]
    fn stack_loads_ten_faces_with_expected_digests() {
        let stack = FontStack::bundled().expect("committed faces parse");
        assert_eq!(stack.faces().len(), 10);
        // Spot-check two digests pinned in vendor/fonts/README.md.
        assert_eq!(
            stack.faces()[0].sha256,
            "e07f719176365ad0f9b360ef0744fb515a86a2d3312526c384af1af1248d4d65"
        );
        assert_eq!(
            stack.faces()[2].sha256,
            "866e55bd34196cf1a45a0366d51a098e862abfa2325694f1f7c3aa40d1ca90fe"
        );
        assert_eq!(stack.faces()[0].slot, FontSlot::SansLatin);
        assert_eq!(stack.faces()[2].slot, FontSlot::SansArabic);
    }

    #[test]
    fn selection_prefers_weight_then_stack_order() {
        let stack = FontStack::bundled().expect("committed faces parse");
        // Latin at both weights: exact weight wins.
        assert_eq!(stack.select('A', 400), Some(0));
        assert_eq!(stack.select('A', 600), Some(1));
        // Arabic prefers the Arabic slot regardless of weight distance to Latin.
        assert_eq!(stack.select('ش', 400), Some(2));
        assert_eq!(stack.select('ش', 600), Some(3));
        // Hebrew / Devanagari / Thai.
        assert_eq!(stack.select('א', 400), Some(4));
        assert_eq!(stack.select('क', 400), Some(6));
        assert_eq!(stack.select('ก', 400), Some(8));
        // Unsupported: no bundled face (TXT-R-08).
        assert_eq!(stack.select('\u{1F600}', 400), None); // emoji (OQ-TXT-03)
        assert_eq!(stack.select('你', 400), None); // CJK (OQ-TXT-03)
        assert_eq!(stack.select('\u{2212}', 400), None); // U+2212 not mapped by Noto Sans
    }

    #[test]
    fn primary_face_is_sans_latin_at_role_weight() {
        let stack = FontStack::bundled().expect("committed faces parse");
        assert_eq!(stack.primary_face(400).sha256, stack.faces()[0].sha256);
        assert_eq!(stack.primary_face(600).sha256, stack.faces()[1].sha256);
        assert_eq!(stack.primary_face(400).slot, FontSlot::SansLatin);
    }
}
