//! Shaped output for the 9D display list (`GRAPHICS_TYPOGRAPHY.md` §9).
//!
//! Every position is an integer in LU; there are no floats and no device
//! pixels, so a shaped result compares byte-for-byte between hosts
//! (TXT-R-04). [`ShapedText::to_json`] emits the canonical byte form used by
//! the T-TXT-GRID goldens, mirroring the Layout IR's hand-rolled JSON
//! convention (`layout/ir.rs`).

use std::fmt;

use crate::layout::{Lu, MetricsId, TextDirection};

/// ISO 15924 script tag packed big-endian (`b"Latn"` → `0x4C61746E`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScriptId(pub u32);

impl ScriptId {
    /// Builds the id from a four-character ISO 15924 short name.
    #[must_use]
    pub fn from_short_name(name: &str) -> Self {
        let bytes = name.as_bytes();
        assert_eq!(bytes.len(), 4, "script short names are four characters");
        Self(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// The four-character short name.
    #[must_use]
    pub fn as_str(self) -> [u8; 4] {
        self.0.to_be_bytes()
    }
}

impl fmt::Display for ScriptId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes = self.as_str();
        for byte in bytes {
            f.write_str(&(byte as char).to_string())?;
        }
        Ok(())
    }
}

/// One glyph with its position inside the line (§9.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph {
    /// Glyph id inside its face.
    pub id: u16,
    /// Visual x from the line's start, in LU.
    pub x: Lu,
    /// Offset from the line's baseline (positive down), in LU.
    pub y: Lu,
    /// UTF-8 byte offset into the original `TextRequest::utf8`.
    pub cluster: u32,
}

/// A shaped run: one (face, script, bidi level) segment in visual order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlyphRun {
    /// Index into the bundled fallback stack.
    pub face: u16,
    /// Script of the run's codepoints (diagnostic/selection use).
    pub script: ScriptId,
    /// Bidi level of the run.
    pub level: u8,
    /// Glyphs in drawing order with positions within the line.
    pub glyphs: Vec<Glyph>,
    /// Sum of glyph advances, in LU (clamped fits are line-level, §9.1).
    pub advance: Lu,
    /// Absolute UTF-8 byte range of this run in the request text
    /// (13D-impl-2, ADR-0060 amendment: the painter slices the exact
    /// per-cluster strings from it).
    pub span: std::ops::Range<usize>,
}

/// One visual line of shaped text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapedLine {
    /// Baseline from the top of the text box (§8.2: `first + n × line_height`).
    pub baseline_y: Lu,
    /// Line advance in LU; `≤ max_width` when the request was bounded (§9.1).
    pub advance: Lu,
    /// Runs in visual order.
    pub runs: Vec<GlyphRun>,
}

/// Complete shaped result for one `TextRequest` (§9.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapedText {
    /// Provider identity that produced this result (§10).
    pub metrics_id: MetricsId,
    /// Resolved paragraph base direction from `TextRequest::direction`.
    pub base_dir: TextDirection,
    /// Maximum line advance over the lines, clamped to `max_width` when bounded.
    pub width: Lu,
    /// `line_count × line_height_lu` (§8.2); `0` for the empty string.
    pub height: Lu,
    /// First baseline from the top of the text box (§8.2).
    pub baseline: Lu,
    /// Number of lines (`0` for the empty string).
    pub line_count: u32,
    /// Lines in visual top-to-bottom order.
    pub lines: Vec<ShapedLine>,
    /// Role size in LU used for shaping (13D-impl-2, ADR-0060 amendment:
    /// the web painter needs it to set `ctx.font`). Not part of
    /// [`ShapedText::to_json`]; emitted command-side only.
    pub size_lu: Lu,
}

impl ShapedText {
    /// The §8 `TextResult` projection — equal by construction (TXT-INV-5).
    #[must_use]
    pub fn to_text_result(&self) -> crate::layout::TextResult {
        crate::layout::TextResult {
            width: self.width,
            height: self.height,
            baseline: self.baseline,
            line_count: self.line_count,
        }
    }

    /// Canonical JSON bytes for the T-TXT-GRID goldens (field order fixed).
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push('{');
        out.push_str("\"metrics_id\":");
        write_json_string(&mut out, &self.metrics_id.0);
        out.push_str(",\"base_dir\":");
        write_json_string(
            &mut out,
            match self.base_dir {
                TextDirection::Ltr => "ltr",
                TextDirection::Rtl => "rtl",
            },
        );
        out.push_str(&format!(
            ",\"width\":{},\"height\":{},\"baseline\":{},\"line_count\":{},\"lines\":[",
            self.width.raw(),
            self.height.raw(),
            self.baseline.raw(),
            self.line_count
        ));
        write_lines_json(&self.lines, &mut out);
        out.push_str("]}");
        out
    }
}

/// Serializes the shaped lines array (`[{"baseline_y":N,..},..]`) into `out`.
///
/// Shared by [`ShapedText::to_json`] and the DisplayList `draw_text` glyph
/// payload (design §6.5) so both byte-agree by construction.
pub(crate) fn write_lines_json(lines: &[ShapedLine], out: &mut String) {
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"baseline_y\":{},\"advance\":{},\"runs\":[",
            line.baseline_y.raw(),
            line.advance.raw()
        ));
        for (run_index, run) in line.runs.iter().enumerate() {
            if run_index > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"face\":{},\"script\":\"{}\",\"level\":{},\"advance\":{},\"span\":[{},{}],\"glyphs\":[",
                run.face,
                ScriptId(run.script.0),
                run.level,
                run.advance.raw(),
                run.span.start,
                run.span.end
            ));
            for (glyph_index, glyph) in run.glyphs.iter().enumerate() {
                if glyph_index > 0 {
                    out.push(',');
                }
                out.push_str(&format!(
                    "{{\"id\":{},\"x\":{},\"y\":{},\"cluster\":{}}}",
                    glyph.id,
                    glyph.x.raw(),
                    glyph.y.raw(),
                    glyph.cluster
                ));
            }
            out.push_str("]}");
        }
        out.push_str("]}");
    }
}

/// Escapes a string as a JSON string literal (same helper shape as `ir.rs`).
fn write_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::{Glyph, GlyphRun, ScriptId, ShapedLine, ShapedText};
    use crate::layout::{Lu, MetricsId, TextDirection};

    fn sample() -> ShapedText {
        ShapedText {
            metrics_id: MetricsId::new("nexa-hb/1:deadbeef"),
            base_dir: TextDirection::Ltr,
            width: Lu::from_raw(640),
            height: Lu::from_raw(1280),
            baseline: Lu::from_raw(900),
            line_count: 1,
            lines: vec![ShapedLine {
                baseline_y: Lu::from_raw(900),
                advance: Lu::from_raw(640),
                runs: vec![GlyphRun {
                    face: 0,
                    script: ScriptId::from_short_name("Latn"),
                    level: 0,
                    glyphs: vec![Glyph {
                        id: 36,
                        x: Lu::from_raw(0),
                        y: Lu::from_raw(0),
                        cluster: 0,
                    }],
                    advance: Lu::from_raw(640),
                    span: 0..5,
                }],
            }],
            size_lu: Lu::from_raw(1024),
        }
    }

    #[test]
    fn to_json_is_stable_and_escaped() {
        let json = sample().to_json();
        assert_eq!(
            json,
            "{\"metrics_id\":\"nexa-hb/1:deadbeef\",\"base_dir\":\"ltr\",\
             \"width\":640,\"height\":1280,\"baseline\":900,\"line_count\":1,\
             \"lines\":[{\"baseline_y\":900,\"advance\":640,\
             \"runs\":[{\"face\":0,\"script\":\"Latn\",\"level\":0,\"advance\":640,\
             \"span\":[0,5],\
             \"glyphs\":[{\"id\":36,\"x\":0,\"y\":0,\"cluster\":0}]}]}]}"
        );
        // Deterministic: identical bytes on a second render.
        assert_eq!(json, sample().to_json());
    }

    #[test]
    fn script_id_round_trips() {
        let id = ScriptId::from_short_name("Arab");
        assert_eq!(&id.as_str(), b"Arab");
        assert_eq!(id.to_string(), "Arab");
    }
}
