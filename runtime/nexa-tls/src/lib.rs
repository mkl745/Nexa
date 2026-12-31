//! # Nexa TLS transport
//!
//! TLS for Nexa, delegated to the **system OpenSSL 3** — no cryptographic
//! primitive is implemented here (ADR-0006, `docs/specification/SECURITY_MODEL.md`).
//!
//! ## Status: implemented against OpenSSL 3.0.20 (system library)
//!
//! * Server side: certificate chain + private key from PEM files, minimum
//!   protocol version, optional client verification.
//! * Client side: SNI, hostname verification (`SSL_set1_host`), system or
//!   explicit CA trust store, minimum protocol version.
//! * `TlsStream` implements `Read`/`Write` and `nexa_net::Transport`, so the HTTP
//!   server accepts plain or TLS connections through the same interface.
//!
//! ## Explicit limitations
//!
//! * **No ALPN negotiation** (`h2`, `http/1.1`): HTTP/1.1 only.
//! * **No session resumption / tickets / 0-RTT tuning.**
//! * **No mTLS certificate mapping to application identities** (client certs can
//!   be *required* but are not parsed into an identity).
//! * **No automatic certificate reload**; rotating a certificate requires
//!   restarting the process (documented in `docs/backend/SECURITY.md`).
//! * **Blocking handshakes.** `accept`/`connect` perform the handshake
//!   synchronously; run them on the blocking pool.
//! * If the build host has no OpenSSL 3 shared libraries, the crate compiles but
//!   every entry point returns [`TlsError::Unavailable`]. It never silently falls
//!   back to plaintext.
//!
//! ## Interop
//!
//! [`TlsStream`] never exposes raw pointers and requires `&mut self` for I/O, so
//! a single stream cannot be used from two threads at once.

#![allow(unsafe_code)]

use std::ffi::{CStr, CString};
use std::fmt;
use std::io::{self, Read, Write};
use std::net::SocketAddr;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use nexa_net::{TcpStream, Transport};

#[cfg(nexa_tls_available)]
mod sys;

/// TLS failure.
#[derive(Debug)]
pub enum TlsError {
    /// The build host has no OpenSSL 3 shared libraries.
    Unavailable,
    /// A file could not be read.
    Io(String, io::Error),
    /// OpenSSL rejected the configuration (bad certificate, key mismatch, ...).
    Configuration(String),
    /// The handshake failed.
    Handshake(String),
    /// The connection closed.
    Closed,
    /// Protocol violation during a read/write.
    Protocol(String),
}

impl TlsError {
    /// Stable machine token.
    pub fn kind_str(&self) -> &'static str {
        match self {
            TlsError::Unavailable => "unavailable",
            TlsError::Io(..) => "io",
            TlsError::Configuration(_) => "configuration",
            TlsError::Handshake(_) => "handshake",
            TlsError::Closed => "closed",
            TlsError::Protocol(_) => "protocol",
        }
    }
}

impl fmt::Display for TlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TlsError::Unavailable => {
                f.write_str("TLS unavailable: no OpenSSL 3 shared libraries on this host")
            }
            TlsError::Io(context, err) => write!(f, "{context}: {err}"),
            TlsError::Configuration(msg) => write!(f, "TLS configuration error: {msg}"),
            TlsError::Handshake(msg) => write!(f, "TLS handshake failed: {msg}"),
            TlsError::Closed => f.write_str("TLS connection closed"),
            TlsError::Protocol(msg) => write!(f, "TLS protocol error: {msg}"),
        }
    }
}

impl std::error::Error for TlsError {}

/// Convenience alias.
pub type TlsResult<T> = Result<T, TlsError>;

/// Minimum accepted protocol version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsVersion {
    /// TLS 1.2 or newer.
    Tls12,
    /// TLS 1.3 only.
    Tls13,
}

/// Peer verification mode for clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyMode {
    /// Do not verify (only for tests and loopback tooling).
    None,
    /// Verify the chain against the system trust store.
    System,
    /// Verify the chain against an explicit CA bundle.
    CaFile,
}

/// Server-side TLS configuration.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// PEM certificate chain (leaf first).
    pub cert_chain: PathBuf,
    /// PEM private key.
    pub private_key: PathBuf,
    /// Minimum protocol version.
    pub min_version: TlsVersion,
    /// Require and verify a client certificate.
    pub require_client_cert: bool,
    /// CA bundle used to verify client certificates (required when
    /// `require_client_cert` is set).
    pub client_ca: Option<PathBuf>,
}

impl ServerConfig {
    /// Builds a configuration from certificate and key paths.
    pub fn new(cert_chain: impl Into<PathBuf>, private_key: impl Into<PathBuf>) -> Self {
        ServerConfig {
            cert_chain: cert_chain.into(),
            private_key: private_key.into(),
            min_version: TlsVersion::Tls12,
            require_client_cert: false,
            client_ca: None,
        }
    }

    /// Builder: minimum protocol version.
    pub fn with_min_version(mut self, version: TlsVersion) -> Self {
        self.min_version = version;
        self
    }

    /// Builder: require client certificates verified against `ca`.
    pub fn with_client_auth(mut self, ca: impl Into<PathBuf>) -> Self {
        self.require_client_cert = true;
        self.client_ca = Some(ca.into());
        self
    }
}

/// Client-side TLS configuration.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// Verification mode.
    pub verify: VerifyMode,
    /// CA bundle for [`VerifyMode::CaFile`].
    pub ca_file: Option<PathBuf>,
    /// Minimum protocol version.
    pub min_version: TlsVersion,
    /// Hostname checked against the certificate (SNI + `SSL_set1_host`).
    pub server_name: String,
}

impl ClientConfig {
    /// Verifying client for `server_name` using the system trust store.
    pub fn verifying(server_name: impl Into<String>) -> Self {
        ClientConfig {
            verify: VerifyMode::System,
            ca_file: None,
            min_version: TlsVersion::Tls12,
            server_name: server_name.into(),
        }
    }

    /// Non-verifying client (loopback tests only).
    pub fn insecure(server_name: impl Into<String>) -> Self {
        ClientConfig {
            verify: VerifyMode::None,
            ca_file: None,
            min_version: TlsVersion::Tls12,
            server_name: server_name.into(),
        }
    }

    /// Builder: verify against a specific CA bundle.
    pub fn with_ca_file(mut self, ca: impl Into<PathBuf>) -> Self {
        self.verify = VerifyMode::CaFile;
        self.ca_file = Some(ca.into());
        self
    }

    /// Builder: minimum protocol version.
    pub fn with_min_version(mut self, version: TlsVersion) -> Self {
        self.min_version = version;
        self
    }
}

/// Details of a completed handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandshakeInfo {
    /// Negotiated protocol version, e.g. `TLSv1.3`.
    pub version: String,
    /// Negotiated cipher suite.
    pub cipher: String,
}

// ---------------------------------------------------------------------------
// OpenSSL-backed implementation
// ---------------------------------------------------------------------------

#[cfg(nexa_tls_available)]
mod imp {
    use super::*;
    use std::ptr;

    /// Owned `SSL_CTX`.
    pub(super) struct Ctx(pub(super) *mut sys::SSL_CTX);

    impl fmt::Debug for Ctx {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            // The pointer is never printed: it is an implementation detail and
            // must not leak into logs.
            f.write_str("SslCtx")
        }
    }

    // SAFETY: `SSL_CTX` is documented as safe to share between threads
    // (OpenSSL 1.1+ is thread-safe as long as each `SSL` object is used by one
    // thread at a time). All mutation of the context happens in `Ctx::new`,
    // before it is wrapped in an `Arc`.
    unsafe impl Send for Ctx {}
    // SAFETY: as above; post-construction the context is only read.
    unsafe impl Sync for Ctx {}

    impl Drop for Ctx {
        fn drop(&mut self) {
            // SAFETY: `self.0` came from `SSL_CTX_new` and is freed exactly once.
            unsafe { sys::SSL_CTX_free(self.0) }
        }
    }

    fn last_error() -> String {
        let mut buf = [0i8; 256];
        // SAFETY: `buf` is a valid 256-byte buffer and the length is passed.
        let code = unsafe { sys::ERR_get_error() };
        if code == 0 {
            return "no OpenSSL error queued".to_string();
        }
        // SAFETY: as above.
        unsafe { sys::ERR_error_string_n(code, buf.as_mut_ptr(), buf.len()) };
        // SAFETY: `ERR_error_string_n` NUL-terminates within the buffer.
        unsafe { CStr::from_ptr(buf.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    }

    fn cstring(path: &Path) -> TlsResult<CString> {
        CString::new(path.to_string_lossy().as_bytes().to_vec())
            .map_err(|_| TlsError::Configuration(format!("path contains NUL: {}", path.display())))
    }

    /// Sets the minimum protocol version (macro-expanded in C to `SSL_CTX_ctrl`).
    fn set_min_version(ctx: *mut sys::SSL_CTX, version: TlsVersion) -> bool {
        // SAFETY: `ctx` is live; the control command is the documented one.
        unsafe {
            sys::SSL_CTX_ctrl(
                ctx,
                sys::SSL_CTRL_SET_MIN_PROTO_VERSION,
                min_version(version) as std::os::raw::c_long,
                ptr::null_mut(),
            ) == 1
        }
    }

    /// Enables `SSL_OP_IGNORE_UNEXPECTED_EOF` (a dropped TCP connection is
    /// reported as EOF rather than a protocol error, as RFC 8446 §6.1 allows).
    fn ignore_unexpected_eof(ctx: *mut sys::SSL_CTX) -> bool {
        // SAFETY: `ctx` is live; the control command and flag are documented.
        // Returns the resulting option mask (it ORs the flag in).
        let result = unsafe { sys::SSL_CTX_set_options(ctx, sys::SSL_OP_IGNORE_UNEXPECTED_EOF) };
        result & sys::SSL_OP_IGNORE_UNEXPECTED_EOF != 0
    }

    fn min_version(v: TlsVersion) -> i32 {
        match v {
            TlsVersion::Tls12 => sys::TLS1_2_VERSION,
            TlsVersion::Tls13 => sys::TLS1_3_VERSION,
        }
    }

    pub(super) fn init() {
        // SAFETY: idempotent library initialisation with default settings.
        unsafe {
            sys::OPENSSL_init_ssl(0, ptr::null());
            sys::ERR_clear_error();
        }
    }

    pub(super) fn server_ctx(config: &ServerConfig) -> TlsResult<Arc<Ctx>> {
        init();
        // SAFETY: returns a static method table; never freed.
        let method = unsafe { sys::TLS_server_method() };
        // SAFETY: valid method pointer; the context is owned by `Ctx`.
        let raw = unsafe { sys::SSL_CTX_new(method) };
        if raw.is_null() {
            return Err(TlsError::Configuration(format!(
                "SSL_CTX_new: {}",
                last_error()
            )));
        }
        let ctx = Arc::new(Ctx(raw));

        let cert = cstring(&config.cert_chain)?;
        let key = cstring(&config.private_key)?;
        // SAFETY: `raw` is a live context; the C strings outlive the call.
        let ok = unsafe {
            sys::SSL_CTX_use_certificate_chain_file(raw, cert.as_ptr()) == 1
                && sys::SSL_CTX_use_PrivateKey_file(raw, key.as_ptr(), sys::SSL_FILETYPE_PEM) == 1
                && sys::SSL_CTX_check_private_key(raw) == 1
        };
        if !ok {
            return Err(TlsError::Configuration(format!(
                "certificate/key rejected ({}): {}",
                config.cert_chain.display(),
                last_error()
            )));
        }

        if !set_min_version(raw, config.min_version) || !ignore_unexpected_eof(raw) {
            return Err(TlsError::Configuration(format!(
                "set_min_proto_version/options: {}",
                last_error()
            )));
        }

        if config.require_client_cert {
            let ca = config.client_ca.as_ref().ok_or_else(|| {
                TlsError::Configuration("client auth requires client_ca to be set".into())
            })?;
            let ca_c = cstring(ca)?;
            // SAFETY: live context, valid path, NUL-terminated.
            let loaded =
                unsafe { sys::SSL_CTX_load_verify_locations(raw, ca_c.as_ptr(), ptr::null()) };
            if loaded != 1 {
                return Err(TlsError::Configuration(format!(
                    "load client CA {}: {}",
                    ca.display(),
                    last_error()
                )));
            }
            // SAFETY: live context; verifying clients is required, not
            // optional — a missing client certificate aborts the handshake
            // (`SSL_VERIFY_PEER` alone would verify a presented cert and
            // admit clients that present none).
            unsafe {
                sys::SSL_CTX_set_verify(
                    raw,
                    sys::SSL_VERIFY_PEER | sys::SSL_VERIFY_FAIL_IF_NO_PEER_CERT,
                    None,
                );
            }
        }

        Ok(ctx)
    }

    pub(super) fn client_ctx(config: &ClientConfig) -> TlsResult<Arc<Ctx>> {
        init();
        // SAFETY: static method table.
        let method = unsafe { sys::TLS_client_method() };
        // SAFETY: valid method pointer; owned by `Ctx`.
        let raw = unsafe { sys::SSL_CTX_new(method) };
        if raw.is_null() {
            return Err(TlsError::Configuration(format!(
                "SSL_CTX_new: {}",
                last_error()
            )));
        }
        let ctx = Arc::new(Ctx(raw));

        if !set_min_version(raw, config.min_version) || !ignore_unexpected_eof(raw) {
            return Err(TlsError::Configuration(format!(
                "set_min_proto_version/options: {}",
                last_error()
            )));
        }

        match config.verify {
            VerifyMode::None => {
                // SAFETY: live context; explicitly opting out of verification.
                unsafe { sys::SSL_CTX_set_verify(raw, sys::SSL_VERIFY_NONE, None) };
            }
            VerifyMode::System => {
                // SAFETY: live context; loads the default trust store.
                unsafe {
                    sys::SSL_CTX_set_verify(raw, sys::SSL_VERIFY_PEER, None);
                }
                let loaded = unsafe { sys::SSL_CTX_set_default_verify_paths(raw) };
                if loaded != 1 {
                    return Err(TlsError::Configuration(format!(
                        "default verify paths: {}",
                        last_error()
                    )));
                }
            }
            VerifyMode::CaFile => {
                let ca = config.ca_file.as_ref().ok_or_else(|| {
                    TlsError::Configuration("VerifyMode::CaFile needs ca_file".into())
                })?;
                let ca_c = cstring(ca)?;
                // SAFETY: live context, valid path.
                let loaded = unsafe {
                    sys::SSL_CTX_set_verify(raw, sys::SSL_VERIFY_PEER, None);
                    sys::SSL_CTX_load_verify_locations(raw, ca_c.as_ptr(), ptr::null())
                };
                if loaded != 1 {
                    return Err(TlsError::Configuration(format!(
                        "load CA {}: {}",
                        ca.display(),
                        last_error()
                    )));
                }
            }
        }

        Ok(ctx)
    }
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Server-side TLS endpoint.
#[cfg(nexa_tls_available)]
#[derive(Debug)]
pub struct TlsAcceptor {
    ctx: Arc<imp::Ctx>,
    config: ServerConfig,
}

/// Client-side TLS endpoint.
#[cfg(nexa_tls_available)]
#[derive(Debug)]
pub struct TlsConnector {
    ctx: Arc<imp::Ctx>,
    config: ClientConfig,
}

#[cfg(nexa_tls_available)]
impl TlsAcceptor {
    /// Loads the certificate/key pair and prepares a context.
    ///
    /// Fails when the files are missing, the key does not match the
    /// certificate, or the minimum version cannot be set.
    pub fn new(config: ServerConfig) -> TlsResult<TlsAcceptor> {
        for path in [&config.cert_chain, &config.private_key] {
            if !path.exists() {
                return Err(TlsError::Io(
                    format!("missing TLS file {}", path.display()),
                    io::Error::from(io::ErrorKind::NotFound),
                ));
            }
        }
        let ctx = imp::server_ctx(&config)?;
        Ok(TlsAcceptor { ctx, config })
    }

    /// Configuration in use.
    pub fn config(&self) -> &ServerConfig {
        &self.config
    }

    /// Performs the server handshake over `stream`.
    pub fn accept(&self, stream: TcpStream) -> TlsResult<TlsStream> {
        TlsStream::handshake(self.ctx.clone(), stream, true)
    }
}

#[cfg(nexa_tls_available)]
impl TlsConnector {
    /// Builds a client context.
    pub fn new(config: ClientConfig) -> TlsResult<TlsConnector> {
        if config.server_name.is_empty() {
            return Err(TlsError::Configuration(
                "server_name must not be empty".into(),
            ));
        }
        let ctx = imp::client_ctx(&config)?;
        Ok(TlsConnector { ctx, config })
    }

    /// Performs the client handshake over `stream`.
    pub fn connect(&self, stream: TcpStream) -> TlsResult<TlsStream> {
        TlsStream::handshake_client(
            self.ctx.clone(),
            stream,
            &self.config.server_name,
            self.config.verify != VerifyMode::None,
        )
    }
}

/// A TLS connection over a TCP socket.
#[cfg(nexa_tls_available)]
pub struct TlsStream {
    // Field order matters: `ssl` is freed before `tcp` is dropped, so the file
    // descriptor handed to `SSL_set_fd` stays valid for the SSL lifetime.
    ssl: *mut sys::SSL,
    tcp: TcpStream,
    info: HandshakeInfo,
}

#[cfg(nexa_tls_available)]
impl fmt::Debug for TlsStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TlsStream")
            .field("version", &self.info.version)
            .field("cipher", &self.info.cipher)
            .field("peer", &self.tcp.peer_addr())
            .finish()
    }
}

// SAFETY: the `SSL` object is only used through `&mut self` methods, and it is
// the sole owner of that connection state, so moving it to another thread is
// sound (OpenSSL requires one thread at a time per `SSL`, which `&mut` enforces).
#[cfg(nexa_tls_available)]
unsafe impl Send for TlsStream {}

#[cfg(nexa_tls_available)]
impl TlsStream {
    fn handshake(ctx: Arc<imp::Ctx>, tcp: TcpStream, server: bool) -> TlsResult<TlsStream> {
        // SAFETY: live context.
        let ssl = unsafe { sys::SSL_new(ctx.0) };
        if ssl.is_null() {
            return Err(TlsError::Handshake("SSL_new failed".into()));
        }
        let fd = tcp.std_stream().as_raw_fd();
        // SAFETY: `ssl` is live and `fd` stays open because `tcp` is moved into
        // the resulting struct and dropped after `ssl`.
        let ok = unsafe {
            sys::SSL_set_fd(ssl, fd) == 1
                && if server {
                    sys::SSL_accept(ssl)
                } else {
                    sys::SSL_connect(ssl)
                } == 1
        };
        if !ok {
            let detail = unsafe { Self::error_for(ssl, -1) };
            unsafe { sys::SSL_free(ssl) };
            return Err(TlsError::Handshake(detail));
        }
        // SAFETY: live SSL object; strings are owned by OpenSSL.
        let (version, cipher) = unsafe {
            (
                CStr::from_ptr(sys::SSL_get_version(ssl))
                    .to_string_lossy()
                    .into_owned(),
                {
                    let cipher = sys::SSL_get_current_cipher(ssl);
                    if cipher.is_null() {
                        String::new()
                    } else {
                        let name = sys::SSL_CIPHER_get_name(cipher);
                        if name.is_null() {
                            String::new()
                        } else {
                            CStr::from_ptr(name).to_string_lossy().into_owned()
                        }
                    }
                },
            )
        };
        Ok(TlsStream {
            ssl,
            tcp,
            info: HandshakeInfo { version, cipher },
        })
    }

    fn handshake_client(
        ctx: Arc<imp::Ctx>,
        tcp: TcpStream,
        server_name: &str,
        verify_peer: bool,
    ) -> TlsResult<TlsStream> {
        // SNI and hostname verification must be configured per connection.
        let name = CString::new(server_name)
            .map_err(|_| TlsError::Configuration("server_name contains NUL".into()))?;
        // SAFETY: live context.
        let ssl = unsafe { sys::SSL_new(ctx.0) };
        if ssl.is_null() {
            return Err(TlsError::Handshake("SSL_new failed".into()));
        }
        // SAFETY: live SSL object; `name` outlives the calls.
        let configured = unsafe {
            // SNI
            sys::SSL_ctrl(
                ssl,
                sys::SSL_CTRL_SET_TLSEXT_HOSTNAME,
                sys::TLSEXT_NAMETYPE_host_name,
                name.as_ptr() as *mut std::os::raw::c_void,
            ) > 0
                // Hostname verification (only meaningful when verifying).
                && sys::SSL_set1_host(ssl, name.as_ptr()) == 1
        };
        if !configured {
            let detail = unsafe { Self::error_for(ssl, -1) };
            unsafe { sys::SSL_free(ssl) };
            return Err(TlsError::Configuration(detail));
        }
        // SAFETY: as in `handshake`.
        let fd = tcp.std_stream().as_raw_fd();
        let ok = unsafe { sys::SSL_set_fd(ssl, fd) == 1 && sys::SSL_connect(ssl) == 1 };
        if !ok {
            let detail = unsafe { Self::error_for(ssl, -1) };
            unsafe { sys::SSL_free(ssl) };
            return Err(TlsError::Handshake(detail));
        }
        if verify_peer {
            // SAFETY: live SSL object; the result is only meaningful when a
            // verification mode was requested.
            let verify = unsafe { sys::SSL_get_verify_result(ssl) };
            if verify != 0 {
                unsafe { sys::SSL_free(ssl) };
                return Err(TlsError::Handshake(format!(
                    "certificate verification failed (code {verify})"
                )));
            }
        }
        // SAFETY: strings owned by OpenSSL.
        let (version, cipher) = unsafe {
            (
                CStr::from_ptr(sys::SSL_get_version(ssl))
                    .to_string_lossy()
                    .into_owned(),
                {
                    let cipher = sys::SSL_get_current_cipher(ssl);
                    if cipher.is_null() {
                        String::new()
                    } else {
                        let name = sys::SSL_CIPHER_get_name(cipher);
                        if name.is_null() {
                            String::new()
                        } else {
                            CStr::from_ptr(name).to_string_lossy().into_owned()
                        }
                    }
                },
            )
        };
        Ok(TlsStream {
            ssl,
            tcp,
            info: HandshakeInfo { version, cipher },
        })
    }

    /// Maps an OpenSSL return code to a message.
    ///
    /// # Safety
    /// `ssl` must be a live `SSL` pointer.
    unsafe fn error_for(ssl: *mut sys::SSL, ret: i32) -> String {
        // SAFETY: caller guarantees `ssl` is live.
        let code = unsafe { sys::SSL_get_error(ssl, ret) };
        let detail = match code {
            sys::SSL_ERROR_ZERO_RETURN => "peer closed the TLS connection".to_string(),
            sys::SSL_ERROR_SYSCALL => format!("system call failed: {}", io::Error::last_os_error()),
            sys::SSL_ERROR_EOF => "unexpected EOF during TLS handshake".to_string(),
            _ => imp_last_error(),
        };
        format!("OpenSSL error {code}: {detail}")
    }

    /// Negotiated parameters.
    pub fn info(&self) -> &HandshakeInfo {
        &self.info
    }

    /// Peer address (from the underlying socket).
    pub fn peer_addr(&self) -> SocketAddr {
        self.tcp.peer_addr()
    }
}

#[cfg(nexa_tls_available)]
fn imp_last_error() -> String {
    // A thin re-export so `error_for` can stay inside this module.
    let mut buf = [0i8; 256];
    // SAFETY: valid buffer + length.
    let code = unsafe { sys::ERR_get_error() };
    if code == 0 {
        return "no OpenSSL error queued".to_string();
    }
    // SAFETY: valid buffer + length.
    unsafe { sys::ERR_error_string_n(code, buf.as_mut_ptr(), buf.len()) };
    // SAFETY: NUL-terminated within `buf`.
    unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

#[cfg(nexa_tls_available)]
impl Read for TlsStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let len = buf.len().min(i32::MAX as usize) as i32;
        // A TLS record can straddle the caller's read boundary, in which case
        // OpenSSL asks for more data once. Retry that single case; any further
        // WANT_READ means the socket deadline expired, which must surface as
        // WouldBlock rather than spin (each retry can cost a full timeout).
        for _ in 0..2 {
            // SAFETY: `ssl` is live; `buf` is valid for `len` bytes.
            let ret = unsafe { sys::SSL_read(self.ssl, buf.as_mut_ptr() as *mut _, len) };
            if ret > 0 {
                return Ok(ret as usize);
            }
            // SAFETY: live SSL object.
            let code = unsafe { sys::SSL_get_error(self.ssl, ret) };
            match code {
                sys::SSL_ERROR_ZERO_RETURN => return Ok(0),
                sys::SSL_ERROR_WANT_READ | sys::SSL_ERROR_WANT_WRITE => {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                sys::SSL_ERROR_SYSCALL if ret == 0 => return Ok(0),
                _ => return Err(io::Error::other(imp_last_error())),
            }
        }
        Err(io::Error::from(io::ErrorKind::WouldBlock))
    }
}

#[cfg(nexa_tls_available)]
impl Write for TlsStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let len = buf.len().min(i32::MAX as usize) as i32;
        for _ in 0..2 {
            // SAFETY: `ssl` is live; `buf` is valid for `len` bytes.
            let ret = unsafe { sys::SSL_write(self.ssl, buf.as_ptr() as *const _, len) };
            if ret > 0 {
                return Ok(ret as usize);
            }
            // SAFETY: live SSL object.
            let code = unsafe { sys::SSL_get_error(self.ssl, ret) };
            match code {
                sys::SSL_ERROR_WANT_READ | sys::SSL_ERROR_WANT_WRITE => {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                _ => return Err(io::Error::other(imp_last_error())),
            }
        }
        Err(io::Error::from(io::ErrorKind::WouldBlock))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(nexa_tls_available)]
impl Drop for TlsStream {
    fn drop(&mut self) {
        // SAFETY: `ssl` is live exactly once; a best-effort close_notify is
        // attempted, then the object is freed before the socket (field order).
        unsafe {
            sys::SSL_shutdown(self.ssl);
            sys::SSL_free(self.ssl);
        }
    }
}

#[cfg(nexa_tls_available)]
impl Transport for TlsStream {
    fn peer_addr(&self) -> SocketAddr {
        self.tcp.peer_addr()
    }

    fn kind(&self) -> &'static str {
        "tls"
    }

    fn shutdown_write(&self) {
        let _ = self.tcp.shutdown_write();
    }

    fn set_timeouts(&self, read: Option<Duration>, write: Option<Duration>) {
        let _ = self.tcp.set_read_timeout(read);
        let _ = self.tcp.set_write_timeout(write);
    }
}

// ---------------------------------------------------------------------------
// Fallback when the host has no OpenSSL 3
// ---------------------------------------------------------------------------

/// TLS endpoint stub used when the build host has no OpenSSL 3 libraries.
#[cfg(not(nexa_tls_available))]
#[derive(Debug)]
pub struct TlsAcceptor {
    config: ServerConfig,
}

#[cfg(not(nexa_tls_available))]
impl TlsAcceptor {
    /// Always returns [`TlsError::Unavailable`].
    pub fn new(config: ServerConfig) -> TlsResult<TlsAcceptor> {
        Err(TlsError::Unavailable).map(|_: ()| TlsAcceptor { config })
    }

    /// Configuration in use.
    pub fn config(&self) -> &ServerConfig {
        &self.config
    }

    /// Always returns [`TlsError::Unavailable`].
    pub fn accept(&self, _stream: TcpStream) -> TlsResult<TlsStream> {
        Err(TlsError::Unavailable)
    }
}

/// TLS connection stub (never constructed without OpenSSL).
#[cfg(not(nexa_tls_available))]
#[derive(Debug)]
pub struct TlsStream {
    info: HandshakeInfo,
}

#[cfg(not(nexa_tls_available))]
impl Read for TlsStream {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other("TLS unavailable"))
    }
}

#[cfg(not(nexa_tls_available))]
impl Write for TlsStream {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::other("TLS unavailable"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(not(nexa_tls_available))]
impl Transport for TlsStream {
    fn peer_addr(&self) -> SocketAddr {
        SocketAddr::from(([0, 0, 0, 0], 0))
    }

    fn kind(&self) -> &'static str {
        "tls-unavailable"
    }
}

/// True when this build links a TLS implementation.
pub const fn is_available() -> bool {
    cfg!(nexa_tls_available)
}

/// OpenSSL version string, or `"unavailable"`.
pub fn library_version() -> &'static str {
    option_env!("NEXA_OPENSSL_VERSION").unwrap_or(if is_available() {
        "OpenSSL 3 (system)"
    } else {
        "unavailable"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn availability_report_is_explicit() {
        // The environment either has OpenSSL 3 or the API must report it.
        assert_eq!(is_available(), cfg!(nexa_tls_available));
        assert!(!library_version().is_empty());
    }

    #[test]
    fn missing_files_are_reported_as_io_errors() {
        let config = ServerConfig::new("/nonexistent/cert.pem", "/nonexistent/key.pem");
        match TlsAcceptor::new(config) {
            Err(TlsError::Io(context, _)) => assert!(context.contains("/nonexistent/cert.pem")),
            Err(other) => panic!("unexpected error: {other}"),
            Ok(_) => panic!("must not succeed with missing files"),
        }
    }

    #[test]
    fn empty_server_name_is_rejected() {
        match TlsConnector::new(ClientConfig::insecure("")) {
            Err(TlsError::Configuration(message)) => assert!(message.contains("server_name")),
            Err(other) => panic!("unexpected error: {other}"),
            Ok(_) => panic!("must not accept an empty server name"),
        }
    }
}
