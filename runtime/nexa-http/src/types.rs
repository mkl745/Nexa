//! HTTP message types: method, status, headers, request, response, errors.

use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;

use crate::json::{JsonError, Value};

/// Request method.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Method {
    /// `GET`
    Get,
    /// `HEAD`
    Head,
    /// `POST`
    Post,
    /// `PUT`
    Put,
    /// `PATCH`
    Patch,
    /// `DELETE`
    Delete,
    /// `OPTIONS`
    Options,
    /// Any other registered token (extensions, WebDAV, ...).
    Other(String),
}

impl Method {
    /// Parses a method token. Rejects lowercase and non-token characters.
    pub fn parse(text: &str) -> Option<Method> {
        if text.is_empty() || text.len() > 16 {
            return None;
        }
        let mut chars = text.chars();
        let first = chars.next()?;
        if !first.is_ascii_uppercase() {
            return None;
        }
        if !chars.all(|c| c.is_ascii_uppercase() || c == '-' || c == '_') {
            return None;
        }
        Some(match text {
            "GET" => Method::Get,
            "HEAD" => Method::Head,
            "POST" => Method::Post,
            "PUT" => Method::Put,
            "PATCH" => Method::Patch,
            "DELETE" => Method::Delete,
            "OPTIONS" => Method::Options,
            other => Method::Other(other.to_string()),
        })
    }

    /// Canonical token.
    pub fn as_str(&self) -> &str {
        match self {
            Method::Get => "GET",
            Method::Head => "HEAD",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
            Method::Options => "OPTIONS",
            Method::Other(text) => text,
        }
    }

    /// True for methods whose semantics are safe (no state change).
    pub fn is_safe(&self) -> bool {
        matches!(self, Method::Get | Method::Head | Method::Options)
    }

    /// True when the method may carry a body.
    pub fn allows_body(&self) -> bool {
        !matches!(self, Method::Get | Method::Head | Method::Options)
    }
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Response status code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Status(u16);

impl Status {
    /// `200 OK`
    pub const OK: Status = Status(200);
    /// `201 Created`
    pub const CREATED: Status = Status(201);
    /// `202 Accepted`
    pub const ACCEPTED: Status = Status(202);
    /// `204 No Content`
    pub const NO_CONTENT: Status = Status(204);
    /// `304 Not Modified`
    pub const NOT_MODIFIED: Status = Status(304);
    /// `400 Bad Request`
    pub const BAD_REQUEST: Status = Status(400);
    /// `401 Unauthorized`
    pub const UNAUTHORIZED: Status = Status(401);
    /// `403 Forbidden`
    pub const FORBIDDEN: Status = Status(403);
    /// `404 Not Found`
    pub const NOT_FOUND: Status = Status(404);
    /// `405 Method Not Allowed`
    pub const METHOD_NOT_ALLOWED: Status = Status(405);
    /// `408 Request Timeout`
    pub const REQUEST_TIMEOUT: Status = Status(408);
    /// `409 Conflict`
    pub const CONFLICT: Status = Status(409);
    /// `413 Payload Too Large`
    pub const PAYLOAD_TOO_LARGE: Status = Status(413);
    /// `414 URI Too Long`
    pub const REQUEST_URI_TOO_LONG: Status = Status(414);
    /// `415 Unsupported Media Type`
    pub const UNSUPPORTED_MEDIA_TYPE: Status = Status(415);
    /// `422 Unprocessable Entity`
    pub const UNPROCESSABLE_ENTITY: Status = Status(422);
    /// `429 Too Many Requests`
    pub const TOO_MANY_REQUESTS: Status = Status(429);
    /// `431 Request Header Fields Too Large`
    pub const REQUEST_HEADER_FIELDS_TOO_LARGE: Status = Status(431);
    /// `500 Internal Server Error`
    pub const INTERNAL_SERVER_ERROR: Status = Status(500);
    /// `501 Not Implemented`
    pub const NOT_IMPLEMENTED: Status = Status(501);
    /// `502 Bad Gateway`
    pub const BAD_GATEWAY: Status = Status(502);
    /// `503 Service Unavailable`
    pub const SERVICE_UNAVAILABLE: Status = Status(503);
    /// `504 Gateway Timeout`
    pub const GATEWAY_TIMEOUT: Status = Status(504);
    /// `505 HTTP Version Not Supported`
    pub const HTTP_VERSION_NOT_SUPPORTED: Status = Status(505);

    /// Builds a status from a numeric code, rejecting values outside 100..=599.
    pub fn from_u16(code: u16) -> Result<Status, HttpError> {
        if (100..=599).contains(&code) {
            Ok(Status(code))
        } else {
            Err(HttpError::internal(format!("invalid HTTP status {code}")))
        }
    }

    /// Numeric code.
    pub fn as_u16(self) -> u16 {
        self.0
    }

    /// Reason phrase (canonical for well-known codes, `Unknown` otherwise).
    pub fn reason(self) -> &'static str {
        match self.0 {
            100 => "Continue",
            200 => "OK",
            201 => "Created",
            202 => "Accepted",
            204 => "No Content",
            301 => "Moved Permanently",
            304 => "Not Modified",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            408 => "Request Timeout",
            409 => "Conflict",
            410 => "Gone",
            411 => "Length Required",
            413 => "Payload Too Large",
            414 => "URI Too Long",
            415 => "Unsupported Media Type",
            422 => "Unprocessable Entity",
            429 => "Too Many Requests",
            431 => "Request Header Fields Too Large",
            500 => "Internal Server Error",
            501 => "Not Implemented",
            502 => "Bad Gateway",
            503 => "Service Unavailable",
            504 => "Gateway Timeout",
            505 => "HTTP Version Not Supported",
            _ => "Unknown",
        }
    }

    /// True for 2xx.
    pub fn is_success(self) -> bool {
        (200..300).contains(&self.0)
    }

    /// True for 4xx.
    pub fn is_client_error(self) -> bool {
        (400..500).contains(&self.0)
    }

    /// True for 5xx.
    pub fn is_server_error(self) -> bool {
        (500..600).contains(&self.0)
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.0, self.reason())
    }
}

/// Case-insensitive header map with multi-value support.
#[derive(Debug, Clone, Default)]
pub struct Headers {
    entries: Vec<(String, String)>,
}

impl Headers {
    /// Empty header set.
    pub fn new() -> Headers {
        Headers::default()
    }

    /// Appends a value (a name may repeat).
    pub fn append(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.entries.push((name.into(), value.into()));
    }

    /// Sets a value, replacing any previous values of that name.
    pub fn set(&mut self, name: impl Into<String>, value: impl Into<String>) {
        let name = name.into();
        self.entries
            .retain(|(existing, _)| !existing.eq_ignore_ascii_case(&name));
        self.entries.push((name, value.into()));
    }

    /// First value for `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(existing, _)| existing.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// All values for `name`, in insertion order.
    pub fn get_all(&self, name: &str) -> Vec<&str> {
        self.entries
            .iter()
            .filter(|(existing, _)| existing.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
            .collect()
    }

    /// True when the header is present.
    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// Removes every value for `name`.
    pub fn remove(&mut self, name: &str) {
        self.entries
            .retain(|(existing, _)| !existing.eq_ignore_ascii_case(name));
    }

    /// Number of header lines.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when there are no headers.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Iterates `(name, value)` pairs in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
    }
}

/// Request body.
#[derive(Debug, Clone, Default)]
pub struct Body {
    bytes: Vec<u8>,
}

impl Body {
    /// Empty body.
    pub fn empty() -> Body {
        Body { bytes: Vec::new() }
    }

    /// Body from bytes.
    pub fn from_bytes(bytes: impl Into<Vec<u8>>) -> Body {
        Body {
            bytes: bytes.into(),
        }
    }

    /// Body from text.
    pub fn from_text(text: impl Into<String>) -> Body {
        Body {
            bytes: text.into().into_bytes(),
        }
    }

    /// Raw bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Lossy text view.
    pub fn as_text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }

    /// Length in bytes.
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// True when empty.
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Parses the body as JSON.
    pub fn as_json(&self) -> Result<Value, JsonError> {
        Value::parse(&String::from_utf8_lossy(&self.bytes))
    }
}

/// An incoming request.
#[derive(Debug)]
pub struct Request {
    /// Method.
    pub method: Method,
    /// Path without the query string (percent-decoded later by the router).
    pub path: String,
    /// Raw query string (`None` when absent).
    pub query: Option<String>,
    /// HTTP minor version: 0 or 1.
    pub http_minor: u8,
    /// Headers.
    pub headers: Headers,
    /// Body.
    pub body: Body,
    /// Peer address.
    pub peer: Option<SocketAddr>,
    /// Path parameters extracted by the router.
    pub params: HashMap<String, String>,
    /// Typed per-request storage for middleware.
    pub extensions: HashMap<String, Arc<dyn std::any::Any + Send + Sync>>,
    /// Monotonic request arrival time.
    pub received_at: std::time::Instant,
}

impl Request {
    /// Builds a minimal request (tests and the client).
    pub fn new(method: Method, path: impl Into<String>) -> Request {
        Request {
            method,
            path: path.into(),
            query: None,
            http_minor: 1,
            headers: Headers::new(),
            body: Body::empty(),
            peer: None,
            params: HashMap::new(),
            extensions: HashMap::new(),
            received_at: std::time::Instant::now(),
        }
    }

    /// Path parameter by name.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.get(name).map(|value| value.as_str())
    }

    /// Parses the query string into key/value pairs (percent-decoded).
    pub fn query_pairs(&self) -> Vec<(String, String)> {
        let Some(query) = &self.query else {
            return Vec::new();
        };
        query
            .split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| {
                let mut parts = pair.splitn(2, '=');
                let key = percent_decode(parts.next().unwrap_or(""));
                let value = percent_decode(parts.next().unwrap_or(""));
                (key, value)
            })
            .collect()
    }

    /// First query parameter value.
    pub fn query_param(&self, name: &str) -> Option<String> {
        self.query_pairs()
            .into_iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    }

    /// Stores a typed extension (middleware → handler channel).
    pub fn insert_extension<T: Send + Sync + 'static>(&mut self, name: &str, value: T) {
        self.extensions.insert(name.to_string(), Arc::new(value));
    }

    /// Reads a typed extension.
    pub fn extension<T: Send + Sync + 'static>(&self, name: &str) -> Option<&T> {
        self.extensions
            .get(name)
            .and_then(|value| value.downcast_ref::<T>())
    }

    /// Content type without parameters (`application/json`).
    pub fn content_type(&self) -> Option<&str> {
        self.headers
            .get("content-type")
            .map(|value| value.split(';').next().unwrap_or(value).trim())
    }

    /// True when the body is declared as JSON.
    pub fn is_json(&self) -> bool {
        matches!(
            self.content_type(),
            Some("application/json") | Some("application/problem+json")
        )
    }

    /// Parses the body as a typed value.
    pub fn json<T: crate::json::FromJson>(&self) -> Result<T, HttpError> {
        if !self.is_json() {
            return Err(HttpError::unsupported_media_type(
                "expected Content-Type: application/json",
            ));
        }
        let value = self
            .body
            .as_json()
            .map_err(|err| HttpError::bad_request(format!("malformed JSON: {err}")))?;
        T::from_json(&value).map_err(HttpError::unprocessable)
    }
}

/// An outgoing response.
#[derive(Debug, Clone)]
pub struct Response {
    /// Status code.
    pub status: Status,
    /// Headers.
    pub headers: Headers,
    /// Body.
    pub body: Body,
}

impl Response {
    /// Empty response with a status.
    pub fn new(status: Status) -> Response {
        Response {
            status,
            headers: Headers::new(),
            body: Body::empty(),
        }
    }

    /// `200 OK` with a body.
    pub fn ok(body: impl Into<Body>) -> Response {
        Response::new(Status::OK).with_body(body.into())
    }

    /// `200 OK` with JSON.
    pub fn json(value: &impl crate::json::ToJson) -> Response {
        let text = value.to_json().to_json_string();
        let mut response = Response::ok(Body::from_text(text));
        response.headers.set("content-type", "application/json");
        response
    }

    /// `200 OK` with plain text.
    pub fn text(text: impl Into<String>) -> Response {
        let mut response = Response::ok(Body::from_text(text));
        response
            .headers
            .set("content-type", "text/plain; charset=utf-8");
        response
    }

    /// `201 Created` with JSON.
    pub fn created(value: &impl crate::json::ToJson) -> Response {
        let mut response = Response::json(value);
        response.status = Status::CREATED;
        response
    }

    /// `204 No Content`.
    pub fn no_content() -> Response {
        Response::new(Status::NO_CONTENT)
    }

    /// Sets the body.
    pub fn with_body(mut self, body: Body) -> Response {
        self.body = body;
        self
    }

    /// Sets a header.
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Response {
        self.headers.set(name, value);
        self
    }

    /// Sets the status.
    pub fn with_status(mut self, status: Status) -> Response {
        self.status = status;
        self
    }
}

/// A framework error that becomes an HTTP response.
///
/// `public_message` is what the client sees as the RFC 7807 `detail` member;
/// `internal_detail` is logged and never serialized.
#[derive(Debug, Clone)]
pub struct HttpError {
    /// Status code to send.
    pub status: Status,
    /// Stable machine-readable error code (`not_found`, `validation_failed`, ...).
    pub code: String,
    /// Client-safe message.
    pub public_message: String,
    /// Per-field validation failures.
    pub fields: Vec<FieldError>,
    /// Internal detail (logged, never serialized). Renamed from `detail` so it
    /// cannot be confused with the RFC 7807 `detail` member, which carries the
    /// public message.
    pub internal_detail: Option<String>,
    /// Extra headers (e.g. `Allow` on 405).
    pub headers: Headers,
}

/// One field-level validation failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    /// Field name or path.
    pub field: String,
    /// What is wrong.
    pub message: String,
}

impl FieldError {
    /// Builds a field error.
    pub fn new(field: impl Into<String>, message: impl Into<String>) -> FieldError {
        FieldError {
            field: field.into(),
            message: message.into(),
        }
    }
}

impl HttpError {
    /// Builds an error with a status, code and public message.
    pub fn new(status: Status, code: impl Into<String>, message: impl Into<String>) -> HttpError {
        HttpError {
            status,
            code: code.into(),
            public_message: message.into(),
            fields: Vec::new(),
            internal_detail: None,
            headers: Headers::new(),
        }
    }

    /// `400 Bad Request`.
    pub fn bad_request(message: impl Into<String>) -> HttpError {
        HttpError::new(Status::BAD_REQUEST, "bad_request", message)
    }

    /// `404 Not Found`.
    pub fn not_found() -> HttpError {
        HttpError::new(Status::NOT_FOUND, "not_found", "resource not found")
    }

    /// `405 Method Not Allowed` with an `Allow` header.
    pub fn method_not_allowed(allowed: &[Method]) -> HttpError {
        let mut error = HttpError::new(
            Status::METHOD_NOT_ALLOWED,
            "method_not_allowed",
            "method not allowed for this resource",
        );
        let allow = allowed
            .iter()
            .map(|method| method.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        error.headers.set("allow", allow);
        error
    }

    /// `413 Payload Too Large`.
    pub fn payload_too_large(limit: usize) -> HttpError {
        HttpError::new(
            Status::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            format!("request body exceeds {limit} bytes"),
        )
    }

    /// `415 Unsupported Media Type`.
    pub fn unsupported_media_type(message: impl Into<String>) -> HttpError {
        HttpError::new(
            Status::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            message,
        )
    }

    /// `422 Unprocessable Entity` with a single message.
    pub fn unprocessable(message: impl Into<String>) -> HttpError {
        HttpError::new(Status::UNPROCESSABLE_ENTITY, "validation_failed", message)
    }

    /// `422` with field-level failures.
    pub fn validation(fields: Vec<FieldError>) -> HttpError {
        let mut error = HttpError::new(
            Status::UNPROCESSABLE_ENTITY,
            "validation_failed",
            "request validation failed",
        );
        error.fields = fields;
        error
    }

    /// `500 Internal Server Error`; the message is *not* exposed to clients.
    pub fn internal(detail: impl Into<String>) -> HttpError {
        let mut error = HttpError::new(
            Status::INTERNAL_SERVER_ERROR,
            "internal_error",
            "internal server error",
        );
        error.internal_detail = Some(detail.into());
        error
    }

    /// `503 Service Unavailable`.
    pub fn unavailable(message: impl Into<String>) -> HttpError {
        HttpError::new(Status::SERVICE_UNAVAILABLE, "unavailable", message)
    }

    /// Attaches internal detail for logs.
    pub fn with_detail(mut self, detail: impl Into<String>) -> HttpError {
        self.internal_detail = Some(detail.into());
        self
    }

    /// Renders the error as a `problem+json` response.
    ///
    /// Internal details are never serialized: only `code`, the public message
    /// and field errors leave the process.
    pub fn into_response(self) -> Response {
        let mut body = vec![
            (
                "type".to_string(),
                Value::from(format!("urn:nexa:error:{}", self.code)),
            ),
            ("title".to_string(), Value::from(self.status.reason())),
            (
                "status".to_string(),
                Value::from(self.status.as_u16() as i64),
            ),
            ("code".to_string(), Value::from(self.code.clone())),
            (
                "detail".to_string(),
                Value::from(self.public_message.clone()),
            ),
        ];
        if !self.fields.is_empty() {
            let fields = Value::Array(
                self.fields
                    .iter()
                    .map(|field| {
                        Value::object([
                            ("field", Value::from(field.field.clone())),
                            ("message", Value::from(field.message.clone())),
                        ])
                    })
                    .collect(),
            );
            body.push(("errors".to_string(), fields));
        }
        let mut response = Response::new(self.status);
        response.body = Body::from_text(Value::Object(body.into_iter().collect()).to_json_string());
        response
            .headers
            .set("content-type", "application/problem+json");
        response.headers.set("cache-control", "no-store");
        for (name, value) in self.headers.iter() {
            response.headers.set(name, value);
        }
        response
    }
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} ({})",
            self.status.as_u16(),
            self.code,
            self.public_message
        )?;
        if let Some(detail) = &self.internal_detail {
            write!(f, " [{detail}]")?;
        }
        Ok(())
    }
}

impl std::error::Error for HttpError {}

impl From<JsonError> for HttpError {
    fn from(err: JsonError) -> Self {
        HttpError::bad_request(format!("malformed JSON: {err}"))
    }
}

impl From<HttpError> for Response {
    fn from(err: HttpError) -> Response {
        err.into_response()
    }
}

/// Percent-decodes a URL component (invalid sequences are kept literally).
pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                out.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        } else if bytes[index] == b'+' {
            out.push(b' ');
            index += 1;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn method_parsing_is_strict() {
        assert_eq!(Method::parse("GET"), Some(Method::Get));
        assert_eq!(
            Method::parse("PROPFIND"),
            Some(Method::Other("PROPFIND".into()))
        );
        assert_eq!(Method::parse("get"), None);
        assert_eq!(Method::parse(""), None);
        assert_eq!(Method::parse("GE T"), None);
        assert_eq!(Method::parse("GET\n"), None);
    }

    #[test]
    fn headers_are_case_insensitive_and_multi_valued() {
        let mut headers = Headers::new();
        headers.append("Accept", "text/plain");
        headers.append("accept", "application/json");
        assert_eq!(headers.get("ACCEPT"), Some("text/plain"));
        assert_eq!(headers.get_all("accept").len(), 2);
        headers.set("Accept", "application/json");
        assert_eq!(headers.get_all("accept"), vec!["application/json"]);
        headers.remove("accept");
        assert!(!headers.contains("accept"));
    }

    #[test]
    fn status_codes_validate_their_range() {
        assert_eq!(Status::from_u16(200).unwrap(), Status::OK);
        assert!(Status::from_u16(99).is_err());
        assert!(Status::from_u16(600).is_err());
        assert_eq!(Status::NOT_FOUND.to_string(), "404 Not Found");
        assert!(Status::INTERNAL_SERVER_ERROR.is_server_error());
        assert!(Status::BAD_REQUEST.is_client_error());
    }

    #[test]
    fn error_responses_are_problem_json_and_leak_nothing() {
        let mut error = HttpError::internal("database password=hunter2");
        error
            .fields
            .push(FieldError::new("title", "must not be empty"));
        let response = error.into_response();
        assert_eq!(response.status, Status::INTERNAL_SERVER_ERROR);
        assert_eq!(
            response.headers.get("content-type"),
            Some("application/problem+json")
        );
        let text = response.body.as_text();
        assert!(!text.contains("hunter2"), "internal detail leaked: {text}");
        let value = Value::parse(&text).unwrap();
        assert_eq!(
            value.get("code").and_then(Value::as_str),
            Some("internal_error")
        );
        assert_eq!(
            value
                .get("errors")
                .and_then(Value::as_array)
                .map(|e| e.len()),
            Some(1)
        );
    }

    #[test]
    fn method_not_allowed_carries_allow_header() {
        let error = HttpError::method_not_allowed(&[Method::Get, Method::Post]);
        assert_eq!(error.headers.get("allow"), Some("GET, POST"));
    }

    #[test]
    fn percent_decoding_handles_escapes_and_plus() {
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("a+b"), "a b");
        assert_eq!(percent_decode("%zz"), "%zz");
        assert_eq!(percent_decode("%"), "%");
    }

    #[test]
    fn query_pairs_are_decoded() {
        let mut request = Request::new(Method::Get, "/search");
        request.query = Some("q=hello%20world&limit=10&flag=".into());
        let pairs = request.query_pairs();
        assert_eq!(pairs[0], ("q".to_string(), "hello world".to_string()));
        assert_eq!(request.query_param("limit"), Some("10".to_string()));
        assert_eq!(request.query_param("flag"), Some(String::new()));
        assert_eq!(request.query_param("missing"), None);
    }

    #[test]
    fn json_body_requires_the_content_type() {
        let mut request = Request::new(Method::Post, "/notes");
        request.body = Body::from_text(r#"{"a":1}"#);
        assert!(request.json::<Value>().is_err());
        request
            .headers
            .set("content-type", "application/json; charset=utf-8");
        assert!(request.json::<Value>().is_ok());
    }
}
