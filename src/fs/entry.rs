use crate::config::ColorRgba;
use std::path::PathBuf;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Time::FileTimeToSystemTime;

pub const ATTR_HIDDEN: u32 = 0x0000_0002;
pub const ATTR_SYSTEM: u32 = 0x0000_0004;
pub const ATTR_DIRECTORY: u32 = 0x0000_0010;

/// Compact representation of a directory entry optimized for cache locality & low RAM.
#[derive(Debug, Clone)]
pub struct FileEntry {
    pub name: String,
    pub name_lower: String,
    /// Byte offset in `name` where extension begins (after '.'), or `name.len()` if none/dir.
    pub ext_start: usize,
    /// Optional parent directory override (used in Search / Branch / Paper Folder views).
    pub parent_override: Option<PathBuf>,
    pub size: u64,
    pub modified: u64,
    pub created: u64,
    pub attributes: u32,
}

impl FileEntry {
    pub fn new(
        name: String,
        size: u64,
        modified: u64,
        created: u64,
        attributes: u32,
        parent_override: Option<PathBuf>,
    ) -> Self {
        let is_dir = (attributes & ATTR_DIRECTORY) != 0;
        let ext_start = if is_dir {
            name.len()
        } else {
            match name.rfind('.') {
                Some(idx) if idx > 0 && idx + 1 < name.len() => idx + 1,
                _ => name.len(),
            }
        };
        let name_lower = name.to_lowercase();
        Self {
            name,
            name_lower,
            ext_start,
            parent_override,
            size,
            modified,
            created,
            attributes,
        }
    }

    #[inline]
    pub fn is_dir(&self) -> bool {
        (self.attributes & ATTR_DIRECTORY) != 0
    }

    #[inline]
    pub fn is_hidden(&self) -> bool {
        (self.attributes & ATTR_HIDDEN) != 0
    }

    #[inline]
    pub fn is_system(&self) -> bool {
        (self.attributes & ATTR_SYSTEM) != 0
    }

    #[inline]
    pub fn extension(&self) -> &str {
        if self.ext_start < self.name.len() {
            &self.name[self.ext_start..]
        } else {
            ""
        }
    }

    #[inline]
    pub fn extension_lower(&self) -> &str {
        if self.ext_start < self.name_lower.len() {
            &self.name_lower[self.ext_start..]
        } else {
            ""
        }
    }

    pub fn full_path(&self, current_dir: &std::path::Path) -> PathBuf {
        let base = if let Some(ref parent) = self.parent_override {
            parent.as_path()
        } else {
            current_dir
        };
        let s = base.to_string_lossy();
        let b = s.as_bytes();
        if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            PathBuf::from(format!("{}\\", s)).join(&self.name)
        } else {
            base.join(&self.name)
        }
    }
}

pub fn format_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    const GB: u64 = 1024 * MB;
    const TB: u64 = 1024 * GB;

    if bytes >= TB {
        format!("{:.2} TB", bytes as f64 / TB as f64)
    } else if bytes >= GB {
        format!("{:.2} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else {
        format!("{} B", bytes)
    }
}

/// Returns current UTC system time as a 64-bit Windows FILETIME (100-ns intervals since 1601).
pub fn current_filetime_u64() -> u64 {
    let ft = unsafe { GetSystemTimeAsFileTime() };
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

/// Formats file age as a soft Fluent 2 translucent pill badge (`(label, pill_bg, pill_fg)`).
pub fn format_age_badge(
    created_ft: u64,
    modified_ft: u64,
    now_ft: u64,
    is_dark: bool,
) -> Option<(String, ColorRgba, ColorRgba)> {
    let ref_ft = if modified_ft != 0 { modified_ft } else { created_ft };
    if ref_ft == 0 {
        return None;
    }
    let diff_100ns = now_ft.saturating_sub(ref_ft);
    let secs = diff_100ns / 10_000_000;
    let mins = secs / 60;
    let hours = mins / 60;
    let days = hours / 24;

    let (label, dark_bg, dark_fg, light_bg, light_fg) = if mins < 60 {
        let lbl = if mins < 1 { "<1m".to_string() } else { format!("{}m", mins) };
        (
            lbl,
            ColorRgba::from_hex(0xFBBF24, 0.16),
            ColorRgba::from_hex(0xFCD34D, 1.0),
            ColorRgba::from_hex(0xD97706, 0.12),
            ColorRgba::from_hex(0xB45309, 1.0),
        )
    } else if hours < 24 {
        (
            format!("{}h", hours),
            ColorRgba::from_hex(0x34D399, 0.15),
            ColorRgba::from_hex(0x6EE7B7, 1.0),
            ColorRgba::from_hex(0x059669, 0.12),
            ColorRgba::from_hex(0x047857, 1.0),
        )
    } else if days < 30 {
        (
            format!("{}d", days),
            ColorRgba::from_hex(0x38BDF8, 0.15),
            ColorRgba::from_hex(0x7DD3FC, 1.0),
            ColorRgba::from_hex(0x0284C7, 0.12),
            ColorRgba::from_hex(0x0369A1, 1.0),
        )
    } else if days < 365 {
        let months = (days / 30).max(1);
        (
            format!("{}mo", months),
            ColorRgba::from_hex(0xA78BFA, 0.15),
            ColorRgba::from_hex(0xC4B5FD, 1.0),
            ColorRgba::from_hex(0x7C3AED, 0.12),
            ColorRgba::from_hex(0x6D28D9, 1.0),
        )
    } else {
        let years = (days / 365).max(1);
        (
            format!("{}y", years),
            ColorRgba::from_hex(0x94A3B8, 0.14),
            ColorRgba::from_hex(0x94A3B8, 1.0),
            ColorRgba::from_hex(0x64748B, 0.12),
            ColorRgba::from_hex(0x475569, 1.0),
        )
    };

    if is_dark {
        Some((label, dark_bg, dark_fg))
    } else {
        Some((label, light_bg, light_fg))
    }
}

pub fn format_filetime(ft_u64: u64) -> String {
    if ft_u64 == 0 {
        return String::new();
    }
    let ft = FILETIME {
        dwLowDateTime: (ft_u64 & 0xFFFF_FFFF) as u32,
        dwHighDateTime: (ft_u64 >> 32) as u32,
    };
    let mut local_ft = FILETIME::default();
    let mut st = SYSTEMTIME::default();
    unsafe {
        if FileTimeToLocalFileTime(&ft, &mut local_ft).is_ok()
            && FileTimeToSystemTime(&local_ft, &mut st).is_ok()
        {
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02}",
                st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute
            );
        }
    }
    String::new()
}
