use crate::config::ColorRgba;
use std::path::PathBuf;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Time::FileTimeToSystemTime;

pub const ATTR_READONLY: u32 = 0x0000_0001;
pub const ATTR_HIDDEN: u32 = 0x0000_0002;
pub const ATTR_SYSTEM: u32 = 0x0000_0004;
pub const ATTR_DIRECTORY: u32 = 0x0000_0010;
pub const ATTR_ARCHIVE: u32 = 0x0000_0020;
pub const ATTR_REPARSE: u32 = 0x0000_0400;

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
    pub fn is_readonly(&self) -> bool {
        (self.attributes & ATTR_READONLY) != 0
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

/// Formats file age from `created` (or fallback `modified`) FILETIME in OneCommander style:
/// `y` (year), `m` (month), `d` (days), `h` (hours), `'` (minutes) + matching pastel badge color.
pub fn format_age_badge(created_ft: u64, modified_ft: u64, now_ft: u64) -> Option<(String, ColorRgba)> {
    let ref_ft = if created_ft != 0 { created_ft } else { modified_ft };
    if ref_ft == 0 {
        return None;
    }
    let diff_100ns = now_ft.saturating_sub(ref_ft);
    let secs = diff_100ns / 10_000_000;
    let mins = secs / 60;
    let hours = mins / 60;
    let days = hours / 24;

    if mins < 1 {
        Some(("<1'".to_string(), ColorRgba::from_hex(0xE07474, 1.0)))
    } else if mins < 60 {
        // Minutes: warm coral/reddish-pink
        Some((format!("{}'", mins), ColorRgba::from_hex(0xD87B7B, 1.0)))
    } else if hours < 24 {
        // Hours: warm amber/tan (e.g. `2h 35'` or `19h`)
        let rem_m = mins % 60;
        let label = if hours < 6 && rem_m > 0 {
            format!("{}h {}'", hours, rem_m)
        } else {
            format!("{}h", hours)
        };
        let color = if hours < 6 {
            ColorRgba::from_hex(0xD9A982, 1.0)
        } else {
            ColorRgba::from_hex(0xDFC786, 1.0)
        };
        Some((label, color))
    } else if days < 30 {
        // Days: soft pastel yellow
        Some((format!("{}d", days), ColorRgba::from_hex(0xF1EB8B, 1.0)))
    } else if days < 365 {
        // Months: cool pastel blue
        let months = (days / 30).max(1);
        Some((format!("{}m", months), ColorRgba::from_hex(0x8BB5F8, 1.0)))
    } else {
        // Years: soft lavender/pale purple
        let years = (days / 365).max(1);
        Some((format!("{}y", years), ColorRgba::from_hex(0xDDD4F6, 1.0)))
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
