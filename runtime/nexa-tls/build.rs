//! Locates the system OpenSSL 3 shared libraries.
//!
//! The sandbox has the runtime libraries (`libssl.so.3`, `libcrypto.so.3`) but
//! no `-dev` package: no headers, and no `libssl.so` symlink. Headers are not
//! needed (the declarations live in `src/sys.rs`), and the unversioned symlink
//! is avoided by linking with an exact soname (`-l:libssl.so.3`).
//!
//! When no library is found the crate still compiles, but every TLS entry point
//! returns `TlsError::Unavailable` instead of pretending to work.

fn main() {
    println!("cargo:rustc-check-cfg=cfg(nexa_tls_available)");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=NEXA_TLS_LIB_DIR");

    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(dir) = std::env::var("NEXA_TLS_LIB_DIR") {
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
        let ssl3 = dir.join("libssl.so.3");
        let crypto3 = dir.join("libcrypto.so.3");
        if ssl3.exists() && crypto3.exists() {
            println!("cargo:rustc-link-search=native={}", dir.display());
            println!("cargo:rustc-link-arg=-l:libssl.so.3");
            println!("cargo:rustc-link-arg=-l:libcrypto.so.3");
            println!("cargo:rustc-cfg=nexa_tls_available");
            println!(
                "cargo:warning=nexa-tls: linking OpenSSL 3 from {} (no headers needed)",
                dir.display()
            );
            return;
        }
    }

    println!(
        "cargo:warning=nexa-tls: OpenSSL 3 shared libraries not found; \
         TLS entry points will return TlsError::Unavailable"
    );
}
