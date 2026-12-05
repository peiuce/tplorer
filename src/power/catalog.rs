use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CatalogAction {
    OpenFolder(String),
    RunFilter(String),
    OpenApp(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogItem {
    pub category: String,
    pub name: String,
    pub action: CatalogAction,
}

/// Catalog Panel (2.2): categorized favorites, filters, and quick command launcher.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogStore {
    pub items: Vec<CatalogItem>,
}

impl Default for CatalogStore {
    fn default() -> Self {
        let home = std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".to_string());
        let temp = std::env::var("TEMP").unwrap_or_else(|_| "C:\\Windows\\Temp".to_string());
        Self {
            items: vec![
                CatalogItem {
                    category: "FOLDERS".into(),
                    name: "User Home".into(),
                    action: CatalogAction::OpenFolder(home.clone()),
                },
                CatalogItem {
                    category: "FOLDERS".into(),
                    name: "TEMP Folder".into(),
                    action: CatalogAction::OpenFolder(temp),
                },
                CatalogItem {
                    category: "FOLDERS".into(),
                    name: "Program Files".into(),
                    action: CatalogAction::OpenFolder("C:\\Program Files".into()),
                },
                CatalogItem {
                    category: "FILTERS".into(),
                    name: "Pictures Only".into(),
                    action: CatalogAction::RunFilter("*.png;*.jpg;*.jpeg;*.webp;*.gif;*.bmp".into()),
                },
                CatalogItem {
                    category: "FILTERS".into(),
                    name: "Source Code".into(),
                    action: CatalogAction::RunFilter("*.rs;*.cpp;*.h;*.py;*.ts;*.js;*.toml".into()),
                },
                CatalogItem {
                    category: "FILTERS".into(),
                    name: "Show All Items".into(),
                    action: CatalogAction::RunFilter(String::new()),
                },
                CatalogItem {
                    category: "TOOLS".into(),
                    name: "Notepad".into(),
                    action: CatalogAction::OpenApp("notepad.exe".into()),
                },
                CatalogItem {
                    category: "TOOLS".into(),
                    name: "PowerShell".into(),
                    action: CatalogAction::OpenApp("powershell.exe".into()),
                },
            ],
        }
    }
}

impl CatalogStore {
    pub fn load(data_dir: &Path) -> Self {
        let p = data_dir.join("catalog.toml");
        if let Ok(s) = fs::read_to_string(&p) {
            if let Ok(c) = toml::from_str::<CatalogStore>(&s) {
                if !c.items.is_empty() {
                    return c;
                }
            }
        }
        Self::default()
    }

    pub fn save(&self, data_dir: &Path) {
        let _ = fs::create_dir_all(data_dir);
        if let Ok(s) = toml::to_string_pretty(self) {
            let _ = fs::write(data_dir.join("catalog.toml"), s);
        }
    }
}
