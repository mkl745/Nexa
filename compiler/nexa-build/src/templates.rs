//! Project templates for `nexa new` and `nexa init`.

use std::path::Path;

use crate::codes;
use crate::manifest::BuildError;

/// Available project templates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    /// Command-line executable (`src/main.nx`) with a sample test.
    Cli,
    /// Library (`src/lib.nx`) with a sample test.
    Lib,
}

impl Template {
    /// Parses a template name.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "cli" | "bin" => Some(Self::Cli),
            "lib" | "library" => Some(Self::Lib),
            _ => None,
        }
    }

    /// Lowercase template name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cli => "cli",
            Self::Lib => "lib",
        }
    }
}

/// Surface dialect chosen for generated sample code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateSurface {
    /// Compact surface sample.
    Compact,
    /// Pro surface sample.
    Pro,
}

impl TemplateSurface {
    /// Parses a surface name.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "compact" => Some(Self::Compact),
            "pro" => Some(Self::Pro),
            _ => None,
        }
    }

    /// Manifest `surface` value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Pro => "pro",
        }
    }
}

/// Files to create for a template.
#[derive(Clone, Debug)]
pub struct TemplateFiles {
    /// `(relative path, contents)` pairs in creation order.
    pub files: Vec<(String, String)>,
}

/// Renders the files for `template` in package `name` on `surface`.
#[must_use]
pub fn render(template: Template, surface: TemplateSurface, name: &str) -> TemplateFiles {
    let manifest = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2027\"\nsurface = \"{}\"\n\n[targets]\n{targets}\n\n[runtime]\nprofile = \"core\"\n",
        surface.as_str(),
        targets = match template {
            Template::Cli => format!("bin = [{{ name = \"{name}\", path = \"src/main.nx\" }}]"),
            Template::Lib => "lib = \"src/lib.nx\"".to_string(),
        }
    );
    let main_nx = match (template, surface) {
        (Template::Cli, TemplateSurface::Compact) => {
            "use std::console::{print, IoError};\n\nfn main() -> Result<(), IoError> {\n    print(\"Hello from Nexa\")?\n    Ok(())\n}\n\n#[test]\nfn smoke() -> () {\n    assert(1 + 1 == 2)\n}\n"
        }
        (Template::Cli, TemplateSurface::Pro) => {
            "use std::console::{IoError, print};\n\nfn main() -> Result<(), IoError> {\n    print(\"Hello from Nexa\")?;\n    Ok(())\n}\n\n#[test]\nfn smoke() -> () {\n    assert(1 + 1 == 2);\n}\n"
        }
        (Template::Lib, TemplateSurface::Compact) => {
            "pub fn add(a: I32, b: I32) -> I32 = a + b\n\n#[test]\nfn adds() -> () {\n    assert(add(2, 2) == 4)\n}\n"
        }
        (Template::Lib, TemplateSurface::Pro) => {
            "pub fn add(a: I32, b: I32) -> I32 {\n    a + b\n}\n\n#[test]\nfn adds() -> () {\n    assert(add(2, 2) == 4);\n}\n"
        }
    };
    let root = match template {
        Template::Cli => "src/main.nx",
        Template::Lib => "src/lib.nx",
    };
    TemplateFiles {
        files: vec![
            ("nexa.toml".to_string(), manifest),
            (root.to_string(), main_nx.to_string()),
            (".gitignore".to_string(), "/target/\n".to_string()),
        ],
    }
}

/// Writes template files into `dir`, refusing to overwrite existing files.
///
/// # Errors
/// Returns `E0823`/`E0824`-family build errors on I/O failures or collisions.
pub fn write_files(
    dir: &Path,
    files: &TemplateFiles,
    force_existing_dir: bool,
) -> Result<(), BuildError> {
    if files.files.iter().any(|(rel, _)| dir.join(rel).exists()) && !force_existing_dir {
        return Err(BuildError::plain(
            codes::E0824,
            format!(
                "refusing to overwrite existing files in `{}` (directory is not empty)",
                dir.display()
            ),
            Some(dir),
        ));
    }
    std::fs::create_dir_all(dir).map_err(|e| {
        BuildError::plain(
            codes::E0823,
            format!("cannot create directory `{}`: {e}", dir.display()),
            Some(dir),
        )
    })?;
    for (rel, contents) in &files.files {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                BuildError::plain(
                    codes::E0823,
                    format!("cannot create directory `{}`: {e}", parent.display()),
                    Some(parent),
                )
            })?;
        }
        if path.exists() {
            continue;
        }
        std::fs::write(&path, contents).map_err(|e| {
            BuildError::plain(
                codes::E0823,
                format!("cannot write `{}`: {e}", path.display()),
                Some(&path),
            )
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempTree;

    #[test]
    fn cli_template_manifest_parses_and_files_are_created() {
        let tree = TempTree::new("templates_cli");
        let dir = tree.path().join("demo");
        let files = render(Template::Cli, TemplateSurface::Compact, "demo");
        write_files(&dir, &files, false).unwrap();
        assert!(dir.join("nexa.toml").is_file());
        assert!(dir.join("src/main.nx").is_file());
        let manifest_text = std::fs::read_to_string(dir.join("nexa.toml")).unwrap();
        let manifest =
            crate::manifest::parse_manifest(&dir.join("nexa.toml"), &manifest_text).unwrap();
        assert_eq!(manifest.name, "demo");
        assert_eq!(manifest.surface.as_deref(), Some("compact"));
        assert_eq!(manifest.bins.len(), 1);
        // Second write refuses to overwrite.
        let err = write_files(&dir, &files, false).unwrap_err();
        assert_eq!(err.code, codes::E0824);
    }

    #[test]
    fn lib_template_produces_lib_root() {
        let files = render(Template::Lib, TemplateSurface::Pro, "mylib");
        assert!(files.files.iter().any(|(p, _)| p == "src/lib.nx"));
        assert!(files.files.iter().any(|(p, _)| p == "nexa.toml"));
    }
}
