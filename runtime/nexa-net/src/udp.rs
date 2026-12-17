//! Blocking UDP sockets with deadlines.

use std::net::{SocketAddr, ToSocketAddrs, UdpSocket as StdUdpSocket};
use std::time::Duration;

use crate::error::{NetError, NetErrorKind, NetResult};

/// A UDP socket wrapper.
///
/// Datagrams are inherently unreliable: this wrapper adds deadlines and error
/// mapping, and nothing else. No async API, no retransmission.
#[derive(Debug)]
pub struct UdpSocket {
    inner: StdUdpSocket,
}

impl UdpSocket {
    /// Binds a local UDP endpoint.
    pub fn bind(addr: impl ToSocketAddrs, timeout: Duration) -> NetResult<UdpSocket> {
        let inner = StdUdpSocket::bind(addr).map_err(|err| NetError::io("udp bind", err))?;
        inner
            .set_read_timeout(Some(timeout))
            .map_err(|err| NetError::io("udp set_read_timeout", err))?;
        inner
            .set_write_timeout(Some(timeout))
            .map_err(|err| NetError::io("udp set_write_timeout", err))?;
        Ok(UdpSocket { inner })
    }

    /// Local address.
    pub fn local_addr(&self) -> NetResult<SocketAddr> {
        self.inner
            .local_addr()
            .map_err(|err| NetError::io("udp local_addr", err))
    }

    /// Sends one datagram.
    pub fn send_to(&self, buf: &[u8], target: SocketAddr) -> NetResult<usize> {
        self.inner
            .send_to(buf, target)
            .map_err(|err| NetError::io("udp send_to", err))
    }

    /// Receives one datagram, returning the payload length and the sender.
    pub fn recv_from(&self, buf: &mut [u8]) -> NetResult<(usize, SocketAddr)> {
        self.inner
            .recv_from(buf)
            .map_err(|err| NetError::io("udp recv_from", err))
    }

    /// Connects the socket so `send`/`recv` need no address (and the kernel
    /// filters datagrams from other peers).
    pub fn connect(&self, addr: SocketAddr) -> NetResult<()> {
        self.inner
            .connect(addr)
            .map_err(|err| NetError::io("udp connect", err))
    }

    /// Sends on a connected socket.
    pub fn send(&self, buf: &[u8]) -> NetResult<usize> {
        self.inner
            .send(buf)
            .map_err(|err| NetError::io("udp send", err))
    }

    /// Receives on a connected socket.
    pub fn recv(&self, buf: &mut [u8]) -> NetResult<usize> {
        self.inner
            .recv(buf)
            .map_err(|err| NetError::io("udp recv", err))
    }

    /// Overrides the receive deadline.
    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> NetResult<()> {
        self.inner
            .set_read_timeout(timeout)
            .map_err(|err| NetError::io("udp set_read_timeout", err))
    }

    /// True when the last error was a timeout (helper for poll loops).
    pub fn is_timeout(err: &NetError) -> bool {
        err.kind() == NetErrorKind::Timeout
    }
}
