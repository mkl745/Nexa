//! Raw safe exports for the wasm32-unknown-unknown host (ADR-0059).
//!
//! Every function is safe to define and safe to call: no `extern "C"` import
//! blocks exist anywhere in this crate (the host never calls into Rust
//! mid-frame; it pulls the artifact), and the buffer handoff is a single
//! `thread_local!` Vec copied out by the host before the next call.
//! `#[unsafe(no_mangle)]` is the Rust 2024 attribute spelling — the
//! functions themselves contain no unsafe operations.

#![cfg(target_arch = "wasm32")]

use crate::frame;

/// Select the compiled-in scenario (1..=7) for subsequent [`nxr_web_frame`]
/// calls. Unknown ids set the error state; selection is unchanged.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn nxr_web_set_scenario(id: u32) {
    frame::set_scenario(id);
}

/// Build the frame at host-supplied integer milliseconds (rAF floored).
/// Returns `1` on success, `0` on failure (see [`nxr_web_error_len`] /
/// [`nxr_web_error_ptr`]).
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn nxr_web_frame(now_ms: u64) -> u32 {
    u32::from(frame::frame(now_ms))
}

/// Length in bytes of the latest artifact (0 before the first frame).
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn nxr_web_artifact_len() -> u32 {
    frame::artifact_len()
}

/// Byte offset (into the single exported memory) of the latest artifact.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn nxr_web_artifact_ptr() -> u32 {
    frame::artifact_ptr()
}

/// Number of frames published so far.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn nxr_web_frame_sequence() -> u64 {
    frame::frame_sequence()
}

/// Length in bytes of the last error string (0 when none).
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn nxr_web_error_len() -> u32 {
    frame::last_error_len()
}

/// Byte offset (into the single exported memory) of the last error string.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn nxr_web_error_ptr() -> u32 {
    frame::last_error_ptr()
}
