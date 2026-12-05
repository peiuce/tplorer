use crate::fs::scanner::to_wide_null;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Instant;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Shell::{FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_SILENT, SHFILEOPSTRUCTW, SHFileOperationW};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PCWSTR;

pub const WM_COPY_PROGRESS: u32 = 0x8003; // WM_APP + 3
const COPY_BUF_SIZE: usize = 2 * 1024 * 1024; // 2 MB high-throughput copy buffer

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpKind {
    Copy,
    Move,
    DeletePermanent,
}

#[derive(Debug, Clone)]
pub struct FileOpCommand {
    pub kind: OpKind,
    pub sources: Vec<PathBuf>,
    pub dest_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct CopyJobProgress {
    pub active: bool,
    pub kind: OpKind,
    pub current_file: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub files_done: usize,
    pub files_total: usize,
    pub speed_mb_s: f64,
    pub queued_jobs: usize,
    pub finished_ok: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictChoice {
    Overwrite,
    Skip,
    KeepBoth,
    Cancel,
}

#[derive(Debug, Clone)]
pub struct ConflictRequest {
    pub src_path: PathBuf,
    pub dst_path: PathBuf,
    pub src_size: u64,
    pub dst_size: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct ConflictReply {
    pub choice: ConflictChoice,
    pub apply_to_all: bool,
}

/// Dedicated background file operations engine (replaces XYcopy.exe with zero-overhead native threads & sequential queue).
pub struct FileOpEngine {
    tx: Sender<FileOpCommand>,
    pub rx: Receiver<CopyJobProgress>,
    pub conflict_rx: Receiver<ConflictRequest>,
    conflict_reply_tx: Sender<ConflictReply>,
    pub cancel_flag: Arc<AtomicBool>,
    pub pause_flag: Arc<AtomicBool>,
}

impl FileOpEngine {
    pub fn spawn(hwnd_raw: isize) -> Self {
        let (cmd_tx, cmd_rx) = unbounded::<FileOpCommand>();
        let (prog_tx, prog_rx) = unbounded::<CopyJobProgress>();
        let (conflict_req_tx, conflict_req_rx) = unbounded::<ConflictRequest>();
        let (conflict_rep_tx, conflict_rep_rx) = unbounded::<ConflictReply>();
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let pause_flag = Arc::new(AtomicBool::new(false));
        let cancel_c = Arc::clone(&cancel_flag);
        let pause_c = Arc::clone(&pause_flag);

        thread::Builder::new()
            .name("tplorer-fileops".into())
            .spawn(move || {
                let mut buf = vec![0u8; COPY_BUF_SIZE];
                while let Ok(cmd) = cmd_rx.recv() {
                    cancel_c.store(false, Ordering::Relaxed);
                    let mut apply_all_conflict: Option<ConflictChoice> = None;
                    let start = Instant::now();
                    let queued = cmd_rx.len();

                    let (files_total, bytes_total) = measure_sources(&cmd.sources);
                    let mut bytes_done = 0u64;
                    let mut files_done = 0usize;
                    let mut last_err: Option<String> = None;

                    for src in &cmd.sources {
                        if cancel_c.load(Ordering::Relaxed) {
                            break;
                        }
                        match cmd.kind {
                            OpKind::DeletePermanent => {
                                let res = if src.is_dir() {
                                    fs::remove_dir_all(src)
                                } else {
                                    fs::remove_file(src)
                                };
                                if let Err(e) = res {
                                    last_err = Some(e.to_string());
                                }
                                files_done += 1;
                            }
                            OpKind::Copy | OpKind::Move => {
                                if let Some(ref dest_dir) = cmd.dest_dir {
                                    let file_name = match src.file_name() {
                                        Some(n) => n,
                                        None => continue,
                                    };
                                    let mut dst = dest_dir.join(file_name);
                                    if dst == *src {
                                        dst = make_unique_copy_path(&dst);
                                    } else if dst.exists() && !src.is_dir() && !dst.is_dir() {
                                        // Interactive Smart Overwrite Conflict Resolution!
                                        let choice = if let Some(c) = apply_all_conflict {
                                            c
                                        } else {
                                            let src_sz = fs::metadata(src).map(|m| m.len()).unwrap_or(0);
                                            let dst_sz = fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
                                            let _ = conflict_req_tx.send(ConflictRequest {
                                                src_path: src.clone(),
                                                dst_path: dst.clone(),
                                                src_size: src_sz,
                                                dst_size: dst_sz,
                                            });
                                            notify_ui(hwnd_raw);
                                            match conflict_rep_rx.recv() {
                                                Ok(rep) => {
                                                    if rep.apply_to_all {
                                                        apply_all_conflict = Some(rep.choice);
                                                    }
                                                    rep.choice
                                                }
                                                Err(_) => ConflictChoice::Cancel,
                                            }
                                        };
                                        match choice {
                                            ConflictChoice::Skip => {
                                                files_done += 1;
                                                continue;
                                            }
                                            ConflictChoice::KeepBoth => {
                                                dst = make_unique_copy_path(&dst);
                                            }
                                            ConflictChoice::Cancel => {
                                                cancel_c.store(true, Ordering::Relaxed);
                                                break;
                                            }
                                            ConflictChoice::Overwrite => {
                                                if cmd.kind == OpKind::Move {
                                                    let _ = fs::remove_file(&dst);
                                                }
                                            }
                                        }
                                    }

                                    // Fast-path: same-volume Move via instant MFT rename
                                    if cmd.kind == OpKind::Move && fs::rename(src, &dst).is_ok() {
                                        files_done += 1;
                                        continue;
                                    }

                                    if let Err(e) = copy_recursive(
                                        src,
                                        &dst,
                                        &mut buf,
                                        &cancel_c,
                                        &pause_c,
                                        &mut bytes_done,
                                        &mut files_done,
                                        bytes_total,
                                        files_total,
                                        cmd.kind,
                                        queued,
                                        start,
                                        &prog_tx,
                                        hwnd_raw,
                                    ) {
                                        last_err = Some(e);
                                    } else if cmd.kind == OpKind::Move && !cancel_c.load(Ordering::Relaxed) {
                                        if src.is_dir() {
                                            let _ = fs::remove_dir_all(src);
                                        } else {
                                            let _ = fs::remove_file(src);
                                        }
                                    }
                                }
                            }
                        }
                    }

                    let elapsed = start.elapsed().as_secs_f64().max(0.001);
                    let _ = prog_tx.send(CopyJobProgress {
                        active: false,
                        kind: cmd.kind,
                        current_file: String::new(),
                        bytes_done,
                        bytes_total,
                        files_done,
                        files_total,
                        speed_mb_s: (bytes_done as f64 / (1024.0 * 1024.0)) / elapsed,
                        queued_jobs: cmd_rx.len(),
                        finished_ok: if last_err.is_none() {
                            Some(format!("Done ({} items)", files_done))
                        } else {
                            None
                        },
                        error: last_err,
                    });
                    notify_ui(hwnd_raw);
                }
            })
            .expect("failed to spawn fileops thread");

        Self {
            tx: cmd_tx,
            rx: prog_rx,
            conflict_rx: conflict_req_rx,
            conflict_reply_tx: conflict_rep_tx,
            cancel_flag,
            pause_flag,
        }
    }

    pub fn enqueue(&self, cmd: FileOpCommand) {
        let _ = self.tx.send(cmd);
    }

    pub fn reply_conflict(&self, reply: ConflictReply) {
        let _ = self.conflict_reply_tx.send(reply);
    }
}

fn notify_ui(hwnd_raw: isize) {
    if hwnd_raw != 0 {
        unsafe {
            let _ = PostMessageW(
                HWND(hwnd_raw as *mut _),
                WM_COPY_PROGRESS,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

fn measure_sources(sources: &[PathBuf]) -> (usize, u64) {
    let mut count = 0usize;
    let mut bytes = 0u64;
    let mut stack: Vec<PathBuf> = sources.to_vec();
    while let Some(p) = stack.pop() {
        if let Ok(meta) = fs::symlink_metadata(&p) {
            if meta.is_dir() {
                if let Ok(rd) = fs::read_dir(&p) {
                    for entry in rd.flatten() {
                        stack.push(entry.path());
                    }
                }
            } else {
                count += 1;
                bytes += meta.len();
            }
        }
    }
    (count.max(1), bytes)
}

#[allow(clippy::too_many_arguments)]
fn copy_recursive(
    src: &Path,
    dst: &Path,
    buf: &mut [u8],
    cancel: &AtomicBool,
    pause: &AtomicBool,
    bytes_done: &mut u64,
    files_done: &mut usize,
    bytes_total: u64,
    files_total: usize,
    kind: OpKind,
    queued: usize,
    start: Instant,
    prog_tx: &Sender<CopyJobProgress>,
    hwnd_raw: isize,
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(());
    }
    if src.is_dir() {
        fs::create_dir_all(dst).map_err(|e| e.to_string())?;
        for entry in fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
            let child_src = entry.path();
            let child_dst = dst.join(entry.file_name());
            copy_recursive(
                &child_src,
                &child_dst,
                buf,
                cancel,
                pause,
                bytes_done,
                files_done,
                bytes_total,
                files_total,
                kind,
                queued,
                start,
                prog_tx,
                hwnd_raw,
            )?;
        }
        Ok(())
    } else {
        let mut reader = File::open(src).map_err(|e| format!("{}: {}", src.display(), e))?;
        let mut writer = File::create(dst).map_err(|e| format!("{}: {}", dst.display(), e))?;
        let fname = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();

        loop {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            while pause.load(Ordering::Relaxed) && !cancel.load(Ordering::Relaxed) {
                thread::sleep(std::time::Duration::from_millis(50));
            }
            let n = reader.read(buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            *bytes_done += n as u64;

            let elapsed = start.elapsed().as_secs_f64().max(0.001);
            let _ = prog_tx.send(CopyJobProgress {
                active: true,
                kind,
                current_file: fname.clone(),
                bytes_done: *bytes_done,
                bytes_total,
                files_done: *files_done,
                files_total,
                speed_mb_s: (*bytes_done as f64 / (1024.0 * 1024.0)) / elapsed,
                queued_jobs: queued,
                finished_ok: None,
                error: None,
            });
            notify_ui(hwnd_raw);
        }
        *files_done += 1;
        Ok(())
    }
}

pub fn make_unique_copy_path(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = path.extension().and_then(|e| e.to_str());
    for i in 1..10_000 {
        let candidate_name = match ext {
            Some(e) => format!("{} - Copy ({}).{}", stem, i, e),
            None => format!("{} - Copy ({})", stem, i),
        };
        let cand = parent.join(candidate_name);
        if !cand.exists() {
            return cand;
        }
    }
    path.to_path_buf()
}

/// Sends files to Windows Recycle Bin using `SHFileOperationW`.
pub fn delete_to_recycle_bin(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    // Double-null-terminated UTF-16 list
    let mut wide_list: Vec<u16> = Vec::new();
    for p in paths {
        let mut w = to_wide_null(&p.to_string_lossy());
        wide_list.append(&mut w);
    }
    wide_list.push(0);

    let mut op = SHFILEOPSTRUCTW {
        hwnd: HWND::default(),
        wFunc: FO_DELETE,
        pFrom: PCWSTR(wide_list.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT).0 as u16,
        fAnyOperationsAborted: false.into(),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };

    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("SHFileOperationW failed with code {}", rc))
    }
}
