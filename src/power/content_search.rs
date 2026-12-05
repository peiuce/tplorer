use crate::fs::FileEntry;
use crate::fs::scanner::scan_directory_sync;
use memchr::memmem;
use rayon::prelude::*;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_CONTENT_SCAN_BYTES: u64 = 8 * 1024 * 1024; // 8 MB per file fast guard

/// Stage 2 (2.17): Multi-threaded SIMD (`memchr`) content search across subfolders.
pub fn search_file_contents(root: &Path, needle: &str, max_depth: usize) -> Vec<FileEntry> {
    let needle_lower = needle.to_lowercase();
    if needle_lower.is_empty() {
        return Vec::new();
    }

    let mut files: Vec<(PathBuf, FileEntry)> = Vec::new();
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
            } else if e.size > 0 && e.size <= MAX_CONTENT_SCAN_BYTES {
                e.parent_override = Some(dir.clone());
                files.push((full, e));
            }
        }
    }

    let finder = memmem::Finder::new(needle_lower.as_bytes());
    files
        .into_par_iter()
        .filter_map(|(path, entry)| {
            let mut f = File::open(&path).ok()?;
            let mut buf = Vec::with_capacity(entry.size.min(256 * 1024) as usize);
            f.read_to_end(&mut buf).ok()?;
            // Skip obvious binary files (NUL in first 512 bytes)
            if buf.iter().take(512).any(|&b| b == 0) {
                return None;
            }
            // Fast ASCII lowercase in-place for case-insensitive SIMD memmem search
            for b in &mut buf {
                if b.is_ascii_uppercase() {
                    *b = b.to_ascii_lowercase();
                }
            }
            if finder.find(&buf).is_some() {
                Some(entry)
            } else {
                None
            }
        })
        .collect()
}
