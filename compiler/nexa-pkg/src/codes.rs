//! Stable diagnostic codes and structured errors for Phase 11E (`11E-pkg`:
//! Workstream 5 Package Manager + Workstream 8 Compatibility & Migration).
//!
//! Re-exports the normative `E0800`–`E0899` diagnostic family from `nexa_build::codes`.

use std::fmt;
use std::path::PathBuf;

pub use nexa_build::codes::{
    E0120, E0802, E0803, E0804, E0805, E0806, E0807, E0808, E0809, E0810, E0811, E0812, E0813,
    E0814, E0815, E0816, E0817, E0818, E0819, E0820, E0821, E0822, E0823, E0824, E0825, E0826,
    E0827, E0828, E0830, E0831, E0832, E0833, E0834, E0835, E0836, E0837, E0838, E0839, E0840,
    E0841, E0842, E0843, E0844, E0845, E0846, E0848, E0850, E0851, I0801, W0801, W0802, W0803,
    W0844,
};

/// Non-fatal package-manager / compatibility diagnostic (e.g. `W0801`, `W0803`, `W0844`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PkgDiagnostic {
    /// Stable diagnostic warning/info code (`W0801`, `W0802`, `W0803`, `W0844`, `I0801`).
    pub code: &'static str,
    /// Human-readable diagnostic message.
    pub message: String,
    /// Optional path associated with this warning.
    pub path: Option<PathBuf>,
}

impl PkgDiagnostic {
    /// Constructs a non-fatal warning diagnostic.
    #[must_use]
    pub fn warning(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            path: None,
        }
    }

    /// Attaches a path to this diagnostic.
    #[must_use]
    pub fn with_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.path = Some(path.into());
        self
    }
}

/// Structured package-manager / compatibility diagnostic error.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PkgError {
    /// Stable diagnostic code (`E0833`–`E0848`, `E0120`, etc.).
    pub code: &'static str,
    /// Human-readable diagnostic message (for PubGrub conflicts, includes the derivation tree).
    pub message: String,
    /// Optional filesystem path associated with the failure.
    pub path: Option<PathBuf>,
    /// Optional structured derivation-tree / hint lines.
    pub notes: Vec<String>,
}

impl PkgError {
    /// Creates a new package error without a path or extra notes.
    #[must_use]
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            path: None,
            notes: Vec::new(),
        }
    }

    /// Attaches a relevant path.
    #[must_use]
    pub fn with_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Attaches structured note / derivation lines.
    #[must_use]
    pub fn with_notes(mut self, notes: Vec<String>) -> Self {
        self.notes = notes;
        self
    }

    /// Converts a `nexa_build::BuildError` into a `PkgError`.
    #[must_use]
    pub fn from_build_error(err: nexa_build::BuildError) -> Self {
        let mut notes = Vec::new();
        if let (Some(line), Some(col)) = (err.line, err.column) {
            notes.push(format!("at line {line}, column {col}"));
        }
        Self {
            code: err.code,
            message: err.message,
            path: err.path,
            notes,
        }
    }
}

impl fmt::Display for PkgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "error[{}]: {}", self.code, self.message)?;
        if let Some(path) = &self.path {
            write!(f, "\n  --> {}", path.display())?;
        }
        for note in &self.notes {
            write!(f, "\n  note: {note}")?;
        }
        Ok(())
    }
}

impl std::error::Error for PkgError {}

impl From<nexa_build::BuildError> for PkgError {
    fn from(value: nexa_build::BuildError) -> Self {
        Self::from_build_error(value)
    }
}
