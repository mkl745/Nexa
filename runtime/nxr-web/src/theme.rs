//! Theme snapshot handed to the host inside the frame artifact (ADR-0058).
//!
//! impl-1 pins the snapshot form: the artifact carries the theme identity
//! (`theme_id`) and a token → `rrggbbaa` (lowercase hex) map resolved inside
//! Rust at frame time — the same "host receives list + theme; identity
//! recorded" contract the Android 10.5i renderer uses (`docs/ui/NATIVE_PIXEL_RENDERER.md`).
//! The host never re-reads theme sources; an unknown token in a command fails
//! the frame closed (see `artifact::validate_artifact`), exactly as a missing
//! token is a hard diagnostic on Android.

use nexa_ui::graphics::Theme;

/// Resolved theme payload: identity plus the token table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeSnapshot {
    /// Identity of the theme the engine shaped this frame with.
    pub theme_id: String,
    /// `(token, "rrggbbaa")` pairs in the theme's table order.
    pub tokens: Vec<(String, String)>,
}

/// Snapshot every colour token defined by `theme`.
#[must_use]
pub fn snapshot(theme: &Theme) -> ThemeSnapshot {
    let tokens = theme
        .color_tokens()
        .into_iter()
        .map(|(token, color)| {
            (
                token.0,
                format!(
                    "{:02x}{:02x}{:02x}{:02x}",
                    color.r, color.g, color.b, color.a
                ),
            )
        })
        .collect();
    ThemeSnapshot {
        theme_id: theme.id().0.clone(),
        tokens,
    }
}
