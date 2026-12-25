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

    // Read stderr line: `nexa: studio: http://127.0.0.1:<port>/?token=<tok> ...`
    let mut stderr = child.stderr.take().unwrap();
    let mut buf = String::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let url_line = loop {
        let mut chunk = [0u8; 256];
        if let Ok(n) = stderr.read(&mut chunk) {
            buf.push_str(&String::from_utf8_lossy(&chunk[..n]));
        }
        if let Some(line) = buf.lines().find(|l| l.contains("http://127.0.0.1:")) {
            break line.to_string();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for studio server URL; stderr={buf}"
        );
        std::thread::sleep(Duration::from_millis(20));
    };

    let _guard = KillOnDrop(&mut child);
    let rest = url_line.split("http://127.0.0.1:").nth(1).unwrap();
    let port_str = rest.split('/').next().unwrap();
    let port: u16 = port_str.parse().unwrap();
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
