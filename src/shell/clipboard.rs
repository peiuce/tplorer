use crate::fs::scanner::to_wide_null;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{GENERIC_WRITE, HANDLE, HWND, POINT};
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, IWICImagingFactory,
    WICBitmapUsePremultipliedAlpha,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_BITMAP, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::{DROPFILES, DragQueryFileW, HDROP};
use windows::core::{PCWSTR, w};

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

fn timestamp_stamp() -> String {
    let st = unsafe { GetLocalTime() };
    format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

/// Smart Clipboard Paste (`Ctrl+V` when no files are in clipboard):
/// - If Windows clipboard holds a bitmap/screenshot (`CF_BITMAP`), saves it as `clipboard_YYYYMMDD_HHMMSS.png` via WIC!
/// - Else if Windows clipboard holds Unicode text (`CF_UNICODETEXT`), saves it as `clipboard_YYYYMMDD_HHMMSS.txt`!
/// - When `dest_dir` is a network/UNC path, stages the file in local `%TEMP%` and returns `Ok((temp_path, true))`
///   so the caller moves it asynchronously via `FileOpEngine` (zero network I/O on the UI thread!).
pub fn paste_clipboard_image_or_text_to_dir(
    hwnd: HWND,
    dest_dir: &Path,
) -> Option<Result<(PathBuf, bool), String>> {
    unsafe {
        let has_bmp = IsClipboardFormatAvailable(CF_BITMAP.0 as u32).is_ok();
        let has_txt = IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok();
        if !has_bmp && !has_txt {
            return None;
        }
        if OpenClipboard(hwnd).is_err() {
            return None;
        }

        let is_net = crate::fs::is_network_or_unc_path(dest_dir);
        let write_dir = if is_net {
            std::env::temp_dir()
        } else {
            dest_dir.to_path_buf()
        };

        let result = if has_bmp {
            if let Ok(hdata) = GetClipboardData(CF_BITMAP.0 as u32) {
                let hbmp = HBITMAP(hdata.0);
                let out_path = write_dir.join(format!("clipboard_{}.png", timestamp_stamp()));
                let save_res = save_hbitmap_as_png(hbmp, &out_path);
                Some(save_res.map(|()| (out_path, is_net)))
            } else {
                None
            }
        } else if has_txt {
            if let Ok(hdata) = GetClipboardData(CF_UNICODETEXT.0 as u32) {
                let hglobal = windows::Win32::Foundation::HGLOBAL(hdata.0);
                let ptr = GlobalLock(hglobal) as *const u16;
                if !ptr.is_null() {
                    let mut len = 0usize;
                    while len < 1_000_000 && *ptr.add(len) != 0 {
                        len += 1;
                    }
                    let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
                    let _ = GlobalUnlock(hglobal);
                    if text.trim().is_empty() {
                        None
                    } else {
                        let out_path = write_dir.join(format!("clipboard_{}.txt", timestamp_stamp()));
                        Some(
                            std::fs::write(&out_path, text)
                                .map(|()| (out_path, is_net))
                                .map_err(|e| e.to_string()),
                        )
                    }
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        let _ = CloseClipboard();
        result
    }
}

unsafe fn save_hbitmap_as_png(hbmp: HBITMAP, out_path: &Path) -> Result<(), String> {
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| e.to_string())?;
        let bmp = wic
            .CreateBitmapFromHBITMAP(hbmp, None, WICBitmapUsePremultipliedAlpha)
            .map_err(|e| e.to_string())?;
        let stream = wic.CreateStream().map_err(|e| e.to_string())?;
        let wide = to_wide_null(&out_path.to_string_lossy());
        stream
            .InitializeFromFilename(PCWSTR(wide.as_ptr()), GENERIC_WRITE.0)
            .map_err(|e| e.to_string())?;
        let encoder = wic
            .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())
            .map_err(|e| e.to_string())?;
        encoder
            .Initialize(
                &stream,
                windows::Win32::Graphics::Imaging::WICBitmapEncoderNoCache,
            )
            .map_err(|e| e.to_string())?;
        let mut frame = None;
        encoder
            .CreateNewFrame(&mut frame, std::ptr::null_mut())
            .map_err(|e| e.to_string())?;
        let frame = frame.ok_or_else(|| "WIC CreateNewFrame returned null".to_string())?;
        frame.Initialize(None).map_err(|e| e.to_string())?;
        frame
            .WriteSource(&bmp, std::ptr::null())
            .map_err(|e| e.to_string())?;
        frame.Commit().map_err(|e| e.to_string())?;
        encoder.Commit().map_err(|e| e.to_string())?;
        Ok(())
    }
}
