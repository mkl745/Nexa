//! Functional tests for the Linux epoll reactor (13B-impl-1).
//!
//! Readiness semantics only; socket-level partial reads/writes and
//! `EAGAIN` behavior belong to the HTTP transport matrix in 13B-impl-2
//! (per the design's exit-gate split).
#![cfg(target_os = "linux")]

use std::io::{Read, Write};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use nexa_reactor::{InterestSet, Reactor, ReactorError};

fn stream_pair() -> (UnixStream, UnixStream) {
    UnixStream::pair().expect("socketpair")
}

#[test]
fn register_reports_readable_when_data_arrives() {
    let (a, mut b) = stream_pair();
    let mut reactor = Reactor::new().expect("reactor");
    let id = reactor
        .register(a.as_raw_fd(), InterestSet::read())
        .expect("register");

    // No data yet: wait times out with no events.
    let events = reactor.wait(Some(Duration::from_millis(50))).expect("wait");
    assert!(events.is_empty(), "no data => no readiness expected");

    b.write_all(b"hello reactor").unwrap();
    let events = reactor.wait(Some(Duration::from_secs(2))).expect("wait");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, id);
    assert!(events[0].1.readable);
    assert!(!events[0].1.hangup);

    // Level-triggered: still readable until the fd is drained.
    let events = reactor.wait(Some(Duration::from_millis(50))).expect("wait");
    assert_eq!(events.len(), 1, "level-triggered: still readable");

    let mut buf = [0u8; 64];
    let (mut a2, _b2) = (a, b);
    let mut r = &a2;
    let _ = r.read(&mut buf).unwrap();
    let events = reactor.wait(Some(Duration::from_millis(50))).expect("wait");
    assert!(events.is_empty(), "drained fd should not report readable");
    let _ = (&mut a2, _b2);
}

#[test]
fn register_reports_writable() {
    let (a, _b) = stream_pair();
    let mut reactor = Reactor::new().expect("reactor");
    let id = reactor
        .register(a.as_raw_fd(), InterestSet::write())
        .expect("register");
    let events = reactor.wait(Some(Duration::from_secs(2))).expect("wait");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, id);
    assert!(events[0].1.writable);
}

#[test]
fn modify_changes_reported_direction() {
    let (a, _b) = stream_pair();
    let mut reactor = Reactor::new().expect("reactor");
    let id = reactor
        .register(a.as_raw_fd(), InterestSet::read())
        .expect("register");
    let events = reactor.wait(Some(Duration::from_millis(50))).expect("wait");
    assert!(events.is_empty());
    reactor.modify(id, InterestSet::write()).expect("modify");
    let events = reactor.wait(Some(Duration::from_secs(2))).expect("wait");
    assert_eq!(events.len(), 1);
    assert!(events[0].1.writable);
}

#[test]
fn empty_interest_is_rejected() {
    let (a, _b) = stream_pair();
    let mut reactor = Reactor::new().expect("reactor");
    let err = reactor
        .register(a.as_raw_fd(), InterestSet::default())
        .unwrap_err();
    assert!(matches!(err, ReactorError::EmptyInterest));
}

#[test]
fn deregister_frees_slot_and_invalidates_token() {
    let (a, mut b) = stream_pair();
    let mut reactor = Reactor::new().expect("reactor");
    let id = reactor
        .register(a.as_raw_fd(), InterestSet::read())
        .expect("register");
    reactor.deregister(id).expect("deregister");
    let err = reactor.modify(id, InterestSet::read()).unwrap_err();
    assert!(matches!(err, ReactorError::StaleInterest));
    let err = reactor.deregister(id).unwrap_err();
    assert!(matches!(err, ReactorError::StaleInterest));
    // Re-register reuses the slot with a bumped generation.
    let id2 = reactor
        .register(a.as_raw_fd(), InterestSet::read())
        .expect("re-register");
    assert_ne!(id, id2);
    b.write_all(b"x").unwrap();
    let events = reactor.wait(Some(Duration::from_secs(2))).expect("wait");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, id2, "new token must attribute readiness");
}

#[test]
fn hangup_is_reported_when_peer_closes() {
    let (a, b) = stream_pair();
    let mut reactor = Reactor::new().expect("reactor");
    let _id = reactor
        .register(a.as_raw_fd(), InterestSet::read())
        .expect("register");
    drop(b); // peer closes its side
    let events = reactor.wait(Some(Duration::from_secs(2))).expect("wait");
    assert_eq!(events.len(), 1);
    assert!(
        events[0].1.hangup || events[0].1.readable,
        "hangup must surface as readiness: {:?}",
        events[0].1
    );
}

#[test]
fn posted_wake_unblocks_wait_and_sentinel_never_surfaces() {
    let mut reactor = Reactor::new().expect("reactor");
    reactor.wake().expect("wake");
    let start = Instant::now();
    let events = reactor.wait(Some(Duration::from_secs(5))).expect("wait");
    assert!(
        events.is_empty(),
        "wake sentinel must not surface as an interest event"
    );
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "posted wake must unblock wait promptly"
    );
}

#[test]
fn wake_handle_from_another_thread_aborts_indefinite_wait() {
    let mut reactor = Reactor::new().expect("reactor");
    let handle = reactor.wake_handle().expect("wake handle");
    let waiter = std::thread::spawn(move || {
        // Indefinite wait; returns when the wake handle posts the counter.
        reactor.wait(None).expect("wait")
    });
    std::thread::sleep(Duration::from_millis(100));
    handle.wake().expect("wake");
    let events = waiter.join().expect("waiter thread");
    assert!(events.is_empty());
}

#[test]
fn wait_timeout_expires_with_no_events() {
    let mut reactor = Reactor::new().expect("reactor");
    let start = Instant::now();
    let events = reactor.wait(Some(Duration::from_millis(80))).expect("wait");
    assert!(events.is_empty());
    assert!(start.elapsed() >= Duration::from_millis(70));
}

#[test]
fn reactor_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<Reactor>();
    // Not Sync is enforced by the type system (PhantomData<Cell<()>>); a
    // compile-fail assertion would need a trybuild-style harness, out of
    // scope for 13B-impl-1.
}
