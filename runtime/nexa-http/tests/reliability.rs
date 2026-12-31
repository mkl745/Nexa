//! Reliability tests: hostile input, timeouts, overload, resource accounting.
//!
//! These are not about happy paths. Each test asks "does the server survive, and
//! does it stay honest about what happened?".

#![allow(clippy::result_large_err)]

use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::{Duration, Instant};

use nexa_http::{HttpClient, Request, Response, Router, Server, ServerConfig, Status, Value};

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
    router
}

/// File descriptor count of this process (Linux).
fn open_fds() -> Option<usize> {
    std::fs::read_dir("/proc/self/fd")
        .ok()
        .map(|entries| entries.count())
}

/// Request count for the bounded leak soak.
///
/// The default keeps CI fast and identical to the original test. A longer
/// bounded run for release evidence (Phase 12E, `PHASE_12_EXTENDED`-style soak
/// recording) sets `NEXA_SOAK_REQUESTS`, e.g. `NEXA_SOAK_REQUESTS=20000
/// cargo test -p nexa-http --test reliability
/// file_descriptors_and_threads_do_not_leak_across_a_thousand_requests`.
/// The cap keeps an accidental huge value from turning a test into a hang; an
/// unparsable value is ignored rather than silently reducing coverage.
fn soak_requests() -> usize {
    const DEFAULT: usize = 1000;
    const CAP: usize = 200_000;
    match std::env::var("NEXA_SOAK_REQUESTS") {
        Ok(raw) => match raw.trim().parse::<usize>() {
            Ok(value) if value > 0 => value.min(CAP),
            _ => DEFAULT,
        },
        Err(_) => DEFAULT,
    }
}

/// Thread count of this process (Linux).
fn thread_count() -> Option<usize> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find_map(|line| line.strip_prefix("Threads:"))
        .and_then(|value| value.trim().parse().ok())
}

#[test]
fn a_slow_client_is_disconnected_by_the_read_deadline() {
    let mut server_config = config(2);
    server_config.read_timeout = Duration::from_millis(200);
    server_config.idle_timeout = Duration::from_millis(200);
    let server = Server::builder(server_config)
        .router(router())
        .build()
        .expect("build")
        .serve()
        .expect("serve");
    let addr = server.local_addr();

    // Slowloris: open the request and never finish it.
    let mut slow = TcpStream::connect(addr).expect("connect");
    slow.write_all(b"GET /ok HTTP/1.1\r\nHost: x\r\n")
        .expect("write partial");
    slow.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let started = Instant::now();
    let mut buffer = [0u8; 512];
    let read = slow.read(&mut buffer).unwrap_or(0);
    let elapsed = started.elapsed();
    let text = String::from_utf8_lossy(&buffer[..read]).to_string();
    // Either an explicit 408 or a plain close, but it must happen promptly.
    assert!(
        read == 0 || text.starts_with("HTTP/1.1 408"),
        "got {read} bytes: {text}"
    );
    assert!(
        elapsed < Duration::from_secs(3),
        "deadline not enforced ({elapsed:?})"
    );

    // The server is still healthy for other clients.
    let client = HttpClient::new(Duration::from_secs(3));
    assert_eq!(client.get(addr, "/ok").expect("ok").status, Status::OK);
    server.shutdown();
}

#[test]
fn a_client_that_disappears_mid_request_does_not_kill_a_worker() {
    let server = Server::builder(config(1))
        .router(router())
        .build()
        .expect("build")
        .serve()
        .expect("serve");
    let addr = server.local_addr();

    for _ in 0..20 {
        let mut stream = TcpStream::connect(addr).expect("connect");
        stream
            .write_all(b"GET /ok HTTP/1.1\r\nHost: x\r\n")
            .expect("write");
        // Abandon the connection mid-request (FIN with a truncated request).
        let _ = stream.shutdown(Shutdown::Both);
        drop(stream);
    }

    let client = HttpClient::new(Duration::from_secs(3));
    let response = client.get(addr, "/ok").expect("server still serving");
    assert_eq!(response.status, Status::OK);
    let report = server.shutdown();
    assert!(report.is_clean(), "{report:?}");
}

#[test]
fn garbage_input_is_rejected_without_panicking() {
    let server = Server::builder(config(2))
        .router(router())
        .build()
        .expect("build")
        .serve()
        .expect("serve");
    let addr = server.local_addr();

    let payloads: Vec<Vec<u8>> = vec![
        b"\x00\x01\x02\x03\r\n\r\n".to_vec(),
        b"GET\r\n\r\n".to_vec(),
        b"GET / HTTP/9.9\r\n\r\n".to_vec(),
        b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_vec(),
        b"GET /ok HTTP/1.1\r\nContent-Length: abc\r\n\r\n".to_vec(),
        b"POST /ok HTTP/1.1\r\nContent-Length: 999999999\r\n\r\n".to_vec(),
        b"GET /ok HTTP/1.1\r\n"
            .iter()
            .copied()
            .chain((0..5000u32).map(|i| (i % 26 + 65) as u8))
            .collect(),
        vec![b'A'; 20_000],
    ];

    for payload in payloads {
        let mut stream = TcpStream::connect(addr).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let _ = stream.write_all(&payload);
        let _ = stream.shutdown(Shutdown::Write);
        let mut response = String::new();
        let _ = stream.read_to_string(&mut response);
        if !response.is_empty() {
            assert!(
                response.starts_with("HTTP/1.1 4") || response.starts_with("HTTP/1.1 5"),
                "unexpected response: {:?}",
                &response[..response.len().min(80)]
            );
        }
    }

    let client = HttpClient::new(Duration::from_secs(3));
    assert_eq!(client.get(addr, "/ok").expect("ok").status, Status::OK);
    let stats = server.stats();
    assert!(
        stats.parse_errors > 0,
        "parse errors must be counted: {stats:?}"
    );
    server.shutdown();
}

#[test]
fn connections_beyond_the_queue_are_refused_but_the_server_survives() {
    let mut server_config = config(1);
    server_config.max_connections = 2;
    server_config.read_timeout = Duration::from_millis(500);
    let server = Server::builder(server_config)
        .router(router())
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

/// Reads exactly one complete HTTP response (status line + headers + body per
/// `Content-Length`) from `stream`, or `None` on EOF/timeout/protocol error.
///
/// A single `read()` is not one response: `write_response` emits the head and
/// the body as two writes, so one read can carry an orphaned body fragment and
/// the next response's bytes can be split or coalesced across reads. Consuming
/// one full response per request makes the per-connection cap test
/// deterministic (`the_per_connection_request_cap_is_enforced` flaked on CI at
/// `b6d0ef8`/`db65188`/`f65ee4a` with `left: 2, right: 3`; root cause:
/// `reports/PHASE_09_CLOSURE_UPDATE_REPORT.md` §6).
fn read_one_response(stream: &mut TcpStream) -> Option<String> {
    let mut data = String::new();
    let mut buffer = [0u8; 512];
    loop {
        let read = stream.read(&mut buffer).ok()?;
        if read == 0 {
            return None;
        }
        data.push_str(&String::from_utf8_lossy(&buffer[..read]));
        if let Some(head_end) = data.find("\r\n\r\n") {
            let content_length = data[..head_end]
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    if name.eq_ignore_ascii_case("content-length") {
                        value.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            if data.len() >= head_end + 4 + content_length {
                return Some(data);
            }
        }
        if data.len() > 65536 {
            return None;
        }
    }
}

#[test]
fn the_per_connection_request_cap_is_enforced() {
    let mut server_config = config(1);
    server_config.max_requests_per_connection = 3;
    let server = Server::builder(server_config)
        .router(router())
        .build()
        .expect("build")
        .serve()
        .expect("serve");
    let addr = server.local_addr();

    let mut stream = TcpStream::connect(addr).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut served = 0;
    for _ in 0..6 {
        if stream
            .write_all(b"GET /ok HTTP/1.1\r\nHost: x\r\n\r\n")
            .is_err()
        {
            break;
        }
        match read_one_response(&mut stream) {
            None => break,
            Some(text) => {
                if text.contains("200 OK") {
                    served += 1;
                }
                if text.contains("Connection: close") {
                    break;
                }
            }
        }
    }
    assert_eq!(
        served, 3,
        "the cap must close the connection after 3 requests"
    );
    server.shutdown();
}

#[test]
fn file_descriptors_and_threads_do_not_leak_across_a_thousand_requests() {
    let server = Server::builder(config(4))
        .router(router())
        .build()
        .expect("build")
        .serve()
        .expect("serve");
    let addr = server.local_addr();

    let client = HttpClient::new(Duration::from_secs(5));
    // Warm up so pools/arenas are allocated before the measurement.
    for _ in 0..20 {
        client.get(addr, "/ok").expect("warmup");
    }
    let fds_before = open_fds();
    let threads_before = thread_count();

    let requests = soak_requests();
    for _ in 0..requests {
        let response = client.get(addr, "/json").expect("request");
        assert_eq!(response.status, Status::OK);
    }
    let fds_after = open_fds();
    let threads_after = thread_count();
    eprintln!(
        "soak: requests={} warmup=20 total={} fds={fds_before:?}->{fds_after:?} threads={threads_before:?}->{threads_after:?}",
        requests,
        requests + 20
    );

    let stats = server.stats();
    assert_eq!(stats.requests as usize, requests + 20);
    assert_eq!(stats.completed as usize, requests + 20);
    assert_eq!(stats.in_flight, 0);

    if let (Some(before), Some(after)) = (fds_before, fds_after) {
        assert!(
            after <= before + 8,
            "descriptor leak: {before} -> {after} after {requests} requests"
        );
    }
    if let (Some(before), Some(after)) = (threads_before, threads_after) {
        assert!(
            after <= before + 2,
            "thread leak: {before} -> {after} after {requests} requests"
        );
    }
    server.shutdown();
}

#[test]
fn a_response_larger_than_the_body_cap_is_served_and_a_request_above_it_is_refused() {
    let mut server_config = config(2);
    server_config.max_body_bytes = 1024;
    let payload = "y".repeat(64 * 1024);
    let mut router = Router::new();
    let body_for_route = payload.clone();
    router.get("/large", move |_: Request| {
        Response::text(body_for_route.clone())
    });
    let server = Server::builder(server_config)
        .router(router)
        .build()
        .expect("build")
        .serve()
        .expect("serve");
    let addr = server.local_addr();
    let client = HttpClient::new(Duration::from_secs(5));

    let large = client.get(addr, "/large").expect("large response");
    assert_eq!(large.status, Status::OK);
    assert_eq!(large.body.len(), payload.len());

    let too_big = client
        .request(
            nexa_http::Method::Post,
            addr,
            "/large",
            &[("content-type", "text/plain")],
            nexa_http::Body::from_text("z".repeat(4096)),
        )
        .expect("request");
    assert_eq!(too_big.status, Status::PAYLOAD_TOO_LARGE);
    server.shutdown();
}
