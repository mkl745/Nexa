//! Stage L3 Nexa Studio integration & security regression suite
//! (`LSP_DEBUGGER_PROFILER.md §3.4`, `STUDIO.md`, `ADR-0031`, `ADR-0045`).

use std::fs;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn nexa_bin() -> &'static str {
    env!("CARGO_BIN_EXE_nexa")
}

fn tmp_dir(tag: &str) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("nexa_studio_l3_{tag}_{}_{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_app(dir: &Path) -> PathBuf {
    let app = dir.join("app.nx");
    fs::write(
        &app,
        r#"use ui::State;

pub component Counter() {
    state n = 1
    view {
        Column {
            Text(text: "stage-l3")
            Text(text: n.get())
        }
    }
}
"#,
    )
    .unwrap();
    app
}

#[test]
fn studio_l3_empty_recovery_history_is_honest_and_editor_panel_shows_live_lsp_matrix() {
    let dir = tmp_dir("empty");
    let app = write_app(&dir);
    let out = dir.join("out");

    let r = Command::new(nexa_bin())
        .current_dir(&dir)
        .args([
            "studio",
            app.to_str().unwrap(),
            "--component",
            "Counter",
            "-o",
        ])
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&r.stderr)
    );

    let html = fs::read_to_string(out.join("studio.html")).unwrap();
    let json = fs::read_to_string(out.join("studio.json")).unwrap();

    // Honest empty recovery state (no fabricated entries).
    assert!(html.contains("No NACR recovery audit log found"));
    assert!(html.contains("fabricates none"));
    assert!(json.contains("\"schema\":\"nexa.studio.recovery/v1\""));
    assert!(json.contains("\"audit_present\":false"));
    assert!(json.contains("\"count\":0"));

    // Real Stage L1+L2 LSP capability matrix projected from nexa-lsp.
    assert!(html.contains("nexa lsp --root"));
    assert!(html.contains("textDocument/publishDiagnostics"));
    assert!(html.contains("textDocument/completion"));
    assert!(html.contains("textDocument/codeAction"));
    assert!(html.contains("dapServer (false"));
    assert!(html.contains("OQ-UI-22 and OQ-PRV-02 remain OPEN"));
    assert!(json.contains("\"schema\":\"nexa.studio.lsp/v1\""));
    assert!(json.contains("\"read_only_studio_boundary\":true"));
    assert!(json.contains("\"dap_server\":false"));

    // Mode labelling preserved on all 12 sections (ADR-0031) and script-free CSP intact.
    assert!(html.matches("SIMULATED PREVIEW").count() >= 12);
    assert!(!html.contains("<script"));
    assert!(html.contains("Content-Security-Policy"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn studio_l3_reads_real_nacr_audit_log_and_escapes_hostile_audit_fields() {
    let dir = tmp_dir("real_audit");
    let app = write_app(&dir);

    // Produce a REAL NACR Stage E audit record via `nexa check --repair=syntax`
    // on a real syntax error (missing `)` on `let x = (1 + 2`)!
    let broken = dir.join("broken.nx");
    fs::write(
        &broken,
        "fn main() -> I32 {\n    let x: I32 = (1 + 2)\n    x\n",
    )
    .unwrap();
    let rep = Command::new(nexa_bin())
        .current_dir(&dir)
        .args(["check", "--repair=syntax", broken.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        rep.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&rep.stderr)
    );
    assert!(
        dir.join(".nexa/agent-tx/audit.jsonl").is_file(),
        "real NACR repair must create .nexa/agent-tx/audit.jsonl"
    );

    // Append a valid schema-conforming audit record containing hostile XSS payload
    // to prove strict HTML escaping of untrusted audit fields in Stage L3.
    let store = nexa_recovery::TxStore::open(&dir).unwrap();
    let hostile_rec = nexa_recovery::AuditRecordV1 {
        schema: nexa_recovery::AUDIT_SCHEMA_V1.to_string(),
        tx_id: "tx-20261224-9999".to_string(),
        timestamp_epoch: 1_797_523_200,
        compiler_version: "0.1.0".to_string(),
        trigger: "hostile <b onclick=alert(1)>trig</b>".to_string(),
        stage: nexa_recovery::RecoveryStage::E,
        tier: "T1".to_string(),
        confidence: 1.0,
        reason: "fixed <script>alert('xss')</script> bug".to_string(),
        affected_symbols: vec!["main".to_string()],
        changes: vec![nexa_recovery::FileChange {
            path: "<img src=x onerror=alert(2)>.nx".to_string(),
            preimage_sha256: "sha256:aaa".to_string(),
            postimage_sha256: "sha256:bbb".to_string(),
            snapshot_path: ".nexa/agent-tx/snapshots/aaa.snap".to_string(),
            unified_diff: "@@ -1 +1 @@".to_string(),
        }],
        diagnostics_before: vec![],
        diagnostics_after: vec![],
        diagnostics_introduced: vec![],
        tests_executed: vec![],
        test_outcomes: nexa_recovery::TestOutcomeSummary {
            passed: 0,
            failed: 0,
            skipped: 0,
        },
        user_approval_status: nexa_recovery::UserApprovalStatus::AutoT1OptIn,
        inverse_operation: None,
        rollback_state: nexa_recovery::RollbackState::NotRolledBack,
    };
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(store.audit_path())
        .unwrap();
    writeln!(f, "{}", hostile_rec.to_jsonl_line()).unwrap();

    let out1 = dir.join("out1");
    let out2 = dir.join("out2");
    for out in [&out1, &out2] {
        let r = Command::new(nexa_bin())
            .current_dir(&dir)
            .args([
                "studio",
                app.to_str().unwrap(),
                "--component",
                "Counter",
                "-o",
            ])
            .arg(out)
            .output()
            .unwrap();
        assert!(
            r.status.success(),
            "stderr={}",
            String::from_utf8_lossy(&r.stderr)
        );
    }

    // Determinism across runs.
    for name in [
        "studio.html",
        "studio.json",
        "frame.svg",
        "frame.txt",
        "style.css",
    ] {
        assert_eq!(
            fs::read(out1.join(name)).unwrap(),
            fs::read(out2.join(name)).unwrap(),
            "{name} must be byte-identical"
        );
    }

    let html = fs::read_to_string(out1.join("studio.html")).unwrap();
    let json = fs::read_to_string(out1.join("studio.json")).unwrap();

    // Both the real NACR repair tx AND the hostile tx appear cleanly.
    assert!(html.contains("Recorded NACR transactions:"));
    assert!(html.contains("tx-20261224-9999"));
    assert!(
        html.contains("fixed &lt;script&gt;alert(&#39;xss&#39;)&lt;/script&gt; bug")
            || html.contains("fixed &lt;script&gt;alert('xss')&lt;/script&gt; bug")
    );
    // Zero unescaped XSS injection.
    assert!(
        !html.contains("<script"),
        "untrusted audit reason must not inject <script>"
    );
    assert!(
        !html.contains("<img"),
        "untrusted audit path must not inject <img>"
    );
    assert!(
        !html.contains("<b onclick"),
        "untrusted trigger must not inject onclick"
    );

    assert!(json.contains("\"audit_present\":true"));
    assert!(json.contains("\"schema\":\"nexa.studio.recovery/v1\""));
    assert!(json.contains("tx-20261224-9999"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn studio_l3_serve_enforces_localhost_token_csp_and_token_secrecy() {
    let dir = tmp_dir("serve_sec");
    let app = write_app(&dir);
    let out = dir.join("out");

    let mut child = Command::new(nexa_bin())
        .current_dir(&dir)
        .args([
            "studio",
            app.to_str().unwrap(),
            "--component",
            "Counter",
            "--serve",
            "--port",
            "0",
            "-o",
        ])
        .arg(&out)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    // Take stderr first, then arm the kill guard: the server must die on every
    // exit path (a panic used to leak a live listener and could disturb later
    // tests in this binary).
    let mut stderr = child.stderr.take().unwrap();
    let _guard = KillOnDrop(&mut child);

    // Read stderr line: `nexa: studio: http://127.0.0.1:<port>/?token=<tok> ...`
    // `read_studio_url_line` only accepts a **complete** line (see the flake
    // fix and its unit test at the bottom of this file).
    let (url_line, stderr_snapshot) = read_studio_url_line(
        &mut stderr,
        std::time::Instant::now() + Duration::from_secs(10),
    );
    let rest = url_line
        .split("http://127.0.0.1:")
        .nth(1)
        .unwrap_or_else(|| {
            panic!("no URL in studio stderr: {stderr_snapshot}");
        });
    let port_str = rest.split('/').next().unwrap_or_else(|| {
        panic!("malformed studio URL line {url_line:?}; stderr={stderr_snapshot}");
    });
    let port: u16 = port_str.parse().unwrap_or_else(|_| {
        panic!("non-numeric studio port {port_str:?}; stderr={stderr_snapshot}")
    });
    let token = rest
        .split("token=")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_string();
    assert!(!token.is_empty());

    // Verify token NEVER leaked into ANY written Studio bundle document.
    for name in [
        "studio.html",
        "studio.json",
        "frame.svg",
        "frame.txt",
        "style.css",
    ] {
        let body = fs::read_to_string(out.join(name)).unwrap();
        assert!(
            !body.contains(&token),
            "session token MUST NOT appear in {name}"
        );
    }

    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    // Unauthenticated GET / -> 401.
    let (status, _) = http_get(addr, "/", &[]);
    assert_eq!(status, 401, "missing token must return 401");

    // Authenticated GET /studio.html -> 200 + strict CSP + no token in body.
    let (status, resp) = http_get(
        addr,
        "/studio.html",
        &[format!("Authorization: Bearer {token}")],
    );
    assert_eq!(status, 200);
    assert!(resp.contains(
        "Content-Security-Policy: default-src 'self'; script-src 'self'; object-src 'none'"
    ));
    let body = resp.split("\r\n\r\n").nth(1).unwrap_or("");
    assert!(!body.contains(&token));

    // Traversal -> 404.
    let (status, _) = http_get(
        addr,
        "/../etc/passwd",
        &[format!("Authorization: Bearer {token}")],
    );
    assert_eq!(status, 404);

    let _ = fs::remove_dir_all(&dir);
}

struct KillOnDrop<'a>(&'a mut std::process::Child);
impl Drop for KillOnDrop<'_> {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn http_get(addr: SocketAddr, target: &str, headers: &[String]) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).unwrap();
    let mut req = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n");
    for h in headers {
        req.push_str(h);
        req.push_str("\r\n");
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).unwrap();
    let mut resp = Vec::new();
    stream.read_to_end(&mut resp).unwrap();
    let text = String::from_utf8_lossy(&resp).to_string();
    let status: u16 = text.split(' ').nth(1).unwrap_or("0").parse().unwrap_or(0);
    (status, text)
}

// ---------------------------------------------------------------------------
// Flake fix (Phase 12D): wait for a *complete* stderr line.
//
// 12C recorded this test as flaky. The root cause was test-side, not product
// side: the wait loop accepted the first buffer that merely *contained*
// `http://127.0.0.1:` — a pipe read can stop mid-line, so `port` was parsed
// from a truncated string (`""`/`"432"` instead of `"43210"`) and the
// `unwrap()` panicked. The loop also spun forever if the child exited without
// printing a URL (`read` returning `Ok(0)` was treated as "read again").
//
// The fix waits for a newline-terminated line carrying both a numeric port and
// a non-empty token, treats EOF as a hard failure with the captured stderr, and
// retries on `Interrupted`. No assertion was weakened.
// ---------------------------------------------------------------------------

/// True when `line` is a complete `nexa: studio: http://127.0.0.1:<port>/?token=<tok>`
/// announcement with a numeric port and a non-empty token.
fn is_complete_studio_url_line(line: &str) -> bool {
    let Some(rest) = line.split("http://127.0.0.1:").nth(1) else {
        return false;
    };
    let Some(port_str) = rest.split('/').next() else {
        return false;
    };
    if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if port_str.parse::<u16>().is_err() {
        return false;
    }
    rest.split("token=")
        .nth(1)
        .and_then(|tail| tail.split_whitespace().next())
        .is_some_and(|token| !token.is_empty())
}

/// Reads `reader` until a complete studio URL line appears (or the deadline
/// expires, or the stream ends). Returns the line plus the stderr text seen.
fn read_studio_url_line(reader: &mut impl Read, deadline: std::time::Instant) -> (String, String) {
    let mut buf = String::new();
    loop {
        let mut chunk = [0u8; 256];
        match reader.read(&mut chunk) {
            Ok(0) => panic!("studio server exited before announcing its URL; stderr={buf}"),
            Ok(n) => buf.push_str(&String::from_utf8_lossy(&chunk[..n])),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => panic!("failed reading studio stderr: {error}; stderr={buf}"),
        }
        // Only newline-terminated lines are complete; the final fragment stays
        // buffered until its newline arrives.
        for line in buf.split_inclusive('\n') {
            if !line.ends_with('\n') {
                continue;
            }
            let line = line.trim_end_matches(['\r', '\n']);
            if is_complete_studio_url_line(line) {
                return (line.to_string(), buf.clone());
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for a complete studio server URL; stderr={buf}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A reader that hands out the given chunks one at a time.
struct ChunkReader {
    chunks: std::collections::VecDeque<Vec<u8>>,
}

impl Read for ChunkReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        match self.chunks.pop_front() {
            Some(chunk) => {
                let n = chunk.len().min(out.len());
                out[..n].copy_from_slice(&chunk[..n]);
                Ok(n)
            }
            None => Ok(0),
        }
    }
}

/// Fail-before / pass-after regression test for the flake mechanism: the same
/// chunk sequence that used to yield a truncated line (and a panic on
/// `port_str.parse().unwrap()`) now yields the complete line.
#[test]
fn studio_url_wait_ignores_a_partial_line() {
    let line = "nexa: studio: http://127.0.0.1:43210/?token=abc123 listening\n";
    let split_at = line.find("43210").expect("port in fixture") + 2;
    let (head, tail) = line.split_at(split_at);

    // The pre-fix logic: first buffer containing the marker wins, so the port
    // is whatever digits happened to arrive first.
    fn legacy_port(buf: &str) -> Option<u16> {
        buf.lines()
            .find(|l| l.contains("http://127.0.0.1:"))
            .and_then(|line| line.split("http://127.0.0.1:").nth(1))
            .and_then(|rest| rest.split('/').next())
            .and_then(|port| port.parse::<u16>().ok())
    }
    assert_eq!(
        legacy_port(head),
        Some(43),
        "the pre-fix logic must parse a truncated port from the partial line"
    );
    assert_ne!(
        legacy_port(head),
        Some(43210),
        "and it must be the *wrong* port — the old test then failed on connect"
    );
    // The other split (right after the colon) made the old code panic on the
    // `port_str.parse().unwrap()`.
    let after_colon = "nexa: studio: http://127.0.0.1:";
    assert_eq!(
        legacy_port(after_colon),
        None,
        "a split before the digits must leave the old logic with no port"
    );

    // The fixed logic: wait for the newline-terminated line.
    let mut reader = ChunkReader {
        chunks: std::collections::VecDeque::from(vec![
            head.as_bytes().to_vec(),
            tail.as_bytes().to_vec(),
        ]),
    };
    let (url_line, _) = read_studio_url_line(
        &mut reader,
        std::time::Instant::now() + Duration::from_secs(5),
    );
    assert_eq!(url_line, line.trim_end_matches(['\r', '\n']));
    assert_eq!(
        url_line
            .split("http://127.0.0.1:")
            .nth(1)
            .and_then(|rest| rest.split('/').next())
            .and_then(|port| port.parse::<u16>().ok()),
        Some(43210)
    );
}

/// A truncated announcement followed by EOF must fail with the captured
/// stderr instead of spinning until the timeout.
#[test]
fn studio_url_wait_fails_fast_on_early_exit() {
    let mut reader = ChunkReader {
        chunks: std::collections::VecDeque::from(vec![
            b"nexa: studio: http://127.0.0.1:43".to_vec(),
        ]),
    };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        read_studio_url_line(
            &mut reader,
            std::time::Instant::now() + Duration::from_secs(30),
        )
    }));
    let message = outcome
        .err()
        .and_then(|panic| {
            panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_string()))
        })
        .unwrap_or_default();
    assert!(
        message.contains("exited before announcing"),
        "expected an early-exit failure, got: {message:?}"
    );
}
