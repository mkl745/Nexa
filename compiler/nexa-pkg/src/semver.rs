//! Strict SemVer 2.0.0 versions, unified Cargo-style SemVer 2.0 version ranges
//! (`OQ-CMP-02` grammar), and exact interval sets for PubGrub CDCL solving.
//!
//! # Unified SemVer 2.0 Range Grammar (`OQ-CMP-02`, Phase 11E)
//!
//! Supported identically across `nexa.toml` (`[package] nexa`, `[dependencies]`,
//! registry entries) and `adapter.toml` (`nexa_version`, `framework_versions`):
//!
//! | Syntax | Semantics |
//! | :--- | :--- |
//! | `*` | Matches any non-prerelease version (any version when `allow_prerelease` is set) |
//! | `1.2.3` / `^1.2.3` | Caret: `>=1.2.3, <2.0.0`; for `0.2.3`: `>=0.2.3, <0.3.0`; for `0.0.3`: `>=0.0.3, <0.0.4` |
//! | `^1.2` / `^1` | Caret partial: `>=1.2.0, <2.0.0` / `>=1.0.0, <2.0.0` |
//! | `~1.2.3` | Tilde: `>=1.2.3, <1.3.0`; `~1.2`: `>=1.2.0, <1.3.0`; `~1`: `>=1.0.0, <2.0.0` |
//! | `=1.2.3` | Exact match (`major == 1 && minor == 2 && patch == 3` and exact prerelease) |
//! | `>=1.2.3`, `>1.2.3`, `<1.2.3`, `<=1.2.3` | Half-open / closed comparison bounds |
//! | `1.*`, `1.2.*` | Wildcard on major or major.minor |
//! | `a, b, ...` | Comma-separated conjunction (all comparators must hold) |
//!
//! **Prerelease rule (`PACKAGE_MANAGER.md §3.3`):** Prerelease versions are
//! excluded unless the requirement explicitly specifies a prerelease tag with
//! the same `(major, minor, patch)` tuple or `allow_prerelease` is enabled.

use std::cmp::Ordering;
use std::fmt;

/// Error parsing a SemVer 2.0 version or version range.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SemVerError {
    /// Offending input text.
    pub input: String,
    /// Human-readable explanation.
    pub reason: String,
}

impl fmt::Display for SemVerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid SemVer `{}`: {}", self.input, self.reason)
    }
}

impl std::error::Error for SemVerError {}

/// A prerelease identifier (SemVer 2.0.0 §9–§11).
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum PreIdent {
    /// Pure numeric prerelease identifier (compared numerically).
    Numeric(u64),
    /// Alphanumeric / hyphenated identifier (compared ASCII-lexically; numeric < non-numeric).
    Alpha(String),
}

impl Ord for PreIdent {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::Alpha(_)) => Ordering::Less,
            (Self::Alpha(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::Alpha(a), Self::Alpha(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreIdent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Strict SemVer 2.0.0 version (`MAJOR.MINOR.PATCH[-PRE][+BUILD]`).
///
/// ```
/// use nexa_pkg::semver::Version;
/// let v = Version::parse("1.2.3-alpha.1+build.5").unwrap();
/// assert_eq!(v.major, 1);
/// assert!(v.is_prerelease());
/// assert!(Version::parse("v1.2.3").is_err());
/// ```
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Version {
    /// Major version.
    pub major: u64,
    /// Minor version.
    pub minor: u64,
    /// Patch version.
    pub patch: u64,
    /// Parsed prerelease identifiers (empty for normal releases).
    pub pre: Vec<PreIdent>,
    /// Raw prerelease string without leading `-`, if present.
    pub pre_raw: Option<String>,
    /// Optional build metadata without leading `+` (ignored in precedence per SemVer 2.0.0 §10).
    pub build: Option<String>,
}

impl Version {
    /// Constructs a release version without prerelease or build metadata.
    #[must_use]
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
            pre: Vec::new(),
            pre_raw: None,
            build: None,
        }
    }

    /// Returns `true` when this version carries a prerelease tag.
    #[must_use]
    pub fn is_prerelease(&self) -> bool {
        self.pre_raw.is_some()
    }

    /// Parses a strict SemVer 2.0.0 string (rejects leading `v`, leading zeroes on numeric
    /// core parts, empty prerelease/build segments).
    ///
    /// # Errors
    /// Returns [`SemVerError`] on syntax violations.
    pub fn parse(raw: &str) -> Result<Self, SemVerError> {
        let s = raw.trim();
        let err = |reason: &str| SemVerError {
            input: raw.to_string(),
            reason: reason.to_string(),
        };
        if s.is_empty() {
            return Err(err("empty version string"));
        }
        if s.starts_with('v') || s.starts_with('V') {
            return Err(err("leading `v` is forbidden in strict SemVer 2.0.0"));
        }
        let (without_build, build) = match s.split_once('+') {
            Some((left, right)) => {
                if right.is_empty() || !is_valid_dot_id_list(right, false) {
                    return Err(err("invalid build metadata after `+`"));
                }
                (left, Some(right.to_string()))
            }
            None => (s, None),
        };
        let (core, pre_raw) = match without_build.split_once('-') {
            Some((left, right)) => {
                if right.is_empty() || !is_valid_dot_id_list(right, true) {
                    return Err(err("invalid prerelease after `-`"));
                }
                (left, Some(right.to_string()))
            }
            None => (without_build, None),
        };
        let parts: Vec<&str> = core.split('.').collect();
        if parts.len() != 3 {
            return Err(err("expected `MAJOR.MINOR.PATCH`"));
        }
        let major = parse_core_num(parts[0]).ok_or_else(|| err("invalid major version"))?;
        let minor = parse_core_num(parts[1]).ok_or_else(|| err("invalid minor version"))?;
        let patch = parse_core_num(parts[2]).ok_or_else(|| err("invalid patch version"))?;
        let mut pre = Vec::new();
        if let Some(pre_str) = &pre_raw {
            for id in pre_str.split('.') {
                if id.bytes().all(|b| b.is_ascii_digit()) {
                    if id.len() > 1 && id.starts_with('0') {
                        return Err(err(
                            "numeric prerelease identifier must not have leading zeroes",
                        ));
                    }
                    let n = id
                        .parse::<u64>()
                        .map_err(|_| err("numeric prerelease overflow"))?;
                    pre.push(PreIdent::Numeric(n));
                } else {
                    pre.push(PreIdent::Alpha(id.to_string()));
                }
            }
        }
        Ok(Self {
            major,
            minor,
            patch,
            pre,
            pre_raw,
            build,
        })
    }

    /// Strips build metadata (used for canonical precedence comparisons).
    #[must_use]
    pub fn precedence_key(&self) -> Self {
        Self {
            major: self.major,
            minor: self.minor,
            patch: self.patch,
            pre: self.pre.clone(),
            pre_raw: self.pre_raw.clone(),
            build: None,
        }
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre_raw, &other.pre_raw) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(_), Some(_)) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = &self.pre_raw {
            write!(f, "-{pre}")?;
        }
        if let Some(build) = &self.build {
            write!(f, "+{build}")?;
        }
        Ok(())
    }
}

fn parse_core_num(part: &str) -> Option<u64> {
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if part.len() > 1 && part.starts_with('0') {
        return None;
    }
    part.parse::<u64>().ok()
}

fn is_valid_dot_id_list(s: &str, strict_pre: bool) -> bool {
    s.split('.').all(|id| {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return false;
        }
        if strict_pre
            && id.bytes().all(|b| b.is_ascii_digit())
            && id.len() > 1
            && id.starts_with('0')
        {
            return false;
        }
        true
    })
}

/// A single comparator inside a [`VersionReq`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Comparator {
    /// Matches any version (`*`).
    Any,
    /// `=MAJOR[.MINOR[.PATCH[-PRE]]]`
    Exact {
        /// Major number.
        major: u64,
        /// Optional minor constraint (`None` for `1.*` / `=1`).
        minor: Option<u64>,
        /// Optional patch constraint.
        patch: Option<u64>,
        /// Optional prerelease tag.
        pre: Option<String>,
    },
    /// `>=V` (inclusive lower bound).
    GreaterEq(Version),
    /// `>V` (exclusive lower bound).
    Greater(Version),
    /// `<=V` (inclusive upper bound).
    LessEq(Version),
    /// `<V` (exclusive upper bound).
    Less(Version),
}

/// Parsed SemVer 2.0 version requirement (comma-separated conjunction of comparators).
///
/// ```
/// use nexa_pkg::semver::{Version, VersionReq};
/// let req = VersionReq::parse(">=0.1.0, <0.3.0").unwrap();
/// assert!(req.matches(&Version::new(0, 2, 0)));
/// assert!(!req.matches(&Version::new(0, 3, 0)));
/// ```
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VersionReq {
    /// Raw requirement text.
    pub raw: String,
    /// Conjunction of comparators (all must match).
    pub comparators: Vec<Comparator>,
}

impl VersionReq {
    /// Parses a Cargo-compatible SemVer 2.0 version range expression.
    ///
    /// # Errors
    /// Returns [`SemVerError`] on malformed requirements.
    pub fn parse(raw: &str) -> Result<Self, SemVerError> {
        let trimmed = raw.trim();
        let err = |reason: &str| SemVerError {
            input: raw.to_string(),
            reason: reason.to_string(),
        };
        if trimmed.is_empty() {
            return Err(err("empty version requirement"));
        }
        let mut comparators = Vec::new();
        for part in trimmed.split(',') {
            let token = part.trim();
            if token.is_empty() {
                return Err(err("empty comparator between commas"));
            }
            parse_comparator_token(token, raw, &mut comparators)?;
        }
        Ok(Self {
            raw: trimmed.to_string(),
            comparators,
        })
    }

    /// Parses a human-oriented range string that may also carry trailing parenthetical notes
    /// (e.g. `>=0.3.0 (preview 3)` in `adapter.toml`).
    ///
    /// # Errors
    /// Returns [`SemVerError`] if the range part before `(` is invalid.
    pub fn parse_tolerant_annotation(raw: &str) -> Result<Self, SemVerError> {
        let before_paren = raw.split('(').next().unwrap_or(raw).trim();
        Self::parse(before_paren)
    }

    /// Evaluates whether `version` satisfies this requirement under standard prerelease rules.
    #[must_use]
    pub fn matches(&self, version: &Version) -> bool {
        self.matches_with_prerelease(version, false)
    }

    /// Evaluates whether `version` satisfies this requirement, optionally allowing prereleases.
    #[must_use]
    pub fn matches_with_prerelease(&self, version: &Version, allow_prerelease: bool) -> bool {
        if !self
            .comparators
            .iter()
            .all(|c| comparator_matches(c, version))
        {
            return false;
        }
        if !version.is_prerelease() || allow_prerelease {
            return true;
        }
        // Standard Cargo/SemVer prerelease opt-in rule: only match prerelease if the
        // requirement explicitly contains a prerelease with the same (major, minor, patch).
        self.allows_prerelease_for(version)
    }

    /// Returns `true` if this requirement explicitly names a prerelease matching `version`'s core.
    #[must_use]
    pub fn allows_prerelease_for(&self, version: &Version) -> bool {
        if !version.is_prerelease() {
            return true;
        }
        self.comparators.iter().any(|c| match c {
            Comparator::Exact {
                major,
                minor: Some(minor),
                patch: Some(patch),
                pre: Some(_),
            } => *major == version.major && *minor == version.minor && *patch == version.patch,
            Comparator::GreaterEq(v)
            | Comparator::Greater(v)
            | Comparator::LessEq(v)
            | Comparator::Less(v) => {
                v.is_prerelease()
                    && v.major == version.major
                    && v.minor == version.minor
                    && v.patch == version.patch
            }
            _ => false,
        })
    }

    /// Whether this requirement explicitly mentions any prerelease identifier.
    #[must_use]
    pub fn mentions_prerelease(&self) -> bool {
        self.comparators.iter().any(|c| match c {
            Comparator::Exact { pre: Some(_), .. } => true,
            Comparator::GreaterEq(v)
            | Comparator::Greater(v)
            | Comparator::LessEq(v)
            | Comparator::Less(v) => v.is_prerelease(),
            _ => false,
        })
    }

    /// Computes a conservative lower bound (inclusive) if any comparator sets one.
    #[must_use]
    pub fn lower_bound(&self) -> Option<Version> {
        let mut best: Option<Version> = None;
        for c in &self.comparators {
            let candidate = match c {
                Comparator::GreaterEq(v) | Comparator::Greater(v) => Some(v.clone()),
                Comparator::Exact {
                    major,
                    minor,
                    patch,
                    pre,
                } => Some(Version {
                    major: *major,
                    minor: minor.unwrap_or(0),
                    patch: patch.unwrap_or(0),
                    pre: Vec::new(),
                    pre_raw: pre.clone(),
                    build: None,
                }),
                _ => None,
            };
            if let Some(v) = candidate {
                best = Some(match best {
                    Some(cur) if cur > v => cur,
                    _ => v,
                });
            }
        }
        best
    }

    /// Computes a conservative exclusive upper bound (excluding `v`) if any comparator sets one.
    #[must_use]
    pub fn upper_bound(&self) -> Option<Version> {
        let mut best: Option<Version> = None;
        for c in &self.comparators {
            let candidate = match c {
                Comparator::Less(v) | Comparator::LessEq(v) => Some(v.clone()),
                _ => None,
            };
            if let Some(v) = candidate {
                best = Some(match best {
                    Some(cur) if cur < v => cur,
                    _ => v,
                });
            }
        }
        best
    }
}

impl fmt::Display for VersionReq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.raw)
    }
}

fn comparator_matches(c: &Comparator, v: &Version) -> bool {
    match c {
        Comparator::Any => true,
        Comparator::Exact {
            major,
            minor,
            patch,
            pre,
        } => {
            if v.major != *major {
                return false;
            }
            if let Some(min) = minor
                && v.minor != *min
            {
                return false;
            }
            if let Some(pat) = patch
                && v.patch != *pat
            {
                return false;
            }
            match pre {
                Some(p) => v.pre_raw.as_deref() == Some(p.as_str()),
                None => !v.is_prerelease(),
            }
        }
        Comparator::GreaterEq(bound) => v >= bound,
        Comparator::Greater(bound) => v > bound,
        Comparator::LessEq(bound) => v <= bound,
        Comparator::Less(bound) => v < bound,
    }
}

#[allow(clippy::too_many_lines)]
fn parse_comparator_token(
    token: &str,
    full: &str,
    out: &mut Vec<Comparator>,
) -> Result<(), SemVerError> {
    let err = |reason: &str| SemVerError {
        input: full.to_string(),
        reason: reason.to_string(),
    };
    if token == "*" || token == "x" || token == "X" {
        out.push(Comparator::Any);
        return Ok(());
    }
    if let Some(rest) = token.strip_prefix(">=") {
        let p = parse_partial(rest.trim(), full)?;
        let v = make_ver(p.major, p.minor.unwrap_or(0), p.patch.unwrap_or(0), p.pre);
        out.push(Comparator::GreaterEq(v));
        return Ok(());
    }
    if let Some(rest) = token.strip_prefix("<=") {
        let p = parse_partial(rest.trim(), full)?;
        match (p.minor, p.patch) {
            (Some(minor), Some(patch)) => {
                out.push(Comparator::LessEq(make_ver(p.major, minor, patch, p.pre)));
            }
            (Some(minor), None) => {
                out.push(Comparator::Less(Version::new(p.major, minor + 1, 0)));
            }
            (None, None) => {
                out.push(Comparator::Less(Version::new(p.major + 1, 0, 0)));
            }
            _ => return Err(err("invalid `<=` version bound")),
        }
        return Ok(());
    }
    if let Some(rest) = token.strip_prefix('>') {
        let p = parse_partial(rest.trim(), full)?;
        match (p.minor, p.patch) {
            (Some(minor), Some(patch)) => {
                out.push(Comparator::Greater(make_ver(p.major, minor, patch, p.pre)));
            }
            (Some(minor), None) => {
                out.push(Comparator::GreaterEq(Version::new(p.major, minor + 1, 0)));
            }
            (None, None) => {
                out.push(Comparator::GreaterEq(Version::new(p.major + 1, 0, 0)));
            }
            _ => return Err(err("invalid `>` version bound")),
        }
        return Ok(());
    }
    if let Some(rest) = token.strip_prefix('<') {
        let p = parse_partial(rest.trim(), full)?;
        let v = make_ver(p.major, p.minor.unwrap_or(0), p.patch.unwrap_or(0), p.pre);
        out.push(Comparator::Less(v));
        return Ok(());
    }
    if let Some(rest) = token.strip_prefix('^') {
        return parse_caret(rest.trim(), full, out);
    }
    if let Some(rest) = token.strip_prefix('~') {
        return parse_tilde(rest.trim(), full, out);
    }
    if let Some(rest) = token.strip_prefix('=') {
        return parse_exact_or_wildcard(rest.trim(), full, out, true);
    }
    // Bare wildcard forms `1.*`, `1.2.*`, `1.x`, `1.2.x`
    if token.contains('*') || token.contains('x') || token.contains('X') {
        return parse_exact_or_wildcard(token, full, out, false);
    }
    // Bare shorthand like `1.2.3` or `1.2` or `1` follows Cargo caret semantics (`^1.2.3`).
    parse_caret(token, full, out)
}

struct PartialVersion {
    major: u64,
    minor: Option<u64>,
    patch: Option<u64>,
    pre: Option<String>,
}

fn parse_partial(raw: &str, full: &str) -> Result<PartialVersion, SemVerError> {
    let err = |reason: &str| SemVerError {
        input: full.to_string(),
        reason: reason.to_string(),
    };
    let (without_build, _) = match raw.split_once('+') {
        Some((l, r)) => {
            if r.is_empty() {
                return Err(err("empty build metadata after `+`"));
            }
            (l, Some(r))
        }
        None => (raw, None),
    };
    let (core, pre) = match without_build.split_once('-') {
        Some((l, r)) => {
            if r.is_empty() || !is_valid_dot_id_list(r, true) {
                return Err(err("invalid prerelease identifier"));
            }
            (l, Some(r.to_string()))
        }
        None => (without_build, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    if parts.is_empty() || parts.len() > 3 {
        return Err(err("expected 1 to 3 numeric version components"));
    }
    let major = parse_core_num(parts[0]).ok_or_else(|| err("invalid major version"))?;
    let minor = if parts.len() >= 2 {
        Some(parse_core_num(parts[1]).ok_or_else(|| err("invalid minor version"))?)
    } else {
        None
    };
    let patch = if parts.len() == 3 {
        Some(parse_core_num(parts[2]).ok_or_else(|| err("invalid patch version"))?)
    } else {
        None
    };
    if pre.is_some() && patch.is_none() {
        return Err(err("prerelease requires MAJOR.MINOR.PATCH"));
    }
    Ok(PartialVersion {
        major,
        minor,
        patch,
        pre,
    })
}

fn make_ver(major: u64, minor: u64, patch: u64, pre: Option<String>) -> Version {
    let pre_idents = pre
        .as_ref()
        .map(|s| {
            s.split('.')
                .map(|id| {
                    if id.bytes().all(|b| b.is_ascii_digit())
                        && let Ok(n) = id.parse::<u64>()
                    {
                        PreIdent::Numeric(n)
                    } else {
                        PreIdent::Alpha(id.to_string())
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Version {
        major,
        minor,
        patch,
        pre: pre_idents,
        pre_raw: pre,
        build: None,
    }
}

fn parse_caret(raw: &str, full: &str, out: &mut Vec<Comparator>) -> Result<(), SemVerError> {
    let p = parse_partial(raw, full)?;
    let min = make_ver(p.major, p.minor.unwrap_or(0), p.patch.unwrap_or(0), p.pre);
    let max = if p.major > 0 {
        Version::new(p.major + 1, 0, 0)
    } else if let Some(minor) = p.minor {
        if minor > 0 || p.minor.is_none() {
            Version::new(0, minor + 1, 0)
        } else if let Some(patch) = p.patch {
            Version::new(0, 0, patch + 1)
        } else {
            Version::new(0, 1, 0)
        }
    } else {
        Version::new(1, 0, 0)
    };
    out.push(Comparator::GreaterEq(min));
    out.push(Comparator::Less(max));
    Ok(())
}

fn parse_tilde(raw: &str, full: &str, out: &mut Vec<Comparator>) -> Result<(), SemVerError> {
    let p = parse_partial(raw, full)?;
    let min = make_ver(p.major, p.minor.unwrap_or(0), p.patch.unwrap_or(0), p.pre);
    let max = match p.minor {
        Some(minor) => Version::new(p.major, minor + 1, 0),
        None => Version::new(p.major + 1, 0, 0),
    };
    out.push(Comparator::GreaterEq(min));
    out.push(Comparator::Less(max));
    Ok(())
}

fn parse_exact_or_wildcard(
    raw: &str,
    full: &str,
    out: &mut Vec<Comparator>,
    allow_partial_exact: bool,
) -> Result<(), SemVerError> {
    let err = |reason: &str| SemVerError {
        input: full.to_string(),
        reason: reason.to_string(),
    };
    if raw.contains('-') || raw.contains('+') {
        let v = Version::parse(raw).map_err(|e| err(&e.reason))?;
        out.push(Comparator::Exact {
            major: v.major,
            minor: Some(v.minor),
            patch: Some(v.patch),
            pre: v.pre_raw,
        });
        return Ok(());
    }
    let parts: Vec<&str> = raw.split('.').collect();
    if parts.is_empty() || parts.len() > 3 {
        return Err(err("invalid version specification"));
    }
    let is_wild = |s: &str| matches!(s, "*" | "x" | "X");
    if is_wild(parts[0]) {
        if parts[1..].iter().all(|p| is_wild(p)) {
            out.push(Comparator::Any);
            return Ok(());
        }
        return Err(err("wildcard must be trailing"));
    }
    let major = parse_core_num(parts[0]).ok_or_else(|| err("invalid major version"))?;
    if parts.len() == 1 {
        let _ = allow_partial_exact;
        out.push(Comparator::Exact {
            major,
            minor: None,
            patch: None,
            pre: None,
        });
        return Ok(());
    }
    if is_wild(parts[1]) {
        if parts.len() == 2 || (parts.len() == 3 && is_wild(parts[2])) {
            out.push(Comparator::Exact {
                major,
                minor: None,
                patch: None,
                pre: None,
            });
            return Ok(());
        }
        return Err(err("wildcard must be trailing"));
    }
    let minor = parse_core_num(parts[1]).ok_or_else(|| err("invalid minor version"))?;
    if parts.len() == 2 {
        if !allow_partial_exact {
            return Err(err("unexpected wildcard"));
        }
        out.push(Comparator::Exact {
            major,
            minor: Some(minor),
            patch: None,
            pre: None,
        });
        return Ok(());
    }
    if is_wild(parts[2]) {
        out.push(Comparator::Exact {
            major,
            minor: Some(minor),
            patch: None,
            pre: None,
        });
        return Ok(());
    }
    // Full exact version `1.2.3[-pre][+build]`
    let v = Version::parse(raw).map_err(|e| err(&e.reason))?;
    out.push(Comparator::Exact {
        major: v.major,
        minor: Some(v.minor),
        patch: Some(v.patch),
        pre: v.pre_raw,
    });
    Ok(())
}

/// Checks whether `target_ver` is within a small margin below the exclusive upper bound of `req`
/// (used for `W0802`: "adapter or dependency version near end of declared compatibility range").
#[must_use]
pub fn is_near_upper_bound(req: &VersionReq, target_ver: &Version) -> bool {
    let Some(upper) = req.upper_bound() else {
        return false;
    };
    if !req.matches(target_ver) {
        return false;
    }
    if upper.major > 0 && upper.minor == 0 && upper.patch == 0 && !upper.is_prerelease() {
        // Major upper bound like `<0.2.0`: near bound if target.minor + 1 == upper.minor
        // (pre-1.0 minor is breaking, e.g., 0.1.x when upper is <0.2!)
        if upper.major == 0 {
            return target_ver.major == 0 && target_ver.minor + 1 >= upper.minor;
        }
        return target_ver.major + 1 == upper.major && target_ver.minor == 0;
    }
    upper.major == target_ver.major
        && upper.minor == target_ver.minor
        && target_ver.patch + 1 >= upper.patch
}

/// Checks whether `latest` is at or within 1 minor release of `req`'s exclusive upper bound
/// (used to emit `W0802` stale/tight upper-bound advisories per `PACKAGE_MANAGER.md §3.3`).
#[must_use]
pub fn check_upper_bound_proximity(req: &VersionReq, latest: &Version) -> bool {
    if req.matches_with_prerelease(latest, false) {
        return false;
    }
    req.comparators.iter().any(|c| match c {
        Comparator::Less(upper) => {
            if upper.major > 0 && upper.minor == 0 && upper.patch == 0 {
                latest.major == upper.major && latest.minor <= 1
            } else {
                latest.major == upper.major && latest.minor.abs_diff(upper.minor) <= 1
            }
        }
        Comparator::LessEq(upper) => {
            latest >= upper && latest.major == upper.major && latest.minor <= upper.minor + 1
        }
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_precedence_follows_spec() {
        let mut vs = [
            Version::parse("1.0.0-alpha").unwrap(),
            Version::parse("1.0.0-alpha.1").unwrap(),
            Version::parse("1.0.0-alpha.beta").unwrap(),
            Version::parse("1.0.0-beta").unwrap(),
            Version::parse("1.0.0-beta.2").unwrap(),
            Version::parse("1.0.0-beta.11").unwrap(),
            Version::parse("1.0.0-rc.1").unwrap(),
            Version::parse("1.0.0").unwrap(),
        ];
        vs.sort();
        let strs: Vec<String> = vs.iter().map(ToString::to_string).collect();
        assert_eq!(
            strs,
            vec![
                "1.0.0-alpha",
                "1.0.0-alpha.1",
                "1.0.0-alpha.beta",
                "1.0.0-beta",
                "1.0.0-beta.2",
                "1.0.0-beta.11",
                "1.0.0-rc.1",
                "1.0.0",
            ]
        );
    }

    #[test]
    fn caret_tilde_wildcard_and_prerelease_rules() {
        assert!(
            VersionReq::parse("^1.2.3")
                .unwrap()
                .matches(&Version::new(1, 9, 0))
        );
        assert!(
            !VersionReq::parse("^1.2.3")
                .unwrap()
                .matches(&Version::new(2, 0, 0))
        );
        assert!(
            VersionReq::parse("^0.2.3")
                .unwrap()
                .matches(&Version::new(0, 2, 9))
        );
        assert!(
            !VersionReq::parse("^0.2.3")
                .unwrap()
                .matches(&Version::new(0, 3, 0))
        );
        assert!(
            VersionReq::parse("^0.0.3")
                .unwrap()
                .matches(&Version::new(0, 0, 3))
        );
        assert!(
            !VersionReq::parse("^0.0.3")
                .unwrap()
                .matches(&Version::new(0, 0, 4))
        );
        assert!(
            VersionReq::parse("~1.2.3")
                .unwrap()
                .matches(&Version::new(1, 2, 9))
        );
        assert!(
            !VersionReq::parse("~1.2.3")
                .unwrap()
                .matches(&Version::new(1, 3, 0))
        );
        assert!(
            VersionReq::parse("1.2.*")
                .unwrap()
                .matches(&Version::new(1, 2, 7))
        );
        assert!(
            !VersionReq::parse("1.2.*")
                .unwrap()
                .matches(&Version::new(1, 3, 0))
        );
        // Prerelease opt-in
        let pre = Version::parse("1.2.3-alpha.1").unwrap();
        assert!(!VersionReq::parse("^1.0.0").unwrap().matches(&pre));
        assert!(
            VersionReq::parse(">=1.2.3-alpha.1, <2.0.0")
                .unwrap()
                .matches(&pre)
        );
        assert!(
            VersionReq::parse("^1.0.0")
                .unwrap()
                .matches_with_prerelease(&pre, true)
        );
    }
}
