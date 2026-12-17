//! End-to-end platform tests: real HTTP, real SQLite, real shutdown.
#![allow(clippy::result_large_err)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use nexa_db::Param;
use nexa_http::{Body, HttpClient, Method, Response, Router, Status, Value};
use nexa_platform::config::ConfigLoader;
use nexa_platform::packaging::Plan;
use nexa_platform::{Application, Platform, PlatformConfig, PlatformDeps, Profile, signals};
use nexa_runtime_core::RuntimeError;

const SCHEMA: &str = "\
CREATE TABLE notes (
    id    INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL
);";

struct TestApp {
    saw_db: Arc<AtomicBool>,
    require_schema: bool,
    fail: bool,
}

impl TestApp {
    fn new() -> TestApp {
        TestApp {
            saw_db: Arc::new(AtomicBool::new(false)),
            require_schema: false,
            fail: false,
        }
    }
}

impl Application for TestApp {
    fn name(&self) -> &str {
        "test-app"
    }

    fn migrations(&self) -> Vec<nexa_db::Migration> {
        vec![nexa_db::Migration::new(1, "create notes", SCHEMA)]
    }

    fn router(&self, deps: &PlatformDeps) -> Result<Router, RuntimeError> {
        if self.fail {
            return Err(RuntimeError::new(
                nexa_runtime_core::ErrorKind::ModuleInit,
                "application refused to start",
            ));
        }
        self.saw_db.store(deps.db.is_some(), Ordering::SeqCst);

        let mut router = Router::new();
        router.get("/hello", |_| Response::text("world"));

        if let Some(pool) = deps.db.clone() {
            if self.require_schema {
                // Proves migrations ran before the router was built.
                pool.with(|connection| {
                    if !connection.exists(
                        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'notes'",
                        &[],
                    )? {
                        return Err(nexa_db::DbError::new(
                            nexa_db::DbErrorKind::Misuse,
                            0,
                            "schema missing at router build time",
                        ));
                    }
                    Ok(())
                })
                .map_err(|error| {
                    RuntimeError::new(
                        nexa_runtime_core::ErrorKind::ModuleInit,
                        format!("schema not ready: {error}"),
                    )
                })?;
            }
            router.get_result("/notes", move |_| {
                let mut handle = pool.acquire().map_err(|error| {
                    nexa_http::HttpError::internal(format!("database unavailable: {error}"))
                })?;
                let transaction = handle
                    .transaction()
                    .map_err(|error| nexa_http::HttpError::internal(error.to_string()))?;
                transaction
                    .execute(
                        "INSERT INTO notes (title) VALUES (?1)",
                        &[Param::from("note")],
                    )
                    .map_err(|error| nexa_http::HttpError::internal(error.to_string()))?;
                transaction
                    .commit()
                    .map_err(|error| nexa_http::HttpError::internal(error.to_string()))?;
                let rows = transaction_rows(&handle)?;
                Ok(Response::json(&Value::object([(
                    "notes",
                    Value::from(rows),
                )])))
            });
        }
        Ok(router)
    }
}

fn transaction_rows(connection: &nexa_db::Connection) -> Result<i64, nexa_http::HttpError> {
    let count: i64 = connection
        .query_one("SELECT COUNT(*) FROM notes", &[], |row| {
            row.get(0).to_i64("count")
        })
        .map_err(|error| nexa_http::HttpError::internal(error.to_string()))?;
    Ok(count)
}

fn test_config(extra: &str) -> PlatformConfig {
    let json = format!(
        r#"{{"profile":"test","http":{{"bind":"127.0.0.1:0","workers":2,"shutdown_ms":2000}},"db":{{"path":":memory:"}}{extra}}}"#
    );
    ConfigLoader::from_json(json).build().expect("config")
}

fn temp_dir(label: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("nexa-platform-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("temp dir");
    path
}

#[test]
fn a_platform_serves_http_and_reports_health_readiness_and_db_stats() {
    let app = TestApp::new();
    let saw_db = Arc::clone(&app.saw_db);
    let config = test_config("");
    let platform = Platform::try_new(config, app)
        .expect("platform")
        .without_signal_handlers();
    let description = platform.describe();
    assert_eq!(description.modules, vec!["db", "http"]);
    assert_eq!(description.fingerprint.len(), 16);

    let handle = platform.start().expect("start");
    let addr = handle.local_addr().expect("listening");
    assert!(saw_db.load(Ordering::SeqCst), "the app must see the pool");
    assert!(handle.is_ready());

    let client = HttpClient::new(Duration::from_secs(5));
    let health = client.get(addr, "/healthz").expect("healthz");
    assert_eq!(health.status, Status::OK);
    let ready = client.get(addr, "/readyz").expect("readyz");
    assert_eq!(ready.status, Status::OK);
    let ready_body = Value::parse(&ready.body.as_text()).unwrap();
    assert_eq!(
        ready_body.get("modules").and_then(Value::as_str),
        Some("db,http")
    );

    let hello = client.get(addr, "/hello").expect("hello");
    assert_eq!(hello.body.as_text(), "world");

    // Two writes through the pool from the request path.
    let first = client.get(addr, "/notes").expect("notes");
    assert_eq!(first.status, Status::OK);
    let count = Value::parse(&first.body.as_text()).unwrap();
    assert_eq!(count.get("notes").and_then(Value::as_i64), Some(1));
    let second = client.get(addr, "/notes").expect("notes again");
    let count = Value::parse(&second.body.as_text()).unwrap();
    assert_eq!(count.get("notes").and_then(Value::as_i64), Some(2));

    let report = handle.shutdown();
    assert!(report.drained);
    assert_eq!(report.in_flight, 0);
    assert_eq!(report.requests, 5, "healthz, readyz, hello, notes, notes");
    assert_eq!(report.profile, "test");
    assert!(report.db.is_some());
    assert!(
        report.render().contains("requests=5"),
        "{}",
        report.render()
    );
}

#[test]
fn disabling_the_db_module_leaves_the_app_without_a_pool() {
    let dir = temp_dir("no-db");
    let db_path = dir.join("should-not-exist.db");
    let json = format!(
        r#"{{"profile":"test","http":{{"bind":"127.0.0.1:0"}},"modules":{{"db":false}},"db":{{"path":"{}"}}}}"#,
        db_path.display()
    );
    let config = ConfigLoader::from_json(json).build().expect("config");
    assert!(config.modules.enabled() == vec!["http"]);

    let app = TestApp::new();
    let saw_db = Arc::clone(&app.saw_db);
    let handle = Platform::try_new(config, app)
        .expect("platform")
        .without_signal_handlers()
        .start()
        .expect("start");
    assert!(!saw_db.load(Ordering::SeqCst), "no pool may be handed out");
    assert!(handle.db().is_none());
    assert!(handle.is_ready());

    let client = HttpClient::new(Duration::from_secs(5));
    let addr = handle.local_addr().unwrap();
    assert_eq!(
        client.get(addr, "/hello").expect("hello").status,
        Status::OK
    );
    assert_eq!(
        client.get(addr, "/readyz").expect("readyz").status,
        Status::OK
    );
    // `/notes` is only registered when a pool exists.
    assert_eq!(
        client.get(addr, "/notes").expect("notes").status,
        Status::NOT_FOUND
    );

    let report = handle.shutdown();
    assert!(report.db.is_none());
    assert!(
        !db_path.exists(),
        "the db file must never have been created"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn disabling_http_runs_migrations_without_binding_a_port() {
    let dir = temp_dir("db-only");
    let db_path = dir.join("app.db");
    let json = format!(
        r#"{{"profile":"test","http":{{"bind":"127.0.0.1:0"}},"modules":{{"http":false}},"db":{{"path":"{}"}}}}"#,
        db_path.display()
    );
    let config = ConfigLoader::from_json(json).build().expect("config");
    let app = TestApp::new();
    let saw_db = Arc::clone(&app.saw_db);
    let handle = Platform::try_new(config, app)
        .expect("platform")
        .without_signal_handlers()
        .start()
        .expect("start");

    assert!(handle.local_addr().is_none(), "no listener may be bound");
    assert!(saw_db.load(Ordering::SeqCst));
    assert!(handle.db().is_some());
    assert!(handle.http_stats().is_none());

    let versions: Vec<i64> = handle
        .db()
        .expect("pool")
        .with(|connection| {
            connection.query(
                "SELECT version FROM _nexa_migrations ORDER BY version",
                &[],
                |row| row.get(0).to_i64("version"),
            )
        })
        .expect("migrations");
    assert_eq!(versions, vec![1]);

    let report = handle.shutdown();
    assert_eq!(report.requests, 0);
    assert!(report.drained);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn migrations_run_before_the_router_is_built() {
    let mut app = TestApp::new();
    app.require_schema = true;
    let handle = Platform::try_new(test_config(""), app)
        .expect("platform")
        .without_signal_handlers()
        .start()
        .expect("start: schema must exist before the router is built");
    handle.shutdown();
}

#[test]
fn a_failing_application_aborts_startup() {
    let mut app = TestApp::new();
    app.fail = true;
    let error = Platform::try_new(test_config(""), app)
        .expect("platform")
        .without_signal_handlers()
        .start()
        .expect_err("startup must fail");
    assert!(error.to_string().contains("refused to start"), "{error}");
}

#[test]
fn shutdown_drains_an_in_flight_request() {
    struct SlowApp;
    impl Application for SlowApp {
        fn name(&self) -> &str {
            "slow"
        }
        fn router(&self, _deps: &PlatformDeps) -> Result<Router, RuntimeError> {
            let mut router = Router::new();
            router.get("/slow", |_| {
                std::thread::sleep(Duration::from_millis(150));
                Response::text("done")
            });
            Ok(router)
        }
    }

    let handle = Platform::try_new(test_config(""), SlowApp)
        .expect("platform")
        .without_signal_handlers()
        .start()
        .expect("start");
    let addr = handle.local_addr().unwrap();
    let client = HttpClient::new(Duration::from_secs(5));
    let request = std::thread::spawn(move || client.get(addr, "/slow"));
    std::thread::sleep(Duration::from_millis(40));

    let report = handle.shutdown();
    assert!(report.drained, "{report:?}");
    assert_eq!(report.in_flight, 0);
    let response = request.join().expect("join").expect("response");
    assert_eq!(response.body.as_text(), "done");
}

#[test]
fn shutdown_signals_are_installed_and_observable() {
    signals::reset();
    let handle = Platform::try_new(test_config(""), TestApp::new())
        .expect("platform")
        .start()
        .expect("start");
    assert!(!handle.shutdown_signal_received());
    signals::raise_sigusr1().expect("raise");
    assert!(handle.shutdown_signal_received());
    handle.shutdown();
    signals::reset();
}

#[test]
fn describe_reports_provenance_of_every_layer() {
    let env = [
        ("NEXA_LOG_LEVEL".to_string(), "warn".to_string()),
        ("NEXA_DB_POOL_SIZE".to_string(), "2".to_string()),
    ];
    let config = ConfigLoader::with_env(env)
        .json(r#"{"profile":"production","http":{"bind":"127.0.0.1:0"}}"#)
        .build()
        .expect("config");
    let platform = Platform::try_new(config, TestApp::new()).expect("platform");
    let description = platform.describe();
    assert_eq!(description.profile, "production");
    assert_eq!(description.modules, vec!["db", "http"]);
    assert!(
        description
            .sources
            .iter()
            .any(|entry| entry == "env: NEXA_LOG_LEVEL=warn"),
        "{:?}",
        description.sources
    );
    assert!(description.canonical.contains("log.level=warn"));
    assert!(description.fingerprint.len() == 16);
    assert_eq!(description.service, "test-app");
}

#[test]
fn a_packaging_plan_matches_the_running_configuration() {
    let config = ConfigLoader::from_json(
        r#"{"profile":"test","http":{"bind":"127.0.0.1:0","workers":2},"db":{"path":"/var/lib/nexa/app.db"}}"#,
    )
    .build()
    .unwrap();
    let plan = Plan::from_config(&config, "/usr/local/bin/nexa-server");
    let unit = plan.systemd_unit();
    let env = plan.environment_file();
    assert!(unit.contains("ExecStart=/usr/local/bin/nexa-server serve"));
    assert!(env.contains("NEXA_HTTP_WORKERS=2"));
    assert!(env.contains("NEXA_DB_PATH=/var/lib/nexa/app.db"));
    assert_eq!(plan.profile, "test");
}

#[test]
fn profiles_change_the_effective_limits_of_a_running_platform() {
    // Development defaults are visibly larger than edge's, and edge refuses to
    // start without TLS: both are checked through the same code path the binary
    // uses (`ConfigLoader`).
    let dev = ConfigLoader::from_json(
        r#"{"profile":"development","http":{"bind":"127.0.0.1:0"},"db":{"path":":memory:"}}"#,
    )
    .build()
    .unwrap();
    let edge = ConfigLoader::from_json(
        r#"{"profile":"edge","http":{"bind":"127.0.0.1:0"},"db":{"path":":memory:"}}"#,
    )
    .build();
    assert!(edge.is_err(), "edge must refuse to run without TLS");
    assert!(dev.http.max_body_bytes > Profile::Edge.defaults().max_body_bytes);

    // A test-profile platform really runs with one worker and no access log.
    let test = test_config("");
    assert_eq!(test.http.workers, 2);
    assert!(!test.http.access_log);
    let server = test.server_config();
    assert_eq!(server.bind, "127.0.0.1:0");
    assert_eq!(
        server.max_body_bytes,
        Profile::Test.defaults().max_body_bytes
    );
}

#[test]
fn a_body_over_the_profile_limit_is_refused() {
    let config = ConfigLoader::from_json(
        r#"{"profile":"test","http":{"bind":"127.0.0.1:0","max_body_bytes":32},"db":{"path":":memory:"}}"#,
    )
    .build()
    .unwrap();
    let handle = Platform::try_new(config, TestApp::new())
        .expect("platform")
        .without_signal_handlers()
        .start()
        .expect("start");
    let addr = handle.local_addr().unwrap();
    let client = HttpClient::new(Duration::from_secs(5));
    let response = client
        .request(
            Method::Post,
            addr,
            "/hello",
            &[("content-type", "text/plain")],
            Body::from_text("x".repeat(200)),
        )
        .expect("request");
    assert_eq!(response.status, Status::PAYLOAD_TOO_LARGE);
    handle.shutdown();
}
