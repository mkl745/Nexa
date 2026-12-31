//! `nexa-desktop` — Linux/X11 desktop renderer, Phase 13F-impl-1 (PD-45).
//!
//! What this crate is:
//!
//! * [`painter`] — the software (CPU) integer painter and RGBA8 framebuffer
//!   (ADR-0062): hand-written `FillRect`/clip/translation/permille-opacity,
//!   balanced-scope validation with fail-visible errors ([`painter::PaintError`]),
//!   placeholders for everything without pixels yet (RND-INV-11).
//! * [`text`] — real rasterization of engine-shaped text (ADR-0063,
//!   13F-impl-2): vendored `swash` coverage rendering from the same bundled
//!   faces the engine measured with, closed Latin/Greek/Cyrillic subset,
//!   visible labelled placeholder + `desktop-unsupported-script` diagnostic
//!   for anything outside it (the frame proceeds), fail-closed structural
//!   errors, sha256 startup face gate.
//! * [`x11_present`] — single-window X11 presentation via the vendored
//!   `x11rb` (ADR-0061): `XPutImage` only; MIT-SHM deliberately deferred
//!   (PD-45 item 3). Fails closed on non-24/32-bit depths, naming the depth.
//! * [`fixture`] — the bundled 9B/9C/9D/9F end-to-end verification scene
//!   (mirror of the Android verify app; no input, no navigation).
//!
//! What this crate is not: no GPU, no Wayland, no BiDi/RTL or complex-script
//! UI (RND-INV-11 placeholder), no a11y projection (F6; documented non-claim),
//! no input dispatch (impl-3), no packaging, no release claim.

pub mod fixture;
pub mod painter;
pub mod text;
pub mod x11_present;

pub use fixture::{FixtureReport, build_fixture, paint_fixture};
pub use painter::{Framebuffer, PaintError, PaintStats, Painter, fnv1a64};
pub use text::{EXPECTED_FACE_SHA256, FaceGateError, assert_faces_match_committed_record};

/// The stdout marker the verify binary prints on success (analogue of the
/// Android `NEXA_UI_OK`). Counts: nodes, display-list commands, `DrawText`
/// commands carried, placeholders painted (out-of-subset text and the native
/// leaf), focus-indicator commands, semantics diagnostics.
pub const VERIFY_MARKER: &str = "NEXA_DESKTOP_OK";
