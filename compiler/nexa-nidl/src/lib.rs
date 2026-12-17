//! NIDL (Nexa Interface Definition Language) — reader, validator and code
//! generator for versioned foreign contracts.
//!
//! NIDL is the contract layer described by ADR-0007: a small, declarative,
//! versioned schema that states *what* crosses a boundary and *who owns it*.
//! It is deliberately aligned with the WebAssembly Component Model (`record`,
//! `variant`, `enum`, `option`, `result`, `resource`) so a single contract can
//! later feed both the native C ABI and a WIT/Wasm boundary.
//!
//! The pipeline is:
//!
//! ```text
//! .nidl source → lexer → parser → Contract
//!                                  │
//!             ┌────────────────────┼───────────────────────┐
//!             ▼                    ▼                       ▼
//!        validate()        check_compatibility()      AbiPlan
//!             │                    │                    │
//!             └──────── diagnostics ┴──────────┬─────────┘
//!                                              ▼
//!                     c_header / nexa / python / typescript / wit / jni
//! ```
//!
//! Everything is deterministic: the same contract produces byte-identical
//! output, which the test suite asserts.

pub mod ast;
pub mod codegen;
pub mod compat;
pub mod lexer;
pub mod parse;
pub mod plan;

use ast::{Contract, Severity};
use plan::AbiPlan;

/// Highest NIDL language version this implementation accepts.
pub const NIDL_VERSION: &str = "0.1";

/// Result of reading one contract.
#[derive(Clone, Debug)]
pub struct Loaded {
    /// Parsed contract (present unless parsing failed hard).
    pub contract: Contract,
    /// Diagnostics from parsing and validation.
    pub diagnostics: Vec<ast::Diagnostic>,
}

impl Loaded {
    /// `true` when no error-severity diagnostic was produced.
    pub fn is_ok(&self) -> bool {
        !self
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
    }
}

/// Parses and validates a contract from source text.
pub fn load(source: &str, path: &str) -> Loaded {
    let mut diagnostics = Vec::new();
    let contract = match parse::parse(source, path, &mut diagnostics) {
        Some(c) => c,
        None => {
            return Loaded {
                contract: Contract::empty(),
                diagnostics,
            };
        }
    };
    diagnostics.extend(plan::validate(&contract));
    Loaded {
        contract,
        diagnostics,
    }
}

/// Builds the ABI plan for a parsed contract.
pub fn plan(contract: &Contract) -> AbiPlan {
    plan::build(contract)
}

/// Diagnostic codes emitted by the NIDL toolchain.
pub mod codes {
    /// Lexical or syntactic error in a `.nidl` file.
    pub const I0001: &str = "I0001";
    /// Duplicate or unresolved declaration.
    pub const I0002: &str = "I0002";
    /// Contract violates an ownership or ABI rule.
    pub const I0003: &str = "I0003";
    /// Declaration cannot be represented on the requested target.
    pub const I0004: &str = "I0004";
    /// Contract changed in a source-compatible but ABI-breaking way.
    pub const I0005: &str = "I0005";
    /// Contract changed incompatibly.
    pub const I0006: &str = "I0006";
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
nidl 0.1;
package mk:mathkit@1.0.0;

/// A 2D point shared with C.
record Point {
    x: f32,
    y: f32,
}

enum MathError {
    ok = 0,
    bad_input = 1,
    overflow = 2,
}

interface math @1.0.0 {
    #[symbol = "mk_add"]
    add(a: i32, b: i32) -> result<i32, MathError>;

    #[symbol = "mk_scale_point"]
    scale_point(p: copy Point, factor: f32) -> copy Point;
}
"#;

    #[test]
    fn parses_and_validates_sample_contract() {
        let loaded = load(SAMPLE, "mathkit.nidl");
        assert!(loaded.is_ok(), "{:?}", loaded.diagnostics);
        let c = &loaded.contract;
        assert_eq!(c.package.name, "mathkit");
        assert_eq!(c.package.version, "1.0.0");
        assert_eq!(c.records.len(), 1);
        assert_eq!(c.enums.len(), 1);
        assert_eq!(c.interfaces.len(), 1);
        assert_eq!(c.interfaces[0].functions.len(), 2);
        assert_eq!(c.interfaces[0].version, "1.0.0");
    }

    #[test]
    fn missing_ownership_is_an_error() {
        let src = r#"
nidl 0.1;
package a:b@1.0.0;
interface i @1.0.0 {
    f(v: list<u8>) -> ();
}
"#;
        let loaded = load(src, "x.nidl");
        assert!(!loaded.is_ok());
        assert!(
            loaded
                .diagnostics
                .iter()
                .any(|d| d.message.contains("ownership qualifier")),
            "{:?}",
            loaded.diagnostics
        );
    }

    #[test]
    fn unknown_types_are_reported() {
        let src = r#"
nidl 0.1;
package a:b@1.0.0;
interface i @1.0.0 {
    f(v: copy Missing) -> ();
}
"#;
        let loaded = load(src, "x.nidl");
        assert!(loaded.diagnostics.iter().any(|d| d.code == codes::I0002));
    }

    #[test]
    fn async_is_reported_as_c_abi_unsupported() {
        let src = r#"
nidl 0.1;
package a:b@1.0.0;
interface i @1.0.0 {
    async fetch(id: u32) -> result<u32, E>;
}
enum E { ok = 0, failed = 1 }
"#;
        let loaded = load(src, "x.nidl");
        assert!(loaded.is_ok(), "{:?}", loaded.diagnostics);
        assert!(
            loaded
                .diagnostics
                .iter()
                .any(|d| d.severity == Severity::Unsupported && d.code == codes::I0004),
            "{:?}",
            loaded.diagnostics
        );
    }
}
