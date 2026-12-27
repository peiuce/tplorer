use crate::fs::scanner::scan_directory_sync;
use crate::fs::{FileEntry, format_filetime, format_size};
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Parallel recursive folder size calculator.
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

/// Export Directory Report (TXT / CSV / HTML).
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

/// Copy empty folder structure without copying any files.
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

/// Toggle read-only attribute on a file.
pub fn toggle_readonly(path: &Path) -> Result<bool, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    let mut perms = meta.permissions();
    let next = !perms.readonly();
    perms.set_readonly(next);
    fs::set_permissions(path, perms).map_err(|e| e.to_string())?;
    Ok(next)
}
