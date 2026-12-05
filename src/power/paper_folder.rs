use crate::fs::FileEntry;
use std::fs;
use std::path::{Path, PathBuf};

/// Paper Folder (2.5): virtual collection of hand-picked files from scattered locations,
/// stored as a lightweight plain-text path list.
#[derive(Debug, Clone, Default)]
pub struct PaperFolder {
    pub name: String,
    pub items: Vec<PathBuf>,
}

impl PaperFolder {
    pub fn load(data_dir: &Path, name: &str) -> Self {
        let p = data_dir.join(format!("{}.paper", name));
        let items = fs::read_to_string(&p)
            .map(|s| {
                s.lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(PathBuf::from)
                    .collect()
            })
            .unwrap_or_default();
        Self {
            name: name.to_string(),
            items,
        }
    }

    pub fn save(&self, data_dir: &Path) {
        let _ = fs::create_dir_all(data_dir);
        let text: String = self
            .items
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("\n");
        let _ = fs::write(data_dir.join(format!("{}.paper", self.name)), text);
    }

    pub fn add_paths(&mut self, paths: &[PathBuf]) -> usize {
        let mut added = 0;
        for p in paths {
            if !self.items.iter().any(|x| x == p) {
                self.items.push(p.clone());
                added += 1;
            }
        }
        added
    }

    pub fn to_entries(&self) -> Vec<FileEntry> {
        let mut out = Vec::with_capacity(self.items.len());
        for p in &self.items {
            let Ok(meta) = fs::metadata(p) else {
                continue;
            };
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.to_string_lossy().into_owned());
            let parent = p.parent().map(|d| d.to_path_buf());
            let attrs = if meta.is_dir() { 0x10 } else { 0 };
            out.push(FileEntry::new(name, meta.len(), 0, 0, attrs, parent));
        }
        out
    }
}
