use crate::config::settings::SavedTab;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tabset {
    pub name: String,
    pub tabs: Vec<SavedTab>,
}

/// Tabsets (2.3): save and restore entire workspace tab groups in one click.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TabsetStore {
    pub sets: Vec<Tabset>,
}

impl TabsetStore {
    pub fn load(data_dir: &Path) -> Self {
        let p = data_dir.join("tabsets.toml");
        if let Ok(s) = fs::read_to_string(&p) {
            if let Ok(store) = toml::from_str::<TabsetStore>(&s) {
                return store;
            }
        }
        Self::default()
    }

    pub fn save(&self, data_dir: &Path) {
        let _ = fs::create_dir_all(data_dir);
        if let Ok(s) = toml::to_string_pretty(self) {
            let _ = fs::write(data_dir.join("tabsets.toml"), s);
        }
    }

    pub fn save_set(&mut self, name: String, tabs: Vec<SavedTab>) {
        if let Some(existing) = self.sets.iter_mut().find(|s| s.name == name) {
            existing.tabs = tabs;
        } else {
            self.sets.push(Tabset { name, tabs });
        }
    }
}
