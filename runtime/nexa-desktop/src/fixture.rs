//! Bundled end-to-end 9B/9C/9D/9F verification fixture for the desktop
//! renderer (mirror of the Android verify-app composition, PD-45 item 4).
//!
//! Composition: title text, interactive button ("Open detail"), two body
//! labels, host-owned TextField slot. Density is fixed at 160 dpi (1 px per
//! dp) so the golden is stable; viewport 320×480 dp. `DrawText` commands
//! rasterize real glyph coverage (13F-impl-2, ADR-0063) — `Item 2 שלום`
//! fails the closed Latin/Greek/Cyrillic subset and paints the visible
//! labelled placeholder with the `desktop-unsupported-script` diagnostic
//! (RND-INV-11), which the fixture exercises on purpose. The host-owned
//! TextField slot paints its placeholder; no input path exists.

use std::collections::BTreeMap;

use nexa_ui::UiRuntime;
use nexa_ui::a11y::build_semantics;
use nexa_ui::graphics::Theme;
use nexa_ui::layout::{
    Direction, LayoutMeasurements, Lu, NodeId, Size, TextDirection, TextMetrics, TextRequest,
    TextRole, Viewport, layout_committed,
};
use nexa_ui::render::display_list::{Command, emit_display_list};
use nexa_ui::render::renderer::DensityRatio;
use nexa_ui::render::scene::{Scene, TextBinding, build_scene};
use nexa_ui::text::{FontScale, TextPipeline};
use nexa_ui::{Context, Key, PropValue};

use crate::painter::{Framebuffer, PaintStats, Painter};

/// Density the verify fixture paints at: exactly 1 device pixel per dp.
pub const FIXTURE_DENSITY: DensityRatio = DensityRatio { num: 160, den: 160 };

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
/// Returns the framebuffer plus the marker-relevant counts. The fixture is
/// self-contained (no hosts, no filesystem, no network) and fully
/// deterministic for a fixed build.
///
/// # Errors
/// A `String` naming the pipeline stage that failed (fixtures must never
/// panic in the verify path).
pub fn build_fixture() -> Result<(DisplayListArtifacts, Framebuffer, PaintStats), String> {
    // Composition (9B): identical to the Android verify app. Note the item-b
    // text carries non-Latin bytes on purpose (shape pipeline coverage); it
    // is painted as a placeholder in impl-1 all the same.
    let mut runtime = UiRuntime::new();
    let root = Context::root();
    let click_count = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let observed_clicks = std::rc::Rc::clone(&click_count);
    let click_handle = runtime
        .handlers()
        .new_erased(move |_| observed_clicks.set(observed_clicks.get() + 1));
    let title = runtime.element(
        &root.child(1, Key::none()),
        "Text",
        vec![("text".into(), PropValue::Str("Nexa UI on Desktop".into()))],
    );
    let button = runtime.element(
        &root.child(2, Key::none()),
        "Button",
        vec![
            ("label".into(), PropValue::Str("Open detail".into())),
            ("on_click".into(), PropValue::Handler(click_handle)),
        ],
    );
    let item_a = runtime.element(
        &root.child(3, Key::none()),
        "Text",
        vec![("text".into(), PropValue::Str("Item 1".into()))],
    );
    let item_b = runtime.element(
        &root.child(4, Key::none()),
        "Text",
        vec![("text".into(), PropValue::Str("Item 2 שלום".into()))],
    );
    let field = runtime.element(
        &root.child(5, Key::none()),
        "TextField",
        vec![
            ("value".into(), PropValue::Str(String::new())),
            ("placeholder".into(), PropValue::Str("Search".into())),
        ],
    );
    let tree = runtime.element(
        &root.child(0, Key::none()),
        "Column",
        vec![(
            "children".into(),
            PropValue::Nodes(vec![title, button, item_a, item_b, field]),
        )],
    );
    let node_count = tree.count();
    runtime.tree_set_root(&root, tree.clone());

    let pipeline = TextPipeline::bundled(FontScale::One)
        .map_err(|error| format!("bundled text pipeline: {error}"))?;
    crate::text::assert_faces_match_committed_record(pipeline.stack())
        .map_err(|error| format!("startup face gate: {error}"))?;
    let metrics_id = pipeline.metrics_id().clone();
    let viewport = Viewport {
        width: Lu::from_dp(320.0).map_err(|error| format!("viewport width: {error:?}"))?,
        height: Lu::from_dp(480.0).map_err(|error| format!("viewport height: {error:?}"))?,
        direction: Direction::Ltr,
        metrics: metrics_id.clone(),
    };
    let mut measurements = LayoutMeasurements::default();
    measurements
        .set_intrinsic_size(
            NodeId::from_context(&root.child(5, Key::none())),
            Size::new(
                Lu::from_dp(120.0).map_err(|error| format!("TextField width: {error:?}"))?,
                Lu::from_dp(40.0).map_err(|error| format!("TextField height: {error:?}"))?,
            ),
        )
        .map_err(|error| format!("TextField intrinsic size: {error:?}"))?;
    let fixture_width = viewport.width;
    let fixture_height = viewport.height;
    let layout = layout_committed(&tree, viewport, &pipeline, &measurements)
        .map_err(|error| format!("layout: {error}"))?;

    let mut bindings = BTreeMap::new();
    for (node_ctx, text) in [
        (&root.child(1, Key::none()), "Nexa UI on Desktop"),
        (&root.child(2, Key::none()), "Open detail"),
        (&root.child(3, Key::none()), "Item 1"),
        (&root.child(4, Key::none()), "Item 2 שלום"),
    ] {
        let shaped = pipeline
            .shape(TextRequest {
                utf8: text,
                role: TextRole::Body,
                direction: TextDirection::Ltr,
                max_width: None,
                metrics: pipeline.metrics_id(),
            })
            .map_err(|error| format!("shape {text:?}: {error}"))?;
        bindings.insert(NodeId::from_context(node_ctx), TextBinding { shaped });
    }
    let scene = build_scene(&tree, &layout, &bindings, Direction::Ltr)
        .map_err(|error| format!("scene: {error}"))?;

    let default_focus = NodeId::from_context(&root.child(2, Key::none()));
    let display_list = emit_display_list(&scene, Some(&default_focus));
    let semantics = build_semantics(
        &tree,
        &layout,
        Direction::Ltr,
        Some(&default_focus),
        pipeline.metrics_id(),
    );

    let theme = Theme::light();
    let mut painter = Painter::new(
        &theme,
        FIXTURE_DENSITY,
        fixture_width,
        fixture_height,
        pipeline.stack(),
    )
    .map_err(|error| format!("painter init: {error}"))?;
    painter
        .paint(&display_list)
        .map_err(|error| error.to_string())?;
    let (framebuffer, stats) = painter.finish().map_err(|error| error.to_string())?;

    let artifacts = DisplayListArtifacts {
        node_count,
        display_list,
        semantics_diagnostics: semantics.diagnostics.len(),
        default_focus: Some(default_focus),
        _scene: scene,
        _pipeline: pipeline,
    };
    Ok((artifacts, framebuffer, stats))
}

/// Everything the verify binary and the in-crate tests need from one fixture
/// run. Fields are public for the binary's marker; the scene and pipeline are
/// retained only to keep ownership honest (not read).
pub struct DisplayListArtifacts {
    /// Number of nodes in the committed tree.
    pub node_count: usize,
    /// The emitted display list.
    pub display_list: nexa_ui::render::display_list::DisplayList,
    /// Semantics diagnostics from `build_semantics`.
    pub semantics_diagnostics: usize,
    /// The default focus node (the button), as emitted into the list.
    pub default_focus: Option<NodeId>,
    _scene: Scene,
    _pipeline: TextPipeline,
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
        framebuffer_fnv1a64: crate::painter::fnv1a64(framebuffer.pixels()),
        width_px: framebuffer.width(),
        height_px: framebuffer.height(),
        stats,
    };
    Ok((report, framebuffer))
}

/// One-line marker the verify binary prints on success (PD-45 item 4).
#[must_use]
pub fn marker_line(report: &FixtureReport) -> String {
    format!(
        "{} nodes={} dl_cmds={} text_cmds={} placeholders={} focus_cmds={} sema_diags={}",
        crate::VERIFY_MARKER,
        report.nodes,
        report.display_list_commands,
        report.draw_text_commands,
        report.stats.placeholders,
        report.focus_indicator_commands,
        report.semantics_diagnostics,
    )
}
