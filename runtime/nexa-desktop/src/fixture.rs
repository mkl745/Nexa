//! Bundled end-to-end 9B/9C/9D/9F verification fixture for the desktop
//! renderer (mirror of the Android verify-app composition, PD-45 item 4).
//!
//! Composition: title text, interactive button ("Open detail"), two body
//! labels, host-owned TextField slot. Density is fixed at 160 dpi (1 px per
//! dp) so the golden is stable; viewport 320×480 dp. `DrawText` commands
//! rasterize real glyph coverage (13F-impl-2, ADR-0063) — `Item 2 שלום`
//! fails the closed Latin/Greek/Cyrillic subset and paints the visible
//! labelled placeholder with the `desktop-unsupported-script` diagnostic
//! (RND-INV-11), which the fixture exercises on purpose. The TextField's
//! `value` is a bound `State<String>` (ADR-0051) wired to the engine-owned
//! editing path (13F-impl-3); its leaf paints the committed placeholder.

use nexa_ui::layout::NodeId;
use nexa_ui::render::display_list::Command;

use crate::painter::{Framebuffer, PaintStats};
use crate::session::DesktopSession;

/// Density the verify fixture paints at: exactly 1 device pixel per dp.
pub use crate::session::FIXTURE_DENSITY;

/// What one fixture run produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixtureReport {
    /// Number of nodes in the committed tree.
    pub nodes: usize,
    /// Number of display-list commands emitted.
    pub display_list_commands: usize,
    /// `DrawText` commands present (placeholder-painted in impl-1).
    pub draw_text_commands: usize,
    /// Focus-indicator commands present.
    pub focus_indicator_commands: usize,
    /// Semantics diagnostics from `build_semantics`.
    pub semantics_diagnostics: usize,
    /// Button `on_click` activations performed by the scripted scenario
    /// (always `0` on the `--dump-framebuffer` path, which never scripts).
    pub clicks: u64,
    /// FNV-1a/64 of the raw RGBA bytes.
    pub framebuffer_fnv1a64: u64,
    /// Width of the framebuffer in device pixels.
    pub width_px: u32,
    /// Height of the framebuffer in device pixels.
    pub height_px: u32,
    /// Painted-frame stats (placeholders, diagnostics).
    pub stats: PaintStats,
}

/// Builds the fixture scene and display list, then paints it once.
///
/// The fixture is self-contained (no hosts, no filesystem, no network) and
/// fully deterministic for a fixed build.
///
/// # Errors
/// A `String` naming the pipeline stage that failed (fixtures must never
/// panic in the verify path).
pub fn build_fixture() -> Result<(DisplayListArtifacts, Framebuffer, PaintStats), String> {
    let mut session = DesktopSession::build()?;
    let node_count = session.node_count();
    let display_list = session.list.clone();
    let default_focus = session.focus.clone();
    let semantics_diagnostics = session.semantics.diagnostics.len();
    let (framebuffer, stats) = session.repaint()?;
    let artifacts = DisplayListArtifacts {
        node_count,
        display_list,
        semantics_diagnostics,
        default_focus,
    };
    Ok((artifacts, framebuffer, stats))
}

/// Everything the verify binary and the in-crate tests need from one fixture
/// run.
pub struct DisplayListArtifacts {
    /// Number of nodes in the committed tree.
    pub node_count: usize,
    /// The emitted display list.
    pub display_list: nexa_ui::render::display_list::DisplayList,
    /// Semantics diagnostics from `build_semantics`.
    pub semantics_diagnostics: usize,
    /// The default focus node (the button), as emitted into the list.
    pub default_focus: Option<NodeId>,
}

impl std::fmt::Debug for DisplayListArtifacts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DisplayListArtifacts")
            .field("node_count", &self.node_count)
            .field("display_list_commands", &self.display_list.commands.len())
            .field("semantics_diagnostics", &self.semantics_diagnostics)
            .finish()
    }
}

/// Paints the fixture end to end and returns the marker-relevant counts plus
/// the raw framebuffer.
///
/// # Errors
/// A `String` naming the failing pipeline stage (never panics).
pub fn paint_fixture() -> Result<(FixtureReport, Framebuffer), String> {
    let (artifacts, framebuffer, stats) = build_fixture()?;
    let draw_text_commands = artifacts
        .display_list
        .commands
        .iter()
        .filter(|command| matches!(command, Command::DrawText { .. }))
        .count();
    let focus_indicator_commands = artifacts
        .display_list
        .commands
        .iter()
        .filter(|command| matches!(command, Command::FocusIndicator { .. }))
        .count();
    let report = FixtureReport {
        nodes: artifacts.node_count,
        display_list_commands: artifacts.display_list.commands.len(),
        draw_text_commands,
        focus_indicator_commands,
        semantics_diagnostics: artifacts.semantics_diagnostics,
        clicks: 0,
        framebuffer_fnv1a64: crate::painter::fnv1a64(framebuffer.pixels()),
        width_px: framebuffer.width(),
        height_px: framebuffer.height(),
        stats,
    };
    Ok((report, framebuffer))
}

/// One-line marker the verify binary prints on success (PD-45 item 4).
///
/// 13F-impl-3 extends the marker with `clicks=<n>` (button `on_click`
/// activations at marker time); every other field is unchanged.
#[must_use]
pub fn marker_line(report: &FixtureReport) -> String {
    format!(
        "{} nodes={} dl_cmds={} text_cmds={} placeholders={} focus_cmds={} sema_diags={} clicks={}",
        crate::VERIFY_MARKER,
        report.nodes,
        report.display_list_commands,
        report.draw_text_commands,
        report.stats.placeholders,
        report.focus_indicator_commands,
        report.semantics_diagnostics,
        report.clicks,
    )
}
