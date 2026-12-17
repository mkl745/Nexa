//! End-to-end tests of the sample service: a real process, real sockets, real
//! SQLite file, real shutdown signal.

use std::io::{BufRead, BufReader, Read};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nexa_http::{Body, HttpClient, Method, Status, Value};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_nexa-server")
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nexa-server-{label}-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("temp dir");
        TempDir { path }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    fn join(&self, name: &str) -> String {
        self.file(name).to_string_lossy().into_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn write_config(dir: &Path, db: &str, extra: &str) -> PathBuf {
    let path = dir.join("nexa.json");
    let json = format!(
        r#"{{
  "profile": "test",
  "http": {{ "bind": "127.0.0.1:0", "workers": 2, "shutdown_ms": 2000 }},
  "db": {{ "path": "{db}", "pool_size": 3 }},
  "log": {{ "level": "info", "format": "text" }}
  {extra}
}}"#
    );
    std::fs::write(&path, json).expect("write config");
    path
}

struct Server {
    child: Child,
    addr: SocketAddr,
    client: HttpClient,
    stderr: Arc<Mutex<String>>,
    stdout: Vec<String>,
    reader: Option<BufReader<std::process::ChildStdout>>,
}

impl Server {
    fn start(config: &Path) -> Server {
        let mut child = Command::new(binary())
            .arg("serve")
            .arg("--config")
            .arg(config)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn server");

        let stderr = Arc::new(Mutex::new(String::new()));
        if let Some(stream) = child.stderr.take() {
            let sink = Arc::clone(&stderr);
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                while let Ok(read) = reader.read_line(&mut line) {
                    if read == 0 {
                        break;
                    }
                    if let Ok(mut guard) = sink.lock() {
                        guard.push_str(&line);
                    }
                    line.clear();
                }
            });
        }

        let stdout = child.stdout.take().expect("stdout");
        let mut reader = BufReader::new(stdout);
        let mut lines = Vec::new();
        let mut addr = None;
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            let mut line = String::new();
            let read = reader.read_line(&mut line).expect("read stdout");
            if read == 0 {
                break;
            }
            let trimmed = line.trim().to_string();
            if let Some(rest) = trimmed.strip_prefix("listening ") {
                let host_port = rest.split(' ').next().unwrap_or("");
                addr = host_port.parse::<SocketAddr>().ok();
            }
            lines.push(trimmed);
            if addr.is_some() && lines.iter().any(|line| line.starts_with("self_check")) {
                break;
            }
        }

        let addr = addr.expect("the server must print its listening address");
        Server {
            child,
            addr,
            client: HttpClient::new(Duration::from_secs(5)),
            stderr,
            stdout: lines,
            reader: Some(reader),
        }
    }

    fn get(&self, path: &str) -> nexa_http::Response {
        self.client.get(self.addr, path).expect("GET")
    }

    fn post(&self, path: &str, json: &str) -> nexa_http::Response {
        self.client.post_json(self.addr, path, json).expect("POST")
    }

    fn put(&self, path: &str, json: &str) -> nexa_http::Response {
        self.client.put_json(self.addr, path, json).expect("PUT")
    }

    fn delete(&self, path: &str) -> nexa_http::Response {
        self.client.delete(self.addr, path).expect("DELETE")
    }

    fn stderr(&self) -> String {
        self.stderr
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Sends `SIGTERM` and waits for a clean exit.
    fn shutdown(mut self) -> (ExitStatus, String, Vec<String>) {
        nexa_platform::signals::send_signal(self.child.id(), nexa_platform::signals::SIGTERM)
            .expect("send SIGTERM");
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match self.child.try_wait().expect("try_wait") {
                Some(status) => {
                    let stderr = self.stderr();
                    let mut stdout = std::mem::take(&mut self.stdout);
                    if let Some(mut reader) = self.reader.take() {
                        let mut rest = String::new();
                        let _ = reader.read_to_string(&mut rest);
                        stdout.extend(rest.lines().map(|line| line.trim().to_string()));
                    }
                    return (status, stderr, stdout);
                }
                None if Instant::now() >= deadline => {
                    let _ = self.child.kill();
                    panic!(
                        "server did not exit within 15s of SIGTERM; stderr:\n{}",
                        self.stderr()
                    );
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn the_service_serves_notes_end_to_end_and_stops_cleanly() {
    let dir = TempDir::new("e2e");
    let db_path = dir.join("notes.db");
    let config = write_config(&dir.path, &db_path, "");
    let server = Server::start(&config);

    assert_eq!(server.get("/healthz").status, Status::OK);
    let ready = server.get("/readyz");
    assert_eq!(
        ready.status,
        Status::OK,
        "readyz body: {}",
        ready.body.as_text()
    );

    // Index advertises its endpoints.
    let index = server.get("/");
    assert_eq!(index.status, Status::OK);
    let endpoints = Value::parse(&index.body.as_text()).unwrap();
    assert!(
        endpoints
            .get("endpoints")
            .and_then(Value::as_array)
            .is_some()
    );

    // Create.
    let created = server.post(
        "/api/notes",
        r#"{"title":"buy milk","body":"2 litres","priority":2}"#,
    );
    assert_eq!(created.status, Status::CREATED);
    assert_eq!(created.headers.get("location"), Some("/api/notes/1"));
    let note = Value::parse(&created.body.as_text()).unwrap();
    let id = note.get("id").and_then(Value::as_i64).expect("id");
    assert_eq!(note.get("version").and_then(Value::as_i64), Some(1));

    // Read.
    let fetched = server.get(&format!("/api/notes/{id}"));
    assert_eq!(fetched.status, Status::OK);
    assert_eq!(
        Value::parse(&fetched.body.as_text())
            .unwrap()
            .get("title")
            .and_then(Value::as_str),
        Some("buy milk")
    );

    // Update with the correct version.
    let updated = server.put(
        &format!("/api/notes/{id}"),
        r#"{"title":"buy oat milk","body":"2 litres","priority":3,"version":1}"#,
    );
    assert_eq!(updated.status, Status::OK);
    let updated_body = Value::parse(&updated.body.as_text()).unwrap();
    assert_eq!(updated_body.get("version").and_then(Value::as_i64), Some(2));
    assert_eq!(
        updated_body.get("priority").and_then(Value::as_i64),
        Some(3)
    );

    // Stale version is a conflict, and the current state comes back.
    let conflict = server.put(
        &format!("/api/notes/{id}"),
        r#"{"title":"stale","body":"","priority":0,"version":1}"#,
    );
    assert_eq!(conflict.status, Status::CONFLICT);
    let conflict_body = Value::parse(&conflict.body.as_text()).unwrap();
    assert_eq!(
        conflict_body.get("code").and_then(Value::as_str),
        Some("version_conflict")
    );
    assert_eq!(
        conflict_body
            .get("current")
            .and_then(|current| current.get("version"))
            .and_then(Value::as_i64),
        Some(2)
    );

    // Validation and not-found shapes.
    let invalid = server.post("/api/notes", r#"{"title":"  "}"#);
    assert_eq!(invalid.status, Status::UNPROCESSABLE_ENTITY);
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
    let missing = server.get("/api/notes/9999");
    assert_eq!(missing.status, Status::NOT_FOUND);
    let bad_json = server.post("/api/notes", "{oops}");
    assert_eq!(bad_json.status, Status::BAD_REQUEST);
    let wrong_method = server
        .client
        .request(
            Method::Patch,
            server.addr,
            &format!("/api/notes/{id}"),
            &[],
            Body::empty(),
        )
        .unwrap();
    assert_eq!(wrong_method.status, Status::METHOD_NOT_ALLOWED);

    // Search + pagination.
    for index in 0..3 {
        let response = server.post(
            "/api/notes",
            &format!(r#"{{"title":"extra {index}","priority":1}}"#),
        );
        assert_eq!(response.status, Status::CREATED);
    }
    let page = server.get("/api/notes?limit=2&offset=0");
    let page_body = Value::parse(&page.body.as_text()).unwrap();
    assert_eq!(
        page_body
            .get("items")
            .and_then(Value::as_array)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(page_body.get("total").and_then(Value::as_i64), Some(4));
    let search = server.get("/api/notes?q=oat");
    let search_body = Value::parse(&search.body.as_text()).unwrap();
    assert_eq!(search_body.get("total").and_then(Value::as_i64), Some(1));
    let bad_page = server.get("/api/notes?limit=0");
    assert_eq!(bad_page.status, Status::UNPROCESSABLE_ENTITY);

    // Audit trail and stats.
    let audit = server.get(&format!("/api/notes/{id}/audit"));
    let audit_body = Value::parse(&audit.body.as_text()).unwrap();
    let actions: Vec<String> = audit_body
        .get("items")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .filter_map(|item| item.get("action").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    assert_eq!(actions, vec!["updated".to_string(), "created".to_string()]);

    let stats = server.get("/api/stats");
    let stats_body = Value::parse(&stats.body.as_text()).unwrap();
    assert_eq!(stats_body.get("notes").and_then(Value::as_i64), Some(4));
    assert_eq!(
        stats_body.get("audit_entries").and_then(Value::as_i64),
        Some(5)
    );
    assert!(
        stats_body
            .get("pool_in_use")
            .and_then(Value::as_i64)
            .is_some()
    );

    // The async handler really overlaps its two sleeps.
    let ping = server.get("/api/async/ping");
    assert_eq!(ping.status, Status::OK);
    let ping_body = Value::parse(&ping.body.as_text()).unwrap();
    assert_eq!(
        ping_body.get("engine").and_then(Value::as_str),
        Some("nexa-async")
    );
    let elapsed = ping_body
        .get("elapsed_ms")
        .and_then(Value::as_i64)
        .unwrap_or(99);
    assert!(
        elapsed < 20,
        "two 5 ms sleeps should not be sequential ({elapsed} ms)"
    );

    // Delete.
    assert_eq!(
        server.delete(&format!("/api/notes/{id}")).status,
        Status::NO_CONTENT
    );
    assert_eq!(
        server.get(&format!("/api/notes/{id}")).status,
        Status::NOT_FOUND
    );

    // Graceful stop.
    let (status, stderr, stdout) = server.shutdown();
    assert!(
        status.success(),
        "exit status: {status:?}\nstderr:\n{stderr}"
    );
    assert!(stderr.contains("platform_stopped"), "stderr:\n{stderr}");
    assert!(
        stdout.iter().any(|line| line.starts_with("stopped ")),
        "stdout: {stdout:?}"
    );
    assert!(stderr.contains("drained=true"), "stderr:\n{stderr}");

    // The data really is in the file: reopen it with the adapter.
    let connection = nexa_db::Connection::open(&nexa_db::DbConfig::read_only(db_path.clone()))
        .expect("reopen database");
    let remaining: i64 = connection
        .query_one("SELECT COUNT(*) FROM notes", &[], |row| {
            row.get(0).to_i64("total")
        })
        .expect("count");
    assert_eq!(remaining, 3, "three notes must have survived the shutdown");
    let versions: i64 = connection
        .query_one("SELECT COUNT(*) FROM _nexa_migrations", &[], |row| {
            row.get(0).to_i64("n")
        })
        .expect("migrations");
    assert_eq!(versions, 2);
}

#[test]
fn concurrent_clients_are_serialised_by_the_pool() {
    let dir = TempDir::new("concurrent");
    let db_path = dir.join("notes.db");
    let config = write_config(&dir.path, &db_path, "");
    let server = Server::start(&config);
    let addr = server.addr;

    let mut handles = Vec::new();
    for worker in 0..4 {
        handles.push(std::thread::spawn(move || {
            let client = HttpClient::new(Duration::from_secs(10));
            let mut created = 0;
            for index in 0..10 {
                let response = client
                    .post_json(
                        addr,
                        "/api/notes",
                        &format!(r#"{{"title":"w{worker}-{index}","priority":1}}"#),
                    )
                    .expect("post");
                if response.status == Status::CREATED {
                    created += 1;
                }
            }
            created
        }));
    }
    let total: i32 = handles
        .into_iter()
        .map(|handle| handle.join().expect("worker"))
        .sum();
    assert_eq!(total, 40, "every write must succeed");

    let stats = server.get("/api/stats");
    let body = Value::parse(&stats.body.as_text()).unwrap();
    assert_eq!(body.get("notes").and_then(Value::as_i64), Some(40));
    // The pool never exceeded its size, and nothing timed out.
    assert!(
        body.get("pool_opened")
            .and_then(Value::as_i64)
            .unwrap_or(99)
            <= 3
    );

    let (status, stderr, _) = server.shutdown();
    assert!(status.success(), "{status:?}\n{stderr}");
}

#[test]
fn migrations_can_run_without_binding_a_port() {
    let dir = TempDir::new("migrate");
    let db_path = dir.join("migrate.db");
    let config = write_config(&dir.path, &db_path, "");

    let output = Command::new(binary())
        .arg("migrate")
        .arg("--config")
        .arg(&config)
        .output()
        .expect("run migrate");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("migrations applied"), "stdout: {stdout}");

    let connection =
        nexa_db::Connection::open(&nexa_db::DbConfig::read_only(db_path.clone())).unwrap();
    let tables: Vec<String> = connection
        .query(
            "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name",
            &[],
            |row| row.get(0).to_text("name").map(str::to_string),
        )
        .unwrap();
    assert!(tables.contains(&"notes".to_string()), "{tables:?}");
    assert!(tables.contains(&"audit_log".to_string()), "{tables:?}");

    // Running it again is a no-op (idempotent migrations).
    let second = Command::new(binary())
        .arg("migrate")
        .arg("--config")
        .arg(&config)
        .output()
        .expect("run migrate again");
    assert!(second.status.success());
}

#[test]
fn check_config_and_pack_commands_work_on_the_shipped_profiles() {
    let dir = TempDir::new("cli");
    let db = dir.join("cli.db");

    let check = Command::new(binary())
        .args([
            "check-config",
            "--profile",
            "production",
            "--bind",
            "127.0.0.1:8080",
            "--db",
        ])
        .arg(&db)
        .output()
        .expect("check-config");
    assert!(
        check.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&check.stderr)
    );
    let stdout = String::from_utf8_lossy(&check.stdout);
    assert!(stdout.contains("profile: production"), "{stdout}");
    assert!(stdout.contains("modules: db, http"), "{stdout}");
    assert!(stdout.contains("fingerprint: "), "{stdout}");

    let out = dir.file("pack");
    let pack = Command::new(binary())
        .args([
            "pack",
            "--profile",
            "production",
            "--bind",
            "127.0.0.1:8080",
            "--out",
        ])
        .arg(&out)
        .arg("--binary")
        .arg("/usr/local/bin/nexa-server")
        .output()
        .expect("pack");
    assert!(
        pack.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&pack.stderr)
    );
    let unit = std::fs::read_to_string(out.join("nexa.service")).expect("unit file");
    assert!(unit.contains("ExecStart=/usr/local/bin/nexa-server serve"));
    let env = std::fs::read_to_string(out.join("nexa.env")).expect("env file");
    assert!(env.contains("NEXA_PROFILE=production"));
}

#[test]
fn the_shipped_configuration_files_are_valid() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("config");
    for name in ["development.json", "production.json"] {
        let output = Command::new(binary())
            .args(["check-config", "--config"])
            .arg(root.join(name))
            .output()
            .expect("check-config");
        assert!(
            output.status.success(),
            "{name} must validate: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("fingerprint: "), "{name}: {stdout}");
    }
}

#[test]
fn invalid_configuration_fails_fast_with_a_clear_message() {
    let dir = TempDir::new("bad-config");
    let path = dir.join("bad.json");
    std::fs::write(&path, r#"{"http":{"worker":2}}"#).unwrap();
    let output = Command::new(binary())
        .args(["serve", "--config"])
        .arg(&path)
        .output()
        .expect("run");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("unknown configuration key `http.worker`"),
        "{stderr}"
    );
}

#[test]
fn the_edge_profile_refuses_to_start_without_tls() {
    let dir = TempDir::new("edge");
    let output = Command::new(binary())
        .args([
            "serve",
            "--profile",
            "edge",
            "--bind",
            "127.0.0.1:0",
            "--db",
            ":memory:",
        ])
        .output()
        .expect("run");
    assert!(!output.status.success(), "edge must not start without TLS");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("requires TLS"), "{stderr}");
    let _ = dir;
}
