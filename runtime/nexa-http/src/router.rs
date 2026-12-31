//! Routing, middleware chaining and validation.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use nexa_async::AsyncRuntime;

use crate::types::{FieldError, HttpError, Method, Request, Response, Status};

/// Per-call context handed to handlers.
#[derive(Clone, Default)]
pub struct CallContext {
    /// Async runtime used to drive `async` handlers to completion.
    pub runtime: Option<AsyncRuntime>,
}

impl std::fmt::Debug for CallContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallContext")
            .field("async_runtime", &self.runtime.is_some())
            .finish()
    }
}

/// A request handler.
pub trait Handler: Send + Sync {
    /// Produces a response. Failures are converted by the caller.
    fn call(&self, request: Request, cx: &CallContext) -> Result<Response, HttpError>;
}

impl<F> Handler for F
where
    F: Fn(Request) -> Response + Send + Sync,
{
    fn call(&self, request: Request, _cx: &CallContext) -> Result<Response, HttpError> {
        Ok(self(request))
    }
}

/// Wrapper that turns a fallible closure into a [`Handler`].
pub struct ResultHandler<F>(pub F);

impl<F> std::fmt::Debug for ResultHandler<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ResultHandler")
    }
}

impl<F> Handler for ResultHandler<F>
where
    F: Fn(Request) -> Result<Response, HttpError> + Send + Sync,
{
    fn call(&self, request: Request, _cx: &CallContext) -> Result<Response, HttpError> {
        (self.0)(request)
    }
}

type BoxedHandler = Box<
    dyn Fn(Request) -> Pin<Box<dyn Future<Output = Result<Response, HttpError>> + Send>>
        + Send
        + Sync,
>;

struct AsyncHandlerWrapper(BoxedHandler);

impl Handler for AsyncHandlerWrapper {
    fn call(&self, request: Request, cx: &CallContext) -> Result<Response, HttpError> {
        let Some(runtime) = &cx.runtime else {
            return Err(HttpError::internal(
                "async handler registered but the server was built without an async runtime",
            ));
        };
        let future = (self.0)(request);
        runtime.block_on(future)
    }
}

#[derive(Clone)]
enum Segment {
    Literal(String),
    Param(String),
    /// Matches the rest of the path (`*rest`).
    Wildcard(String),
}

impl std::fmt::Debug for Segment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Segment::Literal(text) => write!(f, "lit({text})"),
            Segment::Param(name) => write!(f, "{{{name}}}"),
            Segment::Wildcard(name) => write!(f, "*{name}"),
        }
    }
}

struct Route {
    method: Method,
    pattern: String,
    segments: Vec<Segment>,
    handler: Arc<dyn Handler>,
}

impl std::fmt::Debug for Route {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Route")
            .field("method", &self.method)
            .field("pattern", &self.pattern)
            .finish()
    }
}

/// A WebSocket (RFC 6455) route registered with [`Router::get_ws`].
#[cfg(feature = "ws")]
struct WsRoute {
    pattern: String,
    segments: Vec<Segment>,
    config: crate::ws::WsConfig,
    handler: Arc<dyn crate::ws::WsHandler>,
}

#[cfg(feature = "ws")]
impl std::fmt::Debug for WsRoute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WsRoute")
            .field("pattern", &self.pattern)
            .finish()
    }
}

/// Match result for the worker loop: the route's config and handler.
#[cfg(feature = "ws")]
pub(crate) struct WsRouteMatch<'a> {
    pub(crate) config: &'a crate::ws::WsConfig,
    pub(crate) handler: &'a Arc<dyn crate::ws::WsHandler>,
}

/// A path router with method dispatch, parameters and a wildcard tail.
#[derive(Debug, Default)]
pub struct Router {
    routes: Vec<Route>,
    #[cfg(feature = "ws")]
    ws_routes: Vec<WsRoute>,
}

impl Router {
    /// Empty router.
    pub fn new() -> Router {
        Router::default()
    }

    /// Registers a handler.
    ///
    /// Patterns: `/notes/{id}` captures a segment, `/files/*path` captures the
    /// remainder. Registration order is preserved; the first match wins, so
    /// register specific literal routes before parameterised ones.
    pub fn route<H: Handler + 'static>(
        &mut self,
        method: Method,
        pattern: &str,
        handler: H,
    ) -> &mut Router {
        self.routes.push(Route {
            method,
            pattern: pattern.to_string(),
            segments: parse_pattern(pattern),
            handler: Arc::new(handler),
        });
        self
    }

    /// Registers a `GET` handler.
    pub fn get<H: Handler + 'static>(&mut self, pattern: &str, handler: H) -> &mut Router {
        self.route(Method::Get, pattern, handler)
    }

    /// Registers a `HEAD` handler.
    pub fn head<H: Handler + 'static>(&mut self, pattern: &str, handler: H) -> &mut Router {
        self.route(Method::Head, pattern, handler)
    }

    /// Registers a `POST` handler.
    pub fn post<H: Handler + 'static>(&mut self, pattern: &str, handler: H) -> &mut Router {
        self.route(Method::Post, pattern, handler)
    }

    /// Registers a `PUT` handler.
    pub fn put<H: Handler + 'static>(&mut self, pattern: &str, handler: H) -> &mut Router {
        self.route(Method::Put, pattern, handler)
    }

    /// Registers a `PATCH` handler.
    pub fn patch<H: Handler + 'static>(&mut self, pattern: &str, handler: H) -> &mut Router {
        self.route(Method::Patch, pattern, handler)
    }

    /// Registers a `DELETE` handler.
    pub fn delete<H: Handler + 'static>(&mut self, pattern: &str, handler: H) -> &mut Router {
        self.route(Method::Delete, pattern, handler)
    }

    /// Registers a fallible handler (`Fn(Request) -> Result<Response, HttpError>`).
    pub fn route_result<F>(&mut self, method: Method, pattern: &str, handler: F) -> &mut Router
    where
        F: Fn(Request) -> Result<Response, HttpError> + Send + Sync + 'static,
    {
        self.route(method, pattern, ResultHandler(handler))
    }

    /// Registers a fallible `GET` handler.
    pub fn get_result<F>(&mut self, pattern: &str, handler: F) -> &mut Router
    where
        F: Fn(Request) -> Result<Response, HttpError> + Send + Sync + 'static,
    {
        self.route_result(Method::Get, pattern, handler)
    }

    /// Registers a fallible `POST` handler.
    pub fn post_result<F>(&mut self, pattern: &str, handler: F) -> &mut Router
    where
        F: Fn(Request) -> Result<Response, HttpError> + Send + Sync + 'static,
    {
        self.route_result(Method::Post, pattern, handler)
    }

    /// Registers a fallible `PUT` handler.
    pub fn put_result<F>(&mut self, pattern: &str, handler: F) -> &mut Router
    where
        F: Fn(Request) -> Result<Response, HttpError> + Send + Sync + 'static,
    {
        self.route_result(Method::Put, pattern, handler)
    }

    /// Registers a fallible `DELETE` handler.
    pub fn delete_result<F>(&mut self, pattern: &str, handler: F) -> &mut Router
    where
        F: Fn(Request) -> Result<Response, HttpError> + Send + Sync + 'static,
    {
        self.route_result(Method::Delete, pattern, handler)
    }

    /// Registers an `async` handler driven by the server's async runtime.
    pub fn route_async<F, Fut>(&mut self, method: Method, pattern: &str, handler: F) -> &mut Router
    where
        F: Fn(Request) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Response, HttpError>> + Send + 'static,
    {
        let boxed: BoxedHandler = Box::new(move |request| Box::pin(handler(request)));
        self.route(method, pattern, AsyncHandlerWrapper(boxed))
    }

    /// Registers an `async` `GET` handler.
    pub fn get_async<F, Fut>(&mut self, pattern: &str, handler: F) -> &mut Router
    where
        F: Fn(Request) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Response, HttpError>> + Send + 'static,
    {
        self.route_async(Method::Get, pattern, handler)
    }

    /// Registers a WebSocket (RFC 6455) endpoint on `pattern`.
    ///
    /// `pattern` uses the same syntax as HTTP routes (`/ws/{room}`, `*rest`).
    /// The handler is driven after the `101` upgrade; the route answers `403`
    /// on plain HTTP requests, `400` on malformed handshakes, `403` on Origins
    /// outside the configured allow-list, and never echoes a subprotocol that
    /// is not in the static `protocols` list. Requires the `ws` feature.
    ///
    /// WebSocket routes do not appear in [`Router::len`] (HTTP routes only)
    /// but are listed in [`Router::patterns`] with a `WS ` prefix.
    #[cfg(feature = "ws")]
    pub fn get_ws<H: crate::ws::WsHandler + 'static>(
        &mut self,
        pattern: &str,
        config: crate::ws::WsConfig,
        handler: H,
    ) -> &mut Router {
        self.ws_routes.push(WsRoute {
            pattern: pattern.to_string(),
            segments: parse_pattern(pattern),
            config,
            handler: Arc::new(handler),
        });
        self
    }

    /// Finds the WebSocket route matching `path`, if any. Method-agnostic:
    /// the caller distinguishes `403` (non-upgrade) from `400` (malformed
    /// upgrade) based on the request itself.
    #[cfg(feature = "ws")]
    pub(crate) fn ws_match(&self, path: &str) -> Option<WsRouteMatch<'_>> {
        let segments = normalize(path);
        self.ws_routes.iter().find_map(|route| {
            match_segments(&route.segments, &segments).map(|_params| WsRouteMatch {
                config: &route.config,
                handler: &route.handler,
            })
        })
    }

    /// Number of registered routes.
    pub fn len(&self) -> usize {
        self.routes.len()
    }

    /// True when no route is registered.
    pub fn is_empty(&self) -> bool {
        self.routes.is_empty()
    }

    /// Registered patterns, for diagnostics (`GET /notes/{id}`).
    pub fn patterns(&self) -> Vec<String> {
        #[allow(unused_mut)]
        let mut patterns: Vec<String> = self
            .routes
            .iter()
            .map(|route| format!("{} {}", route.method, route.pattern))
            .collect();
        #[cfg(feature = "ws")]
        patterns.extend(
            self.ws_routes
                .iter()
                .map(|route| format!("WS {}", route.pattern)),
        );
        patterns
    }

    /// Dispatches a request.
    ///
    /// Returns `404` when no path matches and `405` (with `Allow`) when the path
    /// matches but the method does not.
    pub fn dispatch(&self, request: Request, cx: &CallContext) -> Result<Response, HttpError> {
        let path = normalize(&request.path);
        let mut allowed: Vec<Method> = Vec::new();
        for route in &self.routes {
            let Some(params) = match_segments(&route.segments, &path) else {
                continue;
            };
            if route.method != request.method {
                if !allowed.contains(&route.method) {
                    allowed.push(route.method.clone());
                }
                continue;
            }
            let mut request = request;
            request.params = params;
            return route.handler.call(request, cx);
        }
        if allowed.is_empty() {
            Err(HttpError::not_found())
        } else {
            // HEAD is implicitly served by GET when not registered.
            if request.method == Method::Head && allowed.contains(&Method::Get) {
                for route in &self.routes {
                    if route.method == Method::Get
                        && let Some(params) = match_segments(&route.segments, &path)
                    {
                        let mut request = request;
                        request.params = params;
                        return route.handler.call(request, cx);
                    }
                }
            }
            allowed.sort_by(|a, b| a.as_str().cmp(b.as_str()));
            Err(HttpError::method_not_allowed(&allowed))
        }
    }
}

fn parse_pattern(pattern: &str) -> Vec<Segment> {
    let trimmed = pattern.trim_matches('/');
    if trimmed.is_empty() {
        return Vec::new();
    }
    trimmed
        .split('/')
        .map(|segment| {
            if let Some(name) = segment.strip_prefix('*') {
                Segment::Wildcard(if name.is_empty() {
                    "rest".to_string()
                } else {
                    name.to_string()
                })
            } else if segment.starts_with('{') && segment.ends_with('}') {
                Segment::Param(segment[1..segment.len() - 1].to_string())
            } else {
                Segment::Literal(segment.to_string())
            }
        })
        .collect()
}

/// Collapses repeated slashes and drops a trailing slash (except for `/`).
fn normalize(path: &str) -> Vec<String> {
    let without_query = path.split('?').next().unwrap_or(path);
    without_query
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(crate::types::percent_decode)
        .collect()
}

fn match_segments(
    pattern: &[Segment],
    path: &[String],
) -> Option<std::collections::HashMap<String, String>> {
    let mut params = std::collections::HashMap::new();
    let mut path_index = 0;
    for segment in pattern {
        match segment {
            Segment::Literal(expected) => {
                let actual = path.get(path_index)?;
                if actual != expected {
                    return None;
                }
                path_index += 1;
            }
            Segment::Param(name) => {
                let actual = path.get(path_index)?;
                // A parameter must not swallow a path separator or be empty.
                if actual.is_empty() {
                    return None;
                }
                params.insert(name.clone(), actual.clone());
                path_index += 1;
            }
            Segment::Wildcard(name) => {
                let rest = path[path_index.min(path.len())..].join("/");
                params.insert(name.clone(), rest);
                return Some(params);
            }
        }
    }
    if path_index == path.len() {
        Some(params)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Middleware
// ---------------------------------------------------------------------------

/// A middleware component: it may inspect/mutate the request, short-circuit with
/// a response, and/or call the rest of the chain.
pub trait Middleware: Send + Sync {
    /// Handles one request.
    fn handle(&self, request: Request, next: Next<'_>) -> Response;
}

impl<F> Middleware for F
where
    F: Fn(Request, Next<'_>) -> Response + Send + Sync,
{
    fn handle(&self, request: Request, next: Next<'_>) -> Response {
        self(request, next)
    }
}

/// Continuation handed to a middleware.
pub struct Next<'a> {
    stack: &'a [Arc<dyn Middleware>],
    index: usize,
    router: &'a Router,
    cx: &'a CallContext,
    depth: usize,
}

impl std::fmt::Debug for Next<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Next")
            .field("index", &self.index)
            .field("depth", &self.depth)
            .finish()
    }
}

impl<'a> Next<'a> {
    /// Continues the chain: the next middleware, or the matched endpoint.
    ///
    /// Chains deeper than [`MAX_MIDDLEWARE_DEPTH`] are refused instead of
    /// overflowing the stack.
    pub fn run(self, request: Request) -> Response {
        if self.depth >= MAX_MIDDLEWARE_DEPTH {
            return HttpError::internal("middleware chain too deep").into_response();
        }
        match self.stack.get(self.index) {
            Some(middleware) => {
                let next = Next {
                    stack: self.stack,
                    index: self.index + 1,
                    router: self.router,
                    cx: self.cx,
                    depth: self.depth + 1,
                };
                middleware.handle(request, next)
            }
            None => match self.router.dispatch(request, self.cx) {
                Ok(response) => response,
                Err(error) => error.into_response(),
            },
        }
    }
}

/// Hard cap on middleware chain depth.
pub const MAX_MIDDLEWARE_DEPTH: usize = 32;

/// An ordered middleware chain.
#[derive(Default)]
pub struct MiddlewareStack {
    layers: Vec<Arc<dyn Middleware>>,
}

impl std::fmt::Debug for MiddlewareStack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MiddlewareStack")
            .field("layers", &self.layers.len())
            .finish()
    }
}

impl MiddlewareStack {
    /// Empty stack.
    pub fn new() -> MiddlewareStack {
        MiddlewareStack::default()
    }

    /// Appends a layer (outer-most first: the first added runs first).
    pub fn push<M: Middleware + 'static>(&mut self, middleware: M) -> &mut MiddlewareStack {
        self.layers.push(Arc::new(middleware));
        self
    }

    /// Number of layers.
    pub fn len(&self) -> usize {
        self.layers.len()
    }

    /// True when empty.
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    /// Runs the chain for a request.
    pub fn run(&self, request: Request, router: &Router, cx: &CallContext) -> Response {
        Next {
            stack: &self.layers,
            index: 0,
            router,
            cx,
            depth: 0,
        }
        .run(request)
    }
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

/// Collects field-level validation failures.
///
/// Deliberately small: no derive macro, no reflection. Application code calls
/// the checks it needs and converts the collector into a `422`.
#[derive(Debug, Default)]
pub struct Validator {
    errors: Vec<FieldError>,
}

impl Validator {
    /// New, empty collector.
    pub fn new() -> Validator {
        Validator::default()
    }

    /// True when no error was recorded.
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }

    /// Recorded errors.
    pub fn errors(&self) -> &[FieldError] {
        &self.errors
    }

    /// Records a failure.
    pub fn fail(&mut self, field: impl Into<String>, message: impl Into<String>) {
        self.errors.push(FieldError::new(field, message));
    }

    /// Requires a non-empty string within `max` characters.
    pub fn required_text(&mut self, field: &str, value: &str, max: usize) -> bool {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            self.fail(field, "must not be empty");
            return false;
        }
        if trimmed.chars().count() > max {
            self.fail(field, format!("must be at most {max} characters"));
            return false;
        }
        true
    }

    /// Optional string with a maximum length.
    pub fn optional_text(&mut self, field: &str, value: &str, max: usize) -> bool {
        if value.chars().count() > max {
            self.fail(field, format!("must be at most {max} characters"));
            return false;
        }
        true
    }

    /// Requires a value inside an inclusive range.
    pub fn range(&mut self, field: &str, value: i64, min: i64, max: i64) -> bool {
        if value < min || value > max {
            self.fail(field, format!("must be between {min} and {max}"));
            return false;
        }
        true
    }

    /// Requires a truthy condition.
    pub fn check(&mut self, field: &str, condition: bool, message: &str) -> bool {
        if !condition {
            self.fail(field, message);
        }
        condition
    }

    /// Converts to a `422 Unprocessable Entity`.
    pub fn into_error(self) -> HttpError {
        HttpError::validation(self.errors)
    }

    /// Converts to a `Result`, `Ok(())` when valid.
    pub fn finish(self) -> Result<(), HttpError> {
        if self.is_ok() {
            Ok(())
        } else {
            Err(self.into_error())
        }
    }
}

/// Convenience: a guard for handlers that must not be reached with a bad payload.
pub fn require(validator: Validator) -> Result<(), HttpError> {
    validator.finish()
}

/// Standard 404 fallback used by the server when the router has no match.
pub fn not_found_handler(request: Request) -> Response {
    HttpError::not_found()
        .with_detail(format!("no route for {} {}", request.method, request.path))
        .into_response()
}

/// `405` fallback with an empty `Allow` list (the router produces richer ones).
pub fn bad_request_handler(message: &str) -> Response {
    HttpError::new(Status::BAD_REQUEST, "bad_request", message).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> CallContext {
        CallContext::default()
    }

    fn echo_id(request: Request) -> Response {
        Response::text(request.param("id").unwrap_or("none").to_string())
    }

    #[test]
    fn literal_and_parameter_routes_match() {
        let mut router = Router::new();
        router.get("/health", |_| Response::text("ok"));
        router.get("/notes/{id}", echo_id);

        let hit = router
            .dispatch(Request::new(Method::Get, "/health"), &ctx())
            .expect("health");
        assert_eq!(hit.body.as_text(), "ok");

        let param = router
            .dispatch(Request::new(Method::Get, "/notes/42"), &ctx())
            .expect("param");
        assert_eq!(param.body.as_text(), "42");
    }

    #[test]
    fn trailing_and_duplicate_slashes_are_normalized() {
        let mut router = Router::new();
        router.get("/notes", |_| Response::text("list"));
        assert!(
            router
                .dispatch(Request::new(Method::Get, "/notes/"), &ctx())
                .is_ok()
        );
        assert!(
            router
                .dispatch(Request::new(Method::Get, "//notes//"), &ctx())
                .is_ok()
        );
    }

    #[test]
    fn unmatched_path_is_404() {
        let router = Router::new();
        let err = router
            .dispatch(Request::new(Method::Get, "/nope"), &ctx())
            .unwrap_err();
        assert_eq!(err.status, Status::NOT_FOUND);
    }

    #[test]
    fn wrong_method_is_405_with_allow_list() {
        let mut router = Router::new();
        router.get("/notes", |_| Response::text("list"));
        router.post("/notes", |_| Response::created(&crate::json::Value::Null));
        let err = router
            .dispatch(Request::new(Method::Delete, "/notes"), &ctx())
            .unwrap_err();
        assert_eq!(err.status, Status::METHOD_NOT_ALLOWED);
        assert_eq!(err.headers.get("allow"), Some("GET, POST"));
    }

    #[test]
    fn head_falls_back_to_get() {
        let mut router = Router::new();
        router.get("/thing", |_| Response::text("body"));
        let response = router
            .dispatch(Request::new(Method::Head, "/thing"), &ctx())
            .expect("head");
        assert_eq!(response.body.as_text(), "body");
    }

    #[test]
    fn wildcard_captures_the_remainder() {
        let mut router = Router::new();
        router.get("/files/*path", |request: Request| {
            Response::text(request.param("path").unwrap_or("").to_string())
        });
        let response = router
            .dispatch(Request::new(Method::Get, "/files/a/b/c.txt"), &ctx())
            .expect("wildcard");
        assert_eq!(response.body.as_text(), "a/b/c.txt");
    }

    #[test]
    fn parameters_are_percent_decoded() {
        let mut router = Router::new();
        router.get("/notes/{id}", echo_id);
        let response = router
            .dispatch(Request::new(Method::Get, "/notes/a%20b"), &ctx())
            .expect("decoded");
        assert_eq!(response.body.as_text(), "a b");
    }

    #[test]
    fn handler_errors_become_problem_json() {
        let mut router = Router::new();
        router.get_result("/boom", |_| Err(HttpError::bad_request("nope")));
        // The router propagates the error; the middleware chain renders it.
        let error = router
            .dispatch(Request::new(Method::Get, "/boom"), &ctx())
            .unwrap_err();
        assert_eq!(error.status, Status::BAD_REQUEST);
        let stack = MiddlewareStack::new();
        let response = stack.run(Request::new(Method::Get, "/boom"), &router, &ctx());
        assert_eq!(response.status, Status::BAD_REQUEST);
        assert_eq!(
            response.headers.get("content-type"),
            Some("application/problem+json")
        );
    }

    #[test]
    fn middleware_runs_in_order_and_can_short_circuit() {
        let mut router = Router::new();
        router.get("/", |_| Response::text("endpoint"));

        let mut stack = MiddlewareStack::new();
        stack.push(|request: Request, next: Next<'_>| {
            let mut response = next.run(request);
            response.headers.set("x-first", "1");
            response
        });
        stack.push(|request: Request, next: Next<'_>| {
            if request.headers.contains("x-block") {
                return Response::text("blocked").with_status(Status::FORBIDDEN);
            }
            let mut response = next.run(request);
            response.headers.set("x-second", "1");
            response
        });

        let response = stack.run(Request::new(Method::Get, "/"), &router, &ctx());
        assert_eq!(response.body.as_text(), "endpoint");
        assert_eq!(response.headers.get("x-first"), Some("1"));
        assert_eq!(response.headers.get("x-second"), Some("1"));

        let mut blocked = Request::new(Method::Get, "/");
        blocked.headers.set("x-block", "1");
        let response = stack.run(blocked, &router, &ctx());
        assert_eq!(response.status, Status::FORBIDDEN);
        assert_eq!(response.body.as_text(), "blocked");
        assert_eq!(response.headers.get("x-first"), Some("1"));
        assert!(
            response.headers.get("x-second").is_none(),
            "inner layer must not run"
        );
    }

    #[test]
    fn validator_accumulates_field_errors() {
        let mut validator = Validator::new();
        validator.required_text("title", "   ", 10);
        validator.optional_text("body", "abcdef", 3);
        validator.range("priority", 9, 1, 5);
        assert_eq!(validator.errors().len(), 3);
        let error = validator.into_error();
        assert_eq!(error.status, Status::UNPROCESSABLE_ENTITY);
        assert_eq!(error.fields[0].field, "title");

        let mut ok = Validator::new();
        ok.required_text("title", "fine", 10);
        assert!(ok.finish().is_ok());
    }

    #[test]
    fn async_handlers_require_a_runtime() {
        let mut router = Router::new();
        router.get_async("/a", |_| async { Ok(Response::text("async")) });
        let err = router
            .dispatch(Request::new(Method::Get, "/a"), &ctx())
            .unwrap_err();
        assert!(
            err.internal_detail
                .unwrap_or_default()
                .contains("async runtime")
        );
    }

    #[test]
    fn async_handlers_run_on_the_runtime() {
        let runtime =
            AsyncRuntime::new(nexa_async::AsyncConfig::default().with_workers(2)).unwrap();
        let mut router = Router::new();
        router.get_async("/a", |_| async {
            nexa_async::sleep(std::time::Duration::from_millis(5)).await;
            Ok(Response::text("async-ok"))
        });
        let cx = CallContext {
            runtime: Some(runtime.clone()),
        };
        let response = router
            .dispatch(Request::new(Method::Get, "/a"), &cx)
            .expect("async");
        assert_eq!(response.body.as_text(), "async-ok");
        runtime.shutdown(std::time::Duration::from_millis(50));
    }
}
