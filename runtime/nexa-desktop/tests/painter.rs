//! Painter semantics + determinism tests for the 13F-impl-1 software backend.
//!
//! Leg-A structural equivalent: everything here is host-independent (no X
//! server, no fonts, no filesystem beyond the committed golden). The window
//! leg lives in CI under Xvfb (PD-47) and is never faked locally.

use nexa_desktop::fixture::{marker_line, paint_fixture};
use nexa_desktop::{fnv1a64, painter::PaintError};
use nexa_ui::graphics::{Theme, TokenId};
use nexa_ui::layout::{Direction, Lu, NodeId, NodeIdFrame, Rect};
use nexa_ui::render::display_list::{Command, DisplayList, DisplayListViewport};
use nexa_ui::render::renderer::DensityRatio;

const DENSITY: DensityRatio = DensityRatio { num: 160, den: 160 };

fn lu(raw: i32) -> Lu {
    Lu::from_raw(raw)
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect {
        x: lu(x),
        y: lu(y),
        width: lu(w),
        height: lu(h),
    }
}

fn viewport() -> DisplayListViewport {
    DisplayListViewport {
        width_raw: 8192,
        height_raw: 8192,
        dir: Direction::Ltr,
        metrics_id: "test/v1".to_owned(),
    }
}

fn node() -> NodeId {
    NodeId::synthetic_root()
}

fn list(commands: Vec<Command>) -> DisplayList {
    DisplayList {
        list_version: 1,
        viewport: viewport(),
        commands,
        diagnostics: Vec::new(),
    }
}

fn paint(list: &DisplayList) -> Result<nexa_desktop::Framebuffer, PaintError> {
    let theme = Theme::light();
    let stack = nexa_ui::text::FontStack::bundled().expect("bundled faces parse");
    let mut painter = nexa_desktop::Painter::new(&theme, DENSITY, lu(8192), lu(8192), &stack)?;
    painter.paint(list)?;
    Ok(painter.finish()?.0)
}

fn px(fb: &nexa_desktop::Framebuffer, x: usize, y: usize) -> [u8; 4] {
    let start = (y * fb.width() as usize + x) * 4;
    fb.pixels()[start..start + 4]
        .try_into()
        .expect("4 bytes per px")
}

#[test]
fn fnv1a64_known_vectors() {
    assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
}

#[test]
fn fill_rect_paints_in_device_pixels() {
    let fill = Command::FillRect {
        node: node(),
        rect: rect(128, 64, 64, 64),
        paint: TokenId::new("primary"),
    };
    let fb = paint(&list(vec![fill])).expect("paint succeeds");
    assert_eq!(px(&fb, 2, 1), [0x1b, 0x5e, 0x9b, 0xff]);
    assert_eq!(
        px(&fb, 0, 0),
        [0xff, 0xff, 0xff, 0xff],
        "outside the fill keeps the surface colour"
    );
}

#[test]
fn clip_restricts_painting() {
    let commands = vec![
        Command::PushClip {
            node: node(),
            rect: rect(0, 0, 64, 64),
        },
        Command::FillRect {
            node: node(),
            rect: rect(0, 0, 8192, 8192),
            paint: TokenId::new("primary"),
        },
        Command::PopClip { node: node() },
    ];
    let fb = paint(&list(commands)).expect("paint succeeds");
    assert_eq!(
        px(&fb, 0, 0),
        [0x1b, 0x5e, 0x9b, 0xff],
        "inside the clip is painted"
    );
    assert_eq!(
        px(&fb, 1, 0),
        [0xff, 0xff, 0xff, 0xff],
        "outside the clip is untouched"
    );
}

#[test]
fn transform_scope_offsets_then_restores() {
    let commands = vec![
        Command::PushTransform {
            node: node(),
            offset_x_lu: 64,
            offset_y_lu: 128,
        },
        Command::FillRect {
            node: node(),
            rect: rect(0, 0, 64, 64),
            paint: TokenId::new("primary"),
        },
        Command::PopTransform { node: node() },
        Command::FillRect {
            node: node(),
            rect: rect(0, 0, 64, 64),
            paint: TokenId::new("error"),
        },
    ];
    let fb = paint(&list(commands)).expect("paint succeeds");
    assert_eq!(
        px(&fb, 1, 2),
        [0x1b, 0x5e, 0x9b, 0xff],
        "translated fill lands at (1,2)"
    );
    assert_eq!(
        px(&fb, 0, 0),
        [0xb3, 0x26, 0x1e, 0xff],
        "after pop the next fill is untranslated"
    );
}

#[test]
fn opacity_scope_composes_floor_permille() {
    let commands = vec![
        Command::PushOpacity {
            node: node(),
            opacity_permille: 500,
        },
        Command::FillRect {
            node: node(),
            rect: rect(0, 0, 64, 64),
            paint: TokenId::new("error"),
        },
        Command::PopOpacity { node: node() },
    ];
    let fb = paint(&list(commands)).expect("paint succeeds");
    // sa = floor(255 * 500 / 1000) = 127; out = (src*127 + 255*128 + 127) / 255.
    assert_eq!(px(&fb, 0, 0), [0xd9, 0x93, 0x8f, 0xff]);
}

#[test]
fn nested_opacity_scopes_multiply_floor() {
    let commands = vec![
        Command::PushOpacity {
            node: node(),
            opacity_permille: 500,
        },
        Command::PushOpacity {
            node: node(),
            opacity_permille: 500,
        },
        Command::FillRect {
            node: node(),
            rect: rect(0, 0, 64, 64),
            paint: TokenId::new("error"),
        },
        Command::PopOpacity { node: node() },
        Command::PopOpacity { node: node() },
    ];
    let fb = paint(&list(commands)).expect("paint succeeds");
    // effective permille = floor(500 * 500 / 1000) = 250; sa = floor(255 * 250 / 1000) = 63.
    assert_eq!(px(&fb, 0, 0), [0xec, 0xc9, 0xc7, 0xff]);
}

#[test]
fn pop_without_push_fails_visibly() {
    let commands = vec![Command::PopClip { node: node() }];
    let err = paint(&list(commands)).expect_err("must fail");
    assert_eq!(
        err,
        PaintError::UnbalancedScope {
            kind: "clip",
            node: node().to_string(),
        }
    );
}

#[test]
fn unterminated_scope_fails_visibly() {
    let commands = vec![Command::PushClip {
        node: node(),
        rect: rect(0, 0, 64, 64),
    }];
    let err = paint(&list(commands)).expect_err("must fail");
    assert!(matches!(err, PaintError::UnterminatedScopes { .. }));
}

#[test]
fn scope_closed_by_different_node_fails_visibly() {
    let other = NodeId::from_path([NodeIdFrame { slot: 7, key: 9 }]);
    let commands = vec![
        Command::PushClip {
            node: node(),
            rect: rect(0, 0, 64, 64),
        },
        Command::PopClip {
            node: other.clone(),
        },
    ];
    let err = paint(&list(commands)).expect_err("must fail");
    assert_eq!(
        err,
        PaintError::UnbalancedScope {
            kind: "clip",
            node: other.to_string(),
        }
    );
}

#[test]
fn image_placeholder_is_labeled_never_silent() {
    let commands = vec![Command::DrawImagePlaceholder {
        node: node(),
        rect: rect(0, 0, 128, 64),
        source: "assets/hero.png".to_owned(),
        paint: TokenId::new("outline"),
    }];
    let theme = Theme::light();
    let stack = nexa_ui::text::FontStack::bundled().expect("bundled faces parse");
    let mut painter =
        nexa_desktop::Painter::new(&theme, DENSITY, lu(8192), lu(8192), &stack).expect("init");
    painter.paint(&list(commands)).expect("paint succeeds");
    let (_fb, stats) = painter.finish().expect("balanced");
    assert_eq!(stats.placeholders, 1);
    assert_eq!(
        stats.diagnostics,
        vec!["desktop-placeholder-image".to_owned()]
    );
}

#[test]
fn fixture_is_deterministic() {
    let (first, _) = paint_fixture().expect("fixture paints");
    let (second, _) = paint_fixture().expect("fixture paints again");
    assert_eq!(
        first, second,
        "fixture paint must be byte-identical across runs"
    );
}

#[test]
fn fixture_matches_committed_golden() {
    let (report, fb) = paint_fixture().expect("fixture paints");
    let golden_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/framebuffer_golden.v1.json"
    );
    let golden = std::fs::read_to_string(golden_path).expect("golden is committed");
    let expected_fnv = golden
        .split("\"fnv1a64\": \"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("golden carries fnv1a64");
    assert_eq!(
        format!("{:016x}", report.framebuffer_fnv1a64),
        expected_fnv,
        "golden FNV-1a drift (PD-47)"
    );
    assert_eq!(fnv1a64(fb.pixels()), report.framebuffer_fnv1a64);
    assert_eq!(fb.width(), 320);
    assert_eq!(fb.height(), 480);
    assert!(marker_line(&report).starts_with("NEXA_DESKTOP_OK "));
}

#[test]
fn fixture_reports_placeholders_not_silent_text() {
    let (report, _) = paint_fixture().expect("fixture paints");
    assert_eq!(report.draw_text_commands, 4);
    assert_eq!(
        report.stats.diagnostics,
        vec![
            // `Item 2 שלום` mixes Hebrew into an otherwise-
            // Latin fixture; the closed ADR-0063 subset fails it closed —
            // labelled placeholder + counted diagnostic, frame proceeds.
            "desktop-unsupported-script",
            "desktop-native-leaf-placeholder",
        ],
        "impl-2 admits Latin/Greek/Cyrillic LTR only; out-of-subset text is a labelled placeholder (RND-INV-11)"
    );
    assert_eq!(report.stats.placeholders, 2);
    assert_eq!(report.focus_indicator_commands, 1);
}

#[test]
fn placeholder_is_visibly_distinct_from_surface() {
    // The translucent magenta field must differ from the surface colour so an
    // empty text run is never invisible (fail-visible, RND-INV-11).
    let commands = vec![Command::DrawImagePlaceholder {
        node: node(),
        rect: rect(0, 0, 256, 256),
        source: "assets/x.bin".to_owned(),
        paint: TokenId::new("outline"),
    }];
    let fb = paint(&list(commands)).expect("paint succeeds");
    let surface = px(&fb, 3, 4);
    let placeholder = px(&fb, 2, 2);
    assert_ne!(surface, placeholder);
    assert_eq!(
        placeholder,
        [0xff, 0x7f, 0xff, 0xff],
        "interior keeps the translucent placeholder field"
    );
}

// --- 13F-impl-2 (ADR-0063): face gate, subset admission, real text ink ---

fn pipeline() -> nexa_ui::text::TextPipeline {
    nexa_ui::text::TextPipeline::bundled(nexa_ui::text::FontScale::One)
        .expect("bundled text pipeline")
}

fn shaped_for(pipeline: &nexa_ui::text::TextPipeline, text: &str) -> nexa_ui::text::ShapedText {
    use nexa_ui::layout::{TextDirection, TextMetrics as _, TextRequest, TextRole};
    pipeline
        .shape(TextRequest {
            utf8: text,
            role: TextRole::Body,
            direction: TextDirection::Ltr,
            max_width: None,
            metrics: pipeline.metrics_id(),
        })
        .expect("shape succeeds")
}

fn draw_text_list(pipeline: &nexa_ui::text::TextPipeline, text: &str) -> DisplayList {
    let shaped = shaped_for(pipeline, text);
    let mut text_list = list(vec![Command::DrawText {
        node: node(),
        frame: rect(0, 0, 4096, 4096),
        text: text.to_owned(),
        dir: Direction::Ltr,
        paint: TokenId::new("on_surface"),
        shaped,
    }]);
    // A draw_text command is only admissible against the metrics identity
    // its runs were shaped with (ADR-0063 — viewport metrics equality).
    {
        use nexa_ui::layout::TextMetrics as _;
        text_list.viewport.metrics_id = pipeline.metrics_id().0.clone();
    }
    text_list
}

fn paint_with_pipeline(
    pipeline: &nexa_ui::text::TextPipeline,
    list: &DisplayList,
) -> Result<nexa_desktop::Framebuffer, PaintError> {
    let theme = Theme::light();
    let mut painter =
        nexa_desktop::Painter::new(&theme, DENSITY, lu(8192), lu(8192), pipeline.stack())?;
    painter.paint(list)?;
    Ok(painter.finish()?.0)
}

fn near_black_pixels(fb: &nexa_desktop::Framebuffer) -> usize {
    fb.pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[0] < 90 && px[1] < 90 && px[2] < 90)
        .count()
}

#[test]
fn face_gate_accepts_the_committed_record() {
    let pipeline = pipeline();
    nexa_desktop::assert_faces_match_committed_record(pipeline.stack())
        .expect("committed faces match the pinned record");
}

#[test]
fn face_gate_refuses_a_drifted_face() {
    use nexa_desktop::FaceGateError;
    let pipeline = pipeline();
    let stack = pipeline.stack();
    let mut expected: [&str; 10] = nexa_desktop::EXPECTED_FACE_SHA256;
    expected[0] = "00".repeat(32).leak();
    let error = nexa_desktop::text::verify_face_digests(stack.faces(), &expected)
        .expect_err("tampered digest must be refused");
    let FaceGateError::Drift { index, slot, .. } = error else {
        panic!("expected drift error, got {error:?}");
    };
    assert_eq!(index, 0);
    assert_eq!(slot, nexa_ui::text::FontSlot::SansLatin);
}

#[test]
fn latin_draw_text_paints_visible_ink() {
    let pipeline = pipeline();
    let text_list = draw_text_list(&pipeline, "Item 1");
    let fb = paint_with_pipeline(&pipeline, &text_list).expect("latin subset paints");
    assert!(
        near_black_pixels(&fb) > 50,
        "Latin text must leave visible ink, found {} dark pixels",
        near_black_pixels(&fb)
    );
}

#[test]
fn out_of_subset_text_paints_labelled_placeholder() {
    let pipeline = pipeline();
    // Hebrew is outside the closed Latin/Greek/Cyrillic subset (ADR-0063 §3):
    // visible labelled placeholder + `desktop-unsupported-script`, frame proceeds.
    let text_list = draw_text_list(&pipeline, "Item 2 שלום");
    let theme = Theme::light();
    let mut painter =
        nexa_desktop::Painter::new(&theme, DENSITY, lu(8192), lu(8192), pipeline.stack())
            .expect("init");
    painter.paint(&text_list).expect("frame proceeds");
    let (fb, stats) = painter.finish().expect("balanced");
    assert_eq!(
        stats.diagnostics,
        vec!["desktop-unsupported-script".to_owned()]
    );
    assert_eq!(stats.placeholders, 1);
    assert_eq!(
        px(&fb, 2, 2),
        [0xff, 0x7f, 0xff, 0xff],
        "placeholder field stays visible (RND-INV-11)"
    );
}

#[test]
fn mixed_metrics_refuse_the_frame() {
    let pipeline = pipeline();
    let text_list = draw_text_list(&pipeline, "Item 1");
    let mut wrong = text_list;
    wrong.viewport.metrics_id = "bogus/metrics".to_owned();
    let theme = Theme::light();
    let mut painter =
        nexa_desktop::Painter::new(&theme, DENSITY, lu(8192), lu(8192), pipeline.stack())
            .expect("init");
    let error = painter
        .paint(&wrong)
        .expect_err("metrics mismatch refuses the frame");
    assert!(matches!(error, PaintError::MetricsIdMismatch { .. }));
}

#[test]
fn face_index_outside_stack_refuses_the_frame() {
    let pipeline = pipeline();
    let mut text_list = draw_text_list(&pipeline, "Item 1");
    if let Command::DrawText { shaped, .. } = &mut text_list.commands[0] {
        for line in &mut shaped.lines {
            for run in &mut line.runs {
                run.face = 250;
            }
        }
    }
    let theme = Theme::light();
    let mut painter =
        nexa_desktop::Painter::new(&theme, DENSITY, lu(8192), lu(8192), pipeline.stack())
            .expect("init");
    let error = painter
        .paint(&text_list)
        .expect_err("face index refuses the frame");
    assert!(matches!(error, PaintError::UnknownFace { index: 250 }));
}

#[test]
fn canonical_empty_shape_draws_nothing() {
    let pipeline = pipeline();
    let text_list = draw_text_list(&pipeline, "");
    let theme = Theme::light();
    let mut painter =
        nexa_desktop::Painter::new(&theme, DENSITY, lu(8192), lu(8192), pipeline.stack())
            .expect("init");
    painter.paint(&text_list).expect("empty shape paints");
    let (_fb, stats) = painter.finish().expect("balanced");
    assert_eq!(stats.diagnostics, Vec::<String>::new());
    assert_eq!(stats.placeholders, 0);
}
