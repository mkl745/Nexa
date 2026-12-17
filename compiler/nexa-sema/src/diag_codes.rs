//! Stable diagnostic code constants used by semantic passes.
//!
//! Codes from `ERROR_SEMANTICS.md` §4 keep their specified meaning. Codes
//! added by Phase 04 (family-correct, documented in
//! `docs/compiler/SEMANTIC_ANALYSIS.md`) cover duplicate declarations,
//! import resolution, generic arity, and warnings that the core table does
//! not enumerate.

/// Lexical/parse-level invalid literal.
pub(crate) const E0001: &str = "E0001";

// Module/name family (E0100–E0199).
/// Unresolved name.
pub(crate) const E0101: &str = "E0101";
/// Duplicate declaration or binding.
pub(crate) const E0102: &str = "E0102";
/// Ambiguous module source (`x.nx` and `x/mod.nx` both exist).
pub(crate) const E0103: &str = "E0103";
/// Unresolved import path segment.
pub(crate) const E0104: &str = "E0104";
/// Module file missing for `mod name;`.
pub(crate) const E0105: &str = "E0105";
/// Privacy violation (private item imported or referenced).
pub(crate) const E0112: &str = "E0112";
/// Private type leaked in a public API.
pub(crate) const E0115: &str = "E0115";

// Type/trait/const family (E0200–E0399).
/// Type mismatch (also used for argument/arity call mismatches per
/// conformance case 14).
pub(crate) const E0201: &str = "E0201";
/// Inference underconstrained.
pub(crate) const E0202: &str = "E0202";
/// Invalid call (calling a non-callable value).
pub(crate) const E0203: &str = "E0203";
/// Trait missing, unknown, or ambiguous.
pub(crate) const E0210: &str = "E0210";
/// Conflicting/overlapping trait impls.
pub(crate) const E0211: &str = "E0211";
/// Missing struct field, unknown enum variant, or missing member.
pub(crate) const E0212: &str = "E0212";
/// Wrong number of generic arguments.
pub(crate) const E0213: &str = "E0213";
/// Recursive type alias.
pub(crate) const E0214: &str = "E0214";
/// Recursive type of infinite size.
pub(crate) const E0215: &str = "E0215";
/// Invalid control flow (`break`/`continue` outside a loop).
pub(crate) const E0216: &str = "E0216";
/// Non-exhaustive match.
pub(crate) const E0220: &str = "E0220";
/// Constant evaluation failure or restriction.
pub(crate) const E0230: &str = "E0230";

// Ownership/borrow family (E0400–E0499).
/// Use after move or use of uninitialized binding.
pub(crate) const E0401: &str = "E0401";
/// Conflicting borrows (shared + exclusive overlap).
pub(crate) const E0402: &str = "E0402";
/// Assignment to an immutable binding or through a shared view.
pub(crate) const E0403: &str = "E0403";
/// Returning a borrow of a local (escapes its scope).
pub(crate) const E0410: &str = "E0410";
/// Ambiguous return-borrow source.
pub(crate) const E0411: &str = "E0411";
/// Scoped view escapes its owner (stored into a longer-lived place).
pub(crate) const E0412: &str = "E0412";
/// Borrow held across `.await`.
pub(crate) const E0420: &str = "E0420";

// Unsafe/FFI family (E0500–E0599).
/// Unsafe operation (raw pointer dereference, foreign call) outside `unsafe`.
pub(crate) const E0501: &str = "E0501";
/// Invalid FFI ABI or non-FFI-safe type at the C boundary.
pub(crate) const E0502: &str = "E0502";

// Async/concurrency family (E0600–E0699).
/// `.await` outside an `async` function or block.
pub(crate) const E0601: &str = "E0601";
/// Spawn outside a task scope (e.g. `ui::spawn` outside a component).
pub(crate) const E0602: &str = "E0602";

// Attribute family (E0700–E0799).
/// Unknown or invalid attribute.
pub(crate) const E0701: &str = "E0701";

// UI language family (E1000–E1099) — Phase 09 (OQ-UI-10).
/// Missing required property at an element site.
pub(crate) const E1010: &str = "E1010";
/// Unknown property at an element site (includes children block given
/// to a component that declares no `children`).
pub(crate) const E1011: &str = "E1011";
/// Duplicate property at an element site.
pub(crate) const E1012: &str = "E1012";
/// Invalid property declaration: mode `mut`, non-binding pattern, or a
/// `children` property that is not `take children: Vec<ui::Node>`.
pub(crate) const E1013: &str = "E1013";
/// Element head does not resolve to a component.
pub(crate) const E1014: &str = "E1014";
/// Component used outside a view (called as a function or used as a value).
pub(crate) const E1015: &str = "E1015";
/// Invalid component member or view construct: duplicate lifecycle hook;
/// `break`/`continue` inside a view `for`; `ui::spawn` or other
/// context-requiring builtin in a render expression.
pub(crate) const E1016: &str = "E1016";
/// Event handler is not repeatable (consumes a capture).
pub(crate) const E1017: &str = "E1017";
/// State slot type must be an owned type (view/reference type given).
pub(crate) const E1018: &str = "E1018";

// Warnings.
/// Unreachable statement or code after a diverging expression.
pub(crate) const W0101: &str = "W0101";
/// Ignored must-use `Result`.
pub(crate) const W0201: &str = "W0201";
/// Match arm that can never match (subsumed by earlier arms).
pub(crate) const W0210: &str = "W0210";

// UI language warnings (W1001–W1099) — Phase 09 (OQ-UI-10).
/// Unkeyed `for` instantiates a stateful component (state follows the index).
pub(crate) const W1001: &str = "W1001";
/// Direct state write (`set`/`update`/`replace`) in a render expression.
pub(crate) const W1002: &str = "W1002";
