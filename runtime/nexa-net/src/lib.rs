//! # Nexa networking
//!
//! Thin, honest wrappers over `std::net`: connection accounting, timeouts,
//! bounded reads, TLS-ready transports and a single error vocabulary.
//!
//! ## What this is
//!
//! `std::net` sockets are **blocking**. This crate makes them safe to use from
//! the async runtime by (a) exposing them only through APIs that the HTTP server
//! runs on the blocking pool, and (b) giving every socket explicit read/write
//! timeouts so a stalled peer cannot pin a worker thread forever.
//!
//! ## What this is not
//!
//! * **No readiness reactor.** There is no `epoll`/`kqueue` integration: the
//!   crate does not provide non-blocking sockets plus an event loop. `epoll`
//!   needs `unsafe` (`libc`), which this workspace forbids, so the runtime uses
//!   thread-offloaded blocking I/O instead. The cost is one pooled thread per
//!   in-flight connection; see `reports/PHASE_08_REPORT.md` for measurements.
//! * **No TLS implementation.** Cryptographic transport is delegated to the
//!   system OpenSSL 3 through `nexa-tls`; nothing in this crate touches
//!   cryptography.
//! * **No UDP datagram async API.** [`UdpSocket`] is a blocking wrapper with
//!   timeouts, used for DNS-style request/response and tests.
//! * **No `io_uring`, no raw sockets, no SO_REUSEPORT tuning.**

#![forbid(unsafe_code)]

pub mod error;
pub mod stream;
pub mod udp;

pub use error::{NetError, NetErrorKind, NetResult};
pub use stream::{ConnectionStats, NetConfig, NetStack, TcpListener, TcpStream, Transport};
pub use udp::UdpSocket;
