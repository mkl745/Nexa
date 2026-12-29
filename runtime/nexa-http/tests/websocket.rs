//! WebSocket (RFC 6455) end-to-end tests over plain TCP (`ws` feature).
//!
//! The handshake is exercised with the RFC 6455 §1.3 worked key
//! (`dGhlIHNhbXBsZSBub25jZQ==` → `s3pPLMBiTxaQ9kYGzzhZRbK+xOo=`); frame-level
//! behavior is driven with raw masked client frames; the shutdown drain sends
//! close `1001`. WebSocket-over-TLS is not claimed (design limitation).

#![cfg(feature = "ws")]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use nexa_http::{
    CapturingLogger, Response, Router, Server, ServerConfig, Status, WsConfig, WsError, WsMessage,
    WsSession,
};

const RFC_KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";
const RFC_ACCEPT: &str = "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";

fn echo_handler(message: WsMessage, ws: &mut WsSession<'_>) -> Result<(), WsError> {
    match message {
        WsMessage::Text(text) => ws.send_text(&text),
        WsMessage::Binary(bytes) => ws.send_binary(&bytes),
    }
}

fn ws_router() -> Router {
    let mut router = Router::new();
    router.get_ws(
        "/echo",
        WsConfig::new().with_allow_origins(["*"]),
        echo_handler,
    );
    // Fail-closed: no origins configured at all.
    router.get_ws("/locked", WsConfig::new(), echo_handler);
    router.get_ws(
        "/origin",
        WsConfig::new().with_allow_origins(["https://allowed.example"]),
        echo_handler,
    );
    router.get_ws(
        "/chat",
        WsConfig::new()
            .with_allow_origins(["*"])
            .with_protocols(["chat", "other"]),
        echo_handler,
    );
    router.get_ws(
        "/proto",
        WsConfig::new()
            .with_allow_origins(["*"])
            .with_protocols(["chat"])
            .with_require_protocol(true),
        echo_handler,
    );
    router.get("/plain", |_| Response::text("plain"));
    router
}

fn config() -> ServerConfig {
    ServerConfig::default()
        .with_bind("127.0.0.1:0")
        .with_workers(4)
}

fn start(router: Router) -> nexa_http::RunningServer {
    let logger = Arc::new(CapturingLogger::new());
    Server::builder(config())
        .router(router)
        .logger(logger)
        .build()
        .expect("build")
        .serve()
        .expect("serve")
}

fn ws_connect(
    addr: std::net::SocketAddr,
    path: &str,
    key: &str,
    extra: &[(&str, &str)],
) -> TcpStream {
    let mut stream = TcpStream::connect(addr).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let mut request = format!(
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: keep-alive, Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n"
    );
    for (name, value) in extra {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).expect("write");
    stream
}

/// Reads the status line + headers (up to `\r\n\r\n`).
fn read_head(stream: &mut TcpStream) -> String {
    let mut buf = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") && buf.len() < 16 * 1024 {
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => buf.push(byte[0]),
            Err(err) => panic!("read head: {err}"),
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn status_of(head: &str) -> u16 {
    head.split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("status code")
}

fn plain_get(addr: std::net::SocketAddr, path: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let request = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).expect("write");
    let mut buf = Vec::new();
    let _ = stream.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf).into_owned();
    (status_of(&text), text)
}

/// Builds a client→server (masked) frame.
fn frame(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![if fin { 0x80 | opcode } else { opcode }];
    let len = payload.len();
    if len <= 125 {
        out.push(0x80 | len as u8);
    } else if len <= u16::MAX as usize {
        out.push(0x80 | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    let key = [0x12u8, 0x34, 0x56, 0x78];
    out.extend_from_slice(&key);
    out.extend(payload.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
    out
}

fn read_exact(stream: &mut TcpStream, n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    stream.read_exact(&mut buf).expect("read exact");
    buf
}

/// Reads a server→client frame (server frames are never masked).
fn server_frame(stream: &mut TcpStream) -> (u8, Vec<u8>) {
    let head = read_exact(stream, 2);
    let opcode = head[0] & 0x0F;
    let masked = head[1] & 0x80 != 0;
    assert!(!masked, "server frames must not be masked");
    let len7 = (head[1] & 0x7F) as usize;
    let len = match len7 {
        126 => {
            let ext = read_exact(stream, 2);
            u16::from_be_bytes([ext[0], ext[1]]) as usize
        }
        127 => u64::from_be_bytes(read_exact(stream, 8).try_into().expect("8 bytes")) as usize,
        other => other,
    };
    // The 126/127 arms above are not used in these tests (small payloads),
    // but keep them correct anyway.
    let payload = read_exact(stream, len);
    (opcode, payload)
}

fn close_payload(code: u16) -> Vec<u8> {
    code.to_be_bytes().to_vec()
}

#[test]
fn handshake_101_with_rfc_accept_then_echo_roundtrip_and_close() {
    let server = start(ws_router());
    let addr = server.local_addr();

    let mut stream = ws_connect(addr, "/echo", RFC_KEY, &[("origin", "https://example.com")]);
    let head = read_head(&mut stream);
    assert_eq!(status_of(&head), 101, "{head}");
    assert!(
        head.to_ascii_lowercase().contains("upgrade: websocket"),
        "{head}"
    );
    assert!(
        head.to_ascii_lowercase().contains("connection: upgrade"),
        "{head}"
    );
    assert!(
        head.contains(&format!("Sec-WebSocket-Accept: {RFC_ACCEPT}")),
        "{head}"
    );

    // Text echo.
    stream
        .write_all(&frame(true, 0x1, b"hello ws"))
        .expect("write");
    let (opcode, payload) = server_frame(&mut stream);
    assert_eq!(opcode, 0x1);
    assert_eq!(payload, b"hello ws");

    // Binary echo.
    stream
        .write_all(&frame(true, 0x2, &[0x00, 0x9f, 0xff]))
        .expect("write");
    let (opcode, payload) = server_frame(&mut stream);
    assert_eq!(opcode, 0x2);
    assert_eq!(payload, [0x00, 0x9f, 0xff]);

    // Fragmented echo reassembles before the handler sees it.
    let mut fragmented = frame(false, 0x1, b"Hel");
    fragmented.extend_from_slice(&frame(false, 0x0, b"lo, "));
    fragmented.extend_from_slice(&frame(true, 0x0, b"websocket"));
    stream.write_all(&fragmented).expect("write");
    let (opcode, payload) = server_frame(&mut stream);
    assert_eq!(opcode, 0x1);
    assert_eq!(payload, b"Hello, websocket");

    // Ping → pong with the same payload.
    stream
        .write_all(&frame(true, 0x9, b"heartbeat"))
        .expect("write");
    let (opcode, payload) = server_frame(&mut stream);
    assert_eq!(opcode, 0xA);
    assert_eq!(payload, b"heartbeat");

    // Close → echo with the same code → TCP close.
    stream
        .write_all(&frame(true, 0x8, &close_payload(1000)))
        .expect("write");
    let (opcode, payload) = server_frame(&mut stream);
    assert_eq!(opcode, 0x8);
    assert_eq!(payload, close_payload(1000));
    let mut byte = [0u8; 1];
    assert_eq!(
        stream.read(&mut byte).unwrap_or(0),
        0,
        "server closed the TCP connection"
    );

    let report = server.shutdown();
    assert!(report.is_clean(), "{report:?}");
}

#[test]
fn plain_http_get_to_ws_route_is_403() {
    let server = start(ws_router());
    let addr = server.local_addr();

    let (status, body) = plain_get(addr, "/echo");
    assert_eq!(status, Status::FORBIDDEN.as_u16());
    assert!(body.contains("websocket_upgrade_required"), "{body}");

    // The plain HTTP route next to the WS routes is unaffected.
    let (status, body) = plain_get(addr, "/plain");
    assert_eq!(status, Status::OK.as_u16());
    assert!(body.contains("plain"));

    server.shutdown();
}

#[test]
fn malformed_handshake_is_400() {
    let server = start(ws_router());
    let addr = server.local_addr();

    let mut stream = ws_connect(addr, "/echo", "!!!not-base64!!!", &[]);
    let head = read_head(&mut stream);
    assert_eq!(status_of(&head), 400, "{head}");
    assert!(
        head.to_ascii_lowercase().contains("connection: close"),
        "{head}"
    );

    let mut stream = TcpStream::connect(addr).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let bad_version = format!(
        "GET /echo HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {RFC_KEY}\r\nSec-WebSocket-Version: 12\r\n\r\n"
    );
    stream.write_all(bad_version.as_bytes()).expect("write");
    let head = read_head(&mut stream);
    assert_eq!(status_of(&head), 400, "{head}");

    server.shutdown();
}

#[test]
fn origin_is_fail_closed() {
    let server = start(ws_router());
    let addr = server.local_addr();

    // /locked: valid upgrade, but no origins are configured → 403.
    let mut stream = ws_connect(
        addr,
        "/locked",
        RFC_KEY,
        &[("origin", "https://example.com")],
    );
    let head = read_head(&mut stream);
    assert_eq!(status_of(&head), 403, "{head}");

    // /origin: mismatching Origin → 403.
    let mut stream = ws_connect(
        addr,
        "/origin",
        RFC_KEY,
        &[("origin", "https://evil.example")],
    );
    let head = read_head(&mut stream);
    assert_eq!(status_of(&head), 403, "{head}");

    // /origin: matching Origin → 101.
    let mut stream = ws_connect(
        addr,
        "/origin",
        RFC_KEY,
        &[("origin", "https://allowed.example")],
    );
    let head = read_head(&mut stream);
    assert_eq!(status_of(&head), 101, "{head}");

    server.shutdown();
}

#[test]
fn subprotocol_negotiation_is_static_intersect_only() {
    let server = start(ws_router());
    let addr = server.local_addr();

    // Each WS connection pins a worker until the peer closes, so close each
    // connection before opening the next one.

    // Client offers one listed protocol → echoed.
    {
        let mut stream = ws_connect(
            addr,
            "/chat",
            RFC_KEY,
            &[("sec-websocket-protocol", "other, chat")],
        );
        let head = read_head(&mut stream);
        assert_eq!(status_of(&head), 101, "{head}");
        assert!(head.contains("Sec-WebSocket-Protocol: chat"), "{head}");
    }

    // Client offers only unknown protocols → 101, header omitted.
    {
        let mut stream = ws_connect(
            addr,
            "/chat",
            RFC_KEY,
            &[("sec-websocket-protocol", "unknown")],
        );
        let head = read_head(&mut stream);
        assert_eq!(status_of(&head), 101, "{head}");
        assert!(
            !head.to_ascii_lowercase().contains("sec-websocket-protocol"),
            "{head}"
        );
    }

    // /proto requires a match → 400.
    {
        let mut stream = ws_connect(
            addr,
            "/proto",
            RFC_KEY,
            &[("sec-websocket-protocol", "unknown")],
        );
        let head = read_head(&mut stream);
        assert_eq!(status_of(&head), 400, "{head}");
    }

    // /proto with a match → 101.
    {
        let mut stream = ws_connect(
            addr,
            "/proto",
            RFC_KEY,
            &[("sec-websocket-protocol", "chat")],
        );
        let head = read_head(&mut stream);
        assert_eq!(status_of(&head), 101, "{head}");
        assert!(head.contains("Sec-WebSocket-Protocol: chat"), "{head}");
    }

    server.shutdown();
}

#[test]
fn unmasked_client_frame_is_closed_with_1002() {
    let server = start(ws_router());
    let addr = server.local_addr();

    let mut stream = ws_connect(addr, "/echo", RFC_KEY, &[]);
    let head = read_head(&mut stream);
    assert_eq!(status_of(&head), 101, "{head}");

    // Unmasked text frame.
    stream
        .write_all(&[0x81, 0x05, b'h', b'e', b'l', b'l', b'o'])
        .expect("write");
    let (opcode, payload) = server_frame(&mut stream);
    assert_eq!(opcode, 0x8);
    assert_eq!(payload[..2], close_payload(1002)[..]);

    server.shutdown();
}

#[test]
fn oversized_declared_frame_is_closed_with_1009() {
    let server = start(ws_router());
    let addr = server.local_addr();

    let mut stream = ws_connect(addr, "/echo", RFC_KEY, &[]);
    let head = read_head(&mut stream);
    assert_eq!(status_of(&head), 101, "{head}");

    // Client frame header declaring a payload larger than max_frame_bytes
    // (256 KiB default): the server must not wait for the payload bytes.
    let mut head_bytes = vec![0x82, 0xFF];
    head_bytes.extend_from_slice(&(300_000u64).to_be_bytes());
    head_bytes.extend_from_slice(&[0xde, 0xad, 0xbe, 0xef]); // mask key
    stream.write_all(&head_bytes).expect("write");
    let (opcode, payload) = server_frame(&mut stream);
    assert_eq!(opcode, 0x8);
    assert_eq!(payload[..2], close_payload(1009)[..]);

    server.shutdown();
}

#[test]
fn invalid_utf8_text_is_closed_with_1007() {
    let server = start(ws_router());
    let addr = server.local_addr();

    let mut stream = ws_connect(addr, "/echo", RFC_KEY, &[]);
    let head = read_head(&mut stream);
    assert_eq!(status_of(&head), 101, "{head}");

    stream
        .write_all(&frame(true, 0x1, &[0xff, 0xfe]))
        .expect("write");
    let (opcode, payload) = server_frame(&mut stream);
    assert_eq!(opcode, 0x8);
    assert_eq!(payload[..2], close_payload(1007)[..]);

    server.shutdown();
}

#[test]
fn graceful_shutdown_sends_close_1001() {
    let server = start(ws_router());
    let addr = server.local_addr();

    let mut stream = ws_connect(addr, "/echo", RFC_KEY, &[]);
    let head = read_head(&mut stream);
    assert_eq!(status_of(&head), 101, "{head}");

    // Shutdown while the WS session is idle in recv(): the worker must
    // observe the stop within the poll interval and send 1001.
    let report = server.shutdown();
    assert!(report.is_clean(), "{report:?}");

    let (opcode, payload) = server_frame(&mut stream);
    assert_eq!(opcode, 0x8);
    assert_eq!(payload[..2], close_payload(1001)[..]);
}
