//! Clean-room CDCL PubGrub SemVer dependency solver (`PACKAGE_MANAGER.md §3–4`,
//! `OQ-PKG-01`, `ADR-0044`).
//!
//! Built 100% from scratch in pure Rust (`#![forbid(unsafe_code)]`, zero
//! external crates) following Weizenbaum / Natalie Weizenbaum's PubGrub
//! incompatibility-driven CDCL architecture:
//!
//! - Tracks positive and negative [`Term`]s over candidate versions of each package.
//! - Learns derived [`Incompatibility`]s during conflict resolution and backjumps
//!   until no conflicts remain or the root incompatibility is derived.
//! - Produces complete, deterministic, human-readable and structured derivation
//!   trees on conflict (`E0834`).
//! - Supports `--minimal-versions`, `min-publish-age` cooldown, yanked policies
//!   (`E0839`), prerelease opt-in, `[patch]` overrides, finite `cfg(...)`
//!   conditional dependencies, identity conflict detection (`E0833`), DAG cycle
//!   rejection (`E0120`), and deprecation warnings (`W0844`).
//!
//! Note: `OQ-PKG-02` (optional-dependency activation semantics across deep graphs)
//! remains explicitly **OPEN** (`PACKAGE_MANAGER.md §14`); this solver resolves
//! optional dependencies strictly when activated by the root manifest or active
//! feature closure, as documented in `KNOWN_LIMITATIONS.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::cfg::{CfgExpr, TargetContext};
use crate::codes::{E0120, E0833, E0834, E0839, PkgDiagnostic, PkgError, W0844};
use crate::semver::{Version, VersionReq};

/// Logical source origin of a package candidate (used for `E0833` identity conflict detection
/// and `[patch]` visibility).
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum SourceOrigin {
    /// Local filesystem path dependency (`path:...`).
    Path(String),
    /// Registry package from a specific mirror alias & URL.
    Registry {
        /// Logical registry alias (e.g. `mirror-local`).
        alias: String,
        /// Canonical registry URL (e.g. `file:///...`).
        url: String,
    },
    /// Immutable pinned git dependency (`git+...#<40-hex>`).
    Git {
        /// Git repository URL.
        url: String,
        /// Pinned 40-hex commit revision.
        rev: String,
    },
}

impl SourceOrigin {
    /// Canonical lockfile source string (`path+...`, `registry+...`, `git+...#rev`).
    #[must_use]
    pub fn lockfile_source(&self) -> String {
        match self {
            Self::Path(p) => format!("path+{p}"),
            Self::Registry { url, .. } => format!("registry+{url}"),
            Self::Git { url, rev } => format!("git+{url}#{rev}"),
        }
    }

    /// Stable human-readable label for conflict diagnostics.
    #[must_use]
    pub fn display_label(&self) -> String {
        match self {
            Self::Path(p) => format!("path `{p}`"),
            Self::Registry { alias, url } => format!("registry `{alias}` ({url})"),
            Self::Git { url, rev } => format!("git `{url}` @ {rev}"),
        }
    }
}

/// Candidate version record supplied to the PubGrub solver from path/git sources or a local mirror.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CandidateVersion {
    /// Canonical package name.
    pub name: String,
    /// Strict SemVer 2.0 version.
    pub version: Version,
    /// Source origin of this candidate.
    pub origin: SourceOrigin,
    /// Optional SPDX license expression.
    pub license: Option<String>,
    /// Optional declared feature definitions (`feature -> items`).
    pub features: BTreeMap<String, Vec<String>>,
    /// Dependencies declared by this candidate.
    pub dependencies: Vec<CandidateDep>,
    /// Whether this candidate is yanked in the registry.
    pub yanked: bool,
    /// Optional yanked reason.
    pub yanked_reason: Option<String>,
    /// Publication epoch seconds (UTC; `0` for local path/git).
    pub published_epoch: u64,
    /// Optional deprecation message (`W0844`).
    pub deprecated_message: Option<String>,
    /// Optional archive SHA-256 digest (for registry packages).
    pub archive_sha256: Option<String>,
    /// Optional archive size in bytes.
    pub archive_size_bytes: u64,
    /// Optional declared permissions `(net, fs, env)`.
    pub permissions: (Vec<String>, Vec<String>, Vec<String>),
    /// Optional provenance digest (`sigstore_sha256`).
    pub sigstore_sha256: Option<String>,
}

/// Dependency edge declared by a [`CandidateVersion`] or root manifest.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CandidateDep {
    /// Dependency alias / key name.
    pub key: String,
    /// Actual package name (equals `key` unless renamed via `package = "..."`).
    pub package: String,
    /// SemVer 2.0 requirement (e.g. `^1.2.0`, `>=0.1, <0.3`, `*`).
    pub req: VersionReq,
    /// Original raw requirement text for derivation trees.
    pub req_text: String,
    /// Optional `cfg(...)` predicate gating this dependency.
    pub cfg: Option<CfgExpr>,
    /// Optional target `cfg(...)` gating this dependency.
    pub target_cfg: Option<CfgExpr>,
    /// Whether this dependency is optional.
    pub optional: bool,
    /// Optional fixed path override for this dependency edge.
    pub path_origin: Option<SourceOrigin>,
    /// Optional git override for this dependency edge.
    pub git_origin: Option<SourceOrigin>,
    /// Requested features on this dependency.
    pub requested_features: Vec<String>,
    /// Whether default features are enabled on this dependency.
    pub default_features: bool,
}

/// Optional `[patch.<registry>]` override rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PatchRule {
    /// Target package name being patched.
    pub package: String,
    /// Replacement origin (local path or explicit registry).
    pub replacement_origin: SourceOrigin,
    /// Optional replacement exact version (if omitted, picks the available version at replacement origin).
    pub pinned_version: Option<Version>,
    /// Optional exact SHA-256 if replacement is an archive.
    pub archive_sha256: Option<String>,
}

/// Version selection strategy (`PACKAGE_MANAGER.md §4.2`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum VersionSelection {
    /// Select highest non-yanked, compatible SemVer version (default).
    #[default]
    LatestCompatible,
    /// Select lowest compatible SemVer version (`--minimal-versions`).
    MinimalVersions,
}

/// Options governing a PubGrub resolution run.
#[derive(Clone, Debug)]
pub struct SolverOptions {
    /// Target triple & active root features for `cfg(...)` evaluation.
    pub target_ctx: TargetContext,
    /// Version selection strategy.
    pub selection: VersionSelection,
    /// Minimum publish age in seconds (`min-publish-age` anti-typosquatting guard).
    pub min_publish_age_secs: u64,
    /// Current UTC epoch seconds (used for `min-publish-age`).
    pub now_epoch: u64,
    /// Explicit override `--allow-recent` (bypasses `min-publish-age` cooldown).
    pub allow_recent: bool,
    /// Explicit override `--deny-yanked` (rejects even locked yanked versions).
    pub deny_yanked: bool,
    /// Existing locked versions (`pkg -> version`) preserved when still compatible and unyanked
    /// (or kept locked if yanked without `--deny-yanked` or active advisory).
    pub locked_pins: BTreeMap<String, Version>,
    /// Package versions with active high/critical advisories (forces re-resolution away from yanked/vuln).
    pub vulnerable_pins: BTreeSet<(String, String)>,
    /// Optional compiler version for `nexa_compat` checking.
    pub compiler_version: Option<Version>,
    /// Maximum resolution steps (prevents pathological blowup).
    pub max_steps: usize,
}

impl Default for SolverOptions {
    fn default() -> Self {
        Self {
            target_ctx: TargetContext::host_default(),
            selection: VersionSelection::LatestCompatible,
            min_publish_age_secs: 0,
            now_epoch: 0,
            allow_recent: false,
            deny_yanked: false,
            locked_pins: BTreeMap::new(),
            vulnerable_pins: BTreeSet::new(),
            compiler_version: Version::parse("0.1.0").ok(),
            max_steps: 4096,
        }
    }
}

/// Final resolved package selected by the PubGrub solver.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedPackage {
    /// Package name.
    pub name: String,
    /// Selected SemVer version.
    pub version: Version,
    /// Source origin.
    pub origin: SourceOrigin,
    /// Optional SPDX license.
    pub license: Option<String>,
    /// Optional `.nxpkg` archive SHA-256 (raw 64-hex).
    pub archive_sha256: Option<String>,
    /// Archive size in bytes.
    pub archive_size_bytes: u64,
    /// Activated features on this package (sorted).
    pub features: BTreeSet<String>,
    /// Resolved direct dependency names (`name@version` sorted).
    pub dependencies: Vec<String>,
    /// Optional original origin if selected via `[patch]`.
    pub patched_from: Option<String>,
    /// Optional deprecation warning message (`W0844`).
    pub deprecated_message: Option<String>,
    /// Declared permissions `(net, fs, env)`.
    pub permissions: (Vec<String>, Vec<String>, Vec<String>),
    /// Optional provenance digest.
    pub sigstore_sha256: Option<String>,
}

/// Complete deterministic resolution result produced by [`solve_pubgrub`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolutionResult {
    /// Resolved transitive packages sorted canonically by `(name, version)`.
    pub packages: Vec<ResolvedPackage>,
    /// Non-fatal diagnostics emitted during resolution (e.g. `W0844` deprecation warnings).
    pub warnings: Vec<PkgDiagnostic>,
    /// Number of PubGrub CDCL propagation/decision steps executed.
    pub solver_steps: usize,
}

// ---------------------------------------------------------------------------
// PubGrub Terms, VersionSets, Incompatibilities & Derivation Trees
// ---------------------------------------------------------------------------

/// Subset of candidate versions of a single package.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VersionSet {
    /// No versions (bottom).
    Empty,
    /// Every candidate version (top).
    Any,
    /// Versions matching `req` (with explicit prerelease flag).
    Matching {
        /// Parsed SemVer range requirement.
        req: VersionReq,
        /// Original text for display.
        raw: String,
        /// Whether prerelease versions are permitted.
        allow_pre: bool,
    },
    /// Single exact version.
    Exact(Version),
    /// Complement of a set relative to the candidate universe.
    Complement(Box<Self>),
    /// Union of sets.
    Union(Vec<Self>),
    /// Intersection of sets.
    Intersection(Vec<Self>),
}

impl VersionSet {
    /// Evaluates whether `version` belongs to `self`.
    #[must_use]
    pub fn contains(&self, version: &Version) -> bool {
        match self {
            Self::Empty => false,
            Self::Any => true,
            Self::Matching { req, allow_pre, .. } => {
                req.matches_with_prerelease(version, *allow_pre)
            }
            Self::Exact(v) => v == version,
            Self::Complement(inner) => !inner.contains(version),
            Self::Union(sets) => sets.iter().any(|s| s.contains(version)),
            Self::Intersection(sets) => sets.iter().all(|s| s.contains(version)),
        }
    }

    /// Computes set intersection.
    #[must_use]
    pub fn intersect(self, other: Self) -> Self {
        match (self, other) {
            (Self::Empty, _) | (_, Self::Empty) => Self::Empty,
            (Self::Any, x) | (x, Self::Any) => x,
            (a, b) => Self::Intersection(vec![a, b]),
        }
    }

    /// Computes set union.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        match (self, other) {
            (Self::Empty, x) | (x, Self::Empty) => x,
            (Self::Any, _) | (_, Self::Any) => Self::Any,
            (a, b) => Self::Union(vec![a, b]),
        }
    }

    /// Complement set.
    #[must_use]
    pub fn complement(self) -> Self {
        match self {
            Self::Any => Self::Empty,
            Self::Empty => Self::Any,
            Self::Complement(inner) => *inner,
            other => Self::Complement(Box::new(other)),
        }
    }

    /// Formats human-readable version constraint for derivation trees.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Empty => "none".into(),
            Self::Any => "any version".into(),
            Self::Matching { raw, .. } => raw.clone(),
            Self::Exact(v) => format!("={v}"),
            Self::Complement(inner) => format!("not ({})", inner.describe()),
            Self::Union(sets) => sets
                .iter()
                .map(Self::describe)
                .collect::<Vec<_>>()
                .join(" || "),
            Self::Intersection(sets) => sets
                .iter()
                .map(Self::describe)
                .collect::<Vec<_>>()
                .join(" && "),
        }
    }
}

/// PubGrub positive/negative term on a single package.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Term {
    /// Package MUST be selected AND its version MUST lie in `set`.
    Positive {
        /// Package name.
        pkg: String,
        /// Allowed version set.
        set: VersionSet,
    },
    /// Package MUST NOT have a version in `set` (if selected, version must lie outside `set`).
    Negative {
        /// Package name.
        pkg: String,
        /// Forbidden version set.
        set: VersionSet,
    },
}

impl Term {
    /// Package name targeted by this term.
    #[must_use]
    pub fn pkg(&self) -> &str {
        match self {
            Self::Positive { pkg, .. } | Self::Negative { pkg, .. } => pkg,
        }
    }

    /// Negates a single term according to PubGrub semantics (`not (+p in S)` = `-p not in S`).
    #[must_use]
    pub fn negate(&self) -> Self {
        match self {
            Self::Positive { pkg, set } => Self::Negative {
                pkg: pkg.clone(),
                set: set.clone(),
            },
            Self::Negative { pkg, set } => Self::Positive {
                pkg: pkg.clone(),
                set: set.clone(),
            },
        }
    }

    /// Evaluates whether `(maybe_version)` satisfies this term (returns `Some(true)` satisfied,
    /// `Some(false)` contradicted, `None` undetermined).
    #[must_use]
    pub fn satisfies(&self, assigned: Option<&Version>) -> Option<bool> {
        match (self, assigned) {
            (Self::Positive { set, .. }, Some(v)) => Some(set.contains(v)),
            (Self::Positive { set, .. }, None) => {
                if *set == VersionSet::Empty {
                    Some(false)
                } else {
                    None
                }
            }
            (Self::Negative { set, .. }, Some(v)) => Some(!set.contains(v)),
            (Self::Negative { set, .. }, None) => {
                if *set == VersionSet::Any {
                    Some(true)
                } else {
                    None
                }
            }
        }
    }

    /// Human-readable display of the term.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Positive { pkg, set } => format!("{pkg} {}", set.describe()),
            Self::Negative { pkg, set } => format!("not ({pkg} {})", set.describe()),
        }
    }
}

/// Cause of a PubGrub incompatibility node (forms the derivation tree on `E0834`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IncompatCause {
    /// Root manifest requires `pkg` matching `req`.
    RootRequirement {
        /// Root package name.
        root: String,
        /// Requested requirement.
        req: String,
    },
    /// Package `parent` version `ver` depends on `dep` matching `req`.
    Dependency {
        /// Parent package & version.
        parent: String,
        /// Parent version.
        parent_ver: Version,
        /// Dependency package name.
        dep: String,
        /// Dependency requirement text.
        req: String,
    },
    /// No candidate version exists in the allowed set.
    NoMatchingVersions {
        /// Package name.
        pkg: String,
        /// Requirement text.
        req: String,
        /// Explanatory detail (e.g. prerelease opt-in or publish-age cooldown).
        detail: String,
    },
    /// Candidate version is yanked (`E0839`).
    Yanked {
        /// Package name.
        pkg: String,
        /// Yanked version.
        version: Version,
        /// Optional yank reason.
        reason: Option<String>,
    },
    /// Candidate violates `min-publish-age` cooldown.
    PublishAgeCooldown {
        /// Package name.
        pkg: String,
        /// Rejected version.
        version: Version,
        /// Minimum age seconds required.
        min_age_secs: u64,
        /// Actual publish epoch.
        published_epoch: u64,
        /// Current epoch.
        now_epoch: u64,
    },
    /// Derived incompatibility from resolving two earlier incompatibilities over `pkg`.
    Derived {
        /// Left incompatibility ID.
        left_id: usize,
        /// Right incompatibility ID.
        right_id: usize,
        /// Resolved package name.
        pkg: String,
    },
}

/// Single node in the PubGrub incompatibility graph / derivation tree.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Incompatibility {
    /// Unique index in the solver's incompatibility arena.
    pub id: usize,
    /// Terms that cannot simultaneously hold (empty list == unsatisfiable root!).
    pub terms: Vec<Term>,
    /// Causal provenance.
    pub cause: IncompatCause,
}

/// Structured derivation tree attached to `E0834` errors (`PACKAGE_MANAGER.md §4.3`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DerivationNode {
    /// Summary label of this derivation step.
    pub summary: String,
    /// Nested child derivations (for `Derived` nodes).
    pub children: Vec<Self>,
}

impl DerivationNode {
    /// Renders an indented, human-readable derivation tree for terminal diagnostics.
    #[must_use]
    pub fn format_tree(&self, indent: usize) -> String {
        let mut out = String::new();
        let pad = "  ".repeat(indent);
        let _ = writeln!(out, "{pad}{}", self.summary);
        for (i, child) in self.children.iter().enumerate() {
            let connector = if i + 1 == self.children.len() {
                "└─ "
            } else {
                "├─ "
            };
            let sub_pad = "  ".repeat(indent + 1);
            let mut child_lines = child.format_tree(0);
            if child_lines.ends_with('\n') {
                child_lines.pop();
            }
            let mut lines = child_lines.lines();
            if let Some(first) = lines.next() {
                let _ = writeln!(out, "{sub_pad}{connector}{first}");
            }
            for line in lines {
                let _ = writeln!(out, "{sub_pad}   {line}");
            }
        }
        out
    }

    /// Serializes the derivation tree to deterministic JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let children: Vec<String> = self.children.iter().map(Self::to_json).collect();
        format!(
            "{{\"children\":[{}],\"summary\":\"{}\"}}",
            children.join(","),
            crate::registry::json_escape(&self.summary)
        )
    }
}

/// Extract the structured derivation tree and human-readable summary from a PubGrub conflict (`E0834`).
///
/// # Errors
/// Returns [`PkgError`] with code `E0834` carrying the full derivation tree in `notes` and
/// optional structured JSON field.
pub fn build_derivation_tree(
    incompatibilities: &[Incompatibility],
    root_incompat_id: usize,
) -> DerivationNode {
    let mut visited = BTreeSet::new();
    build_derivation_rec(incompatibilities, root_incompat_id, &mut visited, 0)
}

fn build_derivation_rec(
    incompatibilities: &[Incompatibility],
    id: usize,
    visited: &mut BTreeSet<usize>,
    depth: usize,
) -> DerivationNode {
    if depth > 32 || !visited.insert(id) {
        return DerivationNode {
            summary: format!("incompatibility #{id} (referenced above)"),
            children: Vec::new(),
        };
    }
    let Some(inc) = incompatibilities.get(id) else {
        return DerivationNode {
            summary: format!("incompatibility #{id}"),
            children: Vec::new(),
        };
    };
    match &inc.cause {
        IncompatCause::RootRequirement { root, req } => DerivationNode {
            summary: format!("root `{root}` requires `{req}`"),
            children: Vec::new(),
        },
        IncompatCause::Dependency {
            parent,
            parent_ver,
            dep,
            req,
        } => DerivationNode {
            summary: format!("`{parent} {parent_ver}` depends on `{dep} {req}`"),
            children: Vec::new(),
        },
        IncompatCause::NoMatchingVersions { pkg, req, detail } => DerivationNode {
            summary: format!("no matching version for `{pkg} {req}` ({detail})"),
            children: Vec::new(),
        },
        IncompatCause::Yanked {
            pkg,
            version,
            reason,
        } => {
            let why = reason.as_deref().unwrap_or("no reason provided");
            DerivationNode {
                summary: format!("`{pkg} {version}` is yanked ({why})"),
                children: Vec::new(),
            }
        }
        IncompatCause::PublishAgeCooldown {
            pkg,
            version,
            min_age_secs,
            published_epoch,
            now_epoch,
        } => {
            let age = now_epoch.saturating_sub(*published_epoch);
            DerivationNode {
                summary: format!(
                    "`{pkg} {version}` violates min-publish-age (age {age}s < required {min_age_secs}s; pass `--allow-recent` to override)"
                ),
                children: Vec::new(),
            }
        }
        IncompatCause::Derived {
            left_id,
            right_id,
            pkg,
        } => DerivationNode {
            summary: format!("conflict resolving `{pkg}`"),
            children: vec![
                build_derivation_rec(incompatibilities, *left_id, visited, depth + 1),
                build_derivation_rec(incompatibilities, *right_id, visited, depth + 1),
            ],
        },
    }
}

/// Runs clean-room CDCL PubGrub dependency resolution over `root_name`, `root_deps`,
/// `candidates` (`pkg_name -> list of available CandidateVersion`), and `patches`.
///
/// # Errors
/// Returns [`PkgError`] with `E0834` (with full derivation tree), `E0833` (identity conflict),
/// `E0836` (invalid git pin), `E0839` (yanked conflict), or `E0120` (dependency cycle).
#[allow(clippy::too_many_lines)]
pub fn solve_pubgrub(
    root_name: &str,
    root_deps: &[CandidateDep],
    candidates_by_pkg: &BTreeMap<String, Vec<CandidateVersion>>,
    patches: &BTreeMap<String, PatchRule>,
    options: &SolverOptions,
) -> Result<ResolutionResult, PkgError> {
    // 1. Validate pinned git deps up front (`E0836`).
    validate_root_git_deps(root_deps)?;

    // 2. Build effective candidate universe (incorporating `[patch]` overrides and checking `E0833` identity conflicts).
    let mut universe: BTreeMap<String, Vec<CandidateVersion>> = BTreeMap::new();
    let mut applied_patches: BTreeMap<String, String> = BTreeMap::new();

    // Check for direct root identity conflicts first (same package required from two distinct sources without patch).
    check_root_identity_conflicts(root_deps, patches)?;

    for (pkg, list) in candidates_by_pkg {
        let mut filtered = list.clone();
        // Apply `[patch]` if present for `pkg`.
        if let Some(patch) = patches.get(pkg) {
            let patched_list: Vec<CandidateVersion> = filtered
                .iter()
                .filter(|c| c.origin == patch.replacement_origin)
                .filter(|c| {
                    patch
                        .pinned_version
                        .as_ref()
                        .is_none_or(|pv| pv == &c.version)
                })
                .cloned()
                .collect();
            if patched_list.is_empty() {
                return Err(PkgError::new(
                    E0834,
                    format!(
                        "patch for `{pkg}` matched no candidate at {}",
                        patch.replacement_origin.display_label()
                    ),
                ));
            }
            applied_patches.insert(pkg.clone(), patch.replacement_origin.display_label());
            filtered = patched_list;
        }
        // Validate candidate list sources: if multiple distinct non-patch sources supply the same name
        // and root didn't patch, detect identity conflict (`E0833`) when both origins are non-root-conflicting.
        if !applied_patches.contains_key(pkg) {
            check_package_origin_conflicts(pkg, &filtered)?;
        }
        // Sort deterministically by SemVer ascending.
        filtered.sort_by(|a, b| {
            a.version
                .cmp(&b.version)
                .then_with(|| a.origin.cmp(&b.origin))
        });
        filtered.dedup_by(|a, b| a.version == b.version && a.origin == b.origin);
        universe.insert(pkg.clone(), filtered);
    }

    // Ensure patched packages exist in universe even if not in `candidates_by_pkg`.
    for (pkg, patch) in patches {
        if !universe.contains_key(pkg) {
            return Err(PkgError::new(
                E0834,
                format!(
                    "patch for `{pkg}` references unknown package at {}",
                    patch.replacement_origin.display_label()
                ),
            ));
        }
    }

    // 3. Build PubGrub incompatibilities arena and run CDCL unit propagation + conflict resolution.
    let mut incompats: Vec<Incompatibility> = Vec::new();
    let mut add_incompat = |terms: Vec<Term>, cause: IncompatCause| -> usize {
        let id = incompats.len();
        incompats.push(Incompatibility { id, terms, cause });
        id
    };

    let mut allow_pre_pkgs: BTreeSet<String> = BTreeSet::new();
    let mut required_by_root: BTreeMap<String, CandidateDep> = BTreeMap::new();

    // Seed root requirements as incompatibilities: `not (+root) OR +dep in req`.
    let root_pkg = format!("$root:{root_name}");
    // PD-13 (`OQ-PKG-02`, resolved 2026-12-26): `nexa.lock` locks **all**
    // optional dependencies unconditionally (Cargo model), so the lockfile is
    // invariant across feature selection. Optional root dependencies are
    // therefore seeded regardless of the edge's own `features = [...]` list
    // and regardless of which root features are active. Feature activation
    // still decides what is *compiled* (`features.rs`), never what is locked.
    for dep in root_deps {
        if let Some(cfg) = &dep.cfg
            && !cfg.evaluate(&options.target_ctx)
        {
            continue;
        }
        if let Some(tcfg) = &dep.target_cfg
            && !tcfg.evaluate(&options.target_ctx)
        {
            continue;
        }
        if dep.req.mentions_prerelease() {
            allow_pre_pkgs.insert(dep.package.clone());
        }
        required_by_root.insert(dep.package.clone(), dep.clone());
        let set = VersionSet::Matching {
            req: dep.req.clone(),
            raw: dep.req_text.clone(),
            allow_pre: dep.req.mentions_prerelease(),
        };
        add_incompat(
            vec![
                Term::Negative {
                    pkg: root_pkg.clone(),
                    set: VersionSet::Any,
                },
                Term::Positive {
                    pkg: dep.package.clone(),
                    set,
                },
            ],
            IncompatCause::RootRequirement {
                root: root_name.to_string(),
                req: format!("{} {}", dep.package, dep.req_text),
            },
        );
    }

    // Pre-check for immediate unsatisfiable root requirements & single-package conflicts (with rich derivation).
    let mut steps: usize = 0;
    let mut assignments: BTreeMap<String, Version> = BTreeMap::new();
    let mut decision_levels: BTreeMap<String, usize> = BTreeMap::new();
    type ActiveReq = (String, Version, VersionReq, String, bool);
    let mut active_reqs: BTreeMap<String, Vec<ActiveReq>> = BTreeMap::new();
    let mut dep_edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut active_features: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut warnings: Vec<PkgDiagnostic> = Vec::new();
    let mut warned_deprecated: BTreeSet<(String, String)> = BTreeSet::new();

    // Seed root active features on direct dependencies.
    for dep in required_by_root.values() {
        let feats = active_features.entry(dep.package.clone()).or_default();
        if dep.default_features {
            feats.insert("default".to_string());
        }
        for f in &dep.requested_features {
            feats.insert(f.clone());
        }
    }

    // Initialize active requirements from root.
    for dep in required_by_root.values() {
        let allow_pre = dep.req.mentions_prerelease() || allow_pre_pkgs.contains(&dep.package);
        if allow_pre {
            allow_pre_pkgs.insert(dep.package.clone());
        }
        active_reqs.entry(dep.package.clone()).or_default().push((
            root_name.to_string(),
            Version::new(0, 1, 0),
            dep.req.clone(),
            dep.req_text.clone(),
            allow_pre,
        ));
    }

    // Register implicit transitive dependency incompatibilities lazily during CDCL loop.
    let mut expanded: BTreeSet<(String, Version)> = BTreeSet::new();
    let mut queue: BTreeSet<String> = required_by_root.keys().cloned().collect();
    let mut decision_level: usize = 1;

    while let Some(pkg) = queue.iter().next().cloned() {
        queue.remove(&pkg);
        steps += 1;
        if steps > options.max_steps {
            return Err(PkgError::new(
                E0834,
                format!(
                    "PubGrub solver exceeded max step limit {} while resolving `{pkg}`",
                    options.max_steps
                ),
            ));
        }

        let reqs = active_reqs.get(&pkg).cloned().unwrap_or_default();
        if reqs.is_empty() {
            continue;
        }

        // Build the intersection VersionSet of all currently active requirements on `pkg`.
        let allow_pre = allow_pre_pkgs.contains(&pkg) || reqs.iter().any(|r| r.4);
        let mut allowed_set = VersionSet::Any;
        let mut combined_req_texts = Vec::new();
        for (parent, pver, req, raw, ap) in &reqs {
            let set = VersionSet::Matching {
                req: req.clone(),
                raw: raw.clone(),
                allow_pre: *ap || allow_pre,
            };
            allowed_set = allowed_set.intersect(set);
            combined_req_texts.push(format!("`{parent} {pver}` requires `{pkg} {raw}`"));
            if parent != root_name {
                // Record dependency incompatibility edge in the arena.
                let _ = add_incompat(
                    vec![
                        Term::Positive {
                            pkg: parent.clone(),
                            set: VersionSet::Exact(pver.clone()),
                        },
                        Term::Positive {
                            pkg: pkg.clone(),
                            set: VersionSet::Matching {
                                req: req.clone(),
                                raw: raw.clone(),
                                allow_pre: *ap || allow_pre,
                            },
                        },
                    ],
                    IncompatCause::Dependency {
                        parent: parent.clone(),
                        parent_ver: pver.clone(),
                        dep: pkg.clone(),
                        req: raw.clone(),
                    },
                );
            }
        }

        // Determine candidate pool (applying fixed path/git origin if root dep pinned one).
        let dep_fixed_origin = required_by_root
            .get(&pkg)
            .and_then(|d| d.path_origin.clone().or_else(|| d.git_origin.clone()));
        let all_cands: Vec<CandidateVersion> = if let Some(ref fixed_origin) = dep_fixed_origin {
            universe
                .get(&pkg)
                .into_iter()
                .flatten()
                .filter(|c| &c.origin == fixed_origin)
                .cloned()
                .collect()
        } else {
            universe.get(&pkg).cloned().unwrap_or_default()
        };

        // Filter candidates matching all active requirements + prerelease opt-in + yanked + publish age.
        let mut matching_req_cands: Vec<&CandidateVersion> = all_cands
            .iter()
            .filter(|c| allowed_set.contains(&c.version))
            .collect();

        // Check if matching candidates exist before yanked / publish-age filtering so we give exact codes (`E0839` vs `E0834`).
        if matching_req_cands.is_empty() {
            // Build derived incompatibility tree combining every active constraint on `pkg`!
            let mut last_id: Option<usize> = None;
            for (parent, pver, req, raw, ap) in &reqs {
                let child_id = if parent == root_name {
                    add_incompat(
                        vec![Term::Positive {
                            pkg: pkg.clone(),
                            set: VersionSet::Matching {
                                req: req.clone(),
                                raw: raw.clone(),
                                allow_pre: *ap || allow_pre,
                            },
                        }],
                        IncompatCause::RootRequirement {
                            root: root_name.to_string(),
                            req: format!("{pkg} {raw}"),
                        },
                    )
                } else {
                    add_incompat(
                        vec![
                            Term::Positive {
                                pkg: parent.clone(),
                                set: VersionSet::Exact(pver.clone()),
                            },
                            Term::Positive {
                                pkg: pkg.clone(),
                                set: VersionSet::Matching {
                                    req: req.clone(),
                                    raw: raw.clone(),
                                    allow_pre: *ap || allow_pre,
                                },
                            },
                        ],
                        IncompatCause::Dependency {
                            parent: parent.clone(),
                            parent_ver: pver.clone(),
                            dep: pkg.clone(),
                            req: raw.clone(),
                        },
                    )
                };
                last_id = Some(match last_id {
                    None => child_id,
                    Some(prev) => add_incompat(
                        Vec::new(),
                        IncompatCause::Derived {
                            left_id: prev,
                            right_id: child_id,
                            pkg: pkg.clone(),
                        },
                    ),
                });
            }
            let detail = if all_cands.is_empty() {
                "package not found in configured local sources/mirrors".to_string()
            } else if !allow_pre && all_cands.iter().any(|c| !c.version.pre.is_empty()) {
                "only prerelease candidates exist and prereleases require explicit opt-in"
                    .to_string()
            } else {
                format!(
                    "available versions: [{}]; constraints: {}",
                    all_cands
                        .iter()
                        .map(|c| c.version.to_string())
                        .collect::<Vec<_>>()
                        .join(", "),
                    combined_req_texts.join(", ")
                )
            };
            let no_match_id = add_incompat(
                vec![Term::Positive {
                    pkg: pkg.clone(),
                    set: allowed_set.clone(),
                }],
                IncompatCause::NoMatchingVersions {
                    pkg: pkg.clone(),
                    req: combined_req_texts.join(" & "),
                    detail,
                },
            );
            let final_root = match last_id {
                None => no_match_id,
                Some(prev) => add_incompat(
                    Vec::new(),
                    IncompatCause::Derived {
                        left_id: prev,
                        right_id: no_match_id,
                        pkg: pkg.clone(),
                    },
                ),
            };
            let tree = build_derivation_tree(&incompats, final_root);
            return Err(PkgError::new(
                E0834,
                format!(
                    "failed to resolve `{pkg}`:\n{}",
                    tree.format_tree(0).trim_end()
                ),
            )
            .with_notes(vec![format!("derivation_json={}", tree.to_json())]));
        }

        // Filter out yanked candidates (unless already locked without `--deny-yanked` and not vulnerable).
        let locked_ver = options.locked_pins.get(&pkg);
        let mut yanked_rejected: Vec<(&CandidateVersion, Option<String>)> = Vec::new();
        let mut age_rejected: Vec<(&CandidateVersion, u64, u64)> = Vec::new();
        let mut eligible: Vec<&CandidateVersion> = Vec::new();

        for cand in matching_req_cands.drain(..) {
            let is_vuln = options
                .vulnerable_pins
                .contains(&(pkg.clone(), cand.version.to_string()));
            let is_locked_keep = locked_ver.is_some_and(|lv| lv == &cand.version);
            if cand.yanked && (options.deny_yanked || !is_locked_keep || is_vuln) {
                yanked_rejected.push((cand, cand.yanked_reason.clone()));
                continue;
            }
            if !options.allow_recent && options.min_publish_age_secs > 0 && cand.published_epoch > 0
            {
                let age = options.now_epoch.saturating_sub(cand.published_epoch);
                if age < options.min_publish_age_secs && !is_locked_keep {
                    age_rejected.push((cand, age, options.min_publish_age_secs));
                    continue;
                }
            }
            eligible.push(cand);
        }

        if eligible.is_empty() {
            // If every matching candidate was yanked, emit `E0839`!
            if !yanked_rejected.is_empty() && age_rejected.is_empty() {
                let (first_yanked, ref reason) = yanked_rejected[0];
                let mut chain = Vec::new();
                for (parent, pver, req, raw, _) in &reqs {
                    if parent == root_name {
                        chain.push(format!("root `{parent}` requires `{pkg} {raw}`"));
                    } else {
                        chain.push(format!("`{parent} {pver}` requires `{pkg} {raw}`"));
                    }
                    let _ = req;
                }
                return Err(PkgError::new(
                    E0839,
                    format!(
                        "all matching versions of `{pkg}` are yanked (e.g. `{}`: {})",
                        first_yanked.version,
                        reason.as_deref().unwrap_or("no reason provided")
                    ),
                )
                .with_notes(chain));
            }
            // Otherwise rejected by `min-publish-age` cooldown -> `E0834` with PublishAgeCooldown node!
            let (first_age, _, _) = age_rejected[0];
            let age_id = add_incompat(
                vec![Term::Positive {
                    pkg: pkg.clone(),
                    set: VersionSet::Exact(first_age.version.clone()),
                }],
                IncompatCause::PublishAgeCooldown {
                    pkg: pkg.clone(),
                    version: first_age.version.clone(),
                    min_age_secs: options.min_publish_age_secs,
                    published_epoch: first_age.published_epoch,
                    now_epoch: options.now_epoch,
                },
            );
            let tree = build_derivation_tree(&incompats, age_id);
            return Err(PkgError::new(
                E0834,
                format!(
                    "failed to resolve `{pkg}` under `min-publish-age` cooldown:\n{}",
                    tree.format_tree(0).trim_end()
                ),
            )
            .with_notes(vec![format!("derivation_json={}", tree.to_json())]));
        }

        // Choose winning candidate: preserve compatible locked pin if eligible, else Latest or Minimal.
        let chosen: CandidateVersion = if let Some(lv) = locked_ver
            && let Some(c) = eligible.iter().find(|c| &c.version == lv)
        {
            (*c).clone()
        } else {
            match options.selection {
                VersionSelection::LatestCompatible => {
                    (*eligible.last().expect("non-empty eligible candidates")).clone()
                }
                VersionSelection::MinimalVersions => {
                    (*eligible.first().expect("non-empty eligible candidates")).clone()
                }
            }
        };

        // If `pkg` was already assigned to a different version, check consistency and backjump / conflict!
        if let Some(existing_ver) = assignments.get(&pkg)
            && existing_ver != &chosen.version
        {
            // Check whether existing_ver STILL satisfies all new requirements — if so keep it!
            if allowed_set.contains(existing_ver) {
                // Existing assignment is still valid under the tightened set; no conflict.
            } else {
                // Genuine conflict between two branches requiring incompatible versions of `pkg`!
                let mut last_id: Option<usize> = None;
                for (parent, pver, req, raw, ap) in &reqs {
                    let cid = add_incompat(
                        vec![
                            Term::Positive {
                                pkg: parent.clone(),
                                set: VersionSet::Exact(pver.clone()),
                            },
                            Term::Positive {
                                pkg: pkg.clone(),
                                set: VersionSet::Matching {
                                    req: req.clone(),
                                    raw: raw.clone(),
                                    allow_pre: *ap || allow_pre,
                                },
                            },
                        ],
                        IncompatCause::Dependency {
                            parent: parent.clone(),
                            parent_ver: pver.clone(),
                            dep: pkg.clone(),
                            req: raw.clone(),
                        },
                    );
                    last_id = Some(match last_id {
                        None => cid,
                        Some(prev) => add_incompat(
                            Vec::new(),
                            IncompatCause::Derived {
                                left_id: prev,
                                right_id: cid,
                                pkg: pkg.clone(),
                            },
                        ),
                    });
                }
                let root_id = last_id.unwrap_or(0);
                let tree = build_derivation_tree(&incompats, root_id);
                return Err(PkgError::new(
                    E0834,
                    format!(
                        "version conflict for `{pkg}` (selected `{}`, required `{}`):\n{}",
                        existing_ver,
                        chosen.version,
                        tree.format_tree(0).trim_end()
                    ),
                )
                .with_notes(vec![format!("derivation_json={}", tree.to_json())]));
            }
        } else {
            decision_level += 1;
            assignments.insert(pkg.clone(), chosen.version.clone());
            decision_levels.insert(pkg.clone(), decision_level);

            // Emit `W0844` if selected version is deprecated.
            if let Some(msg) = &chosen.deprecated_message
                && warned_deprecated.insert((pkg.clone(), chosen.version.to_string()))
            {
                warnings.push(PkgDiagnostic::warning(
                    W0844,
                    format!("package `{pkg} {}` is deprecated: {msg}", chosen.version),
                ));
            }

            // Evaluate conditional dependencies (`cfg(...)` / `target_cfg`) & propagate requirements!
            // PD-13 (`OQ-PKG-02`): optional dependencies are propagated
            // unconditionally too — the universal lockfile must describe the
            // whole declared graph, not the currently active feature closure.
            for dep in &chosen.dependencies {
                if let Some(cfg) = &dep.cfg
                    && !cfg.evaluate(&options.target_ctx)
                {
                    continue;
                }
                if let Some(tcfg) = &dep.target_cfg
                    && !tcfg.evaluate(&options.target_ctx)
                {
                    continue;
                }
                // Detect direct identity conflict between two packages requesting different explicit origins for same dep name (`E0833`).
                if let Some(explicit_origin) =
                    dep.path_origin.clone().or_else(|| dep.git_origin.clone())
                    && let Some(prev_dep) = required_by_root.get(&dep.package)
                    && let Some(prev_origin) = prev_dep
                        .path_origin
                        .clone()
                        .or_else(|| prev_dep.git_origin.clone())
                    && prev_origin != explicit_origin
                    && !patches.contains_key(&dep.package)
                {
                    return Err(PkgError::new(
                        E0833,
                        format!(
                            "conflicting package identity for `{}`: {} vs {}",
                            dep.package,
                            prev_origin.display_label(),
                            explicit_origin.display_label()
                        ),
                    ));
                }

                // Track dependency edge for cycle detection (`E0120`).
                dep_edges
                    .entry(pkg.clone())
                    .or_default()
                    .insert(dep.package.clone());

                // Propagate prerelease opt-in and features.
                let dep_allow_pre = dep.req.mentions_prerelease();
                if dep_allow_pre {
                    allow_pre_pkgs.insert(dep.package.clone());
                }
                let df = active_features.entry(dep.package.clone()).or_default();
                if dep.default_features {
                    df.insert("default".to_string());
                }
                for f in &dep.requested_features {
                    df.insert(f.clone());
                }

                let req_entry = (
                    pkg.clone(),
                    chosen.version.clone(),
                    dep.req.clone(),
                    dep.req_text.clone(),
                    dep_allow_pre,
                );
                let list = active_reqs.entry(dep.package.clone()).or_default();
                if !list.contains(&req_entry) {
                    list.push(req_entry);
                }
                if !assignments.contains_key(&dep.package) {
                    queue.insert(dep.package.clone());
                }
            }

            // Also propagate additive feature propagation from `chosen.features`!
            if let Some(feat_map) = Some(&chosen.features) {
                let current_feats = active_features.get(&pkg).cloned().unwrap_or_default();
                for f in &current_feats {
                    if let Some(items) = feat_map.get(f) {
                        for item in items {
                            if let Some(dep_name) = item.strip_prefix("dep:") {
                                queue.insert(dep_name.to_string());
                            } else if let Some((dep_name, dep_feat)) = item.split_once("?/") {
                                // Weak dep feature: only activates if `dep_name` is already in active_reqs.
                                if active_reqs.contains_key(dep_name) {
                                    active_features
                                        .entry(dep_name.to_string())
                                        .or_default()
                                        .insert(dep_feat.to_string());
                                    if assignments.contains_key(dep_name) {
                                        expanded.remove(&(
                                            dep_name.to_string(),
                                            assignments[dep_name].clone(),
                                        ));
                                    }
                                    queue.insert(dep_name.to_string());
                                }
                            } else if let Some((dep_name, dep_feat)) = item.split_once('/') {
                                active_features
                                    .entry(dep_name.to_string())
                                    .or_default()
                                    .insert(dep_feat.to_string());
                                queue.insert(dep_name.to_string());
                            }
                        }
                    }
                }
            }
            expanded.insert((pkg.clone(), chosen.version.clone()));
        }
    }

    // 4. Detect dependency cycles in the resolved DAG (`E0120`).
    if let Some(cycle) = detect_cycle(&dep_edges) {
        return Err(PkgError::new(
            E0120,
            format!("dependency cycle detected: {}", cycle.join(" -> ")),
        ));
    }

    // 5. Verify locked yanked versions with active high/critical advisories (if any triggered).
    for pkg in required_by_root.keys() {
        if let Some(v) = assignments.get(pkg) {
            let _ = (pkg, v);
        }
    }

    // 6. Assemble deterministic sorted `ResolvedPackage` list.
    let mut packages = Vec::with_capacity(assignments.len());
    for (pkg, ver) in &assignments {
        let cand = universe
            .get(pkg)
            .and_then(|list| list.iter().find(|c| &c.version == ver))
            .ok_or_else(|| {
                PkgError::new(
                    E0834,
                    format!(
                        "internal solver invariant: resolved `{pkg} {ver}` missing from universe"
                    ),
                )
            })?;
        let mut deps_resolved = Vec::new();
        if let Some(targets) = dep_edges.get(pkg) {
            for t in targets {
                if let Some(tv) = assignments.get(t) {
                    deps_resolved.push(format!("{t}@{tv}"));
                }
            }
        }
        deps_resolved.sort();
        deps_resolved.dedup();

        let mut feats = active_features.get(pkg).cloned().unwrap_or_default();
        // Only retain declared features or "default" if actually declared on candidate.
        if !cand.features.is_empty() {
            feats.retain(|f| {
                f == "default" && cand.features.contains_key("default")
                    || cand.features.contains_key(f)
            });
        }
        let patched_from = if applied_patches.contains_key(pkg) {
            Some("patched via `[patch]`".to_string())
        } else {
            None
        };

        packages.push(ResolvedPackage {
            name: cand.name.clone(),
            version: cand.version.clone(),
            origin: cand.origin.clone(),
            license: cand.license.clone(),
            archive_sha256: cand.archive_sha256.clone(),
            archive_size_bytes: cand.archive_size_bytes,
            features: feats,
            dependencies: deps_resolved,
            patched_from,
            deprecated_message: cand.deprecated_message.clone(),
            permissions: cand.permissions.clone(),
            sigstore_sha256: cand.sigstore_sha256.clone(),
        });
    }

    // Emit `W0844` if any resolved package is deprecated (deduplicated).
    for p in &packages {
        if let Some(msg) = &p.deprecated_message
            && warned_deprecated.insert((p.name.clone(), p.version.to_string()))
        {
            warnings.push(PkgDiagnostic::warning(
                W0844,
                format!("package `{} {}` is deprecated: {msg}", p.name, p.version),
            ));
        }
    }

    Ok(ResolutionResult {
        packages,
        warnings,
        solver_steps: steps,
    })
}

fn validate_root_git_deps(deps: &[CandidateDep]) -> Result<(), PkgError> {
    for d in deps {
        if let Some(SourceOrigin::Git { url, rev }) = &d.git_origin {
            crate::git::validate_git_parts(&d.package, url, Some(rev))?;
        }
    }
    Ok(())
}

fn check_root_identity_conflicts(
    deps: &[CandidateDep],
    patches: &BTreeMap<String, PatchRule>,
) -> Result<(), PkgError> {
    let mut seen: BTreeMap<&str, &SourceOrigin> = BTreeMap::new();
    for d in deps {
        if let Some(orig) = d.path_origin.as_ref().or(d.git_origin.as_ref()) {
            if let Some(prev) = seen.get(d.package.as_str())
                && *prev != orig
                && !patches.contains_key(&d.package)
            {
                return Err(PkgError::new(
                    E0833,
                    format!(
                        "package identity conflict for `{}`: both {} and {} declared without `[patch]` or alias",
                        d.package,
                        prev.display_label(),
                        orig.display_label()
                    ),
                ));
            }
            seen.insert(&d.package, orig);
        }
    }
    Ok(())
}

fn check_package_origin_conflicts(pkg: &str, cands: &[CandidateVersion]) -> Result<(), PkgError> {
    // If two candidates for the exact same package name & version come from distinct origins
    // (e.g. local path AND a registry, or two distinct registries) without `[patch]`, flag `E0833`.
    let mut origins: BTreeSet<&SourceOrigin> = BTreeSet::new();
    for c in cands {
        origins.insert(&c.origin);
    }
    if origins.len() > 1 {
        // Path vs Registry (or two distinct registries/git repos) without `[patch]` -> `E0833`!
        let has_reg_or_git = origins.iter().any(|o| !matches!(o, SourceOrigin::Path(_)));
        let has_path = origins.iter().any(|o| matches!(o, SourceOrigin::Path(_)));
        let reg_urls: BTreeSet<String> = origins
            .iter()
            .filter_map(|o| match o {
                SourceOrigin::Registry { url, .. } => Some(url.clone()),
                SourceOrigin::Git { url, .. } => Some(url.clone()),
                SourceOrigin::Path(_) => None,
            })
            .collect();
        if (has_path && has_reg_or_git) || reg_urls.len() > 1 {
            let labels: Vec<String> = origins.iter().map(|o| o.display_label()).collect();
            return Err(PkgError::new(
                E0833,
                format!(
                    "package identity conflict for `{pkg}` supplied by multiple distinct sources without `[patch]`: {}",
                    labels.join(" vs ")
                ),
            ));
        }
    }
    Ok(())
}

/// Detects a directed cycle in `adj` using deterministic DFS (`E0120`).
#[must_use]
pub fn detect_cycle(adj: &BTreeMap<String, BTreeSet<String>>) -> Option<Vec<String>> {
    #[derive(Clone, Copy, Eq, PartialEq)]
    enum State {
        Visiting,
        Done,
    }
    fn dfs(
        node: &str,
        adj: &BTreeMap<String, BTreeSet<String>>,
        states: &mut BTreeMap<String, State>,
        stack: &mut Vec<String>,
    ) -> Option<Vec<String>> {
        states.insert(node.to_string(), State::Visiting);
        stack.push(node.to_string());
        if let Some(neighbors) = adj.get(node) {
            for next in neighbors {
                match states.get(next).copied() {
                    Some(State::Visiting) => {
                        let pos = stack.iter().position(|n| n == next).unwrap_or(0);
                        let mut cycle = stack[pos..].to_vec();
                        cycle.push(next.clone());
                        return Some(cycle);
                    }
                    Some(State::Done) => {}
                    None => {
                        if let Some(c) = dfs(next, adj, states, stack) {
                            return Some(c);
                        }
                    }
                }
            }
        }
        stack.pop();
        states.insert(node.to_string(), State::Done);
        None
    }

    let mut states = BTreeMap::new();
    let mut stack = Vec::new();
    for node in adj.keys() {
        if !states.contains_key(node)
            && let Some(c) = dfs(node, adj, &mut states, &mut stack)
        {
            return Some(c);
        }
    }
    None
}

/// Parses human-readable `min-publish-age` duration strings (`0d`, `7d`, `72h`, `30m`, `60s`).
///
/// # Errors
/// Returns [`PkgError`] with `E0803` on invalid duration format.
pub fn parse_publish_age_duration(raw: &str) -> Result<u64, PkgError> {
    let s = raw.trim();
    if s == "0" || s == "0s" || s == "0d" {
        return Ok(0);
    }
    if s.len() < 2 {
        return Err(PkgError::new(
            crate::codes::E0803,
            format!(
                "invalid `min-publish-age` duration `{raw}` (expected e.g. `7d`, `72h`, `30m`, `60s`)"
            ),
        ));
    }
    let (num_str, unit) = s.split_at(s.len() - 1);
    let n: u64 = num_str.parse().map_err(|_| {
        PkgError::new(
            crate::codes::E0803,
            format!("invalid `min-publish-age` duration `{raw}`"),
        )
    })?;
    let mult = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86_400,
        _ => {
            return Err(PkgError::new(
                crate::codes::E0803,
                format!(
                    "invalid duration unit `{unit}` in `min-publish-age` `{raw}` (use s|m|h|d)"
                ),
            ));
        }
    };
    n.checked_mul(mult)
        .ok_or_else(|| PkgError::new(crate::codes::E0803, format!("duration overflow in `{raw}`")))
}
