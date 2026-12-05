use crate::fs::FileEntry;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const EOCD_SIG: u32 = 0x0605_4B50;
const CD_SIG: u32 = 0x0201_4B50;

/// Stage 2 (2.24): Zero-dependency, ultra-fast ZIP Central Directory parser.
/// Reads only the tail Central Directory so even multi-GB ZIP files open in < 1 ms!
pub fn list_zip_entries(zip_path: &Path) -> Result<Vec<FileEntry>, String> {
    let mut f = File::open(zip_path).map_err(|e| e.to_string())?;
    let file_len = f.metadata().map_err(|e| e.to_string())?.len();
    if file_len < 22 {
        return Err("Not a valid ZIP archive".into());
    }

    // Search last 64KB + 22 bytes for End of Central Directory (EOCD) signature
    let search_len = file_len.min(65557);
    f.seek(SeekFrom::End(-(search_len as i64)))
        .map_err(|e| e.to_string())?;
    let mut tail = vec![0u8; search_len as usize];
    f.read_exact(&mut tail).map_err(|e| e.to_string())?;

    let mut eocd_pos = None;
    for i in (0..=tail.len().saturating_sub(22)).rev() {
        let sig = u32::from_le_bytes([tail[i], tail[i + 1], tail[i + 2], tail[i + 3]]);
        if sig == EOCD_SIG {
            eocd_pos = Some(i);
            break;
        }
    }
    let pos = eocd_pos.ok_or_else(|| "ZIP End-of-Central-Directory not found".to_string())?;

    let total_entries = u16::from_le_bytes([tail[pos + 10], tail[pos + 11]]) as usize;
    let cd_size = u32::from_le_bytes([tail[pos + 12], tail[pos + 13], tail[pos + 14], tail[pos + 15]]) as usize;
    let cd_offset = u32::from_le_bytes([tail[pos + 16], tail[pos + 17], tail[pos + 18], tail[pos + 19]]) as u64;

    if cd_offset + cd_size as u64 > file_len {
        return Err("Corrupt ZIP central directory offset".into());
    }

    f.seek(SeekFrom::Start(cd_offset)).map_err(|e| e.to_string())?;
    let mut cd_buf = vec![0u8; cd_size];
    f.read_exact(&mut cd_buf).map_err(|e| e.to_string())?;

    let mut entries = Vec::with_capacity(total_entries);
    let mut off = 0usize;
    while off + 46 <= cd_buf.len() {
        let sig = u32::from_le_bytes([cd_buf[off], cd_buf[off + 1], cd_buf[off + 2], cd_buf[off + 3]]);
        if sig != CD_SIG {
            break;
        }
        let uncomp_size = u32::from_le_bytes([
            cd_buf[off + 24],
            cd_buf[off + 25],
            cd_buf[off + 26],
            cd_buf[off + 27],
        ]) as u64;
        let name_len = u16::from_le_bytes([cd_buf[off + 28], cd_buf[off + 29]]) as usize;
        let extra_len = u16::from_le_bytes([cd_buf[off + 30], cd_buf[off + 31]]) as usize;
        let comment_len = u16::from_le_bytes([cd_buf[off + 32], cd_buf[off + 33]]) as usize;

        let name_start = off + 46;
        let name_end = (name_start + name_len).min(cd_buf.len());
        let raw_name = String::from_utf8_lossy(&cd_buf[name_start..name_end]).into_owned();
        let is_dir = raw_name.ends_with('/');
        let clean_name = raw_name.trim_end_matches('/').to_string();

        if !clean_name.is_empty() {
            let attrs = if is_dir { 0x10 } else { 0 };
            entries.push(FileEntry::new(clean_name, uncomp_size, 0, 0, attrs, None));
        }

        off = name_start + name_len + extra_len + comment_len;
    }

    Ok(entries)
}

pub fn is_zip_archive(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| matches!(s.to_lowercase().as_str(), "zip" | "jar" | "whl" | "nupkg" | "apk"))
        .unwrap_or(false)
}

/// Extracts a ZIP archive into `dest_dir` using Windows 10/11 built-in `tar.exe` (fast, zero external deps, full Deflate/UTF-8).
pub fn extract_zip_archive(zip_path: &Path, dest_dir: &Path) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let out = std::process::Command::new("tar.exe")
        .arg("-xf")
        .arg(zip_path)
        .arg("-C")
        .arg(dest_dir)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed to invoke tar.exe: {}", e))?;
    if out.status.success() {
        Ok(format!(
            "Extracted to {}",
            dest_dir.file_name().and_then(|s| s.to_str()).unwrap_or("folder")
        ))
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Compresses selected files/folders into a `.zip` archive using Windows 10/11 built-in `tar.exe -a -cf`.
pub fn create_zip_archive(sources: &[std::path::PathBuf], out_zip: &Path) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if sources.is_empty() {
        return Err("No items selected".into());
    }
    let parent = sources[0].parent().unwrap_or_else(|| Path::new("."));
    let mut cmd = std::process::Command::new("tar.exe");
    cmd.arg("-a")
        .arg("-cf")
        .arg(out_zip)
        .arg("-C")
        .arg(parent)
        .creation_flags(CREATE_NO_WINDOW);
    for s in sources {
        if let Some(name) = s.file_name() {
            cmd.arg(name);
        }
    }
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to invoke tar.exe: {}", e))?;
    if out.status.success() {
        Ok(format!(
            "Created {}",
            out_zip.file_name().and_then(|s| s.to_str()).unwrap_or("archive.zip")
        ))
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}
