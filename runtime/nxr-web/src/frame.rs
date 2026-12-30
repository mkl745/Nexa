//! Frame construction and the thread-local artifact handoff (design §3.3).
//!
//! The host pulls bytes out of the wasm memory once per frame; nothing
//! callbacks into the host, and nothing large crosses the boundary except
//! this one canonical artifact (ADR-0058). Inside wasm this module keeps a
//! `thread_local!` buffer; `examples/dump_fixtures.rs` and the host unit
//! tests use [`build_frame_artifact`] directly (no global state).

use std::cell::RefCell;

use crate::artifact::{ArtifactError, check_metrics_id, encode_artifact, parse_and_validate};
use crate::fixtures::{Scenario, build_scenario};

/// Build the canonical artifact for `scenario` at `frame_sequence`.
///
/// Runs the full fail-closed pipeline: build → encode → validate →
/// metrics-id equality gate (RA §7.1). Any defect refuses the frame.
///
/// # Errors
///
/// [`ArtifactError`] on any structural or identity failure.
pub fn build_frame_artifact(
    scenario: Scenario,
    frame_sequence: u64,
) -> Result<String, ArtifactError> {
    let build = build_scenario(scenario);
    let artifact = encode_artifact(&build.list, &build.theme, frame_sequence);
    // Gate: the artifact's metrics identity must match the pipeline's
    // expected identity. In-tree both sides come from the same bundled
    // pipeline so this always agrees; the gate exists for tampered or
    // mismatched-host artifacts and is exercised by tests.
    check_metrics_id(&build.list.viewport.metrics_id, &artifact)?;
    Ok(artifact)
}

/// Per-thread frame state (wasm is single-threaded; host tests use the
/// pure [`build_frame_artifact`]).
#[derive(Debug, Default)]
struct FrameState {
    scenario: Option<Scenario>,
    bytes: Vec<u8>,
    sequence: u64,
    last_error: String,
}

thread_local! {
    static STATE: RefCell<FrameState> = const { RefCell::new(FrameState {
        scenario: None,
        bytes: Vec::new(),
        sequence: 0,
        last_error: String::new(),
    }) };
}

/// Select the compiled-in scenario for subsequent [`frame`] calls.
///
/// Unknown ids are recorded as an error state and leave the previous
/// selection untouched (fail-visible, never a silent fallback).
pub fn set_scenario(id: u32) {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        match Scenario::from_id(id) {
            Some(scenario) => {
                state.scenario = Some(scenario);
                state.last_error.clear();
            }
            None => {
                state.last_error = format!("unknown scenario id {id}");
            }
        }
    });
}

/// Build the current frame at host-supplied integer milliseconds.
///
/// `now_ms` is accepted for API stability with the future animation-clock
/// path (13D-impl-3); the compiled-in fixtures are static snapshots and do
/// not depend on it yet. Returns `true` on success; on failure the last
/// error is available via [`last_error`] and the previous artifact bytes
/// are left untouched.
#[must_use]
pub fn frame(now_ms: u64) -> bool {
    let _ = now_ms;
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let Some(scenario) = state.scenario else {
            state.last_error = "no scenario selected (call nxr_web_set_scenario first)".to_string();
            return false;
        };
        match build_frame_artifact(scenario, state.sequence) {
            Ok(artifact) => {
                // Refuse to publish an unvalidated frame even though
                // build_frame_artifact already validated — the buffer is the
                // boundary, so validate the exact bytes being handed out.
                match parse_and_validate(&artifact) {
                    Ok(_) => {
                        state.bytes = artifact.into_bytes();
                        state.sequence += 1;
                        state.last_error.clear();
                        true
                    }
                    Err(error) => {
                        state.last_error = format!("frame refused: {error}");
                        false
                    }
                }
            }
            Err(error) => {
                state.last_error = format!("frame refused: {error}");
                false
            }
        }
    })
}

/// Length in bytes of the latest artifact (0 before the first successful
/// frame).
#[must_use]
pub fn artifact_len() -> u32 {
    STATE.with(|state| state.borrow().bytes.len() as u32)
}

/// Pointer (byte offset into the single linear memory) of the latest
/// artifact bytes. The JS host copies `artifact_len()` bytes from this
/// offset; the buffer is reused by the next `frame()` call.
#[must_use]
pub fn artifact_ptr() -> u32 {
    STATE.with(|state| state.borrow().bytes.as_ptr() as u32)
}

/// Frame sequence counter (number of frames published).
#[must_use]
pub fn frame_sequence() -> u64 {
    STATE.with(|state| state.borrow().sequence)
}

/// Length in bytes of the last error string (0 when none).
#[must_use]
pub fn last_error_len() -> u32 {
    STATE.with(|state| state.borrow().last_error.len() as u32)
}

/// Pointer (byte offset) of the last error string bytes.
#[must_use]
pub fn last_error_ptr() -> u32 {
    STATE.with(|state| state.borrow().last_error.as_ptr() as u32)
}

/// Last error string (host-side test accessor).
#[must_use]
pub fn last_error() -> String {
    STATE.with(|state| state.borrow().last_error.clone())
}
