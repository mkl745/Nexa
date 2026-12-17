//! TCP/UDP behaviour: lifecycle, timeouts, limits, accounting and error mapping.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener as StdTcpListener};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nexa_net::{NetConfig, NetErrorKind, NetStack, Transport, UdpSocket};
use nexa_runtime_core::{ResourceClass, ResourceLimits, ResourceRegistry};

fn stack() -> NetStack {
    NetStack::new(NetConfig::default().with_timeouts(
        Duration::from_millis(500),
        Duration::from_millis(500),
        Duration::from_millis(500),
    ))
}

/// Port 0 gives an ephemeral port; the returned address is the bound one.
fn listener_addr(listener: &StdTcpListener) -> SocketAddr {
    listener.local_addr().expect("local addr")
}

#[test]
fn tcp_roundtrip_and_accounting() {
    let stack = stack();
    let listener = stack.bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr();

    let server = std::thread::spawn(move || {
        let mut conn = listener.accept().expect("accept");
        let mut buf = [0u8; 5];
        conn.read_exact(&mut buf).expect("read");
        conn.write_all(b"world").expect("write");
        conn.flush().expect("flush");
        buf
    });

    let mut client = stack.connect(addr).expect("connect");
    client.write_all(b"hello").expect("write");
    client.flush().expect("flush");
    let mut reply = [0u8; 5];
    client.read_exact(&mut reply).expect("read");
    assert_eq!(&reply, b"world");
    assert_eq!(server.join().unwrap(), *b"hello");
    assert_eq!(client.peer_addr(), addr);
    assert_eq!(client.bytes_written(), 5);
    assert_eq!(client.bytes_read(), 5);

    // Both ends share one NetStack here, so every byte is seen twice
    // (once per direction per socket).
    let stats = stack.stats();
    assert_eq!(stats.opened, 2, "{stats:?}");
    assert_eq!(stats.bytes_read, 10);
    assert_eq!(stats.bytes_written, 10);

    drop(client);
    let deadline = Instant::now() + Duration::from_secs(2);
    while stack.stats().live > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        stack.stats().live,
        0,
        "connections must be released on drop"
    );
}

#[test]
fn connection_refused_is_classified() {
    let stack = stack();
    // Bind then drop to obtain a port that is (almost certainly) free.
    let probe = StdTcpListener::bind("127.0.0.1:0").expect("probe");
    let addr = listener_addr(&probe);
    drop(probe);

    let err = stack
        .connect_one(addr, Duration::from_millis(200))
        .unwrap_err();
    assert_eq!(err.kind(), NetErrorKind::ConnectionRefused, "{err}");
}

#[test]
fn read_timeout_is_enforced() {
    let stack = NetStack::new(NetConfig::default().with_timeouts(
        Duration::from_millis(500),
        Duration::from_millis(80),
        Duration::from_millis(500),
    ));
    let listener = stack.bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr();
    let server = std::thread::spawn(move || {
        let mut conn = listener.accept().expect("accept");
        // Say nothing at all.
        std::thread::sleep(Duration::from_millis(300));
        let _ = conn.write_all(b"late");
    });

    let mut client = stack.connect(addr).expect("connect");
    let start = Instant::now();
    let mut buf = [0u8; 4];
    let err = client.read(&mut buf).unwrap_err();
    let elapsed = start.elapsed();
    assert!(
        matches!(
            err.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ),
        "unexpected error: {err:?}"
    );
    assert!(
        elapsed >= Duration::from_millis(70),
        "timed out too early: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_millis(400),
        "timeout not applied: {elapsed:?}"
    );
    let _ = server.join();
}

#[test]
fn connection_limit_is_enforced() {
    let stack = NetStack::new(NetConfig::default().with_max_connections(2));
    let listener = stack.bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr();
    let _first = stack.connect(addr).expect("first");
    let _second = stack.connect(addr).expect("second");
    let err = stack.connect(addr).unwrap_err();
    assert_eq!(err.kind(), NetErrorKind::ResourceLimit, "{err}");
    assert_eq!(stack.stats().rejected, 1);
}

#[test]
fn ledger_counts_sockets_and_returns_to_zero() {
    let ledger = ResourceRegistry::new(ResourceLimits::default().with_max_live(8)).into_shared();
    let stack = NetStack::with_ledger(NetConfig::default(), Arc::clone(&ledger));
    let listener = stack.bind("127.0.0.1:0").expect("bind");
    assert!(listener.tracked());
    let addr = listener.local_addr();
    {
        let _client = stack.connect(addr).expect("connect");
        assert!(ledger.snapshot().class(ResourceClass::Socket).live >= 2);
    }
    assert_eq!(
        ledger.snapshot().class(ResourceClass::Socket).live,
        1,
        "listener still bound"
    );
    drop(listener);
    assert_eq!(ledger.snapshot().class(ResourceClass::Socket).live, 0);
    assert!(ledger.is_clean());
}

#[test]
fn shutdown_flag_stops_accepting() {
    let stack = stack();
    let listener = stack.bind("127.0.0.1:0").expect("bind");
    stack.begin_shutdown();
    let err = listener.accept().unwrap_err();
    assert_eq!(err.kind(), NetErrorKind::ShuttingDown);
}

#[test]
fn try_accept_polls_without_blocking_forever() {
    let stack = stack();
    let listener = stack.bind("127.0.0.1:0").expect("bind");
    let start = Instant::now();
    let none = listener
        .try_accept(Duration::from_millis(10))
        .expect("poll");
    assert!(none.is_none());
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn udp_roundtrip_and_timeout() {
    let server = UdpSocket::bind("127.0.0.1:0", Duration::from_millis(500)).expect("bind udp");
    let server_addr = server.local_addr().expect("addr");
    let client = UdpSocket::bind("127.0.0.1:0", Duration::from_millis(500)).expect("bind client");

    client.send_to(b"ping", server_addr).expect("send");
    let mut buf = [0u8; 16];
    let (len, from) = server.recv_from(&mut buf).expect("recv");
    assert_eq!(&buf[..len], b"ping");
    server.send_to(b"pong", from).expect("send back");
    let (len, _) = client.recv_from(&mut buf).expect("recv reply");
    assert_eq!(&buf[..len], b"pong");

    // Nothing else is pending: the deadline fires.
    client
        .set_read_timeout(Some(Duration::from_millis(50)))
        .expect("timeout");
    let err = client.recv_from(&mut buf).unwrap_err();
    assert!(UdpSocket::is_timeout(&err), "{err}");
}

#[test]
fn transport_trait_exposes_peer_and_kind() {
    let stack = stack();
    let listener = stack.bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr();
    let server = std::thread::spawn(move || {
        let conn = listener.accept().expect("accept");
        drop(conn);
    });
    let client = stack.connect(addr).expect("connect");
    let transport: &dyn Transport = &client;
    assert_eq!(transport.kind(), "tcp");
    assert_eq!(transport.peer_addr(), addr);
    transport.set_timeouts(Some(Duration::from_millis(100)), None);
    server.join().unwrap();
}

#[test]
fn many_sequential_connections_do_not_leak() {
    let stack = stack();
    let listener = stack.bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr();
    let server = std::thread::spawn(move || {
        for _ in 0..20 {
            let mut conn = match listener.accept() {
                Ok(conn) => conn,
                Err(_) => break,
            };
            let mut buf = [0u8; 4];
            let _ = conn.read(&mut buf);
            let _ = conn.write_all(b"okay");
        }
    });
    for _ in 0..20 {
        let mut client = stack.connect(addr).expect("connect");
        client.write_all(b"ping").expect("write");
        let mut reply = [0u8; 4];
        client.read_exact(&mut reply).expect("read");
        assert_eq!(&reply, b"okay");
    }
    server.join().unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while stack.stats().live > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let stats = stack.stats();
    assert_eq!(stats.live, 0, "{stats:?}");
    assert_eq!(stats.opened, stats.closed, "{stats:?}");
}
