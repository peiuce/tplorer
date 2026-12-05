use crate::fs::scanner::{to_long_path, to_wide_null};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_ATTRIBUTES,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    ReadDirectoryChangesW,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PCWSTR;

pub const WM_DIR_CHANGED: u32 = 0x8002; // WM_APP + 2

/// Lightweight real-time directory watcher backed by `ReadDirectoryChangesW`.
pub struct DirWatcher {
    stop_flag: Arc<AtomicBool>,
    watched_path: Option<PathBuf>,
}

impl DirWatcher {
    pub fn new() -> Self {
        Self {
            stop_flag: Arc::new(AtomicBool::new(false)),
            watched_path: None,
        }
    }

    pub fn watch(&mut self, pane_idx: usize, path: &Path, hwnd_raw: isize) {
        if self.watched_path.as_deref() == Some(path) {
            return;
        }
        // Signal previous watcher to stop
        self.stop_flag.store(true, Ordering::Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        self.stop_flag = Arc::clone(&stop);
        self.watched_path = Some(path.to_path_buf());

        let watch_path = path.to_path_buf();
        thread::Builder::new()
            .name(format!("tplorer-watch-{}", pane_idx))
            .spawn(move || {
                let wide = to_wide_null(&to_long_path(&watch_path));
                let handle: HANDLE = match unsafe {
                    CreateFileW(
                        PCWSTR(wide.as_ptr()),
                        FILE_LIST_DIRECTORY.0,
                        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                        None,
                        OPEN_EXISTING,
                        FILE_FLAG_BACKUP_SEMANTICS,
                        None,
                    )
                } {
                    Ok(h) => h,
                    Err(_) => return,
                };

                let mut buf = vec![0u8; 16 * 1024];
                let mut bytes_returned = 0u32;
                let filter = FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_SIZE
                    | FILE_NOTIFY_CHANGE_LAST_WRITE
                    | FILE_NOTIFY_CHANGE_ATTRIBUTES;

                while !stop.load(Ordering::Relaxed) {
                    let ok = unsafe {
                        ReadDirectoryChangesW(
                            handle,
                            buf.as_mut_ptr() as *mut _,
                            buf.len() as u32,
                            false,
                            filter,
                            Some(&mut bytes_returned),
                            None,
                            None,
                        )
                    };
                    if ok.is_err() || stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if bytes_returned > 0 && hwnd_raw != 0 {
                        unsafe {
                            let _ = PostMessageW(
                                HWND(hwnd_raw as *mut _),
                                WM_DIR_CHANGED,
                                WPARAM(pane_idx),
                                LPARAM(0),
                            );
                        }
                    }
                }

                unsafe {
                    let _ = CloseHandle(handle);
                }
            })
            .ok();
    }
}

impl Drop for DirWatcher {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }
}
