use crate::fs::FileEntry;
use crate::fs::scanner::scan_directory_sync;
use crate::power::hash::{Sha256, compute_sha256_file};
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Stage 2 (2.18): High-speed 3-stage Duplicate File Finder (Size -> 4KB Partial Hash -> Full SHA-256).
pub fn find_duplicates(root: &Path, max_depth: usize) -> Vec<FileEntry> {
    // Stage 1: Collect all files and group by exact byte size
    let mut by_size: HashMap<u64, Vec<(PathBuf, FileEntry)>> = HashMap::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];

    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = scan_directory_sync(&dir, None) else {
            continue;
        };
        for mut e in entries {
            let full = dir.join(&e.name);
            if e.is_dir() {
                if depth < max_depth {
                    stack.push((full, depth + 1));
                }
            } else if e.size > 0 {
                e.parent_override = Some(dir.clone());
                by_size.entry(e.size).or_default().push((full, e));
            }
        }
    }

    // Keep only sizes with >= 2 candidates
    let size_candidates: Vec<(PathBuf, FileEntry)> = by_size
        .into_values()
        .filter(|v| v.len() > 1)
        .flatten()
        .collect();

    if size_candidates.is_empty() {
        return Vec::new();
    }

    // Stage 2: Parallel 4KB partial hash to eliminate non-duplicates with minimal I/O
    let partial_hashed: Vec<(Option<String>, PathBuf, FileEntry)> = size_candidates
        .into_par_iter()
        .map(|(p, e)| {
            let ph = partial_hash_4k(&p);
            (ph, p, e)
        })
        .collect();

    let mut by_partial: HashMap<(u64, String), Vec<(PathBuf, FileEntry)>> = HashMap::new();
    for (ph, p, e) in partial_hashed {
        if let Some(h) = ph {
            by_partial.entry((e.size, h)).or_default().push((p, e));
        }
    }

    let full_candidates: Vec<(PathBuf, FileEntry)> = by_partial
        .into_values()
        .filter(|v| v.len() > 1)
        .flatten()
        .collect();

    // Stage 3: Parallel full SHA-256 hash
    let full_hashed: Vec<(Option<String>, FileEntry)> = full_candidates
        .into_par_iter()
        .map(|(p, e)| {
            let fh = compute_sha256_file(&p).ok();
            (fh, e)
        })
        .collect();

    let mut by_full: HashMap<String, Vec<FileEntry>> = HashMap::new();
    for (fh, e) in full_hashed {
        if let Some(h) = fh {
            by_full.entry(h).or_default().push(e);
        }
    }

    let mut result = Vec::new();
    for (_, group) in by_full {
        if group.len() > 1 {
            result.extend(group);
        }
    }
    result
}

fn partial_hash_4k(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut buf = [0u8; 4096];
    let n = f.read(&mut buf).ok()?;
    let mut h = Sha256::new();
    h.update(&buf[..n]);
    Some(h.finalize_hex())
}

#[derive(Debug, Clone)]
pub struct SyncPlan {
    pub to_copy: Vec<(PathBuf, PathBuf)>,
    pub skipped_identical: usize,
}

/// Stage 2 (2.19): Folder Sync planner (Source -> Target, optional SHA-256 content verification).
pub fn plan_folder_sync(src_root: &Path, dst_root: &Path, verify_hash: bool) -> SyncPlan {
    let mut to_copy = Vec::new();
    let mut skipped_identical = 0usize;
    let mut stack = vec![src_root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let Ok(entries) = scan_directory_sync(&dir, None) else {
            continue;
        };
        for e in entries {
            let src_path = dir.join(&e.name);
            let Ok(rel) = src_path.strip_prefix(src_root) else {
                continue;
            };
            let dst_path = dst_root.join(rel);

            if e.is_dir() {
                stack.push(src_path);
                continue;
            }

            if !dst_path.exists() {
                to_copy.push((src_path, dst_path));
                continue;
            }

            let Ok(dst_meta) = std::fs::metadata(&dst_path) else {
                to_copy.push((src_path, dst_path));
                continue;
            };

            if dst_meta.len() != e.size {
                to_copy.push((src_path, dst_path));
                continue;
            }

            if verify_hash {
                let sh = compute_sha256_file(&src_path).ok();
                let dh = compute_sha256_file(&dst_path).ok();
                if sh != dh {
                    to_copy.push((src_path, dst_path));
                } else {
                    skipped_identical += 1;
                }
            } else {
                skipped_identical += 1;
            }
        }
    }

    SyncPlan {
        to_copy,
        skipped_identical,
    }
}

/// Stage 2 (2.20): Rich Copy — copies files preserving relative subfolder hierarchy under `dest_root`.
pub fn execute_sync_or_rich_copy(pairs: &[(PathBuf, PathBuf)]) -> Result<usize, String> {
    let mut copied = 0usize;
    for (src, dst) in pairs {
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::copy(src, dst).map_err(|e| format!("{} -> {}: {}", src.display(), dst.display(), e))?;
        copied += 1;
    }
    Ok(copied)
}
