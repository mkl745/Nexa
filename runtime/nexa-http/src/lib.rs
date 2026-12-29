//! # Nexa backend framework (`nxr-server`)
//!
//! A small, coherent HTTP/1.1 backend stack: server, router, middleware, typed
//! JSON, validation, structured logging, configuration and graceful shutdown.
//!
//! ## Model
//!
//! ```text
//! accept thread ──► bounded connection queue ──► N worker threads
//!                                                   │
//!                                    middleware chain (FIFO)
//!                                                   │
//!                                            router ──► handler
//! ```
//!
//! * **Blocking I/O on pooled threads.** There is no `epoll` reactor (see
//!   `nexa-net`), so one worker thread serves one connection at a time. The
//!   thread count is the concurrency limit; the queue bounds pending
//!   connections and refuses more with a closed socket (backpressure).
//! * **Buffered bodies.** Request and response bodies are fully buffered, with
//!   a hard cap (`max_body_bytes`). Streaming uploads/downloads are not
//!   implemented.
//! * **Synchronous handlers by default.** `route_async` handlers are driven to
//!   completion with `AsyncRuntime::block_on` on the worker thread; they cannot
//!   outlive the request.
//!
//! ## Security posture
//!
//! Implemented: request-line/header/body caps, header count cap, obsolete-fold
//! rejection, TE+CL smuggling rejection, control-character rejection in header
//! values, response header injection guard, socket deadlines, connection caps,
//! non-leaking internal errors (`problem+json` without detail), secret redaction.
//!
//! Not implemented (explicit): authentication, authorization, rate limiting,
//! CSRF protection, CORS, HTTP/2, RPC. WebSocket (RFC 6455 minimal server) is
//! available behind the opt-in `ws` feature; it is plain-transport only (no
//! WebSocket-over-TLS claim is made) and interoperability beyond the design
//! §5.6 vectors is not tested. TLS termination is available behind the opt-in
//! `tls` feature (`nexa-tls`).
//! Do not expose this server to untrusted networks without a reviewed proxy and
//! an authentication layer. See `docs/backend/SECURITY.md`.

#![forbid(unsafe_code)]
// `HttpError` is ~128 bytes. Boxing it would allocate on every error path to
// save a little stack space; error paths are not hot, so the inline error stays.
#![allow(clippy::result_large_err)]

pub mod client;
pub mod config;
pub mod json;
pub mod log;
pub mod router;
pub mod server;
pub mod types;
#[cfg(feature = "ws")]
pub mod ws;

pub use client::HttpClient;
pub use config::{ConfigError, Secret, ServerConfig, env_opt, env_or, env_parse, env_required};
pub use json::{FromJson, JsonError, ToJson, Value};
pub use log::{
    AccessLog, CapturingLogger, JsonLogger, Level, Logger, RequestIdLayer, TimeoutLayer,
};
#[cfg(feature = "tls")]
pub use nexa_tls::TlsVersion;
pub use router::{CallContext, Handler, Middleware, MiddlewareStack, Next, Router, Validator};
#[cfg(feature = "tls")]
pub use server::TlsServerConfig;
pub use server::{DrainReport, RunningServer, Server, ServerBuilder, ServerStats, TransportKind};
pub use types::{Body, FieldError, Headers, HttpError, Method, Request, Response, Status};
#[cfg(feature = "ws")]
pub use ws::{WsConfig, WsError, WsHandler, WsMessage, WsSession};

/// Crate version, reported in startup logs.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
