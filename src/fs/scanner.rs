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
    FindNextFileW, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, WIN32_FIND_DATAW,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PCWSTR;

pub const WM_SCAN_COMPLETE: u32 = 0x8001; // WM_APP + 1

#[derive(Debug, Clone)]
pub struct ScanRequest {
    pub pane_idx: usize,
    pub tab_id: u64,
    pub generation: u64,
    pub path: PathBuf,
}

#[derive(Debug)]
pub struct ScanResult {
    pub pane_idx: usize,
    pub tab_id: u64,
    pub generation: u64,
    pub path: PathBuf,
    pub entries: Vec<FileEntry>,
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

const DRIVE_REMOTE: u32 = 4;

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
