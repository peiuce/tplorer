use crate::config::ColorRgba;
use crate::fs::FileEntry;

/// Visual Filter presets (2.10)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualFilterPreset {
    All,
    Images,
    Code,
    Docs,
    Media,
    Archives,
}

impl VisualFilterPreset {
    pub fn cycle(self) -> Self {
        match self {
            Self::All => Self::Images,
            Self::Images => Self::Code,
            Self::Code => Self::Docs,
            Self::Docs => Self::Media,
            Self::Media => Self::Archives,
            Self::Archives => Self::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Images => "Img",
            Self::Code => "Code",
            Self::Docs => "Docs",
            Self::Media => "Media",
            Self::Archives => "Zip",
        }
    }

    pub fn filter_pattern(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Images => "*.png;*.jpg;*.jpeg;*.webp;*.gif;*.bmp;*.svg;*.ico",
            Self::Code => "*.rs;*.c;*.cpp;*.h;*.hpp;*.py;*.js;*.ts;*.tsx;*.json;*.toml;*.yaml;*.md",
            Self::Docs => "*.pdf;*.doc;*.docx;*.xls;*.xlsx;*.ppt;*.pptx;*.txt;*.csv;*.rtf",
            Self::Media => "*.mp4;*.mkv;*.avi;*.mov;*.mp3;*.wav;*.flac;*.ogg",
            Self::Archives => "*.zip;*.7z;*.rar;*.tar;*.gz;*.xz;*.zst",
        }
    }
}

/// Global Ghost Filter (2.11): hides clutter files/folders across all views when enabled.
#[derive(Debug, Clone)]
pub struct GhostFilter {
    pub enabled: bool,
    pub hide_dotfiles: bool,
    pub hidden_names: Vec<String>,
}

impl Default for GhostFilter {
    fn default() -> Self {
        Self {
            enabled: false,
            hide_dotfiles: true,
            hidden_names: vec![
                "desktop.ini".into(),
                "thumbs.db".into(),
                "$recycle.bin".into(),
                "system volume information".into(),
                "node_modules".into(),
            ],
        }
    }
}

impl GhostFilter {
    #[inline]
    pub fn should_hide(&self, entry: &FileEntry) -> bool {
        if !self.enabled {
            return false;
        }
        if self.hide_dotfiles && entry.name.starts_with('.') {
            return true;
        }
        self.hidden_names.iter().any(|n| entry.name_lower == *n)
    }
}

/// Color Filters (2.9): highlights files by extension/category.
pub struct ColorFilterEngine {
    pub enabled: bool,
}

impl Default for ColorFilterEngine {
    fn default() -> Self {
        Self { enabled: true }
    }
}

impl ColorFilterEngine {
    pub fn color_for(&self, entry: &FileEntry, is_dark: bool) -> Option<ColorRgba> {
        if !self.enabled || entry.is_dir() {
            return None;
        }
        let ext = entry.extension_lower();
        match ext {
            "exe" | "msi" | "bat" | "cmd" | "ps1" | "com" => Some(if is_dark {
                ColorRgba::from_hex(0x34D399, 1.0)
            } else {
                ColorRgba::from_hex(0x059669, 1.0)
            }),
            "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "iso" => Some(if is_dark {
                ColorRgba::from_hex(0xFB923C, 1.0)
            } else {
                ColorRgba::from_hex(0xEA580C, 1.0)
            }),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" => Some(if is_dark {
                ColorRgba::from_hex(0xC084FC, 1.0)
            } else {
                ColorRgba::from_hex(0x7C3AED, 1.0)
            }),
            "rs" | "c" | "cpp" | "h" | "py" | "js" | "ts" | "toml" | "json" => Some(if is_dark {
                ColorRgba::from_hex(0x38BDF8, 1.0)
            } else {
                ColorRgba::from_hex(0x0284C7, 1.0)
            }),
            "mp4" | "mkv" | "avi" | "mov" | "mp3" | "wav" | "flac" => Some(if is_dark {
                ColorRgba::from_hex(0xF472B6, 1.0)
            } else {
                ColorRgba::from_hex(0xDB2777, 1.0)
            }),
            _ => None,
        }
    }
}
