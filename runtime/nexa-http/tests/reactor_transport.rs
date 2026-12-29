//! Reactor transport tests (`reactor` feature): opt-in selection, parity
//! with the blocking transport, backpressure, disconnects, drain and — with
//! the `ws`/`tls` features composed — WebSocket/TLS over the reactor path.
//!
//! The blocking transport remains the default and byte-identical in behavior
//! (PD-11/PD-19); these tests only exercise the opt-in path. The reactor
//! changes how accepted fds reach workers (accept→reactor→wake→worker);
//! `handle_connection` is shared verbatim.

#![cfg(feature = "reactor")]
#![allow(clippy::result_large_err)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use nexa_http::{
    HttpClient, Request, Response, Router, Server, ServerConfig, ServerStats, Status,
    TransportKind, Value,
};

fn config(workers: usize) -> ServerConfig {
    ServerConfig::default()
        .with_bind("127.0.0.1:0")
        .with_workers(workers)
        .with_access_log(false)
}

fn router() -> Router {
    let mut router = Router::new();
    router.get("/ok", |_: Request| Response::text("ok"));
    router.get("/json", |_: Request| {
        Response::json(&Value::object([("ok", Value::from(true))]))
    });
    router.get("/big", |_: Request| Response::text("x".repeat(8192)));
    router
}

fn reactor_server(workers: usize) -> nexa_http::RunningServer {
    Server::builder(config(workers))
        .router(router())
        .with_transport(TransportKind::Reactor)
        .build()
        .expect("build reactor server")
        .serve()
        .expect("serve reactor server")
}

fn blocking_server(workers: usize) -> nexa_http::RunningServer {
    Server::builder(config(workers))
        .router(router())
        .build()
        .expect("build blocking server")
        .serve()
        .expect("serve blocking server")
}

/// Reads exactly one complete HTTP/1.1 response (status line + headers + body
/// per Content-Length), or `None` on EOF/timeout/protocol error.
fn read_one_response(stream: &mut TcpStream) -> Option<String> {
    let mut data = String::new();
    let mut buffer = [0u8; 512];
    loop {
        let read = stream.read(&mut buffer).ok()?;
        if read == 0 {
            return None;
        }
        data.push_str(&String::from_utf8_lossy(&buffer[..read]));
        if let Some(end) = data.find("\r\n\r\n") {
            let head = &data[..end];
            let content_length = head
                .lines()
                .find_map(|line| {
                    let lowered = line.to_ascii_lowercase();
                    lowered
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().to_string())
                })
                .and_then(|v| v.parse::<usize>().ok());
            if let Some(len) = content_length {
                let body_start = end + 4;
                if data.len() >= body_start + len {
                    return Some(data);
                }
            } else {
                // This server always emits Content-Length; without one the
                // framing is unknowable here, so surface what we have.
                return Some(data);
            }
        }
    }
}

#[test]
fn default_transport_kind_is_blocking() {
    assert_eq!(TransportKind::default(), TransportKind::Blocking);
}

#[test]
fn reactor_serves_keep_alive_requests_on_one_connection() {
    let server = reactor_server(2);
    let addr = server.local_addr();

    let mut stream = TcpStream::connect(addr).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .expect("write timeout");

    stream
        .write_all(b"GET /ok HTTP/1.1\r\nHost: x\r\nConnection: keep-alive\r\n\r\n")
        .expect("write first request");
    let first = read_one_response(&mut stream).expect("first response");
    assert!(first.starts_with("HTTP/1.1 200"), "got: {first}");
    assert!(first.ends_with("ok"), "got: {first}");

    stream
        .write_all(b"GET /json HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .expect("write second request");
    let second = read_one_response(&mut stream).expect("second response");
    assert!(second.starts_with("HTTP/1.1 200"), "got: {second}");
    assert!(second.contains("\"ok\":true"), "got: {second}");

    server.shutdown();
}

#[test]
fn reactor_and_blocking_agree_on_observable_outcomes() {
    let blocking = blocking_server(2);
    let reactor = reactor_server(2);
    let blocking_addr = blocking.local_addr();
    let reactor_addr = reactor.local_addr();
    let client = HttpClient::new(Duration::from_secs(3));

    for path in ["/ok", "/json", "/big", "/missing"] {
        let expected = client.get(blocking_addr, path).expect("blocking response");
        let actual = client.get(reactor_addr, path).expect("reactor response");
        assert_eq!(actual.status, expected.status, "status mismatch for {path}");
        assert_eq!(
            actual.body.as_bytes(),
            expected.body.as_bytes(),
            "body mismatch for {path}"
        );
    }

    let blocking_stats = blocking.stats();
    let reactor_stats = reactor.stats();
    assert_eq!(
        blocking_stats.requests, reactor_stats.requests,
        "request counters must agree after identical load"
    );

    blocking.shutdown();
    reactor.shutdown();
}

#[test]
fn reactor_queue_full_rejects_and_the_server_survives() {
    let mut server_config = config(1);
    server_config.max_connections = 2;
    server_config.read_timeout = Duration::from_millis(500);
    server_config.idle_timeout = Duration::from_millis(500);
    let server = Server::builder(server_config)
        .router(router())
        .with_transport(TransportKind::Reactor)
        .build()
        .expect("build")
        .serve()
        .expect("serve");
    let addr = server.local_addr();

    // Occupy the single worker and the queue with clients that never finish.
    let mut held = Vec::new();
    for _ in 0..4 {
        if let Ok(mut stream) = TcpStream::connect(addr) {
            let _ = stream.write_all(b"GET /ok HTTP/1.1\r\nHost: x\r\n");
            held.push(stream);
        }
    }

    // Extra connections must not hang the process or be accepted forever.
    let started = Instant::now();
    let mut extra = 0;
    for _ in 0..20 {
        if TcpStream::connect(addr).is_ok() {
            extra += 1;
        }
    }
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "accept loop stalled"
    );
    drop(held);

    // Once the slow clients are gone the server serves normally again.
    let client = HttpClient::new(Duration::from_secs(3));
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut served = false;
    while Instant::now() < deadline {
        if let Ok(response) = client.get(addr, "/ok")
            && response.status == Status::OK
        {
            served = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        served,
        "server did not recover after the flood (extra connects: {extra})"
    );
    server.shutdown();
}

#[test]
fn reactor_client_disconnect_mid_request_does_not_kill_a_worker() {
    let server = reactor_server(1);
    let addr = server.local_addr();

    for _ in 0..20 {
        let mut stream = TcpStream::connect(addr).expect("connect");
        stream
            .write_all(b"GET /ok HTTP/1.1\r\nHost: x\r\n")
            .expect("write");
        // Drop without reading: a worker is left waiting for a body/newline.
    }

    let client = HttpClient::new(Duration::from_secs(3));
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut served = false;
    while Instant::now() < deadline {
        if let Ok(response) = client.get(addr, "/ok")
            && response.status == Status::OK
        {
            served = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        served,
        "worker did not recover after mid-request disconnects"
    );
    server.shutdown();
}

#[test]
fn reactor_garbage_input_is_rejected_without_panicking() {
    let server = reactor_server(1);
    let addr = server.local_addr();
    for payload in [&b"\r\n\r\n"[..], b"garbage\r\n\r\n", b"GET\r\n\r\n"] {
        let mut stream = TcpStream::connect(addr).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("read timeout");
        stream.write_all(payload).expect("write");
        let mut buf = [0u8; 512];
        let _ = stream.read(&mut buf); // response or close; must not hang or panic
    }

    let client = HttpClient::new(Duration::from_secs(3));
    let response = client.get(addr, "/ok").expect("server still serves");
    assert_eq!(response.status, Status::OK);
    server.shutdown();
}

#[test]
fn reactor_shutdown_with_no_connections_is_clean() {
    let server = reactor_server(2);
    let report = server.shutdown();
    assert_eq!(report.requests, 0);
    assert_eq!(report.in_flight, 0);
}

/// Bounded soak size for the parity run (connections are fixed; requests per
/// connection is env-scalable like `NEXA_SOAK_REQUESTS` in `reliability.rs`).
/// The design's >= 10 minute soak parity is a 13B exit-gate item and lands
/// with the impl-5 parity/benchmark commission, not here.
fn soak_requests_per_connection() -> usize {
    const DEFAULT: usize = 25;
    const CAP: usize = 10_000;
    match std::env::var("NEXA_REACTOR_SOAK") {
        Ok(raw) => match raw.trim().parse::<usize>() {
            Ok(value) if value > 0 => value.min(CAP),
            _ => DEFAULT,
        },
        Err(_) => DEFAULT,
    }
}

#[test]
fn reactor_soak_parity_matches_blocking_transport() {
    const CONNECTIONS: usize = 16;

    fn soak_run(transport: TransportKind) -> ServerStats {
        let requests_per_connection = soak_requests_per_connection();
        let server = Server::builder(config(4))
            .router(router())
            .with_transport(transport)
            .build()
            .expect("build")
            .serve()
            .expect("serve");
        let addr = server.local_addr();
        let client = HttpClient::new(Duration::from_secs(5));
        let mut failures = 0usize;
        for _ in 0..CONNECTIONS {
            for _ in 0..requests_per_connection {
                match client.get(addr, "/ok") {
                    Ok(response) if response.status == Status::OK => {}
                    _ => failures += 1,
                }
            }
        }
        assert_eq!(failures, 0, "failures under {transport} transport");
        // `stats()` read immediately after the client's last response can
        // observe the server mid-bookkeeping (one completion still
        // in-flight) — an observed 399 vs 400 flake in impl-5 CI. Poll until
        // the server has recorded every completion (or a deadline) instead;
        // the comparison stays exact.
        let expected = (CONNECTIONS * requests_per_connection) as u64;
        let deadline = Instant::now() + Duration::from_secs(10);
        let stats = loop {
            let current = server.stats();
            if current.completed >= expected || Instant::now() >= deadline {
                break current;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        server.shutdown();
        stats
    }

    let blocking = soak_run(TransportKind::Blocking);
    let reactor = soak_run(TransportKind::Reactor);
    assert_eq!(
        blocking.requests, reactor.requests,
        "identical load must produce identical request counts"
    );
    assert_eq!(
        blocking.completed, reactor.completed,
        "identical load must produce identical completion counts"
    );
}

// ---------------------------------------------------------------------------
// WebSocket over the reactor path (features: reactor + ws; local only, PD-21)
// ---------------------------------------------------------------------------

#[cfg(feature = "ws")]
mod reactor_ws {
    use super::*;
    use nexa_http::{WsConfig, WsError, WsMessage, WsSession};

    const RFC_KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";
    const RFC_ACCEPT: &str = "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";

    fn echo_handler(message: WsMessage, ws: &mut WsSession<'_>) -> Result<(), WsError> {
        match message {
            WsMessage::Text(text) => ws.send_text(&text),
            WsMessage::Binary(bytes) => ws.send_binary(&bytes),
        }
    }

    fn frame(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
        assert!(payload.len() <= 125, "test payloads stay one-byte length");
        let mut out = vec![if fin { 0x80 | opcode } else { opcode }];
        let len = payload.len();
        out.push(0x80 | len as u8);
        let key = [0x12u8, 0x34, 0x56, 0x78];
        out.extend_from_slice(&key);
        out.extend(payload.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
        out
    }

    #[test]
    fn reactor_ws_handshake_echo_and_close() {
        let mut ws_router = Router::new();
        ws_router.get_ws(
            "/echo",
            WsConfig::new().with_allow_origins(["*"]),
            echo_handler,
        );
        let server = Server::builder(config(2))
            .router(ws_router)
            .with_transport(TransportKind::Reactor)
            .build()
            .expect("build")
            .serve()
            .expect("serve");
        let addr = server.local_addr();

        let mut stream = TcpStream::connect(addr).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("read timeout");
        let request = format!(
            "GET /echo HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: keep-alive, Upgrade\r\nSec-WebSocket-Key: {RFC_KEY}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        stream
            .write_all(request.as_bytes())
            .expect("write handshake");

        let mut buf = Vec::new();
        let mut byte = [0u8; 1];
        while !buf.ends_with(b"\r\n\r\n") && buf.len() < 16 * 1024 {
            stream.read_exact(&mut byte).expect("read head");
            buf.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&buf).into_owned();
        assert!(head.starts_with("HTTP/1.1 101"), "got: {head}");
        assert!(head.contains(RFC_ACCEPT), "got: {head}");

        stream
            .write_all(&frame(true, 0x1, b"hello reactor"))
            .expect("write text frame");
        let echo_head = {
            let mut h = [0u8; 2];
            stream.read_exact(&mut h).expect("read echo head");
            h
        };
        assert_eq!(echo_head[0] & 0x0F, 0x1, "expected text frame");
        let echo_len = (echo_head[1] & 0x7F) as usize;
        let mut payload = vec![0u8; echo_len];
        stream.read_exact(&mut payload).expect("read echo payload");
        assert_eq!(payload, b"hello reactor");

        stream
            .write_all(&frame(true, 0x8, &[0x03, 0xE8]))
            .expect("write close frame");

        server.shutdown();
    }
}

// ---------------------------------------------------------------------------
// TLS over the reactor path (features: reactor + tls; local only, PD-21)
// ---------------------------------------------------------------------------

#[cfg(feature = "tls")]
mod reactor_tls {
    use super::*;
    use nexa_http::TlsServerConfig;
    use nexa_tls::{ClientConfig, TlsConnector};
    use std::path::PathBuf;
    use std::process::Command;

    struct TestCerts {
        dir: PathBuf,
        cert: PathBuf,
        key: PathBuf,
    }

    impl TestCerts {
        fn generate(tag: &str) -> TestCerts {
            let unique = format!(
                "nexa-http-reactor-tls-{}-{}-{}",
                tag,
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            );
            let dir = std::env::temp_dir().join(unique);
            std::fs::create_dir_all(&dir).expect("temp dir");
            let cert = dir.join("cert.pem");
            let key = dir.join("key.pem");
            let output = Command::new("openssl")
                .args([
                    "req",
                    "-x509",
                    "-newkey",
                    "rsa:2048",
                    "-keyout",
                    key.to_str().unwrap(),
                    "-out",
                    cert.to_str().unwrap(),
                    "-days",
                    "1",
                    "-nodes",
                    "-subj",
                    "/CN=localhost",
                    "-addext",
                    "subjectAltName=DNS:localhost,IP:127.0.0.1",
                ])
                .output()
                .expect("the `openssl` CLI is required to generate test certificates");
            assert!(
                output.status.success(),
                "openssl req failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            TestCerts { dir, cert, key }
        }
    }

    impl Drop for TestCerts {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn reactor_tls_verified_get_end_to_end() {
        let certs = TestCerts::generate("e2e");
        let server = Server::builder(config(2))
            .router(router())
            .with_tls(TlsServerConfig::new(certs.cert.clone(), certs.key.clone()))
            .with_transport(TransportKind::Reactor)
            .build()
            .expect("TLS acceptor must build with a valid cert/key pair")
            .serve()
            .expect("serve");
        let addr = server.local_addr();

        let tcp = nexa_net::NetStack::new(nexa_net::NetConfig::default().with_timeouts(
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_secs(2),
        ))
        .connect(addr)
        .expect("connect tcp");
        let client_config = ClientConfig::verifying("localhost").with_ca_file(&certs.cert);
        let connector = TlsConnector::new(client_config).expect("connector");
        let mut tls = connector.connect(tcp).expect("TLS handshake");
        tls.write_all(b"GET /ok HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .expect("write request");
        let mut response = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match tls.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => response.extend_from_slice(&buf[..n]),
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    break;
                }
                Err(err) => panic!("read response failed: {err}"),
            }
        }
        let text = String::from_utf8_lossy(&response);
        assert!(text.starts_with("HTTP/1.1 200"), "got: {text}");
        assert!(text.ends_with("ok"), "got: {text}");

        let report = server.shutdown();
        assert!(report.is_clean() || report.in_flight <= 1);
    }
}
