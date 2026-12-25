//! Hardened `.nxpkg` archive pack/unpack and isolated content-addressed package
//! cache (`pkg-cache/sha256/<hh>/<digest>/`, `PACKAGE_MANAGER.md §5`, `ADR-0044 §2`).
//!
//! # Security Invariants (`ADR-0010`, `ADR-0015`, `SECURITY_MODEL.md §1`)
//!
//! - **Zero code execution:** Packing, SHA-256 verification, and extraction run
//!   100% in-process in pure Rust (`#![forbid(unsafe_code)]`), never invoking
//!   compilers, shell hooks, `tar`, or build scripts.
//! - **Mandatory SHA-256 before unpack:** Archive bytes are hashed and verified
//!   against BOTH the index metadata digest AND any pinned `nexa.lock` checksum
//!   BEFORE any extraction occurs (`E0837` on mismatch).
//! - **Hardened extraction (`E0838`):** Extracts into an isolated staging
//!   directory and strictly rejects absolute paths, `..` path traversal / tar-slip,
//!   escaping symlinks or hardlinks, special files (devices, FIFOs, sockets), and
//!   decompression bombs (hard limits: `64 MiB` compressed, `256 MiB` uncompressed,
//!   `10,000` files, path depth `32`).
//! - **Honest format scope:** Pure-Rust deterministic POSIX ustar tar (`nxpkg-tar-v1`)
//!   and optional `NEXAPKG\x01` / RFC 8878 raw/RLE zstd frame header handling are
//!   implemented without linking external C FFI (`unsafe_code = "forbid"`). Full
//!   FSE/Huffman zstd compression is explicitly documented as a known limitation
//!   until a license-reviewed pure-Rust zstd codec is approved.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use nexa_codegen::sha256::Sha256;

use crate::codes::{E0837, E0838, PkgError};
use crate::registry::{hex_encode, sha256_bytes};

/// Magic prefix for framed deterministic `.nxpkg` archives.
pub const NXPKG_MAGIC: &[u8; 8] = b"NEXAPKG\x01";
/// RFC 8878 Zstandard frame magic bytes.
pub const ZSTD_MAGIC: &[u8; 4] = &[0x28, 0xb5, 0x2f, 0x8f];

/// Hard resource ceilings guarding `.nxpkg` extraction against decompression bombs
/// (`PACKAGE_MANAGER.md §5.3`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExtractionLimits {
    /// Maximum compressed archive size in bytes (default: `64 MiB`).
    pub max_compressed_bytes: usize,
    /// Maximum total extracted bytes (default: `256 MiB`).
    pub max_uncompressed_bytes: usize,
    /// Maximum number of extracted file/directory entries (default: `10,000`).
    pub max_file_count: usize,
    /// Maximum path component depth (default: `32`).
    pub max_path_depth: usize,
}

impl Default for ExtractionLimits {
    fn default() -> Self {
        Self {
            max_compressed_bytes: 64 * 1024 * 1024,
            max_uncompressed_bytes: 256 * 1024 * 1024,
            max_file_count: 10_000,
            max_path_depth: 32,
        }
    }
}

/// In-memory tar entry used when constructing deterministic `.nxpkg` archives or testing.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ArchiveEntry {
    /// Regular file with relative path, bytes, and unix mode (`0o644` / `0o755`).
    File {
        /// Normalized relative path inside package.
        path: String,
        /// Raw file bytes.
        data: Vec<u8>,
        /// Unix permission mode.
        mode: u32,
    },
    /// Directory entry.
    Dir {
        /// Normalized relative path inside package.
        path: String,
    },
    /// Symlink entry (used in adversarial security tests; extractor rejects escaping links).
    Symlink {
        /// Relative path of the symlink itself.
        path: String,
        /// Raw link target.
        target: String,
    },
    /// Hardlink entry (used in adversarial security tests; extractor rejects escaping links).
    Hardlink {
        /// Relative path of the link itself.
        path: String,
        /// Raw link target.
        target: String,
    },
    /// Special file (FIFO/device) used in adversarial security tests; always rejected with `E0838`.
    Special {
        /// Relative path of the special file.
        path: String,
        /// Raw POSIX tar typeflag (e.g. `b'3'`, `b'4'`, `b'6'`).
        typeflag: u8,
    },
}

/// Packs a package directory deterministically into `.nxpkg` archive bytes (ustar tar).
///
/// Skips `.git`, `target`, `.nexa`, and `nexa.lock` deterministically and sorts entries by path.
///
/// # Errors
/// Returns [`PkgError`] with `E0838` if the directory cannot be read or exceeds limits.
pub fn pack_directory_to_nxpkg(
    package_dir: &Path,
    limits: ExtractionLimits,
) -> Result<(Vec<u8>, String), PkgError> {
    let mut entries = Vec::new();
    collect_dir_entries(
        package_dir,
        package_dir,
        &mut entries,
        limits.max_path_depth,
    )?;
    entries.sort_by(|a, b| entry_path(a).cmp(entry_path(b)));
    let bytes = pack_entries_to_nxpkg(&entries)?;
    if bytes.len() > limits.max_compressed_bytes {
        return Err(PkgError::new(
            E0838,
            format!(
                "packed `.nxpkg` archive ({} bytes) exceeds limit {} bytes",
                bytes.len(),
                limits.max_compressed_bytes
            ),
        ));
    }
    let digest = hex_encode(&sha256_bytes(&bytes));
    Ok((bytes, digest))
}

/// Packs an explicit slice of [`ArchiveEntry`] values into deterministic ustar tar `.nxpkg` bytes.
///
/// # Errors
/// Returns [`PkgError`] with `E0838` if any entry cannot be encoded.
pub fn pack_entries_to_nxpkg(entries: &[ArchiveEntry]) -> Result<Vec<u8>, PkgError> {
    let mut sorted: Vec<&ArchiveEntry> = entries.iter().collect();
    sorted.sort_by_key(|e| entry_path(e));
    let mut out = Vec::new();
    for entry in sorted {
        match entry {
            ArchiveEntry::File { path, data, mode } => {
                let norm = path.replace('\\', "/");
                write_ustar_header(&mut out, &norm, data.len() as u64, b'0', *mode, "")?;
                out.extend_from_slice(data);
                let rem = data.len() % 512;
                if rem != 0 {
                    out.resize(out.len() + (512 - rem), 0);
                }
            }
            ArchiveEntry::Dir { path } => {
                let mut norm = path.replace('\\', "/");
                if !norm.ends_with('/') && !norm.is_empty() {
                    norm.push('/');
                }
                write_ustar_header(&mut out, &norm, 0, b'5', 0o755, "")?;
            }
            ArchiveEntry::Symlink { path, target } => {
                let norm = path.replace('\\', "/");
                write_ustar_header(&mut out, &norm, 0, b'2', 0o777, target)?;
            }
            ArchiveEntry::Hardlink { path, target } => {
                let norm = path.replace('\\', "/");
                write_ustar_header(&mut out, &norm, 0, b'1', 0o644, target)?;
            }
            ArchiveEntry::Special { path, typeflag } => {
                let norm = path.replace('\\', "/");
                write_ustar_header(&mut out, &norm, 0, *typeflag, 0o600, "")?;
            }
        }
    }
    // Two 512-byte zero blocks terminate a POSIX ustar tar stream.
    out.resize(out.len() + 1024, 0);
    Ok(out)
}

/// Verifies `archive_bytes` against expected index digest AND optional pinned lockfile checksum,
/// then extracts safely into `pkg_cache_root/sha256/<hh>/<digest>/` atomically with zero code execution.
///
/// If the content-addressed cache directory already exists and contains the verified `.digest`
/// marker, returns it directly after SHA-256 verification without re-extracting.
///
/// # Errors
/// Returns [`PkgError`] with `E0837` on SHA-256 mismatch or `E0838` on any archive security violation.
pub fn extract_nxpkg_to_cache(
    archive_bytes: &[u8],
    expected_index_sha256: &str,
    expected_lock_checksum: Option<&str>,
    pkg_cache_root: &Path,
    limits: ExtractionLimits,
) -> Result<PathBuf, PkgError> {
    // 1. Mandatory SHA-256 verification against BOTH index metadata AND lockfile pin BEFORE unpacking.
    let actual_hex = crate::registry::verify_sha256_bytes(archive_bytes, expected_index_sha256)?;
    if let Some(lock_chk) = expected_lock_checksum {
        let lock_hex = lock_chk.strip_prefix("sha256:").unwrap_or(lock_chk);
        let idx_hex = expected_index_sha256
            .strip_prefix("sha256:")
            .unwrap_or(expected_index_sha256);
        if !lock_hex.eq_ignore_ascii_case(idx_hex) {
            return Err(PkgError::new(
                E0837,
                format!(
                    "lockfile checksum mismatch against index digest: lockfile `{lock_hex}`, index `{idx_hex}`"
                ),
            ));
        }
        crate::registry::verify_sha256_bytes(archive_bytes, lock_chk)?;
    }

    let lower_hex = actual_hex.to_ascii_lowercase();
    let hh = &lower_hex[..2];
    let sha_dir = pkg_cache_root.join("sha256").join(hh);
    let final_dir = sha_dir.join(&lower_hex);
    let marker = final_dir.join(".nxpkg-verified-sha256");
    if final_dir.is_dir()
        && let Ok(existing) = std::fs::read_to_string(&marker)
        && existing.trim() == lower_hex
    {
        return Ok(final_dir);
    }

    std::fs::create_dir_all(&sha_dir).map_err(|e| {
        PkgError::new(
            E0838,
            format!(
                "cannot create package cache dir `{}`: {e}",
                sha_dir.display()
            ),
        )
        .with_path(&sha_dir)
    })?;

    let stage_dir = sha_dir.join(format!(".{lower_hex}.stage.{}", std::process::id()));
    if stage_dir.exists() {
        let _ = std::fs::remove_dir_all(&stage_dir);
    }
    std::fs::create_dir_all(&stage_dir).map_err(|e| {
        PkgError::new(
            E0838,
            format!("cannot create staging dir `{}`: {e}", stage_dir.display()),
        )
        .with_path(&stage_dir)
    })?;

    let extract_res = extract_nxpkg_bytes(archive_bytes, &stage_dir, limits);
    if let Err(err) = extract_res {
        let _ = std::fs::remove_dir_all(&stage_dir);
        return Err(err);
    }

    // Record verified digest marker inside staging dir before atomic rename.
    if let Err(e) = std::fs::write(marker_name(&stage_dir), format!("{lower_hex}\n")) {
        let _ = std::fs::remove_dir_all(&stage_dir);
        return Err(PkgError::new(
            E0838,
            format!("cannot write verified digest marker: {e}"),
        ));
    }

    if final_dir.exists() {
        let _ = std::fs::remove_dir_all(&final_dir);
    }
    std::fs::rename(&stage_dir, &final_dir).map_err(|e| {
        let _ = std::fs::remove_dir_all(&stage_dir);
        PkgError::new(
            E0838,
            format!(
                "cannot atomically commit package cache dir `{}`: {e}",
                final_dir.display()
            ),
        )
        .with_path(&final_dir)
    })?;
    Ok(final_dir)
}

fn marker_name(dir: &Path) -> PathBuf {
    dir.join(".nxpkg-verified-sha256")
}

/// Safely extracts verified `.nxpkg` bytes into `dest_dir` enforcing all `PACKAGE_MANAGER.md §5.3`
/// archive security invariants (`E0838`).
///
/// # Errors
/// Returns [`PkgError`] with code `E0838` on tar-slip, absolute path, escaping link, special file,
/// unsupported compression, or resource limit violation.
#[allow(clippy::too_many_lines)]
pub fn extract_nxpkg_bytes(
    archive_bytes: &[u8],
    dest_dir: &Path,
    limits: ExtractionLimits,
) -> Result<Vec<PathBuf>, PkgError> {
    if archive_bytes.len() > limits.max_compressed_bytes {
        return Err(PkgError::new(
            E0838,
            format!(
                "archive compressed size {} exceeds limit {} bytes (decompression bomb guard)",
                archive_bytes.len(),
                limits.max_compressed_bytes
            ),
        ));
    }

    // Unwrap optional NEXAPKG\x01 prefix or decode RFC 8878 raw/RLE zstd frame if present.
    let tar_bytes_owned: Vec<u8>;
    let tar_bytes: &[u8] = if archive_bytes.starts_with(NXPKG_MAGIC) {
        &archive_bytes[NXPKG_MAGIC.len()..]
    } else if archive_bytes.starts_with(ZSTD_MAGIC) {
        tar_bytes_owned = decode_zstd_raw_or_rle_frame(archive_bytes, limits)?;
        &tar_bytes_owned
    } else {
        archive_bytes
    };

    if !tar_bytes.len().is_multiple_of(512) {
        return Err(PkgError::new(
            E0838,
            format!(
                "corrupt `.nxpkg` tar stream (length {} is not a multiple of 512)",
                tar_bytes.len()
            ),
        ));
    }

    std::fs::create_dir_all(dest_dir).map_err(|e| {
        PkgError::new(
            E0838,
            format!(
                "cannot create extraction target `{}`: {e}",
                dest_dir.display()
            ),
        )
        .with_path(dest_dir)
    })?;
    let canon_root = dest_dir.canonicalize().map_err(|e| {
        PkgError::new(
            E0838,
            format!(
                "cannot canonicalize extraction root `{}`: {e}",
                dest_dir.display()
            ),
        )
    })?;
    let canon_parent = canon_root.parent().map(Path::to_path_buf);

    let mut extracted_files = Vec::new();
    let mut total_uncompressed: usize = 0;
    let mut entry_count: usize = 0;
    let mut offset: usize = 0;

    while offset + 512 <= tar_bytes.len() {
        let header = &tar_bytes[offset..offset + 512];
        if header.iter().all(|&b| b == 0) {
            break;
        }
        // Validate ustar header checksum.
        let stored_chk = parse_octal(&header[148..156])?;
        let mut unsigned_sum: u64 = 0;
        let mut signed_sum: i64 = 0;
        for (i, &b) in header.iter().enumerate() {
            let byte = if (148..156).contains(&i) { b' ' } else { b };
            unsigned_sum += u64::from(byte);
            signed_sum += i64::from(byte as i8);
        }
        if stored_chk != unsigned_sum && (stored_chk as i64) != signed_sum {
            return Err(PkgError::new(
                E0838,
                format!("corrupt tar header checksum at byte offset {offset}"),
            ));
        }

        let raw_name = parse_cstr(&header[0..100])?;
        let prefix = parse_cstr(&header[345..500])?;
        let full_name = if prefix.is_empty() {
            raw_name
        } else {
            format!("{prefix}/{raw_name}")
        };
        let linkname = parse_cstr(&header[157..257])?;
        let size = parse_octal(&header[124..136])? as usize;
        let typeflag = header[156];
        offset += 512;

        if offset.saturating_add(size) > tar_bytes.len() {
            return Err(PkgError::new(
                E0838,
                format!("truncated tar member `{full_name}` (declared {size} bytes)"),
            ));
        }

        // 1. Reject special files (char dev 3, block dev 4, FIFO 6, contiguous 7, sockets) -> E0838.
        match typeflag {
            b'0' | 0 | b'5' | b'1' | b'2' => {}
            other => {
                return Err(PkgError::new(
                    E0838,
                    format!(
                        "archive contains forbidden special file `{full_name}` (tar typeflag {})",
                        other as char
                    ),
                ));
            }
        }

        // 2. Validate member path (reject empty, absolute, drive prefix, `..` tar-slip, depth > limit).
        let clean_rel = validate_safe_archive_path(&full_name, limits.max_path_depth)?;

        entry_count += 1;
        if entry_count > limits.max_file_count {
            return Err(PkgError::new(
                E0838,
                format!(
                    "archive entry count exceeds limit {} files (decompression bomb guard)",
                    limits.max_file_count
                ),
            ));
        }

        total_uncompressed = total_uncompressed.saturating_add(size);
        if total_uncompressed > limits.max_uncompressed_bytes {
            return Err(PkgError::new(
                E0838,
                format!(
                    "archive uncompressed size {total_uncompressed} exceeds limit {} bytes (decompression bomb guard)",
                    limits.max_uncompressed_bytes
                ),
            ));
        }

        // 3. Handle each allowed entry kind strictly.
        match typeflag {
            b'5' => {
                let target = dest_dir.join(&clean_rel);
                ensure_within_root(&target, dest_dir, &canon_root, canon_parent.as_deref())?;
                std::fs::create_dir_all(&target).map_err(|e| {
                    PkgError::new(
                        E0838,
                        format!("cannot create dir `{}`: {e}", target.display()),
                    )
                })?;
            }
            b'0' | 0 => {
                let target = dest_dir.join(&clean_rel);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| {
                        PkgError::new(
                            E0838,
                            format!("cannot create parent dir `{}`: {e}", parent.display()),
                        )
                    })?;
                }
                ensure_within_root(&target, dest_dir, &canon_root, canon_parent.as_deref())?;
                let data = &tar_bytes[offset..offset + size];
                std::fs::write(&target, data).map_err(|e| {
                    PkgError::new(
                        E0838,
                        format!("cannot write extracted file `{}`: {e}", target.display()),
                    )
                })?;
                extracted_files.push(clean_rel);
            }
            b'1' | b'2' => {
                // Hardlink (1) or Symlink (2): reject any absolute or escaping link target!
                validate_safe_link_target(&full_name, &linkname, &clean_rel)?;
                // Also refuse if an ancestor along clean_rel is already a symlink.
                let target = dest_dir.join(&clean_rel);
                ensure_within_root(&target, dest_dir, &canon_root, canon_parent.as_deref())?;
                if typeflag == b'1' {
                    // Hardlink inside root only: ensure target exists and stays within root.
                    let link_rel = validate_safe_archive_path(&linkname, limits.max_path_depth)?;
                    let link_src = dest_dir.join(&link_rel);
                    if !link_src.is_file() {
                        return Err(PkgError::new(
                            E0838,
                            format!("hardlink `{full_name}` targets missing file `{linkname}`"),
                        ));
                    }
                    let link_dst = dest_dir.join(&clean_rel);
                    if let Some(parent) = link_dst.parent() {
                        std::fs::create_dir_all(parent).map_err(|e| {
                            PkgError::new(E0838, format!("cannot create dir for hardlink: {e}"))
                        })?;
                    }
                    let bytes = std::fs::read(&link_src).map_err(|e| {
                        PkgError::new(E0838, format!("cannot read hardlink target: {e}"))
                    })?;
                    std::fs::write(&link_dst, bytes).map_err(|e| {
                        PkgError::new(E0838, format!("cannot write hardlink copy: {e}"))
                    })?;
                    extracted_files.push(clean_rel);
                } else {
                    // Symlinks inside untrusted .nxpkg archives are rejected fail-closed in v1
                    // (prevents TOCTOU / symlink-escape attacks — `PACKAGE_MANAGER.md §5.3`).
                    return Err(PkgError::new(
                        E0838,
                        format!(
                            "archive contains symlink `{full_name}` -> `{linkname}` (symlinks are rejected in `.nxpkg` v1 for tar-slip/symlink-escape defense)"
                        ),
                    ));
                }
            }
            _ => unreachable!(),
        }

        let padded = size.div_ceil(512) * 512;
        offset = offset.saturating_add(padded);
    }

    extracted_files.sort();
    Ok(extracted_files)
}

/// Validates a tar member path strictly (`E0838` on absolute paths, `..` traversal, NUL, or depth > limit).
///
/// # Errors
/// Returns [`PkgError`] with code `E0838` on any unsafe path.
pub fn validate_safe_archive_path(raw: &str, max_depth: usize) -> Result<PathBuf, PkgError> {
    if raw.is_empty() {
        return Err(PkgError::new(E0838, "empty archive member path"));
    }
    if raw.contains('\0') {
        return Err(PkgError::new(
            E0838,
            "archive member path contains NUL byte",
        ));
    }
    if raw.starts_with('/') || raw.starts_with('\\') || raw.starts_with("//") {
        return Err(PkgError::new(
            E0838,
            format!("absolute archive member path `{raw}` rejected (tar-slip guard)"),
        ));
    }
    // Reject Windows drive prefixes like `C:\...` or `C:/...`.
    if raw.len() >= 2 && raw.as_bytes()[0].is_ascii_alphabetic() && raw.as_bytes()[1] == b':' {
        return Err(PkgError::new(
            E0838,
            format!("drive-prefixed archive member path `{raw}` rejected"),
        ));
    }
    let normalized = raw.replace('\\', "/");
    let mut parts = Vec::new();
    for seg in normalized.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                return Err(PkgError::new(
                    E0838,
                    format!(
                        "path traversal (`..`) in archive member `{raw}` rejected (tar-slip guard)"
                    ),
                ));
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return Err(PkgError::new(
            E0838,
            format!("archive member `{raw}` resolves to empty path"),
        ));
    }
    if parts.len() > max_depth {
        return Err(PkgError::new(
            E0838,
            format!(
                "archive member `{raw}` depth {} exceeds limit {max_depth}",
                parts.len()
            ),
        ));
    }
    let mut p = PathBuf::new();
    for seg in parts {
        p.push(seg);
    }
    Ok(p)
}

fn validate_safe_link_target(
    member: &str,
    target: &str,
    rel_member: &Path,
) -> Result<(), PkgError> {
    if target.is_empty() || target.starts_with('/') || target.starts_with('\\') {
        return Err(PkgError::new(
            E0838,
            format!("archive link `{member}` -> `{target}` has absolute target (rejected)"),
        ));
    }
    if target.len() >= 2
        && target.as_bytes()[0].is_ascii_alphabetic()
        && target.as_bytes()[1] == b':'
    {
        return Err(PkgError::new(
            E0838,
            format!("archive link `{member}` -> `{target}` has drive-prefixed target (rejected)"),
        ));
    }
    // Resolve relative link target against member's parent directory and ensure it never escapes root.
    let mut stack: Vec<String> = rel_member
        .parent()
        .map(|p| {
            p.components()
                .filter_map(|c| match c {
                    Component::Normal(s) => s.to_str().map(str::to_string),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let norm_target = target.replace('\\', "/");
    for seg in norm_target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if stack.pop().is_none() {
                    return Err(PkgError::new(
                        E0838,
                        format!(
                            "escaping archive link `{member}` -> `{target}` escapes root (tar-slip guard)"
                        ),
                    ));
                }
            }
            other => stack.push(other.to_string()),
        }
    }
    Ok(())
}

fn ensure_within_root(
    candidate: &Path,
    dest_dir: &Path,
    canon_root: &Path,
    canon_parent: Option<&Path>,
) -> Result<(), PkgError> {
    // Reject if any existing prefix along candidate is a symlink.
    let mut cursor = dest_dir.to_path_buf();
    if let Ok(rel) = candidate.strip_prefix(dest_dir) {
        for comp in rel.components() {
            cursor.push(comp);
            if let Ok(meta) = std::fs::symlink_metadata(&cursor)
                && meta.file_type().is_symlink()
            {
                return Err(PkgError::new(
                    E0838,
                    format!("extraction path `{}` traverses a symlink", cursor.display()),
                ));
            }
        }
    }
    // Check canonical parent directory stays inside canon_root.
    if let Some(parent) = candidate.parent()
        && let Ok(canon_p) = parent.canonicalize()
    {
        let ok = canon_p.starts_with(canon_root) || canon_parent.is_some_and(|cp| canon_p == cp);
        if !ok {
            return Err(PkgError::new(
                E0838,
                format!(
                    "extraction path `{}` escapes staging root `{}`",
                    candidate.display(),
                    canon_root.display()
                ),
            ));
        }
    }
    Ok(())
}

/// Decodes an RFC 8878 Zstandard frame when all blocks use Raw or RLE encoding
/// (honest pure-Rust decoder without external C FFI `libzstd`; compressed FSE/Huffman blocks
/// fail closed with `E0838` and a clear explanation).
fn decode_zstd_raw_or_rle_frame(
    bytes: &[u8],
    limits: ExtractionLimits,
) -> Result<Vec<u8>, PkgError> {
    if bytes.len() < 6 || &bytes[..4] != ZSTD_MAGIC {
        return Err(PkgError::new(E0838, "invalid zstd frame magic"));
    }
    let fhd = bytes[4];
    let single_segment = (fhd & 0x20) != 0;
    let dict_id_flag = fhd & 0x03;
    let checksum_flag = (fhd & 0x04) != 0;
    let fcs_flag = (fhd >> 6) & 0x03;
    let mut pos = 5usize;
    let dict_size = match dict_id_flag {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 4,
        _ => unreachable!(),
    };
    pos = pos.saturating_add(dict_size);
    let fcs_size = if single_segment {
        match fcs_flag {
            0 => 1,
            1 => 2,
            2 => 4,
            3 => 8,
            _ => unreachable!(),
        }
    } else {
        match fcs_flag {
            0 => 0,
            1 => 2,
            2 => 4,
            3 => 8,
            _ => unreachable!(),
        }
    };
    if !single_segment {
        pos = pos.saturating_add(1); // Window_Descriptor
    }
    pos = pos.saturating_add(fcs_size);
    if pos > bytes.len() {
        return Err(PkgError::new(E0838, "truncated zstd frame header"));
    }
    let mut out = Vec::new();
    loop {
        if pos + 3 > bytes.len() {
            return Err(PkgError::new(E0838, "truncated zstd block header"));
        }
        let bh = u32::from(bytes[pos])
            | (u32::from(bytes[pos + 1]) << 8)
            | (u32::from(bytes[pos + 2]) << 16);
        pos += 3;
        let last_block = (bh & 1) != 0;
        let block_type = (bh >> 1) & 0x03;
        let block_size = (bh >> 3) as usize;
        match block_type {
            0 => {
                // Raw uncompressed block
                if pos + block_size > bytes.len() {
                    return Err(PkgError::new(E0838, "truncated zstd raw block"));
                }
                if out.len().saturating_add(block_size) > limits.max_uncompressed_bytes {
                    return Err(PkgError::new(
                        E0838,
                        "zstd uncompressed size exceeds limit (decompression bomb guard)",
                    ));
                }
                out.extend_from_slice(&bytes[pos..pos + block_size]);
                pos += block_size;
            }
            1 => {
                // RLE block
                if pos >= bytes.len() {
                    return Err(PkgError::new(E0838, "truncated zstd RLE block"));
                }
                if out.len().saturating_add(block_size) > limits.max_uncompressed_bytes {
                    return Err(PkgError::new(
                        E0838,
                        "zstd RLE expansion exceeds limit (decompression bomb guard)",
                    ));
                }
                let byte = bytes[pos];
                pos += 1;
                out.resize(out.len() + block_size, byte);
            }
            2 => {
                return Err(PkgError::new(
                    E0838,
                    "zstd FSE/Huffman compressed block is not supported in zero-unsafe pure-Rust `nexa-pkg` v1 (documented limitation in KNOWN_LIMITATIONS.md)",
                ));
            }
            _ => {
                return Err(PkgError::new(E0838, "reserved zstd block type"));
            }
        }
        if last_block {
            break;
        }
    }
    if checksum_flag && pos + 4 > bytes.len() {
        return Err(PkgError::new(E0838, "truncated zstd content checksum"));
    }
    Ok(out)
}

fn collect_dir_entries(
    root: &Path,
    dir: &Path,
    out: &mut Vec<ArchiveEntry>,
    max_depth: usize,
) -> Result<(), PkgError> {
    let entries = std::fs::read_dir(dir).map_err(|e| {
        PkgError::new(
            E0838,
            format!("cannot read directory `{}` for packing: {e}", dir.display()),
        )
    })?;
    let mut paths: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if name == ".git" || name == "target" || name == ".nexa" || name == "nexa.lock" {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .map_err(|_| PkgError::new(E0838, "internal path strip failure"))?
            .to_string_lossy()
            .replace('\\', "/");
        if path.is_dir() {
            if rel.split('/').count() > max_depth {
                return Err(PkgError::new(
                    E0838,
                    format!("directory `{rel}` exceeds max archive depth {max_depth}"),
                ));
            }
            collect_dir_entries(root, &path, out, max_depth)?;
        } else if path.is_file() {
            if rel.split('/').count() > max_depth {
                return Err(PkgError::new(
                    E0838,
                    format!("file `{rel}` exceeds max archive depth {max_depth}"),
                ));
            }
            let data = std::fs::read(&path).map_err(|e| {
                PkgError::new(
                    E0838,
                    format!("cannot read file `{}` for packing: {e}", path.display()),
                )
            })?;
            out.push(ArchiveEntry::File {
                path: rel,
                data,
                mode: 0o644,
            });
        }
    }
    Ok(())
}

fn entry_path(e: &ArchiveEntry) -> &str {
    match e {
        ArchiveEntry::File { path, .. }
        | ArchiveEntry::Dir { path }
        | ArchiveEntry::Symlink { path, .. }
        | ArchiveEntry::Hardlink { path, .. }
        | ArchiveEntry::Special { path, .. } => path,
    }
}

fn write_ustar_header(
    out: &mut Vec<u8>,
    name: &str,
    size: u64,
    typeflag: u8,
    mode: u32,
    linkname: &str,
) -> Result<(), PkgError> {
    if name.len() > 100 || linkname.len() > 100 {
        return Err(PkgError::new(
            E0838,
            format!("archive entry `{name}` exceeds 100-byte ustar v1 path limit"),
        ));
    }
    let mut header = [0u8; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    write_octal(&mut header[100..108], u64::from(mode & 0o7777));
    write_octal(&mut header[108..116], 0); // uid = 0
    write_octal(&mut header[116..124], 0); // gid = 0
    write_octal(&mut header[124..136], size);
    write_octal(&mut header[136..148], 0); // mtime = 0 (deterministic)
    header[148..156].fill(b' ');
    header[156] = typeflag;
    header[157..157 + linkname.len()].copy_from_slice(linkname.as_bytes());
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    // Deterministic checksum
    let sum: u32 = header.iter().map(|&b| u32::from(b)).sum();
    let chk = format!("{sum:06o}\0 ");
    header[148..156].copy_from_slice(chk.as_bytes());
    out.extend_from_slice(&header);
    Ok(())
}

fn write_octal(dst: &mut [u8], val: u64) {
    let width = dst.len().saturating_sub(1);
    let s = format!("{val:0width$o}");
    let bytes = s.as_bytes();
    let take = bytes.len().min(width);
    dst[..take].copy_from_slice(&bytes[bytes.len() - take..]);
    dst[take] = 0;
}

fn parse_octal(field: &[u8]) -> Result<u64, PkgError> {
    let s = parse_cstr(field)?;
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(trimmed, 8).map_err(|_| {
        PkgError::new(
            E0838,
            format!("invalid octal field `{trimmed}` in tar header"),
        )
    })
}

fn parse_cstr(field: &[u8]) -> Result<String, PkgError> {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    std::str::from_utf8(&field[..end])
        .map(str::to_string)
        .map_err(|_| PkgError::new(E0838, "non-UTF-8 header field in tar archive"))
}

/// Computes deterministic content digest (`sha256:<hex>`) over a map of relative path -> file bytes.
#[must_use]
pub fn digest_file_map(files: &BTreeMap<String, Vec<u8>>) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"nexa-package-digest-v1\0");
    for (path, bytes) in files {
        hasher.update(path.as_bytes());
        hasher.update(b"\0");
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
        hasher.update(b"\0");
    }
    format!("sha256:{}", hex_encode(&hasher.finalize()))
}
