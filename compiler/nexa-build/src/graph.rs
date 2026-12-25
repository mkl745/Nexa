//! Package graph resolution: path dependencies, feature selection, dependency
//! cycle detection, and content hashing.
//!
//! Phase 6 resolves **path dependencies only**; registry and git sources are
//! rejected with `E0825` and deferred to Phase 11 (`ADR-0015`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use nexa_codegen::sha256::Sha256;

use crate::codes;
use crate::lockfile::{LOCKFILE_VERSION, LockedPackage, Lockfile, format_digest};
use crate::manifest::{BuildError, Manifest, find_manifest, parse_manifest};

/// Maximum dependency graph depth (guards against pathological manifests).
const MAX_DEPTH: usize = 64;

/// A resolved package node in the build graph.
#[derive(Clone, Debug)]
pub struct PackageNode {
    /// Canonicalized directory containing `nexa.toml`.
    pub root: PathBuf,
    /// Parsed manifest.
    pub manifest: Manifest,
    /// Resolved feature set enabled for this package (sorted, includes
    /// implicit feature implications; `"default"` is present when enabled).
    pub enabled_features: BTreeSet<String>,
    /// Dependency edges as `(dependency key, index into graph packages)`.
    pub deps: Vec<(String, usize)>,
    /// Canonical lock source string (`path+...`) relative to the root package
    /// directory.
    pub lock_source: String,
    /// Content digest (`sha256:...`) over sorted source/manifest inputs.
    pub digest: String,
}

/// The fully resolved package graph rooted at one package.
#[derive(Clone, Debug)]
pub struct PackageGraph {
    /// Packages in deterministic order: root first, then dependencies in
    /// sorted traversal order.
    pub packages: Vec<PackageNode>,
    /// Root package index (always 0).
    pub root: usize,
    /// Directory containing the root manifest (lockfile location).
    pub workspace_root: PathBuf,
}

impl PackageGraph {
    /// Root package node.
    #[must_use]
    pub fn root_package(&self) -> &PackageNode {
        &self.packages[self.root]
    }

    /// Looks up a package by its normalized module name.
    #[must_use]
    pub fn find_by_module_name(&self, module_name: &str) -> Option<&PackageNode> {
        self.packages
            .iter()
            .find(|p| p.manifest.module_name() == module_name)
    }

    /// Builds the lockfile model representing this graph.
    #[must_use]
    pub fn to_lockfile(&self) -> Lockfile {
        let mut packages = Vec::with_capacity(self.packages.len());
        for node in &self.packages {
            let mut dependencies: Vec<String> =
                node.deps.iter().map(|(name, _)| name.clone()).collect();
            dependencies.sort();
            dependencies.dedup();
            packages.push(LockedPackage {
                name: node.manifest.name.clone(),
                version: node.manifest.version.clone(),
                source: node.lock_source.clone(),
                digest: node.digest.clone(),
                dependencies,
                registry_url: None,
                checksum: None,
                features: Vec::new(),
                provenance_sigstore_sha256: None,
            });
        }
        Lockfile {
            version: LOCKFILE_VERSION,
            nexa_version: None,
            packages,
        }
    }
}

/// Options controlling graph resolution.
#[derive(Clone, Debug, Default)]
pub struct ResolveOptions {
    /// Features enabled on the root package (`--features`).
    pub features: Vec<String>,
    /// Enable every declared feature of the root package (`--all-features`).
    pub all_features: bool,
}

/// Resolves the package graph starting at `manifest_path`.
///
/// # Errors
/// Returns a [`BuildError`] on manifest errors, missing dependency packages,
/// unsupported dependency kinds, unknown features, or dependency cycles
/// (`E0120`).
pub fn resolve_graph(
    manifest_path: &Path,
    options: &ResolveOptions,
) -> Result<PackageGraph, BuildError> {
    let root_manifest = load_manifest(manifest_path)?;
    let root_dir = canonical_dir(root_manifest.dir())?;

    // Feature validation on the root package.
    let root_features = effective_root_features(&root_manifest, options)?;

    let mut packages: Vec<PackageNode> = Vec::new();
    let mut index_by_dir: BTreeMap<PathBuf, usize> = BTreeMap::new();
    let mut index_by_name: BTreeMap<String, usize> = BTreeMap::new();
    // Pending nodes: (parent index + edge key, manifest, canonical dir, depth).
    #[allow(clippy::type_complexity)]
    let mut pending: Vec<(Option<(usize, String)>, Manifest, PathBuf, usize)> = Vec::new();
    pending.push((None, root_manifest, root_dir.clone(), 0));

    while let Some((edge, manifest, dir, depth)) = pending.pop() {
        if depth > MAX_DEPTH {
            return Err(BuildError::plain(
                codes::E0120,
                format!(
                    "dependency graph depth exceeds {MAX_DEPTH} (possible cycle) at `{}`",
                    manifest.name
                ),
                Some(&manifest.manifest_path),
            ));
        }
        if packages.len() >= 256 {
            return Err(BuildError::plain(
                codes::E0828,
                "dependency graph exceeds 256 packages",
                Some(&manifest.manifest_path),
            ));
        }
        if let Some(&existing) = index_by_dir.get(&dir) {
            // Diamond dependency: reuse the node and attach the edge from the
            // requesting parent (features were fixed by the first traversal).
            if let Some((parent, key)) = edge
                && !packages[parent].deps.iter().any(|(k, _)| *k == key)
            {
                packages[parent].deps.push((key, existing));
            }
            continue;
        }
        if !packages.is_empty() {
            let module_name = manifest.module_name();
            if let Some(&existing) = index_by_name.get(&module_name) {
                let existing_source = packages[existing].root.display().to_string();
                return Err(BuildError::plain(
                    codes::E0828,
                    format!(
                        "two packages named `{}` resolve to different locations (`{}` and `{}`)",
                        manifest.name,
                        existing_source,
                        dir.display()
                    ),
                    Some(&manifest.manifest_path),
                ));
            }
            if module_name == packages[0].manifest.module_name() {
                return Err(BuildError::plain(
                    codes::E0828,
                    format!(
                        "dependency `{}` has the same module name as the root package",
                        manifest.name
                    ),
                    Some(&manifest.manifest_path),
                ));
            }
        }

        let idx = packages.len();
        let rel_source = if idx == 0 {
            LockedPackage::path_source(Path::new("."))
        } else {
            let rel = path_relative(&root_dir, &dir);
            LockedPackage::path_source(&rel)
        };
        let feature_source: Vec<String> = match &edge {
            Some((parent, key)) => {
                let parent_manifest = &packages[*parent].manifest;
                parent_manifest
                    .dependencies
                    .get(key)
                    .map(|d| d.features.clone())
                    .unwrap_or_default()
            }
            None => root_features.clone(),
        };
        let enabled_features = match &edge {
            Some((_, _)) => compute_dependency_features(&manifest, &feature_source),
            None => expand_features(&manifest, &feature_source),
        };

        packages.push(PackageNode {
            root: dir.clone(),
            manifest: manifest.clone(),
            enabled_features: enabled_features.clone(),
            deps: Vec::new(),
            lock_source: rel_source,
            digest: String::new(),
        });
        index_by_dir.insert(dir.clone(), idx);
        index_by_name.insert(manifest.module_name(), idx);
        if let Some((parent, key)) = edge {
            packages[parent].deps.push((key, idx));
        }

        // Queue path dependencies in reverse key order so the stack pops them
        // in sorted order (deterministic node indices).
        let mut children: Vec<(&String, &crate::manifest::Dependency)> =
            manifest.dependencies.iter().collect();
        children.reverse();
        for (dep_name, dep) in children {
            if dep.registry.is_some() || dep.git.is_some() {
                return Err(BuildError::plain(
                    codes::E0825,
                    format!(
                        "dependency `{dep_name}` uses a registry or git source; Phase 6 supports path dependencies only"
                    ),
                    Some(&manifest.manifest_path),
                ));
            }
            if dep.optional && !feature_activates_dep(&manifest, &enabled_features, dep_name) {
                continue;
            }
            let Some(rel_path) = &dep.path else {
                return Err(BuildError::plain(
                    codes::E0809,
                    format!("dependency `{dep_name}` must declare a `path`"),
                    Some(&manifest.manifest_path),
                ));
            };
            let dep_dir = normalize_path(&dir.join(rel_path));
            let manifest_file = dep_dir.join("nexa.toml");
            if !manifest_file.is_file() {
                return Err(BuildError::plain(
                    codes::E0813,
                    format!(
                        "dependency `{dep_name}` not found at `{}` (no nexa.toml)",
                        normalize_path(rel_path).display()
                    ),
                    Some(&manifest.manifest_path),
                ));
            }
            let dep_manifest = load_manifest(&manifest_file)?;
            validate_requested_features(
                &dep_manifest,
                &dep.features,
                dep_name,
                &manifest.manifest_path,
            )?;
            if dep_manifest.workspace_members.is_empty() && dep_manifest.name.is_empty() {
                return Err(BuildError::plain(
                    codes::E0813,
                    format!("dependency `{dep_name}` has an empty package name"),
                    Some(&dep_manifest.manifest_path),
                ));
            }
            let dep_canonical = canonical_dir(&dep_dir)?;
            pending.push((
                Some((idx, dep_name.clone())),
                dep_manifest,
                dep_canonical,
                depth + 1,
            ));
        }
    }

    // Detect cycles by DFS over the resolved edge list.
    let mut cycles: Vec<Vec<usize>> = Vec::new();
    let mut color = vec![0u8; packages.len()];
    let mut stack: Vec<usize> = Vec::new();
    for start in 0..packages.len() {
        if color[start] == 0 {
            dfs_cycle(start, &packages, &mut color, &mut stack, &mut cycles);
        }
    }
    if let Some(cycle) = cycles.first() {
        let names: Vec<String> = cycle
            .iter()
            .map(|i| packages[*i].manifest.name.clone())
            .chain(cycle.first().map(|i| packages[*i].manifest.name.clone()))
            .collect();
        return Err(BuildError::plain(
            codes::E0120,
            format!("package dependency cycle: {}", names.join(" -> ")),
            Some(&packages[cycle[0]].manifest.manifest_path),
        ));
    }

    for node in &mut packages {
        node.deps.sort_by(|a, b| a.0.cmp(&b.0));
    }

    let mut graph = PackageGraph {
        packages,
        root: 0,
        workspace_root: root_dir,
    };
    for node in &mut graph.packages {
        node.digest = package_digest(&node.root, &node.manifest)?;
    }
    Ok(graph)
}

fn dfs_cycle(
    node: usize,
    packages: &[PackageNode],
    color: &mut [u8],
    stack: &mut Vec<usize>,
    cycles: &mut Vec<Vec<usize>>,
) {
    color[node] = 1;
    stack.push(node);
    for (_, dep) in &packages[node].deps {
        if color[*dep] == 1 {
            if let Some(pos) = stack.iter().position(|n| n == dep) {
                cycles.push(stack[pos..].to_vec());
            }
        } else if color[*dep] == 0 {
            dfs_cycle(*dep, packages, color, stack, cycles);
        }
    }
    stack.pop();
    color[node] = 2;
}

/// Validates and expands root feature selections.
fn effective_root_features(
    manifest: &Manifest,
    options: &ResolveOptions,
) -> Result<Vec<String>, BuildError> {
    let mut requested: Vec<String> = Vec::new();
    if options.all_features {
        requested.extend(manifest.features.keys().cloned());
    } else {
        requested.push("default".to_string());
        for feature in &options.features {
            if !manifest.features.contains_key(feature) {
                return Err(BuildError::plain(
                    codes::E0815,
                    format!(
                        "unknown feature `{feature}` for package `{}`",
                        manifest.name
                    ),
                    Some(&manifest.manifest_path),
                ));
            }
            requested.push(feature.clone());
        }
    }
    // Validate implicit feature names (`dep:foo` targets and `dep/feat`).
    for feature in requested.iter() {
        if let Some(rest) = feature.strip_prefix("dep:")
            && !manifest.dependencies.contains_key(rest)
        {
            return Err(BuildError::plain(
                codes::E0815,
                format!("feature item `{feature}` names unknown dependency `{rest}`"),
                Some(&manifest.manifest_path),
            ));
        }
    }
    Ok(requested)
}

/// Computes dependency features: `default` plus features declared by the
/// dependent manifest, expanded through implications.
fn compute_dependency_features(manifest: &Manifest, requested: &[String]) -> BTreeSet<String> {
    let mut requests = requested.to_vec();
    requests.push("default".to_string());
    expand_features(manifest, &requests)
}

/// Expands feature implications transitively.
fn expand_features(manifest: &Manifest, requested: &[String]) -> BTreeSet<String> {
    let mut enabled: BTreeSet<String> = BTreeSet::new();
    for feature in requested {
        if manifest.features.contains_key(feature) || feature == "default" {
            enabled.insert(feature.clone());
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        let snapshot: Vec<String> = enabled.iter().cloned().collect();
        for feature in snapshot {
            let Some(implications) = manifest.features.get(&feature) else {
                continue;
            };
            for item in implications {
                if item.starts_with("dep:") || item.contains('/') {
                    continue;
                }
                if manifest.features.contains_key(item) && enabled.insert(item.clone()) {
                    changed = true;
                }
            }
        }
    }
    enabled
}

/// Whether an optional dependency is activated by an enabled feature.
fn feature_activates_dep(manifest: &Manifest, enabled: &BTreeSet<String>, dep_name: &str) -> bool {
    let explicit = format!("dep:{dep_name}");
    for feature in enabled {
        if let Some(items) = manifest.features.get(feature)
            && items.iter().any(|i| i == &explicit || i == dep_name)
        {
            return true;
        }
    }
    false
}

/// Validates features requested by a dependent against a dependency manifest.
fn validate_requested_features(
    dep_manifest: &Manifest,
    requested: &[String],
    dep_name: &str,
    manifest_path: &Path,
) -> Result<(), BuildError> {
    for feature in requested {
        if !dep_manifest.features.contains_key(feature) {
            return Err(BuildError::plain(
                codes::E0815,
                format!(
                    "feature `{feature}` requested for dependency `{dep_name}` is not declared by `{}`",
                    dep_manifest.name
                ),
                Some(manifest_path),
            ));
        }
    }
    Ok(())
}

/// Loads and parses a manifest, mapping I/O failures to `E0802`.
fn load_manifest(path: &Path) -> Result<Manifest, BuildError> {
    if !path.is_file() {
        return Err(BuildError::plain(
            codes::E0802,
            format!("manifest not found at `{}`", path.display()),
            Some(path),
        ));
    }
    let text = std::fs::read_to_string(path).map_err(|e| {
        BuildError::plain(
            codes::E0802,
            format!("cannot read manifest `{}`: {e}", path.display()),
            Some(path),
        )
    })?;
    parse_manifest(path, &text)
}

fn canonical_dir(dir: &Path) -> Result<PathBuf, BuildError> {
    dir.canonicalize().map_err(|e| {
        BuildError::plain(
            codes::E0802,
            format!("cannot resolve project directory `{}`: {e}", dir.display()),
            Some(dir),
        )
    })
}

/// Normalizes `path` lexically (removes `.` and collapses `..` without
/// touching the filesystem, preserving symlink semantics).
fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    let mut depth = 0usize;
    let mut parts: Vec<std::ffi::OsString> = Vec::new();
    for comp in path.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if !parts.is_empty() {
                    parts.pop();
                    depth = depth.saturating_sub(1);
                } else {
                    parts.push("..".into());
                }
            }
            other => {
                parts.push(other.as_os_str().to_os_string());
                depth += 1;
            }
        }
    }
    for part in parts {
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

/// Relative path from directory `from` to directory `to`.
fn path_relative(from: &Path, to: &Path) -> PathBuf {
    let from_parts: Vec<_> = from.components().collect();
    let to_parts: Vec<_> = to.components().collect();
    let mut common = 0;
    while common < from_parts.len()
        && common < to_parts.len()
        && from_parts[common] == to_parts[common]
    {
        common += 1;
    }
    let mut rel = PathBuf::new();
    for _ in common..from_parts.len() {
        rel.push("..");
    }
    for part in &to_parts[common..] {
        rel.push(part.as_os_str());
    }
    if rel.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        rel
    }
}

/// Collects the package's hashable inputs: `nexa.toml`, `.nx` sources,
/// `.nidl` interfaces, and C sources/headers (sorted by relative path).
fn collect_package_inputs(root: &Path) -> Result<Vec<PathBuf>, BuildError> {
    const SKIP_DIRS: [&str; 4] = ["target", ".git", ".nexa", "node_modules"];
    let mut files = Vec::new();
    fn walk(
        dir: &Path,
        skip: &[&str],
        out: &mut Vec<PathBuf>,
        depth: usize,
    ) -> Result<(), BuildError> {
        if depth > 40 {
            return Ok(());
        }
        let entries = std::fs::read_dir(dir).map_err(|e| {
            BuildError::plain(
                codes::E0812,
                format!("cannot read directory `{}`: {e}", dir.display()),
                Some(dir),
            )
        })?;
        let mut paths: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if path.is_dir() {
                if skip.contains(&name) || name.starts_with('.') {
                    continue;
                }
                walk(&path, skip, out, depth + 1)?;
            } else if path.is_file() {
                out.push(path);
            }
        }
        Ok(())
    }
    walk(root, &SKIP_DIRS, &mut files, 0)?;
    files.sort();
    Ok(files)
}

/// Computes the content digest for a package: SHA-256 over each sorted input's
/// relative path, length, and bytes.
pub fn package_digest(root: &Path, _manifest: &Manifest) -> Result<String, BuildError> {
    let files = collect_package_inputs(root)?;
    let mut hasher = Sha256::new();
    hasher.update(b"nexa-package-digest-v1\0");
    for file in files {
        let rel = path_relative(root, &file);
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if rel_str == "nexa.lock" {
            continue;
        }
        let ext = file
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let include = name == "nexa.toml" || matches!(ext, "nx" | "nidl" | "c" | "h");
        if !include {
            continue;
        }
        let bytes = std::fs::read(&file).map_err(|e| {
            BuildError::plain(
                codes::E0812,
                format!("cannot read `{}`: {e}", file.display()),
                Some(&file),
            )
        })?;
        hasher.update(rel_str.as_bytes());
        hasher.update(b"\0");
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
        hasher.update(b"\0");
    }
    Ok(format_digest(&hasher.finalize()))
}

/// Resolves a project directory or manifest path to its manifest path.
///
/// # Errors
/// Returns `E0802` when no `nexa.toml` can be located.
pub fn resolve_manifest_path(input: &Path) -> Result<PathBuf, BuildError> {
    if input.file_name().and_then(|n| n.to_str()) == Some("nexa.toml") && input.is_file() {
        return Ok(input.to_path_buf());
    }
    if input.is_file()
        && let Some(found) = find_manifest(input)
    {
        return Ok(found);
    }
    let candidate = input.join("nexa.toml");
    if candidate.is_file() {
        return Ok(candidate);
    }
    if let Some(found) = find_manifest(input) {
        return Ok(found);
    }
    Err(BuildError::plain(
        codes::E0802,
        format!(
            "no `nexa.toml` found at or above `{}` (run `nexa new` to create a project)",
            input.display()
        ),
        Some(input),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempTree;

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn resolves_path_dependencies_and_digests() {
        let tree = TempTree::new("graph_deps");
        let root = tree.path();
        write(
            &root.join("app/nexa.toml"),
            r#"
[package]
name = "app"
version = "0.1.0"
edition = "2027"

[dependencies]
math_utils = { path = "../math_utils", features = ["extra"] }

[features]
default = []
"#,
        );
        write(&root.join("app/src/main.nx"), "fn main() -> () { () }\n");
        write(
            &root.join("math_utils/nexa.toml"),
            r#"
[package]
name = "math_utils"
version = "0.2.0"
edition = "2027"

[features]
default = []
extra = []
"#,
        );
        write(
            &root.join("math_utils/src/lib.nx"),
            "pub fn add(a: I32, b: I32) -> I32 = a + b\n",
        );
        let manifest = resolve_manifest_path(&root.join("app")).unwrap();
        let graph = resolve_graph(&manifest, &ResolveOptions::default()).unwrap();
        assert_eq!(graph.packages.len(), 2);
        assert_eq!(graph.packages[0].manifest.name, "app");
        assert_eq!(graph.packages[1].manifest.name, "math_utils");
        assert_eq!(graph.packages[0].lock_source, "path+.");
        assert_eq!(graph.packages[1].lock_source, "path+../math_utils");
        assert!(graph.packages[1].enabled_features.contains("extra"));
        assert_eq!(graph.packages[0].deps[0].1, 1);
        assert!(graph.packages[0].digest.starts_with("sha256:"));
        let lock = graph.to_lockfile();
        assert_eq!(lock.packages.len(), 2);
        assert_eq!(lock.packages[0].dependencies, vec!["math_utils"]);
        // Digest changes when a source file changes.
        let before = graph.packages[1].digest.clone();
        write(
            &root.join("math_utils/src/lib.nx"),
            "pub fn add(a: I32, b: I32) -> I32 = a + b + 1\n",
        );
        let graph2 = resolve_graph(&manifest, &ResolveOptions::default()).unwrap();
        assert_ne!(before, graph2.packages[1].digest);
    }

    #[test]
    fn detects_dependency_cycles() {
        let tree = TempTree::new("graph_cycle");
        let root = tree.path();
        write(
            &root.join("a/nexa.toml"),
            r#"
[package]
name = "a"
version = "0.1.0"
edition = "2027"

[dependencies]
b = { path = "../b" }
"#,
        );
        write(&root.join("a/src/main.nx"), "fn main() -> () { () }\n");
        write(
            &root.join("b/nexa.toml"),
            r#"
[package]
name = "b"
version = "0.1.0"
edition = "2027"

[dependencies]
a = { path = "../a" }
"#,
        );
        write(&root.join("b/src/lib.nx"), "pub fn f() -> () { () }\n");
        let manifest = resolve_manifest_path(&root.join("a")).unwrap();
        let err = resolve_graph(&manifest, &ResolveOptions::default()).unwrap_err();
        assert_eq!(err.code, codes::E0120, "{}", err.message);
        assert!(err.message.contains("a -> b -> a"), "{}", err.message);
    }

    #[test]
    fn rejects_registry_sources_and_missing_deps() {
        let tree = TempTree::new("graph_bad");
        let root = tree.path();
        write(
            &root.join("app/nexa.toml"),
            r#"
[package]
name = "app"
version = "0.1.0"
edition = "2027"

[dependencies]
net = { registry = "https://example.invalid/index" }
"#,
        );
        write(&root.join("app/src/main.nx"), "fn main() -> () { () }\n");
        let manifest = resolve_manifest_path(&root.join("app")).unwrap();
        let err = resolve_graph(&manifest, &ResolveOptions::default()).unwrap_err();
        assert_eq!(err.code, codes::E0825);

        write(
            &root.join("app2/nexa.toml"),
            r#"
[package]
name = "app2"
version = "0.1.0"
edition = "2027"

[dependencies]
missing = { path = "../nope" }
"#,
        );
        write(&root.join("app2/src/main.nx"), "fn main() -> () { () }\n");
        let manifest = resolve_manifest_path(&root.join("app2")).unwrap();
        let err = resolve_graph(&manifest, &ResolveOptions::default()).unwrap_err();
        assert_eq!(err.code, codes::E0813);
    }

    #[test]
    fn unknown_features_are_reported() {
        let tree = TempTree::new("graph_features");
        let root = tree.path();
        write(
            &root.join("app/nexa.toml"),
            r#"
[package]
name = "app"
version = "0.1.0"
edition = "2027"

[features]
default = []
"#,
        );
        write(&root.join("app/src/main.nx"), "fn main() -> () { () }\n");
        let manifest = resolve_manifest_path(&root.join("app")).unwrap();
        let options = ResolveOptions {
            features: vec!["nope".into()],
            all_features: false,
        };
        let err = resolve_graph(&manifest, &options).unwrap_err();
        assert_eq!(err.code, codes::E0815);
    }

    #[test]
    fn diamond_dependencies_resolve_once() {
        let tree = TempTree::new("graph_diamond");
        let root = tree.path();
        write(
            &root.join("app/nexa.toml"),
            r#"
[package]
name = "app"
version = "0.1.0"
edition = "2027"

[dependencies]
left = { path = "../left" }
right = { path = "../right" }
"#,
        );
        write(&root.join("app/src/main.nx"), "fn main() -> () { () }\n");
        for name in ["left", "right"] {
            write(
                &root.join(format!("{name}/nexa.toml")),
                &format!(
                    "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\nbase = {{ path = \"../base\" }}\n"
                ),
            );
            write(
                &root.join(format!("{name}/src/lib.nx")),
                "pub fn f() -> () { () }\n",
            );
        }
        write(
            &root.join("base/nexa.toml"),
            "[package]\nname = \"base\"\nversion = \"0.1.0\"\nedition = \"2027\"\n",
        );
        write(&root.join("base/src/lib.nx"), "pub fn g() -> () { () }\n");
        let manifest = resolve_manifest_path(&root.join("app")).unwrap();
        let graph = resolve_graph(&manifest, &ResolveOptions::default()).unwrap();
        assert_eq!(graph.packages.len(), 4);
        let base_idx = graph
            .packages
            .iter()
            .position(|p| p.manifest.name == "base")
            .unwrap();
        let left_idx = graph
            .packages
            .iter()
            .position(|p| p.manifest.name == "left")
            .unwrap();
        let right_idx = graph
            .packages
            .iter()
            .position(|p| p.manifest.name == "right")
            .unwrap();
        assert!(
            graph.packages[left_idx]
                .deps
                .iter()
                .any(|(_, i)| *i == base_idx)
        );
        assert!(
            graph.packages[right_idx]
                .deps
                .iter()
                .any(|(_, i)| *i == base_idx)
        );
    }
}
