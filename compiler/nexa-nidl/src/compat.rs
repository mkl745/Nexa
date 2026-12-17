//! Contract compatibility checking.
//!
//! NIDL contracts are versioned and consumed by foreign code, so a change must be
//! classified before it ships:
//!
//! * **breaking** — existing foreign callers can no longer compile or run
//!   correctly (removed/renamed declarations, changed types, record layout
//!   changes, added required parameters, removed enum variants, changed
//!   ownership).
//! * **abi-breaking but source-compatible** — the contract still reads the same
//!   but the binary layout or symbol meaning changed (record field added,
//!   interface version bumped). Always reported.
//! * **compatible** — additive changes that keep every existing call valid.

use std::collections::BTreeMap;

use crate::ast::{Contract, Function, Severity, TypeRef};
use crate::codes;

/// One classified change.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Change {
    /// `breaking`, `abi`, or `compatible`.
    pub kind: ChangeKind,
    /// Human-readable description.
    pub message: String,
}

/// Classification of a contract change.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum ChangeKind {
    /// Additive and safe.
    Compatible,
    /// Same source shape, different binary layout or symbol semantics.
    AbiBreaking,
    /// Existing callers must change.
    Breaking,
}

/// Compatibility report between two contract versions.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Report {
    /// Classified changes.
    pub changes: Vec<Change>,
}

impl Report {
    /// `true` when no breaking or ABI-breaking change was found.
    pub fn is_compatible(&self) -> bool {
        self.changes
            .iter()
            .all(|c| c.kind == ChangeKind::Compatible)
    }

    /// `true` when nothing at all changed.
    pub fn is_unchanged(&self) -> bool {
        self.changes.is_empty()
    }

    /// Breaking changes only.
    pub fn breaking(&self) -> impl Iterator<Item = &Change> {
        self.changes
            .iter()
            .filter(|c| c.kind == ChangeKind::Breaking)
    }
}

/// Compares `old` with `new` and classifies every difference.
pub fn check_compatibility(old: &Contract, new: &Contract) -> Report {
    let mut report = Report::default();
    if old.package.name != new.package.name || old.package.namespace != new.package.namespace {
        report.changes.push(Change {
            kind: ChangeKind::Breaking,
            message: format!(
                "package renamed from `{}` to `{}`",
                old.package.name, new.package.name
            ),
        });
    }
    if semver_major(&old.package.version) != semver_major(&new.package.version) {
        report.changes.push(Change {
            kind: ChangeKind::AbiBreaking,
            message: format!(
                "package major version changed {} -> {}; expect a new symbol prefix",
                old.package.version, new.package.version
            ),
        });
    }

    // Records.
    let old_records: BTreeMap<&str, _> = old.records.iter().map(|r| (r.name.as_str(), r)).collect();
    let new_records: BTreeMap<&str, _> = new.records.iter().map(|r| (r.name.as_str(), r)).collect();
    for (name, old_r) in &old_records {
        match new_records.get(name) {
            None => report.changes.push(Change {
                kind: ChangeKind::Breaking,
                message: format!("record `{name}` was removed"),
            }),
            Some(new_r) => {
                if old_r.fields.len() != new_r.fields.len() {
                    report.changes.push(Change {
                        kind: ChangeKind::AbiBreaking,
                        message: format!(
                            "record `{name}` field count changed {} -> {} (C struct layout changed)",
                            old_r.fields.len(),
                            new_r.fields.len()
                        ),
                    });
                }
                for (i, of) in old_r.fields.iter().enumerate() {
                    match new_r.fields.get(i) {
                        Some(nf) if nf.name == of.name && nf.ty == of.ty => {}
                        Some(nf) if nf.name == of.name => report.changes.push(Change {
                            kind: ChangeKind::AbiBreaking,
                            message: format!(
                                "record `{name}` field `{}` changed type {} -> {}",
                                of.name,
                                of.ty.spelling(),
                                nf.ty.spelling()
                            ),
                        }),
                        Some(nf) => report.changes.push(Change {
                            kind: ChangeKind::Breaking,
                            message: format!(
                                "record `{name}` field order changed at index {i}: `{}` -> `{}`",
                                of.name, nf.name
                            ),
                        }),
                        None => report.changes.push(Change {
                            kind: ChangeKind::AbiBreaking,
                            message: format!("record `{name}` lost field `{}`", of.name),
                        }),
                    }
                }
            }
        }
    }
    for name in new_records.keys() {
        if !old_records.contains_key(name) {
            report.changes.push(Change {
                kind: ChangeKind::Compatible,
                message: format!("record `{name}` was added"),
            });
        }
    }

    // Enums.
    let old_enums: BTreeMap<&str, _> = old.enums.iter().map(|e| (e.name.as_str(), e)).collect();
    for (name, old_e) in &old_enums {
        match new.enums.iter().find(|e| e.name == *name) {
            None => report.changes.push(Change {
                kind: ChangeKind::Breaking,
                message: format!("enum `{name}` was removed"),
            }),
            Some(new_e) => {
                for v in &old_e.variants {
                    match new_e.variants.iter().find(|nv| nv.name == v.name) {
                        None => report.changes.push(Change {
                            kind: ChangeKind::Breaking,
                            message: format!("enum `{name}` lost variant `{}`", v.name),
                        }),
                        Some(nv) if nv.value != v.value => report.changes.push(Change {
                            kind: ChangeKind::Breaking,
                            message: format!(
                                "enum `{name}` variant `{}` value changed {} -> {}",
                                v.name, v.value, nv.value
                            ),
                        }),
                        Some(_) => {}
                    }
                }
                for nv in &new_e.variants {
                    if !old_e.variants.iter().any(|v| v.name == nv.name) {
                        report.changes.push(Change {
                            kind: ChangeKind::Breaking,
                            message: format!(
                                "enum `{name}` added variant `{}` (exhaustive foreign matches break)",
                                nv.name
                            ),
                        });
                    }
                }
            }
        }
    }

    // Resources.
    for r in &old.resources {
        if !new.resources.iter().any(|n| n.name == r.name) {
            report.changes.push(Change {
                kind: ChangeKind::Breaking,
                message: format!("resource `{}` was removed", r.name),
            });
        }
    }
    for r in &new.resources {
        if !old.resources.iter().any(|o| o.name == r.name) {
            report.changes.push(Change {
                kind: ChangeKind::Compatible,
                message: format!("resource `{}` was added", r.name),
            });
        }
    }

    // Functions.
    let old_fns: BTreeMap<&str, &Function> = old
        .all_functions()
        .into_iter()
        .map(|(_, f)| (f.name.as_str(), f))
        .collect();
    let new_fns: BTreeMap<&str, &Function> = new
        .all_functions()
        .into_iter()
        .map(|(_, f)| (f.name.as_str(), f))
        .collect();
    for (name, of) in &old_fns {
        match new_fns.get(name) {
            None => report.changes.push(Change {
                kind: ChangeKind::Breaking,
                message: format!("function `{name}` was removed"),
            }),
            Some(nf) => {
                if of.symbol != nf.symbol {
                    report.changes.push(Change {
                        kind: ChangeKind::Breaking,
                        message: format!("function `{name}` C symbol changed"),
                    });
                }
                if of.params.len() != nf.params.len() {
                    report.changes.push(Change {
                        kind: ChangeKind::Breaking,
                        message: format!(
                            "function `{name}` parameter count changed {} -> {}",
                            of.params.len(),
                            nf.params.len()
                        ),
                    });
                }
                for (i, op) in of.params.iter().enumerate() {
                    match nf.params.get(i) {
                        Some(np) if np.name == op.name && np.ty == op.ty => {}
                        Some(np) if np.name == op.name => report.changes.push(Change {
                            kind: ChangeKind::Breaking,
                            message: format!(
                                "function `{name}` parameter `{}` type changed {} -> {}",
                                op.name,
                                op.ty.spelling(),
                                np.ty.spelling()
                            ),
                        }),
                        Some(np) => report.changes.push(Change {
                            kind: ChangeKind::Breaking,
                            message: format!(
                                "function `{name}` parameter {} renamed `{}` -> `{}`",
                                i, op.name, np.name
                            ),
                        }),
                        None => {}
                    }
                }
                if !same_type(&of.ret, &nf.ret) {
                    report.changes.push(Change {
                        kind: ChangeKind::Breaking,
                        message: format!(
                            "function `{name}` result changed {} -> {}",
                            of.ret.spelling(),
                            nf.ret.spelling()
                        ),
                    });
                }
                if of.is_async != nf.is_async {
                    report.changes.push(Change {
                        kind: ChangeKind::Breaking,
                        message: format!("function `{name}` changed async-ness"),
                    });
                }
                if of.thread != nf.thread {
                    report.changes.push(Change {
                        kind: ChangeKind::AbiBreaking,
                        message: format!(
                            "function `{name}` threading contract changed {} -> {}",
                            of.thread.as_str(),
                            nf.thread.as_str()
                        ),
                    });
                }
            }
        }
    }
    for name in new_fns.keys() {
        if !old_fns.contains_key(name) {
            report.changes.push(Change {
                kind: ChangeKind::Compatible,
                message: format!("function `{name}` was added"),
            });
        }
    }

    // Link dependencies.
    for l in &old.links {
        if !new
            .links
            .iter()
            .any(|n| n.name == l.name && n.kind == l.kind)
        {
            report.changes.push(Change {
                kind: ChangeKind::Breaking,
                message: format!(
                    "link dependency `{}` ({}) was removed or changed",
                    l.name,
                    l.kind.as_str()
                ),
            });
        }
    }

    // Ownership changes are ABI-significant even when types match.
    for (name, of) in &old_fns {
        if let Some(nf) = new_fns.get(name) {
            for (op, np) in of.params.iter().zip(nf.params.iter()) {
                if op.ty.ownership != np.ty.ownership {
                    report.changes.push(Change {
                        kind: ChangeKind::Breaking,
                        message: format!(
                            "function `{name}` parameter `{}` ownership changed {:?} -> {:?}",
                            op.name, op.ty.ownership, np.ty.ownership
                        ),
                    });
                }
            }
        }
    }

    report
}

/// Renders a report as a human-readable summary with diagnostics.
pub fn render(report: &Report) -> (String, Vec<crate::ast::Diagnostic>) {
    let mut text = String::new();
    let mut diagnostics = Vec::new();
    if report.is_unchanged() {
        text.push_str("contracts are identical\n");
        return (text, diagnostics);
    }
    for change in &report.changes {
        let tag = match change.kind {
            ChangeKind::Compatible => "compatible",
            ChangeKind::AbiBreaking => "ABI-BREAKING",
            ChangeKind::Breaking => "BREAKING",
        };
        text.push_str(&format!("[{tag}] {}\n", change.message));
        if change.kind != ChangeKind::Compatible {
            diagnostics.push(crate::ast::Diagnostic::new(
                if change.kind == ChangeKind::Breaking {
                    codes::I0006
                } else {
                    codes::I0005
                },
                Severity::Error,
                change.message.clone(),
                "<compat>",
                1,
                1,
            ));
        }
    }
    (text, diagnostics)
}

fn same_type(a: &TypeRef, b: &TypeRef) -> bool {
    a == b
}

fn semver_major(v: &str) -> Option<u64> {
    v.split('.').next().and_then(|s| s.parse().ok())
}
