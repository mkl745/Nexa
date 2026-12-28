//! TLS termination tests (`tls` feature): HTTP over system OpenSSL through
//! `ServerBuilder::with_tls`.
//!
//! Test certificates are generated on the fly with the `openssl` CLI into a
//! temporary directory; **no key material is committed**. If the CLI is
//! missing the tests fail with an explicit message rather than skipping.
//!
//! Coverage (design §4.3): verified loopback handshake (explicit CA and
//! system trust store), wrong-CA and SAN-mismatch failure, mTLS enforcement,
//! fail-closed startup on cert/key errors, no plaintext on the TLS port, and
//! handshake-failure accounting — plus the invariant that the server keeps
//! serving after a failed handshake.

#![cfg(feature = "tls")]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use nexa_http::{
    Request, Response, Router, Server, ServerConfig, TlsServerConfig, TlsVersion, Value,
};
use nexa_net::{NetConfig, NetStack};
use nexa_tls::{ClientConfig, TlsConnector, is_available};

// ---------------------------------------------------------------------------
// Test certificates (throwaway, on the fly)
// ---------------------------------------------------------------------------

struct TestCerts {
    dir: PathBuf,
    cert: PathBuf,
    key: PathBuf,
}

impl TestCerts {
    fn generate(tag: &str) -> TestCerts {
        let unique = format!(
            "nexa-http-tls-{}-{}-{}",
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

    fn cert(&self) -> &Path {
        &self.cert
    }

    fn key(&self) -> &Path {
        &self.key
    }
}

impl Drop for TestCerts {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn test_config() -> ServerConfig {
    ServerConfig::default()
        .with_bind("127.0.0.1:0")
        .with_workers(2)
        .with_access_log(false)
        .with_shutdown_grace(Duration::from_millis(500))
}

fn ok_router() -> Router {
    let mut router = Router::new();
    router.get("/ok", |_: Request| Response::text("ok"));
    router.get("/json", |_: Request| {
        Response::json(&Value::object([("ok", Value::from(true))]))
    });
    router
}

fn tls_server(certs: &TestCerts) -> nexa_http::RunningServer {
    Server::builder(test_config())
        .router(ok_router())
        .with_tls(TlsServerConfig::new(certs.cert(), certs.key()))
        .build()
        .expect("TLS acceptor must build with a valid cert/key pair")
        .serve()
        .expect("serve")
}

fn stack() -> NetStack {
    NetStack::new(NetConfig::default().with_timeouts(
        Duration::from_secs(2),
        Duration::from_secs(2),
        Duration::from_secs(2),
    ))
}

/// Performs a raw HTTP/1.1 GET over TLS and returns the full response bytes.
fn tls_get(
    addr: std::net::SocketAddr,
    target: &str,
    server_name: &str,
    ca: Option<&Path>,
) -> Vec<u8> {
    let tcp = stack().connect(addr).expect("connect tcp");
    let mut client = ClientConfig::verifying(server_name);
    if let Some(path) = ca {
        client = client.with_ca_file(path);
    }
    let connector = TlsConnector::new(client).expect("connector");
    let mut tls = connector.connect(tcp).expect("TLS handshake");
    tls.write_all(
        format!("GET {target} HTTP/1.1\r\nHost: {server_name}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    )
    .expect("write request");
    tls.flush().expect("flush request");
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
    response
}

// ---------------------------------------------------------------------------
// Environment / availability
// ---------------------------------------------------------------------------

#[test]
fn openssl_is_linked_for_tls_termination_tests() {
    assert!(
        is_available(),
        "this build has no OpenSSL 3; the TLS acceptance criteria cannot be verified here"
    );
}

// ---------------------------------------------------------------------------
// Happy path
// ---------------------------------------------------------------------------

#[test]
fn http_get_over_tls_end_to_end() {
    let certs = TestCerts::generate("e2e");
    let server = tls_server(&certs);
    let addr = server.local_addr();

    let response = tls_get(addr, "/ok", "localhost", Some(certs.cert()));
    let text = String::from_utf8_lossy(&response);
    assert!(
        text.starts_with("HTTP/1.1 200"),
        "expected 200 over TLS, got: {}",
        text.lines().next().unwrap_or("<empty>")
    );
    assert!(text.ends_with("ok"), "expected the /ok body, got: {text}");

    let report = server.shutdown();
    assert!(report.is_clean() || report.in_flight <= 1);
}

#[test]
fn http_get_over_tls_to_json_route() {
    let certs = TestCerts::generate("e2e-json");
    let server = tls_server(&certs);
    let addr = server.local_addr();

    let response = tls_get(addr, "/json", "localhost", Some(certs.cert()));
    let text = String::from_utf8_lossy(&response);
    assert!(text.starts_with("HTTP/1.1 200"), "got: {text}");
    assert!(text.contains("\"ok\":true"), "got: {text}");

    let report = server.shutdown();
    assert!(report.is_clean() || report.in_flight <= 1);
}

// ---------------------------------------------------------------------------
// Handshake failure paths (no plaintext fallback, server stays up)
// ---------------------------------------------------------------------------

#[test]
fn wrong_ca_client_cannot_handshake_and_server_keeps_serving() {
    let server_certs = TestCerts::generate("wrongca-server");
    let rogue_ca = TestCerts::generate("wrongca-rogue");
    let server = tls_server(&server_certs);
    let addr = server.local_addr();

    // Client trusts only the rogue CA: the handshake must fail.
    let tcp = stack().connect(addr).expect("connect tcp");
    let connector = TlsConnector::new(
        ClientConfig::verifying("localhost").with_ca_file(rogue_ca.cert()),
    )
    .expect("connector");
    let result = connector.connect(tcp);
    assert!(
        result.is_err(),
        "a client that does not trust the server certificate must not handshake"
    );

    // The server must survive and keep serving verified clients.
    let response = tls_get(addr, "/ok", "localhost", Some(server_certs.cert()));
    assert!(String::from_utf8_lossy(&response).starts_with("HTTP/1.1 200"));

    let report = server.shutdown();
    assert!(report.is_clean() || report.in_flight <= 1);
}

#[test]
fn san_mismatch_client_cannot_handshake() {
    let certs = TestCerts::generate("san-mismatch");
    let server = tls_server(&certs);
    let addr = server.local_addr();

    // The certificate is valid for `localhost` only; a client verifying
    // `wrong.example.com` must reject it.
    let tcp = stack().connect(addr).expect("connect tcp");
    let connector = TlsConnector::new(
        ClientConfig::verifying("wrong.example.com").with_ca_file(certs.cert()),
    )
    .expect("connector");
    let result = connector.connect(tcp);
    assert!(
        result.is_err(),
        "hostname mismatch must fail verification"
    );

    let report = server.shutdown();
    assert!(report.is_clean() || report.in_flight <= 1);
}

#[test]
fn mtls_server_rejects_clients_without_a_certificate() {
    let certs = TestCerts::generate("mtls");
    let server = Server::builder(test_config())
        .router(ok_router())
        .with_tls(TlsServerConfig::new(certs.cert(), certs.key()).with_client_auth(certs.cert()))
        .build()
        .expect("mTLS acceptor must build")
        .serve()
        .expect("serve");
    let addr = server.local_addr();

    // The client trusts the server CA but presents no client certificate.
    // With TLS 1.3 the server's `certificate_required` alert lands after the
    // client's flight, so the rejection may surface at `connect` time or at
    // the first read — what must never happen is an HTTP response.
    let tcp = stack().connect(addr).expect("connect tcp");
    let connector = TlsConnector::new(
        ClientConfig::verifying("localhost").with_ca_file(certs.cert()),
    )
    .expect("connector");
    match connector.connect(tcp) {
        Err(_) => {} // rejected at handshake — acceptable
        Ok(mut tls) => {
            let request = b"GET /ok HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
            let _ = tls.write_all(request);
            let _ = tls.flush();
            let mut response = Vec::new();
            let mut buf = [0u8; 4096];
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
                    Err(_) => break,
                }
            }
            let text = String::from_utf8_lossy(&response);
            assert!(
                !text.contains("HTTP/1.1 200"),
                "an mTLS server must never serve a client that presented no certificate"
            );
        }
    }

    let report = server.shutdown();
    assert!(report.is_clean() || report.in_flight <= 1);
}

#[test]
fn plaintext_client_gets_no_http_response_on_tls_port() {
    let certs = TestCerts::generate("plaintext");
    let server = tls_server(&certs);
    let addr = server.local_addr();

    let mut plain = std::net::TcpStream::connect(addr).expect("connect plain");
    plain
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("read timeout");
    plain
        .write_all(b"GET /ok HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("write plaintext");
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match plain.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                break;
            }
            Err(err) => panic!("read failed: {err}"),
        }
    }
    let text = String::from_utf8_lossy(&buf);
    assert!(
        !text.contains("HTTP/1.1"),
        "a plaintext client must never see an HTTP response on the TLS port, got: {text:?}"
    );

    // And the server is still healthy for TLS clients.
    let response = tls_get(addr, "/ok", "localhost", Some(certs.cert()));
    assert!(String::from_utf8_lossy(&response).starts_with("HTTP/1.1 200"));

    let report = server.shutdown();
    assert!(report.is_clean() || report.in_flight <= 1);
}

#[test]
fn failed_handshakes_are_counted() {
    let certs = TestCerts::generate("handshake-count");
    let server = tls_server(&certs);
    let addr = server.local_addr();

    let mut plain = std::net::TcpStream::connect(addr).expect("connect plain");
    plain
        .write_all(b"this is not a TLS ClientHello\r\n")
        .expect("write garbage");
    let _ = plain.shutdown(std::net::Shutdown::Both);

    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let errors = server.stats().tls_handshake_errors;
        if errors >= 1 {
            break;
        }
        if Instant::now() > deadline {
            panic!("expected tls_handshake_errors >= 1, server never counted the failure");
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let report = server.shutdown();
    assert!(report.is_clean() || report.in_flight <= 1);
}

// ---------------------------------------------------------------------------
// Fail-closed startup
// ---------------------------------------------------------------------------

#[test]
fn with_tls_refuses_to_start_when_cert_is_missing() {
    let result = Server::builder(test_config())
        .router(ok_router())
        .with_tls(TlsServerConfig::new(
            "/nonexistent/cert.pem",
            "/nonexistent/key.pem",
        ))
        .build();
    assert!(
        result.is_err(),
        "a missing certificate must abort the server build (fail-closed)"
    );
}

#[test]
fn with_tls_refuses_to_start_when_the_key_does_not_match_the_cert() {
    let first = TestCerts::generate("mismatch-a");
    let second = TestCerts::generate("mismatch-b");
    let result = Server::builder(test_config())
        .router(ok_router())
        .with_tls(TlsServerConfig::new(first.cert(), second.key()))
        .build();
    assert!(
        result.is_err(),
        "a mismatched cert/key pair must abort the server build (fail-closed)"
    );
}

#[test]
fn with_tls_refuses_to_start_when_the_client_ca_is_missing() {
    let certs = TestCerts::generate("mtls-missing-ca");
    let result = Server::builder(test_config())
        .router(ok_router())
        .with_tls(
            TlsServerConfig::new(certs.cert(), certs.key())
                .with_client_auth("/nonexistent/client-ca.pem"),
        )
        .build();
    assert!(
        result.is_err(),
        "an unreadable client CA must abort the server build (fail-closed)"
    );
}

// ---------------------------------------------------------------------------
// Configuration surface sanity (no network)
// ---------------------------------------------------------------------------

#[test]
fn min_version_floor_is_tls12() {
    let certs = TestCerts::generate("min-version");
    let config = TlsServerConfig::new(certs.cert(), certs.key());
    assert_eq!(config.min_version, TlsVersion::Tls12);
    let config = config.with_min_version(TlsVersion::Tls13);
    assert_eq!(config.min_version, TlsVersion::Tls13);
    // `TlsVersion` has no variant weaker than Tls12: the floor is structural.
}

#[test]
fn system_trust_client_config_builds_without_egress() {
    // Client-side system trust store loading must succeed without any network
    // access (TLS §4.3 "system-trust path exercised, no network egress").
    TlsConnector::new(ClientConfig::verifying("localhost"))
        .expect("system trust store must load");
}
