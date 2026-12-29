//! Minimal RFC 6455 WebSocket server support (opt-in, off by default).
//!
//! Scope (Phase 13B design §5): handshake, frame codec, close semantics and
//! route opt-in. No extensions are offered or accepted, no subprotocol is
//! auto-negotiated (static allow-list only), and no automatic pings are sent —
//! the library answers peer pings with pongs and nothing else.
//!
//! **Erratum (recorded in the impl-3 report):** design §5.2 quotes the magic
//! string `258EAFA5-E914-47DA-95CA-5AB5A6C58437`. RFC 6455 §1.3 defines
//! `258EAFA5-E914-47DA-95CA-C5AB0DC85B11`; the design value does not reproduce
//! the RFC's worked accept key (`s3pPLMBiTxaQ9kYGzzhZRbK+xOo=`). This module
//! implements the RFC value, the only reading consistent with "RFC 6455
//! handshake" and the design's own §5.6 gates. The design document is left
//! untouched; the erratum is flagged for owner ratification in the report.
//!
//! Notes:
//! * Only plain-TCP connections can observe a graceful shutdown request from
//!   inside the frame loop (via the configured read deadline + a local poll).
//!   `nexa_tls::TlsStream` does not honor read deadlines, so a WebSocket over
//!   TLS observes shutdown on its next inbound frame instead — documented
//!   limitation, not silently claimed.
//! * Handshake failures are answered before any upgrade; the connection is
//!   closed afterwards (`Connection: close`).
//! * Raw frame payloads are never logged.

use std::fmt;
use std::io::{BufReader, Read};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use nexa_net::Transport;

use crate::json::Value;
use crate::log::Level;
use crate::server::{Counters, Shared, http_date};
use crate::types::{HttpError, Method, Request, Status};

mod sha1;

/// RFC 6455 §1.3 magic GUID concatenated with `Sec-WebSocket-Key` to compute
/// `Sec-WebSocket-Accept`. See the module erratum note.
const WS_ACCEPT_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// How long a WebSocket read waits before re-checking the shutdown flag.
/// Short polls keep a blocking worker responsive to drain requests without
/// burning CPU (idle connections sleep between wakeups).
const READ_POLL: Duration = Duration::from_millis(100);
/// Sleep between deadline-triggered wakeups while waiting for a frame.
const READ_POLL_SLEEP: Duration = Duration::from_millis(25);

/// Maximum size of a control-frame payload (RFC 6455 §5.5).
const MAX_CONTROL_PAYLOAD: usize = 125;

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

/// WebSocket route configuration (Phase 13B design §5.2).
///
/// The default is **fail-closed**: no origins are allowed (so a browser
/// same-origin check cannot be bypassed by accident), no subprotocols are
/// offered and no protocol is required. Explicit `with_allow_origins(["*"])`
/// opts out of the Origin check; everything else stays strict.
#[derive(Debug, Clone)]
pub struct WsConfig {
    /// Maximum reassembled message size in bytes (default 1 MiB).
    pub max_message_bytes: usize,
    /// Maximum single-frame payload size in bytes (default 256 KiB).
    pub max_frame_bytes: usize,
    /// Allowed `Origin` values (exact match). `["*"]` allows any origin.
    /// Empty (default) rejects every upgrade with `403`.
    pub allow_origins: Vec<String>,
    /// Static subprotocol allow-list offered by this route. Selection is
    /// intersection with the client's offer, in server-list order.
    pub protocols: Vec<String>,
    /// When true and no offered subprotocol matches the static list, the
    /// upgrade fails with `400` instead of completing without a protocol.
    pub require_protocol: bool,
}

impl Default for WsConfig {
    fn default() -> Self {
        WsConfig {
            max_message_bytes: 1024 * 1024,
            max_frame_bytes: 256 * 1024,
            allow_origins: Vec::new(),
            protocols: Vec::new(),
            require_protocol: false,
        }
    }
}

impl WsConfig {
    /// Empty (fail-closed) configuration with default caps.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the reassembled-message cap in bytes.
    pub fn with_max_message_bytes(mut self, bytes: usize) -> Self {
        self.max_message_bytes = bytes;
        self
    }

    /// Sets the per-frame payload cap in bytes.
    pub fn with_max_frame_bytes(mut self, bytes: usize) -> Self {
        self.max_frame_bytes = bytes;
        self
    }

    /// Sets the origin allow-list. `["*"]` allows any origin.
    pub fn with_allow_origins<I, S>(mut self, origins: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.allow_origins = origins.into_iter().map(Into::into).collect();
        self
    }

    /// Sets the static subprotocol allow-list offered by this route.
    pub fn with_protocols<I, S>(mut self, protocols: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.protocols = protocols.into_iter().map(Into::into).collect();
        self
    }

    /// Requires a negotiated subprotocol; upgrades without a match fail `400`.
    pub fn with_require_protocol(mut self, require: bool) -> Self {
        self.require_protocol = require;
        self
    }
}

// ---------------------------------------------------------------------------
// Public message / handler / error types
// ---------------------------------------------------------------------------

/// One complete, reassembled inbound WebSocket message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsMessage {
    /// Text message (validated UTF-8).
    Text(String),
    /// Binary message.
    Binary(Vec<u8>),
}

/// Errors from WebSocket operations.
#[derive(Debug)]
pub enum WsError {
    /// I/O failure on the connection (including peer reset).
    Io(std::io::Error),
    /// The session is closed; no further frames may be sent.
    Closed,
    /// An outbound message exceeds the configured caps.
    MessageTooLarge,
}

impl fmt::Display for WsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WsError::Io(err) => write!(f, "websocket I/O error: {err}"),
            WsError::Closed => write!(f, "websocket session is closed"),
            WsError::MessageTooLarge => write!(f, "websocket message exceeds the configured cap"),
        }
    }
}

impl std::error::Error for WsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            WsError::Io(err) => Some(err),
            WsError::Closed | WsError::MessageTooLarge => None,
        }
    }
}

impl From<std::io::Error> for WsError {
    fn from(err: std::io::Error) -> Self {
        WsError::Io(err)
    }
}

/// Application handler for a WebSocket route (Phase 13B design §5).
///
/// Called after the `101` upgrade succeeds. Returning an error drops the
/// connection without a close frame (abnormal termination, RFC 6455 §7.1.7).
pub trait WsHandler: Send + Sync + 'static {
    /// Processes one inbound message. `ws` allows sending frames in response.
    fn on_message(&self, message: WsMessage, ws: &mut WsSession<'_>) -> Result<(), WsError>;
}

impl<F> WsHandler for F
where
    F: Fn(WsMessage, &mut WsSession<'_>) -> Result<(), WsError> + Send + Sync + 'static,
{
    fn on_message(&self, message: WsMessage, ws: &mut WsSession<'_>) -> Result<(), WsError> {
        self(message, ws)
    }
}

// ---------------------------------------------------------------------------
// Base64 (RFC 4648), strict
// ---------------------------------------------------------------------------

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn sextet(byte: u8) -> Option<u32> {
    match byte {
        b'A'..=b'Z' => Some(u32::from(byte - b'A')),
        b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Strict RFC 4648 base64 decoder: rejects invalid characters, misplaced
/// padding, non-multiple-of-4 lengths and non-canonical trailing bits.
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    if text.len() % 4 != 0 {
        return None;
    }
    let bytes = text.as_bytes();
    let chunk_count = bytes.len() / 4;
    let mut out = Vec::with_capacity(chunk_count * 3);
    for (index, chunk) in bytes.chunks_exact(4).enumerate() {
        let padding = chunk.iter().filter(|&&c| c == b'=').count();
        if padding > 2 {
            return None;
        }
        if padding != 0 && index != chunk_count - 1 {
            return None;
        }
        let symbols = 4 - padding;
        let mut value = 0u32;
        for (offset, &byte) in chunk.iter().enumerate() {
            value <<= 6;
            if offset < symbols {
                value |= sextet(byte)?;
            }
        }
        // Canonical encoding: unused bits in the final quantum must be zero.
        // With 4-sextet staging the spare bits live at bits 6..7 (one '=')
        // and bits 12..15 (two '=').
        if padding == 1 && (value >> 6) & 0x03 != 0 {
            return None;
        }
        if padding == 2 && (value >> 12) & 0x0F != 0 {
            return None;
        }
        out.push(((value >> 16) & 0xFF) as u8);
        if symbols >= 3 {
            out.push(((value >> 8) & 0xFF) as u8);
        }
        if symbols == 4 {
            out.push((value & 0xFF) as u8);
        }
    }
    Some(out)
}

/// RFC 4648 base64 encoder with padding.
fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let value = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_ALPHABET[((value >> 18) & 0x3F) as usize] as char);
        out.push(B64_ALPHABET[((value >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() >= 2 {
            B64_ALPHABET[((value >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() == 3 {
            B64_ALPHABET[(value & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Computes RFC 7230/7230 token check for subprotocol values.
fn is_token(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().all(|b| {
            matches!(
                b,
                b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'-' | b'.' | b'^'
                    | b'_' | b'`' | b'|' | b'~' | b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z'
            )
        })
}

/// RFC 6455 §7.4.1 on-wire close codes that a peer MAY send. Everything else
/// (0-999, 1004, 1005, 1006, 1015, 1016-2999, 5000+) is reserved and fails
/// with `1002`.
fn is_valid_peer_close_code(code: u16) -> bool {
    matches!(code, 1000..=1003 | 1007..=1014 | 3000..=4999)
}

// ---------------------------------------------------------------------------
// Handshake (Phase 13B design §5.2)
// ---------------------------------------------------------------------------

/// Successful validation of an upgrade request.
#[derive(Debug)]
struct UpgradePlan {
    /// Value for the `Sec-WebSocket-Accept` response header.
    accept: String,
    /// Statically negotiated subprotocol to echo, if any matched.
    protocol: Option<String>,
}

fn bad_request(message: impl Into<String>) -> HttpError {
    HttpError::new(Status::BAD_REQUEST, "websocket_handshake", message)
}

/// An upgrade attempt is recognized by the presence of any WebSocket-specific
/// header (or a `Connection` header carrying the `upgrade` token). A request
/// without any of these is a plain HTTP request to a WS route, not an upgrade.
fn upgrade_intent(request: &Request) -> bool {
    if request.headers.get("upgrade").is_some()
        || request.headers.get("sec-websocket-key").is_some()
        || request.headers.get("sec-websocket-version").is_some()
        || request.headers.get("sec-websocket-protocol").is_some()
        || request.headers.get("sec-websocket-extensions").is_some()
    {
        return true;
    }
    request
        .headers
        .get("connection")
        .map(|value| {
            value
                .split(',')
                .any(|token| token.trim().eq_ignore_ascii_case("upgrade"))
        })
        .unwrap_or(false)
}

/// Validates the request as a WebSocket handshake and computes the 101 plan.
///
/// Error contract: plain requests to a WS route (or non-`GET` requests) fail
/// with `403` (fail-closed, design §5.2); requests that *are* upgrade attempts
/// but carry malformed fields fail with `400`.
fn validate_upgrade(request: &Request, config: &WsConfig) -> Result<UpgradePlan, HttpError> {
    if request.method != Method::Get || !upgrade_intent(request) {
        return Err(HttpError::new(
            Status::FORBIDDEN,
            "websocket_upgrade_required",
            "this route requires a WebSocket upgrade",
        ));
    }

    if request.http_minor != 1 {
        return Err(bad_request("WebSocket requires HTTP/1.1"));
    }
    if !request.body.is_empty() {
        return Err(bad_request("upgrade request must not carry a body"));
    }
    if request.headers.get("host").is_none() {
        return Err(bad_request("missing Host header"));
    }

    if request.headers.get_all("upgrade").len() != 1 {
        return Err(bad_request("expected exactly one Upgrade header"));
    }
    let upgrade = request
        .headers
        .get("upgrade")
        .map(str::trim)
        .unwrap_or_default();
    if !upgrade.eq_ignore_ascii_case("websocket") {
        return Err(bad_request("Upgrade must be 'websocket'"));
    }

    let connection = request
        .headers
        .get_all("connection")
        .into_iter()
        .collect::<Vec<_>>()
        .join(",");
    if !connection
        .split(',')
        .any(|token| token.trim().eq_ignore_ascii_case("upgrade"))
    {
        return Err(bad_request("Connection must include the 'Upgrade' token"));
    }

    if request.headers.get_all("sec-websocket-key").len() != 1 {
        return Err(bad_request("expected exactly one Sec-WebSocket-Key header"));
    }
    let key = request
        .headers
        .get("sec-websocket-key")
        .map(str::trim)
        .unwrap_or_default();
    match base64_decode(key) {
        Some(bytes) if bytes.len() == 16 => {}
        _ => {
            return Err(bad_request(
                "Sec-WebSocket-Key must be base64 of exactly 16 bytes",
            ));
        }
    }

    if request.headers.get_all("sec-websocket-version").len() != 1 {
        return Err(bad_request(
            "expected exactly one Sec-WebSocket-Version header",
        ));
    }
    let version = request
        .headers
        .get("sec-websocket-version")
        .map(str::trim)
        .unwrap_or_default();
    if version != "13" {
        return Err(bad_request("Sec-WebSocket-Version must be '13'"));
    }

    // Origin: fail-closed. Missing Origin with a configured allow-list (and an
    // absent allow-list in general) is rejected unless `*` was configured.
    let wildcard = config.allow_origins.iter().any(|origin| origin == "*");
    let origin = request.headers.get("origin").map(str::trim);
    let origin_allowed = wildcard
        || origin
            .is_some_and(|origin| config.allow_origins.iter().any(|allowed| allowed == origin));
    if !origin_allowed {
        return Err(HttpError::new(
            Status::FORBIDDEN,
            "origin_not_allowed",
            "origin not allowed for this WebSocket route",
        ));
    }

    // Subprotocol: static intersect only. No client value is echoed unless it
    // is a token present in the route's static list (in server-list order).
    let offered: Vec<String> = request
        .headers
        .get_all("sec-websocket-protocol")
        .into_iter()
        .flat_map(|value| value.split(','))
        .map(|token| token.trim().to_string())
        .filter(|token| is_token(token))
        .collect();
    let protocol = config
        .protocols
        .iter()
        .filter(|candidate| is_token(candidate))
        .find(|candidate| offered.iter().any(|offered| offered == candidate.as_str()))
        .cloned();
    if protocol.is_none() && config.require_protocol {
        return Err(bad_request(
            "no mutually supported Sec-WebSocket-Protocol (route requires one)",
        ));
    }

    // Sec-WebSocket-Extensions: ignored by design — none are offered, never.

    let mut accept_input = String::with_capacity(key.len() + WS_ACCEPT_GUID.len());
    accept_input.push_str(key);
    accept_input.push_str(WS_ACCEPT_GUID);
    let accept = base64_encode(&sha1::sha1(accept_input.as_bytes()));

    Ok(UpgradePlan { accept, protocol })
}

// ---------------------------------------------------------------------------
// Frame codec + session (Phase 13B design §5.3 / §5.4)
// ---------------------------------------------------------------------------

const OP_CONTINUATION: u8 = 0x0;
const OP_TEXT: u8 = 0x1;
const OP_BINARY: u8 = 0x2;
const OP_CLOSE: u8 = 0x8;
const OP_PING: u8 = 0x9;
const OP_PONG: u8 = 0xA;

/// One decoded inbound frame (header fields already split out).
#[derive(Debug)]
struct Frame {
    fin: bool,
    opcode: u8,
    payload: Vec<u8>,
}

/// Internal failure taxonomy; `Protocol` carries the close code + reason and
/// always resolves to a close frame being sent before the session drops.
enum FrameFailure {
    /// Clean TCP EOF (peer dropped without a close frame).
    Eof,
    /// The server is draining; observed while waiting for a frame.
    Shutdown,
    /// RFC 6455 protocol violation (close code, reason).
    Protocol(u16, &'static str),
    /// I/O error after the deadline loop gave up or a write failed.
    Io(std::io::Error),
}

impl From<std::io::Error> for FrameFailure {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

/// A WebSocket session on an upgraded connection.
///
/// The session drives the connection to completion: inbound frames are read
/// (with client→server masking enforced, fragmentation reassembled and the
/// configured caps applied), peer pings are answered with pongs, and the peer
/// close handshake is answered with a close frame echoing code and reason.
/// The session is also what the server uses to send `1001` during a graceful
/// shutdown drain.
pub struct WsSession<'a> {
    reader: &'a mut BufReader<Box<dyn Transport>>,
    max_message_bytes: usize,
    max_frame_bytes: usize,
    stopping: &'a AtomicBool,
    counters: &'a Counters,
    /// Open fragmented message: opcode of the first frame + accumulated bytes.
    fragmented: Option<(u8, Vec<u8>)>,
    /// A close frame has been sent; no further outbound frames are allowed.
    closed: bool,
}

impl fmt::Debug for WsSession<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WsSession")
            .field("closed", &self.closed)
            .field("fragmented", &self.fragmented.as_ref().map(|(op, _)| *op))
            .finish()
    }
}

impl<'a> WsSession<'a> {
    pub(crate) fn new(
        reader: &'a mut BufReader<Box<dyn Transport>>,
        config: &WsConfig,
        stopping: &'a AtomicBool,
        write_timeout: Duration,
        counters: &'a Counters,
    ) -> Self {
        // Plain-TCP transports honor read deadlines: poll so that shutdown
        // drain can send `1001` within ~READ_POLL. Transports that ignore
        // deadlines (e.g. TlsStream) observe shutdown on the next frame.
        reader
            .get_ref()
            .set_timeouts(Some(READ_POLL), Some(write_timeout));
        WsSession {
            reader,
            max_message_bytes: config.max_message_bytes,
            max_frame_bytes: config.max_frame_bytes,
            stopping,
            counters,
            fragmented: None,
            closed: false,
        }
    }

    /// Receives the next complete message.
    ///
    /// Returns `Ok(None)` once the close handshake has completed (peer close
    /// echoed, shutdown `1001` sent, or a protocol error close sent), or on a
    /// silent TCP drop. `Err` indicates an I/O failure.
    pub fn recv(&mut self) -> Result<Option<WsMessage>, WsError> {
        if self.closed {
            return Ok(None);
        }
        loop {
            if self.stopping.load(Ordering::Acquire) {
                let _ = self.send_close_frame(1001, b"going away");
                return Ok(None);
            }
            match self.read_frame() {
                Ok(frame) => match self.process_frame(frame) {
                    FrameStep::Message(message) => return Ok(Some(message)),
                    FrameStep::Handled => continue,
                    FrameStep::Closed => return Ok(None),
                    FrameStep::Protocol(code, reason) => {
                        let _ = self.send_close_frame(code, reason.as_bytes());
                        return Ok(None);
                    }
                },
                Err(FrameFailure::Eof) => return Ok(None),
                Err(FrameFailure::Shutdown) => {
                    let _ = self.send_close_frame(1001, b"going away");
                    return Ok(None);
                }
                Err(FrameFailure::Protocol(code, reason)) => {
                    let _ = self.send_close_frame(code, reason.as_bytes());
                    return Ok(None);
                }
                Err(FrameFailure::Io(err)) => return Err(WsError::Io(err)),
            }
        }
    }

    /// Sends a text message (single frame).
    pub fn send_text(&mut self, text: &str) -> Result<(), WsError> {
        self.send_data(OP_TEXT, text.as_bytes())
    }

    /// Sends a binary message (single frame).
    pub fn send_binary(&mut self, bytes: &[u8]) -> Result<(), WsError> {
        self.send_data(OP_BINARY, bytes)
    }

    /// Sends a ping with an optional payload (max 125 bytes). No automatic
    /// pings are implemented; heartbeats are application-opt-in.
    pub fn send_ping(&mut self, payload: &[u8]) -> Result<(), WsError> {
        if self.closed {
            return Err(WsError::Closed);
        }
        if payload.len() > MAX_CONTROL_PAYLOAD {
            return Err(WsError::MessageTooLarge);
        }
        self.send_frame(OP_PING, payload)
    }

    /// Initiates the close handshake with a code and reason. The reason is
    /// truncated to 123 bytes at a UTF-8 boundary.
    pub fn close(&mut self, code: u16, reason: &str) -> Result<(), WsError> {
        if self.closed {
            return Err(WsError::Closed);
        }
        let mut truncated = reason;
        if truncated.len() > MAX_CONTROL_PAYLOAD - 2 {
            let boundary = truncated
                .char_indices()
                .map(|(index, _)| index)
                .take_while(|&index| index <= MAX_CONTROL_PAYLOAD - 2)
                .last()
                .unwrap_or(0);
            truncated = &truncated[..boundary];
        }
        self.send_close_frame(code, truncated.as_bytes())?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Internals
    // ------------------------------------------------------------------

    fn send_data(&mut self, opcode: u8, payload: &[u8]) -> Result<(), WsError> {
        if self.closed {
            return Err(WsError::Closed);
        }
        if payload.len() > self.max_frame_bytes || payload.len() > self.max_message_bytes {
            return Err(WsError::MessageTooLarge);
        }
        self.send_frame(opcode, payload)
    }

    fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<(), WsError> {
        let mut head = Vec::with_capacity(10);
        head.push(0x80 | opcode);
        if payload.len() <= 125 {
            head.push(payload.len() as u8);
        } else if payload.len() <= u16::MAX as usize {
            head.push(126);
            head.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        } else {
            head.push(127);
            head.extend_from_slice(&(payload.len() as u64).to_be_bytes());
        }
        let transport = self.reader.get_mut();
        use std::io::Write as _;
        transport.write_all(&head)?;
        transport.write_all(payload)?;
        transport.flush()?;
        self.counters
            .bytes_out
            .fetch_add((head.len() + payload.len()) as u64, Ordering::Relaxed);
        Ok(())
    }

    /// Sends a close frame (once only) and marks the session closed.
    fn send_close_frame(&mut self, code: u16, reason: &[u8]) -> Result<(), WsError> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;
        let mut payload = Vec::with_capacity(2 + reason.len());
        payload.extend_from_slice(&code.to_be_bytes());
        payload.extend_from_slice(&reason[..reason.len().min(MAX_CONTROL_PAYLOAD - 2)]);
        self.send_frame(OP_CLOSE, &payload)
    }

    /// Reads one frame. Never reports a poll timeout as an error — the caller
    /// loops; `Eof` means the peer dropped the connection without a close
    /// frame. Read chunks never exceed the BufReader capacity, so a deadline
    /// never fires after partially consuming a frame.
    fn read_frame(&mut self) -> Result<Frame, FrameFailure> {
        let mut head = [0u8; 2];
        self.read_exact_poll(&mut head)?;

        let fin = head[0] & 0x80 != 0;
        let rsv = head[0] & 0x70;
        let opcode = head[0] & 0x0F;
        if rsv != 0 {
            return Err(FrameFailure::Protocol(1002, "RSV bits set"));
        }

        let masked = head[1] & 0x80 != 0;
        let len7 = head[1] & 0x7F;
        if !masked {
            return Err(FrameFailure::Protocol(1002, "client frame not masked"));
        }

        let is_control = matches!(opcode, OP_CLOSE | OP_PING | OP_PONG);
        if !matches!(
            opcode,
            OP_CONTINUATION | OP_TEXT | OP_BINARY | OP_CLOSE | OP_PING | OP_PONG
        ) {
            return Err(FrameFailure::Protocol(1002, "unknown opcode"));
        }

        let len: u64 = match len7 {
            126 => {
                let mut ext = [0u8; 2];
                self.read_exact_poll(&mut ext)?;
                u64::from(u16::from_be_bytes(ext))
            }
            127 => {
                let mut ext = [0u8; 8];
                self.read_exact_poll(&mut ext)?;
                let value = u64::from_be_bytes(ext);
                if value & 0x8000_0000_0000_0000 != 0 {
                    return Err(FrameFailure::Protocol(
                        1002,
                        "64-bit frame length has the high bit set",
                    ));
                }
                value
            }
            other => u64::from(other),
        };

        if is_control && len > MAX_CONTROL_PAYLOAD as u64 {
            return Err(FrameFailure::Protocol(
                1002,
                "control frame payload exceeds 125 bytes",
            ));
        }
        if is_control && !fin {
            return Err(FrameFailure::Protocol(1002, "fragmented control frame"));
        }
        if len > self.max_frame_bytes as u64 {
            return Err(FrameFailure::Protocol(
                1009,
                "frame payload exceeds the limit",
            ));
        }

        let mut mask = [0u8; 4];
        self.read_exact_poll(&mut mask)?;
        let mut payload = vec![0u8; len as usize];
        self.read_exact_poll(&mut payload)?;
        for (index, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[index % 4];
        }

        Ok(Frame {
            fin,
            opcode,
            payload,
        })
    }

    fn read_exact_poll(&mut self, buf: &mut [u8]) -> Result<(), FrameFailure> {
        let mut done = 0;
        while done < buf.len() {
            let end = (done + 4096).min(buf.len());
            match self.reader.read(&mut buf[done..end]) {
                Ok(0) => return Err(FrameFailure::Eof),
                Ok(read) => done += read,
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    if self.stopping.load(Ordering::Acquire) {
                        return Err(FrameFailure::Shutdown);
                    }
                    std::thread::sleep(READ_POLL_SLEEP);
                }
                Err(err) => return Err(FrameFailure::Io(err)),
            }
        }
        Ok(())
    }

    /// Classifies a decoded frame. `Handled` frames (pings/pongs/fragments) do
    /// not surface to the application; `Message` surfaces a full text/binary
    /// message; `Protocol` requests a close-with-code.
    fn process_frame(&mut self, frame: Frame) -> FrameStep {
        match frame.opcode {
            OP_TEXT | OP_BINARY => {
                if self.fragmented.is_some() {
                    return FrameStep::Protocol(
                        1002,
                        "new data frame while a fragmented message is open",
                    );
                }
                if frame.fin {
                    self.finish_message(frame.opcode, frame.payload)
                } else {
                    if frame.payload.len() > self.max_message_bytes {
                        return FrameStep::Protocol(1009, "message exceeds the limit");
                    }
                    self.fragmented = Some((frame.opcode, frame.payload));
                    FrameStep::Handled
                }
            }
            OP_CONTINUATION => {
                let Some((first_opcode, mut acc)) = self.fragmented.take() else {
                    return FrameStep::Protocol(1002, "continuation frame without an open message");
                };
                acc.extend_from_slice(&frame.payload);
                if acc.len() > self.max_message_bytes {
                    return FrameStep::Protocol(1009, "message exceeds the limit");
                }
                if frame.fin {
                    self.finish_message(first_opcode, acc)
                } else {
                    self.fragmented = Some((first_opcode, acc));
                    FrameStep::Handled
                }
            }
            OP_CLOSE => self.process_close(&frame.payload),
            OP_PING => {
                // Peer pings are answered with a pong carrying the same
                // payload. Automatic pings are not implemented.
                let _ = self.send_frame(OP_PONG, &frame.payload);
                FrameStep::Handled
            }
            OP_PONG => FrameStep::Handled,
            _ => FrameStep::Protocol(1002, "unknown opcode"),
        }
    }

    fn finish_message(&mut self, opcode: u8, payload: Vec<u8>) -> FrameStep {
        if payload.len() > self.max_message_bytes {
            return FrameStep::Protocol(1009, "message exceeds the limit");
        }
        if opcode == OP_TEXT {
            match String::from_utf8(payload) {
                Ok(text) => FrameStep::Message(WsMessage::Text(text)),
                Err(_) => FrameStep::Protocol(1007, "text message is not valid UTF-8"),
            }
        } else {
            FrameStep::Message(WsMessage::Binary(payload))
        }
    }

    fn process_close(&mut self, payload: &[u8]) -> FrameStep {
        match payload.len() {
            0 => {
                let _ = self.send_close_frame(1000, &[]);
                FrameStep::Closed
            }
            1 => FrameStep::Protocol(
                1002,
                "close payload must be empty or start with a 2-byte code",
            ),
            _ => {
                let code = u16::from_be_bytes([payload[0], payload[1]]);
                if !is_valid_peer_close_code(code) {
                    return FrameStep::Protocol(1002, "reserved close code from peer");
                }
                let reason = &payload[2..];
                if std::str::from_utf8(reason).is_err() {
                    return FrameStep::Protocol(1007, "close reason is not valid UTF-8");
                }
                let _ = self.send_close_frame(code, reason);
                FrameStep::Closed
            }
        }
    }
}

enum FrameStep {
    Message(WsMessage),
    Handled,
    Closed,
    Protocol(u16, &'static str),
}

// ---------------------------------------------------------------------------
// Server takeover (called from the worker loop, feature `ws`)
// ---------------------------------------------------------------------------

/// Handles the WebSocket path for a request whose path matches a WS route.
///
/// Returns `false` when the request is not for a WS route (caller proceeds
/// with the normal HTTP path). Returns `true` when the connection has been
/// fully handled (a 4xx response was written, or the WS session ran to
/// completion); the caller then shuts the connection down.
pub(crate) fn takeover(
    shared: &Shared,
    reader: &mut BufReader<Box<dyn Transport>>,
    request: &Request,
    peer: SocketAddr,
) -> bool {
    let Some(found) = shared.router.ws_match(&request.path) else {
        return false;
    };

    match validate_upgrade(request, found.config) {
        Err(error) => {
            let status = error.status.as_u16() as i64;
            let reason = error.public_message.clone();
            let mut response = error.into_response();
            response.headers.set("connection", "close");
            let head_only = request.method == Method::Head;
            let _ = crate::server::write_response(
                reader.get_mut(),
                &response,
                request.http_minor,
                false,
                &shared.config,
                &shared.counters,
                head_only,
            );
            shared.logger.log(
                Level::Warn,
                "ws_upgrade_rejected",
                &[
                    ("status", Value::from(status)),
                    ("reason", Value::from(reason)),
                    ("peer", Value::from(peer.to_string())),
                ],
            );
            true
        }
        Ok(plan) => {
            // Upgrades that reach the session count as served requests
            // (handshake rejections, like parse failures, do not).
            shared.counters.requests.fetch_add(1, Ordering::Relaxed);

            let mut head = String::with_capacity(384);
            head.push_str("HTTP/1.1 101 Switching Protocols\r\n");
            head.push_str("Upgrade: websocket\r\n");
            head.push_str("Connection: Upgrade\r\n");
            head.push_str(&format!("Sec-WebSocket-Accept: {}\r\n", plan.accept));
            if let Some(protocol) = &plan.protocol {
                head.push_str(&format!("Sec-WebSocket-Protocol: {protocol}\r\n"));
            }
            head.push_str(&format!("Date: {}\r\n", http_date()));
            if shared.config.identify {
                head.push_str("Server: nexa-http/0.1\r\n");
            }
            // Never a Content-Length here: the connection is hijacked.
            head.push_str("\r\n");

            use std::io::Write as _;
            let transport = reader.get_mut();
            let written = transport
                .write_all(head.as_bytes())
                .and_then(|()| transport.flush());
            if written.is_err() {
                shared.logger.log(
                    Level::Warn,
                    "ws_upgrade_write_failed",
                    &[("peer", Value::from(peer.to_string()))],
                );
                return true;
            }
            shared
                .counters
                .bytes_out
                .fetch_add(head.len() as u64, Ordering::Relaxed);

            let write_timeout = shared.config.write_timeout;
            let mut session = WsSession::new(
                reader,
                found.config,
                &shared.stopping,
                write_timeout,
                &shared.counters,
            );
            loop {
                match session.recv() {
                    Ok(Some(message)) => {
                        if let Err(err) = found.handler.on_message(message, &mut session) {
                            shared.logger.log(
                                Level::Warn,
                                "ws_handler_error",
                                &[
                                    ("error", Value::from(err.to_string())),
                                    ("peer", Value::from(peer.to_string())),
                                ],
                            );
                            // Abnormal termination: drop without a close frame.
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(err) => {
                        shared.logger.log(
                            Level::Warn,
                            "ws_session_error",
                            &[
                                ("error", Value::from(err.to_string())),
                                ("peer", Value::from(peer.to_string())),
                            ],
                        );
                        break;
                    }
                }
            }
            true
        }
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Body;

    // ---- helpers ---------------------------------------------------------

    fn upgrade_request(headers: &[(&str, &str)]) -> Request {
        let mut request = Request::new(Method::Get, "/ws");
        request.http_minor = 1;
        for (name, value) in headers {
            request.headers.append(name.to_string(), value.to_string());
        }
        request
    }

    fn valid_headers() -> Vec<(&'static str, &'static str)> {
        vec![
            ("host", "example.com"),
            ("upgrade", "websocket"),
            ("connection", "keep-alive, Upgrade"),
            ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
            ("sec-websocket-version", "13"),
        ]
    }

    fn ok_config() -> WsConfig {
        WsConfig::new().with_allow_origins(["*"])
    }

    // ---- base64 ----------------------------------------------------------

    #[test]
    fn base64_roundtrips_rfc4648_vectors() {
        let cases = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (raw, encoded) in cases {
            assert_eq!(base64_encode(raw.as_bytes()), encoded);
            if !encoded.is_empty() {
                assert_eq!(base64_decode(encoded).as_deref(), Some(raw.as_bytes()));
            }
        }
    }

    #[test]
    fn base64_roundtrip_property() {
        // Deterministic pseudo-random inputs across all pad alignments.
        let mut state = 0x243f6a8885a308d3u64; // pi digits, arbitrary seed
        let mut next = || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as u8
        };
        for len in 0..=256usize {
            let bytes: Vec<u8> = (0..len).map(|_| next()).collect();
            let encoded = base64_encode(&bytes);
            assert_eq!(
                base64_decode(&encoded).as_deref(),
                Some(bytes.as_slice()),
                "roundtrip failed for len {len}"
            );
        }
    }

    #[test]
    fn base64_decode_rejects_garbage() {
        assert!(base64_decode("Zg=").is_none()); // bad length
        assert!(base64_decode("Zg*=").is_none()); // bad character
        assert!(base64_decode("====").is_none()); // too much padding
        assert!(base64_decode("Z g==").is_none()); // whitespace
        assert!(base64_decode("Zg==Zg==").is_none()); // padding before end
        assert!(base64_decode("Zh==").is_none()); // non-canonical pad bits
        assert!(base64_decode("Zm9=").is_none()); // truncated quantum
    }

    #[test]
    fn ws_key_decodes_to_exactly_16_bytes() {
        let key = base64_decode("dGhlIHNhbXBsZSBub25jZQ==").expect("decodes");
        assert_eq!(key.len(), 16);
        assert_eq!(key, b"the sample nonce");
    }

    // ---- RFC 6455 accept vector -----------------------------------------

    #[test]
    fn accept_matches_rfc6455_worked_example() {
        let mut request = upgrade_request(&valid_headers());
        request.headers.set("origin", "https://example.com");
        let plan = validate_upgrade(&request, &ok_config()).expect("valid upgrade");
        // RFC 6455 §1.3: key dGhlIHNhbXBsZSBub25jZQ== → s3pPLMBiTxaQ9kYGzzhZRbK+xOo=
        assert_eq!(plan.accept, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    // ---- handshake matrix ------------------------------------------------

    #[test]
    fn plain_request_to_ws_route_is_403() {
        let request = Request::new(Method::Get, "/ws");
        let err = validate_upgrade(&request, &ok_config()).unwrap_err();
        assert_eq!(err.status, Status::FORBIDDEN);
    }

    #[test]
    fn non_get_with_upgrade_headers_is_403() {
        let mut request = upgrade_request(&valid_headers());
        request.method = Method::Post;
        let err = validate_upgrade(&request, &ok_config()).unwrap_err();
        assert_eq!(err.status, Status::FORBIDDEN);
    }

    #[test]
    fn valid_upgrade_with_wildcard_origin_succeeds() {
        let mut request = upgrade_request(&valid_headers());
        request.headers.set("origin", "https://any.example");
        assert!(validate_upgrade(&request, &ok_config()).is_ok());
    }

    #[test]
    fn fail_closed_without_allow_list() {
        // No origins configured at all: even a well-formed upgrade is 403.
        let mut request = upgrade_request(&valid_headers());
        request.headers.set("origin", "https://example.com");
        let err = validate_upgrade(&request, &WsConfig::new()).unwrap_err();
        assert_eq!(err.status, Status::FORBIDDEN);
    }

    #[test]
    fn configured_origin_allows_exact_and_rejects_others() {
        let config = WsConfig::new().with_allow_origins(["https://allowed.example"]);
        let mut good = upgrade_request(&valid_headers());
        good.headers.set("origin", "https://allowed.example");
        assert!(validate_upgrade(&good, &config).is_ok());

        let mut bad = upgrade_request(&valid_headers());
        bad.headers.set("origin", "https://evil.example");
        let err = validate_upgrade(&bad, &config).unwrap_err();
        assert_eq!(err.status, Status::FORBIDDEN);

        // Missing Origin with a configured allow-list: 403.
        let missing = upgrade_request(&valid_headers());
        let err = validate_upgrade(&missing, &config).unwrap_err();
        assert_eq!(err.status, Status::FORBIDDEN);
    }

    #[test]
    fn each_malformed_field_is_400() {
        let cases: Vec<Vec<(&str, &str)>> = vec![
            // wrong Upgrade value
            vec![
                ("host", "example.com"),
                ("upgrade", "h2c"),
                ("connection", "upgrade"),
                ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
                ("sec-websocket-version", "13"),
            ],
            // Connection missing the upgrade token
            vec![
                ("host", "example.com"),
                ("upgrade", "websocket"),
                ("connection", "keep-alive"),
                ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
                ("sec-websocket-version", "13"),
            ],
            // Key not base64
            vec![
                ("host", "example.com"),
                ("upgrade", "websocket"),
                ("connection", "upgrade"),
                ("sec-websocket-key", "!!!not-base64!!!"),
                ("sec-websocket-version", "13"),
            ],
            // Key decodes to != 16 bytes
            vec![
                ("host", "example.com"),
                ("upgrade", "websocket"),
                ("connection", "upgrade"),
                ("sec-websocket-key", "QUJD"),
                ("sec-websocket-version", "13"),
            ],
            // Wrong version
            vec![
                ("host", "example.com"),
                ("upgrade", "websocket"),
                ("connection", "upgrade"),
                ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
                ("sec-websocket-version", "12"),
            ],
            // Missing Host
            vec![
                ("upgrade", "websocket"),
                ("connection", "upgrade"),
                ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
                ("sec-websocket-version", "13"),
            ],
            // HTTP/1.0
            vec![
                ("host", "example.com"),
                ("upgrade", "websocket"),
                ("connection", "upgrade"),
                ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
                ("sec-websocket-version", "13"),
            ],
        ];
        for (index, headers) in cases.into_iter().enumerate() {
            let mut request = upgrade_request(&headers);
            if index == 6 {
                request.http_minor = 0;
            }
            request.headers.set("origin", "https://example.com");
            let result = validate_upgrade(&request, &ok_config());
            assert!(result.is_err(), "case {index} must fail");
            assert_eq!(
                result.unwrap_err().status,
                Status::BAD_REQUEST,
                "case {index}"
            );
        }
    }

    #[test]
    fn duplicate_key_header_is_400() {
        let mut request = upgrade_request(&valid_headers());
        request
            .headers
            .append("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==");
        request.headers.set("origin", "https://example.com");
        let err = validate_upgrade(&request, &ok_config()).unwrap_err();
        assert_eq!(err.status, Status::BAD_REQUEST);
    }

    #[test]
    fn body_on_upgrade_is_400() {
        let mut request = upgrade_request(&valid_headers());
        request.headers.set("origin", "https://example.com");
        request.body = Body::from_text("x");
        let err = validate_upgrade(&request, &ok_config()).unwrap_err();
        assert_eq!(err.status, Status::BAD_REQUEST);
    }

    #[test]
    fn extension_header_is_ignored() {
        let mut request = upgrade_request(&valid_headers());
        request.headers.set("origin", "https://example.com");
        request
            .headers
            .set("sec-websocket-extensions", "permessage-deflate");
        assert!(validate_upgrade(&request, &ok_config()).is_ok());
    }

    #[test]
    fn subprotocol_intersects_static_list() {
        let config = WsConfig::new()
            .with_allow_origins(["*"])
            .with_protocols(["chat", "other"]);
        let mut request = upgrade_request(&valid_headers());
        request
            .headers
            .set("sec-websocket-protocol", "unknown, chat");
        let plan = validate_upgrade(&request, &config).expect("valid upgrade");
        assert_eq!(plan.protocol.as_deref(), Some("chat"));
    }

    #[test]
    fn subprotocol_no_match_omits_header_but_succeeds() {
        let config = WsConfig::new()
            .with_allow_origins(["*"])
            .with_protocols(["chat"]);
        let mut request = upgrade_request(&valid_headers());
        request.headers.set("sec-websocket-protocol", "unknown");
        let plan = validate_upgrade(&request, &config).expect("valid upgrade");
        assert_eq!(plan.protocol, None);
    }

    #[test]
    fn subprotocol_no_match_with_require_is_400() {
        let config = WsConfig::new()
            .with_allow_origins(["*"])
            .with_protocols(["chat"])
            .with_require_protocol(true);
        let mut request = upgrade_request(&valid_headers());
        request.headers.set("sec-websocket-protocol", "unknown");
        let err = validate_upgrade(&request, &config).unwrap_err();
        assert_eq!(err.status, Status::BAD_REQUEST);
    }

    #[test]
    fn client_token_never_echoed_unless_in_static_list() {
        // The static list is empty: no client token is ever echoed.
        let config = WsConfig::new().with_allow_origins(["*"]);
        let mut request = upgrade_request(&valid_headers());
        request.headers.set("sec-websocket-protocol", "supersecret");
        let plan = validate_upgrade(&request, &config).expect("valid upgrade");
        assert_eq!(plan.protocol, None);
    }

    #[test]
    fn invalid_client_tokens_are_dropped() {
        let config = WsConfig::new()
            .with_allow_origins(["*"])
            .with_protocols(["chat"]);
        let mut request = upgrade_request(&valid_headers());
        request
            .headers
            .set("sec-websocket-protocol", "chat, bad token with spaces, x");
        let plan = validate_upgrade(&request, &config).expect("valid upgrade");
        assert_eq!(plan.protocol.as_deref(), Some("chat"));
    }

    // ---- close code validation ------------------------------------------

    #[test]
    fn peer_close_code_table() {
        for code in [
            1000u16, 1001, 1002, 1003, 1007, 1008, 1009, 1010, 1011, 1014, 3000, 4999,
        ] {
            assert!(is_valid_peer_close_code(code), "{code}");
        }
        for code in [
            0u16, 1, 999, 1004, 1005, 1006, 1015, 1016, 2000, 2999, 5000, 65535,
        ] {
            assert!(!is_valid_peer_close_code(code), "{code}");
        }
    }
}

#[cfg(test)]
mod session_tests {
    use super::*;
    use std::io::Cursor;
    use std::net::SocketAddr;
    use std::sync::Arc;
    use std::sync::Mutex;

    struct MockTransport {
        incoming: Cursor<Vec<u8>>,
        written: Arc<Mutex<Vec<u8>>>,
        peer: SocketAddr,
    }

    impl Read for MockTransport {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.incoming.read(buf)
        }
    }

    impl std::io::Write for MockTransport {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.written.lock().expect("written").extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl nexa_net::Transport for MockTransport {
        fn peer_addr(&self) -> SocketAddr {
            self.peer
        }

        fn kind(&self) -> &'static str {
            "mock"
        }
    }

    /// Builds a wire frame. `mask = true` produces a client→server frame.
    fn frame(fin: bool, opcode: u8, payload: &[u8], mask: bool) -> Vec<u8> {
        let mut out = vec![if fin { 0x80 | opcode } else { opcode }];
        let len = payload.len();
        let mask_bit = if mask { 0x80 } else { 0x00 };
        if len <= 125 {
            out.push(mask_bit | len as u8);
        } else if len <= u16::MAX as usize {
            out.push(mask_bit | 126);
            out.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            out.push(mask_bit | 127);
            out.extend_from_slice(&(len as u64).to_be_bytes());
        }
        if mask {
            let key = [0x37u8, 0xfa, 0x21, 0x3d];
            out.extend_from_slice(&key);
            out.extend(payload.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
        } else {
            out.extend_from_slice(payload);
        }
        out
    }

    fn close_frame(code: u16, reason: &[u8], mask: bool) -> Vec<u8> {
        let mut payload = code.to_be_bytes().to_vec();
        payload.extend_from_slice(reason);
        frame(true, OP_CLOSE, &payload, mask)
    }

    struct SessionFixture {
        written: Arc<Mutex<Vec<u8>>>,
        result: Result<Option<WsMessage>, WsError>,
    }

    /// Runs one `recv()` exchange against the raw `incoming` bytes.
    fn run_recv(incoming: Vec<u8>, config: WsConfig) -> SessionFixture {
        let written = Arc::new(Mutex::new(Vec::new()));
        let transport: Box<dyn nexa_net::Transport> = Box::new(MockTransport {
            incoming: Cursor::new(incoming),
            written: Arc::clone(&written),
            peer: "127.0.0.1:40000".parse().expect("addr"),
        });
        let mut reader = BufReader::new(transport);
        let stopping = AtomicBool::new(false);
        let counters = Counters::default();
        let result = {
            let mut session = WsSession::new(
                &mut reader,
                &config,
                &stopping,
                Duration::from_secs(5),
                &counters,
            );
            session.recv()
        };
        SessionFixture { written, result }
    }

    fn close_code_from_frame(bytes: &[u8]) -> Option<u16> {
        if bytes.len() >= 4 && bytes[0] & 0x0F == OP_CLOSE {
            Some(u16::from_be_bytes([bytes[2], bytes[3]]))
        } else {
            None
        }
    }

    #[test]
    fn ping_is_answered_with_pong_echoing_payload() {
        let fixture = run_recv(frame(true, OP_PING, b"hi", true), WsConfig::default());
        assert!(matches!(fixture.result, Ok(None)));
        assert_eq!(
            *fixture.written.lock().expect("written"),
            frame(true, OP_PONG, b"hi", false)
        );
    }

    #[test]
    fn pong_is_ignored() {
        let fixture = run_recv(frame(true, OP_PONG, b"", true), WsConfig::default());
        assert!(matches!(fixture.result, Ok(None)));
        assert!(fixture.written.lock().expect("written").is_empty());
    }

    #[test]
    fn single_frame_text_and_binary_roundtrip() {
        let fixture = run_recv(frame(true, OP_TEXT, b"hello", true), WsConfig::default());
        assert!(matches!(fixture.result, Ok(Some(WsMessage::Text(ref t))) if t == "hello"));

        let fixture = run_recv(
            frame(true, OP_BINARY, &[0x00, 0x9f, 0xff], true),
            WsConfig::default(),
        );
        assert!(matches!(
            fixture.result,
            Ok(Some(WsMessage::Binary(ref b))) if b == &[0x00, 0x9f, 0xff]
        ));
    }

    #[test]
    fn unmasked_client_frame_is_rejected_with_1002() {
        let fixture = run_recv(frame(true, OP_TEXT, b"x", false), WsConfig::default());
        assert!(matches!(fixture.result, Ok(None)));
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1002)
        );
    }

    #[test]
    fn fragmented_text_is_reassembled() {
        let mut incoming = frame(false, OP_TEXT, b"Hel", true);
        incoming.extend_from_slice(&frame(false, OP_CONTINUATION, b"lo, ", true));
        incoming.extend_from_slice(&frame(true, OP_CONTINUATION, b"world", true));
        let fixture = run_recv(incoming, WsConfig::default());
        assert!(matches!(fixture.result, Ok(Some(WsMessage::Text(ref t))) if t == "Hello, world"));
    }

    #[test]
    fn control_frame_may_interleave_fragmentation() {
        let mut incoming = frame(false, OP_TEXT, b"Hel", true);
        incoming.extend_from_slice(&frame(true, OP_PING, b"ping", true));
        incoming.extend_from_slice(&frame(true, OP_CONTINUATION, b"lo", true));
        let fixture = run_recv(incoming, WsConfig::default());
        assert!(matches!(fixture.result, Ok(Some(WsMessage::Text(ref t))) if t == "Hello"));
        assert_eq!(
            *fixture.written.lock().expect("written"),
            frame(true, OP_PONG, b"ping", false)
        );
    }

    #[test]
    fn new_data_frame_during_fragmentation_is_1002() {
        let mut incoming = frame(false, OP_TEXT, b"Hel", true);
        incoming.extend_from_slice(&frame(true, OP_TEXT, b"world", true));
        let fixture = run_recv(incoming, WsConfig::default());
        assert!(matches!(fixture.result, Ok(None)));
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1002)
        );
    }

    #[test]
    fn continuation_without_open_message_is_1002() {
        let fixture = run_recv(
            frame(true, OP_CONTINUATION, b"x", true),
            WsConfig::default(),
        );
        assert!(matches!(fixture.result, Ok(None)));
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1002)
        );
    }

    #[test]
    fn unknown_opcode_is_1002() {
        let fixture = run_recv(frame(true, 0x3, b"", true), WsConfig::default());
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1002)
        );
    }

    #[test]
    fn rsv_bits_set_is_1002() {
        let mut raw = frame(true, OP_TEXT, b"x", true);
        raw[0] |= 0x40; // RSV1
        let fixture = run_recv(raw, WsConfig::default());
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1002)
        );
    }

    #[test]
    fn invalid_utf8_text_is_1007() {
        let fixture = run_recv(
            frame(true, OP_TEXT, &[0xff, 0xfe], true),
            WsConfig::default(),
        );
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1007)
        );
    }

    #[test]
    fn oversized_frame_is_1009() {
        let config = WsConfig::default().with_max_frame_bytes(4);
        let fixture = run_recv(frame(true, OP_BINARY, b"12345", true), config);
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1009)
        );
    }

    #[test]
    fn oversized_reassembled_message_is_1009() {
        let config = WsConfig::default()
            .with_max_frame_bytes(64)
            .with_max_message_bytes(8);
        let mut incoming = frame(false, OP_TEXT, b"12345", true);
        incoming.extend_from_slice(&frame(true, OP_CONTINUATION, b"67890", true));
        let fixture = run_recv(incoming, config);
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1009)
        );
    }

    #[test]
    fn single_frame_over_message_cap_is_1009() {
        let config = WsConfig::default().with_max_message_bytes(4);
        let fixture = run_recv(frame(true, OP_TEXT, b"12345", true), config);
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1009)
        );
    }

    #[test]
    fn close_handshake_echoes_code_and_reason() {
        let fixture = run_recv(close_frame(1000, b"bye", true), WsConfig::default());
        assert!(matches!(fixture.result, Ok(None)));
        assert_eq!(
            *fixture.written.lock().expect("written"),
            close_frame(1000, b"bye", false)
        );
    }

    #[test]
    fn close_with_no_payload_echoes_1000() {
        let fixture = run_recv(frame(true, OP_CLOSE, b"", true), WsConfig::default());
        assert!(matches!(fixture.result, Ok(None)));
        assert_eq!(
            *fixture.written.lock().expect("written"),
            close_frame(1000, &[], false)
        );
    }

    #[test]
    fn reserved_peer_close_code_is_1002() {
        let fixture = run_recv(close_frame(1006, &[], true), WsConfig::default());
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1002)
        );
    }

    #[test]
    fn close_code_1015_is_1002() {
        let fixture = run_recv(close_frame(1015, &[], true), WsConfig::default());
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1002)
        );
    }

    #[test]
    fn unassigned_protocol_range_close_code_is_1002() {
        let fixture = run_recv(close_frame(2000, &[], true), WsConfig::default());
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1002)
        );
    }

    #[test]
    fn application_range_close_code_is_echoed() {
        let fixture = run_recv(close_frame(4000, b"app", true), WsConfig::default());
        assert!(matches!(fixture.result, Ok(None)));
        assert_eq!(
            *fixture.written.lock().expect("written"),
            close_frame(4000, b"app", false)
        );
    }

    #[test]
    fn one_byte_close_payload_is_1002() {
        let fixture = run_recv(frame(true, OP_CLOSE, &[0x03], true), WsConfig::default());
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1002)
        );
    }

    #[test]
    fn invalid_utf8_close_reason_is_1007() {
        let fixture = run_recv(close_frame(1000, &[0xff], true), WsConfig::default());
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1007)
        );
    }

    #[test]
    fn oversized_control_payload_is_1002() {
        let fixture = run_recv(frame(true, OP_PING, &[0u8; 126], true), WsConfig::default());
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1002)
        );
    }

    #[test]
    fn fragmented_control_frame_is_1002() {
        let fixture = run_recv(frame(false, OP_PING, b"x", true), WsConfig::default());
        assert_eq!(
            close_code_from_frame(&fixture.written.lock().expect("written")),
            Some(1002)
        );
    }
}
