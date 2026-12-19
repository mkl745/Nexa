//! Determinism probe: prints every glyph id/cluster/position for one string, so two builds
//! or two hosts can be compared byte-for-byte.
//!
//! Usage: `dump <path-to-font.ttf> [text]`

use std::{env, process::ExitCode};

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(font_path) = args.next() else {
        eprintln!("usage: dump <font.ttf> [text]");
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
    let Some(face) = rustybuzz::Face::from_slice(&bytes, 0) else {
        eprintln!("cannot parse {font_path}");
        return ExitCode::from(2);
    };
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(&text);
    let shaped = rustybuzz::shape(&face, &[], buffer);
    for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        println!(
            "{} {} {} {} {}",
            info.glyph_id, position.x_advance, position.y_advance, position.x_offset, info.cluster
        );
    }
    ExitCode::SUCCESS
}
