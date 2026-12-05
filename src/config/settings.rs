use crate::config::ThemeMode;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::GUID;

fn known_folder(id: &GUID) -> Option<String> {
    unsafe {
        let pwstr = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const _));
        s
    }
}

pub fn default_quick_access_paths() -> Vec<String> {
    let home = std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".to_string());
    let mut out = vec![home.clone()];
    for (id, fallback) in [
        (&FOLDERID_Desktop, format!("{}\\Desktop", home)),
        (&FOLDERID_Downloads, format!("{}\\Downloads", home)),
        (&FOLDERID_Documents, format!("{}\\Documents", home)),
    ] {
        let p = known_folder(id).unwrap_or(fallback);
        if Path::new(&p).exists() && !out.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
            out.push(p);
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TerminalShell {
    Cmd,
    PowerShell,
}

fn default_terminal_shell() -> TerminalShell {
    TerminalShell::PowerShell
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PaneLayoutMode {
    Single,
    DualVertical,
    DualHorizontal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewMode {
    Details,
    List,
    Tiles,
    Thumbnails,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortColumn {
    Name,
    Size,
    Extension,
    Age,
    Modified,
    Created,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortDirection {
    Asc,
    Desc,
}

impl SortDirection {
    pub fn toggle(self) -> Self {
        match self {
            SortDirection::Asc => SortDirection::Desc,
            SortDirection::Desc => SortDirection::Asc,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderViewSetting {
    pub view_mode: ViewMode,
    pub sort_col: SortColumn,
    pub sort_dir: SortDirection,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedTab {
    pub path: String,
    pub label: Option<String>,
    pub locked: bool,
    pub pinned: bool,
}

fn default_visible_cols() -> [bool; 5] {
    [true, true, true, true, true]
}

fn default_true() -> bool {
    true
}

fn default_age_width() -> f32 {
    76.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomToolItem {
    pub name: String,
    pub command: String,
    pub args: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextMenuConfig {
    #[serde(default = "default_true")]
    pub fast_custom_default: bool,
    #[serde(default = "default_true")]
    pub show_more_shell_item: bool,
    #[serde(default = "default_true")]
    pub show_open_newtab: bool,
    #[serde(default = "default_true")]
    pub show_clipboard: bool,
    #[serde(default = "default_true")]
    pub show_rename_delete: bool,
    #[serde(default = "default_true")]
    pub show_copy_path: bool,
    #[serde(default = "default_true")]
    pub show_labels: bool,
    #[serde(default = "default_true")]
    pub show_power_tools: bool,
    #[serde(default = "default_true")]
    pub show_terminal: bool,
    #[serde(default = "default_true")]
    pub show_properties: bool,
    #[serde(default = "default_custom_tools")]
    pub custom_tools: Vec<CustomToolItem>,
}

fn default_custom_tools() -> Vec<CustomToolItem> {
    vec![
        CustomToolItem {
            name: "Open in Notepad".into(),
            command: "notepad.exe".into(),
            args: "\"%1\"".into(),
            enabled: true,
        },
        CustomToolItem {
            name: "Open in VS Code".into(),
            command: "code".into(),
            args: "\"%1\"".into(),
            enabled: false,
        },
    ]
}

impl Default for ContextMenuConfig {
    fn default() -> Self {
        Self {
            fast_custom_default: true,
            show_more_shell_item: true,
            show_open_newtab: true,
            show_clipboard: true,
            show_rename_delete: true,
            show_copy_path: true,
            show_labels: true,
            show_power_tools: true,
            show_terminal: true,
            show_properties: true,
            custom_tools: default_custom_tools(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub theme_mode: ThemeMode,
    pub pane_layout: PaneLayoutMode,
    pub show_tree: bool,
    pub show_preview: bool,
    #[serde(default)]
    pub show_catalog_tab: bool,
    #[serde(default = "default_terminal_shell")]
    pub terminal_shell: TerminalShell,
    pub show_hidden: bool,
    pub show_system: bool,
    pub folders_first: bool,
    #[serde(default = "default_true")]
    pub preview_images: bool,
    #[serde(default = "default_true")]
    pub preview_pdf: bool,
    #[serde(default = "default_true")]
    pub preview_media: bool,
    #[serde(default = "default_true")]
    pub preview_text: bool,
    #[serde(default = "default_true")]
    pub preview_rich_docs: bool,
    #[serde(default)]
    pub preview_hex: bool,
    pub tree_width: f32,
    pub preview_width: f32,
    pub window_width: i32,
    pub window_height: i32,
    pub default_view_mode: ViewMode,
    pub default_sort_col: SortColumn,
    pub default_sort_dir: SortDirection,
    pub col_widths: [f32; 5],
    #[serde(default = "default_visible_cols")]
    pub visible_cols: [bool; 5],
    #[serde(default = "default_age_width")]
    pub col_age_width: f32,
    #[serde(default = "default_true")]
    pub col_age_visible: bool,
    pub left_tabs: Vec<SavedTab>,
    pub right_tabs: Vec<SavedTab>,
    pub favorites: Vec<String>,
    #[serde(default)]
    pub network_paths: Vec<String>,
    pub folder_views: HashMap<String, FolderViewSetting>,
    #[serde(default)]
    pub context_menu: ContextMenuConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        let home = std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".to_string());
        Self {
            theme_mode: ThemeMode::Dark,
            pane_layout: PaneLayoutMode::Single,
            show_tree: true,
            show_preview: true,
            show_catalog_tab: false,
            terminal_shell: TerminalShell::PowerShell,
            show_hidden: false,
            show_system: false,
            folders_first: true,
            preview_images: true,
            preview_pdf: true,
            preview_media: true,
            preview_text: true,
            preview_rich_docs: true,
            preview_hex: false,
            tree_width: 220.0,
            preview_width: 300.0,
            window_width: 1400,
            window_height: 860,
            default_view_mode: ViewMode::Details,
            default_sort_col: SortColumn::Name,
            default_sort_dir: SortDirection::Asc,
            col_widths: [340.0, 100.0, 90.0, 150.0, 150.0],
            visible_cols: default_visible_cols(),
            col_age_width: default_age_width(),
            col_age_visible: true,
            left_tabs: vec![SavedTab {
                path: home.clone(),
                label: None,
                locked: false,
                pinned: false,
            }],
            right_tabs: vec![SavedTab {
                path: "C:\\".to_string(),
                label: None,
                locked: false,
                pinned: false,
            }],
            favorites: default_quick_access_paths(),
            network_paths: Vec::new(),
            folder_views: HashMap::new(),
            context_menu: ContextMenuConfig::default(),
        }
    }
}

impl AppConfig {
    /// Resolves data directory using Startup.ini (portable mode by default if Startup.ini absent or points locally).
    pub fn resolve_data_dir() -> PathBuf {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));

        let startup_ini = exe_dir.join("Startup.ini");
        if let Ok(content) = fs::read_to_string(&startup_ini) {
            for line in content.lines() {
                let trimmed = line.trim();
                if let Some(val) = trimmed.strip_prefix("Path=").or_else(|| trimmed.strip_prefix("path=")) {
                    let expanded = expand_env_vars(val.trim());
                    let p = PathBuf::from(expanded);
                    if !p.as_os_str().is_empty() {
                        let _ = fs::create_dir_all(&p);
                        return p;
                    }
                }
            }
        }

        // Portable default: <exe_dir>/data
        let portable_dir = exe_dir.join("data");
        if fs::create_dir_all(&portable_dir).is_ok() {
            return portable_dir;
        }

        // Fallback to %APPDATA%\tplorer
        if let Ok(appdata) = std::env::var("APPDATA") {
            let p = PathBuf::from(appdata).join("tplorer");
            let _ = fs::create_dir_all(&p);
            return p;
        }
        exe_dir
    }

    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("tplorer.toml");
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(mut cfg) = toml::from_str::<AppConfig>(&text) {
                // Auto-repair stale Desktop/Documents/Downloads paths (e.g. OneDrive-relocated Desktop)
                for fav in &mut cfg.favorites {
                    if !Path::new(fav).exists() {
                        let lower = fav.to_lowercase();
                        if lower.ends_with("\\desktop") {
                            if let Some(real) = known_folder(&FOLDERID_Desktop) {
                                *fav = real;
                            }
                        } else if lower.ends_with("\\documents") {
                            if let Some(real) = known_folder(&FOLDERID_Documents) {
                                *fav = real;
                            }
                        } else if lower.ends_with("\\downloads") {
                            if let Some(real) = known_folder(&FOLDERID_Downloads) {
                                *fav = real;
                            }
                        }
                    }
                }
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self, data_dir: &Path) {
        let _ = fs::create_dir_all(data_dir);
        let path = data_dir.join("tplorer.toml");
        if let Ok(text) = toml::to_string_pretty(self) {
            let _ = fs::write(path, text);
        }
    }
}

fn expand_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let Some(end) = input[i + 1..].find('%') {
                let key = &input[i + 1..i + 1 + end];
                if let Ok(val) = std::env::var(key) {
                    out.push_str(&val);
                } else {
                    out.push('%');
                    out.push_str(key);
                    out.push('%');
                }
                i += end + 2;
                continue;
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}
