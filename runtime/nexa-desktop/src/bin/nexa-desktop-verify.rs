//! `nexa-desktop-verify` — Phase 13F-impl-1 verification binary (PD-45 item 4).
//!
//! Modes:
//! * `--verify` (or no arguments): builds the bundled fixture, paints it,
//!   presents once via X11 (`XPutImage`), prints the marker line
//!   `NEXA_DESKTOP_OK …` on stdout and exits 0. Requires `$DISPLAY`
//!   (CI runs it under `xvfb-run -a`; locally without a display it exits 2
//!   with a clear message — never a silent pass).
//! * `--dump-framebuffer <path>`: builds the fixture, paints it, writes the
//!   raw RGBA bytes to `<path>` and prints the marker line plus the dump
//!   path. No X server required; used by the CI golden legs (PD-47).
//! * `--help`: usage.
//!
//! The exit code is 0 on success; 2 on any failure (with the failing stage
//! on stderr); 64 on usage errors.

use std::path::PathBuf;
use std::process::ExitCode;

use nexa_desktop::fixture::{marker_line, paint_fixture};
use nexa_desktop::x11_present::present_once;

const USAGE: &str = "usage: nexa-desktop-verify [--verify | --dump-framebuffer <path> | --help]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => verify(),
        [flag] if flag == "--verify" => verify(),
        [flag] if flag == "--help" || flag == "-h" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        [flag, path] if flag == "--dump-framebuffer" => dump(PathBuf::from(path)),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(64)
        }
    }
}

fn verify() -> ExitCode {
    let (report, framebuffer) = match paint_fixture() {
        Ok(value) => value,
        Err(error) => {
            eprintln!("NEXA_DESKTOP_FAIL fixture: {error}");
            return ExitCode::from(2);
        }
    };
    if let Err(error) = present_once(&framebuffer, "Nexa desktop verify") {
        eprintln!("NEXA_DESKTOP_FAIL present: {error}");
        return ExitCode::from(2);
    }
    println!("{}", marker_line(&report));
    ExitCode::SUCCESS
}

fn dump(path: PathBuf) -> ExitCode {
    let (report, framebuffer) = match paint_fixture() {
        Ok(value) => value,
        Err(error) => {
            eprintln!("NEXA_DESKTOP_FAIL fixture: {error}");
            return ExitCode::from(2);
        }
    };
    if let Err(error) = std::fs::write(&path, framebuffer.pixels()) {
        eprintln!("NEXA_DESKTOP_FAIL dump {}: {error}", path.display());
        return ExitCode::from(2);
    }
    println!("{}", marker_line(&report));
    println!("dump_path={}", path.display());
    println!("fnv1a64={:016x}", report.framebuffer_fnv1a64);
    ExitCode::SUCCESS
}
