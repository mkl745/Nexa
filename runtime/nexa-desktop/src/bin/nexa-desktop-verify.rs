//! `nexa-desktop-verify` — Phase 13F verification binary (PD-45 item 4).
//!
//! Modes:
//! * `--verify` (or no arguments): builds the bundled fixture, creates the
//!   window, maps it, and drives the event loop: frames paint on `Expose` /
//!   dirty flags; a scripted input scenario (Tab / `h` / `i` / Tab / Return /
//!   `WM_DELETE_WINDOW`) is sent to the window as server-delivered synthetic
//!   events (no human input); the marker line `NEXA_DESKTOP_OK …` prints the
//!   post-scenario counts (including `clicks=1`) on stdout and exits 0.
//!   Requires `$DISPLAY` (CI runs it under `xvfb-run -a`; locally without a
//!   display it exits 2 with a clear message — never a silent pass).
//! * `--dump-framebuffer <path>`: builds the fixture, paints it, writes the
//!   raw RGBA bytes to `<path>` and prints the marker line plus the dump
//!   path. No X server required; used by the CI golden legs (PD-47).
//! * `--help`: usage.
//!
//! The exit code is 0 on success; 2 on any failure (with the failing stage
//! on stderr); 64 on usage errors.

use std::path::PathBuf;
use std::process::ExitCode;

use nexa_desktop::x11_present::{WindowSession, handle_x_event};
use nexa_desktop::{DesktopSession, FixtureReport, marker_line, paint_fixture};
use x11rb::protocol::Event;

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
    let mut session = match DesktopSession::build() {
        Ok(session) => session,
        Err(error) => {
            eprintln!("NEXA_DESKTOP_FAIL fixture: {error}");
            return ExitCode::from(2);
        }
    };
    let viewport_w = session.viewport.width.raw().max(0) as u32;
    let viewport_h = session.viewport.height.raw().max(0) as u32;
    let mut window = match WindowSession::create("Nexa desktop verify", viewport_w, viewport_h) {
        Ok(window) => window,
        Err(error) => {
            eprintln!("NEXA_DESKTOP_FAIL present: {error}");
            return ExitCode::from(2);
        }
    };
    // Queue the scripted scenario now; the server delivers MapNotify/Expose
    // first (generated first), then the scripted events, in deterministic
    // order: Tab, h, i, Tab, Return, then WM_DELETE_WINDOW.
    if let Err(error) = window.send_scripted_scenario() {
        eprintln!("NEXA_DESKTOP_FAIL script: {error}");
        return ExitCode::from(2);
    }
    session.mark_dirty();
    let mut last_frame: Option<(nexa_desktop::Framebuffer, nexa_desktop::PaintStats)> = None;
    // Event loop: block in poll(2) on the X11 fd; drain; repaint on dirty.
    // A close request (WM_DELETE_WINDOW / DestroyNotify) exits the loop.
    let mut exit = false;
    while !exit {
        let event = match window.next_event() {
            Ok(event) => event,
            Err(error) => {
                eprintln!("NEXA_DESKTOP_FAIL event: {error}");
                return ExitCode::from(2);
            }
        };
        note_visibility(&mut window, &event);
        match handle_x_event(&mut session, window.keymap(), window.atoms(), &event) {
            Ok(should_exit) => exit = should_exit,
            Err(error) => {
                eprintln!("NEXA_DESKTOP_FAIL input: {error}");
                return ExitCode::from(2);
            }
        }
        // Drain everything else already pending (coalesced frame).
        while !exit {
            match window.poll_event() {
                Ok(Some(event)) => {
                    note_visibility(&mut window, &event);
                    match handle_x_event(&mut session, window.keymap(), window.atoms(), &event) {
                        Ok(should_exit) => exit = should_exit,
                        Err(error) => {
                            eprintln!("NEXA_DESKTOP_FAIL input: {error}");
                            return ExitCode::from(2);
                        }
                    }
                }
                Ok(None) => break,
                Err(error) => {
                    eprintln!("NEXA_DESKTOP_FAIL event: {error}");
                    return ExitCode::from(2);
                }
            }
        }
        if session.take_dirty() {
            match session.repaint() {
                Ok((framebuffer, stats)) => {
                    if let Err(error) = window.present(&framebuffer) {
                        eprintln!("NEXA_DESKTOP_FAIL present: {error}");
                        return ExitCode::from(2);
                    }
                    last_frame = Some((framebuffer, stats));
                }
                Err(error) => {
                    eprintln!("NEXA_DESKTOP_FAIL fixture: {error}");
                    return ExitCode::from(2);
                }
            }
        }
    }
    if let Err(error) = window.destroy() {
        eprintln!("NEXA_DESKTOP_FAIL destroy: {error}");
        return ExitCode::from(2);
    }
    let outcome = session.frame_outcome();
    // The final presented frame (post-script) is the honest report source.
    // `last_frame` is guaranteed populated: the loop always presents at
    // least once (initial dirty) before the close request is processed.
    let Some((framebuffer, stats)) = last_frame else {
        eprintln!("NEXA_DESKTOP_FAIL fixture: no frame was presented");
        return ExitCode::from(2);
    };
    let report = FixtureReport {
        nodes: session.node_count(),
        display_list_commands: outcome.display_list_commands,
        draw_text_commands: outcome.draw_text_commands,
        focus_indicator_commands: outcome.focus_indicator_commands,
        semantics_diagnostics: session.semantics.diagnostics.len(),
        clicks: session.click_count.get(),
        framebuffer_fnv1a64: nexa_desktop::fnv1a64(framebuffer.pixels()),
        width_px: framebuffer.width(),
        height_px: framebuffer.height(),
        stats,
    };
    println!("{}", marker_line(&report));
    ExitCode::SUCCESS
}

/// Unmap/Map visibility is window state, not engine state; the pure event
/// handler leaves it alone.
fn note_visibility(window: &mut WindowSession, event: &Event) {
    match event {
        Event::UnmapNotify(_) => window.note_visibility(false),
        Event::MapNotify(_) => window.note_visibility(true),
        _ => {}
    }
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
