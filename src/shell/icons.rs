use crate::fs::scanner::to_wide_null;
use std::collections::HashMap;
use std::path::Path;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_PROPERTIES, ID2D1Bitmap, ID2D1HwndRenderTarget,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON,
    SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};
use windows::core::PCWSTR;

/// Extension-keyed GPU bitmap cache for native Windows Shell icons (Zero disk I/O per file!).
pub struct IconCache {
    icons: HashMap<String, ID2D1Bitmap>,
    wic: Option<IWICImagingFactory>,
    preview_path: Option<String>,
    preview_bitmap: Option<(ID2D1Bitmap, u32, u32)>,
}

impl IconCache {
    pub fn new() -> Self {
        let wic = unsafe {
            CoCreateInstance::<_, IWICImagingFactory>(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()
        };
        Self {
            icons: HashMap::with_capacity(64),
            wic,
            preview_path: None,
            preview_bitmap: None,
        }
    }

    pub fn clear_device_resources(&mut self) {
        self.icons.clear();
        self.preview_bitmap = None;
        self.preview_path = None;
    }

    /// Returns a cached 16x16 native Windows Shell icon as a Direct2D GPU bitmap.
    /// - Uses fast zero-disk-I/O extension caching for standard files & folders.
    /// - Extracts the real per-file embedded icon for `.exe`, `.lnk`, `.ico`, `.cur`, `.url`, `.scr`, `.msi`!
    pub fn get_icon(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        is_dir: bool,
        ext_lower: &str,
        full_path: Option<&Path>,
    ) -> Option<&ID2D1Bitmap> {
        let is_per_file = !is_dir
            && matches!(
                ext_lower,
                "exe" | "lnk" | "ico" | "cur" | "url" | "scr" | "msi"
            );

        if is_per_file {
            if let Some(p) = full_path {
                let key = format!("path:{}", p.to_string_lossy().to_lowercase());
                if !self.icons.contains_key(&key) {
                    if self.icons.len() > 2048 {
                        self.icons.retain(|k, _| !k.starts_with("path:"));
                    }
                    if let Some(bmp) = extract_shell_icon_from_file(rt, p) {
                        self.icons.insert(key.clone(), bmp);
                    }
                }
                if self.icons.contains_key(&key) {
                    return self.icons.get(&key);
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
            if let Some(bmp) = extract_shell_icon_bitmap(rt, is_dir, &key) {
                self.icons.insert(key.clone(), bmp);
            }
        }
        self.icons.get(&key)
    }

    /// Loads or returns cached GPU preview bitmap for images (WIC), PDF (Windows.Data.Pdf), or Video/Office thumbnails (Shell).
    pub fn get_preview_image(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        path: &Path,
        allow_images: bool,
        allow_pdf: bool,
        allow_media: bool,
    ) -> Option<(&ID2D1Bitmap, u32, u32)> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        let is_wic_img = allow_images
            && matches!(
                ext.as_str(),
                "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" | "ico" | "tif" | "tiff"
            );
        let is_pdf = allow_pdf && ext == "pdf";
        let is_shell_thumb = allow_media
            && matches!(
                ext.as_str(),
                "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "m4v" | "svg" | "psd" | "docx" | "pptx" | "xlsx"
            );
        if !is_wic_img && !is_pdf && !is_shell_thumb {
            self.preview_path = None;
            self.preview_bitmap = None;
            return None;
        }

        let key = format!("{}|{}|{}|{}", path.to_string_lossy(), allow_images as u8, allow_pdf as u8, allow_media as u8);
        if self.preview_path.as_deref() != Some(key.as_str()) {
            self.preview_path = Some(key);
            self.preview_bitmap = if is_wic_img {
                self.wic
                    .as_ref()
                    .and_then(|w| load_wic_bitmap(w, rt, path))
            } else if is_pdf {
                self.wic
                    .as_ref()
                    .and_then(|w| load_pdf_page_bitmap(w, rt, path))
                    .or_else(|| load_shell_thumbnail_bitmap(rt, path, 512))
            } else {
                load_shell_thumbnail_bitmap(rt, path, 512)
            };
        }

        self.preview_bitmap
            .as_ref()
            .map(|(b, w, h)| (b, *w, *h))
    }
}

fn extract_shell_icon_from_file(
    rt: &ID2D1HwndRenderTarget,
    path: &Path,
) -> Option<ID2D1Bitmap> {
    let wide = to_wide_null(&path.to_string_lossy());
    let mut shfi = SHFILEINFOW::default();
    let flags = SHGFI_ICON | SHGFI_SMALLICON;
    unsafe {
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
        let bmp = hicon_to_d2d_bitmap(rt, shfi.hIcon);
        let _ = DestroyIcon(shfi.hIcon);
        bmp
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

fn load_wic_bitmap(
    wic: &IWICImagingFactory,
    rt: &ID2D1HwndRenderTarget,
    path: &Path,
) -> Option<(ID2D1Bitmap, u32, u32)> {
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
        let mut bw = 0u32;
        let mut bh = 0u32;
        frame.GetSize(&mut bw, &mut bh).ok()?;
        let converter = wic.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
        let bmp = rt.CreateBitmapFromWicBitmap(&converter, None).ok()?;
        Some((bmp, bw, bh))
    }
}

/// Renders Page 1 of any PDF file directly using Windows 10/11 built-in `Windows.Data.Pdf.PdfDocument`
/// (zero external DLLs, works without Adobe/PowerToys, completely immune to Win11 Preview Pane blocks!).
/// Runs WinRT async calls on a short-lived MTA thread to avoid STA re-entrancy deadlocks.
fn render_pdf_page1_png_bytes(path: &Path) -> Option<Vec<u8>> {
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
    use windows::core::HSTRING;

    let abs_path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let clean_path = abs_path
        .to_string_lossy()
        .trim_start_matches("\\\\?\\")
        .to_string();

    std::thread::spawn(move || -> Option<Vec<u8>> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let res = (|| -> windows::core::Result<Vec<u8>> {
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
        .ok();
        unsafe {
            CoUninitialize();
        }
        res
    })
    .join()
    .ok()
    .flatten()
}

fn load_pdf_page_bitmap(
    wic: &IWICImagingFactory,
    rt: &ID2D1HwndRenderTarget,
    path: &Path,
) -> Option<(ID2D1Bitmap, u32, u32)> {
    let bytes = render_pdf_page1_png_bytes(path)?;
    unsafe {
        let wic_stream = wic.CreateStream().ok()?;
        wic_stream.InitializeFromMemory(&bytes).ok()?;
        let decoder = wic
            .CreateDecoderFromStream(&wic_stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let mut bw = 0u32;
        let mut bh = 0u32;
        frame.GetSize(&mut bw, &mut bh).ok()?;
        let converter = wic.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
        let bmp = rt.CreateBitmapFromWicBitmap(&converter, None).ok()?;
        Some((bmp, bw, bh))
    }
}

/// Zero-dependency native Windows Shell Thumbnail loader (`IShellItemImageFactory`) for PDF, Video, SVG, Office docs.
/// Completely immune to Windows 11 Preview Pane MOTW blocks!
fn load_shell_thumbnail_bitmap(
    rt: &ID2D1HwndRenderTarget,
    path: &Path,
    max_dim: i32,
) -> Option<(ID2D1Bitmap, u32, u32)> {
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

        // Ensure opaque alpha if shell thumbnail returned 0 alpha channel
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

        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let bmp = rt
            .CreateBitmap(
                D2D_SIZE_U {
                    width: w as u32,
                    height: h as u32,
                },
                Some(pixels.as_ptr() as *const _),
                (w * 4) as u32,
                &props,
            )
            .ok()?;
        Some((bmp, w as u32, h as u32))
    }
}
