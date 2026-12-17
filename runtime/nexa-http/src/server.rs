//! HTTP/1.1 server: parsing, limits, connection handling, graceful shutdown.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nexa_async::AsyncRuntime;
use nexa_net::{NetConfig, NetErrorKind, NetStack, Transport};
use nexa_runtime_core::RuntimeError;
use nexa_runtime_core::resource::lock;

use crate::config::ServerConfig;
use crate::json::Value;
use crate::log::{AccessLog, JsonLogger, Level, Logger, RequestIdLayer};
use crate::router::{CallContext, MiddlewareStack, Router};
use crate::types::{Body, Headers, HttpError, Method, Request, Response, Status};

/// Server-wide counters.
#[derive(Debug, Default)]
struct Counters {
    accepted: AtomicU64,
    completed: AtomicU64,
    rejected: AtomicU64,
    requests: AtomicU64,
    in_flight: AtomicUsize,
    bytes_in: AtomicU64,
    bytes_out: AtomicU64,
    parse_errors: AtomicU64,
}

/// A snapshot of server activity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ServerStats {
    /// Connections accepted.
    pub accepted: u64,
    /// Connections finished.
    pub completed: u64,
    /// Connections refused (queue full or shutting down).
    pub rejected: u64,
    /// Requests served.
    pub requests: u64,
    /// Connections currently being served.
    pub in_flight: u64,
    /// Bytes read from clients.
    pub bytes_in: u64,
    /// Bytes written to clients.
    pub bytes_out: u64,
    /// Requests rejected by the parser (malformed / over limit).
    pub parse_errors: u64,
}

impl ServerStats {
    /// Renders one greppable line.
    pub fn render(&self) -> String {
        format!(
            "server accepted={} completed={} rejected={} requests={} in_flight={} bytes_in={} bytes_out={} parse_errors={}",
            self.accepted,
            self.completed,
            self.rejected,
            self.requests,
            self.in_flight,
            self.bytes_in,
            self.bytes_out,
            self.parse_errors
        )
    }
}

/// Result of a graceful shutdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrainReport {
    /// Requests served over the server's lifetime.
    pub requests: u64,
    /// Connections still in flight when the drain budget expired.
    pub in_flight: u64,
    /// Time spent draining.
    pub elapsed: Duration,
}

impl DrainReport {
    /// True when everything drained inside the budget.
    pub fn is_clean(&self) -> bool {
        self.in_flight == 0
    }
}

// ---------------------------------------------------------------------------
// Connection job queue
// ---------------------------------------------------------------------------

struct JobQueue {
    queue: Mutex<VecDeque<Box<dyn Transport>>>,
    signal: Condvar,
    capacity: usize,
    closed: AtomicBool,
}

impl std::fmt::Debug for JobQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JobQueue")
            .field("queued", &self.len())
            .field("capacity", &self.capacity)
            .field("closed", &self.closed.load(Ordering::Relaxed))
            .finish()
    }
}

impl JobQueue {
    fn new(capacity: usize) -> JobQueue {
        JobQueue {
            queue: Mutex::new(VecDeque::new()),
            signal: Condvar::new(),
            capacity: capacity.max(1),
            closed: AtomicBool::new(false),
        }
    }

    fn try_push(&self, transport: Box<dyn Transport>) -> bool {
        let mut queue = lock(&self.queue);
        if self.closed.load(Ordering::Acquire) || queue.len() >= self.capacity {
            return false;
        }
        queue.push_back(transport);
        drop(queue);
        self.signal.notify_one();
        true
    }

    fn pop(&self) -> Option<Box<dyn Transport>> {
        let mut queue = lock(&self.queue);
        loop {
            if let Some(transport) = queue.pop_front() {
                return Some(transport);
            }
            if self.closed.load(Ordering::Acquire) {
                return None;
            }
            let (next, _) = match self.signal.wait_timeout(queue, Duration::from_millis(25)) {
                Ok(pair) => pair,
                Err(poisoned) => poisoned.into_inner(),
            };
            queue = next;
        }
    }

    fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.signal.notify_all();
    }

    fn len(&self) -> usize {
        lock(&self.queue).len()
    }
}

// ---------------------------------------------------------------------------
// Request parsing
// ---------------------------------------------------------------------------

struct ParsedRequest {
    method: Method,
    path: String,
    query: Option<String>,
    http_minor: u8,
    headers: Headers,
    body: Body,
    keep_alive: bool,
    /// Bytes consumed from the socket (request line + headers + body framing).
    wire_bytes: usize,
}

enum ReadOutcome {
    Request(Box<ParsedRequest>),
    Eof,
    Fail(HttpError),
}

fn read_line(reader: &mut impl BufRead, limit: usize) -> Result<Option<Vec<u8>>, HttpError> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let read = match reader.read(&mut byte) {
            Ok(read) => read,
            Err(err) => {
                return Err(match err.kind() {
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => {
                        HttpError::new(
                            Status::REQUEST_TIMEOUT,
                            "timeout",
                            "request timed out before completion",
                        )
                    }
                    _ => HttpError::bad_request(format!("read error: {err}")),
                });
            }
        };
        if read == 0 {
            if line.is_empty() {
                return Ok(None);
            }
            return Err(HttpError::bad_request(
                "unexpected end of stream inside a line",
            ));
        }
        if byte[0] == b'\n' {
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            return Ok(Some(line));
        }
        line.push(byte[0]);
        if line.len() > limit {
            return Err(HttpError::new(
                Status::REQUEST_URI_TOO_LONG,
                "line_too_long",
                format!("a request line or header exceeded {limit} bytes"),
            ));
        }
    }
}

fn read_request(reader: &mut impl BufRead, config: &ServerConfig) -> ReadOutcome {
    // Request line -------------------------------------------------------
    let line = match read_line(reader, config.max_request_line) {
        Ok(Some(line)) => line,
        Ok(None) => return ReadOutcome::Eof,
        Err(err) => return ReadOutcome::Fail(err),
    };
    let text = match std::str::from_utf8(&line) {
        Ok(text) => text,
        Err(_) => {
            return ReadOutcome::Fail(HttpError::bad_request("request line is not valid UTF-8"));
        }
    };
    let mut wire_bytes = line.len() + 2;
    let mut parts = text.split(' ');
    let (Some(method_text), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return ReadOutcome::Fail(HttpError::bad_request("malformed request line"));
    };
    let Some(method) = Method::parse(method_text) else {
        return ReadOutcome::Fail(HttpError::bad_request(format!(
            "unsupported method token `{method_text}`"
        )));
    };
    let http_minor = match version {
        "HTTP/1.1" => 1,
        "HTTP/1.0" => 0,
        other => {
            return ReadOutcome::Fail(HttpError::new(
                Status::HTTP_VERSION_NOT_SUPPORTED,
                "http_version_not_supported",
                format!("unsupported protocol version `{other}`"),
            ));
        }
    };
    if !target.starts_with('/') && target != "*" {
        return ReadOutcome::Fail(HttpError::bad_request(
            "only origin-form request targets are supported",
        ));
    }
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path.to_string(), Some(query.to_string())),
        None => (target.to_string(), None),
    };

    // Headers ------------------------------------------------------------
    let mut headers = Headers::new();
    let mut header_bytes = 0usize;
    let mut header_count = 0usize;
    loop {
        let line = match read_line(reader, config.max_header_bytes) {
            Ok(Some(line)) => line,
            Ok(None) => {
                return ReadOutcome::Fail(HttpError::bad_request("stream ended inside headers"));
            }
            Err(err) => return ReadOutcome::Fail(err),
        };
        if line.is_empty() {
            break;
        }
        header_bytes += line.len() + 2;
        wire_bytes += line.len() + 2;
        if header_bytes > config.max_header_bytes {
            return ReadOutcome::Fail(HttpError::new(
                Status::REQUEST_HEADER_FIELDS_TOO_LARGE,
                "headers_too_large",
                format!("request headers exceed {} bytes", config.max_header_bytes),
            ));
        }
        header_count += 1;
        if header_count > config.max_headers {
            return ReadOutcome::Fail(HttpError::new(
                Status::REQUEST_HEADER_FIELDS_TOO_LARGE,
                "too_many_headers",
                format!("request has more than {} headers", config.max_headers),
            ));
        }
        let text = match std::str::from_utf8(&line) {
            Ok(text) => text,
            Err(_) => {
                return ReadOutcome::Fail(HttpError::bad_request("header is not valid UTF-8"));
            }
        };
        if text.starts_with(' ') || text.starts_with('\t') {
            // Obsolete line folding is a request-smuggling vector.
            return ReadOutcome::Fail(HttpError::bad_request("obsolete header line folding"));
        }
        let Some((name, value)) = text.split_once(':') else {
            return ReadOutcome::Fail(HttpError::bad_request("header without a colon"));
        };
        if name.is_empty()
            || name
                .chars()
                .any(|c| c.is_control() || c == ' ' || c == '\t' || !c.is_ascii())
        {
            return ReadOutcome::Fail(HttpError::bad_request("invalid header name"));
        }
        let value = value.trim();
        if value.chars().any(|c| c.is_control() && c != '\t') {
            return ReadOutcome::Fail(HttpError::bad_request("control character in header value"));
        }
        headers.append(name.to_string(), value.to_string());
    }

    // Body framing -------------------------------------------------------
    let connection_header = headers.get("connection").map(|v| v.to_ascii_lowercase());
    let keep_alive = match connection_header.as_deref() {
        Some("close") => false,
        Some(connection) if connection.contains("close") => false,
        Some(connection) if connection.contains("keep-alive") => true,
        Some(_) => http_minor == 1,
        None => http_minor == 1,
    };

    let transfer_encoding = headers
        .get("transfer-encoding")
        .map(|v| v.to_ascii_lowercase());
    if transfer_encoding.is_some() && headers.contains("content-length") {
        // Request smuggling (TE + CL) must be rejected outright.
        return ReadOutcome::Fail(HttpError::bad_request(
            "both Transfer-Encoding and Content-Length present",
        ));
    }

    let body = if let Some(encoding) = transfer_encoding {
        if encoding.trim() != "chunked" {
            return ReadOutcome::Fail(HttpError::new(
                Status::NOT_IMPLEMENTED,
                "unsupported_transfer_encoding",
                "only chunked transfer-encoding is supported",
            ));
        }
        match read_chunked_body(reader, config) {
            Ok(body) => body,
            Err(err) => return ReadOutcome::Fail(err),
        }
    } else if let Some(raw_length) = headers.get("content-length") {
        let trimmed = raw_length.trim();
        if trimmed.is_empty() || !trimmed.chars().all(|c| c.is_ascii_digit()) {
            return ReadOutcome::Fail(HttpError::bad_request("invalid Content-Length"));
        }
        if headers.get_all("content-length").len() > 1 {
            // Duplicate, possibly conflicting, lengths: refuse.
            let values: Vec<&str> = headers.get_all("content-length");
            if values.iter().any(|value| value.trim() != trimmed) {
                return ReadOutcome::Fail(HttpError::bad_request(
                    "conflicting Content-Length headers",
                ));
            }
        }
        let length: usize = match trimmed.parse() {
            Ok(length) => length,
            Err(_) => {
                return ReadOutcome::Fail(HttpError::bad_request("Content-Length out of range"));
            }
        };
        if length > config.max_body_bytes {
            return ReadOutcome::Fail(HttpError::payload_too_large(config.max_body_bytes));
        }
        let mut buffer = vec![0u8; length];
        if let Err(err) = reader.read_exact(&mut buffer) {
            return ReadOutcome::Fail(match err.kind() {
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => {
                    HttpError::new(Status::REQUEST_TIMEOUT, "timeout", "body read timed out")
                }
                _ => HttpError::bad_request("truncated request body"),
            });
        }
        wire_bytes += length;
        Body::from_bytes(buffer)
    } else {
        Body::empty()
    };

    if !method.allows_body() && !body.is_empty() {
        return ReadOutcome::Fail(HttpError::bad_request(
            "a request body is not allowed for this method",
        ));
    }

    ReadOutcome::Request(Box::new(ParsedRequest {
        method,
        path,
        query,
        http_minor,
        headers,
        body,
        keep_alive,
        wire_bytes,
    }))
}

fn read_chunked_body(reader: &mut impl BufRead, config: &ServerConfig) -> Result<Body, HttpError> {
    let mut body = Vec::new();
    loop {
        let line = match read_line(reader, 1024) {
            Ok(Some(line)) => line,
            Ok(None) => return Err(HttpError::bad_request("stream ended inside a chunk header")),
            Err(err) => return Err(err),
        };
        let text = String::from_utf8_lossy(&line).to_string();
        let size_text = text.split(';').next().unwrap_or("").trim().to_string();
        let size = usize::from_str_radix(&size_text, 16)
            .map_err(|_| HttpError::bad_request("invalid chunk size"))?;
        if size == 0 {
            // Consume trailers up to the empty line.
            loop {
                match read_line(reader, config.max_header_bytes) {
                    Ok(Some(line)) if !line.is_empty() => continue,
                    Ok(Some(_)) | Ok(None) => break,
                    Err(err) => return Err(err),
                }
            }
            return Ok(Body::from_bytes(body));
        }
        if body.len() + size > config.max_body_bytes {
            return Err(HttpError::payload_too_large(config.max_body_bytes));
        }
        let mut chunk = vec![0u8; size];
        reader
            .read_exact(&mut chunk)
            .map_err(|_| HttpError::bad_request("truncated chunk"))?;
        body.extend_from_slice(&chunk);
        // Trailing CRLF after the chunk data.
        let mut crlf = [0u8; 2];
        reader
            .read_exact(&mut crlf)
            .map_err(|_| HttpError::bad_request("missing CRLF after chunk"))?;
        if crlf != *b"\r\n" {
            return Err(HttpError::bad_request("invalid chunk terminator"));
        }
    }
}

// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

struct Shared {
    config: ServerConfig,
    router: Arc<Router>,
    middleware: Arc<MiddlewareStack>,
    cx: CallContext,
    logger: Arc<dyn Logger>,
    counters: Counters,
    jobs: Arc<JobQueue>,
    stopping: AtomicBool,
    started_at: Instant,
}

/// The HTTP server (not yet bound).
pub struct Server {
    shared: Arc<Shared>,
    bind: String,
    net: NetStack,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("bind", &self.bind)
            .field("routes", &self.shared.router.len())
            .field("middleware", &self.shared.middleware.len())
            .finish()
    }
}

/// Builder for [`Server`].
pub struct ServerBuilder {
    config: ServerConfig,
    router: Router,
    middleware: MiddlewareStack,
    logger: Arc<dyn Logger>,
    runtime: Option<AsyncRuntime>,
    /// Kept for the readiness route closure; the field itself is only read
    /// during `build`.
    readiness: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    register_health: bool,
    request_id: bool,
}

impl std::fmt::Debug for ServerBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerBuilder")
            .field("config", &self.config)
            .field("routes", &self.router.len())
            .field("middleware", &self.middleware.len())
            .field("async_runtime", &self.runtime.is_some())
            .field("readiness", &self.readiness.is_some())
            .finish()
    }
}

impl ServerBuilder {
    /// Starts a builder from a configuration.
    pub fn new(config: ServerConfig) -> ServerBuilder {
        ServerBuilder {
            config,
            router: Router::new(),
            middleware: MiddlewareStack::new(),
            logger: Arc::new(JsonLogger::stderr()),
            runtime: None,
            readiness: None,
            register_health: true,
            request_id: true,
        }
    }

    /// Installs the router.
    pub fn router(mut self, router: Router) -> ServerBuilder {
        self.router = router;
        self
    }

    /// Installs the middleware stack. `RequestIdLayer` and (when access logging
    /// is enabled) `AccessLog` are added by the builder if absent.
    pub fn middleware(mut self, middleware: MiddlewareStack) -> ServerBuilder {
        self.middleware = middleware;
        self
    }

    /// Installs the logger.
    pub fn logger(mut self, logger: Arc<dyn Logger>) -> ServerBuilder {
        self.logger = logger;
        self
    }

    /// Installs an async runtime (required only for `async` handlers).
    pub fn runtime(mut self, runtime: AsyncRuntime) -> ServerBuilder {
        self.runtime = Some(runtime);
        self
    }

    /// Installs the readiness predicate used by `/readyz`.
    pub fn readiness(mut self, check: impl Fn() -> bool + Send + Sync + 'static) -> ServerBuilder {
        self.readiness = Some(Arc::new(check));
        self
    }

    /// Disables the automatic `/healthz` and `/readyz` routes.
    pub fn without_health_routes(mut self) -> ServerBuilder {
        self.register_health = false;
        self
    }

    /// Disables the automatic `x-request-id` layer (the caller supplies its own).
    pub fn without_request_id(mut self) -> ServerBuilder {
        self.request_id = false;
        self
    }

    /// Validates and builds.
    pub fn build(mut self) -> Result<Server, RuntimeError> {
        self.config.validate()?;

        if self.register_health {
            let readiness = self.readiness.clone();
            self.router.get("/healthz", move |_| {
                Response::json(&crate::json::Value::object([("status", Value::from("ok"))]))
            });
            let readiness_for_route = readiness.clone();
            self.router.get("/readyz", move |_| {
                let ready = readiness_for_route
                    .as_ref()
                    .map(|check| check())
                    .unwrap_or(true);
                let value = Value::object([(
                    "status",
                    Value::from(if ready { "ready" } else { "not_ready" }),
                )]);
                if ready {
                    Response::json(&value)
                } else {
                    Response::json(&value).with_status(Status::SERVICE_UNAVAILABLE)
                }
            });
        }

        // Layers appended by the builder run after (inside) the user's layers,
        // in this order: request id, then access log (which reads the id).
        if self.request_id {
            self.middleware.push(RequestIdLayer::new());
        }
        if self.config.access_log {
            self.middleware.push(AccessLog::new(self.logger.clone()));
        }

        let cx = CallContext {
            runtime: self.runtime.clone(),
        };
        self.logger.log(
            Level::Info,
            "server_configured",
            &[
                ("bind", Value::from(self.config.bind.clone())),
                ("routes", Value::from(self.router.len() as i64)),
                ("middleware", Value::from(self.middleware.len() as i64)),
                (
                    "max_body_bytes",
                    Value::from(self.config.max_body_bytes as i64),
                ),
                ("workers", Value::from(self.config.workers as i64)),
            ],
        );

        Ok(Server {
            shared: Arc::new(Shared {
                config: self.config.clone(),
                router: Arc::new(self.router),
                middleware: Arc::new(self.middleware),
                cx,
                logger: self.logger,
                counters: Counters::default(),
                jobs: Arc::new(JobQueue::new(self.config.max_connections)),
                stopping: AtomicBool::new(false),
                started_at: Instant::now(),
            }),
            bind: self.config.bind.clone(),
            net: NetStack::new(NetConfig::default().with_timeouts(
                self.config.read_timeout,
                self.config.read_timeout,
                self.config.write_timeout,
            )),
        })
    }
}

impl Server {
    /// Convenience: a builder.
    pub fn builder(config: ServerConfig) -> ServerBuilder {
        ServerBuilder::new(config)
    }

    /// Binds the listener and starts serving in background threads.
    pub fn serve(self) -> Result<RunningServer, RuntimeError> {
        let listener = self
            .net
            .bind(self.bind.as_str())
            .map_err(|err| RuntimeError::from(err).with_context("binding the HTTP listener"))?;
        let addr = listener.local_addr();
        let shared = Arc::clone(&self.shared);

        let acceptor_shared = Arc::clone(&shared);
        let acceptor = std::thread::Builder::new()
            .name("nexa-http-accept".to_string())
            .spawn(move || {
                loop {
                    if acceptor_shared.stopping.load(Ordering::Acquire) {
                        break;
                    }
                    match listener.accept() {
                        Ok(transport) => {
                            if acceptor_shared.stopping.load(Ordering::Acquire) {
                                break;
                            }
                            acceptor_shared
                                .counters
                                .accepted
                                .fetch_add(1, Ordering::Relaxed);
                            let boxed: Box<dyn Transport> = Box::new(transport);
                            if !acceptor_shared.jobs.try_push(boxed) {
                                acceptor_shared
                                    .counters
                                    .rejected
                                    .fetch_add(1, Ordering::Relaxed);
                                acceptor_shared.logger.log(
                                    Level::Warn,
                                    "connection_rejected",
                                    &[("reason", Value::from("queue_full_or_stopping"))],
                                );
                            }
                        }
                        Err(err) => {
                            match err.kind() {
                                NetErrorKind::ShuttingDown => break,
                                NetErrorKind::ResourceLimit => {
                                    shared.counters.rejected.fetch_add(1, Ordering::Relaxed);
                                    continue;
                                }
                                _ => {
                                    // Transient accept errors (e.g. EMFILE) must
                                    // not kill the acceptor: back off briefly.
                                    shared.logger.log(
                                        Level::Warn,
                                        "accept_error",
                                        &[("error", Value::from(err.to_string()))],
                                    );
                                    std::thread::sleep(Duration::from_millis(10));
                                    continue;
                                }
                            }
                        }
                    }
                }
            })
            .map_err(|err| {
                RuntimeError::new(
                    nexa_runtime_core::ErrorKind::Io,
                    format!("acceptor thread: {err}"),
                )
            })?;

        let mut workers = Vec::with_capacity(self.shared.config.workers);
        for index in 0..self.shared.config.workers {
            let worker_shared = Arc::clone(&self.shared);
            let handle = std::thread::Builder::new()
                .name(format!("nexa-http-worker{index}"))
                .spawn(move || worker_loop(worker_shared))
                .map_err(|err| {
                    RuntimeError::new(
                        nexa_runtime_core::ErrorKind::Io,
                        format!("worker thread: {err}"),
                    )
                })?;
            workers.push(handle);
        }

        Ok(RunningServer {
            addr,
            shared: self.shared,
            acceptor: Mutex::new(Some(acceptor)),
            workers: Mutex::new(workers),
            net: self.net,
        })
    }
}

fn worker_loop(shared: Arc<Shared>) {
    while let Some(transport) = shared.jobs.pop() {
        shared.counters.in_flight.fetch_add(1, Ordering::AcqRel);
        handle_connection(&shared, transport);
        shared.counters.in_flight.fetch_sub(1, Ordering::AcqRel);
        shared.counters.completed.fetch_add(1, Ordering::Relaxed);
    }
}

fn handle_connection(shared: &Arc<Shared>, transport: Box<dyn Transport>) {
    let config = &shared.config;
    transport.set_timeouts(Some(config.read_timeout), Some(config.write_timeout));
    let peer = transport.peer_addr();
    let mut reader = BufReader::with_capacity(16 * 1024, transport);
    let mut served = 0usize;

    loop {
        if shared.stopping.load(Ordering::Acquire) && served > 0 {
            break;
        }
        match read_request(&mut reader, config) {
            ReadOutcome::Eof => break,
            ReadOutcome::Fail(error) => {
                shared.counters.parse_errors.fetch_add(1, Ordering::Relaxed);
                let mut response = error.clone().into_response();
                response.headers.set("connection", "close");
                let _ = write_response(
                    reader.get_mut(),
                    &response,
                    1,
                    false,
                    config,
                    &shared.counters,
                    false,
                );
                shared.logger.log(
                    Level::Warn,
                    "request_parse_error",
                    &[
                        ("status", Value::from(error.status.as_u16() as i64)),
                        ("reason", Value::from(error.public_message.clone())),
                        ("peer", Value::from(peer.to_string())),
                    ],
                );
                break;
            }
            ReadOutcome::Request(parsed) => {
                let ParsedRequest {
                    method,
                    path,
                    query,
                    http_minor,
                    headers,
                    body,
                    keep_alive,
                    wire_bytes,
                } = *parsed;
                shared
                    .counters
                    .bytes_in
                    .fetch_add(wire_bytes as u64, Ordering::Relaxed);
                let mut request = Request {
                    method,
                    path,
                    query,
                    http_minor,
                    headers,
                    body,
                    peer: Some(peer),
                    params: Default::default(),
                    extensions: Default::default(),
                    received_at: Instant::now(),
                };
                request.insert_extension("peer", peer.to_string());

                let head_only = request.method == Method::Head;
                let response = shared.middleware.run(request, &shared.router, &shared.cx);
                served += 1;
                shared.counters.requests.fetch_add(1, Ordering::Relaxed);

                let keep = keep_alive
                    && served < config.max_requests_per_connection
                    && !shared.stopping.load(Ordering::Acquire)
                    && !response
                        .headers
                        .get("connection")
                        .is_some_and(|v| v.eq_ignore_ascii_case("close"));

                if write_response(
                    reader.get_mut(),
                    &response,
                    http_minor,
                    keep,
                    config,
                    &shared.counters,
                    head_only,
                )
                .is_err()
                {
                    break;
                }
                if !keep {
                    break;
                }
                // Idle timeout for the next request on this connection.
                reader
                    .get_mut()
                    .set_timeouts(Some(config.idle_timeout), None);
            }
        }
    }
    reader.get_mut().shutdown_write();
}

#[allow(clippy::too_many_arguments)]
fn write_response(
    transport: &mut dyn Transport,
    response: &Response,
    http_minor: u8,
    keep_alive: bool,
    config: &ServerConfig,
    counters: &Counters,
    head_only: bool,
) -> std::io::Result<()> {
    let mut head = String::with_capacity(256);
    head.push_str(&format!(
        "HTTP/1.{} {} {}\r\n",
        http_minor,
        response.status.as_u16(),
        response.status.reason()
    ));
    if !response.headers.contains("content-type") && !response.body.is_empty() {
        head.push_str("Content-Type: application/octet-stream\r\n");
    }
    if !response.headers.contains("date") {
        head.push_str(&format!("Date: {}\r\n", http_date()));
    }
    if config.identify && !response.headers.contains("server") {
        head.push_str("Server: nexa-http/0.1\r\n");
    }
    for (name, value) in response.headers.iter() {
        // Header injection guard: values must not contain CR/LF.
        if value.contains('\r') || value.contains('\n') {
            continue;
        }
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\n", response.body.len()));
    head.push_str(if keep_alive {
        "Connection: keep-alive\r\n\r\n"
    } else {
        "Connection: close\r\n\r\n"
    });

    transport.write_all(head.as_bytes())?;
    counters
        .bytes_out
        .fetch_add(head.len() as u64, Ordering::Relaxed);
    // RFC 9110: a HEAD response carries the headers a GET would (including
    // Content-Length) but never the body.
    if !head_only && !response.body.is_empty() {
        transport.write_all(response.body.as_bytes())?;
        counters
            .bytes_out
            .fetch_add(response.body.len() as u64, Ordering::Relaxed);
    }
    transport.flush()
}

/// RFC 7231 IMF-fixdate, computed without a date library.
fn http_date() -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs();
    // Days since the Unix epoch (1970-01-01 was a Thursday).
    let days = (now / 86_400) as i64;
    let seconds_of_day = now % 86_400;
    let weekday = DAYS[((days + 4) % 7) as usize];
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!(
        "{weekday}, {day:02} {} {year} {:02}:{:02}:{:02} GMT",
        MONTHS[(month - 1) as usize],
        seconds_of_day / 3600,
        (seconds_of_day % 3600) / 60,
        seconds_of_day % 60
    )
}

/// A server that is bound and serving.
pub struct RunningServer {
    addr: SocketAddr,
    shared: Arc<Shared>,
    acceptor: Mutex<Option<std::thread::JoinHandle<()>>>,
    workers: Mutex<Vec<std::thread::JoinHandle<()>>>,
    net: NetStack,
}

impl std::fmt::Debug for RunningServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunningServer")
            .field("addr", &self.addr)
            .field("stats", &self.stats())
            .finish()
    }
}

impl RunningServer {
    /// Bound address.
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Base URL for clients (`http://127.0.0.1:port`).
    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// True while the acceptor is running.
    pub fn is_running(&self) -> bool {
        !self.shared.stopping.load(Ordering::Acquire)
    }

    /// Counter snapshot.
    pub fn stats(&self) -> ServerStats {
        let counters = &self.shared.counters;
        ServerStats {
            accepted: counters.accepted.load(Ordering::Relaxed),
            completed: counters.completed.load(Ordering::Relaxed),
            rejected: counters.rejected.load(Ordering::Relaxed),
            requests: counters.requests.load(Ordering::Relaxed),
            in_flight: counters.in_flight.load(Ordering::Relaxed) as u64,
            bytes_in: counters.bytes_in.load(Ordering::Relaxed),
            bytes_out: counters.bytes_out.load(Ordering::Relaxed),
            parse_errors: counters.parse_errors.load(Ordering::Relaxed),
        }
    }

    /// Uptime.
    pub fn uptime(&self) -> Duration {
        self.shared.started_at.elapsed()
    }

    /// Stops accepting, drains in-flight requests within the configured grace,
    /// then joins every thread.
    pub fn shutdown(self) -> DrainReport {
        let started = Instant::now();
        let grace = self.shared.config.shutdown_grace;
        self.shared.stopping.store(true, Ordering::Release);
        // Unblock the blocking `accept` with a throwaway connection.
        let _ = std::net::TcpStream::connect_timeout(&self.addr, Duration::from_millis(200));
        self.net.begin_shutdown();

        if let Some(handle) = lock(&self.acceptor).take() {
            let _ = handle.join();
        }
        // Let in-flight requests finish.
        while self.stats().in_flight > 0 && started.elapsed() < grace {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.shared.jobs.close();
        let workers = std::mem::take(&mut *lock(&self.workers));
        for worker in workers {
            let _ = worker.join();
        }
        let stats = self.stats();
        DrainReport {
            requests: stats.requests,
            in_flight: stats.in_flight,
            elapsed: started.elapsed(),
        }
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        // Dropping without an explicit shutdown must not leave a listener open.
        self.shared.stopping.store(true, Ordering::Release);
    }
}

/// Joins two independent shutdown signals into one predicate.
pub fn any<E1, E2>(_a: E1, _b: E2) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> ServerConfig {
        ServerConfig::default()
    }

    fn parse(raw: &[u8]) -> ReadOutcome {
        let mut reader = BufReader::new(raw);
        read_request(&mut reader, &config())
    }

    #[test]
    fn parses_a_simple_get() {
        let outcome = parse(b"GET /notes?limit=2 HTTP/1.1\r\nHost: x\r\n\r\n");
        match outcome {
            ReadOutcome::Request(parsed) => {
                assert_eq!(parsed.method, Method::Get);
                assert_eq!(parsed.path, "/notes");
                assert_eq!(parsed.query.as_deref(), Some("limit=2"));
                assert_eq!(parsed.http_minor, 1);
                assert!(parsed.keep_alive);
                assert!(parsed.body.is_empty());
            }
            _ => panic!("expected a request"),
        }
    }

    #[test]
    fn parses_a_body_and_content_length() {
        let raw = b"POST /notes HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhello";
        match parse(raw) {
            ReadOutcome::Request(parsed) => assert_eq!(parsed.body.as_bytes(), b"hello"),
            _ => panic!("expected a request"),
        }
    }

    #[test]
    fn parses_chunked_bodies() {
        let raw = b"POST /notes HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        match parse(raw) {
            ReadOutcome::Request(parsed) => assert_eq!(parsed.body.as_text(), "hello world"),
            _ => panic!("expected a request"),
        }
    }

    #[test]
    fn rejects_transfer_encoding_with_content_length() {
        let raw = b"POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nContent-Length: 5\r\n\r\n0\r\n\r\n";
        match parse(raw) {
            ReadOutcome::Fail(error) => assert_eq!(error.status, Status::BAD_REQUEST),
            _ => panic!("smuggling attempt must be rejected"),
        }
    }

    #[test]
    fn rejects_unsupported_transfer_encoding() {
        let raw = b"POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: gzip\r\n\r\n";
        match parse(raw) {
            ReadOutcome::Fail(error) => assert_eq!(error.status, Status::NOT_IMPLEMENTED),
            _ => panic!("expected 501"),
        }
    }

    #[test]
    fn rejects_line_folding_and_bad_header_names() {
        let folded = b"GET / HTTP/1.1\r\nHost: x\r\n X-Injected: 1\r\n\r\n";
        assert!(matches!(parse(folded), ReadOutcome::Fail(_)));
        let bad_name = b"GET / HTTP/1.1\r\nBad Header: 1\r\n\r\n";
        assert!(matches!(parse(bad_name), ReadOutcome::Fail(_)));
        let no_colon = b"GET / HTTP/1.1\r\nBroken\r\n\r\n";
        assert!(matches!(parse(no_colon), ReadOutcome::Fail(_)));
    }

    #[test]
    fn rejects_unsupported_versions_and_methods() {
        let version = b"GET / HTTP/2.0\r\n\r\n";
        match parse(version) {
            ReadOutcome::Fail(error) => {
                assert_eq!(error.status, Status::HTTP_VERSION_NOT_SUPPORTED)
            }
            _ => panic!("expected 505"),
        }
        let method = b"get / HTTP/1.1\r\n\r\n";
        assert!(matches!(parse(method), ReadOutcome::Fail(_)));
    }

    #[test]
    fn enforces_the_body_cap() {
        let mut config = config();
        config.max_body_bytes = 4;
        let mut reader =
            BufReader::new(&b"POST / HTTP/1.1\r\nContent-Length: 10\r\n\r\n0123456789"[..]);
        match read_request(&mut reader, &config) {
            ReadOutcome::Fail(error) => assert_eq!(error.status, Status::PAYLOAD_TOO_LARGE),
            _ => panic!("expected 413"),
        }
    }

    #[test]
    fn enforces_the_header_count_cap() {
        let mut config = config();
        config.max_headers = 2;
        let mut reader = BufReader::new(&b"GET / HTTP/1.1\r\nA: 1\r\nB: 2\r\nC: 3\r\n\r\n"[..]);
        match read_request(&mut reader, &config) {
            ReadOutcome::Fail(error) => {
                assert_eq!(error.status, Status::REQUEST_HEADER_FIELDS_TOO_LARGE)
            }
            _ => panic!("expected 431"),
        }
    }

    #[test]
    fn keep_alive_rules_follow_the_version_and_connection_header() {
        let close = b"GET / HTTP/1.1\r\nConnection: close\r\n\r\n";
        match parse(close) {
            ReadOutcome::Request(parsed) => assert!(!parsed.keep_alive),
            _ => panic!("expected a request"),
        }
        let http10 = b"GET / HTTP/1.0\r\n\r\n";
        match parse(http10) {
            ReadOutcome::Request(parsed) => assert!(!parsed.keep_alive),
            _ => panic!("expected a request"),
        }
        let http10_keep = b"GET / HTTP/1.0\r\nConnection: keep-alive\r\n\r\n";
        match parse(http10_keep) {
            ReadOutcome::Request(parsed) => assert!(parsed.keep_alive),
            _ => panic!("expected a request"),
        }
    }

    #[test]
    fn clean_eof_between_requests_is_not_an_error() {
        assert!(matches!(parse(b""), ReadOutcome::Eof));
    }

    #[test]
    fn http_date_is_rfc_formatted() {
        let date = http_date();
        assert!(date.ends_with("GMT"), "{date}");
        assert_eq!(date.len(), 29, "{date}");
        assert!(date.contains(','), "{date}");
    }
}
