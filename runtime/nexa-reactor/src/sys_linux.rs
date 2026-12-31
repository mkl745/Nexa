//! Linux epoll / eventfd / fcntl FFI boundary (raw `extern "C"`, no `libc`).
//!
//! ADR-0053, PD-15/PD-18: hand-written declarations only. Every `unsafe`
//! site in this file is recorded in `tools/security/unsafe_baseline.json`
//! with a PD-3 disposition (≤ 12 sites for the whole reactor carve-out; this
//! file currently carries 9).
//!
//! `epoll_event` is **packed to 4 bytes** on little-endian Linux (measured
//! on x86_64: `sizeof == 12`, `events @ 0`, `data @ 4`), so this crate uses
//! `#[repr(C, packed(4))]` and rejects big-endian targets at compile time —
//! the kernel uapi reverses the field order there.
//!
//! The wakeup channel is an `eventfd(2)`: the reactor writes one 8-byte
//! counter value to interrupt `epoll_wait` from another thread. All file
//! descriptors are wrapped in `OwnedFd` immediately after creation, so
//! `Drop` replaces manual `close(2)` calls and no `close` declaration is
//! needed here.

#[cfg(target_endian = "big")]
compile_error!(
    "big-endian Linux reverses epoll_event's field order; unverified and unsupported in 13B (see ADR-0053)"
);

use std::io;
use std::os::unix::io::{FromRawFd, OwnedFd, RawFd};

pub(crate) const EPOLLIN: u32 = 0x001;
pub(crate) const EPOLLOUT: u32 = 0x004;
pub(crate) const EPOLLERR: u32 = 0x008;
pub(crate) const EPOLLHUP: u32 = 0x010;
pub(crate) const EPOLLRDHUP: u32 = 0x2000;

const EPOLL_CTL_ADD: i32 = 1;
const EPOLL_CTL_DEL: i32 = 2;
const EPOLL_CTL_MOD: i32 = 3;

const EPOLL_CLOEXEC: i32 = 0x0008_0000;
const EFD_CLOEXEC: i32 = 0x0008_0000;
const EFD_NONBLOCK: i32 = 0x0000_0800;
const O_NONBLOCK: i32 = 0x0000_0800;
const F_GETFL: i32 = 3;
const F_SETFL: i32 = 4;

/// Maximum number of events returned per `epoll_wait` call.
pub(crate) const MAX_EVENTS: usize = 64;

/// `union epoll_data` flattened to its `u64` member — the only member this
/// crate uses. A plain integer, so any bit pattern from the kernel is valid.
#[repr(C, packed(4))]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct EpollEvent {
    pub events: u32,
    pub data: u64,
}

unsafe extern "C" {
    fn epoll_create1(flags: i32) -> i32;
    fn epoll_ctl(epfd: i32, op: i32, fd: i32, event: *mut EpollEvent) -> i32;
    fn epoll_wait(epfd: i32, events: *mut EpollEvent, maxevents: i32, timeout: i32) -> i32;
    fn eventfd(initval: u32, flags: i32) -> i32;
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
}

/// Wraps a raw fd returned by a successful `*_create*`/`eventfd` call in
/// `OwnedFd`. Single unsafe site shared by both creators; sound because the
/// callers pass only fds they own exclusively and know are ≥ 0.
fn fd_to_owned(fd: RawFd, _what: &'static str) -> io::Result<OwnedFd> {
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fd` was returned by a kernel create call in this function's
    // callers, is not shared, and is uniquely owned by the new `OwnedFd`.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// Creates the epoll fd (`EPOLL_CLOEXEC`) and the eventfd wakeup channel.
/// Both fds are then owned by safe `OwnedFd` values.
pub(crate) fn create_epoll() -> io::Result<OwnedFd> {
    // SAFETY: `epoll_create1` with EPOLL_CLOEXEC has no pointer arguments;
    // failures are reported via -1 and turned into `io::Error`.
    let fd = unsafe { epoll_create1(EPOLL_CLOEXEC) };
    fd_to_owned(fd, "epoll_create1")
}

pub(crate) fn create_eventfd() -> io::Result<OwnedFd> {
    // SAFETY: `eventfd` with EFD_CLOEXEC|EFD_NONBLOCK has no pointer
    // arguments; failures are reported via -1 and turned into `io::Error`.
    let fd = unsafe { eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK) };
    fd_to_owned(fd, "eventfd")
}

pub(crate) fn ctl_add(epfd: RawFd, fd: RawFd, event: &mut EpollEvent) -> io::Result<()> {
    // SAFETY: `event` points to a valid repr(C) `EpollEvent` owned by the
    // caller, valid for the duration of the call; `epfd` and `fd` are live,
    // owned fds at the call site.
    let r = unsafe { epoll_ctl(epfd, EPOLL_CTL_ADD, fd, event) };
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub(crate) fn ctl_mod(epfd: RawFd, fd: RawFd, event: &mut EpollEvent) -> io::Result<()> {
    // SAFETY: same argument-validity contract as `ctl_add`.
    let r = unsafe { epoll_ctl(epfd, EPOLL_CTL_MOD, fd, event) };
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub(crate) fn ctl_del(epfd: RawFd, fd: RawFd) -> io::Result<()> {
    // SAFETY: Linux ≥ 2.6.9 ignores the `event` argument for EPOLL_CTL_DEL;
    // NULL is passed and never dereferenced. `epfd`/`fd` are live fds.
    let r = unsafe { epoll_ctl(epfd, EPOLL_CTL_DEL, fd, std::ptr::null_mut()) };
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Waits for events; returns the number of events written into `buf`.
/// `buf` may be an uninitialized fixed-size array — the kernel writes at
/// most `buf.len()` elements.
pub(crate) fn wait(
    epfd: RawFd,
    buf: &mut [EpollEvent; MAX_EVENTS],
    timeout_ms: i32,
) -> io::Result<usize> {
    // SAFETY: `buf` is a valid, writable region of `MAX_EVENTS *
    // size_of::<EpollEvent>()` bytes for the duration of the call. The kernel
    // writes at most `buf.len()` elements; no Rust memory crosses the
    // boundary beyond that region.
    let n = unsafe { epoll_wait(epfd, buf.as_mut_ptr(), MAX_EVENTS as i32, timeout_ms) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(n as usize)
}

/// Reads the current descriptor status flags and ORs in `O_NONBLOCK`.
/// Required for reactor readiness semantics (level-triggered).
pub(crate) fn set_nonblocking(fd: RawFd) -> io::Result<()> {
    // SAFETY: `fcntl(F_GETFL)` takes no variadic argument; the file
    // descriptor is live at the call site.
    let flags = unsafe { fcntl(fd, F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fcntl(F_SETFL, flags: c_int)` — variadic argument passed as
    // c_int, matching the kernel ABI for F_SETFL. The file descriptor is
    // live at the call site.
    let r = unsafe { fcntl(fd, F_SETFL, flags | O_NONBLOCK) };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
