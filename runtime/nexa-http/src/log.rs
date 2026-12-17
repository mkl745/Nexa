//! Structured logging: one JSON object per line, no external dependencies.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::json::Value;
use crate::router::{Middleware, Next};
use crate::types::{Method, Request, Response};

/// Log severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Detailed tracing.
    Debug,
    /// Normal operation.
    Info,
    /// Recoverable problem.
    Warn,
    /// Failed request or subsystem.
    Error,
}

impl Level {
    /// Lowercase token.
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Debug => "debug",
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }
}

/// Anything that accepts structured log records.
pub trait Logger: Send + Sync {
    /// Emits one record.
    fn log(&self, level: Level, event: &str, fields: &[(&str, Value)]);
}

/// Writes one JSON object per line to stderr (or any writer).
pub struct JsonLogger {
    sink: Mutex<Box<dyn std::io::Write + Send>>,
    sequence: AtomicU64,
}

impl JsonLogger {
    /// Logger writing to stderr.
    pub fn stderr() -> JsonLogger {
        JsonLogger {
            sink: Mutex::new(Box::new(std::io::stderr())),
            sequence: AtomicU64::new(0),
        }
    }

    /// Logger writing to an arbitrary sink (tests capture this).
    pub fn to_writer(writer: Box<dyn std::io::Write + Send>) -> JsonLogger {
        JsonLogger {
            sink: Mutex::new(writer),
            sequence: AtomicU64::new(0),
        }
    }
}

impl Logger for JsonLogger {
    fn log(&self, level: Level, event: &str, fields: &[(&str, Value)]) {
        let sequence = self.sequence.fetch_add(1, Ordering::Relaxed);
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let mut line = String::with_capacity(256);
        line.push('{');
        let _ = write!(line, "\"ts_unix_ms\":{timestamp},\"seq\":{sequence},");
        let _ = write!(
            line,
            "\"level\":{},\"event\":{}",
            Value::String(level.as_str().to_string()).to_json_string(),
            Value::String(event.to_string()).to_json_string()
        );
        for (name, value) in fields {
            line.push(',');
            line.push_str(&Value::String((*name).to_string()).to_json_string());
            line.push(':');
            line.push_str(&value.to_json_string());
        }
        line.push_str("}\n");
        let mut sink = match self.sink.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let _ = sink.write_all(line.as_bytes());
        let _ = sink.flush();
    }
}

/// One captured field: name plus rendered value.
pub type CapturedField = (String, String);

/// One captured record: level, event name, fields.
pub type CapturedRecord = (Level, String, Vec<CapturedField>);

/// Logger that keeps records in memory (tests, `/diagnostics`).
#[derive(Debug, Default)]
pub struct CapturingLogger {
    records: Mutex<Vec<CapturedRecord>>,
}

impl CapturingLogger {
    /// Empty log.
    pub fn new() -> CapturingLogger {
        CapturingLogger::default()
    }

    /// Recorded events as `(level, event, fields)`.
    pub fn records(&self) -> Vec<CapturedRecord> {
        match self.records.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    /// Number of records.
    pub fn len(&self) -> usize {
        self.records().len()
    }

    /// True when nothing was logged.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Logger for CapturingLogger {
    fn log(&self, level: Level, event: &str, fields: &[(&str, Value)]) {
        // String values are kept raw so assertions read naturally; every other
        // value keeps its JSON rendering.
        let rendered = fields
            .iter()
            .map(|(name, value)| {
                let rendered = match value {
                    Value::String(text) => text.clone(),
                    other => other.to_json_string(),
                };
                ((*name).to_string(), rendered)
            })
            .collect();
        let mut guard = match self.records.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.push((level, event.to_string(), rendered));
    }
}

/// Assigns a `x-request-id` to every request (honouring an inbound one).
#[derive(Debug, Default)]
pub struct RequestIdLayer {
    counter: AtomicU64,
}

impl RequestIdLayer {
    /// New layer.
    pub fn new() -> RequestIdLayer {
        RequestIdLayer::default()
    }
}

impl Middleware for RequestIdLayer {
    fn handle(&self, mut request: Request, next: Next<'_>) -> Response {
        let inbound = request
            .headers
            .get("x-request-id")
            .filter(|value| is_safe_id(value))
            .map(|value| value.to_string());
        let id = inbound.unwrap_or_else(|| {
            let sequence = self.counter.fetch_add(1, Ordering::Relaxed);
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_micros())
                .unwrap_or(0);
            format!("{stamp:x}-{sequence:x}")
        });
        request.insert_extension("request_id", id.clone());
        let mut response = next.run(request);
        response.headers.set("x-request-id", id);
        response
    }
}

fn is_safe_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

impl std::fmt::Debug for JsonLogger {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JsonLogger")
    }
}

/// A middleware that enforces a per-request wall-clock budget *before* the
/// handler runs and logs overruns afterwards.
///
/// # Honesty note
///
/// Handler execution is not preemptible: once a handler starts, the framework
/// cannot interrupt it. This layer therefore (a) refuses to *start* work for a
/// request whose budget is already exhausted, and (b) records overruns as
/// warnings. A real deadline requires the handler to cooperate (or to run on a
/// separately cancellable thread), which is documented in
/// `docs/backend/HTTP_SERVER.md`.
pub struct TimeoutLayer {
    budget: Duration,
    logger: Arc<dyn Logger>,
}

impl std::fmt::Debug for TimeoutLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimeoutLayer")
            .field("budget", &self.budget)
            .finish()
    }
}

impl TimeoutLayer {
    /// New layer with a budget.
    pub fn new(budget: Duration, logger: Arc<dyn Logger>) -> TimeoutLayer {
        TimeoutLayer { budget, logger }
    }
}

impl Middleware for TimeoutLayer {
    fn handle(&self, request: Request, next: Next<'_>) -> Response {
        let started = request.received_at;
        if started.elapsed() > self.budget {
            self.logger.log(
                Level::Warn,
                "request_budget_exhausted_before_dispatch",
                &[
                    ("path", Value::from(request.path.clone())),
                    (
                        "elapsed_ms",
                        Value::from(started.elapsed().as_millis() as i64),
                    ),
                ],
            );
            let mut response = crate::types::HttpError::new(
                crate::types::Status::SERVICE_UNAVAILABLE,
                "deadline_exceeded",
                "request budget exhausted before dispatch",
            )
            .into_response();
            response.headers.set("retry-after", "1");
            return response;
        }
        let path = request.path.clone();
        let method = request.method.as_str().to_string();
        let response = next.run(request);
        let elapsed = started.elapsed();
        if elapsed > self.budget {
            self.logger.log(
                Level::Warn,
                "handler_over_budget",
                &[
                    ("path", Value::from(path)),
                    ("method", Value::from(method)),
                    ("elapsed_ms", Value::from(elapsed.as_millis() as i64)),
                    ("budget_ms", Value::from(self.budget.as_millis() as i64)),
                ],
            );
        }
        response
    }
}

/// Access log middleware: one structured record per request.
pub struct AccessLog {
    logger: Arc<dyn Logger>,
}

impl std::fmt::Debug for AccessLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AccessLog")
    }
}

impl AccessLog {
    /// New layer.
    pub fn new(logger: Arc<dyn Logger>) -> AccessLog {
        AccessLog { logger }
    }
}

impl Middleware for AccessLog {
    fn handle(&self, request: Request, next: Next<'_>) -> Response {
        let method = request.method.as_str().to_string();
        let path = request.path.clone();
        let remote = request
            .peer
            .map(|peer| peer.to_string())
            .unwrap_or_else(|| "-".to_string());
        let request_id = request
            .extension::<String>("request_id")
            .cloned()
            .unwrap_or_else(|| "-".to_string());
        let agent = request
            .headers
            .get("user-agent")
            .map(redact_header)
            .unwrap_or_else(|| "-".to_string());
        let declared_length = request
            .headers
            .get("content-length")
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(0);
        let arrival = request.received_at;

        let response = next.run(request);
        let duration_ms = arrival.elapsed().as_millis() as i64;
        let level = if response.status.is_server_error() {
            Level::Error
        } else if response.status.is_client_error() {
            Level::Warn
        } else {
            Level::Info
        };
        self.logger.log(
            level,
            "http_request",
            &[
                ("request_id", Value::from(request_id)),
                ("method", Value::from(method)),
                ("path", Value::from(path)),
                ("status", Value::from(response.status.as_u16() as i64)),
                ("duration_ms", Value::from(duration_ms)),
                ("request_bytes", Value::from(declared_length)),
                ("response_bytes", Value::from(response.body.len() as i64)),
                ("remote", Value::from(remote)),
                ("user_agent", Value::from(agent)),
            ],
        );
        response
    }
}

/// Keeps at most 120 characters of a client-supplied header value.
pub fn redact_header(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if cleaned.len() > 120 {
        format!("{}…", &cleaned[..cleaned.floor_char_boundary(120)])
    } else {
        cleaned
    }
}

/// Method token for logs (avoids re-rendering the enum in call sites).
pub fn method_token(method: &Method) -> &str {
    method.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Value as JsonValue;
    use crate::router::{CallContext, Router};
    use crate::types::Status;

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Buffer {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn json_logger_writes_one_object_per_line() {
        let buffer = Buffer::default();
        let sink = buffer.clone();
        let logger = JsonLogger::to_writer(Box::new(sink));
        logger.log(
            Level::Info,
            "startup",
            &[("port", JsonValue::from(8080i64))],
        );
        logger.log(Level::Error, "boom", &[]);
        let text = String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        let first = JsonValue::parse(lines[0]).expect("valid json line");
        assert_eq!(
            first.get("event").and_then(JsonValue::as_str),
            Some("startup")
        );
        assert_eq!(first.get("level").and_then(JsonValue::as_str), Some("info"));
        assert_eq!(first.get("port").and_then(JsonValue::as_i64), Some(8080));
        let second = JsonValue::parse(lines[1]).unwrap();
        assert_eq!(second.get("seq").and_then(JsonValue::as_i64), Some(1));
    }

    #[test]
    fn request_id_layer_keeps_inbound_ids_and_sets_the_header() {
        let runtime =
            nexa_async::AsyncRuntime::new(nexa_async::AsyncConfig::default().with_workers(1))
                .unwrap();
        let _ = runtime;
        let mut router = Router::new();
        router.get("/", |request: Request| {
            let id = request
                .extension::<String>("request_id")
                .cloned()
                .unwrap_or_default();
            Response::text(id)
        });
        let mut stack = crate::router::MiddlewareStack::new();
        stack.push(RequestIdLayer::new());

        let mut inbound = Request::new(Method::Get, "/");
        inbound.headers.set("x-request-id", "abc-123");
        let response = stack.run(inbound, &router, &CallContext::default());
        assert_eq!(response.headers.get("x-request-id"), Some("abc-123"));
        assert_eq!(response.body.as_text(), "abc-123");

        let hostile = {
            let mut request = Request::new(Method::Get, "/");
            request.headers.set("x-request-id", "bad id with spaces\n");
            request
        };
        let response = stack.run(hostile, &router, &CallContext::default());
        let generated = response.headers.get("x-request-id").unwrap().to_string();
        assert_ne!(generated, "bad id with spaces\n");
    }

    #[test]
    fn access_log_records_status_and_redacts_control_characters() {
        let logger = Arc::new(CapturingLogger::new());
        let mut router = Router::new();
        router.get("/missing", |_| Response::new(Status::NOT_FOUND));
        let mut stack = crate::router::MiddlewareStack::new();
        stack.push(AccessLog::new(logger.clone()));

        let mut request = Request::new(Method::Get, "/missing");
        request.headers.set("user-agent", "agent\u{7}evil");
        let response = stack.run(request, &router, &CallContext::default());
        assert_eq!(response.status, Status::NOT_FOUND);

        let records = logger.records();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].0, Level::Warn);
        assert_eq!(records[0].1, "http_request");
        let fields: std::collections::HashMap<_, _> = records[0].2.iter().cloned().collect();
        assert_eq!(fields.get("status").map(String::as_str), Some("404"));
        assert!(!fields.get("user_agent").unwrap().contains('\u{7}'));
    }

    #[test]
    fn redaction_truncates_and_strips_control_characters() {
        let long = "a".repeat(500);
        assert!(redact_header(&long).chars().count() <= 121);
        assert_eq!(redact_header("ok\u{1}value"), "ok value");
    }
}
