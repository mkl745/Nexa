//! Phase 11C (`11C-nacr`) `preview/request` Stage C/D component isolation & `ADR-0031` provenance tests.

use std::fs;
use std::path::PathBuf;

use nexa_agent::json::Json;
use nexa_agent::server::{AgentServer, ServerConfig};

struct TempWs {
    dir: PathBuf,
}

impl TempWs {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nexa_agent_11c_nacr_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).expect("create temp ws");
        Self { dir }
    }

    fn write(&self, rel: &str, content: &str) {
        let p = self.dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(p, content).expect("write file");
    }
}

impl Drop for TempWs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn call_method(server: &AgentServer, method: &str, params: Json) -> Json {
    let req = Json::object([
        ("id", Json::Int(1)),
        ("jsonrpc", Json::str("2.0")),
        ("method", Json::str(method)),
        ("params", params),
    ]);
    let line = req.to_canonical_string();
    let raw = server
        .handle_line_bytes(line.as_bytes())
        .expect("response line");
    Json::parse_str(&raw).expect("valid response json")
}

#[test]
fn preview_request_allow_partial_isolates_broken_sibling_component_with_incomplete_provenance() {
    let ws = TempWs::new("sibling_iso");
    ws.write(
        "nexa.toml",
        r#"[package]
name = "ui_iso_pkg"
version = "0.1.0"
edition = "2027"
surface = "mixed"

[targets]
bin = [{ name = "ui_iso_pkg", path = "src/main.nx" }]

[runtime]
profile = "server"
"#,
    );
    let source = r#"pub component HealthyBadge(label: borrow str) {
    view {
        Text(text: label)
    }
}

pub component BrokenCard(label: borrow str) {
    view {
        Text(text: missing_broken_var)
    }
}
"#;
    ws.write("src/main.nx", source);
    let server = AgentServer::new(ServerConfig::read_only(&ws.dir)).expect("server");

    let props_json = Json::object([("label", Json::str("Nexa"))]);

    // 1. Strict default (allow_partial=false) -> FAILED, empty svg_document.
    let strict = call_method(
        &server,
        "preview/request",
        Json::object([
            ("path", Json::str("src/main.nx")),
            ("component", Json::str("HealthyBadge")),
            ("props", props_json.clone()),
            ("allow_partial", Json::Bool(false)),
        ]),
    );
    assert!(strict.get("error").is_none(), "strict={strict:?}");
    let sdata = strict
        .get("result")
        .and_then(|r| r.get("data"))
        .expect("data");
    assert_eq!(
        sdata.get("build_state").and_then(Json::as_str),
        Some("FAILED")
    );
    assert_eq!(sdata.get("svg_document").and_then(Json::as_str), Some(""));

    // 2. allow_partial=true on HealthyBadge -> isolates BrokenCard, renders HealthyBadge
    //    with build_state=PREVIEW_ONLY, provenance.incomplete=true, release_eligible=false!
    let partial = call_method(
        &server,
        "preview/request",
        Json::object([
            ("path", Json::str("src/main.nx")),
            ("component", Json::str("HealthyBadge")),
            ("props", props_json),
            ("allow_partial", Json::Bool(true)),
        ]),
    );
    assert!(partial.get("error").is_none(), "partial={partial:?}");
    let pdata = partial
        .get("result")
        .and_then(|r| r.get("data"))
        .expect("data");
    assert_eq!(
        pdata.get("build_state").and_then(Json::as_str),
        Some("PREVIEW_ONLY")
    );
    let prov = pdata.get("provenance").expect("provenance");
    assert_eq!(prov.get("incomplete"), Some(&Json::Bool(true)));
    assert_eq!(
        prov.get("badge").and_then(Json::as_str),
        Some("SIMULATED PREVIEW")
    );
    let svg_doc = pdata
        .get("svg_document")
        .and_then(Json::as_str)
        .expect("svg");
    assert!(
        !svg_doc.is_empty(),
        "isolated healthy component must render SVG"
    );
    assert!(svg_doc.contains("SIMULATED PREVIEW"));
    let pr = pdata.get("partial_report").expect("partial_report");
    assert_eq!(pr.get("release_eligible"), Some(&Json::Bool(false)));
    let failed: Vec<&str> = pr
        .get("failed_components")
        .and_then(Json::as_array)
        .expect("failed_components")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert!(failed.contains(&"BrokenCard"), "failed={failed:?}");
    assert!(
        !ws.dir.join("target").exists(),
        "read-only preview/request must NEVER write workspace target/"
    );

    // 3. allow_partial=true on BrokenCard itself -> svg_document empty (no fake tree!).
    let broken_root = call_method(
        &server,
        "preview/request",
        Json::object([
            ("path", Json::str("src/main.nx")),
            ("component", Json::str("BrokenCard")),
            ("allow_partial", Json::Bool(true)),
        ]),
    );
    let bdata = broken_root
        .get("result")
        .and_then(|r| r.get("data"))
        .expect("data");
    assert_eq!(
        bdata.get("svg_document").and_then(Json::as_str),
        Some(""),
        "broken root component must not fabricate SVG output"
    );
}
