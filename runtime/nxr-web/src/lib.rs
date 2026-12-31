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
//! unit tests (Leg B), and the CI recording-shim job (Leg A).
//!
//! Scope of **13D-impl-2** (PD-37, ADR-0060 amendment): the per-cluster
//! subset text port — the artifact ships the bundled faces (+ OFL text),
//! and the JS painter draws admitted runs per cluster via `fillText`.
//! Out-of-subset text renders as a visible labelled placeholder plus a
//! counted diagnostic.
//!
//! Scope of **13D-impl-3** (PD-44, ADR-0058 amendment): the input path —
//! the `nxr_web_event_reserve` +
//! `nxr_web_dispatch_event` FFI exports (the only two new inventory sites;
//! cap **106/38**), `dispatch_event` (click/text_edit/submit/focus/key;
//! px→LU; reverse-order hit test with ADR-0052 v2 inverse scopes;
//! `dispatch_input` incl. ADR-0051 write-then-dispatch; stale-target
//! discard), the rAF→`now_ms` host clock, scripted-clock determinism
//! goldens, the `TextField` DOM native-leaf proxy, Tab/Shift-Tab and
//! Enter/Space semantics, the Compact/Pro twin pin at the codegen layer,
//! and the CI pixel-smoke extension. The a11y projection and
//! `docs/ui/WEB_RENDERER.md` (impl-4) are **not** implemented here.

// Phase 13D hardening (PD-43): the only `unsafe` surface in this crate is the
// WASM FFI boundary below (`#[unsafe(no_mangle)] pub extern "C"` entries,
// each scoped with `#[allow(unsafe_code)]`); deny anything else. Zero
// `unsafe {}` blocks, zero raw-pointer dereferences. Symbol visibility is
// required by the host; the bodies are safe Rust.
#![deny(unsafe_code)]

pub mod artifact;
pub mod capability;
pub mod event;
pub mod faces;
pub mod fixtures;
pub mod frame;
pub mod json;
pub mod theme;

#[cfg(target_arch = "wasm32")]
mod ffi;
