//! Deny-by-default host capability broker (`PLUGIN_SECURITY.md §2.3`, `ADR-0046 §3`,
//! `SECURITY_MODEL.md` Threats T4, T5, T6, T11).
//!
//! Plugins NEVER receive raw OS file descriptors, raw environment maps, raw sockets,
//! or raw host memory pointers. Every host interaction crosses [`CapabilityBroker`],
//! which enforces canonical workspace containment, symlink-escape rejection, unconditional
//! secret blocking/redaction, SLSA Build L3 network prohibition, deterministic logical
//! clock/seeded random defaults, and `ADR-0009`/`ADR-0034`-gated structured patch proposals.

use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

use crate::codes::PluginError;
use crate::limits::InvocationBudget;
use crate::manifest::{
    ClockPolicy, HARD_MAX_PAYLOAD_DEPTH, PluginClass, PluginManifestV1, RandomPolicy,
    is_secret_env_name, parse_json_strict,
};

/// Normative semantic edit operation names (`SEMANTIC_EDITING.md §4`).
pub const ALLOWED_SEMANTIC_EDIT_OPS: &[&str] = &[
    "add_declaration",
    "apply_structured_patch",
    "change_type",
    "extract_function",
    "format_affected_region",
    "remove_declaration",
    "rename_symbol",
    "update_import",
];

/// Structured audit note emitted by [`CapabilityBroker`] on every host interaction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BrokerAuditRecord {
    /// Action name (`host_fs_read`, `host_fs_write`, `host_env_get`, `host_net_connect`,
    /// `host_patch_propose`, `host_emit_output`, `host_emit_diag`, `host_clock`, `host_random`).
    pub action: String,
    /// Target identifier (always secret-redacted).
    pub target: String,
    /// Decision (`allowed` | `denied` | `proposed`).
    pub decision: String,
    /// Optional `PLG_*` code on denial.
    pub plugin_code: Option<&'static str>,
    /// Optional redacted human-readable detail.
    pub detail: Option<String>,
}

/// Validated structured patch proposal returned to the host (`PLUGIN_SECURITY.md §2.3.4`,
/// `ADR-0009`, `ADR-0034`). Plugins can ONLY propose edits; they NEVER apply them directly.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValidatedPatchProposal {
    /// Schema (`nexa.semantic_edit.op/v1`).
    pub schema: String,
    /// Deterministic plan identifier assigned by host.
    pub plan_id: String,
    /// Proposing plugin identifier.
    pub plugin_id: String,
    /// Target relative file path inside workspace root.
    pub target_path: String,
    /// Semantic edit operation name.
    pub op: String,
    /// `ADR-0009` assessed tier (`T1` | `T2`).
    pub tier: String,
    /// `ADR-0034` gate verdict (`allowed` | `approval_required`).
    pub adr0034_status: String,
    /// Always `false`: plugins are forbidden from auto-applying patches.
    pub auto_applied: bool,
    /// Always `true`: all plugin patch proposals require host policy & user approval.
    pub requires_user_approval: bool,
}

/// Redacts secret values and key-value fragments from log/audit strings (Threat T6).
#[must_use]
pub fn redact_secrets(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if is_secret_env_name(trimmed) {
        return "[REDACTED]".to_string();
    }
    // Redact common secret assignments (`KEY=...`, `token=...`, `secret=...`, `password=...`).
    let mut tokens = Vec::new();
    for tok in trimmed.split_whitespace() {
        if let Some((k, _v)) = tok.split_once('=')
            && is_secret_env_name(k)
        {
            let key_clean = k.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
            tokens.push(format!("{key_clean}=[REDACTED]"));
            continue;
        }
        tokens.push(tok.to_string());
    }
    let joined = tokens.join(" ");
    // Also redact inline substrings containing `SECRET=...` without whitespace.
    for marker in ["SECRET=", "TOKEN=", "PASSWORD=", "API_KEY=", "PRIVATE_KEY="] {
        if joined.to_ascii_uppercase().contains(marker) {
            return "[REDACTED]".to_string();
        }
    }
    joined
}

/// Returns `true` if a filename/path targets sensitive secret/key material (`SECURITY_MODEL.md` T6).
#[must_use]
pub fn is_secret_file_path(rel_path: &str) -> bool {
    let norm = rel_path.replace('\\', "/");
    let lower = norm.to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(&lower);
    if base == ".env" || base.starts_with(".env.") {
        return true;
    }
    if base == "id_rsa" || base == "id_ed25519" || base == "id_ecdsa" || base == "id_dsa" {
        return true;
    }
    if lower.starts_with(".ssh/") || lower.contains("/.ssh/") {
        return true;
    }
    for ext in [".pem", ".key", ".p12", ".pfx", ".jks", ".keystore"] {
        if base.ends_with(ext) {
            return true;
        }
    }
    false
}

/// Returns `true` if a write path is unconditionally forbidden for direct plugin writes
/// (`PLUGIN_SECURITY.md §2.3.3–§2.3.4`: plugins MUST NEVER overwrite user `.nx` source files,
/// manifests/lockfiles, audit logs, or secret files directly).
#[must_use]
pub fn is_forbidden_direct_write_path(rel_path: &str) -> bool {
    if is_secret_file_path(rel_path) {
        return true;
    }
    let norm = rel_path.replace('\\', "/").to_ascii_lowercase();
    let base = norm.rsplit('/').next().unwrap_or(&norm);
    if base.ends_with(".nx")
        || base.ends_with(".nidl")
        || base == "nexa.toml"
        || base == "nexa.lock"
    {
        return true;
    }
    if norm == ".nexa" || norm.starts_with(".nexa/") {
        return true;
    }
    false
}

/// Pure-Rust glob matcher supporting `*` (within one path segment) and `**` (across segments).
#[must_use]
pub fn matches_glob(pattern: &str, candidate: &str) -> bool {
    let pat = pattern.replace('\\', "/");
    let cand = candidate.replace('\\', "/");
    let pat_segs: Vec<&str> = pat
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    let cand_segs: Vec<&str> = cand
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    glob_match_segments(&pat_segs, &cand_segs)
}

fn glob_match_segments(pat: &[&str], cand: &[&str]) -> bool {
    if pat.is_empty() {
        return cand.is_empty();
    }
    if pat[0] == "**" {
        // Match zero or more path segments.
        if glob_match_segments(&pat[1..], cand) {
            return true;
        }
        if !cand.is_empty() {
            return glob_match_segments(pat, &cand[1..]);
        }
        return false;
    }
    if cand.is_empty() {
        return false;
    }
    if segment_match_star(pat[0].as_bytes(), cand[0].as_bytes()) {
        glob_match_segments(&pat[1..], &cand[1..])
    } else {
        false
    }
}

fn segment_match_star(pat: &[u8], cand: &[u8]) -> bool {
    let (mut pi, mut ci) = (0usize, 0usize);
    let (mut star_pi, mut star_ci) = (None, 0usize);
    while ci < cand.len() {
        if pi < pat.len() && (pat[pi] == b'?' || pat[pi] == cand[ci]) {
            pi += 1;
            ci += 1;
        } else if pi < pat.len() && pat[pi] == b'*' {
            star_pi = Some(pi);
            pi += 1;
            star_ci = ci;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ci += 1;
            ci = star_ci;
        } else {
            return false;
        }
    }
    while pi < pat.len() && pat[pi] == b'*' {
        pi += 1;
    }
    pi == pat.len()
}

/// Deterministic seeded PRNG (SplitMix64) for `random: "seeded"` default capability.
#[derive(Clone, Debug)]
struct SeededRng {
    state: u64,
}

impl SeededRng {
    fn new(seed_bytes: &[u8]) -> Self {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in seed_bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        Self { state: h }
    }

    fn next_u32(&mut self) -> u32 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) & 0xffff_ffff) as u32
    }
}

/// Deterministic host-mediated capability broker for a single plugin invocation.
#[derive(Clone, Debug)]
pub struct CapabilityBroker {
    workspace_root: PathBuf,
    canonical_root: PathBuf,
    manifest: PluginManifestV1,
    pub(crate) budget: InvocationBudget,
    logical_clock: i64,
    rng: SeededRng,
    output_buf: Vec<u8>,
    diagnostics: Vec<String>,
    proposals: Vec<ValidatedPatchProposal>,
    audit_records: Vec<BrokerAuditRecord>,
    wall_clock_epoch: u64,
}

impl CapabilityBroker {
    /// Constructs a fresh deny-by-default broker bound to `workspace_root` and `manifest`.
    #[must_use]
    pub fn new(
        workspace_root: &Path,
        manifest: PluginManifestV1,
        budget: InvocationBudget,
        invocation_seed: &[u8],
        wall_clock_epoch: u64,
    ) -> Self {
        let canonical_root =
            std::fs::canonicalize(workspace_root).unwrap_or_else(|_| workspace_root.to_path_buf());
        let mut seed_material = manifest.id.as_bytes().to_vec();
        seed_material.push(0);
        seed_material.extend_from_slice(invocation_seed);
        Self {
            workspace_root: workspace_root.to_path_buf(),
            canonical_root,
            manifest,
            budget,
            logical_clock: 0,
            rng: SeededRng::new(&seed_material),
            output_buf: Vec::new(),
            diagnostics: Vec::new(),
            proposals: Vec::new(),
            audit_records: Vec::new(),
            wall_clock_epoch,
        }
    }

    /// Returns the current budget state and observed counters.
    #[must_use]
    pub fn budget(&self) -> &InvocationBudget {
        &self.budget
    }

    /// Returns the invocation output buffer.
    #[must_use]
    pub fn output_bytes(&self) -> &[u8] {
        &self.output_buf
    }

    /// Returns diagnostics emitted by this invocation.
    #[must_use]
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }

    /// Returns structured patch proposals submitted by this invocation.
    #[must_use]
    pub fn proposals(&self) -> &[ValidatedPatchProposal] {
        &self.proposals
    }

    /// Returns all broker audit records collected during this invocation.
    #[must_use]
    pub fn audit_records(&self) -> &[BrokerAuditRecord] {
        &self.audit_records
    }

    fn record_denial(&mut self, action: &str, target: &str, err: &PluginError) {
        self.audit_records.push(BrokerAuditRecord {
            action: action.to_string(),
            target: redact_secrets(target),
            decision: "denied".to_string(),
            plugin_code: Some(err.plugin_code),
            detail: Some(redact_secrets(&err.message)),
        });
    }

    fn record_allowed(&mut self, action: &str, target: &str, decision: &str) {
        self.audit_records.push(BrokerAuditRecord {
            action: action.to_string(),
            target: redact_secrets(target),
            decision: decision.to_string(),
            plugin_code: None,
            detail: None,
        });
    }

    /// Charges one host call against host-call & wall-clock limits before executing any capability.
    fn charge_host_call(&mut self, action: &str, target: &str) -> Result<(), PluginError> {
        let now = Instant::now();
        if let Err(err) = self.budget.charge_host_call(now) {
            self.record_denial(action, target, &err);
            return Err(err);
        }
        Ok(())
    }

    /// Validates and resolves a plugin path request strictly inside `workspace_root`,
    /// rejecting absolute escapes, `..` traversal, NUL bytes, Windows drive prefixes,
    /// and symlinks escaping the workspace root (`PLUGIN_SECURITY.md §2.3.3`, Residual Risk #1).
    fn resolve_contained_path(
        &self,
        raw_path: &str,
        action: &str,
        allow_nonexistent_leaf: bool,
    ) -> Result<(PathBuf, String), PluginError> {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() || trimmed.contains('\0') {
            return Err(PluginError::permission_denied(
                "PLG_PATH_ESCAPE",
                format!("{action}: empty or NUL-containing path rejected"),
            )
            .with_target(raw_path));
        }
        if trimmed.contains(':') {
            return Err(PluginError::permission_denied(
                "PLG_PATH_ESCAPE",
                format!("{action}: drive/URI prefix forbidden in plugin path `{trimmed}`"),
            )
            .with_target(trimmed));
        }

        let candidate = Path::new(trimmed);
        let joined = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            self.workspace_root.join(candidate)
        };

        // Check every component explicitly for `..` traversal in relative inputs.
        if !candidate.is_absolute() {
            for comp in candidate.components() {
                if matches!(comp, Component::ParentDir) {
                    return Err(PluginError::permission_denied(
                        "PLG_PATH_ESCAPE",
                        format!("{action}: `..` path traversal rejected (`{trimmed}`)"),
                    )
                    .with_target(trimmed));
                }
            }
        } else {
            // Absolute paths are rejected unless already inside workspace root AND canonicalized inside root.
            if !joined.starts_with(&self.workspace_root)
                && !joined.starts_with(&self.canonical_root)
            {
                return Err(PluginError::permission_denied(
                    "PLG_PATH_ESCAPE",
                    format!("{action}: absolute path outside workspace root rejected"),
                )
                .with_target(trimmed));
            }
        }

        // Walk every existing prefix component with `symlink_metadata` to detect escaping symlinks
        // even if the leaf does not yet exist (defeats TOCTOU symlink-dir swaps!).
        let mut cur = PathBuf::new();
        let comps: Vec<Component<'_>> = joined.components().collect();
        for (idx, comp) in comps.iter().enumerate() {
            cur.push(comp.as_os_str());
            let is_last = idx + 1 == comps.len();
            match std::fs::symlink_metadata(&cur) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() {
                        let canon = std::fs::canonicalize(&cur).map_err(|_| {
                            PluginError::permission_denied(
                                "PLG_SYMLINK_ESCAPE",
                                format!("{action}: broken or unreadable symlink rejected"),
                            )
                            .with_target(trimmed)
                        })?;
                        if !canon.starts_with(&self.canonical_root) {
                            return Err(PluginError::permission_denied(
                                "PLG_SYMLINK_ESCAPE",
                                format!(
                                    "{action}: symlink escapes workspace root (`PLUGIN_SECURITY.md §2.3.3`)"
                                ),
                            )
                            .with_target(trimmed));
                        }
                    }
                }
                Err(_) => {
                    if is_last && allow_nonexistent_leaf {
                        continue;
                    }
                    if !allow_nonexistent_leaf {
                        // Read of nonexistent path still must match globs and stay lexically contained;
                        // canonicalize existing parent to guarantee no escaping symlink ancestor.
                        if let Some(parent) = cur.parent()
                            && parent.exists()
                        {
                            let cparent = std::fs::canonicalize(parent).map_err(|_| {
                                PluginError::permission_denied(
                                    "PLG_SYMLINK_ESCAPE",
                                    format!("{action}: cannot canonicalize parent directory"),
                                )
                                .with_target(trimmed)
                            })?;
                            if !cparent.starts_with(&self.canonical_root) {
                                return Err(PluginError::permission_denied(
                                    "PLG_SYMLINK_ESCAPE",
                                    format!("{action}: parent symlink escapes workspace root"),
                                )
                                .with_target(trimmed));
                            }
                        }
                    }
                }
            }
        }

        // Compute normalized relative path under workspace root.
        let rel_str = if candidate.is_absolute() {
            let stripped = joined
                .strip_prefix(&self.workspace_root)
                .or_else(|_| joined.strip_prefix(&self.canonical_root))
                .map_err(|_| {
                    PluginError::permission_denied(
                        "PLG_PATH_ESCAPE",
                        format!("{action}: path outside workspace root"),
                    )
                    .with_target(trimmed)
                })?;
            stripped.to_string_lossy().replace('\\', "/")
        } else {
            let mut parts = Vec::new();
            for comp in candidate.components() {
                match comp {
                    Component::Normal(s) => parts.push(s.to_string_lossy().to_string()),
                    Component::CurDir => {}
                    _ => {
                        return Err(PluginError::permission_denied(
                            "PLG_PATH_ESCAPE",
                            format!("{action}: invalid path segment"),
                        )
                        .with_target(trimmed));
                    }
                }
            }
            parts.join("/")
        };

        if rel_str.is_empty() {
            return Err(PluginError::permission_denied(
                "PLG_PATH_ESCAPE",
                format!("{action}: workspace root itself is not a valid plugin target"),
            )
            .with_target(trimmed));
        }

        Ok((joined, rel_str))
    }

    /// Authorizes and reads a workspace file under declared `fs_read` globs.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0844` or `E0845`) and records a `permission_denied` audit event on denial.
    pub fn fs_read(&mut self, raw_path: &str) -> Result<Vec<u8>, PluginError> {
        self.charge_host_call("host_fs_read", raw_path)?;

        let (full_path, rel) = match self.resolve_contained_path(raw_path, "host_fs_read", false) {
            Ok(v) => v,
            Err(err) => {
                self.record_denial("host_fs_read", raw_path, &err);
                return Err(err);
            }
        };

        // Unconditionally block secret/key files even if globs are overly broad (Threat T6).
        if is_secret_file_path(&rel) {
            let err = PluginError::permission_denied(
                "PLG_SECRET_BLOCKED",
                "secret/key file read unconditionally blocked (`SECURITY_MODEL.md` T6)",
            )
            .with_target("[REDACTED]");
            self.record_denial("host_fs_read", "[REDACTED]", &err);
            return Err(err);
        }

        // Deny-by-default glob match.
        let allowed = self
            .manifest
            .permissions
            .fs_read
            .iter()
            .any(|g| matches_glob(g, &rel));
        if !allowed {
            let err = PluginError::permission_denied(
                "PLG_PERMISSION_DENIED",
                format!("undeclared `fs_read` path `{rel}` denied by capability broker"),
            )
            .with_target(&rel);
            self.record_denial("host_fs_read", &rel, &err);
            return Err(err);
        }

        // Canonicalize existing file and confirm it stayed inside canonical root.
        let canon = std::fs::canonicalize(&full_path).map_err(|_| {
            let err = PluginError::permission_denied(
                "PLG_PERMISSION_DENIED",
                format!("requested `fs_read` path `{rel}` does not exist"),
            )
            .with_target(&rel);
            self.record_denial("host_fs_read", &rel, &err);
            err
        })?;
        if !canon.starts_with(&self.canonical_root) {
            let err = PluginError::permission_denied(
                "PLG_SYMLINK_ESCAPE",
                format!("canonicalized `fs_read` path `{rel}` escapes workspace root"),
            )
            .with_target(&rel);
            self.record_denial("host_fs_read", &rel, &err);
            return Err(err);
        }

        let bytes = std::fs::read(&canon).map_err(|e| {
            let err = PluginError::permission_denied(
                "PLG_PERMISSION_DENIED",
                format!("cannot read `{rel}`: {e}"),
            )
            .with_target(&rel);
            self.record_denial("host_fs_read", &rel, &err);
            err
        })?;
        if let Err(err) = self.budget.charge_output_bytes(bytes.len()) {
            self.record_denial("host_fs_read", &rel, &err);
            return Err(err);
        }
        self.record_allowed("host_fs_read", &rel, "allowed");
        Ok(bytes)
    }

    /// Authorizes and writes generated output bytes strictly inside declared `fs_write` globs.
    ///
    /// Plugins MUST NEVER overwrite user `.nx` source files directly (`PLUGIN_SECURITY.md §2.3.3–§2.3.4`).
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0844` or `E0845`) and records a `permission_denied` audit event on denial.
    pub fn fs_write(&mut self, raw_path: &str, data: &[u8]) -> Result<(), PluginError> {
        self.charge_host_call("host_fs_write", raw_path)?;

        let (full_path, rel) = match self.resolve_contained_path(raw_path, "host_fs_write", true) {
            Ok(v) => v,
            Err(err) => {
                self.record_denial("host_fs_write", raw_path, &err);
                return Err(err);
            }
        };

        if is_secret_file_path(&rel) {
            let err = PluginError::permission_denied(
                "PLG_SECRET_BLOCKED",
                "writing secret/key files is unconditionally forbidden (`SECURITY_MODEL.md` T6)",
            )
            .with_target("[REDACTED]");
            self.record_denial("host_fs_write", "[REDACTED]", &err);
            return Err(err);
        }

        if is_forbidden_direct_write_path(&rel) {
            let err = PluginError::permission_denied(
                "PLG_PERMISSION_DENIED",
                format!(
                    "direct plugin write to `{rel}` is forbidden (plugins must never overwrite `.nx` source, manifest, lockfile, or `.nexa/` directly; use structured patch proposals — `PLUGIN_SECURITY.md §2.3.3–§2.3.4`)"
                ),
            )
            .with_target(&rel);
            self.record_denial("host_fs_write", &rel, &err);
            return Err(err);
        }

        let allowed = self
            .manifest
            .permissions
            .fs_write
            .iter()
            .any(|g| matches_glob(g, &rel));
        if !allowed {
            let err = PluginError::permission_denied(
                "PLG_PERMISSION_DENIED",
                format!("undeclared `fs_write` target `{rel}` denied by capability broker"),
            )
            .with_target(&rel);
            self.record_denial("host_fs_write", &rel, &err);
            return Err(err);
        }

        if let Some(parent) = full_path.parent() {
            // Verify existing ancestor inside workspace root and reject symlink escape.
            let mut ancestor = parent;
            while !ancestor.exists() {
                if let Some(p) = ancestor.parent() {
                    ancestor = p;
                } else {
                    break;
                }
            }
            let canon_anc = std::fs::canonicalize(ancestor).map_err(|_| {
                let err = PluginError::permission_denied(
                    "PLG_SYMLINK_ESCAPE",
                    "cannot canonicalize `fs_write` parent directory",
                )
                .with_target(&rel);
                self.record_denial("host_fs_write", &rel, &err);
                err
            })?;
            if !canon_anc.starts_with(&self.canonical_root) {
                let err = PluginError::permission_denied(
                    "PLG_SYMLINK_ESCAPE",
                    "`fs_write` parent directory escapes workspace root",
                )
                .with_target(&rel);
                self.record_denial("host_fs_write", &rel, &err);
                return Err(err);
            }
            std::fs::create_dir_all(parent).map_err(|e| {
                let err = PluginError::permission_denied(
                    "PLG_PERMISSION_DENIED",
                    format!("cannot create output directory for `{rel}`: {e}"),
                )
                .with_target(&rel);
                self.record_denial("host_fs_write", &rel, &err);
                err
            })?;
            let canon_new_parent = std::fs::canonicalize(parent).map_err(|_| {
                let err = PluginError::permission_denied(
                    "PLG_SYMLINK_ESCAPE",
                    "cannot verify created output directory",
                )
                .with_target(&rel);
                self.record_denial("host_fs_write", &rel, &err);
                err
            })?;
            if !canon_new_parent.starts_with(&self.canonical_root) {
                let err = PluginError::permission_denied(
                    "PLG_SYMLINK_ESCAPE",
                    "`fs_write` output directory escapes workspace root",
                )
                .with_target(&rel);
                self.record_denial("host_fs_write", &rel, &err);
                return Err(err);
            }
        }

        std::fs::write(&full_path, data).map_err(|e| {
            let err = PluginError::permission_denied(
                "PLG_PERMISSION_DENIED",
                format!("cannot write `{rel}`: {e}"),
            )
            .with_target(&rel);
            self.record_denial("host_fs_write", &rel, &err);
            err
        })?;
        self.record_allowed("host_fs_write", &rel, "allowed");
        Ok(())
    }

    /// Authorizes reading an environment variable (`PLUGIN_SECURITY.md §2.3.5`, Threat T6).
    ///
    /// Always denied for `BuildExtension`; secret-matching names are unconditionally blocked
    /// and redacted as `"[REDACTED]"` in both return errors and audit records.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0844`) on denial.
    pub fn env_get(&mut self, var_name: &str) -> Result<String, PluginError> {
        let safe_name = redact_secrets(var_name);
        self.charge_host_call("host_env_get", &safe_name)?;

        if is_secret_env_name(var_name) {
            let err = PluginError::permission_denied(
                "PLG_SECRET_BLOCKED",
                "environment variable matches secret pattern and is unconditionally blocked (`SECURITY_MODEL.md` T6)",
            )
            .with_target("[REDACTED]");
            self.record_denial("host_env_get", "[REDACTED]", &err);
            return Err(err);
        }

        if self.manifest.plugin_class == PluginClass::BuildExtension
            || !self.manifest.permissions.env.iter().any(|e| e == var_name)
        {
            let err = PluginError::permission_denied(
                "PLG_PERMISSION_DENIED",
                format!("undeclared `env` access `{var_name}` denied by capability broker"),
            )
            .with_target(&safe_name);
            self.record_denial("host_env_get", &safe_name, &err);
            return Err(err);
        }

        let val = std::env::var(var_name).unwrap_or_default();
        let redacted = if is_secret_env_name(var_name) {
            "[REDACTED]".to_string()
        } else {
            redact_secrets(&val)
        };
        self.record_allowed("host_env_get", &safe_name, "allowed");
        Ok(redacted)
    }

    /// Authorizes network access to `host:port` (`PLUGIN_SECURITY.md §2.3.6`, SLSA Build L3).
    ///
    /// Always denied for `BuildExtension`. Deny-by-default for all classes. Rejects raw sockets,
    /// malformed targets, and ungranted loopback/link-local SSRF targets.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0844`, `PLG_NET_DENIED`).
    pub fn net_connect(&mut self, host_port: &str) -> Result<(), PluginError> {
        self.charge_host_call("host_net_connect", host_port)?;

        if self.manifest.plugin_class == PluginClass::BuildExtension {
            let err = PluginError::permission_denied(
                "PLG_NET_DENIED",
                "network access is unconditionally denied for build extensions (`PLUGIN_SECURITY.md §2.3.6`, SLSA Build L3)",
            )
            .with_target(host_port);
            self.record_denial("host_net_connect", host_port, &err);
            return Err(err);
        }

        let trimmed = host_port.trim();
        let lower = trimmed.to_ascii_lowercase();
        if trimmed.is_empty()
            || trimmed.contains('\0')
            || trimmed.contains("://")
            || !trimmed.contains(':')
            || lower.contains("localhost")
            || lower.starts_with("127.")
            || lower.starts_with("[::1]")
            || lower.starts_with("::1:")
            || lower.starts_with("169.254.")
            || lower.starts_with("0.0.0.0:")
        {
            let err = PluginError::permission_denied(
                "PLG_NET_DENIED",
                format!("network target `{trimmed}` denied (invalid form, raw socket, or SSRF/loopback target)"),
            )
            .with_target(trimmed);
            self.record_denial("host_net_connect", trimmed, &err);
            return Err(err);
        }

        if !self.manifest.permissions.net.iter().any(|n| n == trimmed) {
            let err = PluginError::permission_denied(
                "PLG_NET_DENIED",
                format!("undeclared network target `{trimmed}` denied by capability broker"),
            )
            .with_target(trimmed);
            self.record_denial("host_net_connect", trimmed, &err);
            return Err(err);
        }

        self.record_allowed("host_net_connect", trimmed, "allowed");
        Ok(())
    }

    /// Authorizes reading the clock (`logical` deterministic counter by default; `wall` requires explicit grant).
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0844` or `E0845`) on denial/limit violation.
    pub fn clock_now(&mut self) -> Result<i64, PluginError> {
        self.charge_host_call("host_clock", "clock")?;
        match self.manifest.permissions.clock {
            ClockPolicy::Logical => {
                let t = self.logical_clock;
                self.logical_clock += 1;
                Ok(t)
            }
            ClockPolicy::Wall => Ok(self.wall_clock_epoch as i64),
        }
    }

    /// Authorizes generating a pseudorandom `u32` (`seeded` deterministic PRNG by default; `os` denied unless explicitly granted).
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0844` or `E0845`) on denial/limit violation.
    pub fn random_u32(&mut self) -> Result<u32, PluginError> {
        self.charge_host_call("host_random", "random")?;
        match self.manifest.permissions.random {
            RandomPolicy::Seeded => Ok(self.rng.next_u32()),
            RandomPolicy::Os => {
                let err = PluginError::permission_denied(
                    "PLG_PERMISSION_DENIED",
                    "OS entropy capability is disabled in deterministic sandbox mode (use `random: \"seeded\"`)",
                );
                self.record_denial("host_random", "os-entropy", &err);
                Err(err)
            }
        }
    }

    /// Records emitted output bytes subject to `max_output_bytes`.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0845`, `PLG_OUTPUT_TOO_LARGE`) if output cap exceeded.
    pub fn emit_output(&mut self, bytes: &[u8]) -> Result<(), PluginError> {
        self.charge_host_call("host_emit_output", "output")?;
        if let Err(err) = self.budget.charge_output_bytes(bytes.len()) {
            self.record_denial("host_emit_output", "output", &err);
            return Err(err);
        }
        self.output_buf.extend_from_slice(bytes);
        self.record_allowed("host_emit_output", "output", "allowed");
        Ok(())
    }

    /// Records a structured diagnostic subject to `permissions.diagnostics` and `max_diagnostics`.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0844` if diagnostics undeclared, `E0845` `PLG_DIAGNOSTIC_LIMIT` on cap).
    pub fn emit_diagnostic(&mut self, message: &str) -> Result<(), PluginError> {
        let safe = redact_secrets(message);
        self.charge_host_call("host_emit_diag", "diagnostic")?;
        if !self.manifest.permissions.diagnostics {
            let err = PluginError::permission_denied(
                "PLG_PERMISSION_DENIED",
                "plugin attempted to emit diagnostic without `permissions.diagnostics: true`",
            );
            self.record_denial("host_emit_diag", "diagnostic", &err);
            return Err(err);
        }
        if let Err(err) = self.budget.charge_diagnostic() {
            self.record_denial("host_emit_diag", "diagnostic", &err);
            return Err(err);
        }
        self.diagnostics.push(safe);
        Ok(())
    }

    /// Validates a structured `nexa.semantic_edit.op/v1` patch proposal submitted by a plugin
    /// (`PLUGIN_SECURITY.md §2.3.4`, Residual Risk #6: confused-deputy defense).
    ///
    /// - Denied (`E0844`, `PLG_PATCH_DENIED`) unless `permissions.propose_patch == true` (never allowed on build extensions).
    /// - Hard-rejects direct `apply: true` — plugins can ONLY propose, never apply!
    /// - Hard-blocks `T3` security-sensitive operations (`unsafe`, `extern`, `crypto`, `auth`, `payments`, `persistence`, `concurrency`).
    /// - Hard-blocks `ADR-0034` Core ownership fences (`State<...>`, `Shared`, `Mutex`, `RefCell`, `LocalCell`, `Box`, UI `component`).
    /// - Enforces strict JSON depth `<= 64` and duplicate-key rejection (Threat T7).
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0844` or `E0845`).
    pub fn propose_patch(
        &mut self,
        proposal_json: &str,
    ) -> Result<ValidatedPatchProposal, PluginError> {
        self.charge_host_call("host_patch_propose", "patch_proposal")?;

        if self.manifest.plugin_class == PluginClass::BuildExtension
            || !self.manifest.permissions.propose_patch
        {
            let err = PluginError::permission_denied(
                "PLG_PATCH_DENIED",
                "plugin is not permitted to propose patches (`propose_patch: false` or build-extension class)",
            );
            self.record_denial("host_patch_propose", "patch_proposal", &err);
            return Err(err);
        }

        let max_depth = self
            .manifest
            .limits
            .max_payload_depth
            .min(HARD_MAX_PAYLOAD_DEPTH);
        let parsed = match parse_json_strict(proposal_json, max_depth) {
            Ok(v) => v,
            Err(err) => {
                self.record_denial("host_patch_propose", "patch_proposal", &err);
                return Err(err);
            }
        };
        let Some(obj) = parsed.as_obj() else {
            let err = PluginError::policy_blocked(
                "PLG_INVALID_PAYLOAD",
                "patch proposal must be a JSON object (`nexa.semantic_edit.op/v1`)",
            );
            self.record_denial("host_patch_propose", "patch_proposal", &err);
            return Err(err);
        };

        // Reject direct apply attempts from plugins (Residual Risk #6).
        if obj.get("apply").and_then(|v| v.as_bool()) == Some(true)
            || obj.get("auto_apply").and_then(|v| v.as_bool()) == Some(true)
        {
            let err = PluginError::permission_denied(
                "PLG_PATCH_DENIED",
                "plugins CANNOT invoke direct `patch/apply` or bypass user approval (`PLUGIN_SECURITY.md §2.3.4`, Residual Risk #6)",
            );
            self.record_denial("host_patch_propose", "patch_proposal", &err);
            return Err(err);
        }

        let schema = obj
            .get("schema")
            .and_then(|v| v.as_str())
            .unwrap_or("nexa.semantic_edit.op/v1")
            .to_string();
        if schema != "nexa.semantic_edit.op/v1" {
            let err = PluginError::policy_blocked(
                "PLG_INVALID_PAYLOAD",
                format!(
                    "unsupported patch proposal schema `{schema}` (expected `nexa.semantic_edit.op/v1`)"
                ),
            );
            self.record_denial("host_patch_propose", "patch_proposal", &err);
            return Err(err);
        }

        let target_path = obj
            .get("path")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let op = obj
            .get("op")
            .or_else(|| obj.get("operation"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let payload_str = obj.get("payload").and_then(|v| v.as_str()).unwrap_or("");

        if !ALLOWED_SEMANTIC_EDIT_OPS.contains(&op.as_str()) {
            let err = PluginError::permission_denied(
                "PLG_PATCH_DENIED",
                format!("unsupported semantic edit operation `{op}` in plugin patch proposal"),
            )
            .with_target(&target_path);
            self.record_denial("host_patch_propose", &target_path, &err);
            return Err(err);
        }

        // Reject escaping paths in patch proposals.
        if target_path.is_empty()
            || target_path.starts_with('/')
            || target_path.split(['/', '\\']).any(|s| s == "..")
        {
            let err = PluginError::permission_denied(
                "PLG_PATH_ESCAPE",
                format!("patch proposal target path `{target_path}` escapes workspace root"),
            )
            .with_target(&target_path);
            self.record_denial("host_patch_propose", &target_path, &err);
            return Err(err);
        }

        // Enforce ADR-0009 T3 hard-block on security-sensitive operations & constructs.
        let combined_lower = format!("{target_path} {op} {payload_str}").to_ascii_lowercase();
        const T3_MARKERS: &[&str] = &[
            "unsafe",
            "extern \"c\"",
            "#[repr(c)]",
            "rawpointer",
            "auth",
            "password",
            "crypto",
            "payment",
            "persist",
            "concurrency",
            "nidl",
        ];
        if op == "apply_structured_patch" && T3_MARKERS.iter().any(|m| combined_lower.contains(m)) {
            let err = PluginError::permission_denied(
                "PLG_PATCH_DENIED",
                "T3 security-sensitive edit proposals are hard-blocked (`ADR-0009`)",
            )
            .with_target(&target_path);
            self.record_denial("host_patch_propose", &target_path, &err);
            return Err(err);
        }

        // Enforce ADR-0034 Core ownership fences (`State<`, `Shared`, `Mutex`, `RefCell`, `LocalCell`, `Box`, `component`).
        const ADR0034_MARKERS: &[&str] = &[
            "state<",
            "shared<",
            "localshared",
            "mutex",
            "refcell",
            "localcell",
            "box<",
            "component ",
            "view {",
        ];
        if ADR0034_MARKERS.iter().any(|m| combined_lower.contains(m)) {
            let err = PluginError::permission_denied(
                "PLG_PATCH_DENIED",
                "patch proposal touches ADR-0034 Core ownership/UI safety fence (`AGT_CORE_WRITE_GATED`)",
            )
            .with_target(&target_path);
            self.record_denial("host_patch_propose", &target_path, &err);
            return Err(err);
        }

        let plan_id = format!("plg-plan-{:05}", self.proposals.len() + 1);
        let proposal = ValidatedPatchProposal {
            schema,
            plan_id,
            plugin_id: self.manifest.id.clone(),
            target_path: target_path.clone(),
            op,
            tier: "T2".to_string(),
            adr0034_status: "approval_required".to_string(),
            auto_applied: false,
            requires_user_approval: true,
        };
        self.proposals.push(proposal.clone());
        self.record_allowed("host_patch_propose", &target_path, "proposed");
        Ok(proposal)
    }

    /// Allows deterministic testing of a slow / wall-hanging host call against the live invocation deadline.
    ///
    /// Sleeps in bounded 2 ms increments and checks `Instant::now() >= deadline` so wall-clock
    /// epoch timeout (`PLG_TIMEOUT`, `E0845`) is genuinely enforced without crashing or hanging host.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0845`, `PLG_TIMEOUT`) once the invocation deadline elapses.
    pub fn slow_host_probe(&mut self, requested_ms: u64) -> Result<(), PluginError> {
        self.charge_host_call("host_slow_probe", "wall_timeout_probe")?;
        let capped = requested_ms.min(200);
        let start = Instant::now();
        loop {
            if let Err(err) = self.budget.check_wall_deadline(Instant::now()) {
                self.record_denial("host_slow_probe", "wall_timeout_probe", &err);
                return Err(err);
            }
            if start.elapsed().as_millis() >= u128::from(capped) {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    /// Consumes `n` host calls without doing I/O (useful for host-call amplification negative tests).
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0845`, `PLG_HOST_CALL_LIMIT` or `PLG_TIMEOUT`).
    pub fn host_echo(&mut self, val: i32) -> Result<i32, PluginError> {
        self.charge_host_call("host_echo", "echo")?;
        Ok(val.wrapping_add(1))
    }
}

/// Formats a human-readable permission summary line.
#[must_use]
pub fn format_permissions_brief(perms: &crate::manifest::PluginPermissions) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "fs_read={} fs_write={} net={} env={} clock={} random={} diag={} patch={}",
        perms.fs_read.len(),
        perms.fs_write.len(),
        perms.net.len(),
        perms.env.len(),
        perms.clock.as_str(),
        perms.random.as_str(),
        perms.diagnostics,
        perms.propose_patch,
    );
    out
}
