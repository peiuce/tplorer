use crate::fs::scanner::to_wide_null;
use std::path::PathBuf;
use windows::Win32::Foundation::{HANDLE, HWND, POINT};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_HDROP;
use windows::Win32::UI::Shell::{DROPFILES, DragQueryFileW, HDROP};
use windows::core::w;

const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_MOVE: u32 = 2;

/// Stage 1 (1.25): Copies file paths to the native Windows `CF_HDROP` clipboard so Ctrl+C/X/V
/// works seamlessly with Windows Explorer, Desktop, VS Code, and other apps.
pub fn copy_files_to_os_clipboard(hwnd: HWND, paths: &[PathBuf], is_cut: bool) -> bool {
    if paths.is_empty() {
        return false;
    }
    let mut wide_paths: Vec<u16> = Vec::new();
    for p in paths {
        let mut w = to_wide_null(&p.to_string_lossy());
        wide_paths.append(&mut w);
    }
    wide_paths.push(0); // double-null terminated

    let header_size = std::mem::size_of::<DROPFILES>();
    let total_bytes = header_size + wide_paths.len() * 2;

    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return false;
        }
        let _ = EmptyClipboard();

        let ok = if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes) {
            let ptr = GlobalLock(hmem) as *mut u8;
            if !ptr.is_null() {
                let df = DROPFILES {
                    pFiles: header_size as u32,
                    pt: POINT { x: 0, y: 0 },
                    fNC: false.into(),
                    fWide: true.into(),
                };
                std::ptr::write(ptr as *mut DROPFILES, df);
                std::ptr::copy_nonoverlapping(
                    wide_paths.as_ptr(),
                    ptr.add(header_size) as *mut u16,
                    wide_paths.len(),
                );
                let _ = GlobalUnlock(hmem);
                SetClipboardData(CF_HDROP.0 as u32, HANDLE(hmem.0)).is_ok()
            } else {
                false
            }
        } else {
            false
        };

        // Write Preferred DropEffect (Copy vs Cut/Move)
        let fmt = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if fmt != 0 {
            if let Ok(heff) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, 4) {
                let ptr = GlobalLock(heff) as *mut u32;
                if !ptr.is_null() {
                    *ptr = if is_cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
                    let _ = GlobalUnlock(heff);
                    let _ = SetClipboardData(fmt, HANDLE(heff.0));
                }
            }
        }

        let _ = CloseClipboard();
        ok
    }
}

/// Reads `CF_HDROP` file paths (and whether Cut/Move was requested) from the Windows clipboard.
pub fn read_files_from_os_clipboard(hwnd: HWND) -> Option<(Vec<PathBuf>, bool)> {
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return None;
        }
        let mut paths = Vec::new();
        let mut is_cut = false;

        if let Ok(hdata) = GetClipboardData(CF_HDROP.0 as u32) {
            let hdrop = HDROP(hdata.0);
            paths = extract_hdrop_paths(hdrop);
        }

        let fmt = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if fmt != 0 {
            if let Ok(heff) = GetClipboardData(fmt) {
                let ptr = GlobalLock(windows::Win32::Foundation::HGLOBAL(heff.0)) as *const u32;
                if !ptr.is_null() {
                    is_cut = (*ptr & DROPEFFECT_MOVE) != 0;
                    let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(heff.0));
                }
            }
        }

        let _ = CloseClipboard();
        if paths.is_empty() {
            None
        } else {
            Some((paths, is_cut))
        }
    }
}

/// Extracts all dropped file paths from a Win32 `HDROP` handle (shared by `WM_DROPFILES` and `CF_HDROP`).
pub fn extract_hdrop_paths(hdrop: HDROP) -> Vec<PathBuf> {
    let mut out = Vec::new();
    unsafe {
        let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, None);
            if len > 0 {
                let mut buf = vec![0u16; len as usize + 1];
                let got = DragQueryFileW(hdrop, i, Some(&mut buf));
                if got > 0 {
                    out.push(PathBuf::from(String::from_utf16_lossy(&buf[..got as usize])));
                }
            }
        }
    }
    out
}
