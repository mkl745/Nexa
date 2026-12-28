//! Design-only platform stub (PD-17): same interface as `sys_linux`, but
//! every entry point fails closed with `io::ErrorKind::Unsupported`.
//! kqueue is NOT implemented and NOT verified (no macOS host in 13B).
//! This file contains no `unsafe`.

use std::io;
use std::os::unix::io::RawFd;

pub(crate) const EPOLLIN: u32 = 0x001;
pub(crate) const EPOLLOUT: u32 = 0x004;
pub(crate) const EPOLLERR: u32 = 0x008;
pub(crate) const EPOLLHUP: u32 = 0x010;
pub(crate) const EPOLLRDHUP: u32 = 0x2000;

pub(crate) const MAX_EVENTS: usize = 64;

#[repr(C, packed(4))]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct EpollEvent {
    pub events: u32,
    pub data: u64,
}

fn unsupported<T>(what: &'static str) -> io::Result<T> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "nexa-reactor: {what} unavailable — kqueue backend is design-only and unverified (ADR-0053/PD-17)"
        ),
    ))
}

pub(crate) fn create_epoll() -> io::Result<std::os::unix::io::OwnedFd> {
    unsupported("epoll backend")
}

pub(crate) fn create_eventfd() -> io::Result<std::os::unix::io::OwnedFd> {
    unsupported("eventfd backend")
}

pub(crate) fn ctl_add(_epfd: RawFd, _fd: RawFd, _event: &mut EpollEvent) -> io::Result<()> {
    unsupported("epoll_ctl(ADD)")
}

pub(crate) fn ctl_mod(_epfd: RawFd, _fd: RawFd, _event: &mut EpollEvent) -> io::Result<()> {
    unsupported("epoll_ctl(MOD)")
}

pub(crate) fn ctl_del(_epfd: RawFd, _fd: RawFd) -> io::Result<()> {
    unsupported("epoll_ctl(DEL)")
}

pub(crate) fn wait(
    _epfd: RawFd,
    _buf: &mut [EpollEvent; MAX_EVENTS],
    _timeout_ms: i32,
) -> io::Result<usize> {
    unsupported("epoll_wait")
}

pub(crate) fn set_nonblocking(_fd: RawFd) -> io::Result<()> {
    unsupported("fcntl(O_NONBLOCK)")
}
