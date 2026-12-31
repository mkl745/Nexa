//! X11 presentation + event loop via the vendored `x11rb` (ADR-0061, as
//! amended 2026-12-31 for 13F-impl-3; PD-45 item 3; PD-46).
//!
//! Scope (impl-3): one top-level window; the event loop blocks in `poll(2)`
//! on the X11 connection fd (via the vendored `rustix` — already in the
//! approved impl-1 dependency set; no new crate, no new unsafe site).
//! Presentation remains core `XPutImage` only (MIT-SHM deliberately
//! **not** used); the image bytes are identical to the impl-1 path.
//!
//! Event handling is split in two layers:
//! * [`handle_x_event`] — pure dispatch from a parsed [`Event`] into the
//!   [`DesktopSession`]; no X I/O. The integration tests drive this with
//!   synthetic events (key/click/resize/focus/close round trips).
//! * [`WindowSession`] — owns the connection, window, GC, keymap and atoms;
//!   provides `present`, `poll(2)`-based blocking, and the scripted
//!   scenario.
//!
//! Host byte order: the swizzle assumes a little-endian host (x86_64 CI and
//! all current targets). A big-endian host fails rather than presenting
//! wrong colours.

use std::error::Error;
use std::fmt;

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ButtonPressEvent, ButtonReleaseEvent, ClientMessageEvent, ConfigureNotifyEvent,
    ConnectionExt as _, CreateGCAux, CreateWindowAux, EventMask, ImageFormat, KeyButMask,
    KeyPressEvent, KeyReleaseEvent, MotionNotifyEvent, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::input::{Keymap, SHIFT_MASK};
use crate::painter::Framebuffer;
use crate::session::DesktopSession;

/// Presentation/window failures — all fail-closed; never fall back to a guessed path.
#[derive(Debug)]
pub enum PresentError {
    /// `$DISPLAY` unset or the server refused the connection.
    Connect(String),
    /// Root depth is not 24/32 TrueColor; the payload is the reported depth.
    UnsupportedDepth(u8),
    /// The host is not little-endian (ZPixmap byte order would be wrong).
    BigEndianHost,
    /// Any protocol-level failure from x11rb.
    Protocol(String),
    /// The server keymap does not bind a keysym the scripted scenario needs.
    KeymapMissing(u32),
}

impl fmt::Display for PresentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connect(msg) => write!(f, "cannot connect to X11 ($DISPLAY): {msg}"),
            Self::UnsupportedDepth(depth) => write!(
                f,
                "X11 screen has depth {depth}; 13F-impl-1 requires 24/32-bit TrueColor (set a TrueColor visual or use a different X server)"
            ),
            Self::BigEndianHost => write!(
                f,
                "host is not little-endian; ZPixmap swizzle for depth 24/32 not implemented (documented limitation)"
            ),
            Self::Protocol(msg) => write!(f, "X11 protocol error: {msg}"),
            Self::KeymapMissing(keysym) => write!(
                f,
                "the X server keymap does not bind keysym 0x{keysym:04x}; the scripted verify scenario cannot run against this keymap"
            ),
        }
    }
}

impl Error for PresentError {}

impl From<x11rb::errors::ConnectError> for PresentError {
    fn from(error: x11rb::errors::ConnectError) -> Self {
        Self::Connect(error.to_string())
    }
}

impl From<x11rb::errors::ConnectionError> for PresentError {
    fn from(error: x11rb::errors::ConnectionError) -> Self {
        Self::Connect(error.to_string())
    }
}

impl From<x11rb::errors::ReplyOrIdError> for PresentError {
    fn from(error: x11rb::errors::ReplyOrIdError) -> Self {
        Self::Protocol(error.to_string())
    }
}

impl From<x11rb::errors::ReplyError> for PresentError {
    fn from(error: x11rb::errors::ReplyError) -> Self {
        Self::Protocol(error.to_string())
    }
}

impl From<std::io::Error> for PresentError {
    fn from(error: std::io::Error) -> Self {
        Self::Protocol(error.to_string())
    }
}

/// Atoms the window needs for a WM to deliver close requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WmAtoms {
    /// `WM_PROTOCOLS`.
    pub protocols: Atom,
    /// `WM_DELETE_WINDOW`.
    pub delete_window: Atom,
}

/// The event mask the v0.1 window selects (core protocol only), composed as
/// a raw bitmask because `EventMask` has no `BitOr`/`union` in this binding.
const EVENT_MASK_BITS: u32 = 1 << 0      // KeyPress
    | 1 << 1      // KeyRelease
    | 1 << 2      // ButtonPress
    | 1 << 3      // ButtonRelease
    | 1 << 6      // PointerMotion
    | 1 << 15     // Exposure
    | 1 << 17     // StructureNotify
    | 1 << 21; // FocusChange

fn event_mask() -> EventMask {
    EventMask::from(EVENT_MASK_BITS)
}

/// One mapped toplevel window plus its X connection state.
///
/// Create with [`WindowSession::create`]; drive with [`WindowSession::next_event`]
/// and [`WindowSession::poll_event`]; present with [`WindowSession::present`].
pub struct WindowSession {
    conn: RustConnection,
    window: x11rb::protocol::xproto::Window,
    gc: u32,
    root: x11rb::protocol::xproto::Window,
    depth: u8,
    keymap: Keymap,
    atoms: WmAtoms,
    /// `false` while the window is unmapped (`UnmapNotify`); present calls
    /// are skipped (design §7: stop presenting; process stays alive).
    visible: bool,
}

impl std::fmt::Debug for WindowSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowSession")
            .field("window", &self.window)
            .field("depth", &self.depth)
            .field("visible", &self.visible)
            .finish()
    }
}

impl WindowSession {
    /// Connect, fail-closed on non-24/32 TrueColor depths, create the
    /// window (core `XPutImage` presentation only — MIT-SHM deferred), set
    /// the WM protocol property, and fetch the `GetKeyboardMapping`
    /// keymap. Does **not** wait for the first paint; the caller runs the
    /// event loop ([`WindowSession::next_event`]).
    ///
    /// # Errors
    /// Any [`PresentError`] — the caller reports it and exits non-zero.
    pub fn create(title: &str, width: u32, height: u32) -> Result<Self, PresentError> {
        #[cfg(target_endian = "big")]
        {
            let _ = (title, width, height);
            return Err(PresentError::BigEndianHost);
        }
        #[cfg(target_endian = "little")]
        {
            let (conn, screen_num) = RustConnection::connect(None)?;
            let screen = &conn.setup().roots[screen_num];
            let depth = screen.root_depth;
            if depth != 24 && depth != 32 {
                return Err(PresentError::UnsupportedDepth(depth));
            }
            let root = screen.root;
            let width = u16::try_from(width)
                .map_err(|_| PresentError::Protocol("width exceeds X11 u16".to_owned()))?;
            let height = u16::try_from(height)
                .map_err(|_| PresentError::Protocol("height exceeds X11 u16".to_owned()))?;

            let window = conn.generate_id()?;
            conn.create_window(
                depth,
                window,
                root,
                0,
                0,
                width,
                height,
                0,
                WindowClass::INPUT_OUTPUT,
                screen.root_visual,
                &CreateWindowAux::new()
                    .background_pixel(0)
                    .event_mask(event_mask()),
            )?;
            conn.change_property8(
                x11rb::protocol::xproto::PropMode::REPLACE,
                window,
                AtomEnum::WM_NAME,
                AtomEnum::STRING,
                title.as_bytes(),
            )?;
            let protocols = conn.intern_atom(false, b"WM_PROTOCOLS")?.reply()?.atom;
            let delete_window = conn.intern_atom(false, b"WM_DELETE_WINDOW")?.reply()?.atom;
            conn.change_property32(
                x11rb::protocol::xproto::PropMode::REPLACE,
                window,
                protocols,
                AtomEnum::ATOM,
                &[delete_window],
            )?;

            let min = conn.setup().min_keycode;
            let max = conn.setup().max_keycode;
            let count = max
                .checked_sub(min)
                .map_or(0, |delta| delta.saturating_add(1));
            let mapping = conn.get_keyboard_mapping(min, count)?.reply()?;
            let keymap = Keymap::from_reply(min, mapping.keysyms_per_keycode, &mapping.keysyms);

            let gc = conn.generate_id()?;
            conn.create_gc(gc, window, &CreateGCAux::new())?;
            conn.map_window(window)?;
            conn.flush()?;

            Ok(Self {
                conn,
                window,
                gc,
                root,
                depth,
                keymap,
                atoms: WmAtoms {
                    protocols,
                    delete_window,
                },
                visible: true,
            })
        }
    }

    /// The fetched server keymap (levels 0/1 selected by the caller).
    #[must_use]
    pub fn keymap(&self) -> &Keymap {
        &self.keymap
    }

    /// The WM atoms (for the pure event handler and tests).
    #[must_use]
    pub fn atoms(&self) -> WmAtoms {
        self.atoms
    }

    /// The window id (tests/diagnostics).
    #[must_use]
    pub fn window(&self) -> u32 {
        self.window
    }

    /// Mark the window mapped/unmapped (drives present suppression).
    pub fn note_visibility(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Present the framebuffer via core `XPutImage`. Identical bytes to the
    /// impl-1 path. Skipped while the window is unmapped.
    ///
    /// # Errors
    /// Any [`PresentError`].
    pub fn present(&mut self, framebuffer: &Framebuffer) -> Result<(), PresentError> {
        if !self.visible {
            return Ok(());
        }
        let width = u16::try_from(framebuffer.width())
            .map_err(|_| PresentError::Protocol("framebuffer width exceeds X11 u16".to_owned()))?;
        let height = u16::try_from(framebuffer.height())
            .map_err(|_| PresentError::Protocol("framebuffer height exceeds X11 u16".to_owned()))?;
        let image = rgba_to_zpixmap(framebuffer.pixels());
        self.conn.put_image(
            ImageFormat::Z_PIXMAP,
            self.window,
            self.gc,
            width,
            height,
            0,
            0,
            0,
            self.depth,
            &image,
        )?;
        self.conn.flush()?;
        Ok(())
    }

    /// Wait for the next event, blocking in `poll(2)` on the X11 fd.
    ///
    /// The fd comes from `x11rb`'s `AsFd`; `poll(2)` is the vendored
    /// `rustix` implementation (same syscall, safe API, no new crate).
    /// v0.1 arms no frame timer (§7 idle-stop holds trivially: no
    /// animations are commissioned for this slice).
    ///
    /// # Errors
    /// Any [`PresentError`].
    pub fn next_event(&self) -> Result<Event, PresentError> {
        loop {
            // Drain what x11rb already buffered (no syscall on the fast path).
            if let Some(event) = self.conn.poll_for_event()? {
                return Ok(event);
            }
            let mut fds = [rustix::event::PollFd::new(
                self.conn.stream(),
                rustix::event::PollFlags::IN,
            )];
            rustix::event::poll(&mut fds, None)
                .map_err(|error| PresentError::Protocol(format!("poll(2): {error}")))?;
        }
    }

    /// Non-blocking: the next buffered event, if any.
    ///
    /// # Errors
    /// Any [`PresentError`].
    pub fn poll_event(&self) -> Result<Option<Event>, PresentError> {
        Ok(self.conn.poll_for_event()?)
    }

    /// Send a synthetic core event to our own window (the scripted verify
    /// scenario uses this; the server delivers the event through the
    /// normal path).
    ///
    /// # Errors
    /// Any [`PresentError`].
    pub fn send_event_to_self<E>(&self, event_mask: EventMask, event: E) -> Result<(), PresentError>
    where
        E: Into<[u8; 32]>,
    {
        self.conn
            .send_event(false, self.window, event_mask, event)?;
        self.conn.flush()?;
        Ok(())
    }

    /// Send the scripted verify scenario as synthetic core events delivered
    /// by the server (no human input; deterministic order):
    ///
    /// `Tab` (focus Button→TextField), `h`, `i` (engine-owned edit, bound
    /// value becomes `"hi"`), `Tab` (focus TextField→Button), `Return`
    /// (activate Button ⇒ `on_click` ⇒ marker `clicks=1`), then
    /// `WM_DELETE_WINDOW` (client message; the loop then exits cleanly).
    ///
    /// # Errors
    /// [`PresentError::KeymapMissing`] when the server keymap does not bind
    /// a needed keysym; otherwise any [`PresentError`].
    pub fn send_scripted_scenario(&self) -> Result<(), PresentError> {
        use x11rb::protocol::xproto::{CLIENT_MESSAGE_EVENT, KEY_PRESS_EVENT};
        let send_key = |keysym: u32| -> Result<(), PresentError> {
            let (keycode, shift) = self
                .keymap
                .find_keysym(keysym)
                .ok_or(PresentError::KeymapMissing(keysym))?;
            let event = KeyPressEvent {
                response_type: KEY_PRESS_EVENT,
                detail: keycode,
                sequence: 0,
                time: 0,
                root: self.root,
                event: self.window,
                child: x11rb::NONE,
                root_x: 0,
                root_y: 0,
                event_x: 0,
                event_y: 0,
                state: if shift {
                    KeyButMask::SHIFT
                } else {
                    KeyButMask::from(0u16)
                },
                same_screen: true,
            };
            self.send_event_to_self(EventMask::KEY_PRESS, event)
        };
        send_key(crate::input::XK_TAB)?;
        send_key(u32::from(b'h'))?;
        send_key(u32::from(b'i'))?;
        send_key(crate::input::XK_TAB)?;
        send_key(crate::input::XK_RETURN)?;
        let event = ClientMessageEvent {
            response_type: CLIENT_MESSAGE_EVENT,
            format: 32,
            sequence: 0,
            window: self.window,
            type_: self.atoms.protocols,
            data: [self.atoms.delete_window, 0, 0, 0, 0].into(),
        };
        self.send_event_to_self(EventMask::STRUCTURE_NOTIFY, event)
    }

    /// Destroy the window (clean exit path).
    ///
    /// # Errors
    /// Any [`PresentError`].
    pub fn destroy(self) -> Result<(), PresentError> {
        self.conn.destroy_window(self.window)?;
        self.conn.flush()?;
        Ok(())
    }
}

/// Pure dispatch from a parsed X11 [`Event`] into the [`DesktopSession`].
///
/// Returns `Ok(true)` when the loop should exit (close request), `Ok(false)`
/// otherwise. **No X I/O happens here** — the integration tests drive this
/// with synthetic events. Map/Unmap visibility is handled by the caller
/// (it owns the window); both are a no-op here.
///
/// # Errors
/// Layout failures surfacing from relayout (`ConfigureNotify`).
pub fn handle_x_event(
    session: &mut DesktopSession,
    keymap: &Keymap,
    atoms: WmAtoms,
    event: &Event,
) -> Result<bool, PresentError> {
    match event {
        Event::Expose(_) | Event::MapNotify(_) | Event::UnmapNotify(_) => {
            session.mark_dirty();
        }
        Event::KeyPress(KeyPressEvent { detail, state, .. }) => {
            let shift = u16::from(*state) & SHIFT_MASK != 0;
            if let Some(keysym) = keymap.keysym(*detail, shift) {
                session.handle_key_press(keysym, shift);
            }
        }
        Event::KeyRelease(KeyReleaseEvent { detail, state, .. }) => {
            let shift = u16::from(*state) & SHIFT_MASK != 0;
            if let Some(keysym) = keymap.keysym(*detail, shift) {
                session.handle_key_release(keysym, shift);
            }
        }
        Event::ButtonPress(ButtonPressEvent {
            detail,
            event_x,
            event_y,
            ..
        }) => {
            session.handle_button_press(i64::from(*event_x), i64::from(*event_y), *detail);
        }
        Event::ButtonRelease(ButtonReleaseEvent {
            detail,
            event_x,
            event_y,
            ..
        }) => {
            session.handle_button_release(i64::from(*event_x), i64::from(*event_y), *detail);
        }
        Event::MotionNotify(MotionNotifyEvent {
            event_x, event_y, ..
        }) => {
            session.handle_motion(i64::from(*event_x), i64::from(*event_y));
        }
        Event::ConfigureNotify(ConfigureNotifyEvent { width, height, .. }) => {
            session
                .handle_configure(u32::from(*width), u32::from(*height))
                .map_err(PresentError::Protocol)?;
        }
        Event::FocusIn(_) => session.handle_focus_in(),
        Event::FocusOut(_) => session.handle_focus_out(),
        Event::ClientMessage(ClientMessageEvent {
            type_,
            format: 32,
            data,
            ..
        }) => {
            if *type_ == atoms.protocols && data.as_data32()[0] == atoms.delete_window {
                session.handle_close_request();
                return Ok(true);
            }
        }
        Event::DestroyNotify(_) => {
            session.handle_close_request();
            return Ok(true);
        }
        _ => {}
    }
    Ok(false)
}

/// RGBA8 → ZPixmap little-endian bytes (B,G,R,X order for depth 24/32).
#[cfg(target_endian = "little")]
fn rgba_to_zpixmap(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_to_zpixmap_swaps_channels() {
        let px = [10u8, 20, 30, 40];
        assert_eq!(rgba_to_zpixmap(&px), vec![30, 20, 10, 40]);
    }
}
