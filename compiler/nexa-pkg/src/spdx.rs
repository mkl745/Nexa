//! SPDX 2.x license expression parser, validator, and allowlist/denylist evaluator
//! (`PACKAGE_MANAGER.md §11`).
//!
//! Supports compound expressions with `AND`, `OR`, `WITH`, and parentheses,
//! e.g. `Apache-2.0 WITH LLVM-exception`, `MIT OR Apache-2.0`.

use crate::codes::{E0842, PkgError};

/// Known standard SPDX 2.x license identifiers recognized by Nexa without external tables.
pub const KNOWN_SPDX_LICENSE_IDS: &[&str] = &[
    "0BSD",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-2-Clause-Patent",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC0-1.0",
    "CDDL-1.0",
    "EPL-1.0",
    "EPL-2.0",
    "GPL-2.0-only",
    "GPL-2.0-or-later",
    "GPL-3.0-only",
    "GPL-3.0-or-later",
    "ISC",
    "LGPL-2.1-only",
    "LGPL-2.1-or-later",
    "LGPL-3.0-only",
    "LGPL-3.0-or-later",
    "MIT",
    "MIT-0",
    "MPL-2.0",
    "NCSA",
    "OpenSSL",
    "Python-2.0",
    "Unicode-3.0",
    "Unicode-DFS-2016",
    "Unlicense",
    "Zlib",
];

/// Known SPDX 2.x license exception identifiers.
pub const KNOWN_SPDX_EXCEPTIONS: &[&str] = &[
    "Classpath-exception-2.0",
    "LLVM-exception",
    "GCC-exception-3.1",
    "Qt-LGPL-exception-1.1",
];

/// Parsed SPDX expression AST.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SpdxExpr {
    /// Single license identifier (e.g. `Apache-2.0`).
    License(String),
    /// License with exception (`Apache-2.0 WITH LLVM-exception`).
    WithException {
        /// Base license identifier.
        license: String,
        /// Exception identifier.
        exception: String,
    },
    /// Conjunction (`A AND B`).
    And(Box<Self>, Box<Self>),
    /// Disjunction (`A OR B`).
    Or(Box<Self>, Box<Self>),
}

impl SpdxExpr {
    /// Collects all atomic license identifiers referenced anywhere in this expression (sorted, deduped).
    #[must_use]
    pub fn license_ids(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.collect_ids(&mut out);
        out.sort();
        out.dedup();
        out
    }

    fn collect_ids(&self, out: &mut Vec<String>) {
        match self {
            Self::License(id) => out.push(id.clone()),
            Self::WithException { license, .. } => out.push(license.clone()),
            Self::And(a, b) | Self::Or(a, b) => {
                a.collect_ids(out);
                b.collect_ids(out);
            }
        }
    }
}

/// Parses and validates an SPDX 2.x license expression (`E0842` on invalid syntax).
///
/// # Errors
/// Returns [`PkgError`] with code `E0842` if syntax is malformed or an identifier is unknown.
pub fn validate_spdx_expression(raw: &str) -> Result<SpdxExpr, PkgError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(PkgError::new(
            E0842,
            "SPDX license expression must not be empty",
        ));
    }
    let tokens = tokenize(trimmed)?;
    let mut parser = SpdxParser { tokens, pos: 0 };
    let expr = parser.parse_or()?;
    if parser.pos != parser.tokens.len() {
        return Err(PkgError::new(
            E0842,
            format!("unexpected trailing token in SPDX license expression `{raw}`"),
        ));
    }
    Ok(expr)
}

/// Validates SPDX syntax on an expression and evaluates it against optional
/// `allow-licenses` and `deny-licenses` policy lists (`PACKAGE_MANAGER.md §11.3`).
///
/// Returns `Ok(true)` if allowed, `Ok(false)` if disallowed by policy, or `Err(E0842)` if invalid SPDX.
///
/// # Errors
/// Returns [`PkgError`] with code `E0842` on malformed SPDX syntax.
pub fn evaluate_license_policy(
    expr_str: &str,
    allow_list: &[String],
    deny_list: &[String],
) -> Result<bool, PkgError> {
    let expr = validate_spdx_expression(expr_str)?;
    let allowed = eval_policy(&expr, allow_list, deny_list);
    Ok(allowed)
}

fn matches_license_entry(license: &str, list: &[String]) -> bool {
    let base = license.strip_suffix('+').unwrap_or(license);
    list.iter().any(|item| {
        let t = item.trim();
        t == "*" || t == license || t == base
    })
}

fn eval_policy(expr: &SpdxExpr, allow_list: &[String], deny_list: &[String]) -> bool {
    match expr {
        SpdxExpr::License(id) => {
            if matches_license_entry(id, deny_list) {
                return false;
            }
            if allow_list.is_empty() {
                return true;
            }
            matches_license_entry(id, allow_list)
        }
        SpdxExpr::WithException { license, .. } => {
            if matches_license_entry(license, deny_list) {
                return false;
            }
            if allow_list.is_empty() {
                return true;
            }
            matches_license_entry(license, allow_list)
        }
        // For `A OR B`, the user may choose either branch, so allowed if either is allowed.
        SpdxExpr::Or(a, b) => {
            eval_policy(a, allow_list, deny_list) || eval_policy(b, allow_list, deny_list)
        }
        // For `A AND B`, both apply simultaneously, so both must be allowed.
        SpdxExpr::And(a, b) => {
            eval_policy(a, allow_list, deny_list) && eval_policy(b, allow_list, deny_list)
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Token {
    LParen,
    RParen,
    And,
    Or,
    With,
    Ident(String),
}

fn tokenize(s: &str) -> Result<Vec<Token>, PkgError> {
    let mut tokens = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'(' {
            tokens.push(Token::LParen);
            i += 1;
            continue;
        }
        if b == b')' {
            tokens.push(Token::RParen);
            i += 1;
            continue;
        }
        if b.is_ascii_alphanumeric() || b == b'.' {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric()
                    || bytes[i] == b'-'
                    || bytes[i] == b'.'
                    || bytes[i] == b'+')
            {
                i += 1;
            }
            let word = &s[start..i];
            match word {
                "AND" => tokens.push(Token::And),
                "OR" => tokens.push(Token::Or),
                "WITH" => tokens.push(Token::With),
                "UNLICENSED" | "NONE" => {
                    return Err(PkgError::new(
                        E0842,
                        format!("`{word}` is not a valid SPDX license expression"),
                    ));
                }
                other => tokens.push(Token::Ident(other.to_string())),
            }
            continue;
        }
        return Err(PkgError::new(
            E0842,
            format!(
                "unexpected character `{}` in SPDX expression `{s}`",
                b as char
            ),
        ));
    }
    if tokens.is_empty() {
        return Err(PkgError::new(E0842, "empty SPDX license expression"));
    }
    Ok(tokens)
}

struct SpdxParser {
    tokens: Vec<Token>,
    pos: usize,
}

impl SpdxParser {
    fn parse_or(&mut self) -> Result<SpdxExpr, PkgError> {
        let mut left = self.parse_and()?;
        while matches!(self.tokens.get(self.pos), Some(Token::Or)) {
            self.pos += 1;
            let right = self.parse_and()?;
            left = SpdxExpr::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<SpdxExpr, PkgError> {
        let mut left = self.parse_atom()?;
        while matches!(self.tokens.get(self.pos), Some(Token::And)) {
            self.pos += 1;
            let right = self.parse_atom()?;
            left = SpdxExpr::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_atom(&mut self) -> Result<SpdxExpr, PkgError> {
        match self.tokens.get(self.pos).cloned() {
            Some(Token::LParen) => {
                self.pos += 1;
                let inner = self.parse_or()?;
                if !matches!(self.tokens.get(self.pos), Some(Token::RParen)) {
                    return Err(PkgError::new(
                        E0842,
                        "unclosed `(` in SPDX license expression",
                    ));
                }
                self.pos += 1;
                Ok(inner)
            }
            Some(Token::Ident(id)) => {
                self.pos += 1;
                validate_license_id(&id)?;
                if matches!(self.tokens.get(self.pos), Some(Token::With)) {
                    self.pos += 1;
                    let Some(Token::Ident(exc)) = self.tokens.get(self.pos).cloned() else {
                        return Err(PkgError::new(
                            E0842,
                            "expected exception identifier after `WITH`",
                        ));
                    };
                    self.pos += 1;
                    if !KNOWN_SPDX_EXCEPTIONS.contains(&exc.as_str()) {
                        return Err(PkgError::new(
                            E0842,
                            format!("unknown SPDX license exception `{exc}`"),
                        ));
                    }
                    Ok(SpdxExpr::WithException {
                        license: id,
                        exception: exc,
                    })
                } else {
                    Ok(SpdxExpr::License(id))
                }
            }
            other => Err(PkgError::new(
                E0842,
                format!("expected license identifier or `(`, found {other:?}"),
            )),
        }
    }
}

fn validate_license_id(id: &str) -> Result<(), PkgError> {
    let base = id.strip_suffix('+').unwrap_or(id);
    // Support custom `LicenseRef-...` per SPDX 2.x spec.
    if let Some(rest) = base.strip_prefix("LicenseRef-") {
        if !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        {
            return Ok(());
        }
        return Err(PkgError::new(
            E0842,
            format!("invalid custom SPDX `LicenseRef` identifier `{id}`"),
        ));
    }
    if KNOWN_SPDX_LICENSE_IDS.contains(&base) {
        return Ok(());
    }
    Err(PkgError::new(
        E0842,
        format!("unknown SPDX license identifier `{id}`"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_compound_spdx_and_evaluates_policy() {
        let expr = validate_spdx_expression("MIT OR Apache-2.0 WITH LLVM-exception").unwrap();
        assert_eq!(expr.license_ids(), vec!["Apache-2.0", "MIT"]);
        assert!(evaluate_license_policy("MIT OR GPL-3.0-only", &["MIT".into()], &[]).unwrap());
        assert!(!evaluate_license_policy("MIT AND GPL-3.0-only", &["MIT".into()], &[]).unwrap());
        assert!(
            !evaluate_license_policy(
                "MIT OR Apache-2.0",
                &[],
                &["MIT".into(), "Apache-2.0".into()]
            )
            .unwrap()
        );
        assert!(evaluate_license_policy("LicenseRef-Proprietary", &[], &[]).unwrap());
        assert_eq!(validate_spdx_expression("").unwrap_err().code, E0842);
        assert_eq!(validate_spdx_expression("MIT OR").unwrap_err().code, E0842);
        assert_eq!(
            validate_spdx_expression("NOT-A-REAL-LICENSE")
                .unwrap_err()
                .code,
            E0842
        );
    }
}
