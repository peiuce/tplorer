use crate::fs::scanner::to_wide_null;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_PROPERTIES, ID2D1Bitmap, ID2D1HwndRenderTarget,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, GetFileAttributesW,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON,
    SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO, PostMessageW};
use windows::core::PCWSTR;

pub const WM_PREVIEW_READY: u32 = 0x8005; // WM_APP + 5

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PreviewKind {
    WicImage,
    Pdf,
    ShellThumb,
}

struct PreviewRequest {
    key: String,
    path: PathBuf,
    kind: PreviewKind,
    generation: u64,
    hwnd_raw: isize,
}

struct PreviewDecoded {
    key: String,
    pixels: Option<(Vec<u8>, u32, u32)>,
}

struct IconRequest {
    key: String,
    path: PathBuf,
    hwnd_raw: isize,
}

struct IconDecoded {
    key: String,
    pixels: Option<(Vec<u8>, u32, u32)>,
}

/// Extension-keyed GPU bitmap cache for native Windows Shell icons + non-blocking async preview & icon workers.
/// Per-file icon extraction (`.exe`, `.lnk`, `.ico`, etc.) NEVER runs on the UI thread so OneDrive cloud files,
/// broken shortcuts, and slow SMB shares can never pump COM STA messages or hang `WM_PAINT`.
pub struct IconCache {
    icons: HashMap<String, Option<ID2D1Bitmap>>,
    pending_icons: std::collections::HashSet<String>,
    icon_req_tx: Sender<IconRequest>,
    icon_res_rx: Receiver<IconDecoded>,
    preview_cache: HashMap<String, Option<(ID2D1Bitmap, u32, u32)>>,
    pending_key: Option<String>,
    req_tx: Sender<PreviewRequest>,
    res_rx: Receiver<PreviewDecoded>,
    latest_gen: Arc<AtomicU64>,
}

impl IconCache {
    pub fn new() -> Self {
        let (icon_req_tx, icon_req_rx) = unbounded::<IconRequest>();
        let (icon_res_tx, icon_res_rx) = unbounded::<IconDecoded>();
        thread::Builder::new()
            .name("tplorer-icons".into())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                while let Ok(first) = icon_req_rx.recv() {
                    let mut batch = vec![first];
                    while let Ok(more) = icon_req_rx.try_recv() {
                        batch.push(more);
                        if batch.len() >= 64 {
                            break;
                        }
                    }
                    let mut last_hwnd = 0isize;
                    for req in batch {
                        last_hwnd = req.hwnd_raw;
                        let pixels = extract_shell_icon_bgra_from_file(&req.path);
                        let _ = icon_res_tx.send(IconDecoded {
                            key: req.key,
                            pixels,
                        });
                    }
                    if last_hwnd != 0 {
                        unsafe {
                            let _ = PostMessageW(
                                HWND(last_hwnd as *mut _),
                                WM_PREVIEW_READY,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                }
                unsafe {
                    CoUninitialize();
                }
            })
            .expect("failed to spawn icon worker");

        let (req_tx, req_rx) = unbounded::<PreviewRequest>();
        let (res_tx, res_rx) = unbounded::<PreviewDecoded>();
        let latest_gen = Arc::new(AtomicU64::new(0));
        let gen_clone = Arc::clone(&latest_gen);

        thread::Builder::new()
            .name("tplorer-preview".into())
            .spawn(move || {
                // Single persistent MTA COM/WinRT apartment — NEVER repeatedly torn down!
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let wic = unsafe {
                    CoCreateInstance::<_, IWICImagingFactory>(
                        &CLSID_WICImagingFactory,
                        None,
                        CLSCTX_INPROC_SERVER,
                    )
                    .ok()
                };

                while let Ok(mut req) = req_rx.recv() {
                    // Coalesce burst requests (e.g. holding Up/Down arrow): keep ONLY the newest!
                    while let Ok(newer) = req_rx.try_recv() {
                        req = newer;
                    }
                    if gen_clone.load(Ordering::Relaxed) != req.generation {
                        continue;
                    }

                    // Gentle 75ms debounce for PDF / Shell thumbnails so rapid arrow scrolling
                    // skips intermediate files with 0ms work and zero WinRT/COM churn!
                    if req.kind != PreviewKind::WicImage {
                        let mut cancelled = false;
                        for _ in 0..5 {
                            thread::sleep(Duration::from_millis(15));
                            if gen_clone.load(Ordering::Relaxed) != req.generation {
                                cancelled = true;
                                break;
                            }
                        }
                        if cancelled {
                            continue;
                        }
                    }

                    let pixels = match req.kind {
                        PreviewKind::WicImage => wic.as_ref().and_then(|w| decode_wic_file_bgra(w, &req.path)),
                        PreviewKind::Pdf => wic
                            .as_ref()
                            .and_then(|w| decode_pdf_page1_bgra(w, &req.path))
                            .or_else(|| decode_shell_thumb_bgra(&req.path, 512)),
                        PreviewKind::ShellThumb => decode_shell_thumb_bgra(&req.path, 512),
                    };

                    if gen_clone.load(Ordering::Relaxed) != req.generation {
                        continue;
                    }
                    let hwnd_raw = req.hwnd_raw;
                    let _ = res_tx.send(PreviewDecoded {
                        key: req.key,
                        pixels,
                    });
                    if hwnd_raw != 0 {
                        unsafe {
                            let _ = PostMessageW(
                                HWND(hwnd_raw as *mut _),
                                WM_PREVIEW_READY,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                }

                drop(wic);
                unsafe {
                    CoUninitialize();
                }
            })
            .expect("failed to spawn preview worker");

        Self {
            icons: HashMap::with_capacity(64),
            pending_icons: std::collections::HashSet::with_capacity(32),
            icon_req_tx,
            icon_res_rx,
            preview_cache: HashMap::with_capacity(20),
            pending_key: None,
            req_tx,
            res_rx,
            latest_gen,
        }
    }

    pub fn clear_device_resources(&mut self) {
        self.icons.clear();
        self.pending_icons.clear();
        self.preview_cache.clear();
        self.pending_key = None;
    }

    /// Returns a cached 16x16 native Windows Shell icon as a Direct2D GPU bitmap (0ms on UI thread!).
    /// - Uses instant zero-disk-I/O extension caching (`SHGFI_USEFILEATTRIBUTES`) for standard files & folders.
    /// - Offloads real per-file embedded icon extraction (`.exe`, `.lnk`, `.ico`, `.cur`, `.url`, `.scr`, `.msi`)
    ///   to the background `tplorer-icons` MTA thread so OneDrive / Desktop `.lnk` / SMB never blocks or re-enters `WM_PAINT`!
    pub fn get_icon(
        &mut self,
        hwnd: HWND,
        rt: &ID2D1HwndRenderTarget,
        is_dir: bool,
        ext_lower: &str,
        full_path: Option<&Path>,
    ) -> Option<&ID2D1Bitmap> {
        // 1. Drain completed background per-file icon decodes & upload to GPU (< 0.05ms each)
        while let Ok(done) = self.icon_res_rx.try_recv() {
            self.pending_icons.remove(&done.key);
            if self.icons.len() > 2048 {
                self.icons.retain(|k, _| !k.starts_with("path:"));
            }
            let bmp = done
                .pixels
                .and_then(|(px, w, h)| upload_bgra_to_d2d(rt, &px, w, h));
            self.icons.insert(done.key, bmp);
        }

        let is_per_file = !is_dir
            && matches!(
                ext_lower,
                "exe" | "lnk" | "ico" | "cur" | "url" | "scr" | "msi"
            );

        if is_per_file {
            if let Some(p) = full_path {
                if !crate::fs::is_network_or_unc_path(p) {
                    let key = format!("path:{}", p.to_string_lossy().to_lowercase());
                    if self.icons.get(&key).is_some_and(|e| e.is_some()) {
                        return self.icons.get(&key).and_then(|o| o.as_ref());
                    }
                    if !self.icons.contains_key(&key) && self.pending_icons.insert(key.clone()) {
                        let _ = self.icon_req_tx.send(IconRequest {
                            key,
                            path: p.to_path_buf(),
                            hwnd_raw: hwnd.0 as isize,
                        });
                    }
                }
            }
        }

        let key = if is_dir {
            "<DIR>".to_string()
        } else if ext_lower.is_empty() {
            "<FILE>".to_string()
        } else {
            format!(".{}", ext_lower)
        };

        if !self.icons.contains_key(&key) {
            let bmp = extract_shell_icon_bitmap(rt, is_dir, &key);
            self.icons.insert(key.clone(), bmp);
        }
        self.icons.get(&key).and_then(|o| o.as_ref())
    }

    /// Non-blocking GPU preview getter (0.0ms on UI thread!).
    /// Uploads completed background decodes to GPU and queues new requests on the persistent worker thread.
    pub fn get_preview_image(
        &mut self,
        hwnd: HWND,
        rt: &ID2D1HwndRenderTarget,
        path: &Path,
        allow_images: bool,
        allow_pdf: bool,
        allow_media: bool,
    ) -> Option<(&ID2D1Bitmap, u32, u32)> {
        // 1. Drain any completed background decodes and upload BGRA pixels to GPU (< 0.2ms)
        while let Ok(done) = self.res_rx.try_recv() {
            if self.preview_cache.len() >= 16 {
                self.preview_cache.clear();
            }
            let bmp_opt = done
                .pixels
                .and_then(|(px, w, h)| upload_bgra_to_d2d(rt, &px, w, h).map(|b| (b, w, h)));
            if self.pending_key.as_deref() == Some(done.key.as_str()) {
                self.pending_key = None;
            }
            self.preview_cache.insert(done.key, bmp_opt);
        }

        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        let kind = if allow_images
            && matches!(
                ext.as_str(),
                "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" | "ico" | "tif" | "tiff"
            ) {
            PreviewKind::WicImage
        } else if allow_pdf && ext == "pdf" {
            PreviewKind::Pdf
        } else if allow_media
            && matches!(
                ext.as_str(),
                "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "m4v" | "svg" | "psd" | "docx" | "pptx" | "xlsx"
            ) {
            PreviewKind::ShellThumb
        } else {
            // Cancel any in-flight preview when moving to a non-visual file
            self.latest_gen.fetch_add(1, Ordering::Relaxed);
            self.pending_key = None;
            return None;
        };

        let key = format!(
            "{}|{}|{}|{}",
            path.to_string_lossy(),
            allow_images as u8,
            allow_pdf as u8,
            allow_media as u8
        );

        if let Some(entry) = self.preview_cache.get(&key) {
            return entry.as_ref().map(|(b, w, h)| (b, *w, *h));
        }

        if self.pending_key.as_deref() != Some(key.as_str()) {
            self.pending_key = Some(key.clone());
            let generation = self.latest_gen.fetch_add(1, Ordering::Relaxed) + 1;
            let _ = self.req_tx.send(PreviewRequest {
                key,
                path: path.to_path_buf(),
                kind,
                generation,
                hwnd_raw: hwnd.0 as isize,
            });
        }
        None
    }
}

/// Runs ONLY on the background `tplorer-icons` MTA thread (NEVER on UI thread!).
/// Skips OneDrive cloud-only placeholders (`OFFLINE` / `RECALL_ON_OPEN` / `RECALL_ON_DATA_ACCESS`)
/// so browsing OneDrive\Desktop never triggers cloud hydration or stalls.
fn extract_shell_icon_bgra_from_file(path: &Path) -> Option<(Vec<u8>, u32, u32)> {
    const ATTR_CLOUD_PLACEHOLDER: u32 = 0x0000_1000 | 0x0004_0000 | 0x0040_0000;
    let wide = to_wide_null(&path.to_string_lossy());
    unsafe {
        let attrs = GetFileAttributesW(PCWSTR(wide.as_ptr()));
        if attrs == u32::MAX || (attrs & ATTR_CLOUD_PLACEHOLDER) != 0 {
            return None;
        }
        let mut shfi = SHFILEINFOW::default();
        let flags = SHGFI_ICON | SHGFI_SMALLICON;
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        );
        if res == 0 || shfi.hIcon.is_invalid() {
            return None;
        }
        let bgra = hicon_to_bgra(shfi.hIcon);
        let _ = DestroyIcon(shfi.hIcon);
        bgra
    }
}

unsafe fn hicon_to_bgra(
    hicon: windows::Win32::UI::WindowsAndMessaging::HICON,
) -> Option<(Vec<u8>, u32, u32)> {
    let mut info = ICONINFO::default();
    unsafe {
        if GetIconInfo(hicon, &mut info).is_err() {
            return None;
        }
        let w = 16i32;
        let h = 16i32;
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            if !info.hbmColor.is_invalid() {
                let _ = DeleteObject(info.hbmColor);
            }
            if !info.hbmMask.is_invalid() {
                let _ = DeleteObject(info.hbmMask);
            }
            return None;
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let got = if !info.hbmColor.is_invalid() {
            GetDIBits(
                hdc,
                info.hbmColor,
                0,
                h as u32,
                Some(pixels.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };

        let _ = DeleteDC(hdc);
        if !info.hbmColor.is_invalid() {
            let _ = DeleteObject(info.hbmColor);
        }
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(info.hbmMask);
        }
        if got == 0 {
            return None;
        }

        // Premultiply alpha for Direct2D (handle icons with all-zero alpha channel)
        let any_alpha = pixels.chunks_exact(4).any(|px| px[3] != 0);
        for px in pixels.chunks_exact_mut(4) {
            if !any_alpha {
                if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                    px[3] = 255;
                }
            } else {
                let a = px[3] as u16;
                px[0] = ((px[0] as u16 * a) / 255) as u8;
                px[1] = ((px[1] as u16 * a) / 255) as u8;
                px[2] = ((px[2] as u16 * a) / 255) as u8;
            }
        }
        Some((pixels, w as u32, h as u32))
    }
}

fn extract_shell_icon_bitmap(
    rt: &ID2D1HwndRenderTarget,
    is_dir: bool,
    ext_key: &str,
) -> Option<ID2D1Bitmap> {
    let dummy_name = if is_dir {
        "folder".to_string()
    } else if ext_key.starts_with('.') {
        format!("file{}", ext_key)
    } else {
        "file".to_string()
    };
    let wide = to_wide_null(&dummy_name);
    let mut shfi = SHFILEINFOW::default();
    let attrs = if is_dir {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        FILE_ATTRIBUTE_NORMAL
    };
    let flags = SHGFI_ICON | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES;

    unsafe {
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            attrs,
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        );
        if res == 0 || shfi.hIcon.is_invalid() {
            return None;
        }
        let bmp = hicon_to_d2d_bitmap(rt, shfi.hIcon);
        let _ = DestroyIcon(shfi.hIcon);
        bmp
    }
}

unsafe fn hicon_to_d2d_bitmap(
    rt: &ID2D1HwndRenderTarget,
    hicon: windows::Win32::UI::WindowsAndMessaging::HICON,
) -> Option<ID2D1Bitmap> {
    let mut info = ICONINFO::default();
    unsafe {
        if GetIconInfo(hicon, &mut info).is_err() {
            return None;
        }
        let w = 16i32;
        let h = 16i32;
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            if !info.hbmColor.is_invalid() {
                let _ = DeleteObject(info.hbmColor);
            }
            if !info.hbmMask.is_invalid() {
                let _ = DeleteObject(info.hbmMask);
            }
            return None;
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let got = if !info.hbmColor.is_invalid() {
            GetDIBits(
                hdc,
                info.hbmColor,
                0,
                h as u32,
                Some(pixels.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };

        let _ = DeleteDC(hdc);
        if !info.hbmColor.is_invalid() {
            let _ = DeleteObject(info.hbmColor);
        }
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(info.hbmMask);
        }
        if got == 0 {
            return None;
        }

        // Premultiply alpha for Direct2D (handle icons with all-zero alpha channel)
        let any_alpha = pixels.chunks_exact(4).any(|px| px[3] != 0);
        for px in pixels.chunks_exact_mut(4) {
            if !any_alpha {
                if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                    px[3] = 255;
                }
            } else {
                let a = px[3] as u16;
                px[0] = ((px[0] as u16 * a) / 255) as u8;
                px[1] = ((px[1] as u16 * a) / 255) as u8;
                px[2] = ((px[2] as u16 * a) / 255) as u8;
            }
        }

        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };

        rt.CreateBitmap(
            D2D_SIZE_U {
                width: w as u32,
                height: h as u32,
            },
            Some(pixels.as_ptr() as *const _),
            (w * 4) as u32,
            &props,
        )
        .ok()
    }
}

fn upload_bgra_to_d2d(
    rt: &ID2D1HwndRenderTarget,
    pixels: &[u8],
    w: u32,
    h: u32,
) -> Option<ID2D1Bitmap> {
    if w == 0 || h == 0 || pixels.len() < (w as usize * h as usize * 4) {
        return None;
    }
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    unsafe {
        rt.CreateBitmap(
            D2D_SIZE_U { width: w, height: h },
            Some(pixels.as_ptr() as *const _),
            w * 4,
            &props,
        )
        .ok()
    }
}

fn wic_frame_to_bgra(
    wic: &IWICImagingFactory,
    frame: &windows::Win32::Graphics::Imaging::IWICBitmapFrameDecode,
) -> Option<(Vec<u8>, u32, u32)> {
    unsafe {
        let mut bw = 0u32;
        let mut bh = 0u32;
        frame.GetSize(&mut bw, &mut bh).ok()?;
        if bw == 0 || bh == 0 {
            return None;
        }
        // Downscale huge images (> 1280px) on the worker thread for low memory & instant GPU upload
        let max_dim = 1280u32;
        let (tw, th, src_bmp): (u32, u32, windows::Win32::Graphics::Imaging::IWICBitmapSource) =
            if bw > max_dim || bh > max_dim {
                let scale = (max_dim as f32 / bw as f32).min(max_dim as f32 / bh as f32);
                let nw = ((bw as f32 * scale).round() as u32).max(1);
                let nh = ((bh as f32 * scale).round() as u32).max(1);
                let scaler = wic.CreateBitmapScaler().ok()?;
                scaler
                    .Initialize(
                        frame,
                        nw,
                        nh,
                        windows::Win32::Graphics::Imaging::WICBitmapInterpolationModeFant,
                    )
                    .ok()?;
                (nw, nh, scaler.into())
            } else {
                (bw, bh, frame.clone().into())
            };

        let converter = wic.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &src_bmp,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
        let stride = tw * 4;
        let mut pixels = vec![0u8; (stride * th) as usize];
        converter.CopyPixels(std::ptr::null(), stride, &mut pixels).ok()?;
        Some((pixels, tw, th))
    }
}

fn decode_wic_file_bgra(wic: &IWICImagingFactory, path: &Path) -> Option<(Vec<u8>, u32, u32)> {
    let wide = to_wide_null(&path.to_string_lossy());
    unsafe {
        let decoder = wic
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                windows::Win32::Foundation::GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        wic_frame_to_bgra(wic, &frame)
    }
}

/// Renders Page 1 of any PDF file on the persistent MTA worker thread using Windows 10/11 built-in
/// `Windows.Data.Pdf.PdfDocument` and decodes to 32bpp premultiplied BGRA via WIC.
fn decode_pdf_page1_bgra(wic: &IWICImagingFactory, path: &Path) -> Option<(Vec<u8>, u32, u32)> {
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
    use windows::core::HSTRING;

    let abs_path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let clean_path = abs_path
        .to_string_lossy()
        .trim_start_matches("\\\\?\\")
        .to_string();

    let bytes = (|| -> windows::core::Result<Vec<u8>> {
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(clean_path))?.get()?;
        let doc = PdfDocument::LoadFromFileAsync(&file)?.get()?;
        if doc.PageCount()? == 0 {
            return Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL));
        }
        let page = doc.GetPage(0)?;
        let stream = InMemoryRandomAccessStream::new()?;
        let opts = PdfPageRenderOptions::new()?;
        opts.SetDestinationWidth(800)?;
        page.RenderWithOptionsToStreamAsync(&stream, &opts)?.get()?;
        let size = stream.Size()? as u32;
        if size == 0 {
            return Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL));
        }
        stream.Seek(0)?;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        reader.LoadAsync(size)?.get()?;
        let mut buf = vec![0u8; size as usize];
        reader.ReadBytes(&mut buf)?;
        Ok(buf)
    })()
    .ok()?;

    unsafe {
        let wic_stream = wic.CreateStream().ok()?;
        wic_stream.InitializeFromMemory(&bytes).ok()?;
        let decoder = wic
            .CreateDecoderFromStream(&wic_stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        wic_frame_to_bgra(wic, &frame)
    }
}

/// Zero-dependency native Windows Shell Thumbnail loader (`IShellItemImageFactory`) on worker thread.
fn decode_shell_thumb_bgra(path: &Path, max_dim: i32) -> Option<(Vec<u8>, u32, u32)> {
    let wide = to_wide_null(&path.to_string_lossy());
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
        let hbmp: HBITMAP = factory
            .GetImage(
                SIZE { cx: max_dim, cy: max_dim },
                SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        if hbmp.is_invalid() {
            return None;
        }

        let mut bm = BITMAP::default();
        let got_obj = GetObjectW(
            hbmp,
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut _),
        );
        if got_obj == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
            let _ = DeleteObject(hbmp);
            return None;
        }
        let w = bm.bmWidth;
        let h = bm.bmHeight;

        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            let _ = DeleteObject(hbmp);
            return None;
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let lines = GetDIBits(
            hdc,
            hbmp,
            0,
            h as u32,
            Some(pixels.as_mut_ptr() as *mut _),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(hdc);
        let _ = DeleteObject(hbmp);
        if lines == 0 {
            return None;
        }

        let any_alpha = pixels.chunks_exact(4).any(|px| px[3] != 0);
        if !any_alpha {
            for px in pixels.chunks_exact_mut(4) {
                px[3] = 255;
            }
        } else {
            for px in pixels.chunks_exact_mut(4) {
                let a = px[3] as u16;
                px[0] = ((px[0] as u16 * a) / 255) as u8;
                px[1] = ((px[1] as u16 * a) / 255) as u8;
                px[2] = ((px[2] as u16 * a) / 255) as u8;
            }
        }

        Some((pixels, w as u32, h as u32))
    }
}
