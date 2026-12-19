//! Shaper probe: shapes one string with the vendored stack so the linker keeps the shaper.
//!
//! Usage: `shape <path-to-font.ttf> [text]`

use std::{env, process::ExitCode};

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(font_path) = args.next() else {
        eprintln!("usage: shape <font.ttf> [text]");
        return ExitCode::from(2);
    };
    let text = args
        .next()
        .unwrap_or_else(|| "Hello, phase 09 typography — 16 dp body text.".to_string());
    let bytes = match std::fs::read(&font_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("cannot read {font_path}: {error}");
            return ExitCode::from(2);
        }
    };
    let face = match rustybuzz::Face::from_slice(&bytes, 0) {
        Some(face) => face,
        None => {
            eprintln!("cannot parse {font_path}");
            return ExitCode::from(2);
        }
    };
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(&text);
    let shaped = rustybuzz::shape(&face, &[], buffer);
    let advance: i32 = shaped
        .glyph_positions()
        .iter()
        .map(|position| position.x_advance)
        .sum();
    println!("glyphs={} advance={advance}", shaped.len());
    ExitCode::SUCCESS
}
