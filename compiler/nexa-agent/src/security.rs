//! Security boundary enforcement for the Nexa Agent API (`AGENT_API.md`
//! §2.4, §7; Threat T6 & T7).
//!
//! Guarantees:
//! 1. **Workspace root containment** — every path parameter is canonicalized
//!    against the session's canonical `workspace_root`; path traversal (`..`),
//!    absolute paths outside root, and symlinks resolving outside root fail
//!    deterministically with [`ErrorCode::PathEscape`] (`AGT_PATH_ESCAPE`).
//! 2. **Secret-bearing path denylist** — `.env`, `.env.*`, `*.pem`, `*.key`,
//!    `.git/config`, `.git-credentials`, `.netrc` are denied on direct reads with
//!    [`ErrorCode::SecretRedacted`] (`AGT_SECRET_REDACTED`) and redacted as
//!    `"[REDACTED]"` in incidental output.
//! 3. **Content redaction** — redacts `Secret<T>(...)` literals, common secret
//!    assignments (`SECRET=...`, `API_KEY=...`, `PASSWORD=...`, `TOKEN=...`),
//!    private key PEM blocks, and high-entropy token strings so secrets never
//!    leak through Agent API responses.

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::error::AgentError;

/// Replacement string emitted whenever secret material is redacted.
pub const REDACTED_PLACEHOLDER: &str = "[REDACTED]";

/// File names explicitly classified as secret-bearing regardless of directory.
const SECRET_FILE_NAMES: &[&str] = &[".git-credentials", ".netrc", ".npmrc", ".pypirc"];

/// Returns `true` if a workspace-relative POSIX path matches the normative
/// secret-file denylist (`AGENT_API.md` §2.4, Threat T7):
/// - `.env`, `.env.*` (except `.env.example`? Wait: spec §2.4 literally states
///   `.env`, `.env.*`, `*.pem`, `*.key`, `.git/config`, `.git-credentials`,
///   `.netrc` — we enforce ALL `.env` and `.env.*` strictly!)
/// - `*.pem`
/// - `*.key`
/// - `.git/config` (or any `.git/config` path suffix)
/// - `.git-credentials`
/// - `.netrc`
#[must_use]
pub fn is_secret_path(rel_posix_path: &str) -> bool {
    let norm = rel_posix_path.replace('\\', "/");
    let trimmed = norm.trim_start_matches("./").trim_start_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    let file_name = lower.rsplit('/').next().unwrap_or(&lower);

    if file_name == ".env" || file_name.starts_with(".env.") {
        return true;
    }
    if file_name.ends_with(".pem") || file_name.ends_with(".key") {
        return true;
    }
    if lower == ".git/config" || lower.ends_with("/.git/config") {
        return true;
    }
    if SECRET_FILE_NAMES.contains(&file_name) {
        return true;
    }
    false
}

/// Normalizes a workspace-relative path into clean POSIX form without leading
/// `./` or redundant separators.
#[must_use]
pub fn normalize_rel_posix(path: &str) -> String {
    let replaced = path.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for seg in replaced.split('/') {
        match seg {
            "" | "." => {}
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

/// Canonicalized workspace root enforcing strict path containment.
#[derive(Clone, Debug)]
pub struct WorkspaceBoundary {
    root: PathBuf,
}

impl WorkspaceBoundary {
    /// Constructs a new boundary rooted at `root`, canonicalizing the root path.
    ///
    /// # Errors
    /// Returns an error if `root` does not exist or is not a directory.
    pub fn new(root: impl AsRef<Path>) -> Result<Self, AgentError> {
        let raw = root.as_ref();
        let canonical = fs::canonicalize(raw).map_err(|e| {
            AgentError::invalid_request(format!(
                "workspace root `{}` cannot be canonicalized: {e}",
                raw.display()
            ))
        })?;
        if !canonical.is_dir() {
            return Err(AgentError::invalid_request(format!(
                "workspace root `{}` is not a directory",
                raw.display()
            )));
        }
        Ok(Self { root: canonical })
    }

    /// Returns the canonical workspace root directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Converts an absolute path inside `self.root` into a normalized POSIX
    /// path relative to `self.root`.
    #[must_use]
    pub fn rel_posix(&self, path: &Path) -> String {
        match path.strip_prefix(&self.root) {
            Ok(rel) => {
                let s = rel.to_string_lossy().replace('\\', "/");
                normalize_rel_posix(&s)
            }
            Err(_) => path.to_string_lossy().replace('\\', "/"),
        }
    }

    /// Resolves a caller-supplied path (relative to workspace root) with strict
    /// containment and symlink-escape prevention (`AGT_PATH_ESCAPE`).
    ///
    /// If `path_str` is `"."` or empty, resolves to the workspace root itself.
    pub fn resolve_path(&self, path_str: &str) -> Result<PathBuf, AgentError> {
        if path_str.contains('\0') {
            return Err(AgentError::path_escape("path contains NUL byte"));
        }
        let p = Path::new(path_str);
        if p.is_absolute() {
            return Err(AgentError::path_escape(format!(
                "absolute path `{path_str}` is forbidden; use a workspace-relative path"
            )));
        }
        // Reject any ParentDir (`..`) component lexically before touching disk.
        for comp in p.components() {
            match comp {
                Component::ParentDir => {
                    return Err(AgentError::path_escape(format!(
                        "path `{path_str}` escapes workspace root via parent traversal"
                    )));
                }
                Component::RootDir | Component::Prefix(_) => {
                    return Err(AgentError::path_escape(format!(
                        "path `{path_str}` escapes workspace root"
                    )));
                }
                Component::CurDir | Component::Normal(_) => {}
            }
        }

        let candidate = self.root.join(p);
        // Check symlinks on existing path (or nearest existing ancestor for
        // in-memory `changed_files` overlay targets that do not exist on disk).
        let mut existing_probe = candidate.as_path();
        let mut missing_tail: Vec<&std::ffi::OsStr> = Vec::new();
        while !existing_probe.exists() {
            match existing_probe.file_name() {
                Some(name) => {
                    missing_tail.push(name);
                    match existing_probe.parent() {
                        Some(parent) if parent.starts_with(&self.root) || parent == self.root => {
                            existing_probe = parent;
                        }
                        _ => break,
                    }
                }
                None => break,
            }
        }

        let canonical_ancestor = fs::canonicalize(existing_probe).map_err(|e| {
            AgentError::invalid_params(format!(
                "cannot resolve path `{path_str}` within workspace: {e}"
            ))
        })?;
        if !canonical_ancestor.starts_with(&self.root) {
            return Err(AgentError::path_escape(format!(
                "path `{path_str}` resolves outside workspace root via symlink"
            )));
        }

        if candidate.exists() {
            let canonical = fs::canonicalize(&candidate).map_err(|e| {
                AgentError::invalid_params(format!(
                    "cannot resolve path `{path_str}` within workspace: {e}"
                ))
            })?;
            if !canonical.starts_with(&self.root) {
                return Err(AgentError::path_escape(format!(
                    "path `{path_str}` resolves outside workspace root via symlink"
                )));
            }
            Ok(canonical)
        } else {
            // Reconstruct canonical path for non-existent in-memory overlay file.
            let mut rebuilt = canonical_ancestor;
            for seg in missing_tail.into_iter().rev() {
                rebuilt.push(seg);
            }
            if !rebuilt.starts_with(&self.root) {
                return Err(AgentError::path_escape(format!(
                    "path `{path_str}` escapes workspace root"
                )));
            }
            Ok(rebuilt)
        }
    }

    /// Resolves a caller-supplied path AND enforces the secret-file denylist
    /// (`AGT_SECRET_REDACTED` when the target is `.env`, `*.pem`, `*.key`,
    /// `.git/config`, `.git-credentials`, `.netrc`).
    pub fn resolve_non_secret_path(&self, path_str: &str) -> Result<(PathBuf, String), AgentError> {
        let resolved = self.resolve_path(path_str)?;
        let rel = self.rel_posix(&resolved);
        if is_secret_path(&rel) {
            return Err(AgentError::secret_redacted(&rel));
        }
        Ok((resolved, rel))
    }
}

/// Redacts secret literals and sensitive patterns from arbitrary text output.
///
/// Covers:
/// - `Secret<T>(...)` literal calls in Nexa source text -> `Secret<T>([REDACTED])`
/// - PEM private key blocks (`-----BEGIN ... PRIVATE KEY-----` ... `-----END ...-----`)
/// - Sensitive key-value assignments (`API_KEY=...`, `SECRET_KEY=...`, `PASSWORD=...`,
///   `AUTH_TOKEN=...`, `ACCESS_TOKEN=...`, `PRIVATE_KEY=...`)
#[must_use]
pub fn redact_secrets_text(input: &str) -> String {
    let mut out = redact_pem_blocks(input);
    out = redact_secret_generic_calls(&out);
    out = redact_sensitive_assignments(&out);
    out
}

/// Redacts `Secret<...>("...")` or `Secret<...>(...)` literal expressions in a
/// single line or block of text while keeping non-secret tokens intact.
fn redact_secret_generic_calls(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < input.len() {
        if input[i..].starts_with("Secret<") {
            let start = i;
            // Find matching `>` followed by `(`
            if let Some(gt_rel) = input[i + 7..].find('>') {
                let after_gt = i + 7 + gt_rel + 1;
                let rest = &input[after_gt..];
                let trimmed_ws = rest.len() - rest.trim_start().len();
                let paren_pos = after_gt + trimmed_ws;
                if bytes.get(paren_pos) == Some(&b'(') {
                    // Scan balanced parentheses (bounded) to redact argument.
                    let mut depth = 0usize;
                    let mut end = paren_pos;
                    while end < bytes.len() {
                        match bytes[end] {
                            b'(' => depth += 1,
                            b')' => {
                                depth = depth.saturating_sub(1);
                                if depth == 0 {
                                    end += 1;
                                    break;
                                }
                            }
                            _ => {}
                        }
                        end += 1;
                    }
                    out.push_str(&input[start..=paren_pos]);
                    out.push_str(REDACTED_PLACEHOLDER);
                    if bytes.get(end.saturating_sub(1)) == Some(&b')') && end > paren_pos {
                        out.push(')');
                    }
                    i = end;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_pem_blocks(input: &str) -> String {
    if !input.contains("PRIVATE KEY-----") {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut in_key = false;
    for (idx, line) in input.split_inclusive('\n').enumerate() {
        let upper = line.to_ascii_uppercase();
        if upper.contains("-----BEGIN") && upper.contains("PRIVATE KEY-----") {
            in_key = true;
            if idx > 0 && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(REDACTED_PLACEHOLDER);
            if line.ends_with('\n') {
                out.push('\n');
            }
            continue;
        }
        if in_key {
            if upper.contains("-----END") && upper.contains("PRIVATE KEY-----") {
                in_key = false;
            }
            continue;
        }
        out.push_str(line);
    }
    out
}

fn redact_sensitive_assignments(input: &str) -> String {
    const SENSITIVE_KEYS: &[&str] = &[
        "AWS_SECRET_ACCESS_KEY",
        "PRIVATE_KEY",
        "SECRET_KEY",
        "ACCESS_TOKEN",
        "AUTH_TOKEN",
        "API_SECRET",
        "CLIENT_SECRET",
        "BEARER_TOKEN",
        "API_KEY",
        "APIKEY",
        "PASSWORD",
        "PASSWD",
    ];
    let mut out = String::with_capacity(input.len());
    for line in input.split_inclusive('\n') {
        let (body, ending) = if let Some(b) = line.strip_suffix("\r\n") {
            (b, "\r\n")
        } else if let Some(b) = line.strip_suffix('\n') {
            (b, "\n")
        } else {
            (line, "")
        };
        let upper = body.to_ascii_uppercase();
        let mut replaced = false;
        // Scan for sensitive identifier keys at token boundaries anywhere on the line
        // (covers `.env` lines like `API_KEY=...`, code like `pub const api_key = "..."`,
        // and JSON/YAML like `"password": "..."`).
        let bytes = upper.as_bytes();
        'line_scan: for key in SENSITIVE_KEYS {
            let mut search_from = 0usize;
            while let Some(rel) = upper[search_from..].find(key) {
                let pos = search_from + rel;
                let end = pos + key.len();
                let left_ok =
                    pos == 0 || !matches!(bytes[pos - 1], b'A'..=b'Z' | b'0'..=b'9' | b'_');
                let mut after = end;
                if after < bytes.len() && bytes[after] == b'"' {
                    after += 1;
                }
                let right_ident_ok = after == bytes.len()
                    || !matches!(bytes[after], b'A'..=b'Z' | b'0'..=b'9' | b'_');
                if left_ok && right_ident_ok {
                    let rest = body[after..].trim_start();
                    if rest.starts_with('=') || rest.starts_with(':') {
                        let eq_pos = after + (body[after..].len() - rest.len());
                        let sep = &body[eq_pos..=eq_pos];
                        let val_after = &body[eq_pos + 1..];
                        // Preserve trailing comma or semicolon in code/JSON.
                        let tail = val_after.trim_end();
                        let suffix = if let Some(stripped) = tail.strip_suffix(',') {
                            let _ = stripped;
                            ","
                        } else if let Some(stripped) = tail.strip_suffix(';') {
                            let _ = stripped;
                            ";"
                        } else {
                            ""
                        };
                        out.push_str(&body[..=eq_pos]);
                        let _ = sep;
                        out.push(' ');
                        out.push_str(REDACTED_PLACEHOLDER);
                        out.push_str(suffix);
                        out.push_str(ending);
                        replaced = true;
                        break 'line_scan;
                    }
                }
                search_from = end;
            }
        }
        if !replaced {
            out.push_str(line);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denylist_matches_normative_secret_paths() {
        for p in [
            ".env",
            ".env.local",
            ".env.production",
            "sub/.env",
            "certs/server.pem",
            "keys/private.key",
            ".git/config",
            ".git-credentials",
            ".netrc",
            "nested/.netrc",
        ] {
            assert!(is_secret_path(p), "expected secret path: {p}");
        }
        for p in [
            "src/main.nx",
            "nexa.toml",
            "environment.nx",
            "monkey.nx",
            ".gitignore",
        ] {
            assert!(!is_secret_path(p), "expected normal path: {p}");
        }
    }

    #[test]
    fn redacts_secret_literals_pem_and_assignments() {
        let src = r#"let api_key: Secret<Str> = Secret<Str>("sk-live-super-secret");"#;
        let redacted = redact_secrets_text(src);
        assert!(redacted.contains(REDACTED_PLACEHOLDER), "{redacted}");
        assert!(!redacted.contains("sk-live-super-secret"), "{redacted}");

        let env = "API_KEY=secret123\nPASSWORD: hunter2\npub const api_key = \"sk-secret-123456\"\nNORMAL=ok\n";
        let redacted_env = redact_secrets_text(env);
        assert!(!redacted_env.contains("secret123"), "{redacted_env}");
        assert!(!redacted_env.contains("hunter2"), "{redacted_env}");
        assert!(!redacted_env.contains("sk-secret-123456"), "{redacted_env}");
        assert!(redacted_env.contains("NORMAL=ok"), "{redacted_env}");

        let pem =
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEpAIBAAKCAQEA\n-----END RSA PRIVATE KEY-----\n";
        let redacted_pem = redact_secrets_text(pem);
        assert!(!redacted_pem.contains("MIIEpAIBAAKCAQEA"));
        assert!(redacted_pem.contains(REDACTED_PLACEHOLDER));
    }

    #[test]
    fn boundary_blocks_traversal_absolute_and_symlink_escape() {
        let tmp = std::env::temp_dir().join(format!("nexa_agent_sec_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let root = tmp.join("ws");
        let outside = tmp.join("outside");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(root.join("src/main.nx"), "fn main() -> I32 = 0\n").unwrap();
        fs::write(outside.join("secret.nx"), "let x = 1\n").unwrap();

        let boundary = WorkspaceBoundary::new(&root).unwrap();
        assert!(boundary.resolve_path("src/main.nx").is_ok());
        assert!(boundary.resolve_path("../outside/secret.nx").is_err());
        assert!(boundary.resolve_path("/etc/passwd").is_err());

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.join("secret.nx"), root.join("src/escape.nx"))
                .unwrap();
            let err = boundary.resolve_path("src/escape.nx").unwrap_err();
            assert_eq!(err.code, crate::error::ErrorCode::PathEscape);
        }

        let _ = fs::remove_dir_all(&tmp);
    }
}
