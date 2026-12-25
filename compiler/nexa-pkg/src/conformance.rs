//! Workstream 6 Local Registry Protocol Conformance Harness (`REGISTRY_SECURITY.md §13`,
//! `ADR-0044 §5`, `PHASE_11_PLAN.md`).
//!
//! # Non-Operation Boundary
//!
//! This module provides strictly local, deterministic protocol conformance fixtures:
//! - `file://` `nexa-index/v1` mirror fixtures (`LocalRegistryHarness`)
//! - Ephemeral `127.0.0.1:0` loopback-only HTTP/1.1 test server (`LocalLoopbackRegistryServer`)
//!   that explicitly refuses any non-loopback bind address (NEVER binds `0.0.0.0`, NEVER
//!   deploys a public server, NEVER registers domains, NEVER publishes real packages).

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use crate::archive::{ArchiveEntry, pack_entries_to_nxpkg};
use crate::codes::{E0806, E0848, PkgError};
use crate::registry::{
    AdvisorySeverity, AdvisoryV1, IndexRootV1, LocalFileMirror, REGISTRY_ADVISORY_SCHEMA_V1,
    REGISTRY_CONFIG_SCHEMA_V1, REGISTRY_ROOT_SCHEMA_V1, RegistryConfigV1, RegistryEntryV1,
    RegistryPermissions, SignatureConfigV1, TrustPolicy, advisory_feed_to_json,
    compute_advisories_sha256, compute_index_tree_sha256, index_root_to_json,
    registry_config_to_json, registry_entry_to_json, sha256_bytes, shard_path_for_package,
    sign_index_root_local,
};
use crate::semver::Version;

/// Normative schema identifier for local conformance suite reports.
pub const CONFORMANCE_REPORT_SCHEMA_V1: &str = "nexa.registry.conformance/v1";

/// Strictly validates a `nexa-index/v1` package name (`MODULE_SYSTEM.md §2`, `OQ-REG-02`).
///
/// Enforces flat lowercase ASCII grammar `[a-z][a-z0-9_-]{0,63}`.
/// Rejects `@org/pkg` namespaces (explicitly OPEN under `OQ-REG-02`), uppercase, traversal,
/// whitespace, and path separators.
///
/// # Errors
/// Returns [`PkgError`] (`E0806`) if `name` violates the grammar.
pub fn validate_registry_package_name(name: &str) -> Result<(), PkgError> {
    if name.is_empty() || name.len() > 64 || !name.is_ascii() {
        return Err(PkgError::new(
            E0806,
            format!("invalid registry package name `{name}`: must be 1..=64 ASCII bytes"),
        ));
    }
    if name.contains('/') || name.contains('\\') || name.contains('@') || name.contains("..") {
        return Err(PkgError::new(
            E0806,
            format!(
                "invalid registry package name `{name}`: path separators, `..`, and `@org/` prefixes are forbidden (`OQ-REG-02` remains OPEN)"
            ),
        ));
    }
    let mut chars = name.chars();
    let first = chars.next().unwrap_or('_');
    if !first.is_ascii_lowercase() {
        return Err(PkgError::new(
            E0806,
            format!(
                "invalid registry package name `{name}`: must begin with lowercase ASCII `[a-z]`"
            ),
        ));
    }
    if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-') {
        return Err(PkgError::new(
            E0806,
            format!("invalid registry package name `{name}`: only lowercase `[a-z0-9_-]` allowed"),
        ));
    }
    Ok(())
}

/// Deterministic local `file://` `nexa-index/v1` mirror fixture builder (`REGISTRY_SECURITY.md §13`).
#[derive(Clone, Debug)]
pub struct LocalRegistryHarness {
    /// Filesystem root where the local `nexa-index/v1` fixture is written.
    pub root: PathBuf,
    /// Logical registry identifier recorded in `index-root.json`.
    pub registry_id: String,
    /// Signing key identifier used for local detached signature fixtures.
    pub key_id: String,
    /// Local HMAC-SHA256 signing key material (test fixture only).
    pub key_material: String,
    /// Monotonic index sequence number.
    pub sequence: u64,
    /// Generation epoch seconds.
    pub generated_epoch: u64,
    /// Expiry epoch seconds.
    pub expires_epoch: u64,
}

impl LocalRegistryHarness {
    /// Creates a local fixture handle at `root` with deterministic defaults.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            registry_id: "local-conformance-fixture".to_string(),
            key_id: "local-conformance-key-1".to_string(),
            key_material: "local-conformance-secret-material-v1".to_string(),
            sequence: 1,
            generated_epoch: 1_798_000_000,
            expires_epoch: 1_900_000_000,
        }
    }

    /// Populates a complete, signed, valid `nexa-index/v1` local mirror fixture on disk.
    ///
    /// # Errors
    /// Returns [`PkgError`] if filesystem operations or archive packing fail.
    pub fn populate_valid_mirror(
        &self,
        pkg_name: &str,
        pkg_version: &str,
        source_files: &[(&str, &[u8])],
        yanked: bool,
        advisories: &[AdvisoryV1],
    ) -> Result<RegistryEntryV1, PkgError> {
        validate_registry_package_name(pkg_name)?;
        let _ver = Version::parse(pkg_version).map_err(|e| {
            PkgError::new(
                E0806,
                format!("invalid conformance version `{pkg_version}`: {e}"),
            )
        })?;

        fs::create_dir_all(&self.root)
            .map_err(|e| PkgError::new(E0806, format!("cannot create local fixture root: {e}")))?;
        fs::create_dir_all(self.root.join("index")).map_err(|e| {
            PkgError::new(E0806, format!("cannot create local fixture index dir: {e}"))
        })?;
        fs::create_dir_all(self.root.join("advisories")).map_err(|e| {
            PkgError::new(
                E0806,
                format!("cannot create local fixture advisories dir: {e}"),
            )
        })?;

        let entries_vec: Vec<ArchiveEntry> = source_files
            .iter()
            .map(|(p, b)| ArchiveEntry::File {
                path: (*p).to_string(),
                data: (*b).to_vec(),
                mode: 0o644,
            })
            .collect();
        let archive_bytes = pack_entries_to_nxpkg(&entries_vec)?;
        let raw_sha = sha256_bytes(&archive_bytes);
        let full_hex = crate::registry::hex_encode(&raw_sha);
        let hh = &full_hex[0..2];
        let archive_dir = self.root.join("archives").join("sha256").join(hh);
        fs::create_dir_all(&archive_dir)
            .map_err(|e| PkgError::new(E0806, format!("cannot create archive dir: {e}")))?;
        let archive_path = archive_dir.join(format!("{full_hex}.nxpkg"));
        fs::write(&archive_path, &archive_bytes)
            .map_err(|e| PkgError::new(E0806, format!("cannot write archive blob: {e}")))?;

        let mut features = BTreeMap::new();
        features.insert("default".to_string(), Vec::new());
        let entry = RegistryEntryV1 {
            schema: crate::registry::REGISTRY_ENTRY_SCHEMA_V1.to_string(),
            name: pkg_name.to_string(),
            version: pkg_version.to_string(),
            edition: "2027".to_string(),
            nexa_compat: Some(">=0.1.0, <0.3.0".to_string()),
            license: Some("Apache-2.0".to_string()),
            license_file: None,
            published_epoch: self.generated_epoch.saturating_sub(3600),
            yanked,
            yanked_reason: if yanked {
                Some("conformance yank test".to_string())
            } else {
                None
            },
            deprecated: None,
            sha256: full_hex,
            size_bytes: archive_bytes.len() as u64,
            features,
            dependencies: Vec::new(),
            permissions: RegistryPermissions::default(),
            sigstore_sha256: None,
            compat_manifest_json: None,
        };
        let shard_rel = shard_path_for_package(pkg_name);
        let shard_path = self.root.join("index").join(&shard_rel);
        if let Some(parent) = shard_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| PkgError::new(E0806, format!("cannot create index shard dir: {e}")))?;
        }
        let line = registry_entry_to_json(&entry);
        fs::write(&shard_path, format!("{line}\n"))
            .map_err(|e| PkgError::new(E0806, format!("cannot write index shard: {e}")))?;

        let adv_path = self.root.join("advisories/advisories.json");
        let adv_json = advisory_feed_to_json(advisories);
        fs::write(&adv_path, &adv_json)
            .map_err(|e| PkgError::new(E0806, format!("cannot write advisories feed: {e}")))?;

        let cfg = RegistryConfigV1 {
            schema: REGISTRY_CONFIG_SCHEMA_V1.to_string(),
            protocol: "nexa-index/v1".to_string(),
            dl: "archives/sha256/{hh}/{sha256}.nxpkg".to_string(),
            advisories: "advisories/advisories.json".to_string(),
            index_root: "index-root.json".to_string(),
            signatures: SignatureConfigV1 {
                required: true,
                root_public_keys: vec![format!("hmac-sha256:{}", self.key_id)],
                sigstore_issuer: None,
            },
        };
        fs::write(self.root.join("config.json"), registry_config_to_json(&cfg))
            .map_err(|e| PkgError::new(E0806, format!("cannot write config.json: {e}")))?;

        self.write_signed_root(advisories)?;
        Ok(entry)
    }

    /// Recomputes `index-root.json` and writes `index-root.sig.json`.
    ///
    /// # Errors
    /// Returns [`PkgError`] on I/O failure.
    pub fn write_signed_root(&self, advisories: &[AdvisoryV1]) -> Result<IndexRootV1, PkgError> {
        let tree_sha = compute_index_tree_sha256(&self.root)?;
        let adv_sha = if advisories.is_empty() {
            None
        } else {
            compute_advisories_sha256(&self.root, "advisories/advisories.json")?
        };
        let root_doc = IndexRootV1 {
            schema: REGISTRY_ROOT_SCHEMA_V1.to_string(),
            registry_id: self.registry_id.clone(),
            sequence: self.sequence,
            generated_epoch: self.generated_epoch,
            expires_epoch: self.expires_epoch,
            index_tree_sha256: tree_sha,
            advisories_sha256: adv_sha,
        };
        let root_json = index_root_to_json(&root_doc);
        let root_bytes = root_json.as_bytes();
        fs::write(self.root.join("index-root.json"), root_bytes)
            .map_err(|e| PkgError::new(E0806, format!("cannot write index-root.json: {e}")))?;
        let sig = sign_index_root_local(&self.key_id, &self.key_material, root_bytes);
        fs::write(
            self.root.join("index-root.sig.json"),
            crate::registry::detached_signature_to_json(&sig),
        )
        .map_err(|e| PkgError::new(E0806, format!("cannot write index-root.sig.json: {e}")))?;
        Ok(root_doc)
    }

    /// Builds a [`TrustPolicy`] pinned to this local fixture's signing key and timestamp.
    #[must_use]
    pub fn trust_policy(&self, now_epoch: u64) -> TrustPolicy {
        let mut pinned_keys = BTreeMap::new();
        pinned_keys.insert(self.key_id.clone(), self.key_material.clone());
        TrustPolicy {
            require_signatures: true,
            allow_unsigned_local_dev: false,
            pinned_keys,
            last_seen_sequences: BTreeMap::new(),
            now_epoch,
            check_expiry: true,
        }
    }

    /// Returns a canonical `file://...` URL pointing to `self.root`.
    #[must_use]
    pub fn file_url(&self) -> String {
        let s = self.root.to_string_lossy().replace('\\', "/");
        if s.starts_with('/') {
            format!("file://{s}")
        } else {
            format!("file:///{s}")
        }
    }
}

/// Ephemeral, loopback-only (`127.0.0.1:0`) HTTP/1.1 test server for local `nexa-index/v1`
/// protocol conformance (`REGISTRY_SECURITY.md §13`).
///
/// **Security invariant:** Binds strictly to `Ipv4Addr::LOCALHOST:0` and explicitly asserts
/// `addr.ip().is_loopback()`. It is structurally impossible for this harness to bind `0.0.0.0`
/// or serve traffic on external network interfaces.
pub struct LocalLoopbackRegistryServer {
    addr: SocketAddr,
    root: PathBuf,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for LocalLoopbackRegistryServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalLoopbackRegistryServer")
            .field("addr", &self.addr)
            .field("root", &self.root)
            .finish()
    }
}

impl LocalLoopbackRegistryServer {
    /// Starts an ephemeral `127.0.0.1:0` loopback HTTP/1.1 read-only server serving files under `root`.
    ///
    /// # Errors
    /// Returns [`PkgError`] (`E0848`) if binding `127.0.0.1:0` fails or the bound address is not loopback.
    pub fn start_loopback_only(root: impl Into<PathBuf>) -> Result<Self, PkgError> {
        let root_path = root.into();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| {
            PkgError::new(
                E0848,
                format!("cannot bind local loopback `127.0.0.1:0` conformance server: {e}"),
            )
        })?;
        let addr = listener.local_addr().map_err(|e| {
            PkgError::new(E0848, format!("cannot inspect loopback local_addr: {e}"))
        })?;
        if !addr.ip().is_loopback() {
            return Err(PkgError::new(
                E0848,
                format!("refusing non-loopback bind address `{addr}` (`REGISTRY_SECURITY.md §13`)"),
            ));
        }
        listener
            .set_nonblocking(true)
            .map_err(|e| PkgError::new(E0848, format!("cannot set loopback nonblocking: {e}")))?;

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let root_bg = root_path.clone();

        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, peer)) => {
                        if peer.ip().is_loopback() {
                            let _ = handle_loopback_client(stream, &root_bg);
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            addr,
            root: root_path,
            stop,
            handle: Some(handle),
        })
    }

    /// Bound ephemeral loopback socket address (`127.0.0.1:<port>`).
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Local loopback base URL (`http://127.0.0.1:<port>`).
    #[must_use]
    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Fetches a relative path from this ephemeral loopback server over real local TCP `127.0.0.1`.
    ///
    /// # Errors
    /// Returns [`PkgError`] (`E0848`) if connection or HTTP status is non-200.
    pub fn http_get_local(&self, rel_path: &str) -> Result<Vec<u8>, PkgError> {
        http_get_loopback(self.addr, rel_path)
    }
}

impl Drop for LocalLoopbackRegistryServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn handle_loopback_client(mut stream: TcpStream, root: &Path) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_target = parts.next().unwrap_or("/");
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
    }
    if method != "GET" {
        let _ = stream.write_all(
            b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return Ok(());
    }
    let clean = raw_target.trim_start_matches('/');
    if clean.is_empty() || clean.contains("..") || clean.contains('\0') || clean.contains('\\') {
        let _ = stream.write_all(
            b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return Ok(());
    }
    let file_path = root.join(clean);
    if let Ok(bytes) = fs::read(&file_path) {
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n",
            bytes.len()
        );
        stream.write_all(header.as_bytes())?;
        stream.write_all(&bytes)?;
    } else {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    stream.flush()
}

/// Performs a minimal read-only HTTP/1.1 `GET` strictly to a loopback `SocketAddr`.
///
/// # Errors
/// Returns [`PkgError`] (`E0848`) if `addr` is not loopback or request fails.
pub fn http_get_loopback(addr: SocketAddr, rel_path: &str) -> Result<Vec<u8>, PkgError> {
    if !addr.ip().is_loopback() {
        return Err(PkgError::new(
            E0848,
            format!("refusing non-loopback HTTP request to `{addr}` (`REGISTRY_SECURITY.md §13`)"),
        ));
    }
    let clean = rel_path.trim_start_matches('/');
    let mut stream = TcpStream::connect(addr)
        .map_err(|e| PkgError::new(E0848, format!("loopback connect failed: {e}")))?;
    let req = format!("GET /{clean} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| PkgError::new(E0848, format!("loopback write failed: {e}")))?;
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut stream, &mut buf)
        .map_err(|e| PkgError::new(E0848, format!("loopback read failed: {e}")))?;
    let split = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| PkgError::new(E0848, "malformed HTTP/1.1 response from loopback server"))?;
    let head = std::str::from_utf8(&buf[..split]).unwrap_or("");
    if !head.starts_with("HTTP/1.1 200 ") {
        return Err(PkgError::new(
            E0848,
            format!(
                "loopback HTTP GET `/{clean}` failed: `{}`",
                head.lines().next().unwrap_or("")
            ),
        ));
    }
    Ok(buf[split + 4..].to_vec())
}

/// Single named check result inside [`ConformanceReportV1`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConformanceCheckResult {
    /// Check identifier.
    pub name: String,
    /// Whether the conformance assertion passed.
    pub passed: bool,
    /// Concise detail.
    pub detail: String,
}

/// Structured report emitted by [`run_local_registry_conformance_suite`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConformanceReportV1 {
    /// Schema (`nexa.registry.conformance/v1`).
    pub schema: String,
    /// Explicit non-public invariant confirmation (`true`).
    pub loopback_only: bool,
    /// Individual check results.
    pub checks: Vec<ConformanceCheckResult>,
}

impl ConformanceReportV1 {
    /// Returns `true` if every conformance check passed.
    #[must_use]
    pub fn all_passed(&self) -> bool {
        self.checks.iter().all(|c| c.passed)
    }

    /// Serializes deterministically to canonical JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = format!(
            "{{\"loopback_only\":{},\"schema\":\"{}\",\"checks\":[",
            self.loopback_only, self.schema
        );
        for (i, c) in self.checks.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"name\":\"{}\",\"passed\":{},\"detail\":\"{}\"}}",
                c.name,
                c.passed,
                c.detail.replace('"', "\\\"")
            ));
        }
        out.push_str("]}");
        out
    }
}

/// Executes the complete W6 local registry protocol conformance suite (`REGISTRY_SECURITY.md §13`)
/// against a fresh temporary `file://` mirror and an ephemeral `127.0.0.1:0` loopback server.
///
/// Never touches external networks, never binds `0.0.0.0`, never publishes real packages.
///
/// # Errors
/// Returns [`PkgError`] (`E0848`) if temporary fixture setup fails.
pub fn run_local_registry_conformance_suite() -> Result<ConformanceReportV1, PkgError> {
    let base = std::env::temp_dir().join(format!("nexa_w6_conformance_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).map_err(|e| PkgError::new(E0848, format!("temp dir: {e}")))?;
    let root = fs::canonicalize(&base).unwrap_or(base);

    let harness = LocalRegistryHarness::new(&root);
    let sample_adv = AdvisoryV1 {
        schema: REGISTRY_ADVISORY_SCHEMA_V1.to_string(),
        advisory_id: "NXSA-2026-9001".to_string(),
        cve_id: None,
        package: "vuln_demo".to_string(),
        registry: harness.registry_id.clone(),
        affected_versions: "<1.1.0".to_string(),
        patched_versions: vec![">=1.1.0".to_string()],
        severity: AdvisorySeverity::Critical,
        summary: "synthetic local conformance advisory".to_string(),
        published_epoch: harness.generated_epoch,
        withdrawn: false,
        references: vec!["https://example.invalid/local-conformance".to_string()],
    };

    let mut checks = Vec::new();

    let valid_name = validate_registry_package_name("http_client-2").is_ok();
    let bad_ns = validate_registry_package_name("@org/pkg").is_err();
    let bad_esc = validate_registry_package_name("../escape").is_err();
    checks.push(ConformanceCheckResult {
        name: "package_name_grammar".to_string(),
        passed: valid_name && bad_ns && bad_esc,
        detail: "accepted valid flat lowercase name; rejected @org/pkg and ../escape".to_string(),
    });

    let entry = harness.populate_valid_mirror(
        "sample_pkg",
        "1.0.0",
        &[(
            "nexa.toml",
            b"[package]\nname = \"sample_pkg\"\nversion = \"1.0.0\"\n",
        )],
        false,
        std::slice::from_ref(&sample_adv),
    )?;
    let policy = harness.trust_policy(harness.generated_epoch + 100);
    let mirror = LocalFileMirror::open("local", &harness.file_url(), &root, true, &policy);
    let open_ok = mirror.is_ok();
    checks.push(ConformanceCheckResult {
        name: "file_mirror_signed_open".to_string(),
        passed: open_ok,
        detail:
            "verified config.json, signed index-root.json, tree SHA-256, and advisories SHA-256"
                .to_string(),
    });

    let server = LocalLoopbackRegistryServer::start_loopback_only(&root)?;
    let is_loopback = server.addr().ip().is_loopback();
    let cfg_bytes = server.http_get_local("config.json")?;
    let root_bytes = server.http_get_local("index-root.json")?;
    let adv_bytes = server.http_get_local("advisories/advisories.json")?;
    let hh = &entry.sha256[0..2];
    let arch_rel = format!("archives/sha256/{hh}/{}.nxpkg", entry.sha256);
    let arch_bytes = server.http_get_local(&arch_rel)?;
    let arch_sha_ok = sha256_bytes(&arch_bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
        == entry.sha256;
    checks.push(ConformanceCheckResult {
        name: "loopback_127_0_0_1_protocol_get".to_string(),
        passed: is_loopback
            && !cfg_bytes.is_empty()
            && !root_bytes.is_empty()
            && !adv_bytes.is_empty()
            && arch_sha_ok,
        detail: format!(
            "served config.json, index-root.json, advisories, and content-addressed archive on loopback `{}`",
            server.addr()
        ),
    });
    drop(server);

    let mut rb_policy = harness.trust_policy(harness.generated_epoch + 100);
    rb_policy
        .last_seen_sequences
        .insert(harness.registry_id.clone(), harness.sequence + 5);
    let rb_err = LocalFileMirror::open("local", &harness.file_url(), &root, true, &rb_policy)
        .err()
        .map(|e| e.code);
    checks.push(ConformanceCheckResult {
        name: "rollback_rejection_e0840".to_string(),
        passed: rb_err == Some(crate::codes::E0840),
        detail: format!("sequence regression rejected with {:?}", rb_err),
    });

    let exp_policy = harness.trust_policy(harness.expires_epoch + 10);
    let exp_err = LocalFileMirror::open("local", &harness.file_url(), &root, true, &exp_policy)
        .err()
        .map(|e| e.code);
    checks.push(ConformanceCheckResult {
        name: "freeze_expiry_rejection_e0840".to_string(),
        passed: exp_err == Some(crate::codes::E0840),
        detail: format!("expired index-root.json rejected with {:?}", exp_err),
    });

    let bad_sig_path = root.join("index-root.sig.json");
    let orig_sig = fs::read_to_string(&bad_sig_path).unwrap_or_default();
    fs::write(
        &bad_sig_path,
        orig_sig.replace("\"signature_hex\":\"", "\"signature_hex\":\"0000"),
    )
    .map_err(|e| PkgError::new(E0848, format!("write bad sig: {e}")))?;
    let sig_err = LocalFileMirror::open("local", &harness.file_url(), &root, true, &policy)
        .err()
        .map(|e| e.code);
    let _ = fs::write(&bad_sig_path, &orig_sig);
    checks.push(ConformanceCheckResult {
        name: "tampered_signature_rejection_e0840".to_string(),
        passed: sig_err == Some(crate::codes::E0840),
        detail: format!("tampered detached signature rejected with {:?}", sig_err),
    });

    let _ = fs::remove_dir_all(&root);

    Ok(ConformanceReportV1 {
        schema: CONFORMANCE_REPORT_SCHEMA_V1.to_string(),
        loopback_only: true,
        checks,
    })
}
