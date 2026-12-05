use crate::fs::{FileEntry, format_filetime, format_size};
use crate::fs::scanner::scan_directory_sync;
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Stage 2 (2.22): Parallel recursive folder size calculator.
pub fn compute_folder_sizes(parent: &Path, folder_names: &[String]) -> HashMap<String, u64> {
    folder_names
        .par_iter()
        .map(|name| {
            let full = parent.join(name);
            let sz = dir_size_recursive(&full);
            (name.clone(), sz)
        })
        .collect()
}

fn dir_size_recursive(root: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = scan_directory_sync(&dir, None) else {
            continue;
        };
        for e in entries {
            if e.is_dir() {
                stack.push(dir.join(&e.name));
            } else {
                total += e.size;
            }
        }
    }
    total
}

/// Stage 2 (2.23): Export Directory Report (TXT / CSV / HTML).
pub fn export_directory_report(
    dir: &Path,
    entries: &[FileEntry],
    format: &str,
    out_dir: &Path,
) -> Result<PathBuf, String> {
    let _ = fs::create_dir_all(out_dir);
    let ext = match format.to_lowercase().as_str() {
        "csv" => "csv",
        "html" => "html",
        _ => "txt",
    };
    let out_path = out_dir.join(format!("report.{}", ext));
    let mut out = String::with_capacity(entries.len() * 64);

    match ext {
        "csv" => {
            out.push_str("Name,Type,SizeBytes,Modified\n");
            for e in entries {
                let kind = if e.is_dir() { "DIR" } else { e.extension() };
                let safe_name = e.name.replace('"', "\"\"");
                out.push_str(&format!(
                    "\"{}\",\"{}\",{},\"{}\"\n",
                    safe_name,
                    kind,
                    e.size,
                    format_filetime(e.modified)
                ));
            }
        }
        "html" => {
            out.push_str(&format!(
                "<!doctype html><html><head><meta charset='utf-8'><title>Report: {}</title>\
                <style>body{{font-family:Segoe UI,sans-serif;background:#18181b;color:#f4f4f5;padding:20px}}\
                table{{border-collapse:collapse;width:100%}}th,td{{border-bottom:1px solid #2e2e36;padding:6px 10px;text-align:left}}</style>\
                </head><body><h2>{} ({} items)</h2><table><tr><th>Name</th><th>Size</th><th>Modified</th></tr>",
                dir.display(),
                dir.display(),
                entries.len()
            ));
            for e in entries {
                let sz = if e.is_dir() { "<DIR>".into() } else { format_size(e.size) };
                out.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                    e.name,
                    sz,
                    format_filetime(e.modified)
                ));
            }
            out.push_str("</table></body></html>");
        }
        _ => {
            out.push_str(&format!("Directory Report: {}\n", dir.display()));
            out.push_str(&format!("Total items: {}\n\n", entries.len()));
            for e in entries {
                let sz = if e.is_dir() { "<DIR>".into() } else { format_size(e.size) };
                out.push_str(&format!("{:<48} {:>12}  {}\n", e.name, sz, format_filetime(e.modified)));
            }
        }
    }

    fs::write(&out_path, out).map_err(|e| e.to_string())?;
    Ok(out_path)
}

/// Stage 2 (2.23): Copy empty folder structure without copying any files.
pub fn copy_folder_structure(src_root: &Path, dst_root: &Path) -> Result<usize, String> {
    let mut created = 0usize;
    let mut stack = vec![src_root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = scan_directory_sync(&dir, None) else {
            continue;
        };
        for e in entries {
            if e.is_dir() {
                let full = dir.join(&e.name);
                if let Ok(rel) = full.strip_prefix(src_root) {
                    let target = dst_root.join(rel);
                    fs::create_dir_all(&target).map_err(|err| err.to_string())?;
                    created += 1;
                }
                stack.push(full);
            }
        }
    }
    Ok(created)
}

/// Stage 2 (2.25): Secure file shred (3-pass overwrite + delete).
pub fn secure_shred_file(path: &Path) -> Result<(), String> {
    if path.is_dir() {
        return Err("Shred supports files only".into());
    }
    let len = fs::metadata(path).map_err(|e| e.to_string())?.len();
    let chunk = [0x00u8; 64 * 1024];
    let ones = [0xFFu8; 64 * 1024];
    let alt = [0xA5u8; 64 * 1024];

    for pass_buf in [&ones, &alt, &chunk] {
        let mut f = OpenOptions::new().write(true).open(path).map_err(|e| e.to_string())?;
        let mut rem = len;
        while rem > 0 {
            let n = (rem as usize).min(pass_buf.len());
            f.write_all(&pass_buf[..n]).map_err(|e| e.to_string())?;
            rem -= n as u64;
        }
        let _ = f.sync_all();
    }
    fs::remove_file(path).map_err(|e| e.to_string())
}

/// Stage 2 (2.25): Split a large file into `<name>.part001`, `<name>.part002`, ... chunks.
pub fn split_file(path: &Path, chunk_mb: u64) -> Result<usize, String> {
    use std::io::Read;
    if path.is_dir() {
        return Err("Split supports files only".into());
    }
    let chunk_bytes = chunk_mb.max(1) * 1024 * 1024;
    let mut reader = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 1024 * 1024];
    let mut part = 1usize;

    loop {
        let mut written = 0u64;
        let part_path = PathBuf::from(format!("{}.part{:03}", path.display(), part));
        let mut writer: Option<fs::File> = None;

        while written < chunk_bytes {
            let want = (buf.len() as u64).min(chunk_bytes - written) as usize;
            let n = reader.read(&mut buf[..want]).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            if writer.is_none() {
                writer = Some(fs::File::create(&part_path).map_err(|e| e.to_string())?);
            }
            writer.as_mut().unwrap().write_all(&buf[..n]).map_err(|e| e.to_string())?;
            written += n as u64;
        }
        if written == 0 {
            break;
        }
        part += 1;
    }
    Ok(part.saturating_sub(1))
}

/// Stage 2 (2.25): Join `.part001`..`.partNNN` back into the original file.
pub fn join_split_files(first_part: &Path) -> Result<PathBuf, String> {
    use std::io::Read;
    let s = first_part.to_string_lossy();
    let base = s
        .strip_suffix(".part001")
        .ok_or_else(|| "Select the .part001 file to join".to_string())?;
    let out_path = PathBuf::from(base);
    let mut writer = fs::File::create(&out_path).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 1024 * 1024];
    let mut idx = 1usize;
    loop {
        let cand = PathBuf::from(format!("{}.part{:03}", base, idx));
        if !cand.exists() {
            break;
        }
        let mut reader = fs::File::open(&cand).map_err(|e| e.to_string())?;
        loop {
            let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
        idx += 1;
    }
    Ok(out_path)
}

/// Stage 2 (2.25): Toggle read-only attribute on a file.
pub fn toggle_readonly(path: &Path) -> Result<bool, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    let mut perms = meta.permissions();
    let next = !perms.readonly();
    perms.set_readonly(next);
    fs::set_permissions(path, perms).map_err(|e| e.to_string())?;
    Ok(next)
}
