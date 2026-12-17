//! Real TLS handshake tests against the system OpenSSL 3.
//!
//! Test certificates are generated on the fly with the `openssl` CLI into a
//! temporary directory, so **no key material is committed to the repository**
//! (they are throwaway localhost certificates and are deleted with the temp
//! directory). If the CLI is missing the tests fail with an explicit message
//! rather than silently skipping.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use nexa_net::{NetConfig, NetStack, TcpStream, Transport};
use nexa_tls::{
    ClientConfig, ServerConfig, TlsAcceptor, TlsConnector, TlsError, TlsVersion, is_available,
};

/// A throwaway certificate/key pair for `localhost`.
struct TestCerts {
    dir: PathBuf,
    cert: PathBuf,
    key: PathBuf,
}

impl TestCerts {
    fn generate(tag: &str) -> TestCerts {
        let unique = format!(
            "nexa-tls-{}-{}-{}",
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

fn stack() -> NetStack {
    NetStack::new(NetConfig::default().with_timeouts(
        Duration::from_secs(2),
        Duration::from_secs(5),
        Duration::from_secs(5),
    ))
}

/// Accepts one TLS connection, echoes every byte back, returns the handshake
/// details.
fn echo_server(
    acceptor: TlsAcceptor,
    listener: nexa_net::TcpListener,
) -> std::thread::JoinHandle<(String, String, usize)> {
    std::thread::spawn(move || {
        let tcp: TcpStream = listener.accept().expect("accept tcp");
        let mut tls = acceptor.accept(tcp).expect("handshake");
        let info = tls.info().clone();
        let mut total = 0usize;
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            match tls.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    total += n;
                    if tls.write_all(&buf[..n]).is_err() {
                        break;
                    }
                    let _ = tls.flush();
                }
                Err(err) => panic!("server read failed: {err}"),
            }
        }
        (info.version, info.cipher, total)
    })
}

#[test]
fn openssl_is_linked_in_this_build() {
    assert!(
        is_available(),
        "this build has no OpenSSL 3; the TLS acceptance criteria cannot be verified here"
    );
}

#[test]
fn handshake_succeeds_and_data_flows_both_ways() {
    let certs = TestCerts::generate("basic");
    let acceptor =
        TlsAcceptor::new(ServerConfig::new(certs.cert(), certs.key())).expect("acceptor");
    let listener = stack().bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr();
    let server = echo_server(acceptor, listener);

    let tcp = stack().connect(addr).expect("connect");
    let connector = TlsConnector::new(ClientConfig::insecure("localhost")).expect("connector");
    let mut tls = connector.connect(tcp).expect("client handshake");
    assert_eq!(tls.kind(), "tls");
    assert!(!tls.info().version.is_empty());
    tls.write_all(b"secure hello").expect("write");
    tls.flush().expect("flush");
    let mut reply = [0u8; 12];
    tls.read_exact(&mut reply).expect("read");
    assert_eq!(&reply, b"secure hello");
    drop(tls);

    let (version, cipher, bytes) = server.join().expect("server thread");
    assert!(version.starts_with("TLSv1."), "negotiated {version}");
    assert!(!cipher.is_empty(), "cipher must be reported");
    assert_eq!(bytes, 12);
}

#[test]
fn client_verifies_the_server_against_an_explicit_ca() {
    let certs = TestCerts::generate("verify");
    let acceptor = TlsAcceptor::new(
        ServerConfig::new(certs.cert(), certs.key()).with_min_version(TlsVersion::Tls13),
    )
    .expect("acceptor");
    let listener = stack().bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr();
    let server = echo_server(acceptor, listener);

    let tcp = stack().connect(addr).expect("connect");
    let connector = TlsConnector::new(
        ClientConfig::verifying("localhost")
            .with_ca_file(certs.cert())
            .with_min_version(TlsVersion::Tls13),
    )
    .expect("connector");
    let mut tls = connector.connect(tcp).expect("verified handshake");
    tls.write_all(b"ping").expect("write");
    tls.flush().expect("flush");
    let mut reply = [0u8; 4];
    tls.read_exact(&mut reply).expect("read");
    assert_eq!(&reply, b"ping");
    drop(tls); // let the echo loop see EOF before joining
    let (version, _, _) = server.join().expect("server thread");
    assert_eq!(
        version, "TLSv1.3",
        "the configured minimum must be honoured"
    );
}

#[test]
fn verification_against_an_untrusted_certificate_fails() {
    let certs = TestCerts::generate("untrusted");
    let acceptor =
        TlsAcceptor::new(ServerConfig::new(certs.cert(), certs.key())).expect("acceptor");
    let listener = stack().bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr();
    let server = std::thread::spawn(move || {
        let tcp = listener.accept().expect("accept tcp");
        // The handshake is expected to fail on the client; the server may see
        // a clean abort or an error, both are acceptable.
        let _ = acceptor.accept(tcp);
    });

    let tcp = stack().connect(addr).expect("connect");
    // System trust store: a self-signed localhost certificate is not in it.
    let connector = TlsConnector::new(ClientConfig::verifying("localhost")).expect("connector");
    let result = connector.connect(tcp);
    match result {
        Err(TlsError::Handshake(message)) => {
            assert!(
                message.contains("verification") || message.contains("certificate"),
                "unexpected message: {message}"
            );
        }
        Err(other) => panic!("expected a handshake error, got {other}"),
        Ok(_) => panic!("a self-signed certificate must not verify against the system store"),
    }
    let _ = server.join();
}

#[test]
fn a_key_that_does_not_match_the_certificate_is_rejected() {
    let first = TestCerts::generate("mismatch-a");
    let second = TestCerts::generate("mismatch-b");
    let config = ServerConfig::new(first.cert(), second.key());
    match TlsAcceptor::new(config) {
        Err(TlsError::Configuration(message)) => {
            assert!(
                message.contains("certificate/key"),
                "unexpected message: {message}"
            );
        }
        Err(other) => panic!("unexpected error: {other}"),
        Ok(_) => panic!("mismatched key must be rejected"),
    }
}

#[test]
fn large_payload_survives_tls_record_splitting() {
    let certs = TestCerts::generate("large");
    let acceptor =
        TlsAcceptor::new(ServerConfig::new(certs.cert(), certs.key())).expect("acceptor");
    let listener = stack().bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr();
    let server = echo_server(acceptor, listener);

    let payload: Vec<u8> = (0..256 * 1024).map(|i| (i % 251) as u8).collect();
    let tcp = stack().connect(addr).expect("connect");
    let connector = TlsConnector::new(ClientConfig::insecure("localhost")).expect("connector");
    let mut tls = connector.connect(tcp).expect("handshake");

    let writer_payload = payload.clone();
    let writer = std::thread::spawn(move || {
        tls.write_all(&writer_payload).expect("write payload");
        tls.flush().expect("flush");
        let mut echoed = vec![0u8; writer_payload.len()];
        tls.read_exact(&mut echoed).expect("read echo");
        drop(tls);
        echoed
    });
    let echoed = writer.join().expect("writer thread");
    assert_eq!(
        echoed, payload,
        "TLS must preserve the stream byte for byte"
    );
    let (_, _, bytes) = server.join().expect("server thread");
    assert_eq!(bytes, payload.len());
}

#[test]
fn operating_on_a_stream_after_peer_close_returns_zero_bytes() {
    let certs = TestCerts::generate("eof");
    let acceptor =
        TlsAcceptor::new(ServerConfig::new(certs.cert(), certs.key())).expect("acceptor");
    let short = NetStack::new(NetConfig::default().with_timeouts(
        Duration::from_millis(500),
        Duration::from_millis(200),
        Duration::from_millis(200),
    ));
    let listener = short.bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr();
    let server = std::thread::spawn(move || {
        let tcp = listener.accept().expect("accept");
        let mut tls = acceptor.accept(tcp).expect("handshake");
        let mut buf = [0u8; 8];
        let _ = tls.read(&mut buf);
        drop(tls);
    });

    let tcp = short.connect(addr).expect("connect");
    let connector = TlsConnector::new(ClientConfig::insecure("localhost")).expect("connector");
    let mut tls = connector.connect(tcp).expect("handshake");
    // The server drops the connection after one read attempt.
    let mut buf = [0u8; 8];
    let mut closed = false;
    for _ in 0..50 {
        match tls.read(&mut buf) {
            Ok(0) => {
                closed = true;
                break;
            }
            Ok(_) => {}
            Err(_) => {
                closed = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        closed,
        "the stream must report EOF or an error after the peer closes"
    );
    let _ = server.join();
}
