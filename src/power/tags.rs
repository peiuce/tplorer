use crate::config::ColorRgba;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LabelColor {
    None,
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
}

impl LabelColor {
    pub fn to_rgba(self) -> Option<ColorRgba> {
        match self {
            LabelColor::None => None,
            LabelColor::Red => Some(ColorRgba::from_hex(0xEF4444, 1.0)),
            LabelColor::Orange => Some(ColorRgba::from_hex(0xF97316, 1.0)),
            LabelColor::Yellow => Some(ColorRgba::from_hex(0xEAB308, 1.0)),
            LabelColor::Green => Some(ColorRgba::from_hex(0x22C55E, 1.0)),
            LabelColor::Blue => Some(ColorRgba::from_hex(0x3B82F6, 1.0)),
            LabelColor::Purple => Some(ColorRgba::from_hex(0xA855F7, 1.0)),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            LabelColor::None => "None",
            LabelColor::Red => "Red",
            LabelColor::Orange => "Orange",
            LabelColor::Yellow => "Yellow",
            LabelColor::Green => "Green",
            LabelColor::Blue => "Blue",
            LabelColor::Purple => "Purple",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TagEntry {
    pub label: Option<LabelColor>,
    pub tags: Vec<String>,
    pub comment: String,
}

/// Lightweight persistent tag/label/comment database (`tags.toml`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TagStore {
    pub items: HashMap<String, TagEntry>,
}

impl TagStore {
    fn key(path: &Path) -> String {
        path.to_string_lossy().to_lowercase()
    }

    pub fn load(data_dir: &Path) -> Self {
        let p = data_dir.join("tags.toml");
        if let Ok(s) = fs::read_to_string(&p) {
            if let Ok(store) = toml::from_str::<TagStore>(&s) {
                return store;
            }
        }
        Self::default()
    }

    pub fn save(&self, data_dir: &Path) {
        let _ = fs::create_dir_all(data_dir);
        if let Ok(s) = toml::to_string_pretty(self) {
            let _ = fs::write(data_dir.join("tags.toml"), s);
        }
    }

    pub fn get(&self, path: &Path) -> Option<&TagEntry> {
        self.items.get(&Self::key(path))
    }

    pub fn set_label(&mut self, path: &Path, label: LabelColor) {
        let k = Self::key(path);
        if label == LabelColor::None {
            if let Some(e) = self.items.get_mut(&k) {
                e.label = None;
                if e.tags.is_empty() && e.comment.is_empty() {
                    self.items.remove(&k);
                }
            }
        } else {
            let e = self.items.entry(k).or_default();
            e.label = Some(label);
        }
    }

    pub fn add_tag(&mut self, path: &Path, tag: &str) {
        let t = tag.trim();
        if t.is_empty() {
            return;
        }
        let e = self.items.entry(Self::key(path)).or_default();
        if !e.tags.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            e.tags.push(t.to_string());
        }
    }

    pub fn set_comment(&mut self, path: &Path, comment: String) {
        let e = self.items.entry(Self::key(path)).or_default();
        e.comment = comment;
    }

    /// Preserves tag metadata when files are moved or renamed.
    pub fn relocate(&mut self, from: &Path, to: &Path) {
        let fk = Self::key(from);
        if let Some(entry) = self.items.remove(&fk) {
            self.items.insert(Self::key(to), entry);
        }
    }

    pub fn find_by_tag(&self, query: &str) -> Vec<PathBuf> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        self.items
            .iter()
            .filter(|(_, e)| {
                e.tags.iter().any(|t| t.to_lowercase().contains(&q))
                    || e.comment.to_lowercase().contains(&q)
                    || e.label
                        .map(|l| l.name().to_lowercase().contains(&q))
                        .unwrap_or(false)
            })
            .map(|(k, _)| PathBuf::from(k))
            .collect()
    }
}
