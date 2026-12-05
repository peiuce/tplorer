use regex::Regex;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct RenamePreview {
    pub from: PathBuf,
    pub to: PathBuf,
    pub new_name: String,
}

/// Stage 2 (2.21): Batch Rename / Rename Special.
/// Supports:
/// - Regex replace syntax: `s/<regex>/<replacement>/`
/// - Template tokens: `<name>`, `<ext>`, `<num>`, `<num:03>`, `<upper>`, `<lower>`, `<title>`
pub fn preview_batch_rename(paths: &[PathBuf], spec: &str) -> Result<Vec<RenamePreview>, String> {
    let spec = spec.trim();
    if spec.is_empty() {
        return Err("Empty rename pattern".into());
    }

    // Check regex replace syntax `s/pat/rep/`
    if let Some(rest) = spec.strip_prefix("s/") {
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() < 2 {
            return Err("Regex rename format: s/pattern/replacement/".into());
        }
        let rx = Regex::new(parts[0]).map_err(|e| format!("Invalid regex: {}", e))?;
        let rep = parts[1];
        let mut out = Vec::with_capacity(paths.len());
        for p in paths {
            let old_name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let new_name = rx.replace_all(&old_name, rep).into_owned();
            let parent = p.parent().unwrap_or_else(|| Path::new(""));
            out.push(RenamePreview {
                from: p.clone(),
                to: parent.join(&new_name),
                new_name,
            });
        }
        return Ok(out);
    }

    // Template token mode
    let mut out = Vec::with_capacity(paths.len());
    for (idx, p) in paths.iter().enumerate() {
        let stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_string();
        let num = idx + 1;

        let mut new_name = spec
            .replace("<name>", &stem)
            .replace("<upper>", &stem.to_uppercase())
            .replace("<lower>", &stem.to_lowercase())
            .replace("<title>", &to_title_case(&stem))
            .replace("<ext>", &ext)
            .replace("<num:04>", &format!("{:04}", num))
            .replace("<num:03>", &format!("{:03}", num))
            .replace("<num:02>", &format!("{:02}", num))
            .replace("<num>", &num.to_string());

        // If user didn't include <ext> and file has an extension, preserve extension unless spec contains '.'
        if !spec.contains("<ext>") && !new_name.contains('.') && !ext.is_empty() {
            new_name.push('.');
            new_name.push_str(&ext);
        }

        let parent = p.parent().unwrap_or_else(|| Path::new(""));
        out.push(RenamePreview {
            from: p.clone(),
            to: parent.join(&new_name),
            new_name,
        });
    }
    Ok(out)
}

pub fn execute_batch_rename(previews: &[RenamePreview]) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut renamed = Vec::new();
    for item in previews {
        if item.from == item.to {
            continue;
        }
        if item.to.exists() {
            return Err(format!("Target already exists: {}", item.to.display()));
        }
        fs::rename(&item.from, &item.to)
            .map_err(|e| format!("Failed renaming {}: {}", item.from.display(), e))?;
        renamed.push((item.from.clone(), item.to.clone()));
    }
    Ok(renamed)
}

fn to_title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut cap_next = true;
    for ch in s.chars() {
        if ch.is_whitespace() || ch == '_' || ch == '-' {
            cap_next = true;
            out.push(ch);
        } else if cap_next {
            for uc in ch.to_uppercase() {
                out.push(uc);
            }
            cap_next = false;
        } else {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_batch_rename_tokens_and_regex() {
        let paths = vec![PathBuf::from(r"C:\tmp\photo_a.jpg"), PathBuf::from(r"C:\tmp\photo_b.jpg")];
        let prev = preview_batch_rename(&paths, "trip_<num:03>").unwrap();
        assert_eq!(prev[0].new_name, "trip_001.jpg");
        assert_eq!(prev[1].new_name, "trip_002.jpg");

        let rx_prev = preview_batch_rename(&paths, "s/photo_/img-/").unwrap();
        assert_eq!(rx_prev[0].new_name, "img-a.jpg");
    }
}
