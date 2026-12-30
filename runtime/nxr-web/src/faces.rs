//! The bundled faces payload embedded in every frame artifact
//! (13D-impl-2, ADR-0060 amendment §1).
//!
//! The accepted contract is literal: **the frame artifact ships the bundled
//! faces.** `encode_artifact` splices [`faces_json`] and an OFL-1.1
//! `faces_license` string next to `list`; the host decodes `bytes` (base64),
//! byte-verifies each face with Web Crypto (`SHA-256`) against `sha256`
//! here, registers one `FontFace` per face, and refuses the frame on any
//! failure — the 10.5i posture, as for any other absent face.
//!
//! Base64 is hand-written (standard alphabet, padded, no line breaks); no
//! new dependency is taken (PD-7). The manifest and its JSON are cached in
//! `OnceLock`s: the engine batch builds hundreds of artifacts and must not
//! re-parse the ten TTFs per call.

use std::fmt::Write as _;
use std::sync::OnceLock;

use nexa_ui::text::FontStack;

/// OFL-1.1 text of the bundled faces (`vendor/fonts/noto/OFL.txt`),
/// shipped in the artifact verbatim (ADR-0060 amendment §1).
const FACES_LICENSE: &str = include_str!("../../../vendor/fonts/noto/OFL.txt");

/// Synthetic family name per stack slot (registered with distinct weight
/// descriptors; the painter selects with `ctx.font = "weight sizepx family"`).
fn family_for(slot: nexa_ui::text::FontSlot) -> &'static str {
    use nexa_ui::text::FontSlot::{SansArabic, SansDevanagari, SansHebrew, SansLatin, SansThai};
    match slot {
        SansLatin => "Nexa Noto Sans",
        SansArabic => "Nexa Noto Naskh Arabic",
        SansHebrew => "Nexa Noto Sans Hebrew",
        SansDevanagari => "Nexa Noto Sans Devanagari",
        SansThai => "Nexa Noto Sans Thai",
    }
}

fn base64_encode_into(bytes: &[u8], out: &mut String) {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut index = 0;
    while index < bytes.len() {
        let a = bytes[index] as u32;
        let b = *bytes.get(index + 1).unwrap_or(&0) as u32;
        let c = *bytes.get(index + 2).unwrap_or(&0) as u32;
        let triple = (a << 16) | (b << 8) | c;
        out.push(ALPHABET[((triple >> 18) & 0x3f) as usize] as char);
        out.push(ALPHABET[((triple >> 12) & 0x3f) as usize] as char);
        if index + 1 < bytes.len() {
            out.push(ALPHABET[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if index + 2 < bytes.len() {
            out.push(ALPHABET[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        index += 3;
    }
}

/// Canonical manifest for the ten bundled faces (fallback order).
static FACES_JSON: OnceLock<String> = OnceLock::new();

/// `[{"index":N,"slot":"...","weight":W,"sha256":"hex","family":"...","bytes":"<base64>"},...]`
///
/// # Panics
///
/// Panics only if the bundled stack fails to parse — a startup error
/// (§4.2), never a runtime condition.
#[must_use]
pub fn faces_json() -> &'static str {
    FACES_JSON.get_or_init(|| {
        let stack = FontStack::bundled().expect("bundled faces parse (startup-checked)");
        let mut out = String::from("[");
        for (index, face) in stack.faces().iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"index\":{index},\"slot\":\"{}\",\"weight\":{},\"sha256\":\"{}\",\"family\":\"{}\",\"bytes\":\"",
                face.slot.as_str(),
                face.weight,
                face.sha256,
                family_for(face.slot),
            );
            base64_encode_into(face.bytes, &mut out);
            out.push_str("\"}");
        }
        out.push(']');
        out
    })
}

/// The OFL-1.1 license text shipped in the artifact.
#[must_use]
pub fn faces_license() -> &'static str {
    FACES_LICENSE
}

/// Decode a base64 string produced by [`base64_encode_into`]-compatible
/// encoders (standard alphabet, `=` padding).
///
/// # Errors
///
/// Returns `false` for any character outside the alphabet or malformed
/// padding; used by artifact validation to fail closed on tampered face
/// payloads.
pub fn base64_decode_ok(input: &str) -> bool {
    fn sextet(b: u8) -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some(u32::from(b - b'A')),
            b'a'..=b'z' => Some(u32::from(b - b'a' + 26)),
            b'0'..=b'9' => Some(u32::from(b - b'0' + 52)),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes = input.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return false;
    }
    for chunk in bytes.chunks(4) {
        let pad = if chunk[3] == b'=' {
            if chunk[2] == b'=' { 2 } else { 1 }
        } else {
            0
        };
        for (position, &b) in chunk.iter().enumerate() {
            if (position >= 4 - pad) != (b == b'=') {
                // Padding only in trailing positions, never in the middle.
                if b == b'=' {
                    return false;
                }
            }
            if b != b'=' && sextet(b).is_none() {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_roundtrip_vectors() {
        assert_eq!(
            {
                let mut s = String::new();
                base64_encode_into(b"Man", &mut s);
                s
            },
            "TWFu"
        );
        assert_eq!(
            {
                let mut s = String::new();
                base64_encode_into(b"Ma", &mut s);
                s
            },
            "TWE="
        );
        assert_eq!(
            {
                let mut s = String::new();
                base64_encode_into(b"M", &mut s);
                s
            },
            "TQ=="
        );
    }

    #[test]
    fn manifest_carries_ten_faces_in_fallback_order() {
        let json = faces_json();
        assert!(json.starts_with('['));
        assert!(json.ends_with(']'));
        assert_eq!(json.matches("\"index\":").count(), 10);
        assert!(json.contains("\"slot\":\"sans-latin\""));
        assert!(json.contains("\"family\":\"Nexa Noto Sans\""));
        assert!(json.contains("\"sha256\":\""));
        assert!(base64_decode_ok(
            json.split("\"bytes\":\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap()
        ));
    }

    #[test]
    fn faces_license_is_ofl() {
        assert!(faces_license().contains("SIL Open Font License"));
    }

    #[test]
    fn base64_decode_rejects_tampering() {
        assert!(base64_decode_ok("TWFu"));
        assert!(!base64_decode_ok("TWF"));
        assert!(!base64_decode_ok("TW Fu"));
        assert!(!base64_decode_ok("T=F u"));
    }
}
