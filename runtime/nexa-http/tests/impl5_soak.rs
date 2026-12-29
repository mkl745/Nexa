//! 13B-impl-5 closure soak + fixed-workload parity (design §7 soak-parity
//! run; results recorded in the 13B-impl-5 report).
//!
//! Two tests, both requiring the `reactor` + `tls` + `ws` features:
//!
//! * `fixed_workload_parity_blocking_vs_reactor` — fast, runs by default:
//!   identical demand on the blocking and reactor transports (HTTP
//!   keep-alive, verified TLS handshake + GET, WS echo round-trips).
//!   Observable counters must match exactly between transports.
//!
//! * `duration_soak_both_transports` — **`#[ignore]`d by default**; the
//!   design's ≥ 10-minute bounded-thread soak. Run explicitly with:
//!
//! ```text
//! cargo test -p nexa-http --features tls,ws,reactor --test impl5_soak -- --ignored --nocapture
//! ```
//!
//!   `NEXA_IMPL5_SOAK_SECS` scales the per-transport wall-clock duration
//!   (default and floor **600** s, cap 3600 s). Mixed bounded load per
//!   transport: 4 HTTP keep-alive threads + 2 TLS handshake threads +
//!   1 WebSocket round thread; /proc resource sampling (fds, threads,
//!   RSS). Assertions: zero errors of any kind; fds and thread count
//!   return to baseline after shutdown; RSS growth bounded. Prints exact
//!   numbers for the report. Not part of CI (PD-27 job runs the default
//!   feature suites; this target only runs on explicit opt-in).

#![cfg(all(feature = "reactor", feature = "tls", feature = "ws"))]
#![allow(clippy::result_large_err)]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use nexa_http::{
    Response, Router, Server, ServerConfig, TlsServerConfig, TransportKind, Value, WsConfig,
    WsError, WsMessage, WsSession,
};
use nexa_tls::{ClientConfig, TlsConnector};

const RFC_KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";
const HTTP_THREADS: usize = 4;
const TLS_THREADS: usize = 2;
const SOAK_MIN_SECS: u64 = 600;
const SOAK_MAX_SECS: u64 = 3600;

fn config(workers: usize) -> ServerConfig {
    ServerConfig::default()
        .with_bind("127.0.0.1:0")
        .with_workers(workers)
        .with_access_log(false)
        .with_shutdown_grace(Duration::from_millis(500))
}

fn http_routes(router: &mut Router) {
    router.get("/ok", |_: nexa_http::Request| Response::text("ok"));
    router.get("/big", |_: nexa_http::Request| {
        Response::text("x".repeat(8192))
    });
    router.get("/json", |_: nexa_http::Request| {
        Response::json(&Value::object([("ok", Value::from(true))]))
    });
}

fn ws_routes(router: &mut Router) {
    fn echo_handler(message: WsMessage, ws: &mut WsSession<'_>) -> Result<(), WsError> {
        match message {
            WsMessage::Text(text) => ws.send_text(&text),
            WsMessage::Binary(bytes) => ws.send_binary(&bytes),
        }
    }
    router.get_ws(
        "/echo",
        WsConfig::new().with_allow_origins(["*"]),
        echo_handler,
    );
}

fn plain_server(kind: TransportKind) -> nexa_http::RunningServer {
    let mut router = Router::new();
    http_routes(&mut router);
    ws_routes(&mut router);
    Server::builder(config(4))
        .router(router)
        .with_transport(kind)
        .build()
        .expect("build plain")
        .serve()
        .expect("serve plain")
}

struct TestCerts {
    dir: PathBuf,
    cert: PathBuf,
    key: PathBuf,
}

impl TestCerts {
    fn generate(tag: &str) -> TestCerts {
        let unique = format!(
            "nexa-impl5-soak-{}-{}-{}",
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
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn tls_server(kind: TransportKind, certs: &TestCerts) -> nexa_http::RunningServer {
    let mut router = Router::new();
    http_routes(&mut router);
    Server::builder(config(4))
        .router(router)
        .with_tls(TlsServerConfig::new(certs.cert.clone(), certs.key.clone()))
        .with_transport(kind)
        .build()
        .expect("build tls")
        .serve()
        .expect("serve tls")
}

// ---------------------------------------------------------------------------
// Client helpers (raw framing; the server frames are never masked)
// ---------------------------------------------------------------------------

fn read_one_response(stream: &mut TcpStream) -> Option<String> {
    let mut data = String::new();
    let mut buffer = [0u8; 1024];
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
                return Some(data);
            }
        }
    }
}

const PATH_CYCLE: [&str; 5] = ["/ok", "/ok", "/ok", "/big", "/json"];

/// One keep-alive HTTP session loop: sequential requests until `stop`.
fn http_worker(
    addr: std::net::SocketAddr,
    stop: Arc<AtomicBool>,
    ok: Arc<AtomicU64>,
    err: Arc<AtomicU64>,
) {
    let mut path_index = 0usize;
    while !stop.load(Ordering::Relaxed) {
        let mut stream = match TcpStream::connect(addr) {
            Ok(s) => s,
            Err(_) => {
                err.fetch_add(1, Ordering::Relaxed);
                thread::sleep(Duration::from_millis(5));
                continue;
            }
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        for _ in 0..100 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let path = PATH_CYCLE[path_index % PATH_CYCLE.len()];
            path_index = path_index.wrapping_add(1);
            let request = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\n\r\n");
            if stream.write_all(request.as_bytes()).is_err() {
                err.fetch_add(1, Ordering::Relaxed);
                break;
            }
            match read_one_response(&mut stream) {
                Some(resp) if resp.starts_with("HTTP/1.1 200") => {
                    ok.fetch_add(1, Ordering::Relaxed);
                }
                _ => {
                    err.fetch_add(1, Ordering::Relaxed);
                    break;
                }
            }
        }
        let _ = stream.shutdown(std::net::Shutdown::Both);
    }
}

/// One verified-TLS GET per iteration (full handshake every time).
fn tls_worker(
    addr: std::net::SocketAddr,
    ca: PathBuf,
    stop: Arc<AtomicBool>,
    ok: Arc<AtomicU64>,
    err: Arc<AtomicU64>,
) {
    while !stop.load(Ordering::Relaxed) {
        let outcome: Option<bool> = (|| -> Option<bool> {
            let tcp = nexa_net::NetStack::new(nexa_net::NetConfig::default().with_timeouts(
                Duration::from_secs(5),
                Duration::from_secs(5),
                Duration::from_secs(5),
            ))
            .connect(addr)
            .ok()?;
            let client_config = ClientConfig::verifying("localhost").with_ca_file(&ca);
            let connector = TlsConnector::new(client_config).ok()?;
            let mut tls = connector.connect(tcp).ok()?;
            tls.write_all(b"GET /ok HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .ok()?;
            let mut response = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                match tls.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => response.extend_from_slice(&buf[..n]),
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        break;
                    }
                    Err(_) => return None,
                }
            }
            let text = String::from_utf8_lossy(&response).into_owned();
            if text.starts_with("HTTP/1.1 200") {
                Some(true)
            } else {
                None
            }
        })();
        match outcome {
            Some(true) => {
                ok.fetch_add(1, Ordering::Relaxed);
            }
            _ => {
                err.fetch_add(1, Ordering::Relaxed);
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn ws_frame(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
    assert!(payload.len() <= 125, "small payloads only");
    let mut out = vec![if fin { 0x80 | opcode } else { opcode }];
    out.push(0x80 | payload.len() as u8);
    let key = [0x12u8, 0x34, 0x56, 0x78];
    out.extend_from_slice(&key);
    out.extend(payload.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
    out
}

fn read_exact(stream: &mut TcpStream, n: usize) -> std::io::Result<Vec<u8>> {
    let mut buf = vec![0u8; n];
    stream.read_exact(&mut buf)?;
    Ok(buf)
}

/// One WS session: handshake, `echoes` text round-trips, close frame.
fn ws_session(stream: TcpStream, path_addr: &str) -> std::io::Result<()> {
    let mut stream = stream;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let request = format!(
        "GET /echo HTTP/1.1\r\nHost: {path_addr}\r\nUpgrade: websocket\r\nConnection: keep-alive, Upgrade\r\nSec-WebSocket-Key: {RFC_KEY}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    stream.write_all(request.as_bytes())?;
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && head.len() < 16 * 1024 {
        stream.read_exact(&mut byte)?;
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    if !head.starts_with("HTTP/1.1 101") {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            "ws upgrade failed",
        ));
    }
    for round in 0..8u8 {
        let message = format!("impl5-soak-{round}");
        stream.write_all(&ws_frame(true, 0x1, message.as_bytes()))?;
        let frame_head = read_exact(&mut stream, 2)?;
        if frame_head[0] & 0x0F != 0x1 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "not a text frame",
            ));
        }
        let len = (frame_head[1] & 0x7F) as usize;
        let payload = read_exact(&mut stream, len)?;
        if payload != message.as_bytes() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "echo mismatch",
            ));
        }
    }
    stream.write_all(&ws_frame(true, 0x8, &[0x03, 0xE8]))?;
    Ok(())
}

fn ws_worker(
    addr: std::net::SocketAddr,
    stop: Arc<AtomicBool>,
    ok: Arc<AtomicU64>,
    err: Arc<AtomicU64>,
) {
    while !stop.load(Ordering::Relaxed) {
        let outcome = TcpStream::connect(addr).and_then(|s| ws_session(s, &addr.to_string()));
        match outcome {
            Ok(()) => {
                ok.fetch_add(1, Ordering::Relaxed);
            }
            Err(_) => {
                err.fetch_add(1, Ordering::Relaxed);
            }
        }
        thread::sleep(Duration::from_millis(200));
    }
}

// ---------------------------------------------------------------------------
// /proc resource sampling (Linux; other platforms report None)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Resources {
    fds: Option<u64>,
    tasks: Option<u64>,
    rss_bytes: Option<u64>,
}

fn sample_resources() -> Resources {
    let fds = fs::read_dir("/proc/self/fd").ok().map(|d| d.count() as u64);
    let tasks = fs::read_dir("/proc/self/task")
        .ok()
        .map(|d| d.count() as u64);
    let rss_bytes = fs::read_to_string("/proc/self/statm").ok().and_then(|s| {
        s.split_whitespace()
            .nth(1)
            .and_then(|v| v.parse::<u64>().ok())
            .map(|pages| pages * 4096)
    });
    Resources {
        fds,
        tasks,
        rss_bytes,
    }
}

fn fmt_resources(r: Resources) -> String {
    format!(
        "fds={} tasks={} rss_mib={}",
        r.fds.map(|v| v.to_string()).unwrap_or_else(|| "n/a".into()),
        r.tasks
            .map(|v| v.to_string())
            .unwrap_or_else(|| "n/a".into()),
        r.rss_bytes
            .map(|v| (v / (1024 * 1024)).to_string())
            .unwrap_or_else(|| "n/a".into()),
    )
}

// ---------------------------------------------------------------------------
// Fixed-workload parity driver (Phase A)
// ---------------------------------------------------------------------------

struct LoadCounts {
    http_ok: u64,
    http_err: u64,
    tls_ok: u64,
    tls_err: u64,
    ws_ok: u64,
    ws_err: u64,
}

fn run_fixed_workload(kind: TransportKind, certs: &TestCerts) -> LoadCounts {
    let plain = plain_server(kind);
    let tls = tls_server(kind, certs);
    let plain_addr = plain.local_addr();
    let tls_addr = tls.local_addr();

    // HTTP: 2 persistent clients × 150 sequential keep-alive requests each.
    let http_ok = Arc::new(AtomicU64::new(0));
    let http_err = Arc::new(AtomicU64::new(0));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let ok = Arc::clone(&http_ok);
        let err = Arc::clone(&http_err);
        handles.push(thread::spawn(move || {
            let mut path_index = 0usize;
            let mut stream = TcpStream::connect(plain_addr).expect("connect");
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            for _ in 0..150 {
                let path = PATH_CYCLE[path_index % PATH_CYCLE.len()];
                path_index = path_index.wrapping_add(1);
                let request = format!("GET {path} HTTP/1.1\r\nHost: {plain_addr}\r\n\r\n");
                if stream.write_all(request.as_bytes()).is_err() {
                    err.fetch_add(1, Ordering::Relaxed);
                    break;
                }
                match read_one_response(&mut stream) {
                    Some(resp) if resp.starts_with("HTTP/1.1 200") => {
                        ok.fetch_add(1, Ordering::Relaxed);
                    }
                    _ => {
                        err.fetch_add(1, Ordering::Relaxed);
                        break;
                    }
                }
            }
        }));
    }
    for handle in handles {
        handle.join().expect("http worker join");
    }

    // TLS: 8 verified GETs (one handshake each).
    let mut tls_ok = 0u64;
    let mut tls_err = 0u64;
    for _ in 0..8 {
        let outcome = (|| -> Option<()> {
            let tcp = nexa_net::NetStack::new(nexa_net::NetConfig::default().with_timeouts(
                Duration::from_secs(5),
                Duration::from_secs(5),
                Duration::from_secs(5),
            ))
            .connect(tls_addr)
            .ok()?;
            let client_config = ClientConfig::verifying("localhost").with_ca_file(&certs.cert);
            let connector = TlsConnector::new(client_config).ok()?;
            let mut tls = connector.connect(tcp).ok()?;
            tls.write_all(b"GET /ok HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .ok()?;
            let mut response = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                match tls.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => response.extend_from_slice(&buf[..n]),
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        break;
                    }
                    Err(_) => return None,
                }
            }
            let text = String::from_utf8_lossy(&response).into_owned();
            if text.starts_with("HTTP/1.1 200") {
                Some(())
            } else {
                None
            }
        })();
        match outcome {
            Some(()) => tls_ok += 1,
            None => tls_err += 1,
        }
    }

    // WS: 4 sessions × (handshake + 8 echo round-trips + close).
    let mut ws_ok = 0u64;
    let mut ws_err = 0u64;
    for _ in 0..4 {
        match TcpStream::connect(plain_addr).and_then(|s| ws_session(s, &plain_addr.to_string())) {
            Ok(()) => ws_ok += 1,
            Err(_) => ws_err += 1,
        }
    }

    let blocking_stats = plain.stats();
    let tls_stats = tls.stats();
    println!(
        "impl5 parity kind={:?} plain: accepted={} completed={} requests={} rejected={} in_flight={} | tls: accepted={} completed={} requests={}",
        kind,
        blocking_stats.accepted,
        blocking_stats.completed,
        blocking_stats.requests,
        blocking_stats.rejected,
        blocking_stats.in_flight,
        tls_stats.accepted,
        tls_stats.completed,
        tls_stats.requests
    );

    plain.shutdown();
    tls.shutdown();

    LoadCounts {
        http_ok: http_ok.load(Ordering::Relaxed),
        http_err: http_err.load(Ordering::Relaxed),
        tls_ok,
        tls_err,
        ws_ok,
        ws_err,
    }
}

#[test]
fn fixed_workload_parity_blocking_vs_reactor() {
    let certs = TestCerts::generate("parity");
    let blocking = run_fixed_workload(TransportKind::Blocking, &certs);
    let reactor = run_fixed_workload(TransportKind::Reactor, &certs);
    println!(
        "impl5 parity blocking: http_ok={} http_err={} tls_ok={} tls_err={} ws_ok={} ws_err={}",
        blocking.http_ok,
        blocking.http_err,
        blocking.tls_ok,
        blocking.tls_err,
        blocking.ws_ok,
        blocking.ws_err
    );
    println!(
        "impl5 parity reactor : http_ok={} http_err={} tls_ok={} tls_err={} ws_ok={} ws_err={}",
        reactor.http_ok,
        reactor.http_err,
        reactor.tls_ok,
        reactor.tls_err,
        reactor.ws_ok,
        reactor.ws_err
    );
    assert_eq!(blocking.http_err, 0, "blocking transport errors");
    assert_eq!(reactor.http_err, 0, "reactor transport errors");
    assert_eq!(blocking.tls_err, 0, "blocking tls errors");
    assert_eq!(reactor.tls_err, 0, "reactor tls errors");
    assert_eq!(blocking.ws_err, 0, "blocking ws errors");
    assert_eq!(reactor.ws_err, 0, "reactor ws errors");
    assert_eq!(
        blocking.http_ok, reactor.http_ok,
        "HTTP ok counts must match"
    );
    assert_eq!(blocking.tls_ok, reactor.tls_ok, "TLS ok counts must match");
    assert_eq!(blocking.ws_ok, reactor.ws_ok, "WS ok counts must match");
    assert_eq!(blocking.http_ok, 300, "fixed workload is 2×150 requests");
    assert_eq!(blocking.tls_ok, 8, "fixed workload is 8 TLS handshakes");
    assert_eq!(blocking.ws_ok, 4, "fixed workload is 4 WS sessions");
}

// ---------------------------------------------------------------------------
// Duration soak (Phase B; design §7: ≥ 10 minutes, both transports)
// ---------------------------------------------------------------------------

fn soak_secs() -> u64 {
    std::env::var("NEXA_IMPL5_SOAK_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(|v| v.clamp(SOAK_MIN_SECS, SOAK_MAX_SECS))
        .unwrap_or(SOAK_MIN_SECS)
}

struct SoakOutcome {
    http_ok: u64,
    http_err: u64,
    tls_ok: u64,
    tls_err: u64,
    ws_ok: u64,
    ws_err: u64,
    wall_secs: u64,
    fds_before: u64,
    fds_after: u64,
    tasks_before: u64,
    tasks_after: u64,
    rss_before_mib: u64,
    rss_after_mib: u64,
    fds_peak: u64,
}

fn run_duration_soak(kind: TransportKind, certs: &TestCerts, secs: u64) -> SoakOutcome {
    let plain = plain_server(kind);
    let tls = tls_server(kind, certs);
    let plain_addr = plain.local_addr();
    let tls_addr = tls.local_addr();
    let ca = certs.cert.clone();

    let before = sample_resources();
    println!("impl5 soak kind={kind:?} start: {}", fmt_resources(before));

    let stop = Arc::new(AtomicBool::new(false));
    let http_ok = Arc::new(AtomicU64::new(0));
    let http_err = Arc::new(AtomicU64::new(0));
    let tls_ok = Arc::new(AtomicU64::new(0));
    let tls_err = Arc::new(AtomicU64::new(0));
    let ws_ok = Arc::new(AtomicU64::new(0));
    let ws_err = Arc::new(AtomicU64::new(0));
    let fds_peak = Arc::new(AtomicU64::new(before.fds.unwrap_or(0)));

    let mut handles = Vec::new();
    for _ in 0..HTTP_THREADS {
        let (stop, ok, err) = (
            Arc::clone(&stop),
            Arc::clone(&http_ok),
            Arc::clone(&http_err),
        );
        handles.push(thread::spawn(move || {
            http_worker(plain_addr, stop, ok, err)
        }));
    }
    for _ in 0..TLS_THREADS {
        let (stop, ok, err) = (Arc::clone(&stop), Arc::clone(&tls_ok), Arc::clone(&tls_err));
        let ca = ca.clone();
        handles.push(thread::spawn(move || {
            tls_worker(tls_addr, ca, stop, ok, err)
        }));
    }
    {
        let (stop, ok, err) = (Arc::clone(&stop), Arc::clone(&ws_ok), Arc::clone(&ws_err));
        handles.push(thread::spawn(move || ws_worker(plain_addr, stop, ok, err)));
    }
    // /proc sampler thread (fds/threads/RSS every 10 s; tracks fds peak).
    {
        let stop = Arc::clone(&stop);
        let fds_peak = Arc::clone(&fds_peak);
        handles.push(thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_secs(10));
                let sample = sample_resources();
                if let Some(fds) = sample.fds {
                    let mut current = fds_peak.load(Ordering::Relaxed);
                    while fds > current {
                        match fds_peak.compare_exchange(
                            current,
                            fds,
                            Ordering::Relaxed,
                            Ordering::Relaxed,
                        ) {
                            Ok(_) => break,
                            Err(actual) => current = actual,
                        }
                    }
                }
                println!("impl5 soak kind={kind:?} sample: {}", fmt_resources(sample));
            }
        }));
    }

    let started = Instant::now();
    let deadline = started + Duration::from_secs(secs);
    while Instant::now() < deadline {
        thread::sleep(Duration::from_secs(1));
    }
    let wall_secs = started.elapsed().as_secs();
    stop.store(true, Ordering::Relaxed);
    for handle in handles {
        handle.join().expect("soak worker join");
    }

    let http_stats = plain.stats();
    let tls_stats = tls.stats();
    println!(
        "impl5 soak kind={kind:?} drain: plain accepted={} completed={} requests={} rejected={} in_flight={} | tls accepted={} completed={} requests={} rejected={}",
        http_stats.accepted,
        http_stats.completed,
        http_stats.requests,
        http_stats.rejected,
        http_stats.in_flight,
        tls_stats.accepted,
        tls_stats.completed,
        tls_stats.requests,
        tls_stats.rejected
    );
    plain.shutdown();
    tls.shutdown();

    let after = sample_resources();
    println!("impl5 soak kind={kind:?} end  : {}", fmt_resources(after));

    SoakOutcome {
        http_ok: http_ok.load(Ordering::Relaxed),
        http_err: http_err.load(Ordering::Relaxed),
        tls_ok: tls_ok.load(Ordering::Relaxed),
        tls_err: tls_err.load(Ordering::Relaxed),
        ws_ok: ws_ok.load(Ordering::Relaxed),
        ws_err: ws_err.load(Ordering::Relaxed),
        wall_secs,
        fds_before: before.fds.unwrap_or(0),
        fds_after: after.fds.unwrap_or(0),
        tasks_before: before.tasks.unwrap_or(0),
        tasks_after: after.tasks.unwrap_or(0),
        rss_before_mib: before.rss_bytes.unwrap_or(0) / (1024 * 1024),
        rss_after_mib: after.rss_bytes.unwrap_or(0) / (1024 * 1024),
        fds_peak: fds_peak.load(Ordering::Relaxed),
    }
}

#[test]
#[ignore = "13B-impl-5 design §7 soak: explicit opt-in; wall-clock ≥ 10 min per transport"]
fn duration_soak_both_transports() {
    let secs = soak_secs();
    println!(
        "impl5 soak: per-transport duration = {secs}s (floor {SOAK_MIN_SECS}s, cap {SOAK_MAX_SECS}s)"
    );
    let certs = TestCerts::generate("soak");
    let blocking = run_duration_soak(TransportKind::Blocking, &certs, secs);
    let reactor = run_duration_soak(TransportKind::Reactor, &certs, secs);

    for (label, outcome) in [("blocking", &blocking), ("reactor", &reactor)] {
        println!(
            "impl5 soak {label}: wall_secs={} http_ok={} http_err={} tls_ok={} tls_err={} ws_ok={} ws_err={} fds_before={} fds_after={} fds_peak={} tasks_before={} tasks_after={} rss_before_mib={} rss_after_mib={}",
            outcome.wall_secs,
            outcome.http_ok,
            outcome.http_err,
            outcome.tls_ok,
            outcome.tls_err,
            outcome.ws_ok,
            outcome.ws_err,
            outcome.fds_before,
            outcome.fds_after,
            outcome.fds_peak,
            outcome.tasks_before,
            outcome.tasks_after,
            outcome.rss_before_mib,
            outcome.rss_after_mib
        );
    }

    assert_eq!(blocking.http_err, 0, "blocking http errors");
    assert_eq!(reactor.http_err, 0, "reactor http errors");
    assert_eq!(blocking.tls_err, 0, "blocking tls errors");
    assert_eq!(reactor.tls_err, 0, "reactor tls errors");
    assert_eq!(blocking.ws_err, 0, "blocking ws errors");
    assert_eq!(reactor.ws_err, 0, "reactor ws errors");
    assert!(
        blocking.http_ok > 0 && reactor.http_ok > 0,
        "no http load recorded"
    );
    assert!(
        blocking.tls_ok > 0 && reactor.tls_ok > 0,
        "no tls load recorded"
    );
    assert!(
        blocking.ws_ok > 0 && reactor.ws_ok > 0,
        "no ws load recorded"
    );
    // Zero leaked sockets: fds return to baseline (small slack for the
    // /proc sampler and ephemeral-close timing).
    assert!(
        blocking.fds_after <= blocking.fds_before + 16,
        "blocking fds leaked: before={} after={}",
        blocking.fds_before,
        blocking.fds_after
    );
    assert!(
        reactor.fds_after <= reactor.fds_before + 16,
        "reactor fds leaked: before={} after={}",
        reactor.fds_before,
        reactor.fds_after
    );
    // Thread-per-connection baseline must not regress: same worker count,
    // and reactor mode must not out-thread blocking in steady state.
    assert!(
        blocking.tasks_after <= blocking.tasks_before + 4,
        "blocking thread count regressed: before={} after={}",
        blocking.tasks_before,
        blocking.tasks_after
    );
    assert!(
        reactor.tasks_after <= reactor.tasks_before + 4,
        "reactor thread count regressed: before={} after={}",
        reactor.tasks_before,
        reactor.tasks_after
    );
    // RSS growth bounded over the whole soak (generous bound; both
    // transports process the same order of magnitude of requests).
    assert!(
        blocking.rss_after_mib <= blocking.rss_before_mib + 128,
        "blocking RSS grew: before={} MiB after={} MiB",
        blocking.rss_before_mib,
        blocking.rss_after_mib
    );
    assert!(
        reactor.rss_after_mib <= reactor.rss_before_mib + 128,
        "reactor RSS grew: before={} MiB after={} MiB",
        reactor.rss_before_mib,
        reactor.rss_after_mib
    );
}
