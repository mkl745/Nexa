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
use nexa_http::{HttpClient, Request, Response, Router, RunningServer, Server, ServerConfig};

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
    /// Server worker threads. Deliberately independent of `clients`: a scaling
    /// curve is only meaningful when the server configuration is held fixed.
    workers: usize,
    /// Timed run length in seconds; `0` means "run `requests` per client".
    seconds: f64,
    /// Sequential warm-up before any measurement.
    warmup_ms: u64,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            mode: Mode::All,
            clients: 8,
            requests: 800,
            rows: 5_000,
            tasks: 20_000,
            workers: 4,
            seconds: 0.0,
            warmup_ms: 300,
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

  --clients N     concurrent clients for the HTTP benchmark (default 8)
  --requests N    requests per client for the HTTP benchmark (default 800)
  --workers N     server worker threads, independent of --clients (default 4)
  --seconds S     timed run length; overrides --requests (default 0 = off)
  --warmup-ms N   sequential warm-up before measuring (default 300)
  --rows N        rows for the database benchmark (default 5000)
  --tasks N       tasks for the async benchmark (default 20000)

Methodology: the server is warmed up, then each mode is measured for either
--seconds or --clients x --requests. While the load runs, the harness samples
`ServerStats` every 5 ms (after a 20 ms ramp-up guard) and reports the peak and
mean `in_flight` of that window, so steady-state concurrency is an observation
rather than a leftover. After the load stops it polls until `in_flight` reaches
0 (up to 3 s) and reports `drain_ms`; the final `in_flight` is therefore not a
race artifact. Runs shorter than 250 ms are flagged as noisy.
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
            "--workers" | "--warmup-ms" => {
                let value: u64 = arguments
                    .next()
                    .ok_or_else(|| format!("{argument} requires a number"))?
                    .parse()
                    .map_err(|_| format!("{argument} expects a number"))?;
                match argument.as_str() {
                    "--workers" => options.workers = (value as usize).max(1),
                    "--warmup-ms" => options.warmup_ms = value,
                    _ => unreachable!(),
                }
            }
            "--seconds" => {
                let value: f64 = arguments
                    .next()
                    .ok_or_else(|| "--seconds requires a number".to_string())?
                    .parse()
                    .map_err(|_| "--seconds expects a number".to_string())?;
                options.seconds = if value > 0.0 { value } else { 0.0 };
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
            .with_workers(options.workers)
            .with_max_connections(1024)
            .with_access_log(false),
    )
    .router(router)
    .build()
    .expect("build server")
    .serve()
    .expect("serve");
    let addr = server.local_addr();

    println!(
        "# http config workers={} clients={} requests={} seconds={} warmup_ms={}",
        options.workers, options.clients, options.requests, options.seconds, options.warmup_ms
    );

    // Warm up: page faults, allocator pools, connection setup. Time-boxed rather
    // than fixed-count so that a short run is warmed proportionally.
    let warmup_started = Instant::now();
    let mut warmup_requests = 0u64;
    let warmup_client = HttpClient::new(Duration::from_secs(5));
    while warmup_started.elapsed() < Duration::from_millis(options.warmup_ms) {
        warmup_client.get(addr, "/fast").expect("warmup");
        warmup_requests += 1;
    }
    println!(
        "# http warmup requests={} elapsed_ms={}",
        warmup_requests,
        warmup_started.elapsed().as_millis()
    );

    for (label, mode) in [
        ("http new-connection", LoadMode::NewConnectionPerRequest),
        ("http keep-alive", LoadMode::KeepAlive),
    ] {
        let result = run_load(&server, addr, options, mode);
        report_http(label, &result);
    }

    // Quiescence: wait for the last connections to be accounted for *before*
    // reading the totals, so `in_flight` is a fact rather than a race.
    let drain_ms = quiesce(&server, Duration::from_secs(3));
    let stats = server.stats();
    println!(
        "# server accepted={} completed={} rejected={} requests={} in_flight={} drain_ms={} bytes_out={}",
        stats.accepted,
        stats.completed,
        stats.rejected,
        stats.requests,
        stats.in_flight,
        drain_ms,
        stats.bytes_out
    );
    if stats.in_flight != 0 {
        println!(
            "WARN in_flight={} after {drain_ms} ms of quiescence: connections leaked or drain too slow",
            stats.in_flight
        );
    }
    server.shutdown();
}

/// Polls until the server reports no in-flight connection, or the budget expires.
/// Returns the elapsed milliseconds.
fn quiesce(server: &RunningServer, budget: Duration) -> u128 {
    let started = Instant::now();
    loop {
        if server.stats().in_flight == 0 || started.elapsed() >= budget {
            return started.elapsed().as_millis();
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoadMode {
    NewConnectionPerRequest,
    KeepAlive,
}

struct LoadResult {
    latencies_us: Vec<u64>,
    errors: usize,
    attempted: usize,
    /// Keep-alive connections re-opened because the server closed the previous
    /// one (`max_requests_per_connection`, default 1000).
    reconnects: usize,
    elapsed: Duration,
    /// Peak `ServerStats::in_flight` observed while the load was running.
    peak_in_flight: u64,
    /// Mean `ServerStats::in_flight` over the sampled window.
    mean_in_flight: f64,
    /// Number of samples taken in the window (`0` for runs too short to sample).
    samples: u64,
}

/// Runs the load and samples the server while it runs.
///
/// Sampling happens on the main thread between `spawn` and `join`, so no server
/// handle is shared across threads. The first 20 ms are skipped: that is the
/// ramp-up ramp (thread creation, TCP handshakes), not steady state.
fn run_load(
    server: &RunningServer,
    addr: SocketAddr,
    options: &Options,
    mode: LoadMode,
) -> LoadResult {
    let started = Instant::now();
    let deadline =
        (options.seconds > 0.0).then(|| started + Duration::from_secs_f64(options.seconds));
    let errors = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::with_capacity(options.clients);

    for _ in 0..options.clients {
        let errors = Arc::clone(&errors);
        let requests = options.requests;
        handles.push(std::thread::spawn(move || {
            let mut latencies = Vec::with_capacity(requests);
            let mut attempted = 0usize;
            let mut reconnects = 0usize;
            let keep_going = |attempted: usize| -> bool {
                match deadline {
                    Some(deadline) => Instant::now() < deadline,
                    None => attempted < requests,
                }
            };
            match mode {
                LoadMode::NewConnectionPerRequest => {
                    let client = HttpClient::new(Duration::from_secs(10));
                    while keep_going(attempted) {
                        attempted += 1;
                        let request_started = Instant::now();
                        match client.get(addr, "/fast") {
                            Ok(response) if response.status == nexa_http::Status::OK => {
                                latencies.push(request_started.elapsed().as_micros() as u64);
                            }
                            _ => {
                                errors.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                }
                LoadMode::KeepAlive => {
                    // The server closes a connection after
                    // `max_requests_per_connection` (default 1000), so a timed run
                    // must reconnect instead of counting a closed connection as an
                    // error and stopping early.
                    let mut stream = connect(addr);
                    if stream.is_some() {
                        reconnects += 1;
                    }
                    while keep_going(attempted) {
                        let Some(connection) = stream.as_mut() else {
                            // A closed connection is a normal event (per-connection
                            // cap), not an error: reconnect and carry on.
                            if !keep_going(attempted) {
                                break;
                            }
                            stream = connect(addr);
                            if stream.is_some() {
                                reconnects += 1;
                            } else {
                                errors.fetch_add(1, Ordering::Relaxed);
                            }
                            continue;
                        };
                        connection
                            .set_read_timeout(Some(Duration::from_secs(10)))
                            .ok();
                        connection.set_nodelay(true).ok();
                        let request_started = Instant::now();
                        let request = b"GET /fast HTTP/1.1\r\nHost: bench\r\n\r\n";
                        if connection.write_all(request).is_err() {
                            stream = None;
                            continue;
                        }
                        attempted += 1;
                        match read_response(connection) {
                            Some(response) if response.starts_with("HTTP/1.1 200") => {
                                latencies.push(request_started.elapsed().as_micros() as u64);
                                // The server signals its per-connection cap with
                                // `Connection: close`; honour it instead of writing
                                // a request into a half-closed socket.
                                if response.to_ascii_lowercase().contains("connection: close") {
                                    stream = None;
                                }
                            }
                            _ => {
                                // Either a real error or the server's per-connection
                                // request cap; reconnect and keep the run going.
                                stream = None;
                            }
                        }
                    }
                }
            }
            (latencies, attempted, reconnects)
        }));
    }

    // Steady-state sampling while the client threads run.
    let mut peak_in_flight = 0u64;
    let mut sum_in_flight = 0u64;
    let mut samples = 0u64;
    loop {
        if handles.iter().all(std::thread::JoinHandle::is_finished) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        if started.elapsed() < Duration::from_millis(20) {
            continue;
        }
        let in_flight = server.stats().in_flight;
        peak_in_flight = peak_in_flight.max(in_flight);
        sum_in_flight += in_flight;
        samples += 1;
    }

    let mut latencies_us = Vec::with_capacity(options.clients * options.requests);
    let mut attempted = 0usize;
    let mut reconnects = 0usize;
    for handle in handles {
        let (latencies, count, opened) = handle.join().expect("client thread");
        latencies_us.extend(latencies);
        attempted += count;
        reconnects += opened;
    }
    let elapsed = started.elapsed();
    LoadResult {
        latencies_us,
        errors: errors.load(Ordering::Relaxed),
        attempted,
        reconnects,
        elapsed,
        peak_in_flight,
        mean_in_flight: if samples == 0 {
            0.0
        } else {
            sum_in_flight as f64 / samples as f64
        },
        samples,
    }
}

fn connect(addr: SocketAddr) -> Option<TcpStream> {
    let stream = TcpStream::connect(addr).ok()?;
    stream.set_nodelay(true).ok();
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
    Some(stream)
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

fn report_http(label: &str, result: &LoadResult) {
    let mut sorted = result.latencies_us.clone();
    sorted.sort_unstable();
    let succeeded = sorted.len();
    let rps = if result.elapsed.as_secs_f64() > 0.0 {
        succeeded as f64 / result.elapsed.as_secs_f64()
    } else {
        0.0
    };
    println!(
        "{label}: requests={} ok={succeeded} errors={} reconnects={} elapsed_ms={:.0} rps={:.0} \
         p50_us={} p95_us={} p99_us={} max_us={} \
         in_flight_peak={} in_flight_mean={:.1} samples={}",
        result.attempted,
        result.errors,
        result.reconnects,
        result.elapsed.as_secs_f64() * 1000.0,
        rps,
        percentile(&sorted, 0.50),
        percentile(&sorted, 0.95),
        percentile(&sorted, 0.99),
        sorted.last().copied().unwrap_or(0),
        result.peak_in_flight,
        result.mean_in_flight,
        result.samples
    );
    if result.elapsed < Duration::from_millis(250) {
        println!(
            "# note: {label} ran for {:.0} ms, below the 250 ms window; use --seconds 2 for stable numbers",
            result.elapsed.as_secs_f64() * 1000.0
        );
    }
    if result.samples == 0 {
        println!(
            "# note: {label} finished inside the 20 ms ramp-up guard; steady-state sampling had no samples"
        );
    }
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
