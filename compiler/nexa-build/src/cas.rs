//! Content-addressed store (CAS) and build cache index (`ADR-0010`).
//!
//! Layout under the cache root (`$NEXA_CACHE_DIR`, else
//! `$XDG_CACHE_HOME/nexa`, else `~/.cache/nexa`):
//!
//! ```text
//! cas/objects/<aa>/<sha256-hex>     immutable content blobs
//! cas/entries/<cache-key>.json      build cache entry (output digests)
//! ```
//!
//! Writes are atomic (temp file + rename). The store is stateless: no daemon,
//! no locking beyond atomic renames; concurrent writers race benignly because
//! identical content produces identical paths.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use nexa_codegen::sha256::{self, Sha256};

use crate::codes;
use crate::manifest::BuildError;

/// Resolved locations for the global cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachePaths {
    /// Cache root directory.
    pub root: PathBuf,
    /// CAS object directory.
    pub objects: PathBuf,
    /// Build cache entry directory.
    pub entries: PathBuf,
}

impl CachePaths {
    /// Resolves the cache root from the environment, without creating it.
    ///
    /// Precedence: `NEXA_CACHE_DIR` → `XDG_CACHE_HOME/nexa` →
    /// `HOME/.cache/nexa` → system temp dir fallback.
    #[must_use]
    pub fn discover() -> Self {
        let root = if let Some(dir) = std::env::var_os("NEXA_CACHE_DIR").filter(|v| !v.is_empty()) {
            PathBuf::from(dir)
        } else if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
            PathBuf::from(xdg).join("nexa")
        } else if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            PathBuf::from(home).join(".cache").join("nexa")
        } else {
            std::env::temp_dir().join("nexa-cache")
        };
        Self::at(root)
    }

    /// Fixed cache layout rooted at `root` (used by tests).
    #[must_use]
    pub fn at(root: PathBuf) -> Self {
        let objects = root.join("cas").join("objects");
        let entries = root.join("cas").join("entries");
        Self {
            root,
            objects,
            entries,
        }
    }

    /// Object path for a SHA-256 hex digest.
    #[must_use]
    pub fn object_path(&self, hex_digest: &str) -> PathBuf {
        let shard = hex_digest.get(..2).unwrap_or("00");
        self.objects.join(shard).join(hex_digest)
    }

    /// Entry path for a cache key.
    #[must_use]
    pub fn entry_path(&self, key: &str) -> PathBuf {
        self.entries.join(format!("{key}.json"))
    }
}

/// Content-addressed blob store.
#[derive(Clone, Debug)]
pub struct Cas {
    paths: CachePaths,
}

impl Cas {
    /// Opens (or lazily creates) a CAS at `paths`.
    #[must_use]
    pub fn new(paths: CachePaths) -> Self {
        Self { paths }
    }

    /// Opens the CAS at the discovered default location.
    #[must_use]
    pub fn discover() -> Self {
        Self::new(CachePaths::discover())
    }

    /// Cache layout paths.
    #[must_use]
    pub fn paths(&self) -> &CachePaths {
        &self.paths
    }

    /// Stores `bytes` and returns their SHA-256 hex digest.
    ///
    /// Existing identical objects are left untouched.
    ///
    /// # Errors
    /// Returns `E0832` when the cache directory cannot be created or written.
    pub fn store(&self, bytes: &[u8]) -> Result<String, BuildError> {
        let digest = sha256::hex(bytes);
        let path = self.paths.object_path(&digest);
        if path.is_file() {
            return Ok(digest);
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                BuildError::plain(
                    codes::E0832,
                    format!("cannot create cache directory `{}`: {e}", parent.display()),
                    Some(parent),
                )
            })?;
        }
        write_atomic(&path, bytes).map_err(|e| {
            BuildError::plain(
                codes::E0832,
                format!("cannot write cache object `{}`: {e}", path.display()),
                Some(&path),
            )
        })?;
        Ok(digest)
    }

    /// Loads an object by digest, verifying its content hash.
    ///
    /// # Errors
    /// Returns `E0832` on I/O failure or digest mismatch (corruption).
    pub fn load(&self, digest_hex: &str) -> Result<Option<Vec<u8>>, BuildError> {
        let path = self.paths.object_path(digest_hex);
        if !path.is_file() {
            return Ok(None);
        }
        let bytes = fs::read(&path).map_err(|e| {
            BuildError::plain(
                codes::E0832,
                format!("cannot read cache object `{}`: {e}", path.display()),
                Some(&path),
            )
        })?;
        let actual = sha256::hex(&bytes);
        if actual != digest_hex {
            return Err(BuildError::plain(
                codes::E0832,
                format!(
                    "cache object `{}` is corrupt (digest mismatch)",
                    path.display()
                ),
                Some(&path),
            ));
        }
        Ok(Some(bytes))
    }

    /// Returns whether an object exists.
    #[must_use]
    pub fn contains(&self, digest_hex: &str) -> bool {
        self.paths.object_path(digest_hex).is_file()
    }

    /// Removes all cached objects and entries.
    ///
    /// # Errors
    /// Returns `E0832` when deletion fails.
    pub fn clear(&self) -> Result<(), BuildError> {
        if self.paths.root.exists() {
            fs::remove_dir_all(&self.paths.root).map_err(|e| {
                BuildError::plain(
                    codes::E0832,
                    format!(
                        "cannot remove cache directory `{}`: {e}",
                        self.paths.root.display()
                    ),
                    Some(&self.paths.root),
                )
            })?;
        }
        Ok(())
    }
}

/// One cached output artifact within a build cache entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedOutput {
    /// Logical output name (e.g. `"bin"`, `"meta"`, `"c"`, `"mir"`).
    pub name: String,
    /// SHA-256 hex digest of the artifact bytes stored in the CAS.
    pub digest: String,
    /// Size in bytes.
    pub size: u64,
}

/// A build cache entry: outputs keyed by a cache key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CacheEntry {
    /// Cache key (64 hex chars).
    pub key: String,
    /// Outputs produced for this key.
    pub outputs: Vec<CachedOutput>,
}

impl CacheEntry {
    /// Serializes the entry to deterministic JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\n");
        out.push_str(&format!("  \"key\": \"{}\",\n", self.key));
        out.push_str("  \"outputs\": [");
        for (i, output) in self.outputs.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "\n    {{ \"name\": \"{}\", \"digest\": \"{}\", \"size\": {} }}",
                escape(&output.name),
                escape(&output.digest),
                output.size
            ));
        }
        if !self.outputs.is_empty() {
            out.push_str("\n  ");
        }
        out.push_str("]\n}\n");
        out
    }

    /// Parses an entry from JSON produced by [`CacheEntry::to_json`].
    #[must_use]
    pub fn from_json(text: &str) -> Option<Self> {
        let key = json_string_field(text, "key")?;
        let mut outputs = Vec::new();
        // Parse each `{ "name": ..., "digest": ..., "size": ... }` object.
        let mut rest = text;
        while let Some(pos) = rest.find("\"name\"") {
            let slice = &rest[pos..];
            let name = json_string_field(slice, "name")?;
            let digest = json_string_field(slice, "digest")?;
            let size = json_number_field(slice, "size")?;
            outputs.push(CachedOutput { name, digest, size });
            rest = &slice[json_object_end(slice).map_or(slice.len(), |end| end + 1)..];
        }
        Some(Self { key, outputs })
    }
}

fn json_object_end(slice: &str) -> Option<usize> {
    let bytes = slice.as_bytes();
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for (i, &b) in bytes.iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn json_string_field(text: &str, field: &str) -> Option<String> {
    let needle = format!("\"{field}\"");
    let start = text.find(&needle)?;
    let after = &text[start + needle.len()..];
    let colon = after.find(':')?;
    let value = after[colon + 1..].trim_start();
    let value = value.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

fn json_number_field(text: &str, field: &str) -> Option<u64> {
    let needle = format!("\"{field}\"");
    let start = text.find(&needle)?;
    let after = &text[start + needle.len()..];
    let colon = after.find(':')?;
    let value = after[colon + 1..].trim_start();
    let digits: String = value.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

/// Build cache index: maps cache keys to cached outputs in the CAS.
#[derive(Clone, Debug)]
pub struct BuildCache {
    cas: Cas,
}

impl BuildCache {
    /// Opens a cache backed by `cas`.
    #[must_use]
    pub fn new(cas: Cas) -> Self {
        Self { cas }
    }

    /// Opens the cache at the discovered default location.
    #[must_use]
    pub fn discover() -> Self {
        Self::new(Cas::discover())
    }

    /// Underlying CAS.
    #[must_use]
    pub fn cas(&self) -> &Cas {
        &self.cas
    }

    /// Looks up an entry by key.
    #[must_use]
    pub fn lookup(&self, key: &str) -> Option<CacheEntry> {
        let path = self.cas.paths().entry_path(key);
        let text = fs::read_to_string(path).ok()?;
        let entry = CacheEntry::from_json(&text)?;
        // Every output must still exist in the CAS to count as a hit.
        if entry.outputs.iter().all(|o| self.cas.contains(&o.digest)) {
            Some(entry)
        } else {
            None
        }
    }

    /// Stores an output blob and returns its digest.
    ///
    /// # Errors
    /// Propagates `E0832` from CAS writes.
    pub fn store_output(&self, bytes: &[u8]) -> Result<String, BuildError> {
        self.cas.store(bytes)
    }

    /// Writes an entry index recording `outputs` for `key`.
    ///
    /// # Errors
    /// Returns `E0832` when the entry cannot be written.
    pub fn record_entry(&self, key: &str, outputs: Vec<CachedOutput>) -> Result<(), BuildError> {
        let entries_dir = &self.cas.paths().entries;
        fs::create_dir_all(entries_dir).map_err(|e| {
            BuildError::plain(
                codes::E0832,
                format!(
                    "cannot create cache entries directory `{}`: {e}",
                    entries_dir.display()
                ),
                Some(entries_dir),
            )
        })?;
        let entry = CacheEntry {
            key: key.to_string(),
            outputs,
        };
        let path = self.cas.paths().entry_path(key);
        write_atomic(&path, entry.to_json().as_bytes()).map_err(|e| {
            BuildError::plain(
                codes::E0832,
                format!("cannot write cache entry `{}`: {e}", path.display()),
                Some(&path),
            )
        })?;
        Ok(())
    }

    /// Clears the entire cache.
    ///
    /// # Errors
    /// Propagates `E0832` on deletion failure.
    pub fn clear(&self) -> Result<(), BuildError> {
        self.cas.clear()
    }
}

/// Accumulates a cache key from typed inputs (deterministic hashing with
/// length prefixes so adjacent fields cannot collide).
#[derive(Clone, Debug, Default)]
pub struct CacheKeyBuilder {
    hasher: Option<Sha256>,
}

impl CacheKeyBuilder {
    /// Starts a new key.
    #[must_use]
    pub fn new() -> Self {
        let mut hasher = Sha256::new();
        hasher.update(b"nexa-cache-key-v1\0");
        Self {
            hasher: Some(hasher),
        }
    }

    /// Feeds a named section consisting of length-prefixed parts.
    pub fn field(&mut self, name: &str, value: &str) {
        if let Some(hasher) = &mut self.hasher {
            hasher.update(name.as_bytes());
            hasher.update(b"=");
            hasher.update(&(value.len() as u64).to_le_bytes());
            hasher.update(value.as_bytes());
            hasher.update(b"\0");
        }
    }

    /// Feeds a named numeric section.
    pub fn field_u64(&mut self, name: &str, value: u64) {
        self.field(name, &value.to_string());
    }

    /// Feeds a list of values in order under one section name.
    pub fn list(&mut self, name: &str, values: &[String]) {
        self.field_u64(&format!("{name}.len"), values.len() as u64);
        for (i, value) in values.iter().enumerate() {
            self.field(&format!("{name}[{i}]"), value);
        }
    }

    /// Finishes and returns the 64-character lowercase hex key.
    #[must_use]
    pub fn finish(mut self) -> String {
        self.hasher
            .take()
            .map(Sha256::finalize_hex)
            .unwrap_or_default()
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let tmp_name = format!(
        ".{}.tmp.{}.{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("nexa"),
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let tmp = parent.join(tmp_name);
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all().ok();
    }
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempTree;

    #[test]
    fn stores_and_loads_objects_content_addressed() {
        let tree = TempTree::new("cas_store");
        let cas = Cas::new(CachePaths::at(tree.path().join("cache")));
        let digest = cas.store(b"hello nexa").unwrap();
        assert_eq!(digest, sha256::hex(b"hello nexa"));
        assert!(cas.contains(&digest));
        let loaded = cas.load(&digest).unwrap().unwrap();
        assert_eq!(loaded, b"hello nexa");
        // Same content twice → same digest, no error.
        let digest2 = cas.store(b"hello nexa").unwrap();
        assert_eq!(digest, digest2);
        // Missing object → None.
        assert!(cas.load(&"0".repeat(64)).unwrap().is_none());
        // Corrupt object → error.
        let path = cas.paths().object_path(&digest);
        fs::write(&path, b"tampered").unwrap();
        let err = cas.load(&digest).unwrap_err();
        assert_eq!(err.code, codes::E0832);
    }

    #[test]
    fn cache_entries_round_trip() {
        let tree = TempTree::new("cas_entries");
        let cache = BuildCache::new(Cas::new(CachePaths::at(tree.path().join("cache"))));
        let key = {
            let mut kb = CacheKeyBuilder::new();
            kb.field("compiler", "0.1.0");
            kb.field("target", "x86_64-unknown-linux-gnu");
            kb.list("sources", &["a.nx:111".into(), "b.nx:222".into()]);
            kb.finish()
        };
        assert_eq!(key.len(), 64);
        assert!(cache.lookup(&key).is_none());
        let d1 = cache.store_output(b"binary-bytes").unwrap();
        cache
            .record_entry(
                &key,
                vec![CachedOutput {
                    name: "bin".into(),
                    digest: d1.clone(),
                    size: 12,
                }],
            )
            .unwrap();
        let entry = cache.lookup(&key).unwrap();
        assert_eq!(entry.key, key);
        assert_eq!(entry.outputs.len(), 1);
        assert_eq!(entry.outputs[0].digest, d1);
        assert_eq!(entry.outputs[0].size, 12);
        let bytes = cache.cas().load(&d1).unwrap().unwrap();
        assert_eq!(bytes, b"binary-bytes");
        // Clear wipes everything.
        cache.clear().unwrap();
        assert!(cache.lookup(&key).is_none());
    }

    #[test]
    fn cache_key_is_sensitive_to_every_field() {
        let base = || {
            let mut kb = CacheKeyBuilder::new();
            kb.field("compiler_version_hash", "abc123");
            kb.field("backend_id", "c11");
            kb.field("target_triple", "x86_64-unknown-linux-gnu");
            kb.field("profile_flags", "release,O2,checked");
            kb.list("source_hashes", &["main.nx:aaa".into()]);
            kb.list("dep_interface_hashes", &[]);
            kb.list("nidl_hashes", &[]);
            kb.list("env_allowlist", &["SOURCE_DATE_EPOCH=0".into()]);
            kb.finish()
        };
        let a = base();
        let b = base();
        assert_eq!(a, b);
        let mut kb = CacheKeyBuilder::new();
        kb.field("compiler_version_hash", "abc124");
        kb.field("backend_id", "c11");
        kb.field("target_triple", "x86_64-unknown-linux-gnu");
        kb.field("profile_flags", "release,O2,checked");
        kb.list("source_hashes", &["main.nx:aaa".into()]);
        kb.list("dep_interface_hashes", &[]);
        kb.list("nidl_hashes", &[]);
        kb.list("env_allowlist", &["SOURCE_DATE_EPOCH=0".into()]);
        assert_ne!(a, kb.finish());
        // Field boundary cannot collide (`a` + `bc` vs `ab` + `c`).
        let mut k1 = CacheKeyBuilder::new();
        k1.field("x", "a");
        k1.field("y", "bc");
        let mut k2 = CacheKeyBuilder::new();
        k2.field("x", "ab");
        k2.field("y", "c");
        assert_ne!(k1.finish(), k2.finish());
    }
}
