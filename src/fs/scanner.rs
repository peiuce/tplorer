use crate::fs::FileEntry;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Instant;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    FIND_FIRST_EX_LARGE_FETCH, FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW,
    FindNextFileW, GetDiskFreeSpaceExW, GetDiskFreeSpaceW, GetDriveTypeW, GetLogicalDrives,
    GetVolumeInformationW, WIN32_FIND_DATAW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PCWSTR;

pub const WM_SCAN_COMPLETE: u32 = 0x8001; // WM_APP + 1
pub const MY_COMPUTER_URI: &str = "computer://";

#[derive(Debug, Clone)]
pub struct DriveInfo {
    pub root_path: PathBuf,
    pub letter: char,
    pub display_name: String,
    pub drive_type: String,
    pub is_network: bool,
    pub is_system: bool,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub full_pct: f64,
    pub bytes_per_cluster: u32,
    pub vol_serial: String,
    pub file_system: String,
    pub offline: bool,
}

#[derive(Debug, Clone)]
pub struct ScanRequest {
    pub pane_idx: usize,
    pub tab_id: u64,
    pub generation: u64,
    pub path: PathBuf,
}

#[derive(Debug)]
#[allow(dead_code)]
pub struct ScanResult {
    pub pane_idx: usize,
    pub tab_id: u64,
    pub generation: u64,
    pub path: PathBuf,
    pub entries: Vec<FileEntry>,
    pub drives_info: Option<Vec<DriveInfo>>,
    pub elapsed_ms: f64,
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub error: Option<String>,
}

/// Normalizes a path to Windows extended-length format (`\\?\...` or `\\?\UNC\...`) for >260 char support.
pub fn to_long_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    if s.starts_with(r"\\?\") {
        s.into_owned()
    } else if let Some(unc) = s.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{}", unc)
    } else {
        format!(r"\\?\{}", s)
    }
}

pub fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;

/// Reads `HKCU\Network\<letter>\RemotePath` locally from Windows Registry (0.01ms, never touches network!).
fn read_mapped_network_remote_path(letter: char) -> Option<String> {
    let subkey = to_wide_null(&format!("Network\\{}", letter));
    let val_name = to_wide_null("RemotePath");
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return None;
        }
        let mut buf = [0u16; 512];
        let mut cb = (buf.len() * 2) as u32;
        let mut vtype = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(val_name.as_ptr()),
            None,
            Some(&mut vtype),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut cb),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if !ok || cb < 2 {
            return None;
        }
        let chars = (cb as usize / 2).min(buf.len());
        let len = buf[..chars].iter().position(|&c| c == 0).unwrap_or(chars);
        let s = String::from_utf16_lossy(&buf[..len]).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }
}

fn format_network_display_name(letter: char, remote_opt: Option<String>, vol_label: &str) -> String {
    if let Some(remote) = remote_opt {
        // e.g. `\\192.168.1.10\mmdata` -> `mmdata(\\192.168.1.10) (X:)`
        let trimmed = remote.trim_end_matches('\\');
        if let Some(rest) = trimmed.strip_prefix("\\\\") {
            if let Some(slash) = rest.find('\\') {
                let server = &rest[..slash];
                let share = &rest[slash + 1..];
                if !share.is_empty() {
                    return format!("{}(\\\\{}) ({}:)", share, server, letter);
                }
            }
        }
        return format!("{} ({}:)", trimmed, letter);
    }
    if !vol_label.is_empty() {
        format!("{} ({}:)", vol_label, letter)
    } else {
        format!("네트워크 드라이브 ({}:)", letter)
    }
}

fn query_single_drive_sync(letter: char, dtype: u32, sys_letter: char) -> DriveInfo {
    let root_str = format!("{}:\\", letter);
    let root_path = PathBuf::from(&root_str);
    let wide_root = to_wide_null(&root_str);
    let is_network = dtype == DRIVE_REMOTE;
    let is_system = letter.eq_ignore_ascii_case(&sys_letter);

    let drive_type = match dtype {
        DRIVE_FIXED => "로컬 디스크",
        DRIVE_REMOTE => "네트워크 드라이브",
        DRIVE_REMOVABLE => "이동식 디스크",
        DRIVE_CDROM => "CD-ROM",
        DRIVE_RAMDISK => "RAM 디스크",
        _ => "드라이브",
    }
    .to_string();

    let remote_path = if is_network {
        read_mapped_network_remote_path(letter)
    } else {
        None
    };

    let mut vol_buf = [0u16; 260];
    let mut fs_buf = [0u16; 64];
    let mut serial: u32 = 0;
    let vol_ok = unsafe {
        GetVolumeInformationW(
            PCWSTR(wide_root.as_ptr()),
            Some(&mut vol_buf),
            Some(&mut serial),
            None,
            None,
            Some(&mut fs_buf),
        )
        .is_ok()
    };

    let vol_label = if vol_ok {
        let len = vol_buf.iter().position(|&c| c == 0).unwrap_or(vol_buf.len());
        String::from_utf16_lossy(&vol_buf[..len]).trim().to_string()
    } else {
        String::new()
    };
    let file_system = if vol_ok {
        let len = fs_buf.iter().position(|&c| c == 0).unwrap_or(fs_buf.len());
        String::from_utf16_lossy(&fs_buf[..len]).trim().to_string()
    } else {
        String::new()
    };
    let vol_serial = if vol_ok && serial != 0 {
        format!("{:04X}-{:04X}", (serial >> 16) & 0xFFFF, serial & 0xFFFF)
    } else {
        String::new()
    };

    let (free_bytes, total_bytes) = get_disk_space(&root_path);
    let used_bytes = total_bytes.saturating_sub(free_bytes);
    let full_pct = if total_bytes > 0 {
        (used_bytes as f64 / total_bytes as f64) * 100.0
    } else {
        0.0
    };

    let mut spc = 0u32;
    let mut bps = 0u32;
    let mut free_cl = 0u32;
    let mut total_cl = 0u32;
    let bytes_per_cluster = unsafe {
        if GetDiskFreeSpaceW(
            PCWSTR(wide_root.as_ptr()),
            Some(&mut spc),
            Some(&mut bps),
            Some(&mut free_cl),
            Some(&mut total_cl),
        )
        .is_ok()
        {
            spc.saturating_mul(bps)
        } else {
            0
        }
    };

    let display_name = if is_network {
        format_network_display_name(letter, remote_path, &vol_label)
    } else if !vol_label.is_empty() {
        format!("{} ({}:)", vol_label, letter)
    } else {
        format!("{} ({}:)", drive_type, letter)
    };

    DriveInfo {
        root_path,
        letter,
        display_name,
        drive_type,
        is_network,
        is_system,
        total_bytes,
        used_bytes,
        free_bytes,
        full_pct,
        bytes_per_cluster,
        vol_serial,
        file_system,
        offline: !vol_ok && total_bytes == 0,
    }
}

/// Collects rich drive metrics for `My Computer` in parallel with a 2.5s per-network-drive timeout
/// so an offline NAS/SMB drive NEVER hangs the view!
pub fn collect_all_drives_info() -> Vec<DriveInfo> {
    let sys_letter = std::env::var("SystemDrive")
        .ok()
        .and_then(|s| s.chars().next())
        .unwrap_or('C')
        .to_ascii_uppercase();
    let mask = unsafe { GetLogicalDrives() };
    let mut targets: Vec<(char, u32)> = Vec::with_capacity(12);
    for i in 0..26u32 {
        if (mask & (1 << i)) != 0 {
            let letter = (b'A' + i as u8) as char;
            let wide = to_wide_null(&format!("{}:\\", letter));
            let dtype = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
            targets.push((letter, dtype));
        }
    }

    let mut receivers = Vec::with_capacity(targets.len());
    for (letter, dtype) in targets {
        let (tx, rx) = crossbeam_channel::bounded::<DriveInfo>(1);
        thread::spawn(move || {
            let _ = tx.send(query_single_drive_sync(letter, dtype, sys_letter));
        });
        receivers.push((letter, dtype, rx));
    }

    let deadline = Instant::now() + std::time::Duration::from_millis(2500);
    let mut out = Vec::with_capacity(receivers.len());
    for (letter, dtype, rx) in receivers {
        let rem = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(rem) {
            Ok(info) => out.push(info),
            Err(_) => {
                let is_network = dtype == DRIVE_REMOTE;
                let remote = if is_network {
                    read_mapped_network_remote_path(letter)
                } else {
                    None
                };
                out.push(DriveInfo {
                    root_path: PathBuf::from(format!("{}:\\", letter)),
                    letter,
                    display_name: if is_network {
                        format_network_display_name(letter, remote, "")
                    } else {
                        format!("드라이브 ({}:)", letter)
                    },
                    drive_type: if is_network {
                        "네트워크 드라이브".into()
                    } else {
                        "로컬 디스크".into()
                    },
                    is_network,
                    is_system: letter.eq_ignore_ascii_case(&sys_letter),
                    total_bytes: 0,
                    used_bytes: 0,
                    free_bytes: 0,
                    full_pct: 0.0,
                    bytes_per_cluster: 0,
                    vol_serial: String::new(),
                    file_system: "Offline".into(),
                    offline: true,
                });
            }
        }
    }
    // Sort: Local drives first (alphabetical), then Network drives (alphabetical) — matches Windows/XYplorer!
    out.sort_by(|a, b| a.is_network.cmp(&b.is_network).then(a.letter.cmp(&b.letter)));
    out
}

/// Formats byte size as comma-grouped GB with 2 decimals (e.g. `3,566.40 GB`, `930.37 GB`) for `My Computer`.
pub fn format_gb_exact(bytes: u64) -> String {
    if bytes == 0 {
        return String::new();
    }
    let gb = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if gb >= 0.01 {
        let formatted = format!("{:.2}", gb);
        if let Some((int_part, frac)) = formatted.split_once('.') {
            let mut with_commas = String::with_capacity(int_part.len() + 4);
            for (i, ch) in int_part.chars().rev().enumerate() {
                if i > 0 && i % 3 == 0 {
                    with_commas.push(',');
                }
                with_commas.push(ch);
            }
            let int_fmt: String = with_commas.chars().rev().collect();
            return format!("{}.{} GB", int_fmt, frac);
        }
        format!("{} GB", formatted)
    } else {
        crate::fs::format_size(bytes)
    }
}

/// Formats cluster byte size (e.g. `4096` -> `4 KB`, `1024` -> `1 KB`).
pub fn format_cluster_size(bytes: u32) -> String {
    if bytes == 0 {
        return String::new();
    }
    if bytes >= 1024 && bytes % 1024 == 0 {
        format!("{} KB", bytes / 1024)
    } else {
        format!("{} B", bytes)
    }
}

/// Returns `(local_drives, network_mapped_drives)` separated via Win32 `GetDriveTypeW`.
pub fn list_drives_categorized() -> (Vec<String>, Vec<String>) {
    let mask = unsafe { GetLogicalDrives() };
    let mut local = Vec::with_capacity(8);
    let mut network = Vec::with_capacity(4);
    for i in 0..26u32 {
        if (mask & (1 << i)) != 0 {
            let letter = (b'A' + i as u8) as char;
            let root = format!("{}:\\", letter);
            let wide = to_wide_null(&root);
            let dtype = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
            if dtype == DRIVE_REMOTE {
                network.push(root);
            } else {
                local.push(root);
            }
        }
    }
    (local, network)
}

pub fn get_disk_space(path: &Path) -> (u64, u64) {
    let wide = to_wide_null(&path.to_string_lossy());
    let mut free_avail = 0u64;
    let mut total = 0u64;
    let mut total_free = 0u64;
    unsafe {
        if GetDiskFreeSpaceExW(
            PCWSTR(wide.as_ptr()),
            Some(&mut free_avail),
            Some(&mut total),
            Some(&mut total_free),
        )
        .is_ok()
        {
            return (free_avail, total);
        }
    }
    (0, 0)
}

/// Fast shallow subfolder listing for the expandable Left Panel Folder Tree (`▸` / `▾`).
pub fn list_subfolders_fast(dir: &Path, max_items: usize) -> Vec<PathBuf> {
    let mut pattern = to_long_path(dir);
    if !pattern.ends_with('\\') {
        pattern.push('\\');
    }
    pattern.push('*');
    let wide = to_wide_null(&pattern);
    let mut data = WIN32_FIND_DATAW::default();
    let mut out = Vec::new();
    unsafe {
        let Ok(handle) = FindFirstFileExW(
            PCWSTR(wide.as_ptr()),
            FindExInfoBasic,
            &mut data as *mut _ as *mut _,
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        ) else {
            return out;
        };
        if handle.is_invalid() {
            return out;
        }
        loop {
            let attrs = data.dwFileAttributes;
            let is_dir = (attrs & 0x10) != 0;
            let is_hidden_sys = (attrs & 0x06) != 0;
            if is_dir && !is_hidden_sys {
                let len = data
                    .cFileName
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(data.cFileName.len());
                let name = String::from_utf16_lossy(&data.cFileName[..len]);
                if name != "." && name != ".." {
                    out.push(dir.join(name));
                    if out.len() >= max_items {
                        break;
                    }
                }
            }
            if FindNextFileW(handle, &mut data).is_err() {
                break;
            }
        }
        let _ = FindClose(handle);
    }
    out.sort_by(|a, b| a.to_string_lossy().to_lowercase().cmp(&b.to_string_lossy().to_lowercase()));
    out
}

/// Detects UNC (`\\server\share`) or mapped network drive paths so we can guard them with a timeout.
pub fn is_network_or_unc_path(path: &Path) -> bool {
    let s = path.to_string_lossy();
    if s.starts_with("\\\\") {
        return true;
    }
    let b = s.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        let root = to_wide_null(&format!("{}:\\", b[0] as char));
        let dtype = unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(PCWSTR(root.as_ptr())) };
        return dtype == 4; // DRIVE_REMOTE
    }
    false
}

/// Non-blocking directory scan wrapper with 2.5s timeout guard for offline network/NAS shares!
pub fn scan_directory_safe(path: &Path, cancel_gen: Option<(&AtomicU64, u64)>) -> Result<Vec<FileEntry>, String> {
    if !is_network_or_unc_path(path) {
        return scan_directory_sync(path, cancel_gen);
    }
    let p_clone = path.to_path_buf();
    let (tx, rx) = crossbeam_channel::bounded(1);
    std::thread::spawn(move || {
        let _ = tx.send(scan_directory_sync(&p_clone, None));
    });
    match rx.recv_timeout(std::time::Duration::from_millis(2500)) {
        Ok(res) => res,
        Err(_) => Err(format!("Network path timed out (offline?): {}", path.display())),
    }
}

/// Ultra-fast single-directory enumeration using `FindFirstFileExW(FindExInfoBasic, FIND_FIRST_EX_LARGE_FETCH)`.
pub fn scan_directory_sync(path: &Path, cancel_gen: Option<(&AtomicU64, u64)>) -> Result<Vec<FileEntry>, String> {
    let mut pattern = to_long_path(path);
    if !pattern.ends_with('\\') {
        pattern.push('\\');
    }
    pattern.push('*');

    let wide_pattern = to_wide_null(&pattern);
    let mut find_data = WIN32_FIND_DATAW::default();

    let handle: HANDLE = unsafe {
        FindFirstFileExW(
            PCWSTR(wide_pattern.as_ptr()),
            FindExInfoBasic,
            &mut find_data as *mut _ as *mut _,
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        )
    }
    .map_err(|e| format!("Failed to open directory: {}", e))?;

    let mut entries = Vec::with_capacity(256);
    let mut count = 0usize;

    unsafe {
        loop {
            // Periodically check cancellation token for instant abort on rapid folder switching
            if count & 0x3FF == 0 {
                if let Some((atom, expected)) = cancel_gen {
                    if atom.load(Ordering::Relaxed) != expected {
                        let _ = FindClose(handle);
                        return Ok(Vec::new());
                    }
                }
            }

            let name_len = find_data
                .cFileName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(find_data.cFileName.len());

            if name_len > 0 {
                let slice = &find_data.cFileName[..name_len];
                // Skip "." and ".."
                let is_dot = (name_len == 1 && slice[0] == b'.' as u16)
                    || (name_len == 2 && slice[0] == b'.' as u16 && slice[1] == b'.' as u16);

                if !is_dot {
                    let name = String::from_utf16_lossy(slice);
                    let size = ((find_data.nFileSizeHigh as u64) << 32)
                        | (find_data.nFileSizeLow as u64);
                    let modified = ((find_data.ftLastWriteTime.dwHighDateTime as u64) << 32)
                        | (find_data.ftLastWriteTime.dwLowDateTime as u64);
                    let created = ((find_data.ftCreationTime.dwHighDateTime as u64) << 32)
                        | (find_data.ftCreationTime.dwLowDateTime as u64);

                    entries.push(FileEntry::new(
                        name,
                        size,
                        modified,
                        created,
                        find_data.dwFileAttributes,
                        None,
                    ));
                }
            }

            count += 1;
            if FindNextFileW(handle, &mut find_data).is_err() {
                break;
            }
        }
        let _ = FindClose(handle);
    }

    Ok(entries)
}

pub struct ScannerWorker {
    tx: Sender<ScanRequest>,
    pub rx: Receiver<ScanResult>,
    latest_gen: [Arc<AtomicU64>; 2],
}

impl ScannerWorker {
    pub fn spawn(hwnd_raw: isize) -> Self {
        let (req_tx, req_rx) = unbounded::<ScanRequest>();
        let (res_tx, res_rx) = unbounded::<ScanResult>();
        let latest_gen = [Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0))];
        let gen_clone = [Arc::clone(&latest_gen[0]), Arc::clone(&latest_gen[1])];

        thread::Builder::new()
            .name("tplorer-scanner".into())
            .spawn(move || {
                while let Ok(req) = req_rx.recv() {
                    let pane = req.pane_idx.min(1);
                    if gen_clone[pane].load(Ordering::Relaxed) != req.generation {
                        continue;
                    }
                    let start = Instant::now();
                    if req.path == Path::new(MY_COMPUTER_URI) {
                        let drives = collect_all_drives_info();
                        let total_free: u64 = drives.iter().map(|d| d.free_bytes).sum();
                        let total_cap: u64 = drives.iter().map(|d| d.total_bytes).sum();
                        let _ = res_tx.send(ScanResult {
                            pane_idx: req.pane_idx,
                            tab_id: req.tab_id,
                            generation: req.generation,
                            path: req.path,
                            entries: Vec::new(),
                            drives_info: Some(drives),
                            elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
                            free_bytes: total_free,
                            total_bytes: total_cap,
                            error: None,
                        });
                        if hwnd_raw != 0 {
                            unsafe {
                                let _ = PostMessageW(
                                    HWND(hwnd_raw as *mut _),
                                    WM_SCAN_COMPLETE,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        }
                        continue;
                    }
                    let (free_bytes, total_bytes) = if is_network_or_unc_path(&req.path) {
                        (0, 0)
                    } else {
                        get_disk_space(&req.path)
                    };
                    match scan_directory_safe(&req.path, Some((&gen_clone[pane], req.generation))) {
                        Ok(entries) => {
                            if gen_clone[pane].load(Ordering::Relaxed) != req.generation {
                                continue;
                            }
                            let _ = res_tx.send(ScanResult {
                                pane_idx: req.pane_idx,
                                tab_id: req.tab_id,
                                generation: req.generation,
                                path: req.path,
                                entries,
                                drives_info: None,
                                elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
                                free_bytes,
                                total_bytes,
                                error: None,
                            });
                        }
                        Err(err) => {
                            let _ = res_tx.send(ScanResult {
                                pane_idx: req.pane_idx,
                                tab_id: req.tab_id,
                                generation: req.generation,
                                path: req.path,
                                entries: Vec::new(),
                                drives_info: None,
                                elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
                                free_bytes,
                                total_bytes,
                                error: Some(err),
                            });
                        }
                    }
                    if hwnd_raw != 0 {
                        unsafe {
                            let _ = PostMessageW(
                                HWND(hwnd_raw as *mut _),
                                WM_SCAN_COMPLETE,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                }
            })
            .expect("failed to spawn scanner thread");

        Self {
            tx: req_tx,
            rx: res_rx,
            latest_gen,
        }
    }

    pub fn request_scan(&self, pane_idx: usize, tab_id: u64, path: PathBuf) -> u64 {
        let pane = pane_idx.min(1);
        let generation = self.latest_gen[pane].fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.tx.send(ScanRequest {
            pane_idx: pane,
            tab_id,
            generation,
            path,
        });
        generation
    }
}
