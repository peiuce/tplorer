use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Mini Tree™ (2.1): tracks only the paths the user has actually visited, keeping navigation clutter-free.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MiniTree {
    pub paths: Vec<PathBuf>,
    pub max_items: usize,
}

impl MiniTree {
    pub fn load(data_dir: &Path) -> Self {
        let p = data_dir.join("minitree.toml");
        if let Ok(s) = fs::read_to_string(&p) {
            if let Ok(mut mt) = toml::from_str::<MiniTree>(&s) {
                if mt.max_items == 0 {
                    mt.max_items = 64;
                }
                return mt;
            }
        }
        Self {
            paths: Vec::new(),
            max_items: 64,
        }
    }

    pub fn save(&self, data_dir: &Path) {
        let _ = fs::create_dir_all(data_dir);
        if let Ok(s) = toml::to_string_pretty(self) {
            let _ = fs::write(data_dir.join("minitree.toml"), s);
        }
    }

    pub fn record_visit(&mut self, path: &Path) {
        let key = path.to_string_lossy().to_lowercase();
        if let Some(pos) = self
            .paths
            .iter()
            .position(|p| p.to_string_lossy().to_lowercase() == key)
        {
            let existing = self.paths.remove(pos);
            self.paths.insert(0, existing);
        } else {
            self.paths.insert(0, path.to_path_buf());
            if self.paths.len() > self.max_items.max(32) {
                self.paths.truncate(self.max_items.max(32));
            }
        }
    }
}
