//! TCP listeners, connections and the transport abstraction.

use std::fmt;
use std::io::{Read, Write};
use std::net::{
    Shutdown, SocketAddr, TcpListener as StdTcpListener, TcpStream as StdTcpStream, ToSocketAddrs,
};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nexa_runtime_core::resource::lock;
use nexa_runtime_core::{ResourceClass, ResourceGuard, ResourceRegistry};

use crate::error::{NetError, NetErrorKind, NetResult};

/// Socket and connection limits.
#[derive(Debug, Clone, Copy)]
pub struct NetConfig {
    /// Deadline for establishing a connection.
    pub connect_timeout: Duration,
    /// Per-read deadline (also bounds slow-loris attacks in the HTTP server).
    pub read_timeout: Duration,
    /// Per-write deadline.
    pub write_timeout: Duration,
    /// Maximum simultaneously accepted connections (per [`NetStack`]).
    pub max_connections: usize,
    /// Disable Nagle (lower latency for small responses).
    pub nodelay: bool,
    /// Half-close the write side on drop instead of a hard reset.
    pub graceful_close: bool,
}

impl Default for NetConfig {
    fn default() -> Self {
        NetConfig {
            connect_timeout: Duration::from_secs(5),
            read_timeout: Duration::from_secs(15),
            write_timeout: Duration::from_secs(15),
            max_connections: 1024,
            nodelay: true,
            graceful_close: true,
        }
    }
}

impl NetConfig {
    /// Builder: read/write/connect deadlines.
    pub fn with_timeouts(mut self, connect: Duration, read: Duration, write: Duration) -> Self {
        self.connect_timeout = connect;
        self.read_timeout = read;
        self.write_timeout = write;
        self
    }

    /// Builder: connection ceiling.
    pub fn with_max_connections(mut self, max: usize) -> Self {
        self.max_connections = max;
        self
    }
}

/// Live connection counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConnectionStats {
    /// Connections accepted or dialled.
    pub opened: u64,
    /// Connections closed.
    pub closed: u64,
    /// Currently open.
    pub live: u64,
    /// Connections refused because of the limit.
    pub rejected: u64,
    /// Bytes read across all connections.
    pub bytes_read: u64,
    /// Bytes written across all connections.
    pub bytes_written: u64,
}

impl ConnectionStats {
    /// Renders one greppable line.
    pub fn render(&self) -> String {
        format!(
            "connections opened={} closed={} live={} rejected={} bytes_read={} bytes_written={}",
            self.opened, self.closed, self.live, self.rejected, self.bytes_read, self.bytes_written
        )
    }
}

#[derive(Debug, Default)]
struct Tracker {
    opened: AtomicU64,
    closed: AtomicU64,
    live: AtomicUsize,
    rejected: AtomicU64,
    bytes_read: AtomicU64,
    bytes_written: AtomicU64,
}

impl Tracker {
    fn snapshot(&self) -> ConnectionStats {
        ConnectionStats {
            opened: self.opened.load(Ordering::Relaxed),
            closed: self.closed.load(Ordering::Relaxed),
            live: self.live.load(Ordering::Relaxed) as u64,
            rejected: self.rejected.load(Ordering::Relaxed),
            bytes_read: self.bytes_read.load(Ordering::Relaxed),
            bytes_written: self.bytes_written.load(Ordering::Relaxed),
        }
    }
}

/// Socket factory bound to one configuration and (optionally) the runtime's
/// resource ledger.
#[derive(Debug, Clone)]
pub struct NetStack {
    config: NetConfig,
    ledger: Option<Arc<ResourceRegistry>>,
    tracker: Arc<Tracker>,
    shutting_down: Arc<AtomicBool>,
}

impl NetStack {
    /// New stack with no ledger integration (accounting via [`ConnectionStats`]).
    pub fn new(config: NetConfig) -> NetStack {
        NetStack {
            config,
            ledger: None,
            tracker: Arc::new(Tracker::default()),
            shutting_down: Arc::new(AtomicBool::new(false)),
        }
    }

    /// New stack that also counts sockets in the runtime resource ledger, so
    /// `max_live` limits are enforced for `Socket` class entries.
    pub fn with_ledger(config: NetConfig, ledger: Arc<ResourceRegistry>) -> NetStack {
        NetStack {
            config,
            ledger: Some(ledger),
            tracker: Arc::new(Tracker::default()),
            shutting_down: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Configuration in use.
    pub fn config(&self) -> NetConfig {
        self.config
    }

    /// Connection counters.
    pub fn stats(&self) -> ConnectionStats {
        self.tracker.snapshot()
    }

    /// Marks the stack as shutting down: `accept` returns
    /// [`NetErrorKind::ShuttingDown`] instead of blocking.
    pub fn begin_shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
    }

    /// True once [`NetStack::begin_shutdown`] was called.
    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    fn acquire(&self, what: &str) -> NetResult<ResourceGuard> {
        let stats = self.tracker.snapshot();
        if stats.live as usize >= self.config.max_connections {
            self.tracker.rejected.fetch_add(1, Ordering::Relaxed);
            return Err(NetError::new(
                NetErrorKind::ResourceLimit,
                format!(
                    "connection limit reached ({}/{}) while opening {what}",
                    stats.live, self.config.max_connections
                ),
            ));
        }
        match &self.ledger {
            Some(ledger) => ledger
                .acquire(ResourceClass::Socket, 0)
                .map_err(|err| NetError::new(NetErrorKind::ResourceLimit, err.flattened())),
            None => Ok(ResourceGuard::detached(ResourceClass::Socket)),
        }
    }

    /// Binds a TCP listener (counted as one `Socket`).
    pub fn bind(&self, addr: impl ToSocketAddrs) -> NetResult<TcpListener> {
        let guard = self.acquire("listener")?;
        let listener = StdTcpListener::bind(addr).map_err(|err| NetError::io("bind", err))?;
        let local = listener
            .local_addr()
            .map_err(|err| NetError::io("local_addr", err))?;
        Ok(TcpListener {
            inner: listener,
            local,
            stack: self.clone(),
            guard,
        })
    }

    /// Dials a TCP connection with the configured connect deadline.
    pub fn connect(&self, addr: impl ToSocketAddrs) -> NetResult<TcpStream> {
        self.connect_one(addr, self.config.connect_timeout)
    }

    /// Dials with an explicit deadline (overrides the configuration).
    pub fn connect_one(&self, addr: impl ToSocketAddrs, timeout: Duration) -> NetResult<TcpStream> {
        let guard = self.acquire("outbound connection")?;
        let mut last_error = None;
        for candidate in addr
            .to_socket_addrs()
            .map_err(|err| NetError::io("resolve", err))?
        {
            match StdTcpStream::connect_timeout(&candidate, timeout) {
                Ok(stream) => {
                    return self.wrap(stream, guard);
                }
                Err(err) => last_error = Some(err),
            }
        }
        Err(match last_error {
            Some(err) => NetError::io("connect", err),
            None => NetError::new(NetErrorKind::Resolution, "address resolved to no sockets"),
        })
    }

    fn wrap(&self, stream: StdTcpStream, guard: ResourceGuard) -> NetResult<TcpStream> {
        if self.config.nodelay {
            // Best effort: some platforms reject it on unusual sockets.
            let _ = stream.set_nodelay(true);
        }
        stream
            .set_read_timeout(Some(self.config.read_timeout))
            .map_err(|err| NetError::io("set_read_timeout", err))?;
        stream
            .set_write_timeout(Some(self.config.write_timeout))
            .map_err(|err| NetError::io("set_write_timeout", err))?;
        let peer = stream
            .peer_addr()
            .map_err(|err| NetError::io("peer_addr", err))?;
        let local = stream
            .local_addr()
            .map_err(|err| NetError::io("local_addr", err))?;
        self.tracker.opened.fetch_add(1, Ordering::Relaxed);
        self.tracker.live.fetch_add(1, Ordering::Relaxed);
        Ok(TcpStream {
            inner: stream,
            peer,
            local,
            tracker: Arc::clone(&self.tracker),
            guard: Mutex::new(Some(guard)),
            read_bytes: AtomicU64::new(0),
            written_bytes: AtomicU64::new(0),
            graceful_close: self.config.graceful_close,
        })
    }
}

/// A bound TCP listener.
#[derive(Debug)]
pub struct TcpListener {
    inner: StdTcpListener,
    local: SocketAddr,
    stack: NetStack,
    guard: ResourceGuard,
}

impl TcpListener {
    /// Address the listener is bound to.
    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }

    /// True when the listener is counted in a runtime resource ledger.
    pub fn tracked(&self) -> bool {
        !self.guard.is_detached()
    }

    /// Blocks until a connection is accepted.
    ///
    /// Returns [`NetErrorKind::ShuttingDown`] after [`NetStack::begin_shutdown`],
    /// which lets an accept loop observe shutdown without a wakeup connection.
    pub fn accept(&self) -> NetResult<TcpStream> {
        if self.stack.is_shutting_down() {
            return Err(NetError::new(
                NetErrorKind::ShuttingDown,
                "listener is shutting down",
            ));
        }
        let guard = self.stack.acquire("accepted connection")?;
        let (stream, _peer) = self
            .inner
            .accept()
            .map_err(|err| NetError::io("accept", err))?;
        self.stack.wrap(stream, guard)
    }

    /// Accepts with the listener in non-blocking mode, returning `Ok(None)` when
    /// nothing is pending. Used by poll-style accept loops.
    pub fn try_accept(&self, poll: Duration) -> NetResult<Option<TcpStream>> {
        if self.stack.is_shutting_down() {
            return Err(NetError::new(
                NetErrorKind::ShuttingDown,
                "listener is shutting down",
            ));
        }
        self.inner
            .set_nonblocking(true)
            .map_err(|err| NetError::io("set_nonblocking", err))?;
        let result = match self.inner.accept() {
            Ok((stream, _)) => {
                stream
                    .set_nonblocking(false)
                    .map_err(|err| NetError::io("set_nonblocking", err))?;
                let guard = self.stack.acquire("accepted connection")?;
                self.stack.wrap(stream, guard).map(Some)
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(poll);
                Ok(None)
            }
            Err(err) => Err(NetError::io("accept", err)),
        };
        // Restore blocking mode for later `accept` calls.
        let _ = self.inner.set_nonblocking(false);
        result
    }

    /// Raw pointer-free access to the underlying listener (for `set_ttl` etc.).
    pub fn inner(&self) -> &StdTcpListener {
        &self.inner
    }
}

/// An established TCP connection.
#[derive(Debug)]
pub struct TcpStream {
    inner: StdTcpStream,
    peer: SocketAddr,
    local: SocketAddr,
    tracker: Arc<Tracker>,
    guard: Mutex<Option<ResourceGuard>>,
    read_bytes: AtomicU64,
    written_bytes: AtomicU64,
    graceful_close: bool,
}

impl TcpStream {
    /// Peer address.
    pub fn peer_addr(&self) -> SocketAddr {
        self.peer
    }

    /// Local address.
    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }

    /// Bytes read on this connection.
    pub fn bytes_read(&self) -> u64 {
        self.read_bytes.load(Ordering::Relaxed)
    }

    /// Bytes written on this connection.
    pub fn bytes_written(&self) -> u64 {
        self.written_bytes.load(Ordering::Relaxed)
    }

    /// Overrides the read deadline for the next operation.
    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> NetResult<()> {
        self.inner
            .set_read_timeout(timeout)
            .map_err(|err| NetError::io("set_read_timeout", err))
    }

    /// Overrides the write deadline for the next operation.
    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> NetResult<()> {
        self.inner
            .set_write_timeout(timeout)
            .map_err(|err| NetError::io("set_write_timeout", err))
    }

    /// Shuts down the write half (HTTP `Connection: close` friendly).
    pub fn shutdown_write(&self) -> NetResult<()> {
        self.inner
            .shutdown(Shutdown::Write)
            .map_err(|err| NetError::io("shutdown", err))
    }

    /// Borrows the underlying stream (for TLS hand-off).
    pub fn std_stream(&self) -> &StdTcpStream {
        &self.inner
    }
}

impl Read for TcpStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.inner.read(buf) {
            Ok(n) => {
                self.read_bytes.fetch_add(n as u64, Ordering::Relaxed);
                self.tracker
                    .bytes_read
                    .fetch_add(n as u64, Ordering::Relaxed);
                Ok(n)
            }
            Err(err) => Err(err),
        }
    }
}

impl Write for TcpStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self.inner.write(buf) {
            Ok(n) => {
                self.written_bytes.fetch_add(n as u64, Ordering::Relaxed);
                self.tracker
                    .bytes_written
                    .fetch_add(n as u64, Ordering::Relaxed);
                Ok(n)
            }
            Err(err) => Err(err),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

impl Drop for TcpStream {
    fn drop(&mut self) {
        if self.graceful_close {
            // Half-close first so the peer sees FIN rather than RST.
            let _ = self.inner.shutdown(Shutdown::Write);
        }
        self.tracker.closed.fetch_add(1, Ordering::Relaxed);
        self.tracker.live.fetch_sub(1, Ordering::Relaxed);
        if let Some(guard) = lock(&self.guard).take() {
            drop(guard);
        }
    }
}

/// Read+write transport used by the HTTP layer, so plain TCP and TLS streams are
/// interchangeable.
pub trait Transport: Read + Write + Send {
    /// Peer address for logging (TLS streams reuse the TCP peer).
    fn peer_addr(&self) -> SocketAddr;

    /// Short transport name (`tcp`, `tls`).
    fn kind(&self) -> &'static str;

    /// Half-closes the write side, if supported.
    fn shutdown_write(&self) {}

    /// Overrides read/write deadlines where the transport supports it.
    fn set_timeouts(&self, _read: Option<Duration>, _write: Option<Duration>) {}
}

impl Transport for TcpStream {
    fn peer_addr(&self) -> SocketAddr {
        self.peer
    }

    fn kind(&self) -> &'static str {
        "tcp"
    }

    fn shutdown_write(&self) {
        let _ = TcpStream::shutdown_write(self);
    }

    fn set_timeouts(&self, read: Option<Duration>, write: Option<Duration>) {
        let _ = self.set_read_timeout(read);
        let _ = self.set_write_timeout(write);
    }
}

impl Transport for Box<dyn Transport> {
    fn peer_addr(&self) -> SocketAddr {
        (**self).peer_addr()
    }

    fn kind(&self) -> &'static str {
        (**self).kind()
    }

    fn shutdown_write(&self) {
        (**self).shutdown_write()
    }

    fn set_timeouts(&self, read: Option<Duration>, write: Option<Duration>) {
        (**self).set_timeouts(read, write)
    }
}

impl fmt::Display for NetStack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let stats = self.stats();
        write!(f, "net[{}]", stats.render())
    }
}
