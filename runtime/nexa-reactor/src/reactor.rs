//! Readiness registry, interest tokens and the public `Reactor` API.
//!
//! This module is **safe code**. It owns no raw file descriptors except by
//! delegating to `sys` (Linux: `epoll`; other Unix: design-only stub) — on other
//! stub that reports `ReactorError::UnsupportedPlatform` (fail-closed;
//! kqueue is design-only and unverified, PD-17).
//!
//! ## Interest tokens
//!
//! `InterestId` carries `(slot: u32, generation: u32)`. The token is encoded
//! into `epoll_event.data` as `(generation << 32) | slot` so a readiness
//! event can be attributed fail-closed: an event whose slot was freed (or
//! whose generation does not match the slot's current generation) is dropped
//! silently. Generations wrap at 2^32; the ABA window is documented and
//! carries no memory-safety consequence (worst case: a readiness event is
//! attributed to a re-registered fd, which the worker treats as an ordinary
//! readiness event). Slot `u32::MAX` is never allocated, so the internal
//! wakeup sentinel `u64::MAX` cannot collide with a real token.
//!
//! ## File descriptor ownership
//!
//! The reactor does **not** own registered fds: the caller keeps them open
//! until `Reactor::deregister` (or drops them — the kernel removes closed
//! fds from the epoll set automatically). Dropping the `Reactor` closes the
//! epoll instance and the internal eventfd; registered fds are unaffected.

use std::cell::Cell;
use std::fmt;
use std::marker::PhantomData;
use std::os::unix::io::{AsRawFd, OwnedFd, RawFd};
use std::io::{self, Write};
use std::time::Duration;

use crate::sys;

/// Sentinel `data` value recorded in `epoll_event` for the reactor's own
/// wakeup eventfd. Slot `u32::MAX` is never allocated, so real tokens
/// (encoded as `(generation << 32) | slot`) can never equal this value.
const WAKE_SENTINEL: u64 = u64::MAX;

/// Token identifying a registered interest. `generation` makes stale tokens
/// fail closed after slot reuse (same pattern as ADR-0020).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InterestId {
    slot: u32,
    generation: u32,
}

impl InterestId {
    /// Slot index (diagnostic only; never use it as an authorization).
    pub fn slot(&self) -> u32 {
        self.slot
    }
}

/// Which readiness is requested. Level-triggered: the reactor reports the
/// condition whenever it holds; callers loop I/O until `WouldBlock`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InterestSet {
    /// Report when the fd is readable (incl. hang-up conditions).
    pub readable: bool,
    /// Report when the fd is writable.
    pub writable: bool,
}

impl InterestSet {
    /// Both directions (common for sockets).
    pub fn both() -> Self {
        Self {
            readable: true,
            writable: true,
        }
    }

    /// Read side only.
    pub fn read() -> Self {
        Self {
            readable: true,
            writable: false,
        }
    }

    /// Write side only.
    pub fn write() -> Self {
        Self {
            readable: false,
            writable: true,
        }
    }

    fn is_empty(&self) -> bool {
        !self.readable && !self.writable
    }

    fn to_epoll_events(&self) -> u32 {
        let mut ev = sys::EPOLLERR | sys::EPOLLHUP | sys::EPOLLRDHUP;
        if self.readable {
            ev |= sys::EPOLLIN;
        }
        if self.writable {
            ev |= sys::EPOLLOUT;
        }
        ev
    }

    fn encode(slot: usize, generation: u32) -> u64 {
        ((generation as u64) << 32) | slot as u64
    }

    fn decode(data: u64) -> (usize, u32) {
        (((data & 0xFFFF_FFFF) as usize), (data >> 32) as u32)
    }
}

/// What happened to a registered fd, as reported by the kernel.
///
/// `hangup`/`error` are delivered together with readable and writable
/// readiness so workers can drain or close the fd — the worker, not the
/// reactor, decides the protocol outcome.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Readiness {
    /// Kernel reports the fd readable (or an EOF condition via RDHUP).
    pub readable: bool,
    /// Kernel reports the fd writable.
    pub writable: bool,
    /// Peer closed its write side (`EPOLLRDHUP`) or the fd hung up.
    pub hangup: bool,
    /// Kernel reported an error condition (`EPOLLERR`).
    pub error: bool,
}

/// Errors returned by the reactor.
#[derive(Debug)]
pub enum ReactorError {
    /// Underlying syscall failed.
    Io(io::Error),
    /// The interest token is stale (slot reused or deregistered).
    StaleInterest,
    /// The interest set is empty; at least one direction is required.
    EmptyInterest,
    /// Platform backend not implemented/verified (macOS kqueue: design-only).
    UnsupportedPlatform,
}

impl fmt::Display for ReactorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReactorError::Io(e) => write!(f, "reactor i/o error: {e}"),
            ReactorError::StaleInterest => write!(f, "stale interest token"),
            ReactorError::EmptyInterest => write!(f, "interest set is empty"),
            ReactorError::UnsupportedPlatform => {
                write!(
                    f,
                    "reactor backend not available on this platform (kqueue is design-only; see ADR-0053/PD-17)"
                )
            }
        }
    }
}

impl std::error::Error for ReactorError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ReactorError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for ReactorError {
    fn from(e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::Unsupported {
            ReactorError::UnsupportedPlatform
        } else {
            ReactorError::Io(e)
        }
    }
}

#[derive(Debug)]
struct Slot {
    generation: u32,
    fd: Option<RawFd>,
}

/// Clonable handle used to interrupt another thread's `Reactor::wait`
/// (e.g. the reactor thread owned by the server while a shutdown thread
/// needs to rouse it). `Clone`, `Send`, `Sync` — thread-safe by construction
/// (the eventfd is duplicated with `File::try_clone`; no `unsafe`).
#[derive(Debug)]
pub struct WakeHandle {
    file: std::fs::File,
}

impl WakeHandle {
    /// Posts the wakeup counter. Safe to call from any thread, any number of times.
    pub fn wake(&self) -> io::Result<()> {
        let mut file = &self.file;
        file.write_all(&1u64.to_ne_bytes())
    }
}

/// Level-triggered epoll reactor. `Send` but deliberately **not** `Sync`:
/// only the reactor thread may call `Reactor::wait`.
#[derive(Debug)]
pub struct Reactor {
    epfd: OwnedFd,
    wake: std::fs::File,
    slots: Vec<Slot>,
    free: Vec<u32>,
    // Cell<()> is Send but not Sync → Reactor is Send but not Sync, with no
    // unsafe impl (PD-18: zero unsafe_impl in this crate).
    _not_sync: PhantomData<Cell<()>>,
}

impl Reactor {
    /// Creates the epoll instance and its internal wakeup eventfd, and
    /// registers the wakeup channel as a sentinel interest.
    pub fn new() -> Result<Self, ReactorError> {
        let epfd = sys::create_epoll()?;
        let wake_fd = sys::create_eventfd()?;
        let reactor = Reactor {
            epfd,
            wake: std::fs::File::from(wake_fd),
            slots: Vec::new(),
            free: Vec::new(),
            _not_sync: PhantomData,
        };
        let mut ev = sys::EpollEvent {
            events: sys::EPOLLIN,
            data: WAKE_SENTINEL,
        };
        sys::ctl_add(reactor.epfd.as_raw_fd(), reactor.wake.as_raw_fd(), &mut ev)?;
        Ok(reactor)
    }

    /// Registers `fd` for readiness. The fd is set non-blocking as a side
    /// effect (required for readiness semantics); on error, the fd may have
    /// been left non-blocking. The caller keeps ownership of `fd` and must
    /// keep it open until `Reactor::deregister` (or drop it — the kernel
    /// removes closed fds from the epoll set automatically).
    pub fn register(&mut self, fd: RawFd, set: InterestSet) -> Result<InterestId, ReactorError> {
        if set.is_empty() {
            return Err(ReactorError::EmptyInterest);
        }
        sys::set_nonblocking(fd)?;
        let slot = self.alloc_slot()?;
        let generation = self.slots[slot].generation;
        let mut ev = sys::EpollEvent {
            events: set.to_epoll_events(),
            data: InterestSet::encode(slot, generation),
        };
        if let Err(e) = sys::ctl_add(self.epfd.as_raw_fd(), fd, &mut ev) {
            self.free_slot(slot);
            return Err(ReactorError::Io(e));
        }
        self.slots[slot].fd = Some(fd);
        Ok(InterestId {
            slot: slot as u32,
            generation,
        })
    }

    /// Changes the readiness set of an existing interest.
    pub fn modify(&mut self, id: InterestId, set: InterestSet) -> Result<(), ReactorError> {
        if set.is_empty() {
            return Err(ReactorError::EmptyInterest);
        }
        let slot = self.check_token(id)?;
        let fd = self.slots[slot].fd.ok_or(ReactorError::StaleInterest)?;
        let mut ev = sys::EpollEvent {
            events: set.to_epoll_events(),
            data: InterestSet::encode(slot, id.generation),
        };
        sys::ctl_mod(self.epfd.as_raw_fd(), fd, &mut ev)?;
        Ok(())
    }

    /// Deregisters an interest: kernel entry removed, slot freed, generation
    /// bumped. Subsequent use of `id` fails with `ReactorError::StaleInterest`.
    /// The slot is freed even if the kernel call fails, so stale tokens can
    /// never observe or modify the fd through this reactor again.
    pub fn deregister(&mut self, id: InterestId) -> Result<(), ReactorError> {
        let slot = self.check_token(id)?;
        let fd = self.slots[slot].fd.ok_or(ReactorError::StaleInterest)?;
        let result = sys::ctl_del(self.epfd.as_raw_fd(), fd);
        self.free_slot(slot);
        result?;
        Ok(())
    }

    /// Waits for readiness events. `timeout: None` blocks indefinitely
    /// (wake with `Reactor::wake`). On Linux, `EINTR` is retried.
    /// Wakeup events are drained and never surfaced to callers.
    /// Events whose slot was freed since the kernel reported them (or whose
    /// generation no longer matches) are dropped — fail-closed.
    pub fn wait(
        &mut self,
        timeout: Option<Duration>,
    ) -> Result<Vec<(InterestId, Readiness)>, ReactorError> {
        let timeout_ms = match timeout {
            None => -1,
            Some(d) => d.as_millis().min(i32::MAX as u128) as i32,
        };
        let mut buf = [sys::EpollEvent::default(); sys::MAX_EVENTS];
        let n = loop {
            match sys::wait(self.epfd.as_raw_fd(), &mut buf, timeout_ms) {
                Ok(n) => break n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(ReactorError::Io(e)),
            }
        };
        let mut out = Vec::with_capacity(n);
        for ev in buf.iter().take(n) {
            if ev.data == WAKE_SENTINEL {
                self.drain_wake()?;
                continue;
            }
            let (slot, generation) = InterestSet::decode(ev.data);
            let Some(s) = self.slots.get(slot) else {
                continue;
            };
            if s.fd.is_none() || s.generation != generation {
                continue; // stale event: raced with deregister; drop it
            }
            let readiness = Readiness {
                readable: ev.events
                    & (sys::EPOLLIN | sys::EPOLLRDHUP | sys::EPOLLHUP | sys::EPOLLERR)
                    != 0,
                writable: ev.events & (sys::EPOLLOUT | sys::EPOLLHUP | sys::EPOLLERR) != 0,
                hangup: ev.events & (sys::EPOLLRDHUP | sys::EPOLLHUP) != 0,
                error: ev.events & sys::EPOLLERR != 0,
            };
            out.push((
                InterestId {
                    slot: slot as u32,
                    generation,
                },
                readiness,
            ));
        }
        Ok(out)
    }

    /// Interrupts a blocked `Reactor::wait` (same-thread wakeup; useful
    /// for tests and same-thread state changes).
    pub fn wake(&self) -> io::Result<()> {
        let mut wake = &self.wake;
        wake.write_all(&1u64.to_ne_bytes())
    }

    /// Returns a `WakeHandle` duplicated from the internal eventfd. Obtain
    /// it **before** moving the reactor into its waiting thread; use it to
    /// wake the reactor from any other thread (the normal server pattern:
    /// the shutdown path rouses the reactor thread).
    pub fn wake_handle(&self) -> io::Result<WakeHandle> {
        Ok(WakeHandle {
            file: self.wake.try_clone()?,
        })
    }

    fn drain_wake(&mut self) -> Result<(), ReactorError> {
        use std::io::Read;
        // EFD_NONBLOCK: read until EAGAIN/WouldBlock. Each read returns one
        // 8-byte counter; failing to read means someone else drained it — not an error.
        let mut buf = [0u8; 8];
        loop {
            match self.wake.read(&mut buf) {
                Ok(8) => continue,
                Ok(_) => break,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(ReactorError::Io(e)),
            }
        }
        Ok(())
    }

    fn alloc_slot(&mut self) -> Result<usize, ReactorError> {
        if let Some(i) = self.free.pop() {
            return Ok(i as usize);
        }
        if self.slots.len() >= (u32::MAX as usize - 1) {
            return Err(ReactorError::Io(io::Error::new(
                io::ErrorKind::OutOfMemory,
                "reactor interest table is full",
            )));
        }
        self.slots.push(Slot {
            generation: 1,
            fd: None,
        });
        Ok(self.slots.len() - 1)
    }

    fn free_slot(&mut self, slot: usize) {
        self.slots[slot].fd = None;
        self.slots[slot].generation = self.slots[slot].generation.wrapping_add(1);
        self.free.push(slot as u32);
    }

    fn check_token(&self, id: InterestId) -> Result<usize, ReactorError> {
        let slot = id.slot as usize;
        match self.slots.get(slot) {
            Some(s) if s.fd.is_some() && s.generation == id.generation => Ok(slot),
            _ => Err(ReactorError::StaleInterest),
        }
    }
}
