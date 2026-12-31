//! `nexa-desktop` — Linux/X11 desktop renderer, Phase 13F-impl-1 (PD-45).
//!
//! What this crate is:
//!
//! * [`painter`] — the software (CPU) integer painter and RGBA8 framebuffer
//!   (ADR-0062): hand-written `FillRect`/clip/translation/permille-opacity,
//!   balanced-scope validation with fail-visible errors ([`painter::PaintError`]),
//!   placeholders for everything not yet rasterized (RND-INV-11).
//! * [`x11_present`] — single-window X11 presentation via the vendored
//!   `x11rb` (ADR-0061): `XPutImage` only; MIT-SHM deliberately deferred
//!   (PD-45 item 3). Fails closed on non-24/32-bit depths, naming the depth.
//! * [`fixture`] — the bundled 9B/9C/9D/9F end-to-end verification scene
//!   (mirror of the Android verify app; no input, no navigation; impl-1
//!   ships no input path — see design §12 and PD-45).
//!
//! What this crate is not: no GPU, no Wayland, no text rasterization
//! (impl-2, blocked on PD-46), no a11y projection (F6; documented non-claim),
//! no input dispatch (impl-3), no packaging, no release claim.

pub mod fixture;
pub mod painter;
pub mod x11_present;

pub use fixture::{FixtureReport, build_fixture, paint_fixture};
pub use painter::{Framebuffer, PaintError, PaintStats, Painter, fnv1a64};

/// The stdout marker the verify binary prints on success (analogue of the
/// Android `NEXA_UI_OK`). Counts: nodes, display-list commands, `DrawText`
/// commands carried (all placeholder-painted in impl-1), placeholders painted,
/// focus-indicator commands, semantics diagnostics.
pub const VERIFY_MARKER: &str = "NEXA_DESKTOP_OK";
