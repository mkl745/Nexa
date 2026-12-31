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
    let mut painter = nexa_desktop::Painter::new(&theme, DENSITY, lu(8192), lu(8192))?;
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
    let mut painter =
        nexa_desktop::Painter::new(&theme, DENSITY, lu(8192), lu(8192)).expect("init");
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
            "desktop-placeholder-text",
            "desktop-placeholder-text",
            "desktop-placeholder-text",
            "desktop-placeholder-text",
            "desktop-native-leaf-placeholder",
        ],
        "impl-1 paints text as labelled placeholders (RND-INV-11); impl-2 owns real rasterization"
    );
    assert_eq!(report.stats.placeholders, 5);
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
