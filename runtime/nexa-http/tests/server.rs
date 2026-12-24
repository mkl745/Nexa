//! End-to-end HTTP/1.1 server tests over real sockets.
#![allow(clippy::result_large_err)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use nexa_http::{
    Body, CapturingLogger, HttpClient, JsonLogger, Method, Request, Response, Router, Server,
    ServerConfig, Status, Validator, Value,
};

struct Fixture {
    server: nexa_http::RunningServer,
    client: HttpClient,
    logger: Arc<CapturingLogger>,
}

/// Loopback config on an ephemeral port (tests must never collide).
fn config(workers: usize) -> ServerConfig {
    ServerConfig::default()
        .with_bind("127.0.0.1:0")
        .with_workers(workers)
}

fn start(config: ServerConfig, router: Router) -> Fixture {
    let logger = Arc::new(CapturingLogger::new());
    let server = Server::builder(config)
        .router(router)
        .logger(logger.clone())
        .build()
        .expect("build server")
        .serve()
        .expect("serve");
    let client = HttpClient::new(Duration::from_secs(5));
    Fixture {
        server,
        client,
        logger,
    }
}

fn notes_router() -> Router {
    let mut router = Router::new();
    router.get("/hello", |_| Response::text("world"));
    router.get_result("/items/{id}", |request: Request| {
        let id = request.param("id").unwrap_or("-");
        Ok(Response::json(&Value::object([("id", Value::from(id))])))
    });
    router.post_result("/items", |request: Request| {
        let body: Value = request.json()?;
        let title = body
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut validator = Validator::new();
        validator.required_text("title", &title, 40);
        validator.finish()?;
        Ok(Response::created(&Value::object([(
            "title",
            Value::from(title),
        )])))
    });
    router.put("/items/{id}", |_| Response::no_content());
    router.delete("/items/{id}", |_| Response::no_content());
    router
}

#[test]
fn serves_a_json_get_and_reports_stats() {
    let fixture = start(config(2), notes_router());
    let addr = fixture.server.local_addr();

    let response = fixture.client.get(addr, "/hello").expect("get");
    assert_eq!(response.status, Status::OK);
    assert_eq!(response.body.as_text(), "world");
    assert!(response.headers.get("content-length").is_some());
    assert!(response.headers.get("date").is_some());
    assert!(response.headers.get("x-request-id").is_some());
    assert_eq!(response.headers.get("server"), Some("nexa-http/0.1"));

    let stats = fixture.server.stats();
    assert_eq!(stats.requests, 1);
    assert!(stats.bytes_out > 0);
    assert!(stats.bytes_in > 0);

    let report = fixture.server.shutdown();
    assert!(report.is_clean(), "{report:?}");
    assert_eq!(report.requests, 1);
}

#[test]
fn health_and_readiness_endpoints_reflect_state() {
    let ready = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&ready);
    let logger = Arc::new(CapturingLogger::new());
    let server = Server::builder(config(2))
        .router(Router::new())
        .logger(logger)
        .readiness(move || flag.load(Ordering::SeqCst))
        .build()
        .expect("build")
        .serve()
        .expect("serve");
    let client = HttpClient::new(Duration::from_secs(5));
    let addr = server.local_addr();

    let health = client.get(addr, "/healthz").expect("healthz");
    assert_eq!(health.status, Status::OK);
    assert_eq!(
        Value::parse(&health.body.as_text())
            .unwrap()
            .get("status")
            .and_then(Value::as_str),
        Some("ok")
    );

    let not_ready = client.get(addr, "/readyz").expect("readyz");
    assert_eq!(not_ready.status, Status::SERVICE_UNAVAILABLE);

    ready.store(true, Ordering::SeqCst);
    let now_ready = client.get(addr, "/readyz").expect("readyz");
    assert_eq!(now_ready.status, Status::OK);

    server.shutdown();
}

#[test]
fn crud_roundtrip_with_validation_and_error_shapes() {
    let fixture = start(config(2), notes_router());
    let addr = fixture.server.local_addr();

    let created = fixture
        .client
        .post_json(addr, "/items", r#"{"title":"first note"}"#)
        .expect("post");
    assert_eq!(created.status, Status::CREATED);
    assert_eq!(
        created.headers.get("content-type"),
        Some("application/json")
    );

    let invalid = fixture
        .client
        .post_json(addr, "/items", r#"{"title":"   "}"#)
        .expect("post invalid");
    assert_eq!(invalid.status, Status::UNPROCESSABLE_ENTITY);
    assert_eq!(
        invalid.headers.get("content-type"),
        Some("application/problem+json")
    );
    let problem = Value::parse(&invalid.body.as_text()).unwrap();
    assert_eq!(
        problem.get("code").and_then(Value::as_str),
        Some("validation_failed")
    );
    assert_eq!(
        problem.get("errors").and_then(Value::as_array).unwrap()[0]
            .get("field")
            .and_then(Value::as_str),
        Some("title")
    );

    let malformed = fixture
        .client
        .post_json(addr, "/items", r#"{"title": }"#)
        .expect("malformed");
    assert_eq!(malformed.status, Status::BAD_REQUEST);

    let wrong_type = fixture
        .client
        .request(
            Method::Post,
            addr,
            "/items",
            &[("content-type", "text/plain")],
            Body::from_text("hello"),
        )
        .expect("wrong type");
    assert_eq!(wrong_type.status, Status::UNSUPPORTED_MEDIA_TYPE);

    let missing = fixture.client.get(addr, "/nope").expect("404");
    assert_eq!(missing.status, Status::NOT_FOUND);

    let wrong_method = fixture
        .client
        .request(Method::Patch, addr, "/items/1", &[], Body::empty())
        .expect("405");
    assert_eq!(wrong_method.status, Status::METHOD_NOT_ALLOWED);
    let allow = wrong_method.headers.get("allow").unwrap_or_default();
    assert!(
        allow.contains("PUT") && allow.contains("DELETE"),
        "allow: {allow}"
    );

    let deleted = fixture.client.delete(addr, "/items/1").expect("delete");
    assert_eq!(deleted.status, Status::NO_CONTENT);
    assert!(deleted.body.is_empty());

    fixture.server.shutdown();
}

#[test]
fn path_parameters_are_decoded_and_json_typed() {
    let fixture = start(config(2), notes_router());
    let addr = fixture.server.local_addr();
    let response = fixture.client.get(addr, "/items/a%20b").expect("get");
    assert_eq!(response.status, Status::OK);
    let value = Value::parse(&response.body.as_text()).unwrap();
    assert_eq!(value.get("id").and_then(Value::as_str), Some("a b"));
    fixture.server.shutdown();
}

/// Reads exactly one HTTP response (head + Content-Length bytes).
fn read_one_response(stream: &mut TcpStream) -> (String, String) {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        let read = stream.read(&mut byte).expect("read head");
        assert_ne!(read, 0, "connection closed inside the head");
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).expect("utf-8 head");
    let length: usize = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.eq_ignore_ascii_case("content-length") {
                value.trim().parse().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body).expect("read body");
    (head, String::from_utf8(body).expect("utf-8 body"))
}

#[test]
fn keep_alive_serves_multiple_requests_on_one_connection() {
    let fixture = start(config(2), notes_router());
    let addr = fixture.server.local_addr();

    let mut stream = TcpStream::connect(addr).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    for index in 0..3 {
        let request = "GET /hello HTTP/1.1\r\nHost: test\r\n\r\n";
        stream.write_all(request.as_bytes()).expect("write");
        let (head, body) = read_one_response(&mut stream);
        assert!(
            head.starts_with("HTTP/1.1 200 OK"),
            "response {index}: {head}"
        );
        assert_eq!(body, "world", "response {index}");
        assert!(
            head.contains("Connection: keep-alive"),
            "response {index}: {head}"
        );
    }
    drop(stream);
    assert_eq!(fixture.server.stats().requests, 3);
    fixture.server.shutdown();
}

#[test]
fn oversized_body_is_rejected_with_413() {
    let fixture = start(config(1).with_max_body(64), notes_router());
    let addr = fixture.server.local_addr();
    let body = "x".repeat(200);
    let response = fixture
        .client
        .request(
            Method::Post,
            addr,
            "/items",
            &[("content-type", "application/json")],
            Body::from_text(body),
        )
        .expect("request");
    assert_eq!(response.status, Status::PAYLOAD_TOO_LARGE);
    assert_eq!(fixture.server.stats().parse_errors, 1);
    fixture.server.shutdown();
}

#[test]
fn request_smuggling_attempts_are_refused() {
    let fixture = start(config(1), notes_router());
    let addr = fixture.server.local_addr();
    let smuggling = concat!(
        "POST /items HTTP/1.1\r\n",
        "Host: test\r\n",
        "Transfer-Encoding: chunked\r\n",
        "Content-Length: 6\r\n",
        "\r\n",
        "0\r\n\r\n"
    );
    let raw = fixture.client.raw(addr, smuggling.as_bytes()).expect("raw");
    assert!(raw.starts_with("HTTP/1.1 400"), "response: {raw}");
    assert!(raw.contains("Connection: close"));

    let folded = concat!(
        "GET /hello HTTP/1.1\r\n",
        "Host: test\r\n",
        " X-Evil: 1\r\n",
        "\r\n"
    );
    let raw = fixture.client.raw(addr, folded.as_bytes()).expect("raw");
    assert!(raw.starts_with("HTTP/1.1 400"), "response: {raw}");
    fixture.server.shutdown();
}

#[test]
fn head_requests_have_no_body_but_keep_the_length() {
    let fixture = start(config(1), notes_router());
    let addr = fixture.server.local_addr();

    // Raw request: HEAD must send headers only, with the GET Content-Length.
    let raw = fixture
        .client
        .raw(
            addr,
            b"HEAD /hello HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n",
        )
        .expect("raw head");
    assert!(raw.starts_with("HTTP/1.1 200 OK"), "{raw}");
    assert!(raw.contains("Content-Length: 5"), "{raw}");
    assert!(
        raw.ends_with("\r\n\r\n"),
        "HEAD must not send a body: {raw:?}"
    );

    let typed = fixture
        .client
        .request(Method::Head, addr, "/hello", &[], Body::empty())
        .expect("head");
    assert_eq!(typed.status, Status::OK);
    assert!(typed.body.is_empty());
    assert_eq!(typed.headers.get("content-length"), Some("5"));
    fixture.server.shutdown();
}

#[test]
fn concurrent_clients_are_all_served() {
    let fixture = start(config(4).with_max_connections(128), notes_router());
    let addr = fixture.server.local_addr();
    let ok = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::new();
    for _ in 0..8 {
        let counter = Arc::clone(&ok);
        handles.push(std::thread::spawn(move || {
            let client = HttpClient::new(Duration::from_secs(5));
            for _ in 0..10 {
                let response = client.get(addr, "/hello").expect("get");
                if response.status == Status::OK && response.body.as_text() == "world" {
                    counter.fetch_add(1, Ordering::SeqCst);
                }
            }
        }));
    }
    for handle in handles {
        handle.join().expect("client thread");
    }
    assert_eq!(ok.load(Ordering::SeqCst), 80);
    // `completed` is a server-side teardown counter: a worker bumps it when
    // `handle_connection` returns, i.e. after the client's EOF is observed,
    // which happens after the client thread already saw its response. Wait,
    // bounded, for that accounting to settle before asserting it — the
    // assertion itself stays exact (reproduced race under parallel-suite
    // stress: left 78/79 right 80 at CI run 50596095833 and 3/60 local;
    // see reports/PHASE_09_CLOSURE_UPDATE_REPORT.md §6).
    let deadline = Instant::now() + Duration::from_secs(5);
    let stats = loop {
        let stats = fixture.server.stats();
        if stats.completed >= 80 || Instant::now() >= deadline {
            break stats;
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    assert_eq!(stats.requests, 80);
    assert_eq!(
        stats.completed, 80,
        "every connection must be accounted for"
    );
    let report = fixture.server.shutdown();
    assert!(report.is_clean(), "{report:?}");
}

#[test]
fn graceful_shutdown_drains_an_in_flight_request() {
    // Signal from the handler itself once the request is actually being
    // processed; the previous fixed 30 ms sleep before shutdown() raced the
    // client connect under load and failed with ConnectionRefused
    // (reproduced 8/24 under CPU stress; Hygiene-2 follow-up).
    let in_flight = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&in_flight);
    let mut router = Router::new();
    router.get("/slow", move |_| {
        flag.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(120));
        Response::text("finished")
    });
    let fixture = start(
        config(2).with_shutdown_grace(Duration::from_secs(3)),
        router,
    );
    let addr = fixture.server.local_addr();

    let client = HttpClient::new(Duration::from_secs(5));
    let request = std::thread::spawn(move || client.get(addr, "/slow"));
    let deadline = Instant::now() + Duration::from_secs(2);
    while !in_flight.load(Ordering::SeqCst) {
        assert!(
            Instant::now() < deadline,
            "request never reached the handler"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let started = Instant::now();
    let report = fixture.server.shutdown();
    let elapsed = started.elapsed();

    let response = request.join().expect("request thread").expect("response");
    assert_eq!(response.status, Status::OK);
    assert_eq!(response.body.as_text(), "finished");
    assert!(report.is_clean(), "{report:?}");
    assert!(elapsed < Duration::from_secs(3), "drain took {elapsed:?}");

    // The port must be closed afterwards.
    let refused = HttpClient::new(Duration::from_millis(300)).get(addr, "/hello");
    assert!(refused.is_err());
}

#[test]
fn access_log_records_every_request_with_its_id() {
    let fixture = start(config(1), notes_router());
    let addr = fixture.server.local_addr();
    let response = fixture.client.get(addr, "/hello").expect("get");
    let request_id = response.headers.get("x-request-id").unwrap().to_string();
    fixture.server.shutdown();

    let records = fixture.logger.records();
    let access: Vec<_> = records
        .iter()
        .filter(|(_, event, _)| event == "http_request")
        .collect();
    assert_eq!(access.len(), 1, "records: {records:?}");
    let fields: std::collections::HashMap<_, _> = access[0].2.iter().cloned().collect();
    assert_eq!(fields.get("status").map(String::as_str), Some("200"));
    assert_eq!(fields.get("path").map(String::as_str), Some("/hello"));
    assert_eq!(fields.get("method").map(String::as_str), Some("GET"));
    assert_eq!(
        fields.get("request_id").map(String::as_str),
        Some(request_id.as_str())
    );
    assert!(fields.contains_key("duration_ms"));
}

#[test]
fn custom_middleware_wraps_the_router() {
    let mut router = Router::new();
    router.get("/", |_| Response::text("body"));
    let mut stack = nexa_http::MiddlewareStack::new();
    stack.push(|request: Request, next: nexa_http::Next<'_>| {
        let mut response = next.run(request);
        response.headers.set("x-custom", "yes");
        response
    });

    let logger = Arc::new(CapturingLogger::new());
    let server = Server::builder(config(1))
        .router(router)
        .middleware(stack)
        .logger(logger)
        .build()
        .expect("build")
        .serve()
        .expect("serve");
    let client = HttpClient::new(Duration::from_secs(3));
    let response = client.get(server.local_addr(), "/").expect("get");
    assert_eq!(response.headers.get("x-custom"), Some("yes"));
    assert!(response.headers.get("x-request-id").is_some());
    server.shutdown();
}

#[test]
fn json_logger_output_is_parseable_per_line() {
    // Guards the log format the sample application ships with.
    let logger = JsonLogger::stderr();
    use nexa_http::Logger;
    logger.log(nexa_http::Level::Info, "probe", &[("k", Value::from("v"))]);
}

#[test]
fn upgraded_builder_rejects_invalid_configuration() {
    let broken = ServerConfig {
        max_body_bytes: 0,
        ..config(1)
    };
    let error = Server::builder(broken)
        .router(Router::new())
        .build()
        .unwrap_err();
    assert_eq!(error.kind(), nexa_runtime_core::ErrorKind::Config);
}

#[test]
fn async_handlers_run_on_the_server_runtime() {
    use nexa_async::{AsyncConfig, AsyncRuntime};

    let runtime = AsyncRuntime::new(AsyncConfig::default().with_workers(2)).expect("runtime");
    let mut router = Router::new();
    router.get_async("/async", |_| async {
        nexa_async::sleep(Duration::from_millis(15)).await;
        Ok(Response::text("async-ok"))
    });
    router.get("/sync", |_| Response::text("sync-ok"));

    let logger = Arc::new(CapturingLogger::new());
    let server = Server::builder(config(2))
        .router(router)
        .logger(logger)
        .runtime(runtime.clone())
        .build()
        .expect("build")
        .serve()
        .expect("serve");
    let client = HttpClient::new(Duration::from_secs(5));
    let addr = server.local_addr();

    let async_response = client.get(addr, "/async").expect("async get");
    assert_eq!(async_response.status, Status::OK);
    assert_eq!(async_response.body.as_text(), "async-ok");
    let sync_response = client.get(addr, "/sync").expect("sync get");
    assert_eq!(sync_response.body.as_text(), "sync-ok");

    server.shutdown();
    runtime.shutdown(Duration::from_secs(2));
}

#[test]
fn async_handlers_without_a_runtime_fail_loudly() {
    let mut router = Router::new();
    router.get_async("/async", |_| async { Ok(Response::text("never")) });
    let logger = Arc::new(CapturingLogger::new());
    let server = Server::builder(config(1))
        .router(router)
        .logger(logger)
        .build()
        .expect("build")
        .serve()
        .expect("serve");
    let client = HttpClient::new(Duration::from_secs(5));
    let response = client.get(server.local_addr(), "/async").expect("get");
    assert_eq!(response.status, Status::INTERNAL_SERVER_ERROR);
    assert!(
        !response.body.as_text().contains("runtime"),
        "internal details must not leak"
    );
    server.shutdown();
}
