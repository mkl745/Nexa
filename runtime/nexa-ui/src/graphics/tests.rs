//! 9E graphics tests: T-GFX-* obligations of
//! `GRAPHICS_TYPOGRAPHY.md` §16 plus the GFX-INV-* invariants.

use super::{
    PAINT_ORDER, PaintStage, Rgba8, Theme, ThemeMode, TokenId, color_tokens, contrast_ratio,
    focus_ring_rect, image_placeholder, inset_rect, shape_tokens,
};
use crate::layout::{Lu, Rect, TextDirection, TextMetrics, TextRole};
use crate::text::{FontScale, TextPipeline};

fn all_themes() -> Vec<Theme> {
    Theme::BUILTIN_IDS
        .iter()
        .map(|id| Theme::builtin(id).expect("built-in theme"))
        .collect()
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(
        Lu::from_raw(x),
        Lu::from_raw(y),
        Lu::from_raw(w),
        Lu::from_raw(h),
    )
    .expect("valid rect")
}

#[test]
fn t_gfx_tok_every_token_resolves_in_every_builtin_theme() {
    // T-GFX-TOK: the complete §13.3 colour set and the §13.2 shape set
    // resolve in all four built-ins; no silent defaults.
    for theme in all_themes() {
        for name in color_tokens::ALL {
            let value = theme
                .color(&TokenId::new(name))
                .unwrap_or_else(|_| panic!("{} resolves in {}", name, theme.id()));
            assert_eq!(value.a, 255, "straight alpha palette is opaque");
        }
        for name in shape_tokens::ALL {
            let value = theme
                .shape(&TokenId::new(name))
                .unwrap_or_else(|_| panic!("{} resolves in {}", name, theme.id()));
            assert!(value.raw() > 0, "shape values are positive");
        }
        // Built-ins never carry an unresolved token (GFX-INV-1 closure).
        assert_eq!(theme.color_tokens().len(), 9);
    }
}

#[test]
fn t_gfx_tok_unresolved_token_is_a_distinct_diagnostic() {
    // GFX-INV-1 / §15: unresolved → diagnostic, never a default colour.
    let theme = Theme::light();
    let missing = TokenId::new("brand_primary");
    let diagnostic = theme.color(&missing).expect_err("must not resolve");
    assert_eq!(diagnostic.token, missing);
    assert!(diagnostic.to_string().contains("unresolved paint token"));
    // Same shape diagnostic path.
    let shape_diagnostic = theme.shape(&missing).expect_err("must not resolve");
    assert_eq!(shape_diagnostic.token, missing);
}

#[test]
fn t_gfx_contrast_default_pairs_meet_aa() {
    // §8 default targets: text ≥4.5, focus/border ≥3, disabled ≥3.
    for (id, text_min, focus_min, disabled_min) in
        [("nexa-light", 4.5, 3.0, 3.0), ("nexa-dark", 4.5, 3.0, 3.0)]
    {
        let theme = Theme::builtin(id).expect("theme");
        let color = |name: &str| theme.color(&TokenId::new(name)).expect("token");
        let pairs: [(&str, &str, f64); 5] = [
            (color_tokens::ON_SURFACE, color_tokens::SURFACE, text_min),
            (color_tokens::ON_PRIMARY, color_tokens::PRIMARY, text_min),
            (color_tokens::FOCUS_RING, color_tokens::SURFACE, focus_min),
            (color_tokens::OUTLINE, color_tokens::SURFACE, focus_min),
            (
                color_tokens::DISABLED_ON_SURFACE,
                color_tokens::DISABLED_SURFACE,
                disabled_min,
            ),
        ];
        for (fg, bg, minimum) in pairs {
            let ratio = contrast_ratio(color(fg), color(bg));
            assert!(
                ratio >= minimum,
                "{id}: {fg} on {bg} = {ratio:.2}:1 < {minimum}:1"
            );
        }
    }
}

#[test]
fn t_gfx_contrast_high_contrast_pairs_meet_aaa() {
    // §8 high-contrast targets: text/button ≥7, focus/border ≥4.5,
    // disabled ≥4.5.
    for id in ["nexa-high-contrast-light", "nexa-high-contrast-dark"] {
        let theme = Theme::builtin(id).expect("theme");
        let color = |name: &str| theme.color(&TokenId::new(name)).expect("token");
        let pairs: [(&str, &str, f64); 5] = [
            (color_tokens::ON_SURFACE, color_tokens::SURFACE, 7.0),
            (color_tokens::ON_PRIMARY, color_tokens::PRIMARY, 7.0),
            (color_tokens::FOCUS_RING, color_tokens::SURFACE, 4.5),
            (color_tokens::OUTLINE, color_tokens::SURFACE, 4.5),
            (
                color_tokens::DISABLED_ON_SURFACE,
                color_tokens::DISABLED_SURFACE,
                4.5,
            ),
        ];
        for (fg, bg, minimum) in pairs {
            let ratio = contrast_ratio(color(fg), color(bg));
            assert!(
                ratio >= minimum,
                "{id}: {fg} on {bg} = {ratio:.2}:1 < {minimum}:1"
            );
        }
        assert_eq!(theme.mode(), ThemeMode::HighContrast);
    }
}

#[test]
fn t_gfx_inset_decoration_never_leaves_the_frame() {
    // T-GFX-INSET / GFX-INV-3: every inset rect is inside its frame.
    for frame in [
        rect(0, 0, 1920, 1280),
        rect(-64, 32, 300, 100),
        rect(10, 10, 8, 8),
        rect(0, 0, 0, 0),
        rect(5, 5, 64, 64),
    ] {
        for width in [0, 1, 64, 512] {
            let inner = inset_rect(frame, width);
            assert!(inner.width.raw() >= 0 && inner.height.raw() >= 0);
            assert!(
                inner.x.raw() >= frame.x.raw()
                    && inner.y.raw() >= frame.y.raw()
                    && inner.x.raw() + inner.width.raw() <= frame.x.raw() + frame.width.raw()
                    && inner.y.raw() + inner.height.raw() <= frame.y.raw() + frame.height.raw(),
                "inset {width} of {frame:?} escaped to {inner:?}"
            );
        }
    }
    // Saturates instead of going negative.
    let tiny = inset_rect(rect(0, 0, 10, 10), 64);
    assert_eq!(tiny.width, Lu::ZERO);
    assert_eq!(tiny.height, Lu::ZERO);
    // Negative widths are treated as zero (never grow the rect).
    let grown = inset_rect(rect(0, 0, 100, 100), -5);
    assert_eq!(grown, rect(0, 0, 100, 100));

    // Focus ring uses the same inset rule (A11Y §6.4).
    let frame = rect(100, 100, 320, 64);
    let ring = focus_ring_rect(frame, 64);
    assert!(
        ring.x.raw() > frame.x.raw(),
        "ring visibly inside the frame"
    );

    // §12.2 canonical paint order.
    assert_eq!(
        PAINT_ORDER,
        [
            PaintStage::Background,
            PaintStage::Children,
            PaintStage::Border,
            PaintStage::FocusRing
        ]
    );
}

#[test]
fn t_gfx_token_equality_across_hosts_is_the_same_lookup() {
    // GFX-INV-2 / GFX-R-04: same theme identity → same value; the lookup is
    // a pure table read (two independent loads agree byte-for-byte).
    for id in Theme::BUILTIN_IDS {
        let a = Theme::builtin(id).expect("theme");
        let b = Theme::builtin(id).expect("theme");
        assert_eq!(a, b, "{id} is deterministic");
        for name in color_tokens::ALL {
            let token = TokenId::new(name);
            assert_eq!(
                a.color(&token).expect("token"),
                b.color(&token).expect("token")
            );
        }
    }
    // Unknown theme ids are rejected — no silent fallback (§13.4).
    assert!(Theme::builtin("brand-acme").is_none());
}

#[test]
fn t_gfx_inv4_theme_change_alters_no_lu_value() {
    // GFX-INV-4 / A11Y-INV-6: a theme or contrast change alters neither
    // `metrics_id` nor any shaped metric — paint only. The theme is not an
    // input to the text pipeline, so two pipelines (whatever themes a host
    // later pairs with them) share one identity and identical geometry.
    let pipeline = TextPipeline::bundled(FontScale::One).expect("pipeline");
    let request = crate::layout::TextRequest {
        utf8: "Paint does not move boxes",
        role: TextRole::Body,
        max_width: Some(Lu::from_raw(400)),
        direction: TextDirection::Ltr,
        metrics: pipeline.metrics_id(),
    };
    let before = pipeline.shape(request).expect("shape").to_json();
    // Theme ids exist independently; resolving them changes no text input.
    let light = Theme::light();
    let dark = Theme::dark();
    assert_ne!(light.id(), dark.id());
    let after = pipeline.shape(request).expect("shape").to_json();
    assert_eq!(before, after, "shaping is theme-independent");
    assert_eq!(light.color(&TokenId::new("surface")).expect("s").a, 255);
}

#[test]
fn t_gfx_image_placeholder_is_labelled_never_blank() {
    // GFX-R-08: every MVP 4 image resolves to a visibly distinct placeholder
    // with a diagnostic (§12.5: no decoding exists).
    let placeholder = image_placeholder("assets/hero.png");
    assert_eq!(placeholder.fill_token, TokenId::new(color_tokens::SURFACE));
    assert!(placeholder.diagnostic.reason.contains("not in MVP 4"));
    assert_eq!(placeholder.diagnostic.source, "assets/hero.png");
    assert!(placeholder.diagnostic.to_string().contains("hero.png"));
}

#[test]
fn t_gfx_colour_model_round_trip() {
    // §12.1: sRGB 8-bit straight alpha; #RRGGBB literals parse as opaque.
    let white = Rgba8::from_hex("#FFFFFF");
    assert_eq!(white, Rgba8::new(255, 255, 255, 255));
    let primary = Rgba8::from_hex("#1B5E9B");
    assert_eq!(
        (primary.r, primary.g, primary.b, primary.a),
        (0x1B, 0x5E, 0x9B, 255)
    );
    // Sanity for the contrast helper: black on white is the WCAG maximum.
    let ratio = contrast_ratio(Rgba8::from_hex("#000000"), Rgba8::from_hex("#FFFFFF"));
    assert!((ratio - 21.0).abs() < 1e-9, "got {ratio}");
    // Known §13.3 anchor: light `primary` on `surface` ≈ 6.7:1 (AA pass).
    let light = Theme::light();
    let primary_ratio = contrast_ratio(
        light
            .color(&TokenId::new(color_tokens::PRIMARY))
            .expect("p"),
        light
            .color(&TokenId::new(color_tokens::SURFACE))
            .expect("s"),
    );
    assert!(primary_ratio >= 4.5, "got {primary_ratio}");
}
