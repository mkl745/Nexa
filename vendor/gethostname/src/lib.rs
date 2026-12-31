//! Linux-only /proc shim for `gethostname::gethostname` (API-compatible for
//! x11rb's two call sites). Upstream lives on Codeberg, unreachable from the
//! build sandbox (TLS EOF), and crates.io is unreachable; this shim is the
//! recorded, honest substitute (see vendor/desktop-x11/README.md).
use std::ffi::OsString;

pub fn gethostname() -> OsString {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|s| OsString::from(s.trim_end_matches(['\n', '\0'])))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| OsString::from("localhost"))
}
