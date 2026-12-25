//! End-to-end CLI tests for `nexa agent serve` over real stdin/stdout pipes
//! (`AGENT_API.md` §2.1, §2.4).

use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn cli_agent_serve_speaks_ndjson_jsonrpc_on_stdio() {
    let tmp = std::env::temp_dir().join(format!("nexa_cli_agent_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(tmp.join("src")).unwrap();
    fs::write(tmp.join("src/main.nx"), "fn main() -> I32 = 0\n").unwrap();

    let bin = env!("CARGO_BIN_EXE_nexa");
    let mut child = Command::new(bin)
        .args([
            "agent",
            "serve",
            "--root",
            tmp.to_str().unwrap(),
            "--offline",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn nexa agent serve");

    {
        let stdin = child.stdin.as_mut().unwrap();
        stdin
            .write_all(
                concat!(
                    "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"agent/capabilities\",\"params\":{}}\n",
                    "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"patch/apply\",\"params\":{}}\n"
                )
                .as_bytes(),
            )
            .unwrap();
    }

    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // Startup message goes to stderr ONLY, never polluting stdout JSON-RPC stream.
    assert!(String::from_utf8_lossy(&output.stderr).contains("nexa agent serve: listening"));
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 2, "stdout must have 2 NDJSON lines: {stdout}");

    assert!(lines[0].contains("\"schema\":\"nexa.agent.capabilities/v1\""));
    assert!(lines[0].contains("\"session_mode\":\"read_only\""));
    assert!(lines[1].contains("\"code\":-32003"));
    assert!(lines[1].contains("\"AGT_WRITES_DISABLED\""));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn cli_agent_invalid_usage_exits_2() {
    let bin = env!("CARGO_BIN_EXE_nexa");
    let out = Command::new(bin).args(["agent", "bogus"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}
