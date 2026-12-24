//! Lightweight workspace digest helper (expanded in Step 2 into the full
//! read-only workspace, symbol index, and in-memory overlay engine).

use std::fs;
use std::path::Path;

use crate::security::{WorkspaceBoundary, is_secret_path};

/// Computes a deterministic `sha256:<hex>` digest over regular non-secret files
/// inside `boundary.root()` (bounded walk skipping `.git`, `target`, `.nexa`).
#[must_use]
pub fn compute_lightweight_workspace_digest(boundary: &WorkspaceBoundary) -> String {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    collect_files(boundary, boundary.root(), &mut files, 256, 256 * 1024);
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut acc = nexa_codegen::sha256::Sha256::new();
    for (rel, bytes) in files {
        acc.update(rel.as_bytes());
        acc.update(&[0]);
        acc.update(nexa_codegen::sha256::hex(&bytes).as_bytes());
        acc.update(b"\n");
    }
    acc.finalize_hex()
}

fn collect_files(
    boundary: &WorkspaceBoundary,
    dir: &Path,
    out: &mut Vec<(String, Vec<u8>)>,
    max_files: usize,
    max_file_bytes: usize,
) {
    if out.len() >= max_files {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if out.len() >= max_files {
            return;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if meta.is_dir() {
            if matches!(name, ".git" | "target" | ".nexa" | "node_modules") {
                continue;
            }
            collect_files(boundary, &path, out, max_files, max_file_bytes);
        } else if meta.is_file() && meta.len() as usize <= max_file_bytes {
            let rel = boundary.rel_posix(&path);
            if is_secret_path(&rel) {
                continue;
            }
            if let Ok(bytes) = fs::read(&path) {
                out.push((rel, bytes));
            }
        }
    }
}
