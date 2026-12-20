//! # nexa-preview — the Phase 10 preview engine (W2: TUI preview)
//!
//! Normative basis: `docs/tooling/PREVIEW_ARCHITECTURE.md` and
//! ADR-0031/0032/0033 (Phase 10 W1). This crate implements:
//!
//! - the **bounded MIR interpreter** standing in for `nexa-codegen-c` after
//!   the shared frozen front end (ADR-0032 D-3; UI_LANGUAGE §9.8),
//! - the shared preview contracts: subset (`nexa.preview.subset/v1`),
//!   provenance (`nexa.preview.provenance/v1`), deterministic resource
//!   budgets, diagnostic projection + placeholders,
//! - state fixtures (STATE_MODEL §16 `nexa.ui.state-fixture/v1`) and
//!   deny-by-default mocks (`MockNotConfigured`),
//! - the preview session driving the real `nexa-ui` runtime via
//!   schedule-compute/execute (never `ui::run`),
//! - the read-only inspector (`nexa.ui.state-inspector/v1`),
//! - the TUI adapter projecting the shared `DisplayList` to a character
//!   grid with mandatory mode badges.
//!
//! Every artifact carries the provenance envelope; identical inputs produce
//! byte-identical outputs (verified by `determinism_key`).

pub mod digest;
pub mod engine;
pub mod errors;
pub mod fixtures;
pub mod inspector;
pub mod interp;
pub mod limits;
pub mod mocks;
pub mod provenance;
pub mod studio;
pub mod subset;
pub mod svg;
pub mod tui;
pub mod web;

pub use errors::{DiagnosticKind, PreviewDiagnostic};
pub use limits::{Budgets, LimitCategory, LimitExceeded};
pub use provenance::{Mode, Provenance};
pub use subset::SubsetManifest;
