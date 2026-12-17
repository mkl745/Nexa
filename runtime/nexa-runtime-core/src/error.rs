//! Error propagation.
//!
//! Every fallible runtime operation returns [`RuntimeError`], a small error
//! value with a machine-readable [`ErrorKind`] and an ordered context chain.
//! The chain is a linked list of human-readable frames ("while starting module
//! `http`", "while acquiring a statement slot"), so a failure keeps the path
//! that produced it instead of collapsing to a `String` at the first boundary.
//!
//! Backtraces are intentionally not captured: `std::backtrace` allocates, and
//! the runtime must stay usable in allocation-sensitive paths.

use std::fmt;

/// Coarse machine-readable classification, stable across the runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ErrorKind {
    /// Configuration was missing, malformed or semantically invalid.
    Config,
    /// A configured resource limit (count or bytes) would be exceeded.
    ResourceLimit,
    /// The runtime was used from a lifecycle state that does not allow it.
    Lifecycle,
    /// A module failed to start.
    ModuleInit,
    /// A module failed to stop.
    ModuleShutdown,
    /// An operation exceeded its deadline.
    Timeout,
    /// An operation was cancelled cooperatively.
    Cancelled,
    /// Operating-system I/O failure.
    Io,
    /// Network/socket failure that is not a plain I/O error.
    Network,
    /// Database adapter failure.
    Database,
    /// Internal invariant violation; always a bug in the runtime.
    Internal,
}

impl ErrorKind {
    /// Short stable token used by logs, diagnostics and machine consumers.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorKind::Config => "config",
            ErrorKind::ResourceLimit => "resource_limit",
            ErrorKind::Lifecycle => "lifecycle",
            ErrorKind::ModuleInit => "module_init",
            ErrorKind::ModuleShutdown => "module_shutdown",
            ErrorKind::Timeout => "timeout",
            ErrorKind::Cancelled => "cancelled",
            ErrorKind::Io => "io",
            ErrorKind::Network => "network",
            ErrorKind::Database => "database",
            ErrorKind::Internal => "internal",
        }
    }
}

/// A runtime failure: kind, primary message, and ordered context frames.
#[derive(Debug)]
pub struct RuntimeError {
    kind: ErrorKind,
    message: String,
    /// Innermost frame first; the last element is the outermost context.
    context: Vec<String>,
    source: Option<Box<RuntimeError>>,
}

impl RuntimeError {
    /// Creates an error with no context frames.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        RuntimeError {
            kind,
            message: message.into(),
            context: Vec::new(),
            source: None,
        }
    }

    /// Convenience constructor for configuration failures.
    pub fn config(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Config, message)
    }

    /// Convenience constructor for internal invariant violations.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Internal, message)
    }

    /// Appends an outer context frame and returns `self`.
    pub fn with_context(mut self, context: impl Into<String>) -> Self {
        self.context.push(context.into());
        self
    }

    /// Attaches a lower-level error as the cause.
    pub fn with_source(mut self, source: RuntimeError) -> Self {
        self.source = Some(Box::new(source));
        self
    }

    /// Machine-readable kind.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// Primary message without context frames.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Context frames, innermost first.
    pub fn context(&self) -> &[String] {
        &self.context
    }

    /// Underlying cause, if any.
    pub fn source_error(&self) -> Option<&RuntimeError> {
        self.source.as_deref()
    }

    /// Flattens the whole chain into one line: `message: ctx1: ctx2 (caused by: ...)`.
    pub fn flattened(&self) -> String {
        let mut out = self.message.clone();
        for frame in &self.context {
            out.push_str(": ");
            out.push_str(frame);
        }
        if let Some(source) = &self.source {
            out.push_str(" (caused by: ");
            out.push_str(&source.flattened());
            out.push(')');
        }
        out
    }

    /// True for kinds an operator should treat as a caller/configuration bug.
    pub fn is_configuration_failure(&self) -> bool {
        matches!(self.kind, ErrorKind::Config | ErrorKind::Lifecycle)
    }
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] ", self.kind.as_str())?;
        f.write_str(&self.flattened())
    }
}

impl std::error::Error for RuntimeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source
            .as_ref()
            .map(|e| &**e as &(dyn std::error::Error + 'static))
    }
}

impl From<std::io::Error> for RuntimeError {
    fn from(err: std::io::Error) -> Self {
        RuntimeError::new(ErrorKind::Io, err.to_string())
    }
}

/// Adds context frames to any `Result` whose error converts into a [`RuntimeError`].
pub trait ResultExt<T> {
    /// Wraps the error with an outer context frame.
    fn context(self, context: impl Into<String>) -> Result<T, RuntimeError>;
    /// Wraps the error with a context frame computed lazily from the error.
    fn with_context_of(self, f: impl FnOnce(&RuntimeError) -> String) -> Result<T, RuntimeError>;
    /// Reclassifies the error kind, keeping message and context.
    fn kind_as(self, kind: ErrorKind) -> Result<T, RuntimeError>;
}

impl<T, E> ResultExt<T> for Result<T, E>
where
    E: Into<RuntimeError>,
{
    fn context(self, context: impl Into<String>) -> Result<T, RuntimeError> {
        self.map_err(|e| e.into().with_context(context))
    }

    fn with_context_of(self, f: impl FnOnce(&RuntimeError) -> String) -> Result<T, RuntimeError> {
        self.map_err(|e| {
            let mut err: RuntimeError = e.into();
            let frame = f(&err);
            err.context.push(frame);
            err
        })
    }

    fn kind_as(self, kind: ErrorKind) -> Result<T, RuntimeError> {
        self.map_err(|e| {
            let mut err: RuntimeError = e.into();
            err.kind = kind;
            err
        })
    }
}

impl RuntimeError {
    /// Replaces the kind without touching message, context or cause.
    pub fn kind_set(mut self, kind: ErrorKind) -> Self {
        self.kind = kind;
        self
    }
}
