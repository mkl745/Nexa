//! X11 core-protocol input normalization for the 13F-impl-3 desktop slice
//! (ADR-0061 amendment, `docs/decisions/ADR-0061-linux-display-subsystem-x11-first.md`).
//!
//! Everything in this module is host-independent and pure: the keymap is a
//! value supplied by the caller (fetched once from the server at window
//! creation, or constructed synthetically by tests), and px→LU conversion is
//! the shared engine rule (RA §8.2, integer floor). No X connection is
//! required to normalize — the tests exercise every mapping without a server.

use nexa_ui::layout::Lu;
use nexa_ui::render::renderer::{DensityRatio, px_to_lu};

/// Core-protocol keysym bound to Backspace (`XK_BackSpace`).
pub const XK_BACKSPACE: u32 = 0xff08;
/// Core-protocol keysym bound to Tab (`XK_Tab` / `ISO_Left_Tab` shares `0xff09`).
pub const XK_TAB: u32 = 0xff09;
/// Core-protocol keysym bound to Return (`XK_Return`).
pub const XK_RETURN: u32 = 0xff0d;
/// Core-protocol keysym bound to Escape (`XK_Escape`).
pub const XK_ESCAPE: u32 = 0xff1b;
/// Core-protocol keysym bound to space (`XK_space` == `0x20`).
pub const XK_SPACE: u32 = 0x20;
/// Core-protocol keysym bound to Delete (`XK_Delete`).
pub const XK_DELETE: u32 = 0xffff;
/// Core-protocol keysym bound to Left (`XK_Left`).
pub const XK_LEFT: u32 = 0xff51;
/// Core-protocol keysym bound to Up (`XK_Up`).
pub const XK_UP: u32 = 0xff52;
/// Core-protocol keysym bound to Right (`XK_Right`).
pub const XK_RIGHT: u32 = 0xff53;
/// Core-protocol keysym bound to Down (`XK_Down`).
pub const XK_DOWN: u32 = 0xff54;

/// `Shift` bit in the event `state` mask (core protocol modifier byte).
pub const SHIFT_MASK: u16 = 0x0001;

/// A snapshot of the core-protocol keyboard mapping (`GetKeyboardMapping`),
/// restricted in effect to levels 0 (unshifted) and 1 (shifted). Level
/// selection ignores Caps Lock/Num Lock, exactly as the ADR-0061 amendment
/// scopes it (v0.1; no `XKB`/`libxkbcommon` involvement).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap {
    min_keycode: u8,
    keysyms_per_keycode: u8,
    /// One row per keycode, starting at `min_keycode`; each row carries the
    /// server's keysyms-per-keycode entries (extra levels are retained but
    /// never selected).
    rows: Vec<Vec<u32>>,
}

impl Keymap {
    /// Build from a `GetKeyboardMapping` reply: `min_keycode` (from the
    /// connection setup), the reply's `keysyms_per_keycode`, and the flat
    /// keysym list. Malformed/empty mappings yield an empty keymap
    /// (every lookup fails closed to `None`).
    #[must_use]
    pub fn from_reply(min_keycode: u8, keysyms_per_keycode: u8, keysyms: &[u32]) -> Self {
        let per = usize::from(keysyms_per_keycode);
        // A u8 row count can never exceed 255, and the X protocol caps
        // keysyms_per_keycode at 255; chunks() on an empty slice yields
        // nothing (an empty keymap).
        let rows = if per == 0 {
            Vec::new()
        } else {
            keysyms.chunks(per).map(<[u32]>::to_vec).collect()
        };
        Self {
            min_keycode,
            keysyms_per_keycode,
            rows,
        }
    }

    /// The keysym bound to `keycode` at the selected level, or `None` when
    /// the keycode is out of range, the row is empty, or the level is
    /// unbound (keysym `0`). Shift selects level 1, clamped to the row
    /// length (servers that report a single level per keycode degrade to
    /// level 0 for all modifiers).
    #[must_use]
    pub fn keysym(&self, keycode: u8, shift: bool) -> Option<u32> {
        let index = usize::from(keycode.checked_sub(self.min_keycode)?);
        let row = self.rows.get(index)?;
        if row.is_empty() {
            return None;
        }
        let level = if shift { 1.min(row.len() - 1) } else { 0 };
        match row[level] {
            0 => None,
            keysym => Some(keysym),
        }
    }

    /// Reverse lookup used by the scripted verify scenario: the
    /// `(keycode, shift)` pair that yields `keysym`, preferring the
    /// unshifted level. `None` when the keymap does not bind the keysym.
    #[must_use]
    pub fn find_keysym(&self, keysym: u32) -> Option<(u8, bool)> {
        for (index, row) in self.rows.iter().enumerate() {
            if row.first() == Some(&keysym) {
                let code = u8::try_from(index).ok()?.checked_add(self.min_keycode)?;
                return Some((code, false));
            }
            if row.get(1) == Some(&keysym) {
                let code = u8::try_from(index).ok()?.checked_add(self.min_keycode)?;
                return Some((code, true));
            }
        }
        None
    }

    /// Number of keycode rows in the mapping.
    #[must_use]
    pub fn keycode_count(&self) -> usize {
        self.rows.len()
    }
}

/// The engine-facing key classification of a keysym (ADR-0061 amendment §3).
///
/// Printable keys are limited to ASCII `0x21..=0x7E` (space handled as
/// `Space`) and the Latin-1 range `0xA0..=0xFF`; everything else is
/// `Unmapped` and carries no engine action in v0.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopKey {
    /// `Tab` (Shift+Tab is carried by the `shift` bit, not a different key).
    Tab,
    /// `Return`.
    Enter,
    /// Space.
    Space,
    /// Escape — deliberately unmapped for engine actions (parity with the web slice).
    Escape,
    /// Backspace.
    Backspace,
    /// Delete — unmapped in v0.1 (the design admits only backspace editing).
    Delete,
    /// Left arrow.
    Left,
    /// Right arrow.
    Right,
    /// Up arrow — unmapped in v0.1.
    Up,
    /// Down arrow — unmapped in v0.1.
    Down,
    /// A printable single character (ASCII or Latin-1; LTR only).
    Text(char),
    /// Anything else: no engine action in v0.1.
    Unmapped(u32),
}

/// Classify a keysym into [`DesktopKey`].
#[must_use]
pub fn classify_keysym(keysym: u32) -> DesktopKey {
    match keysym {
        XK_TAB => DesktopKey::Tab,
        XK_RETURN => DesktopKey::Enter,
        XK_SPACE => DesktopKey::Space,
        XK_ESCAPE => DesktopKey::Escape,
        XK_BACKSPACE => DesktopKey::Backspace,
        XK_DELETE => DesktopKey::Delete,
        XK_LEFT => DesktopKey::Left,
        XK_UP => DesktopKey::Up,
        XK_RIGHT => DesktopKey::Right,
        XK_DOWN => DesktopKey::Down,
        k if (0x21..=0x7e).contains(&k) => {
            char::from_u32(k).map_or(DesktopKey::Unmapped(k), DesktopKey::Text)
        }
        k if (0xa0..=0xff).contains(&k) => {
            char::from_u32(k).map_or(DesktopKey::Unmapped(k), DesktopKey::Text)
        }
        k => DesktopKey::Unmapped(k),
    }
}

/// Normalized pointer button: only `Button1` activates in v0.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerButton {
    /// Core-protocol `Button1` (left click).
    Primary,
    /// Any other button: recorded, never dispatched (wheel is Button4/5).
    Other(u8),
}

/// Normalize a core-protocol `ButtonPress/Release` `detail` field.
#[must_use]
pub fn normalize_button(detail: u8) -> PointerButton {
    match detail {
        1 => PointerButton::Primary,
        other => PointerButton::Other(other),
    }
}

/// Convert a device-pixel point to LU (integer floor, RA §8.2).
#[must_use]
pub fn px_to_lu_point(x_px: i64, y_px: i64, density: DensityRatio) -> (Lu, Lu) {
    (px_to_lu(x_px, density), px_to_lu(y_px, density))
}

/// Device-pixel viewport extent → LU extent (integer floor).
///
/// # Errors
/// A string naming the input when the floor yields zero (a zero-sized
/// viewport is not layable; iconified windows are handled by the caller
/// with the previous viewport retained).
pub fn px_extent_to_lu(size_px: i64, density: DensityRatio) -> Result<Lu, String> {
    let lu = px_to_lu(size_px, density);
    if lu.raw() == 0 {
        return Err(format!(
            "extent {size_px}px floors to 0 LU at density {density:?}"
        ));
    }
    Ok(lu)
}
