//! `nexa.preview.subset/v1` — the declared preview subset (PREVIEW_ARCHITECTURE
//! §4.1, ADR-0032 D-4).
//!
//! The subset is **⊆ what the shared front end accepts**. Anything outside it
//! produces an [`crate::errors::DiagnosticKind::UnsupportedInPreview`]
//! diagnostic and a labelled placeholder — never a silent approximation.

use nexa_http::Value;

/// Schema identifier of the subset manifest.
pub const SUBSET_SCHEMA: &str = "nexa.preview.subset/v1";

/// A declared category of supported constructs: a stable category name and
/// the list of supported entries (empty = the category is unsupported in this
/// engine's subset).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Category {
    /// Category name (`"expressions"`, `"state"`, ...).
    pub name: &'static str,
    /// Supported entries; empty means the whole category is outside the subset.
    pub entries: &'static [&'static str],
}

/// The published subset manifest of one preview engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubsetManifest {
    /// Engine name (`"nexa-preview-tui"`).
    pub engine: &'static str,
    /// Engine version.
    pub engine_version: &'static str,
    /// Declared categories in fixed order.
    pub categories: &'static [Category],
    /// Policy applied to out-of-subset constructs (always
    /// `"diagnostic-and-placeholder"` in v1).
    pub unsupported_policy: &'static str,
}

impl SubsetManifest {
    /// The v1 TUI subset (Phase 10 W2): pure expressions, selected functions,
    /// structured data, tables/lists, state fixtures, mocked external calls
    /// (extern fns), error visualization and execution limits.
    ///
    /// Deliberately **narrower** than the v1 vocabulary in
    /// PREVIEW_ARCHITECTURE §4.1 in two places (a consumer "may be narrower
    /// than the engine subset but never broader"): `async` and `nav`/
    /// `animation` are declared empty — `Suspend`/`ui::spawn` and NavStack/
    /// transitions produce `UnsupportedInPreview` in this engine.
    pub const TUI_V1: Self = Self {
        engine: "nexa-preview-tui",
        engine_version: "0.1.0",
        unsupported_policy: "diagnostic-and-placeholder",
        categories: &[
            Category {
                name: "expressions",
                entries: &[
                    "literal",
                    "binary",
                    "unary",
                    "call",
                    "field",
                    "index",
                    "if",
                    "match",
                    "block",
                    "closure-value",
                ],
            },
            Category {
                name: "functions",
                entries: &["selected", "recursive-with-depth-limit"],
            },
            Category {
                name: "types",
                entries: &[
                    "primitives",
                    "string",
                    "str",
                    "vec",
                    "option",
                    "result",
                    "tuple",
                    "struct",
                    "enum",
                ],
            },
            Category {
                name: "components",
                entries: &[
                    "component items",
                    "props",
                    "composition",
                    "conditional",
                    "list/keyed",
                ],
            },
            Category {
                name: "state",
                entries: &["get", "get_clone", "with", "set", "replace", "update"],
            },
            Category {
                name: "events",
                entries: &["on_click", "on_input", "on_submit"],
            },
            Category {
                name: "hooks",
                entries: &["on_mount", "on_update", "on_unmount"],
            },
            Category {
                name: "elements",
                entries: &[
                    "Column",
                    "Row",
                    "Stack",
                    "Scroll",
                    "Spacer",
                    "Text",
                    "Button",
                    "TextField",
                    "Image",
                ],
            },
            Category {
                name: "external-io",
                entries: &["extern-fn-mocked"],
            },
            Category {
                name: "async",
                entries: &[],
            },
            Category {
                name: "nav",
                entries: &[],
            },
            Category {
                name: "animation",
                entries: &[],
            },
        ],
    };

    /// Whether `entry` is declared in `category`.
    #[must_use]
    pub fn supports(&self, category: &str, entry: &str) -> bool {
        self.categories
            .iter()
            .find(|c| c.name == category)
            .is_some_and(|c| c.entries.contains(&entry))
    }

    /// Canonical JSON form of the manifest (sorted-category order is the
    /// declared order, which is fixed and deterministic).
    #[must_use]
    pub fn to_value(&self) -> Value {
        let categories = Value::object(self.categories.iter().map(|c| {
            (
                c.name.to_string(),
                Value::array(
                    c.entries
                        .iter()
                        .map(|e| Value::String((*e).to_string()))
                        .collect(),
                ),
            )
        }));
        Value::object([
            ("schema", Value::String(SUBSET_SCHEMA.to_string())),
            ("engine", Value::String(self.engine.to_string())),
            (
                "engine_version",
                Value::String(self.engine_version.to_string()),
            ),
            ("categories", categories),
            (
                "unsupported_policy",
                Value::String(self.unsupported_policy.to_string()),
            ),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tui_v1_subset_declares_the_w2_support_list() {
        let m = &SubsetManifest::TUI_V1;
        assert!(m.supports("expressions", "literal"));
        assert!(m.supports("functions", "selected"));
        assert!(m.supports("types", "vec"));
        assert!(m.supports("components", "list/keyed"));
        assert!(m.supports("state", "set"));
        assert!(m.supports("external-io", "extern-fn-mocked"));
    }

    #[test]
    fn async_nav_and_animation_are_declared_empty_not_invented() {
        let m = &SubsetManifest::TUI_V1;
        let empty = ["async", "nav", "animation"];
        for cat in empty {
            let c = m.categories.iter().find(|c| c.name == cat).unwrap();
            assert!(c.entries.is_empty(), "{cat} must stay empty in TUI v1");
        }
    }

    #[test]
    fn the_manifest_serializes_canonically() {
        let json = SubsetManifest::TUI_V1.to_value().to_json_string();
        assert!(json.contains("\"schema\":\"nexa.preview.subset/v1\""));
        assert!(json.contains("\"unsupported_policy\":\"diagnostic-and-placeholder\""));
        // Byte-stable across calls (determinism contract).
        assert_eq!(json, SubsetManifest::TUI_V1.to_value().to_json_string());
    }
}
