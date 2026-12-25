//! Additive union package feature resolver (`PACKAGE_MANAGER.md §8`, §10).
//!
//! Normative rules:
//! - Additive union: enabling feature `foo` only adds features/deps, never removes.
//! - Default features: enabled unless `default_features = false` on the dependency.
//! - `dep:name`: activates optional dependency `name`.
//! - `dep/feat`: activates dependency `dep` (if optional) and enables `feat` on `dep`.
//! - `dep?/feat`: **weak dependency feature** — enables `feat` on `dep` ONLY if optional
//!   dependency `dep` is otherwise enabled (never accidentally activates `dep`).
//! - Implicit optional-dependency feature: `dep = { optional = true }` implicitly defines
//!   feature `dep` unless explicitly declared in `[features]`.
//! - Feature cycles (`a = ["b"]`, `b = ["a"]`) and unknown features are rejected (`E0815`).

use std::collections::{BTreeMap, BTreeSet};

use nexa_build::Manifest;

use crate::codes::{E0815, PkgError};

/// Result of resolving active features and optional dependencies for one package.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ResolvedFeatures {
    /// Enabled feature names on this package (sorted).
    pub enabled_features: BTreeSet<String>,
    /// Optional dependency names activated by enabled features or direct requirements.
    pub activated_optional_deps: BTreeSet<String>,
    /// Features to enable on each active dependency (dep name -> enabled feature names).
    pub dep_features: BTreeMap<String, BTreeSet<String>>,
}

/// Resolves active features, optional dependency activation, and dependency feature
/// propagation for `manifest` given explicitly requested root/dependency features.
///
/// # Errors
/// Returns [`PkgError`] with code `E0815` on unknown features, unknown dependency feature
/// targets, or feature cycles.
pub fn resolve_package_features(
    manifest: &Manifest,
    requested_features: &[String],
    enable_default: bool,
    all_features: bool,
) -> Result<ResolvedFeatures, PkgError> {
    // 1. Validate declared feature graph for cycles (`E0815`).
    validate_feature_cycles(manifest)?;

    // 2. Build effective feature table including implicit features for optional dependencies
    //    (`PACKAGE_MANAGER.md §10.3`: optional dep `foo` implicitly defines feature `foo`
    //    unless explicitly declared in `[features]`).
    let mut effective_features: BTreeMap<String, Vec<String>> = manifest.features.clone();
    let optional_deps: BTreeSet<String> = manifest
        .dependencies
        .iter()
        .filter(|(_, d)| d.optional)
        .map(|(name, _)| name.clone())
        .collect();
    for opt_dep in &optional_deps {
        effective_features
            .entry(opt_dep.clone())
            .or_insert_with(|| vec![format!("dep:{opt_dep}")]);
    }

    // 3. Seed initially requested features.
    let mut enabled: BTreeSet<String> = BTreeSet::new();
    if all_features {
        for f in effective_features.keys() {
            enabled.insert(f.clone());
        }
    } else {
        if enable_default && effective_features.contains_key("default") {
            enabled.insert("default".to_string());
        }
        for req in requested_features {
            if !effective_features.contains_key(req) {
                return Err(PkgError::new(
                    E0815,
                    format!(
                        "unknown feature `{req}` requested for package `{}`",
                        manifest.name
                    ),
                )
                .with_path(&manifest.manifest_path));
            }
            enabled.insert(req.clone());
        }
    }

    // 4. Fixed-point additive union expansion of feature implications & dep activations.
    let mut activated_optional_deps: BTreeSet<String> = BTreeSet::new();
    let mut dep_features: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    // Required (non-optional) dependencies are always active.
    for (dep_name, dep) in &manifest.dependencies {
        if !dep.optional {
            for f in &dep.features {
                dep_features
                    .entry(dep_name.clone())
                    .or_default()
                    .insert(f.clone());
            }
        }
    }

    loop {
        let mut changed = false;
        let active_snapshot: Vec<String> = enabled.iter().cloned().collect();
        for feat in active_snapshot {
            let Some(items) = effective_features.get(&feat) else {
                continue;
            };
            for item in items {
                if let Some(dep_name) = item.strip_prefix("dep:") {
                    if !manifest.dependencies.contains_key(dep_name) {
                        return Err(PkgError::new(
                            E0815,
                            format!(
                                "feature `{feat}` references unknown dependency `{dep_name}` in package `{}`",
                                manifest.name
                            ),
                        )
                        .with_path(&manifest.manifest_path));
                    }
                    if optional_deps.contains(dep_name)
                        && activated_optional_deps.insert(dep_name.to_string())
                    {
                        changed = true;
                    }
                } else if let Some((dep_part, sub_feat)) = item.split_once('/') {
                    if let Some(dep_name) = dep_part.strip_suffix('?') {
                        // Weak dependency feature `dep?/feat`: validate dep exists, but only
                        // propagate `feat` if `dep` is ALREADY active (required or activated optional).
                        if !manifest.dependencies.contains_key(dep_name) {
                            return Err(PkgError::new(
                                E0815,
                                format!(
                                    "weak feature `{item}` references unknown dependency `{dep_name}` in package `{}`",
                                    manifest.name
                                ),
                            )
                            .with_path(&manifest.manifest_path));
                        }
                        let dep_active = !optional_deps.contains(dep_name)
                            || activated_optional_deps.contains(dep_name);
                        if dep_active
                            && dep_features
                                .entry(dep_name.to_string())
                                .or_default()
                                .insert(sub_feat.to_string())
                        {
                            changed = true;
                        }
                    } else {
                        // Strong dependency feature `dep/feat`: activates `dep` (if optional) AND enables `feat`.
                        let dep_name = dep_part;
                        if !manifest.dependencies.contains_key(dep_name) {
                            return Err(PkgError::new(
                                E0815,
                                format!(
                                    "feature `{feat}` references unknown dependency `{dep_name}` in `{item}` of package `{}`",
                                    manifest.name
                                ),
                            )
                            .with_path(&manifest.manifest_path));
                        }
                        if optional_deps.contains(dep_name)
                            && activated_optional_deps.insert(dep_name.to_string())
                        {
                            changed = true;
                        }
                        if dep_features
                            .entry(dep_name.to_string())
                            .or_default()
                            .insert(sub_feat.to_string())
                        {
                            changed = true;
                        }
                    }
                } else if let Some((canon_feat, _)) =
                    effective_features.get_key_value(item.as_str())
                {
                    let canon = canon_feat.clone();
                    if enabled.insert(canon) {
                        changed = true;
                    }
                } else {
                    return Err(PkgError::new(
                        E0815,
                        format!(
                            "feature `{feat}` references unknown feature `{item}` in package `{}`",
                            manifest.name
                        ),
                    )
                    .with_path(&manifest.manifest_path));
                }
            }
        }
        if !changed {
            break;
        }
    }

    // 5. Propagate weak features for any optional dep activated during expansion.
    for feat in &enabled {
        if let Some(items) = effective_features.get(feat) {
            for item in items {
                if let Some((dep_part, sub_feat)) = item.split_once('/')
                    && let Some(dep_name) = dep_part.strip_suffix('?')
                    && activated_optional_deps.contains(dep_name)
                {
                    dep_features
                        .entry(dep_name.to_string())
                        .or_default()
                        .insert(sub_feat.to_string());
                }
            }
        }
    }

    Ok(ResolvedFeatures {
        enabled_features: enabled,
        activated_optional_deps,
        dep_features,
    })
}

/// Convenience alias for [`resolve_package_features`].
///
/// # Errors
/// Returns [`PkgError`] with code `E0815` on unknown features or feature cycles.
pub fn resolve_features(
    manifest: &Manifest,
    requested_features: &[String],
    enable_default: bool,
    all_features: bool,
) -> Result<ResolvedFeatures, PkgError> {
    resolve_package_features(manifest, requested_features, enable_default, all_features)
}

/// Validates that `manifest.features` contains no cyclic feature references (`E0815`).
///
/// # Errors
/// Returns [`PkgError`] with code `E0815` showing the exact cycle chain.
pub fn validate_feature_cycles(manifest: &Manifest) -> Result<(), PkgError> {
    let mut state: BTreeMap<&str, u8> = BTreeMap::new();
    let mut stack: Vec<&str> = Vec::new();

    fn dfs<'a>(
        node: &'a str,
        features: &'a BTreeMap<String, Vec<String>>,
        state: &mut BTreeMap<&'a str, u8>,
        stack: &mut Vec<&'a str>,
    ) -> Option<Vec<String>> {
        state.insert(node, 1);
        stack.push(node);
        if let Some(items) = features.get(node) {
            for item in items {
                if item.starts_with("dep:") || item.contains('/') {
                    continue;
                }
                if let Some((k, _)) = features.get_key_value(item.as_str()) {
                    let key = k.as_str();
                    match state.get(key).copied().unwrap_or(0) {
                        1 => {
                            if let Some(pos) = stack.iter().position(|s| *s == key) {
                                let mut cycle: Vec<String> =
                                    stack[pos..].iter().map(|s| (*s).to_string()).collect();
                                cycle.push(key.to_string());
                                return Some(cycle);
                            }
                        }
                        0 => {
                            if let Some(c) = dfs(key, features, state, stack) {
                                return Some(c);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        stack.pop();
        state.insert(node, 2);
        None
    }

    for key in manifest.features.keys() {
        if state.get(key.as_str()).copied().unwrap_or(0) == 0
            && let Some(cycle) = dfs(key.as_str(), &manifest.features, &mut state, &mut stack)
        {
            return Err(PkgError::new(
                E0815,
                format!(
                    "cyclic feature declaration in `{}`: {}",
                    manifest.name,
                    cycle.join(" -> ")
                ),
            )
            .with_path(&manifest.manifest_path));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn additive_features_and_weak_dep_features() {
        let src = r#"
[package]
name = "app"
version = "0.1.0"
edition = "2027"

[dependencies]
tls = { version = "^1.0.0", optional = true }
metrics = { version = "^0.3.0", optional = true }

[features]
default = ["weak_metrics"]
weak_metrics = ["metrics?/prom"]
with_tls = ["tls"]
"#;
        let m = nexa_build::parse_manifest(Path::new("nexa.toml"), src).unwrap();
        let r1 = resolve_package_features(&m, &[], true, false).unwrap();
        // Weak `metrics?/prom` does NOT activate optional `metrics`!
        assert!(r1.activated_optional_deps.is_empty());
        assert!(!r1.dep_features.contains_key("metrics"));

        // When `metrics` IS activated, weak `metrics?/prom` DOES activate `prom` on `metrics`!
        let r2 = resolve_package_features(&m, &["metrics".into()], true, false).unwrap();
        assert!(r2.activated_optional_deps.contains("metrics"));
        assert!(r2.dep_features["metrics"].contains("prom"));
    }
}
