//! X11 presentation via the vendored `x11rb` (ADR-0061; PD-45 item 3; PD-46).
//!
//! Scope (impl-1): connect to `$DISPLAY`, fail-closed on any screen depth
//! other than 24/32-bit TrueColor (naming the depth), create one input-output
//! top-level window, paint once on the first `Expose`, present via core
//! `XPutImage` (MIT-SHM deliberately **not** used — see PD-45 item 3), then
//! destroy and return. No event dispatch beyond the first paint; input is
//! 13F-impl-3.
//!
//! Host byte order: the swizzle assumes a little-endian host (x86_64 CI and
//! all current targets). A big-endian host would need a true swizzle; the
//! check is explicit and fails rather than presenting wrong colours.

use std::error::Error;
use std::fmt;

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ConnectionExt as _, CreateGCAux, CreateWindowAux, EventMask, ImageFormat, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::painter::Framebuffer;

/// Presentation failures — all fail-closed; never fall back to a guessed path.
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
    /// The server never delivered an event we can paint on (timeout/closed).
    NoPaintEvent,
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
            Self::NoPaintEvent => write!(f, "X11 connection closed before any Paintable event"),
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

/// Creates one window presenting `framebuffer` once via core `XPutImage`.
///
/// Blocks until the first paint completes (or the connection drops). Under
/// Xvfb this returns promptly after `MapNotify`/`Expose`.
///
/// # Errors
/// Any [`PresentError`] — the caller reports it and exits non-zero.
pub fn present_once(framebuffer: &Framebuffer, title: &str) -> Result<(), PresentError> {
    #[cfg(target_endian = "big")]
    {
        let _ = (framebuffer, title);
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
        let width = u16::try_from(framebuffer.width())
            .map_err(|_| PresentError::Protocol("framebuffer width exceeds X11 u16".to_owned()))?;
        let height = u16::try_from(framebuffer.height())
            .map_err(|_| PresentError::Protocol("framebuffer height exceeds X11 u16".to_owned()))?;

        let window = conn.generate_id()?;
        conn.create_window(
            depth,
            window,
            screen.root,
            0,
            0,
            width,
            height,
            0,
            WindowClass::INPUT_OUTPUT,
            screen.root_visual,
            &CreateWindowAux::new()
                .background_pixel(0)
                .event_mask(EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY),
        )?;
        conn.change_property8(
            x11rb::protocol::xproto::PropMode::REPLACE,
            window,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            title.as_bytes(),
        )?;
        conn.map_window(window)?;
        conn.flush()?;

        // Xvfb delivers Expose after MapNotify; paint on the first of either.
        loop {
            let event = conn.wait_for_event()?;
            match event {
                Event::Expose(_) | Event::MapNotify(_) => break,
                _ => continue,
            }
        }

        let gc = conn.generate_id()?;
        conn.create_gc(gc, window, &CreateGCAux::new())?;
        let image = rgba_to_zpixmap(framebuffer.pixels(), depth);
        conn.put_image(
            ImageFormat::Z_PIXMAP,
            window,
            gc,
            width,
            height,
            0,
            0,
            0,
            depth,
            &image,
        )?;
        conn.flush()?;
        // Give the server one round trip to consume the image before closing.
        let _ = conn.get_input_focus()?.reply()?;

        conn.destroy_window(window)?;
        conn.flush()?;
        Ok(())
    }
}

/// RGBA8 → ZPixmap little-endian bytes (B,G,R,X order for depth 24/32).
#[cfg(target_endian = "little")]
fn rgba_to_zpixmap(rgba: &[u8], _depth: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    out
}
