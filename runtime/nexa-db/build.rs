//! Locates the system SQLite 3 shared library.
//!
//! The sandbox ships the runtime library (`libsqlite3.so.0`) but no `-dev`
//! package: no headers and no unversioned `libsqlite3.so` symlink. Headers are
//! not needed (the declarations live in `src/ffi.rs`), and the unversioned
//! symlink is avoided by linking the exact soname through
//! `#[link(modifiers = "+verbatim")]` in `src/ffi.rs`. Only the search path is
//! emitted here; `cargo:rustc-link-arg` would not reach dependent crates.
//!
//! When no library is found the crate still compiles, but every entry point
//! returns `DbError::Unavailable` instead of pretending to work.

fn main() {
    println!("cargo:rustc-check-cfg=cfg(nexa_sqlite_available)");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=NEXA_SQLITE_LIB_DIR");

    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(dir) = std::env::var("NEXA_SQLITE_LIB_DIR") {
        candidates.push(dir.into());
    }
    for dir in [
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib/aarch64-linux-gnu",
        "/usr/lib64",
        "/usr/lib",
        "/usr/local/lib",
        "/lib/x86_64-linux-gnu",
    ] {
        candidates.push(dir.into());
    }

    for dir in &candidates {
        for soname in ["libsqlite3.so.0", "libsqlite3.so"] {
            let path = dir.join(soname);
            if path.exists() {
                println!("cargo:rustc-link-search=native={}", dir.display());
                println!("cargo:rustc-cfg=nexa_sqlite_available");
                println!(
                    "cargo:warning=nexa-db: linking SQLite 3 from {} ({soname}, no headers needed)",
                    dir.display()
                );
                return;
            }
        }
    }

    println!(
        "cargo:warning=nexa-db: SQLite 3 shared library not found; every entry point \
         will return DbError::Unavailable"
    );
}
