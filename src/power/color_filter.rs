use crate::config::ColorRgba;
use crate::fs::FileEntry;

/// Color Filters: highlights files by extension/category.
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
