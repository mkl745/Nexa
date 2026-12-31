//! End-to-end build-cache invalidation evidence (Phase 12E, plan §5.4 item 3).
//!
//! `PHASE_12_PLAN.md` §5.4 asks 12E-1 for "incremental cache invalidation
//! (`nexa build` cache)". Before this file the tree only had unit tests for the
//! content-addressed store (`nexa-build::cas`: key composition, object
//! round-trip) — nothing proved that a *user-visible* `nexa build` reuses an
//! artifact, recompiles after an edit, and reuses the cached artifact again
//! when the source is reverted. This test drives the real binary through that
//! sequence with an isolated `NEXA_CACHE_DIR`.
//!
//! The properties asserted:
//!
//! 1. a fresh build reports `built …` with **no** `(cached)` suffix;
//! 2. an unchanged rebuild reports `(cached)` — the cache is actually used;
//! 3. editing the source invalidates the entry, and the rebuilt binary really
//!    contains the new behaviour (not a stale artifact);
//! 4. reverting the source hits the cache again — invalidation is
//!    **content-addressed**, not mtime- or order-based;
//! 5. `--no-cache` never reports `(cached)`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn nexa_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_nexa"))
}

fn tmp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nexa_build_cache_{tag}_{}_{}",
        std::process::id(),
        n
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `nexa <args>` inside `cwd` with an isolated cache, returning
/// `(combined output, cached?)`.
fn run(nexa: &Path, cwd: &Path, cache: &Path, args: &[&str]) -> (String, bool) {
    let output = Command::new(nexa)
        .args(args)
        .current_dir(cwd)
        .env("NEXA_CACHE_DIR", cache)
        .output()
        .unwrap_or_else(|error| panic!("failed to spawn nexa {args:?}: {error}"));
    let mut combined = String::from_utf8_lossy(&output.stdout).into_owned();
    combined.push_str(&String::from_utf8_lossy(&output.stderr));
    assert!(
        output.status.success(),
        "nexa {args:?} failed in {}:\n{combined}",
        cwd.display()
    );
    let cached = combined.contains("(cached)");
    assert!(
        combined.contains("built "),
        "nexa {args:?} must report what it built:\n{combined}"
    );
    (combined, cached)
}

fn write_main(package: &Path, greeting: &str) {
    fs::write(
        package.join("src/main.nx"),
        format!(
            "use std::console::{{print, IoError}};\n\n\
             fn main() -> Result<(), IoError> {{\n    print(\"{greeting}\")?\n    Ok(())\n}}\n"
        ),
    )
    .unwrap();
}

/// The artifact path the package build reports, parsed out of `built bin:…` so
/// the test never hardcodes the platform directory layout.
fn built_artifact(output: &str) -> PathBuf {
    let line = output
        .lines()
        .find(|line| line.starts_with("built "))
        .expect("output must contain a `built` line");
    let path = line
        .rsplit_once(" -> ")
        .expect("`built` line must use `-> <path>`")
        .1;
    PathBuf::from(path.trim_end_matches(" (cached)"))
}

#[test]
fn build_cache_reuses_recompiles_and_invalidates_by_content() {
    let dir = tmp_dir("e2e");
    let nexa = nexa_bin();
    let cache = dir.join("cache");

    // 1. A scaffolded package, so the test exercises the package build path
    //    (single-file builds do not use the CAS).
    let created = Command::new(&nexa)
        .args(["new", "demo"])
        .current_dir(&dir)
        .output()
        .expect("spawn nexa new");
    assert!(
        created.status.success(),
        "nexa new failed:\n{}{}",
        String::from_utf8_lossy(&created.stdout),
        String::from_utf8_lossy(&created.stderr)
    );
    let package = dir.join("demo");
    assert!(package.join("nexa.toml").is_file());

    // 2. First build: nothing cached yet.
    let (first, first_cached) = run(&nexa, &package, &cache, &["build"]);
    assert!(
        !first_cached,
        "the first build of a cold cache must not report `(cached)`:\n{first}"
    );
    let artifact = built_artifact(&first);
    assert!(
        artifact.is_file(),
        "build must produce {}",
        artifact.display()
    );
    assert!(
        cache.join("cas").is_dir(),
        "the build must populate the isolated cache at {}",
        cache.display()
    );

    // 3. Unchanged rebuild: cache hit.
    let (second, second_cached) = run(&nexa, &package, &cache, &["build"]);
    assert!(
        second_cached,
        "an unchanged rebuild must report `(cached)`:\n{second}"
    );

    // 4. Edit the source: miss, and the new behaviour is really in the binary.
    write_main(&package, "Cache probe alpha");
    let (third, third_cached) = run(&nexa, &package, &cache, &["build"]);
    assert!(
        !third_cached,
        "a changed source must invalidate the cache entry:\n{third}"
    );
    let ran = Command::new(&artifact)
        .output()
        .expect("run the rebuilt artifact");
    assert!(
        String::from_utf8_lossy(&ran.stdout).contains("Cache probe alpha"),
        "the rebuilt artifact must carry the new source, got: {}",
        String::from_utf8_lossy(&ran.stdout)
    );

    // 5. Revert the source: the *original* entry is still valid, so this is a
    //    content-addressed hit rather than a time-ordered miss.
    write_main(&package, "Cache probe beta");
    let (_, beta_cached) = run(&nexa, &package, &cache, &["build"]);
    assert!(
        !beta_cached,
        "a second distinct edit is a fresh compile, not a cache hit"
    );
    write_main(&package, "Cache probe alpha");
    let (reverted, reverted_cached) = run(&nexa, &package, &cache, &["build"]);
    assert!(
        reverted_cached,
        "reverting to a previously built source must hit the cache (content-addressed key):\n{reverted}"
    );

    // 6. `--no-cache` always recompiles.
    let (_, bypass_cached) = run(&nexa, &package, &cache, &["build", "--no-cache"]);
    assert!(!bypass_cached, "`--no-cache` must never report `(cached)`");

    let _ = fs::remove_dir_all(&dir);
}
