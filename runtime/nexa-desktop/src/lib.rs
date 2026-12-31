//! `nexa-desktop` — Linux/X11 desktop renderer, Phase 13F (PD-45).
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
//! * [`input`] — X11 core-protocol input normalization for the 13F-impl-3
//!   slice: `GetKeyboardMapping` keymap (levels 0/1), keysym classification,
//!   px→LU integer-floor pointer normalization (host-independent, pure).
//! * [`session`] — the live engine session (13F-impl-3): committed tree,
//!   relayout on `ConfigureNotify`, focus-follows-pointer, Tab/Shift-Tab
//!   derived-preorder navigation, `Enter`/`Space` activation, engine-owned
//!   `TextField` editing (ADR-0051 write-then-dispatch), v2 inverse-scope
//!   hit testing, stale-target discard.
//! * [`x11_present`] — single-window X11 presentation via the vendored
//!   `x11rb` (ADR-0061): `XPutImage` only; MIT-SHM deliberately deferred
//!   (PD-45 item 3). Fails closed on non-24/32-bit depths, naming the depth.
//!   Owns the event loop (blocking `poll(2)` on the X11 fd; no tokio) and
//!   the scripted verify scenario.
//! * [`fixture`] — the bundled 9B/9C/9D/9F end-to-end verification scene
//!   (mirror of the Android verify app; adds the impl-3 scripted input
//!   scenario on the window leg).
//!
//! What this crate is not: no GPU, no Wayland, no BiDi/RTL or complex-script
//! UI (RND-INV-11 placeholder), no a11y projection (F6; documented non-claim),
//! no IME/clipboard/hover dispatch (ADR-0061 amendment), no packaging, no
//! release claim.

pub mod fixture;
pub mod input;
pub mod painter;
pub mod session;
pub mod text;
pub mod x11_present;

pub use fixture::{FixtureReport, build_fixture, marker_line, paint_fixture};
pub use painter::{Framebuffer, PaintError, PaintStats, Painter, fnv1a64};
pub use session::{DesktopSession, FIXTURE_DENSITY};
pub use text::{EXPECTED_FACE_SHA256, FaceGateError, assert_faces_match_committed_record};

/// The stdout marker the verify binary prints on success (analogue of the
/// Android `NEXA_UI_OK`). Counts: nodes, display-list commands, `DrawText`
/// commands carried, placeholders painted (out-of-subset text and the native
/// leaf), focus-indicator commands, semantics diagnostics, button
/// `on_click` activations (13F-impl-3).
pub const VERIFY_MARKER: &str = "NEXA_DESKTOP_OK";
