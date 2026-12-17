//! One error vocabulary for every network failure.

use std::fmt;
use std::io;

/// Classification of a network failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetErrorKind {
    /// The operation exceeded its deadline.
    Timeout,
    /// Connect was refused (nothing listening).
    ConnectionRefused,
    /// The peer reset or closed the connection mid-operation.
    ConnectionReset,
    /// The peer closed cleanly (EOF).
    Closed,
    /// Address already in use.
    AddressInUse,
    /// Name resolution failed.
    Resolution,
    /// Address not available on this host.
    AddressNotAvailable,
    /// A configured limit (connections, bytes) was hit.
    ResourceLimit,
    /// The runtime is shutting down.
    ShuttingDown,
    /// Anything else.
    Other,
}

impl NetErrorKind {
    /// Stable machine token used by logs and HTTP error mapping.
    pub fn as_str(self) -> &'static str {
        match self {
            NetErrorKind::Timeout => "timeout",
            NetErrorKind::ConnectionRefused => "connection_refused",
            NetErrorKind::ConnectionReset => "connection_reset",
            NetErrorKind::Closed => "closed",
            NetErrorKind::AddressInUse => "address_in_use",
            NetErrorKind::Resolution => "resolution",
            NetErrorKind::AddressNotAvailable => "address_not_available",
            NetErrorKind::ResourceLimit => "resource_limit",
            NetErrorKind::ShuttingDown => "shutting_down",
            NetErrorKind::Other => "other",
        }
    }

    /// Maps an `io::ErrorKind` onto the network vocabulary.
    pub fn from_io(kind: io::ErrorKind) -> NetErrorKind {
        match kind {
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => NetErrorKind::Timeout,
            io::ErrorKind::ConnectionRefused => NetErrorKind::ConnectionRefused,
            io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe => {
                NetErrorKind::ConnectionReset
            }
            io::ErrorKind::ConnectionAborted => NetErrorKind::ConnectionReset,
            io::ErrorKind::UnexpectedEof => NetErrorKind::Closed,
            io::ErrorKind::AddrInUse => NetErrorKind::AddressInUse,
            io::ErrorKind::AddrNotAvailable => NetErrorKind::AddressNotAvailable,
            io::ErrorKind::PermissionDenied => NetErrorKind::Other,
            _ => NetErrorKind::Other,
        }
    }

    /// True when retrying the operation could succeed.
    pub fn is_retryable(self) -> bool {
        matches!(self, NetErrorKind::Timeout | NetErrorKind::ResourceLimit)
    }
}

/// A network failure with classification and context.
#[derive(Debug)]
pub struct NetError {
    kind: NetErrorKind,
    message: String,
    source: Option<io::Error>,
}

impl NetError {
    /// Builds an error from a classification and message.
    pub fn new(kind: NetErrorKind, message: impl Into<String>) -> Self {
        NetError {
            kind,
            message: message.into(),
            source: None,
        }
    }

    /// Wraps an `io::Error`.
    pub fn io(context: impl Into<String>, err: io::Error) -> Self {
        NetError {
            kind: NetErrorKind::from_io(err.kind()),
            message: format!("{}: {err}", context.into()),
            source: Some(err),
        }
    }

    /// Error kind.
    pub fn kind(&self) -> NetErrorKind {
        self.kind
    }

    /// Human-readable message.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Underlying `io::Error`, when there was one.
    pub fn io_source(&self) -> Option<&io::Error> {
        self.source.as_ref()
    }
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.kind.as_str(), self.message)
    }
}

impl std::error::Error for NetError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source
            .as_ref()
            .map(|e| e as &(dyn std::error::Error + 'static))
    }
}

impl From<NetError> for nexa_runtime_core::RuntimeError {
    fn from(err: NetError) -> Self {
        use nexa_runtime_core::ErrorKind;
        let kind = match err.kind {
            NetErrorKind::Timeout => ErrorKind::Timeout,
            NetErrorKind::ResourceLimit => ErrorKind::ResourceLimit,
            NetErrorKind::Closed | NetErrorKind::ConnectionReset => ErrorKind::Network,
            _ => ErrorKind::Io,
        };
        nexa_runtime_core::RuntimeError::new(kind, err.message)
    }
}

/// Convenience alias.
pub type NetResult<T> = Result<T, NetError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_kinds_map_to_the_network_vocabulary() {
        assert_eq!(
            NetErrorKind::from_io(io::ErrorKind::TimedOut),
            NetErrorKind::Timeout
        );
        assert_eq!(
            NetErrorKind::from_io(io::ErrorKind::ConnectionRefused),
            NetErrorKind::ConnectionRefused
        );
        assert_eq!(
            NetErrorKind::from_io(io::ErrorKind::UnexpectedEof),
            NetErrorKind::Closed
        );
        assert_eq!(
            NetErrorKind::from_io(io::ErrorKind::Other),
            NetErrorKind::Other
        );
    }

    #[test]
    fn retryable_classification() {
        assert!(NetErrorKind::Timeout.is_retryable());
        assert!(!NetErrorKind::ConnectionRefused.is_retryable());
    }

    #[test]
    fn io_error_keeps_the_source() {
        let err = NetError::io("connect", io::Error::from(io::ErrorKind::ConnectionRefused));
        assert_eq!(err.kind(), NetErrorKind::ConnectionRefused);
        assert!(err.io_source().is_some());
        assert!(err.to_string().starts_with("[connection_refused]"));
    }
}
