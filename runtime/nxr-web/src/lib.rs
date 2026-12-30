//! Web renderer for the Nexa UI runtime (Phase 13D).
//!
//! This crate is the Rust half of the 13D web renderer: it builds and
//! validates the canonical **frame artifact** (design §3.3) that crosses the
//! single wasm/JS boundary. The JavaScript host (`tools/web/verify/`) is a
//! dumb painter + event source — it never reorders, merges, or skips a
//! command, and it fail-closes on anything it does not recognise.
//!
//! Scope of **13D-impl-1** (PD-36): crate skeleton, artifact
//! encode/validate/decode, capability table, metrics-id gate, the additive
//! DisplayList §6.5 glyph payload, compiled-in verify fixtures, host-side
//! unit tests (Leg B), and the CI recording-shim job (Leg A). The
//! per-cluster text port (ADR-0060), the DOM native-leaf overlay and the
//! event path, the a11y projection and `docs/ui/WEB_RENDERER.md` are
//! 13D-impl-2/3/4 and are **not** implemented here.

// Phase 13D hardening (PD-43): the only `unsafe` surface in this crate is the
// WASM FFI boundary below (`#[unsafe(no_mangle)] pub extern "C"` entries,
// each scoped with `#[allow(unsafe_code)]`); deny anything else. Zero
// `unsafe {}` blocks, zero raw-pointer dereferences. Symbol visibility is
// required by the host; the bodies are safe Rust.
#![deny(unsafe_code)]

pub mod artifact;
pub mod capability;
pub mod fixtures;
pub mod frame;
pub mod json;
pub mod theme;

#[cfg(target_arch = "wasm32")]
mod ffi;
