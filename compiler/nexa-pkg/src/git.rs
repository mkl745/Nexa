//! Immutable pinned Git dependency validation (`PACKAGE_MANAGER.md §2.2`, `E0836`).
//!
//! Per `SECURITY_MODEL.md` T2 and `PACKAGE_MANAGER.md §2.2`, Git dependencies
//! MUST specify an immutable 40-character hexadecimal commit SHA (`rev`).
//! Floating branches, tags, missing `rev`, or malformed revisions are rejected
//! fail-closed with `E0836`. Zero git process execution occurs during validation.

use nexa_build::Dependency;
pub use nexa_build::is_valid_git_rev;

use crate::codes::{E0836, PkgError};

/// A validated, immutable pinned Git dependency specification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PinnedGitDep {
    /// Dependency key name in `nexa.toml`.
    pub name: String,
    /// Canonical Git URL.
    pub url: String,
    /// Immutable 40-character lowercase hexadecimal commit SHA-1.
    pub rev: String,
}

/// Validates a Git dependency declaration (`E0836` if unpinned or malformed).
///
/// # Errors
/// Returns [`PkgError`] with code `E0836` if `git` URL is empty or `rev` is missing/not 40-hex.
pub fn validate_git_dependency(dep: &Dependency) -> Result<PinnedGitDep, PkgError> {
    let Some(url) = dep.git.as_deref() else {
        return Err(PkgError::new(
            E0836,
            format!("dependency `{}` is not a git dependency", dep.name),
        ));
    };
    validate_git_parts(&dep.name, url, dep.git_rev.as_deref())
}

/// Validates explicit `(name, url, rev)` git dependency fields (`E0836` on failure).
///
/// # Errors
/// Returns [`PkgError`] with code `E0836` when `url` is blank or `rev` is missing/invalid.
pub fn validate_git_parts(
    name: &str,
    url: &str,
    rev: Option<&str>,
) -> Result<PinnedGitDep, PkgError> {
    let trimmed_url = url.trim();
    if trimmed_url.is_empty() {
        return Err(PkgError::new(
            E0836,
            format!("git dependency `{name}` must specify a non-empty `git` URL"),
        ));
    }
    let Some(rev) = rev else {
        return Err(PkgError::new(
            E0836,
            format!(
                "git dependency `{name}` (`{trimmed_url}`) is unpinned: immutable 40-hex `rev` commit SHA is required (floating branches/tags forbidden)"
            ),
        ));
    };
    let trimmed_rev = rev.trim();
    if !is_valid_git_rev(trimmed_rev) {
        return Err(PkgError::new(
            E0836,
            format!(
                "git dependency `{name}` has invalid `rev` `{trimmed_rev}` (expected 40 hexadecimal characters, never a branch/tag name)"
            ),
        ));
    }
    Ok(PinnedGitDep {
        name: name.to_string(),
        url: trimmed_url.to_string(),
        rev: trimmed_rev.to_ascii_lowercase(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_40_hex_git_rev() {
        assert!(validate_git_parts("foo", "https://example.org/foo.git", Some("main")).is_err());
        assert_eq!(
            validate_git_parts("foo", "https://example.org/foo.git", None)
                .unwrap_err()
                .code,
            E0836
        );
        assert_eq!(
            validate_git_parts("foo", "https://example.org/foo.git", Some("v1.0.0"))
                .unwrap_err()
                .code,
            E0836
        );
        let ok = validate_git_parts(
            "foo",
            "https://example.org/foo.git",
            Some("0123456789abcdef0123456789abcdef01234567"),
        )
        .unwrap();
        assert_eq!(ok.rev, "0123456789abcdef0123456789abcdef01234567");
    }
}
