//! Regenerate the committed fixture artifacts under `tests/web/fixtures/`.
//!
//! Usage:
//!   cargo run -p nxr-web --example dump_fixtures           # rewrite files
//!   cargo run -p nxr-web --example dump_fixtures -- --check # verify only

use std::path::PathBuf;

use nxr_web::fixtures::{ALL, build_scenario};
use nxr_web::frame::build_frame_artifact;

fn fixture_path(stem: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/web/fixtures")
        .join(format!("{stem}.json"))
}

fn main() {
    let check = std::env::args().nth(1).as_deref() == Some("--check");
    let mut failed = false;
    for scenario in ALL {
        let artifact = build_frame_artifact(scenario, 0).expect("fixture builds");
        let path = fixture_path(scenario.fixture_stem());
        if check {
            match std::fs::read_to_string(&path) {
                Ok(existing) if existing == artifact => {
                    println!("OK   {}", path.display());
                }
                Ok(_) => {
                    eprintln!(
                        "STALE {} (regenerate with --example dump_fixtures)",
                        path.display()
                    );
                    failed = true;
                }
                Err(error) => {
                    eprintln!("MISSING {} ({error})", path.display());
                    failed = true;
                }
            }
        } else {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("fixtures dir");
            }
            std::fs::write(&path, &artifact).expect("write fixture");
            println!("wrote {} ({} bytes)", path.display(), artifact.len());
        }
    }
    // Reference the builder in non-check mode so clippy sees one use path.
    if check {
        let probe = build_scenario(ALL[0]);
        println!("probe commands: {}", probe.list.commands.len());
    }
    if failed {
        std::process::exit(1);
    }
}
