//! Graphics primitives for 9E: colour model, paint tokens, theme tables,
//! inset decoration, and image/vector-asset policy
//! (`docs/ui/GRAPHICS_TYPOGRAPHY.md` §§12–13, ADR-0026).
//!
//! Colour values exist **only** in the theme table (§12.1, GFX-R-02): scenes
//! and display lists carry [`TokenId`] identities, and [`Theme::color`] is the
//! one pure lookup that resolves them (GFX-R-04, GFX-INV-1/2). Nothing here
//! computes layout geometry (GFX-R-01): [`inset_rect`] only derives a
//! decoration rectangle *inside* a frame the Layout IR already produced
//! (§12.2, GFX-INV-3).
//!
//! The `typography` column of the §13.2 `Theme` structure is
//! [`crate::text::TypographyTable`] — it is identical for every built-in
//! theme in MVP 4, and the font-scale multiplier is a separate host input
//! (`ACCESSIBILITY.md` §7), so the two are kept as independent inputs rather
//! than a theme × scale matrix.

use std::collections::BTreeMap;
use std::fmt;

use crate::layout::{Lu, Rect};

/// Paint identity carried by the scene and display list (GFX-R-02).
///
/// MVP 4 token names come from the built-in tables below; the type is a
/// string newtype so a future validated custom table (OQ-GFX-02, 9G) can
/// reuse the same identity without an engine change.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TokenId(pub String);

impl TokenId {
    /// Builds a token identity from its table name.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }
}

impl fmt::Display for TokenId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The §13.3 colour token names (the complete MVP 4 set).
pub mod color_tokens {
    use super::TokenId;

    /// Page/container background.
    pub const SURFACE: &str = "surface";
    /// Body text, glyphs.
    pub const ON_SURFACE: &str = "on_surface";
    /// Button fill.
    pub const PRIMARY: &str = "primary";
    /// Button label.
    pub const ON_PRIMARY: &str = "on_primary";
    /// Borders, input outline.
    pub const OUTLINE: &str = "outline";
    /// Focus indicator.
    pub const FOCUS_RING: &str = "focus_ring";
    /// Disabled fills.
    pub const DISABLED_SURFACE: &str = "disabled_surface";
    /// Disabled text.
    pub const DISABLED_ON_SURFACE: &str = "disabled_on_surface";
    /// Error accents.
    pub const ERROR: &str = "error";

    /// All colour tokens in table order (§13.3).
    pub const ALL: [&str; 9] = [
        SURFACE,
        ON_SURFACE,
        PRIMARY,
        ON_PRIMARY,
        OUTLINE,
        FOCUS_RING,
        DISABLED_SURFACE,
        DISABLED_ON_SURFACE,
        ERROR,
    ];

    /// Convenience constructor.
    #[must_use]
    pub fn id(name: &str) -> TokenId {
        TokenId::new(name)
    }
}

/// The §13.2 `shape` map tokens (radius and border width values).
pub mod shape_tokens {
    /// Corner radius for rounded rectangles (§12.3), in LU.
    pub const CORNER_RADIUS: &str = "corner_radius";
    /// Inset border width (§12.3), in LU.
    pub const BORDER_WIDTH: &str = "border_width";

    /// All shape tokens in table order.
    pub const ALL: [&str; 2] = [CORNER_RADIUS, BORDER_WIDTH];
}

/// sRGB colour, 8 bits per channel, straight (non-premultiplied) alpha
/// (§12.1). No wide gamut, HDR, or colour profiles in MVP 4 (OQ-GFX-04).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgba8 {
    /// Red channel 0–255.
    pub r: u8,
    /// Green channel 0–255.
    pub g: u8,
    /// Blue channel 0–255.
    pub b: u8,
    /// Straight alpha 0–255.
    pub a: u8,
}

impl Rgba8 {
    /// Builds a colour from channels.
    #[must_use]
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Parses `#RRGGBB` (the palette notation of §13.3).
    ///
    /// # Panics
    ///
    /// Panics on malformed literals — every call site is a built-in constant.
    #[must_use]
    pub const fn from_hex(hex: &str) -> Self {
        let bytes = hex.as_bytes();
        assert!(
            bytes.len() == 7 && bytes[0] == b'#',
            "colour literal must be #RRGGBB"
        );
        Self {
            r: hex_pair(bytes, 1),
            g: hex_pair(bytes, 3),
            b: hex_pair(bytes, 5),
            a: 255,
        }
    }
}

const fn hex_pair(bytes: &[u8], index: usize) -> u8 {
    (hex_digit(bytes[index]) << 4) | hex_digit(bytes[index + 1])
}

const fn hex_digit(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        b'A'..=b'F' => byte - b'A' + 10,
        _ => panic!("invalid hex digit"),
    }
}

/// Theme identity (§13.4): a host/runtime input, never a program decision.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ThemeId(pub String);

impl ThemeId {
    /// Builds a theme identity from its table name.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }
}

impl fmt::Display for ThemeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The §13.2 `mode` column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeMode {
    /// Light palette.
    Light,
    /// Dark palette.
    Dark,
    /// Either high-contrast palette (§8.2).
    HighContrast,
}

/// Distinct "unresolved paint" diagnostic (§15, GFX-INV-1): the node is never
/// silently painted with a default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaintDiagnostic {
    /// The token that has no value in the active theme.
    pub token: TokenId,
}

impl fmt::Display for PaintDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unresolved paint token `{}`", self.token)
    }
}

impl std::error::Error for PaintDiagnostic {}

/// Distinct placeholder diagnostic for an unresolvable image/asset
/// (GFX-R-08, §15): never a blank area that looks intentional.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetDiagnostic {
    /// The asset reference that could not be resolved.
    pub source: String,
    /// Labelled reason (no `E####` code is allocated, GT §15).
    pub reason: String,
}

impl fmt::Display for AssetDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "asset `{}`: {}", self.source, self.reason)
    }
}

impl std::error::Error for AssetDiagnostic {}

/// One theme table (§13.2 `color` + `shape` columns; see the module docs for
/// where `typography` lives).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    id: ThemeId,
    mode: ThemeMode,
    colors: BTreeMap<TokenId, Rgba8>,
    shapes: BTreeMap<TokenId, Lu>,
}

impl Theme {
    /// The four built-in MVP 4 themes (§13.4).
    ///
    /// # Errors
    ///
    /// Returns `None` for any id outside the built-in set (custom brand
    /// themes need OQ-GFX-02's format, which does not exist).
    #[must_use]
    pub fn builtin(id: &str) -> Option<Self> {
        match id {
            "nexa-light" => Some(Self::light()),
            "nexa-dark" => Some(Self::dark()),
            "nexa-high-contrast-light" => Some(Self::high_contrast_light()),
            "nexa-high-contrast-dark" => Some(Self::high_contrast_dark()),
            _ => None,
        }
    }

    /// Ids of every built-in theme, in §13.4 order.
    pub const BUILTIN_IDS: [&'static str; 4] = [
        "nexa-light",
        "nexa-dark",
        "nexa-high-contrast-light",
        "nexa-high-contrast-dark",
    ];

    /// The light palette (§13.3; `disabled_on_surface` adjusted from the
    /// provisional `#8C8C8C` to `#808080` so the §8 pair meets ≥3:1 — see
    /// the impl report decision ledger).
    #[must_use]
    pub fn light() -> Self {
        Self::from_parts(
            "nexa-light",
            ThemeMode::Light,
            [
                ("surface", "#FFFFFF"),
                ("on_surface", "#1A1A1A"),
                ("primary", "#1B5E9B"),
                ("on_primary", "#FFFFFF"),
                ("outline", "#6E6E6E"),
                ("focus_ring", "#0B57D0"),
                ("disabled_surface", "#E8E8E8"),
                ("disabled_on_surface", "#808080"),
                ("error", "#B3261E"),
            ],
        )
    }

    /// The dark palette (§13.3; `disabled_on_surface` adjusted from `#6E6E6E`
    /// to `#757575` so the §8 pair meets ≥3:1).
    #[must_use]
    pub fn dark() -> Self {
        Self::from_parts(
            "nexa-dark",
            ThemeMode::Dark,
            [
                ("surface", "#121212"),
                ("on_surface", "#E6E6E6"),
                ("primary", "#7FB3E0"),
                ("on_primary", "#0B1B2A"),
                ("outline", "#9A9A9A"),
                ("focus_ring", "#A8C7FA"),
                ("disabled_surface", "#2A2A2A"),
                ("disabled_on_surface", "#757575"),
                ("error", "#F2B8B5"),
            ],
        )
    }

    /// High contrast on light (§8.2: same token names, values meeting the
    /// §8 high-contrast targets).
    #[must_use]
    pub fn high_contrast_light() -> Self {
        Self::from_parts(
            "nexa-high-contrast-light",
            ThemeMode::HighContrast,
            [
                ("surface", "#FFFFFF"),
                ("on_surface", "#000000"),
                ("primary", "#003366"),
                ("on_primary", "#FFFFFF"),
                ("outline", "#000000"),
                ("focus_ring", "#0B57D0"),
                ("disabled_surface", "#FFFFFF"),
                ("disabled_on_surface", "#000000"),
                ("error", "#7A0000"),
            ],
        )
    }

    /// High contrast on dark (§8.2).
    #[must_use]
    pub fn high_contrast_dark() -> Self {
        Self::from_parts(
            "nexa-high-contrast-dark",
            ThemeMode::HighContrast,
            [
                ("surface", "#000000"),
                ("on_surface", "#FFFFFF"),
                ("primary", "#A8C7FA"),
                ("on_primary", "#000000"),
                ("outline", "#FFFFFF"),
                ("focus_ring", "#A8C7FA"),
                ("disabled_surface", "#000000"),
                ("disabled_on_surface", "#FFFFFF"),
                ("error", "#FFB4AB"),
            ],
        )
    }

    fn from_parts(id: &str, mode: ThemeMode, colors: [(&str, &str); 9]) -> Self {
        let mut color_map = BTreeMap::new();
        for (name, hex) in colors {
            color_map.insert(TokenId::new(name), Rgba8::from_hex(hex));
        }
        // Placeholder shape values (D9: the default palette is a labelled
        // placeholder): 4 dp radius, 1 dp border.
        let mut shapes = BTreeMap::new();
        shapes.insert(TokenId::new(shape_tokens::CORNER_RADIUS), dp(4));
        shapes.insert(TokenId::new(shape_tokens::BORDER_WIDTH), dp(1));
        Self {
            id: ThemeId::new(id),
            mode,
            colors: color_map,
            shapes,
        }
    }

    /// This theme's identity.
    #[must_use]
    pub fn id(&self) -> &ThemeId {
        &self.id
    }

    /// This theme's mode.
    #[must_use]
    pub fn mode(&self) -> ThemeMode {
        self.mode
    }

    /// Pure token → colour lookup (GFX-R-04: same theme identity, same value
    /// on every host).
    ///
    /// # Errors
    ///
    /// [`PaintDiagnostic`] when the token has no value here (GFX-INV-1).
    pub fn color(&self, token: &TokenId) -> Result<Rgba8, PaintDiagnostic> {
        self.colors
            .get(token)
            .copied()
            .ok_or_else(|| PaintDiagnostic {
                token: token.clone(),
            })
    }

    /// Pure token → shape value (`radius_lu` or `border_width_lu`, §13.2).
    ///
    /// # Errors
    ///
    /// [`PaintDiagnostic`] when the token has no value here (GFX-INV-1).
    pub fn shape(&self, token: &TokenId) -> Result<Lu, PaintDiagnostic> {
        self.shapes
            .get(token)
            .copied()
            .ok_or_else(|| PaintDiagnostic {
                token: token.clone(),
            })
    }

    /// Every colour token this theme defines (table order).
    #[must_use]
    pub fn color_tokens(&self) -> Vec<(TokenId, Rgba8)> {
        self.colors.iter().map(|(k, v)| (k.clone(), *v)).collect()
    }
}

const fn dp(value: i32) -> Lu {
    Lu::from_raw(value * 64)
}

/// Paint order within a node (§12.2), appended to the display list in this
/// order by 9D; 9E supplies the rule so both sides agree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PaintStage {
    /// 1. Background fill (rect / rounded rect, inset 0).
    Background,
    /// 2. Children.
    Children,
    /// 3. Border (inset stroke, width from a token).
    Border,
    /// 4. Focus ring (if this node holds focus; above children).
    FocusRing,
}

/// The canonical §12.2 paint order.
pub const PAINT_ORDER: [PaintStage; 4] = [
    PaintStage::Background,
    PaintStage::Children,
    PaintStage::Border,
    PaintStage::FocusRing,
];

/// Derives a decoration rectangle strictly inside `frame` (§12.2, GFX-R-01:
/// nothing may extend outside the frame). Shrinking saturates at zero size —
/// an inset of a degenerate frame is degenerate, never negative.
#[must_use]
pub fn inset_rect(frame: Rect, width_lu: i32) -> Rect {
    let width = width_lu.max(0);
    // Saturating shrink: over-wide insets collapse to a zero-size band that
    // still sits inside the frame (an inset never escapes, GFX-INV-3).
    let axis = |origin: Lu, extent: Lu| -> (Lu, Lu) {
        let extent_raw = extent.raw().max(0);
        let inner = (i64::from(extent_raw) - 2 * i64::from(width)).max(0) as i32;
        let shift = width.min(extent_raw);
        (
            Lu::from_raw(origin.raw().saturating_add(shift)),
            Lu::from_raw(inner),
        )
    };
    let (x, width_out) = axis(frame.x, frame.width);
    let (y, height_out) = axis(frame.y, frame.height);
    Rect {
        x,
        y,
        width: width_out,
        height: height_out,
    }
}

/// The visible-focus indicator geometry (A11Y §6.4): the `focus_ring` token
/// drawn inset within the focused node's frame — never outside it
/// (GFX-INV-3), never the only interaction cue (review-level, A11Y §6.4).
#[must_use]
pub fn focus_ring_rect(frame: Rect, ring_width_lu: i32) -> Rect {
    inset_rect(frame, ring_width_lu)
}

/// MVP 4 image policy (§12.5): `Image(source, a11y_label)` is an asset
/// reference with **no decoding pipeline** (OQ-GFX-03/GFX-R-08) — every image
/// resolves to a token-filled placeholder sized by the Layout IR, plus this
/// diagnostic. Vector assets are build-time raster sources (Phase 10+); there
/// is no runtime path-parse-and-draw requirement and none is implemented.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImagePlaceholder {
    /// The asset reference as written in the committed tree.
    pub source: String,
    /// Token that fills the placeholder rect.
    pub fill_token: TokenId,
    /// Why this is a placeholder and not pixels.
    pub diagnostic: AssetDiagnostic,
}

/// Resolves an image reference to the MVP 4 placeholder (never blank, never
/// silently "loaded": GFX-R-08).
#[must_use]
pub fn image_placeholder(source: &str) -> ImagePlaceholder {
    ImagePlaceholder {
        source: source.to_owned(),
        fill_token: TokenId::new(color_tokens::SURFACE),
        diagnostic: AssetDiagnostic {
            source: source.to_owned(),
            reason: "image decoding is not in MVP 4 (OQ-GFX-03); \
                     token-filled placeholder with Layout IR size"
                .to_owned(),
        },
    }
}

/// WCAG 2.1 contrast ratio between two opaque colours (§8 targets).
///
/// This is a data lint for token values (T-GFX-CONTRAST) and a host preview
/// helper — it is **not** part of the metrics path (TXT-R-07 does not apply
/// to contrast arithmetic).
#[must_use]
pub fn contrast_ratio(a: Rgba8, b: Rgba8) -> f64 {
    let luminance = |c: Rgba8| -> f64 {
        let channel = |value: u8| -> f64 {
            let v = f64::from(value) / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b)
    };
    let (la, lb) = (luminance(a), luminance(b));
    let (lighter, darker) = if la >= lb { (la, lb) } else { (lb, la) };
    (lighter + 0.05) / (darker + 0.05)
}

#[cfg(test)]
mod tests;
