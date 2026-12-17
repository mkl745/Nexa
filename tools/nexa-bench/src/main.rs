//! `nexa-bench`: the Phase 8H measurement harness.
//!
//! Everything is measured on this machine, with this build, by this process:
//! no external load generator, no published numbers from other hardware.
//!
//! ```text
//! nexa-bench http  [--clients N] [--requests N]   # in-process HTTP server + load
//! nexa-bench db    [--rows N]                     # SQLite insert/select throughput
//! nexa-bench async [--tasks N]                    # async runtime task throughput
//! nexa-bench all                                  # everything, one table
//! ```

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use nexa_async::{AsyncConfig, AsyncRuntime};
use nexa_db::{Connection, DbConfig, Param};
use nexa_http::json::Value;
use nexa_http::{HttpClient, Request, Response, Router, Server, ServerConfig};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Http,
    Db,
    Async,
    All,
}

#[derive(Debug)]
struct Options {
    mode: Mode,
    clients: usize,
    requests: usize,
    rows: usize,
    tasks: usize,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            mode: Mode::All,
            clients: 8,
            requests: 800,
            rows: 5_000,
            tasks: 20_000,
        }
    }
}

fn main() {
    let options = match parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("error: {message}\n\n{USAGE}");
            std::process::exit(2);
        }
    };

    println!("# nexa-bench");
    println!(
        "# cpus={}",
        std::thread::available_parallelism()
            .map(|v| v.get())
            .unwrap_or(0)
    );
    println!(
        "# sqlite={}",
        nexa_db::sqlite_version().unwrap_or_else(|| "unavailable".into())
    );
    println!(
        "# build={}",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );

    if matches!(options.mode, Mode::All | Mode::Http) {
        bench_http(&options);
    }
    if matches!(options.mode, Mode::All | Mode::Db) {
        bench_db(&options);
    }
    if matches!(options.mode, Mode::All | Mode::Async) {
        bench_async(&options);
    }
}

const USAGE: &str = "\
nexa-bench [http|db|async|all] [options]

  --clients N    concurrent clients for the HTTP benchmark (default 8)
  --requests N   requests per client for the HTTP benchmark (default 800)
  --rows N       rows for the database benchmark (default 5000)
  --tasks N      tasks for the async benchmark (default 20000)
";

fn parse(arguments: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut arguments = arguments.peekable();
    let mut mode_set = false;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "http" => {
                options.mode = Mode::Http;
                mode_set = true;
            }
            "db" => {
                options.mode = Mode::Db;
                mode_set = true;
            }
            "async" => {
                options.mode = Mode::Async;
                mode_set = true;
            }
            "all" => {
                options.mode = Mode::All;
                mode_set = true;
            }
            "--clients" | "--requests" | "--rows" | "--tasks" => {
                let value: usize = arguments
                    .next()
                    .ok_or_else(|| format!("{argument} requires a number"))?
                    .parse()
                    .map_err(|_| format!("{argument} expects a number"))?;
                match argument.as_str() {
                    "--clients" => options.clients = value.max(1),
                    "--requests" => options.requests = value.max(1),
                    "--rows" => options.rows = value.max(1),
                    "--tasks" => options.tasks = value.max(1),
                    _ => unreachable!(),
                }
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    if !mode_set {
        options.mode = Mode::All;
    }
    Ok(options)
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn bench_http(options: &Options) {
    let mut router = Router::new();
    router.get("/fast", |_: Request| {
        Response::json(&Value::object([
            ("ok", Value::from(true)),
            ("n", Value::from(1)),
        ]))
    });

    let server = Server::builder(
        ServerConfig::default()
            .with_bind("127.0.0.1:0")
            .with_workers(options.clients.max(2))
            .with_max_connections(1024)
            .with_access_log(false),
    )
    .router(router)
    .build()
    .expect("build server")
    .serve()
    .expect("serve");
    let addr = server.local_addr();

    // Warm up: page faults, DNS-free connect paths, allocator pools.
    let warmup_client = HttpClient::new(Duration::from_secs(5));
    for _ in 0..50 {
        warmup_client.get(addr, "/fast").expect("warmup");
    }

    let by_connection = run_load(addr, options, LoadMode::NewConnectionPerRequest);
    report_http("http new-connection", options, &by_connection);
    let by_keepalive = run_load(addr, options, LoadMode::KeepAlive);
    report_http("http keep-alive", options, &by_keepalive);

    let stats = server.stats();
    println!(
        "# server accepted={} completed={} requests={} in_flight={} bytes_out={}",
        stats.accepted, stats.completed, stats.requests, stats.in_flight, stats.bytes_out
    );
    server.shutdown();
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoadMode {
    NewConnectionPerRequest,
    KeepAlive,
}

struct LoadResult {
    latencies_us: Vec<u64>,
    errors: usize,
    elapsed: Duration,
}

fn run_load(addr: SocketAddr, options: &Options, mode: LoadMode) -> LoadResult {
    let started = Instant::now();
    let errors = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::with_capacity(options.clients);
    for _ in 0..options.clients {
        let errors = Arc::clone(&errors);
        let requests = options.requests;
        handles.push(std::thread::spawn(move || {
            let mut latencies = Vec::with_capacity(requests);
            match mode {
                LoadMode::NewConnectionPerRequest => {
                    let client = HttpClient::new(Duration::from_secs(10));
                    for _ in 0..requests {
                        let started = Instant::now();
                        match client.get(addr, "/fast") {
                            Ok(response) if response.status == nexa_http::Status::OK => {
                                latencies.push(started.elapsed().as_micros() as u64);
                            }
                            _ => {
                                errors.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                }
                LoadMode::KeepAlive => match TcpStream::connect(addr) {
                    Ok(mut stream) => {
                        stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
                        stream.set_nodelay(true).ok();
                        let request = b"GET /fast HTTP/1.1\r\nHost: bench\r\n\r\n";
                        for _ in 0..requests {
                            let started = Instant::now();
                            if stream.write_all(request).is_err() {
                                errors.fetch_add(1, Ordering::Relaxed);
                                break;
                            }
                            match read_response(&mut stream) {
                                Some(response) if response.starts_with("HTTP/1.1 200") => {
                                    latencies.push(started.elapsed().as_micros() as u64);
                                }
                                _ => {
                                    errors.fetch_add(1, Ordering::Relaxed);
                                    break;
                                }
                            }
                        }
                    }
                    Err(_) => {
                        errors.fetch_add(requests, Ordering::Relaxed);
                    }
                },
            }
            latencies
        }));
    }

    let mut latencies_us = Vec::with_capacity(options.clients * options.requests);
    for handle in handles {
        latencies_us.extend(handle.join().expect("client thread"));
    }
    let elapsed = started.elapsed();
    LoadResult {
        latencies_us,
        errors: errors.load(Ordering::Relaxed),
        elapsed,
    }
}

/// Reads exactly one HTTP/1.1 response (head plus `Content-Length` bytes).
fn read_response(stream: &mut TcpStream) -> Option<String> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut head = String::new();
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).ok()?;
        if read == 0 {
            return None;
        }
        let done = line == "\r\n";
        head.push_str(&line);
        if done {
            break;
        }
    }
    let length: usize = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse().ok())
                .flatten()
        })
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).ok()?;
    Some(head)
}

fn percentile(sorted: &[u64], fraction: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let index = ((sorted.len() as f64 - 1.0) * fraction).round() as usize;
    sorted[index.min(sorted.len() - 1)]
}

fn report_http(label: &str, options: &Options, result: &LoadResult) {
    let mut sorted = result.latencies_us.clone();
    sorted.sort_unstable();
    let total = options.clients * options.requests;
    let succeeded = sorted.len();
    let rps = if result.elapsed.as_secs_f64() > 0.0 {
        succeeded as f64 / result.elapsed.as_secs_f64()
    } else {
        0.0
    };
    println!(
        "{label}: requests={total} ok={succeeded} errors={} elapsed_ms={:.0} rps={:.0} \
         p50_us={} p95_us={} p99_us={} max_us={}",
        result.errors,
        result.elapsed.as_secs_f64() * 1000.0,
        rps,
        percentile(&sorted, 0.50),
        percentile(&sorted, 0.95),
        percentile(&sorted, 0.99),
        sorted.last().copied().unwrap_or(0)
    );
}

// ---------------------------------------------------------------------------
// Database
// ---------------------------------------------------------------------------

fn bench_db(options: &Options) {
    let path = std::env::temp_dir().join(format!("nexa-bench-db-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut connection =
        Connection::open(&DbConfig::file(path.to_string_lossy().into_owned())).expect("open db");
    connection
        .execute_batch(
            "CREATE TABLE bench (
                id       INTEGER PRIMARY KEY AUTOINCREMENT,
                title    TEXT NOT NULL,
                priority INTEGER NOT NULL,
                payload  BLOB
             );
             CREATE INDEX bench_priority_idx ON bench (priority);",
        )
        .expect("schema");

    // Inserts inside transactions of 100.
    let started = Instant::now();
    let rows = options.rows;
    let mut inserted = 0usize;
    while inserted < rows {
        let transaction = connection.transaction().expect("begin");
        for _ in 0..100 {
            transaction
                .execute(
                    "INSERT INTO bench (title, priority, payload) VALUES (?1, ?2, ?3)",
                    &[
                        Param::from("bench row with a realistic title"),
                        Param::from((inserted % 6) as i64),
                        Param::from(vec![0u8; 64]),
                    ],
                )
                .expect("insert");
            inserted += 1;
        }
        transaction.commit().expect("commit");
    }
    report_ops("db insert (tx of 100)", rows, started.elapsed());

    // Point lookups.
    let started = Instant::now();
    for id in 1..=rows as i64 {
        let row = connection
            .query_one(
                "SELECT id, title, priority FROM bench WHERE id = ?1",
                &[Param::from(id)],
                |row| row.get(0).to_i64("id"),
            )
            .expect("lookup");
        assert_eq!(row, id);
    }
    report_ops("db point lookup", rows, started.elapsed());

    // Indexed range scans returning 20 rows each.
    let started = Instant::now();
    for priority in 0..6i64 {
        let rows = connection
            .query(
                "SELECT id, title FROM bench WHERE priority = ?1 ORDER BY id LIMIT 20",
                &[Param::from(priority)],
                |row| row.get(0).to_i64("id"),
            )
            .expect("scan");
        assert_eq!(rows.len(), 20);
    }
    report_ops("db indexed scan (limit 20)", 6, started.elapsed());

    // Full-table aggregate.
    let started = Instant::now();
    let total: i64 = connection
        .query_one("SELECT COUNT(*) FROM bench", &[], |row| {
            row.get(0).to_i64("count")
        })
        .expect("count");
    report_ops("db count(*) full scan", total as usize, started.elapsed());

    drop(connection);
    let _ = std::fs::remove_file(&path);
}

fn report_ops(label: &str, operations: usize, elapsed: Duration) {
    let per_second = operations as f64 / elapsed.as_secs_f64().max(f64::MIN_POSITIVE);
    println!(
        "{label}: ops={operations} elapsed_ms={:.0} ops_per_s={:.0}",
        elapsed.as_secs_f64() * 1000.0,
        per_second
    );
}

// ---------------------------------------------------------------------------
// Async runtime
// ---------------------------------------------------------------------------

fn bench_async(options: &Options) {
    let runtime = AsyncRuntime::new(AsyncConfig::default().with_workers(4)).expect("runtime");

    // Task spawn + completion throughput (no timers).
    let completed = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&completed);
    let started = Instant::now();
    let tasks = options.tasks;
    for _ in 0..tasks {
        let counter = Arc::clone(&counter);
        runtime
            .spawn(async move {
                counter.fetch_add(1, Ordering::Relaxed);
            })
            .expect("spawn");
    }
    wait_for(&completed, tasks as u64, Duration::from_secs(30));
    report_ops("async spawn+complete", tasks, started.elapsed());

    // Timed sleeps: the driver must wake every task.
    let completed = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&completed);
    let started = Instant::now();
    let timers = (options.tasks / 4).max(1);
    for _ in 0..timers {
        let counter = Arc::clone(&counter);
        runtime
            .spawn(async move {
                nexa_async::sleep(Duration::from_millis(2)).await;
                counter.fetch_add(1, Ordering::Relaxed);
            })
            .expect("spawn");
    }
    wait_for(&completed, timers as u64, Duration::from_secs(30));
    report_ops("async timer wakeups (2 ms)", timers, started.elapsed());

    let report = runtime.shutdown(Duration::from_secs(5));
    println!(
        "# async shutdown completed={} cancelled={} elapsed_ms={}",
        report.tasks_completed,
        report.tasks_cancelled,
        report.elapsed.as_millis()
    );
}

fn wait_for(counter: &AtomicU64, target: u64, budget: Duration) {
    let deadline = Instant::now() + budget;
    while counter.load(Ordering::Relaxed) < target {
        if Instant::now() >= deadline {
            panic!(
                "only {} of {target} operations completed within {budget:?}",
                counter.load(Ordering::Relaxed)
            );
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
