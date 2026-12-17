//! Package unit loading: turns a resolved [`PackageGraph`] plus a root target
//! into parsed [`SourceUnit`]s with module paths.
//!
//! Module path conventions:
//!
//! * the compiled target's root file (`src/main.nx` or `src/lib.nx`) is the
//!   root module `[]`;
//! * `mod x;` (or `src/x/mod.nx`) discovered beneath it yields `[x]`, `[x, y]`;
//! * a dependency package's library root is mounted at `[<dep module name>]`
//!   and its own modules at `[<dep module name>, ...]`;
//! * when a package with both `src/lib.nx` and a bin target compiles the bin,
//!   the package's own library root is mounted at `[<package module name>]`
//!   (so `use app::math::sum` works from `src/main.nx`).
//!
//! Files are parsed with their owning package's surface (`package.surface`,
//! defaulting to `mixed`). Parse diagnostics are accumulated and returned.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use nexa_ast::{Item, ItemKind, Surface};
use nexa_diag::Diagnostics;
use nexa_parser::parse;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

use crate::codes;
use crate::graph::{PackageGraph, PackageNode};
use crate::manifest::{BuildError, TargetDecl};

/// How the compiled target relates to the package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    /// Binary target (executable with an entry point).
    Bin,
    /// Library target.
    Lib,
}

impl TargetKind {
    /// Lowercase label used in messages and metadata.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bin => "bin",
            Self::Lib => "lib",
        }
    }
}

/// A resolved build target of the root package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildTarget {
    /// Target kind.
    pub kind: TargetKind,
    /// Target name.
    pub name: String,
    /// Root source file path (absolute or package-relative resolved to disk).
    pub root_file: PathBuf,
    /// Declaration from the manifest.
    pub decl: TargetDecl,
}

impl BuildTarget {
    /// Stable label like `bin:demo` or `lib:demo`.
    #[must_use]
    pub fn label(&self) -> String {
        format!("{}:{}", self.kind.as_str(), self.name)
    }
}

/// Selects which manifest target(s) a command operates on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TargetSelect {
    /// All targets (for check/build/test), ordered lib first then bins.
    #[default]
    Default,
    /// A specific binary target by name.
    Bin(String),
    /// The library target.
    Lib,
}

/// Resolves the target list for a command.
///
/// # Errors
/// Returns `E0810` when the selected target does not exist, or `E0811` when a
/// declared root file is missing on disk.
pub fn resolve_targets(
    node: &PackageNode,
    select: &TargetSelect,
) -> Result<Vec<BuildTarget>, BuildError> {
    let manifest = &node.manifest;
    let dir = &node.root;
    let mut targets = Vec::new();
    let lib_target = || {
        manifest.lib.as_ref().map(|decl| BuildTarget {
            kind: TargetKind::Lib,
            name: decl.name.clone(),
            root_file: dir.join(&decl.path),
            decl: decl.clone(),
        })
    };
    let bin_targets = || -> Vec<BuildTarget> {
        manifest
            .bins
            .iter()
            .map(|decl| BuildTarget {
                kind: TargetKind::Bin,
                name: decl.name.clone(),
                root_file: dir.join(&decl.path),
                decl: decl.clone(),
            })
            .collect()
    };
    match select {
        TargetSelect::Default => {
            if let Some(lib) = lib_target() {
                targets.push(lib);
            }
            targets.extend(bin_targets());
        }
        TargetSelect::Lib => match lib_target() {
            Some(lib) => targets.push(lib),
            None => {
                return Err(BuildError::plain(
                    codes::E0810,
                    format!(
                        "package `{}` has no library target (expected `src/lib.nx` or `[targets] lib`)",
                        manifest.name
                    ),
                    Some(&manifest.manifest_path),
                ));
            }
        },
        TargetSelect::Bin(name) => {
            let mut found = None;
            for bin in bin_targets() {
                if &bin.name == name {
                    found = Some(bin);
                    break;
                }
            }
            match found {
                Some(bin) => targets.push(bin),
                None => {
                    let available: Vec<String> =
                        manifest.bins.iter().map(|b| b.name.clone()).collect();
                    return Err(BuildError::plain(
                        codes::E0810,
                        format!(
                            "no binary target named `{name}` in package `{}` (available: {})",
                            manifest.name,
                            if available.is_empty() {
                                "none".to_string()
                            } else {
                                available.join(", ")
                            }
                        ),
                        Some(&manifest.manifest_path),
                    ));
                }
            }
        }
    }
    if targets.is_empty() {
        return Err(BuildError::plain(
            codes::E0812,
            format!(
                "package `{}` declares no buildable targets (add `src/main.nx` or `src/lib.nx`)",
                manifest.name
            ),
            Some(&manifest.manifest_path),
        ));
    }
    for target in &targets {
        if !target.root_file.is_file() {
            return Err(BuildError::plain(
                codes::E0811,
                format!(
                    "{} target `{}` source file not found: `{}`",
                    target.kind.as_str(),
                    target.name,
                    target.root_file.display()
                ),
                Some(&manifest.manifest_path),
            ));
        }
    }
    Ok(targets)
}

/// Result of loading all source units for one compiled target.
#[derive(Clone, Debug)]
pub struct LoadedUnits {
    /// Parsed source units (root target, package modules, dependencies).
    pub units: Vec<SourceUnit>,
    /// Module path of each unit (parallel to `units`, mirrors `SourceUnit`).
    pub module_paths: Vec<Vec<String>>,
    /// Package index into the graph for each unit (parallel to `units`).
    pub package_of_unit: Vec<usize>,
    /// Parse diagnostics from all parsed files.
    pub diagnostics: Diagnostics,
}

impl LoadedUnits {
    /// Returns the surface used for a package.
    #[must_use]
    pub fn surface_of(
        manifest_surface: Option<&str>,
        override_surface: Option<Surface>,
    ) -> Surface {
        if let Some(s) = manifest_surface {
            return match s {
                "compact" => Surface::Compact,
                "pro" => Surface::Pro,
                _ => Surface::Mixed,
            };
        }
        override_surface.unwrap_or(Surface::Mixed)
    }
}

/// Loads every unit required to compile `target` of the root package.
///
/// `extra_root_modules` preloads additional canonical module files from the
/// root package's source directory (used in test mode so tests in modules not
/// referenced from the root file are still discovered).
///
/// # Errors
/// Returns build errors for module-path collisions, missing dependency
/// library roots, or unreadable files (`E0802`/`E0813`/`E0828`).
pub fn load_units(
    graph: &PackageGraph,
    target: &BuildTarget,
    root_surface_override: Option<Surface>,
    preload_root_modules: bool,
    sources: &mut SourceMap,
) -> Result<LoadedUnits, BuildError> {
    let root_node = &graph.packages[graph.root];
    let root_surface =
        LoadedUnits::surface_of(root_node.manifest.surface.as_deref(), root_surface_override);

    let mut builder = UnitBuilder {
        graph,
        sources,
        units: Vec::new(),
        diagnostics: Diagnostics::new(),
        parsed_files: BTreeMap::new(),
        module_owner: BTreeMap::new(),
    };

    // 1. Root target file at module path `[]`.
    builder.load_file_tree(&target.root_file, Vec::new(), graph.root, root_surface)?;

    // 2. Self library mounted at `[package_module_name]` when compiling a bin
    //    of a package that also has a lib root (skipped when the bin *is* the
    //    only target or when compiling the lib itself).
    let self_lib_module = root_node.manifest.module_name();
    if target.kind == TargetKind::Bin
        && let Some(lib_decl) = &root_node.manifest.lib
    {
        let lib_file = root_node.root.join(&lib_decl.path);
        if lib_file.is_file() {
            builder.check_module_collision(
                std::slice::from_ref(&self_lib_module),
                &lib_file,
                &root_node.manifest.manifest_path,
            )?;
            builder.load_file_tree(
                &lib_file,
                vec![self_lib_module.clone()],
                graph.root,
                root_surface,
            )?;
        }
    }

    // 3. Dependency packages: library roots mounted at `[dep module name]`.
    for (idx, node) in graph.packages.iter().enumerate() {
        if idx == graph.root {
            continue;
        }
        let dep_module = node.manifest.module_name();
        let Some(lib_decl) = &node.manifest.lib else {
            return Err(BuildError::plain(
                codes::E0813,
                format!(
                    "dependency `{}` has no library target (`src/lib.nx` or `[targets] lib`)",
                    node.manifest.name
                ),
                Some(&node.manifest.manifest_path),
            ));
        };
        let lib_file = node.root.join(&lib_decl.path);
        if !lib_file.is_file() {
            return Err(BuildError::plain(
                codes::E0811,
                format!(
                    "dependency `{}` library root not found: `{}`",
                    node.manifest.name,
                    lib_file.display()
                ),
                Some(&node.manifest.manifest_path),
            ));
        }
        builder.check_module_collision(
            std::slice::from_ref(&dep_module),
            &lib_file,
            &root_node.manifest.manifest_path,
        )?;
        let dep_surface = LoadedUnits::surface_of(node.manifest.surface.as_deref(), None);
        builder.load_file_tree(&lib_file, vec![dep_module], idx, dep_surface)?;
    }

    // 4. Test-mode preload: canonical module files in the root package's
    //    source directory that are not already part of any loaded tree.
    if preload_root_modules {
        let src_dir = target
            .root_file
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root_node.root.clone());
        let mut candidates: Vec<(Vec<String>, PathBuf)> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&src_dir) {
            let mut names: Vec<PathBuf> =
                entries.filter_map(Result::ok).map(|e| e.path()).collect();
            names.sort();
            for path in names {
                if path.is_file()
                    && path.extension().and_then(|e| e.to_str()) == Some("nx")
                    && path != target.root_file
                {
                    let stem = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or_default()
                        .to_string();
                    // `main.nx` / `lib.nx` are roots, never modules.
                    if stem == "main" || stem == "lib" || !valid_ident(&stem) {
                        continue;
                    }
                    candidates.push((vec![stem], path));
                } else if path.is_dir()
                    && let Some(name) = path.file_name().and_then(|n| n.to_str())
                    && valid_ident(name)
                    && path.join("mod.nx").is_file()
                    && name != "target"
                {
                    let canonical_name = name.to_string();
                    // Avoid colliding with the self-lib namespace.
                    if canonical_name == self_lib_module && root_node.manifest.lib.is_some() {
                        continue;
                    }
                    candidates.push((vec![canonical_name], path.join("mod.nx")));
                }
            }
        }
        for (module_path, file) in candidates {
            if builder.file_already_loaded(&file) {
                continue;
            }
            if builder.module_owner.contains_key(&module_path) {
                continue;
            }
            builder.load_file_tree(&file, module_path, graph.root, root_surface)?;
        }
    }

    let package_of_unit = builder.package_of_unit();
    let module_paths = builder
        .units
        .iter()
        .map(|u| u.module_path.clone())
        .collect();
    Ok(LoadedUnits {
        units: builder.units,
        module_paths,
        package_of_unit,
        diagnostics: builder.diagnostics,
    })
}

fn valid_ident(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

struct UnitBuilder<'a> {
    graph: &'a PackageGraph,
    sources: &'a mut SourceMap,
    units: Vec<SourceUnit>,
    diagnostics: Diagnostics,
    parsed_files: BTreeMap<PathBuf, u32>,
    module_owner: BTreeMap<Vec<String>, usize>,
}

impl UnitBuilder<'_> {
    fn package_of_unit(&self) -> Vec<usize> {
        self.units
            .iter()
            .map(|unit| {
                let path = self
                    .sources
                    .get(unit.file)
                    .map(|f| f.path().to_path_buf())
                    .unwrap_or_default();
                self.graph
                    .packages
                    .iter()
                    .position(|p| path.starts_with(&p.root))
                    .unwrap_or(self.graph.root)
            })
            .collect()
    }

    fn file_already_loaded(&self, file: &Path) -> bool {
        let canonical = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
        self.parsed_files.contains_key(&canonical)
    }

    fn check_module_collision(
        &self,
        module_path: &[String],
        file: &Path,
        manifest_path: &Path,
    ) -> Result<(), BuildError> {
        if let Some(owner) = self.module_owner.get(module_path) {
            let other = &self.graph.packages[*owner];
            return Err(BuildError::plain(
                codes::E0828,
                format!(
                    "module namespace `{}` from `{}` collides with package `{}`",
                    module_path.join("::"),
                    file.display(),
                    other.manifest.name
                ),
                Some(manifest_path),
            ));
        }
        Ok(())
    }

    /// Parses `file` and all module files reachable from it, assigning
    /// `module_path` to the root file and nested module paths to its `mod`
    /// declarations.
    fn load_file_tree(
        &mut self,
        root_file: &Path,
        root_module_path: Vec<String>,
        package_idx: usize,
        surface: Surface,
    ) -> Result<(), BuildError> {
        let mut queue: VecDeque<(PathBuf, Vec<String>)> = VecDeque::new();
        // Track active module paths within this tree to detect collisions.
        queue.push_back((root_file.to_path_buf(), root_module_path));
        while let Some((file, module_path)) = queue.pop_front() {
            let canonical = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
            if self.parsed_files.contains_key(&canonical) {
                continue;
            }
            let text = std::fs::read_to_string(&file).map_err(|e| {
                BuildError::plain(
                    codes::E0802,
                    format!("cannot read source file `{}`: {e}", file.display()),
                    Some(&file),
                )
            })?;
            if self.module_owner.contains_key(&module_path) {
                // Same module path from two files: keep the first, ignore the
                // duplicate (sema would reject shadowing paths via E0102).
                continue;
            }
            let file_id = self.sources.add_or_update(file.clone(), text.clone());
            self.parsed_files.insert(canonical, file_id.0);
            self.module_owner.insert(module_path.clone(), package_idx);
            let parsed = parse(file_id, &text, surface);
            self.diagnostics.extend(parsed.diagnostics);
            let program = parsed.program;
            // Discover nested `mod` declarations (including inside inline
            // module bodies).
            let mut children: Vec<(String, bool)> = Vec::new();
            collect_mod_decls(&program.items, &mut children);
            self.units.push(SourceUnit {
                file: file_id,
                module_path: module_path.clone(),
                program,
            });

            let parent_dir = file
                .parent()
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
            for (name, _inline) in children {
                let mut child_path = module_path.clone();
                child_path.push(name.clone());
                if self.module_owner.contains_key(&child_path) {
                    continue;
                }
                let single = parent_dir.join(format!("{name}.nx"));
                let nested = parent_dir.join(&name).join("mod.nx");
                let single_ok = single.is_file();
                let nested_ok = nested.is_file();
                if single_ok && nested_ok {
                    // Ambiguous layout: leave detection to sema (`E0103`).
                    continue;
                }
                let chosen = if single_ok {
                    Some(single)
                } else if nested_ok {
                    Some(nested)
                } else {
                    None
                };
                if let Some(child_file) = chosen {
                    let child_canonical = child_file
                        .canonicalize()
                        .unwrap_or_else(|_| child_file.clone());
                    if let Some(&existing_file) = self.parsed_files.get(&child_canonical) {
                        // File already loaded under another module path: map
                        // this path to the same unit by not re-parsing.
                        let _ = existing_file;
                        continue;
                    }
                    queue.push_back((child_file, child_path));
                }
            }
        }
        Ok(())
    }
}

/// Collects external `mod name;` declarations from a unit's top-level item
/// list (matching sema's external-module loader, which only considers
/// top-level declarations).
fn collect_mod_decls(items: &[Item], out: &mut Vec<(String, bool)>) {
    for item in items {
        if let ItemKind::Module(decl) = &item.kind
            && decl.body.is_none()
        {
            out.push((decl.name.clone(), false));
        }
    }
}

/// Canonicalizes a path for comparisons without requiring it to exist.
#[must_use]
pub fn lexical_absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Set of module paths currently mounted for a loaded unit list.
#[must_use]
pub fn module_path_set(units: &LoadedUnits) -> BTreeSet<Vec<String>> {
    units.module_paths.iter().cloned().collect()
}

/// Helper: module name for a package dependency key (hyphens normalize to
/// underscores so the name is usable in `use` paths).
#[must_use]
pub fn dependency_module_name(key: &str) -> String {
    key.replace('-', "_")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{ResolveOptions, resolve_graph};
    use crate::test_support::TempTree;

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn loads_bin_tree_and_dependency_module_paths() {
        let tree = TempTree::new("units_bin");
        let root = tree.path();
        write(
            &root.join("app/nexa.toml"),
            r#"
[package]
name = "app"
version = "0.1.0"
edition = "2027"

[dependencies]
math_utils = { path = "../math_utils" }
"#,
        );
        write(
            &root.join("app/src/main.nx"),
            "mod helper;\nuse math_utils::add;\nuse helper::local;\nfn main() -> I32 { local(add(1, 2)) }\n",
        );
        write(
            &root.join("app/src/helper.nx"),
            "pub fn local(x: I32) -> I32 = x\n",
        );
        write(
            &root.join("math_utils/nexa.toml"),
            "[package]\nname = \"math_utils\"\nversion = \"0.1.0\"\nedition = \"2027\"\n",
        );
        write(
            &root.join("math_utils/src/lib.nx"),
            "pub mod extra;\npub fn add(a: I32, b: I32) -> I32 = a + b\n",
        );
        write(
            &root.join("math_utils/src/extra.nx"),
            "pub fn double(x: I32) -> I32 = x + x\n",
        );
        let manifest = crate::graph::resolve_manifest_path(&root.join("app")).unwrap();
        let graph = resolve_graph(&manifest, &ResolveOptions::default()).unwrap();
        let targets = resolve_targets(&graph.packages[0], &TargetSelect::Default).unwrap();
        assert_eq!(targets.len(), 1);
        let mut sources = SourceMap::new();
        let loaded = load_units(&graph, &targets[0], None, false, &mut sources).unwrap();
        let paths: Vec<Vec<String>> = loaded.module_paths.clone();
        assert_eq!(
            paths,
            vec![
                Vec::<String>::new(),
                vec!["helper".to_string()],
                vec!["math_utils".to_string()],
                vec!["math_utils".to_string(), "extra".to_string()],
            ]
        );
        assert!(!loaded.diagnostics.has_errors());
    }

    #[test]
    fn mounts_own_library_for_bin_targets() {
        let tree = TempTree::new("units_self_lib");
        let root = tree.path();
        write(
            &root.join("pkg/nexa.toml"),
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2027\"\n",
        );
        write(
            &root.join("pkg/src/main.nx"),
            "use app::math::sum as add;\nfn main() -> I32 { add(1, 2) }\n",
        );
        write(&root.join("pkg/src/lib.nx"), "pub mod math;\n");
        write(
            &root.join("pkg/src/math.nx"),
            "pub fn sum(a: I32, b: I32) -> I32 = a + b\n",
        );
        let manifest = crate::graph::resolve_manifest_path(&root.join("pkg")).unwrap();
        let graph = resolve_graph(&manifest, &ResolveOptions::default()).unwrap();
        let targets = resolve_targets(&graph.packages[0], &TargetSelect::Default).unwrap();
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].kind, TargetKind::Lib);
        let mut sources = SourceMap::new();
        let loaded_bin = load_units(&graph, &targets[1], None, false, &mut sources).unwrap();
        assert_eq!(
            loaded_bin.module_paths,
            vec![
                Vec::<String>::new(),
                vec!["app".to_string()],
                vec!["app".to_string(), "math".to_string()],
            ]
        );
        // Library target is root at `[]` with `math` beneath.
        let mut sources = SourceMap::new();
        let loaded_lib = load_units(&graph, &targets[0], None, false, &mut sources).unwrap();
        assert_eq!(
            loaded_lib.module_paths,
            vec![Vec::<String>::new(), vec!["math".to_string()],]
        );
    }

    #[test]
    fn preloads_unreferenced_modules_in_test_mode() {
        let tree = TempTree::new("units_preload");
        let root = tree.path();
        write(
            &root.join("pkg/nexa.toml"),
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2027\"\n",
        );
        write(&root.join("pkg/src/main.nx"), "fn main() -> () { () }\n");
        write(
            &root.join("pkg/src/tests_extra.nx"),
            "#[test]\nfn t() -> () { () }\n",
        );
        write(
            &root.join("pkg/src/group/mod.nx"),
            "#[test]\nfn g() -> () { () }\n",
        );
        let manifest = crate::graph::resolve_manifest_path(&root.join("pkg")).unwrap();
        let graph = resolve_graph(&manifest, &ResolveOptions::default()).unwrap();
        let targets = resolve_targets(&graph.packages[0], &TargetSelect::Default).unwrap();
        let mut sources = SourceMap::new();
        let loaded = load_units(&graph, &targets[0], None, true, &mut sources).unwrap();
        assert_eq!(
            loaded.module_paths,
            vec![
                Vec::<String>::new(),
                vec!["group".to_string()],
                vec!["tests_extra".to_string()],
            ]
        );
    }
}
