//! Stable diagnostic and policy error codes for NACR recovery and repair
//! transactions (`RECOVERY_ENGINE.md`, `ADR-0009`, `ADR-0034`, `ADR-0041`).
//!
//! All agent/repair error identifiers match the normative vocabulary in
//! `docs/tooling/AGENT_API.md` §5 and `docs/compiler/RECOVERY_ENGINE.md`.

/// Path or symlink resolves outside the workspace root (`AGENT_API.md` §5).
pub const AGT_PATH_ESCAPE: &str = "AGT_PATH_ESCAPE";
/// Target file SHA-256 changed since the repair was applied or planned; rollback
/// or apply refused to protect user edits (`RECOVERY_ENGINE.md` §6.4).
pub const AGT_PREIMAGE_MISMATCH: &str = "AGT_PREIMAGE_MISMATCH";
/// Tier 3 behavior-altering / security-sensitive edit hard-blocked (`ADR-0009`).
pub const AGT_TIER3_BLOCKED: &str = "AGT_TIER3_BLOCKED";
/// Edit touches an ADR-0034 Core ownership/async/State fence (`ADR-0034`).
pub const AGT_CORE_WRITE_GATED: &str = "AGT_CORE_WRITE_GATED";
/// Tier 2 semantic proposal attempted `apply` without explicit approval token
/// or `--approve` (`ADR-0009`, `RECOVERY_ENGINE.md` §3.2).
pub const AGT_APPROVAL_REQUIRED: &str = "AGT_APPROVAL_REQUIRED";
/// Requested transaction or proposal identifier was not found in `.nexa/agent-tx/index.json`.
pub const AGT_TX_NOT_FOUND: &str = "AGT_TX_NOT_FOUND";
/// Pre-image snapshot under `.nexa/agent-tx/snapshots/` is missing or corrupt.
pub const AGT_SNAPSHOT_CORRUPT: &str = "AGT_SNAPSHOT_CORRUPT";
/// Malformed repair proposal, out-of-bounds UTF-8 span, or policy violation.
pub const AGT_INVALID_PROPOSAL: &str = "AGT_INVALID_PROPOSAL";
/// Mutating operation rejected because writes are disabled (`AGENT_API.md` §2.4).
pub const AGT_WRITES_DISABLED: &str = "AGT_WRITES_DISABLED";
/// Transaction has already been rolled back.
pub const AGT_ALREADY_ROLLED_BACK: &str = "AGT_ALREADY_ROLLED_BACK";
/// Requested path is on the secret-file redaction denylist (`AGENT_API.md` §3.4).
pub const AGT_SECRET_REDACTED: &str = "AGT_SECRET_REDACTED";
/// Invalid argument / CLI usage violation.
pub const AGT_INVALID_REQUEST: &str = "AGT_INVALID_REQUEST";
