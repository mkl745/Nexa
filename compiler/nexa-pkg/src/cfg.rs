//! Finite platform `cfg(...)` predicate grammar and evaluator
//! (`PACKAGE_MANAGER.md §9`, `LANGUAGE_SPEC.md` / `MODULE_SYSTEM.md §5`).
//!
//! # Normative Grammar (`PACKAGE_MANAGER.md §9.1–§9.2`)
//!
//! Supported predicate keys (strictly finite; any unknown key fails closed with `E0841`):
//! - `target_os`
//! - `target_arch`
//! - `target_env`
//! - `target_abi`
//! - `feature`
//!
//! Combinators: `all(p, ...)`, `any(p, ...)`, `not(p)`.
//! Example: `cfg(all(target_os = "android", target_arch = "aarch64"))`.

use std::collections::BTreeSet;
use std::fmt;

use crate::codes::{E0841, PkgError};

/// Finite `cfg` predicate AST.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CfgExpr {
    /// Conjunction `all(...)`.
    All(Vec<Self>),
    /// Disjunction `any(...)`.
    Any(Vec<Self>),
    /// Negation `not(...)`.
    Not(Box<Self>),
    /// Equality predicate `key = "value"`.
    Eq {
        /// One of `target_os`, `target_arch`, `target_env`, `target_abi`, `feature`.
        key: CfgKey,
        /// Expected string value.
        value: String,
    },
}

/// Allowed finite `cfg` keys (`PACKAGE_MANAGER.md §9.1`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum CfgKey {
    /// Target operating system (`linux`, `android`, `darwin`, `windows`, `ios`, `wasi`, `none`).
    TargetOs,
    /// Target architecture (`x86_64`, `aarch64`, `wasm32`, ...).
    TargetArch,
    /// Target environment (`gnu`, `musl`, `msvc`, ...).
    TargetEnv,
    /// Target ABI (`eabihf`, `sim128`, ...).
    TargetAbi,
    /// Active feature name (`feature = "tls"`).
    Feature,
}

impl CfgKey {
    /// Canonical spelling in `cfg(...)` predicates.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TargetOs => "target_os",
            Self::TargetArch => "target_arch",
            Self::TargetEnv => "target_env",
            Self::TargetAbi => "target_abi",
            Self::Feature => "feature",
        }
    }

    /// Parses an allowed `cfg` key name; unknown keys return `None`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "target_os" => Some(Self::TargetOs),
            "target_arch" => Some(Self::TargetArch),
            "target_env" => Some(Self::TargetEnv),
            "target_abi" => Some(Self::TargetAbi),
            "feature" => Some(Self::Feature),
            _ => None,
        }
    }
}

impl fmt::Display for CfgExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::All(items) => {
                write!(f, "all(")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{item}")?;
                }
                write!(f, ")")
            }
            Self::Any(items) => {
                write!(f, "any(")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{item}")?;
                }
                write!(f, ")")
            }
            Self::Not(inner) => write!(f, "not({inner})"),
            Self::Eq { key, value } => write!(f, "{} = \"{}\"", key.as_str(), value),
        }
    }
}

/// Evaluation context for `cfg(...)` predicates derived from a target triple and active features.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TargetContext {
    /// `target_os` value.
    pub target_os: String,
    /// `target_arch` value.
    pub target_arch: String,
    /// `target_env` value.
    pub target_env: String,
    /// `target_abi` value.
    pub target_abi: String,
    /// Enabled package features.
    pub features: BTreeSet<String>,
}

impl TargetContext {
    /// Builds a `TargetContext` for the host target architecture/OS/env (`std::env::consts`).
    #[must_use]
    pub fn host_default() -> Self {
        let arch = std::env::consts::ARCH;
        let os = std::env::consts::OS;
        let env = if cfg!(target_env = "gnu") {
            "gnu"
        } else if cfg!(target_env = "musl") {
            "musl"
        } else if cfg!(target_env = "msvc") {
            "msvc"
        } else {
            ""
        };
        Self {
            target_os: os.to_string(),
            target_arch: arch.to_string(),
            target_env: env.to_string(),
            target_abi: String::new(),
            features: BTreeSet::new(),
        }
    }

    /// Builds a `TargetContext` from a target triple string (e.g. `aarch64-linux-android`,
    /// `x86_64-unknown-linux-gnu`, `wasm32-wasip2`) and enabled features.
    #[must_use]
    pub fn from_triple(triple: &str, features: BTreeSet<String>) -> Self {
        let parts: Vec<&str> = triple.split('-').collect();
        let target_arch = parts.first().copied().unwrap_or("").to_string();
        let (target_os, target_env, target_abi) = match triple {
            "wasm32-wasip2" | "wasm32-wasip3" | "wasm32-wasi" => (
                "wasi".to_string(),
                String::new(),
                parts.last().copied().unwrap_or("").to_string(),
            ),
            "aarch64-linux-android" => ("android".to_string(), String::new(), String::new()),
            "x86_64-linux-android" => ("android".to_string(), String::new(), String::new()),
            "aarch64-apple-darwin" => ("macos".to_string(), String::new(), String::new()),
            "aarch64-apple-ios" => ("ios".to_string(), String::new(), String::new()),
            "x86_64-pc-windows-msvc" => ("windows".to_string(), "msvc".to_string(), String::new()),
            "x86_64-unknown-linux-musl" => ("linux".to_string(), "musl".to_string(), String::new()),
            "aarch64-unknown-linux-gnu" => ("linux".to_string(), "gnu".to_string(), String::new()),
            "x86_64-unknown-linux-gnu" => ("linux".to_string(), "gnu".to_string(), String::new()),
            other => {
                let os = parts.get(2).copied().unwrap_or(other).to_string();
                let env = parts.get(3).copied().unwrap_or("").to_string();
                (os, env, String::new())
            }
        };
        Self {
            target_os,
            target_arch,
            target_env,
            target_abi,
            features,
        }
    }
}

/// Parses a `cfg(...)` predicate string into a validated [`CfgExpr`].
///
/// Accepts both `cfg(target_os = "android")` and bare `target_os = "android"`.
///
/// # Errors
/// Returns [`PkgError`] with code `E0841` on syntax errors or unknown `cfg` keys.
pub fn parse_cfg_expr(raw: &str) -> Result<CfgExpr, PkgError> {
    let trimmed = raw.trim();
    let inner = if let Some(rest) = trimmed.strip_prefix("cfg(") {
        let Some(body) = rest.strip_suffix(')') else {
            return Err(PkgError::new(
                E0841,
                format!("unclosed `cfg(...)` predicate `{raw}`"),
            ));
        };
        body.trim()
    } else {
        trimmed
    };
    if inner.is_empty() {
        return Err(PkgError::new(
            E0841,
            format!("empty `cfg(...)` predicate `{raw}`"),
        ));
    }
    let mut parser = CfgParser { src: inner, pos: 0 };
    let expr = parser.parse_expr(raw)?;
    parser.skip_ws();
    if parser.pos != parser.src.len() {
        return Err(PkgError::new(
            E0841,
            format!(
                "unexpected trailing characters in `cfg(...)` predicate `{raw}` at byte {}",
                parser.pos
            ),
        ));
    }
    Ok(expr)
}

impl CfgExpr {
    /// Evaluates this predicate against `ctx`.
    #[must_use]
    pub fn evaluate(&self, ctx: &TargetContext) -> bool {
        match self {
            Self::All(items) => items.iter().all(|e| e.evaluate(ctx)),
            Self::Any(items) => items.iter().any(|e| e.evaluate(ctx)),
            Self::Not(inner) => !inner.evaluate(ctx),
            Self::Eq { key, value } => match key {
                CfgKey::TargetOs => ctx.target_os == *value,
                CfgKey::TargetArch => ctx.target_arch == *value,
                CfgKey::TargetEnv => ctx.target_env == *value,
                CfgKey::TargetAbi => ctx.target_abi == *value,
                CfgKey::Feature => ctx.features.contains(value),
            },
        }
    }
}

struct CfgParser<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> CfgParser<'a> {
    fn skip_ws(&mut self) {
        while let Some(b) = self.src.as_bytes().get(self.pos) {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    fn parse_ident(&mut self) -> Result<&'a str, PkgError> {
        self.skip_ws();
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || b == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(PkgError::new(
                E0841,
                format!("expected identifier in `cfg(...)` near byte {start}"),
            ));
        }
        Ok(&self.src[start..self.pos])
    }

    fn parse_string_literal(&mut self) -> Result<String, PkgError> {
        self.skip_ws();
        if self.peek() != Some(b'"') {
            return Err(PkgError::new(
                E0841,
                format!(
                    "expected quoted string in `cfg(...)` near byte {}",
                    self.pos
                ),
            ));
        }
        self.pos += 1;
        let mut out = String::new();
        while let Some(b) = self.peek() {
            self.pos += 1;
            if b == b'"' {
                if out.is_empty() {
                    return Err(PkgError::new(
                        E0841,
                        "empty string value in `cfg(...)` predicate",
                    ));
                }
                return Ok(out);
            }
            if b == b'\\' {
                let Some(esc) = self.peek() else {
                    return Err(PkgError::new(E0841, "unterminated escape in `cfg(...)`"));
                };
                self.pos += 1;
                out.push(esc as char);
            } else {
                out.push(b as char);
            }
        }
        Err(PkgError::new(E0841, "unterminated string in `cfg(...)`"))
    }

    fn parse_expr(&mut self, raw: &str) -> Result<CfgExpr, PkgError> {
        self.skip_ws();
        let ident = self.parse_ident()?;
        self.skip_ws();
        if self.peek() == Some(b'(') {
            self.pos += 1;
            let mut args = Vec::new();
            loop {
                self.skip_ws();
                if self.peek() == Some(b')') {
                    self.pos += 1;
                    break;
                }
                args.push(self.parse_expr(raw)?);
                self.skip_ws();
                match self.peek() {
                    Some(b',') => {
                        self.pos += 1;
                    }
                    Some(b')') => {
                        self.pos += 1;
                        break;
                    }
                    _ => {
                        return Err(PkgError::new(
                            E0841,
                            format!("expected `,` or `)` in `cfg(...)` predicate `{raw}`"),
                        ));
                    }
                }
            }
            match ident {
                "all" => {
                    if args.is_empty() {
                        return Err(PkgError::new(
                            E0841,
                            "`all(...)` requires at least one predicate",
                        ));
                    }
                    Ok(CfgExpr::All(args))
                }
                "any" => {
                    if args.is_empty() {
                        return Err(PkgError::new(
                            E0841,
                            "`any(...)` requires at least one predicate",
                        ));
                    }
                    Ok(CfgExpr::Any(args))
                }
                "not" => {
                    if args.len() != 1 {
                        return Err(PkgError::new(
                            E0841,
                            "`not(...)` takes exactly one predicate",
                        ));
                    }
                    let inner = args.into_iter().next().ok_or_else(|| {
                        PkgError::new(E0841, "`not(...)` takes exactly one predicate")
                    })?;
                    Ok(CfgExpr::Not(Box::new(inner)))
                }
                other => Err(PkgError::new(
                    E0841,
                    format!(
                        "unknown `cfg(...)` combinator `{other}` (expected `all`, `any`, or `not`)"
                    ),
                )),
            }
        } else if self.peek() == Some(b'=') {
            self.pos += 1;
            let Some(key) = CfgKey::parse(ident) else {
                return Err(PkgError::new(
                    E0841,
                    format!(
                        "unknown `cfg` key `{ident}` (allowed finite keys: target_os, target_arch, target_env, target_abi, feature)"
                    ),
                ));
            };
            let value = self.parse_string_literal()?;
            Ok(CfgExpr::Eq { key, value })
        } else {
            Err(PkgError::new(
                E0841,
                format!(
                    "malformed `cfg(...)` predicate `{raw}` (expected `key = \"value\"` or `all`/`any`/`not`)"
                ),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_evaluates_finite_cfg_predicates() {
        let expr =
            parse_cfg_expr(r#"cfg(all(target_os = "android", target_arch = "aarch64"))"#).unwrap();
        let ctx = TargetContext::from_triple("aarch64-linux-android", BTreeSet::new());
        assert!(expr.evaluate(&ctx));
        let host = TargetContext::from_triple("x86_64-unknown-linux-gnu", BTreeSet::new());
        assert!(!expr.evaluate(&host));

        let feat =
            parse_cfg_expr(r#"cfg(any(feature = "tls", not(target_os = "windows")))"#).unwrap();
        assert!(feat.evaluate(&host));
        assert_eq!(
            parse_cfg_expr(r#"cfg(unknown_key = "x")"#)
                .unwrap_err()
                .code,
            E0841
        );
        assert_eq!(parse_cfg_expr("cfg(unix)").unwrap_err().code, E0841);
    }
}
