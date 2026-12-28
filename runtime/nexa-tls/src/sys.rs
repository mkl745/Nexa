//! Raw OpenSSL 3 declarations.
//!
//! # Why this module exists
//!
//! The workspace forbids `unsafe` because hand-written pointer code is where
//! memory-safety bugs live. TLS cannot be implemented without either `unsafe`
//! FFI or a vendored crypto crate, and the sandbox has no crates.io access.
//! Delegating to **OpenSSL 3** (a reviewed, widely-audited implementation) is
//! the architecture's chosen path (ADR-0006: "TLS delegated to audited native
//! library — never custom TLS"). This module is the *entire* `unsafe` surface of
//! the Nexa runtime: one file of declarations plus one file of call sites
//! (`lib.rs`), both reviewed together.
//!
//! # Safety contract for callers (enforced by `lib.rs`)
//!
//! 1. Every `SSL_CTX` and `SSL` pointer is owned by exactly one Rust value
//!    (`Ctx` / `TlsStream`) which frees it in `Drop`, never twice.
//! 2. No pointer outlives its owner: `TlsStream` is `!Clone` and its pointers are
//!    never exposed.
//! 3. `SSL_set_fd` is given a file descriptor that the owning `TcpStream` keeps
//!    open for the lifetime of the `SSL` object (field order guarantees drop
//!    order: `ssl` before `tcp`).
//! 4. All calls happen after `OPENSSL_init_ssl`, and no OpenSSL object is used
//!    concurrently by two threads: a `TlsStream` requires `&mut self` for I/O.
//! 5. Return codes are checked before any pointer is dereferenced.
//!
//! Nothing here is a crypto primitive: no hashing, no key exchange, no RNG.

// Clippy sees the two `#[link]` attributes on the `extern` block below as
// duplicated keys. They are not: one attribute per native library is the only way
// to name both sonames, and the shared `kind`/`modifiers` are required for each.
#![allow(clippy::duplicated_attributes)]
#![allow(non_camel_case_types, dead_code)]

use std::os::raw::{c_char, c_int, c_long, c_void};

pub const SSL_VERIFY_NONE: c_int = 0x00;
pub const SSL_VERIFY_PEER: c_int = 0x01;
/// With `SSL_VERIFY_PEER`, fail the handshake when the client presents no
/// certificate at all (server-side mTLS; OpenSSL's `SSL_VERIFY_PEER` alone
/// only verifies a presented certificate and admits cert-less clients).
pub const SSL_VERIFY_FAIL_IF_NO_PEER_CERT: c_int = 0x02;

pub const SSL_FILETYPE_PEM: c_int = 1;

pub const TLS1_2_VERSION: c_int = 0x0303;
pub const TLS1_3_VERSION: c_int = 0x0304;

pub const SSL_ERROR_NONE: c_int = 0;
pub const SSL_ERROR_SSL: c_int = 1;
pub const SSL_ERROR_WANT_READ: c_int = 2;
pub const SSL_ERROR_WANT_WRITE: c_int = 3;
pub const SSL_ERROR_SYSCALL: c_int = 5;
pub const SSL_ERROR_ZERO_RETURN: c_int = 6;
pub const SSL_ERROR_EOF: c_int = 8;

/// `SSL_OP_IGNORE_UNEXPECTED_EOF`: treat a missing `close_notify` as EOF
/// instead of an error (many clients close the socket without one).
pub const SSL_OP_IGNORE_UNEXPECTED_EOF: u64 = 0x0000_0080;
/// `SSL_ctrl` command to set the minimum protocol version
/// (`SSL_CTRL_SET_MIN_PROTO_VERSION`).
pub const SSL_CTRL_SET_MIN_PROTO_VERSION: c_int = 123;
/// `SSL_ctrl` command to set the SNI hostname.
pub const SSL_CTRL_SET_TLSEXT_HOSTNAME: c_int = 55;
/// SNI name type "host_name".
// The identifiers in this module intentionally mirror the OpenSSL C names.
#[allow(non_upper_case_globals)]
pub const TLSEXT_NAMETYPE_host_name: c_long = 0;

pub type SSL_CTX = c_void;
#[allow(clippy::upper_case_acronyms)]
pub type SSL = c_void;
pub type SSL_METHOD = c_void;

// `+verbatim` links the exact sonames and records the requirement in the crate
// metadata, so crates linking `nexa-tls` link OpenSSL too (`cargo:rustc-link-arg`
// would only apply to this package's own binaries).
#[link(name = "libssl.so.3", kind = "dylib", modifiers = "+verbatim")]
#[link(name = "libcrypto.so.3", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    // Library lifecycle -----------------------------------------------------
    pub fn OPENSSL_init_ssl(opts: u64, settings: *const c_void) -> c_int;

    // Context ---------------------------------------------------------------
    pub fn TLS_server_method() -> *const SSL_METHOD;
    pub fn TLS_client_method() -> *const SSL_METHOD;
    pub fn SSL_CTX_new(method: *const SSL_METHOD) -> *mut SSL_CTX;
    pub fn SSL_CTX_free(ctx: *mut SSL_CTX);
    pub fn SSL_CTX_use_certificate_chain_file(ctx: *mut SSL_CTX, file: *const c_char) -> c_int;
    pub fn SSL_CTX_use_PrivateKey_file(
        ctx: *mut SSL_CTX,
        file: *const c_char,
        file_type: c_int,
    ) -> c_int;
    pub fn SSL_CTX_check_private_key(ctx: *const SSL_CTX) -> c_int;
    pub fn SSL_CTX_set_verify(
        ctx: *mut SSL_CTX,
        mode: c_int,
        callback: Option<extern "C" fn(c_int, *mut c_void) -> c_int>,
    );
    /// `SSL_CTX_set_min_proto_version` is a macro over this control call in
    /// OpenSSL's headers, so it is *not* a linkable symbol.
    pub fn SSL_CTX_ctrl(ctx: *mut SSL_CTX, cmd: c_int, larg: c_long, parg: *mut c_void) -> c_long;
    /// In OpenSSL 1.x this was a macro over `SSL_CTX_ctrl`; OpenSSL 3.0 exports
    /// it as a real function taking/returning a 64-bit option mask.
    pub fn SSL_CTX_set_options(ctx: *mut SSL_CTX, options: u64) -> u64;
    pub fn SSL_get_current_cipher(ssl: *const SSL) -> *const c_void;
    pub fn SSL_CIPHER_get_name(cipher: *const c_void) -> *const c_char;
    pub fn SSL_CTX_set_default_verify_paths(ctx: *mut SSL_CTX) -> c_int;
    pub fn SSL_CTX_load_verify_locations(
        ctx: *mut SSL_CTX,
        ca_file: *const c_char,
        ca_path: *const c_char,
    ) -> c_int;

    // Connection ------------------------------------------------------------
    pub fn SSL_new(ctx: *mut SSL_CTX) -> *mut SSL;
    pub fn SSL_free(ssl: *mut SSL);
    pub fn SSL_set_fd(ssl: *mut SSL, fd: c_int) -> c_int;
    pub fn SSL_accept(ssl: *mut SSL) -> c_int;
    pub fn SSL_connect(ssl: *mut SSL) -> c_int;
    pub fn SSL_read(ssl: *mut SSL, buf: *mut c_void, num: c_int) -> c_int;
    pub fn SSL_write(ssl: *mut SSL, buf: *const c_void, num: c_int) -> c_int;
    pub fn SSL_shutdown(ssl: *mut SSL) -> c_int;
    pub fn SSL_get_error(ssl: *const SSL, ret: c_int) -> c_int;
    pub fn SSL_ctrl(ssl: *mut SSL, cmd: c_int, larg: c_long, parg: *mut c_void) -> c_long;
    pub fn SSL_set1_host(ssl: *mut SSL, hostname: *const c_char) -> c_int;
    pub fn SSL_get_verify_result(ssl: *const SSL) -> c_long;
    pub fn SSL_get_version(ssl: *const SSL) -> *const c_char;
    pub fn SSL_pending(ssl: *const SSL) -> c_int;

    // Errors ----------------------------------------------------------------
    pub fn ERR_get_error() -> u64;
    pub fn ERR_error_string_n(code: u64, buf: *mut c_char, len: usize);
    pub fn ERR_clear_error();
}
