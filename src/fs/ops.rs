use crate::fs::scanner::{is_network_or_unc_path, to_long_path, to_wide_null};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, HWND, LPARAM, WPARAM,
};
use windows::Win32::System::IO::CancelSynchronousIo;
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread};
use windows::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW,
    SHFileOperationW,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PCWSTR;

pub const WM_COPY_PROGRESS: u32 = 0x8003; // WM_APP + 3
const LOCAL_COPY_BUF_SIZE: usize = 2 * 1024 * 1024; // 2 MB high-throughput buffer for local NVMe/SSD
const NET_COPY_BUF_SIZE: usize = 256 * 1024; // 256 KB responsive buffer for SMB / NAS drives
const PROGRESS_THROTTLE_MS: u64 = 100; // Max ~10 UI updates/sec (prevents WM_COPY_PROGRESS flooding)
const MEASURE_TIME_BUDGET_MS: u64 = 2000; // Cap pre-scan to 2s so huge/slow network folders start immediately
const NET_PROBE_TIMEOUT_MS: u64 = 3000; // Fail fast in 3s if NAS / VPN is offline

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpKind {
    Copy,
    Move,
    DeleteRecycle,
    DeletePermanent,
}

impl OpKind {
    pub fn verb(&self) -> &'static str {
        match self {
            OpKind::Copy => "Copying",
            OpKind::Move => "Moving",
            OpKind::DeleteRecycle | OpKind::DeletePermanent => "Deleting",
        }
    }
}

#[derive(Debug, Clone)]
pub struct FileOpCommand {
    pub kind: OpKind,
    pub sources: Vec<PathBuf>,
    pub dest_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct CopyJobProgress {
    pub active: bool,
    pub paused: bool,
    pub kind: OpKind,
    pub dest_name: String,
    pub current_file: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub files_done: usize,
    pub files_total: usize,
    pub speed_mb_s: f64,
    pub elapsed_ms: u64,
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
#[allow(dead_code)]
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

struct JobCtx<'a> {
    kind: OpKind,
    dest_name: String,
    start: Instant,
    last_emit: Instant,
    cancel: &'a AtomicBool,
    pause: &'a AtomicBool,
    cmd_rx: &'a Receiver<FileOpCommand>,
    prog_tx: &'a Sender<CopyJobProgress>,
    hwnd_raw: isize,
}

impl<'a> JobCtx<'a> {
    fn emit(
        &self,
        active: bool,
        paused: bool,
        current_file: String,
        bytes_done: u64,
        bytes_total: u64,
        files_done: usize,
        files_total: usize,
        finished_ok: Option<String>,
        error: Option<String>,
    ) {
        let elapsed_ms = self.start.elapsed().as_millis() as u64;
        let elapsed_s = (elapsed_ms as f64 / 1000.0).max(0.001);
        let speed_mb_s = (bytes_done as f64 / (1024.0 * 1024.0)) / elapsed_s;
        emit_progress(
            self.prog_tx,
            self.hwnd_raw,
            CopyJobProgress {
                active,
                paused,
                kind: self.kind,
                dest_name: self.dest_name.clone(),
                current_file,
                bytes_done,
                bytes_total,
                files_done,
                files_total,
                speed_mb_s,
                elapsed_ms,
                queued_jobs: self.cmd_rx.len(),
                finished_ok,
                error,
            },
        );
    }
}

/// Dedicated non-blocking background file operations engine.
/// Never blocks the UI thread, guards network paths with fast reachability timeouts,
/// adapts chunk size for SMB/NAS, throttles progress messages, and supports instant
/// kernel-level I/O cancellation via Win32 `CancelSynchronousIo`.
pub struct FileOpEngine {
    tx: Sender<FileOpCommand>,
    pub rx: Receiver<CopyJobProgress>,
    pub conflict_rx: Receiver<ConflictRequest>,
    conflict_reply_tx: Sender<ConflictReply>,
    pub cancel_flag: Arc<AtomicBool>,
    pub pause_flag: Arc<AtomicBool>,
    worker_thread_handle: Arc<AtomicIsize>,
}

impl FileOpEngine {
    pub fn spawn(hwnd_raw: isize) -> Self {
        let (cmd_tx, cmd_rx) = unbounded::<FileOpCommand>();
        let (prog_tx, prog_rx) = unbounded::<CopyJobProgress>();
        let (conflict_req_tx, conflict_req_rx) = unbounded::<ConflictRequest>();
        let (conflict_rep_tx, conflict_rep_rx) = unbounded::<ConflictReply>();
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let pause_flag = Arc::new(AtomicBool::new(false));
        let worker_thread_handle = Arc::new(AtomicIsize::new(0));

        let cancel_c = Arc::clone(&cancel_flag);
        let pause_c = Arc::clone(&pause_flag);
        let handle_c = Arc::clone(&worker_thread_handle);

        thread::Builder::new()
            .name("tplorer-fileops".into())
            .spawn(move || {
                // Capture real OS thread handle so UI can call CancelSynchronousIo on stalled SMB I/O!
                unsafe {
                    let mut dup = HANDLE::default();
                    if DuplicateHandle(
                        GetCurrentProcess(),
                        GetCurrentThread(),
                        GetCurrentProcess(),
                        &mut dup,
                        0,
                        false,
                        DUPLICATE_SAME_ACCESS,
                    )
                    .is_ok()
                    {
                        handle_c.store(dup.0 as isize, Ordering::Release);
                    }
                }

                let mut buf = vec![0u8; LOCAL_COPY_BUF_SIZE];
                while let Ok(cmd) = cmd_rx.recv() {
                    cancel_c.store(false, Ordering::SeqCst);
                    pause_c.store(false, Ordering::SeqCst);
                    let mut apply_all_conflict: Option<ConflictChoice> = None;

                    let dest_name = cmd
                        .dest_dir
                        .as_ref()
                        .map(|d| {
                            d.file_name()
                                .and_then(|n| n.to_str())
                                .filter(|s| !s.is_empty())
                                .map(|s| s.to_string())
                                .unwrap_or_else(|| d.to_string_lossy().into_owned())
                        })
                        .unwrap_or_default();

                    let mut ctx = JobCtx {
                        kind: cmd.kind,
                        dest_name,
                        start: Instant::now(),
                        last_emit: Instant::now() - Duration::from_secs(1),
                        cancel: &cancel_c,
                        pause: &pause_c,
                        cmd_rx: &cmd_rx,
                        prog_tx: &prog_tx,
                        hwnd_raw,
                    };

                    // Immediate initial feedback so the UI never looks unresponsive
                    ctx.emit(
                        true,
                        false,
                        "Preparing...".into(),
                        0,
                        0,
                        0,
                        cmd.sources.len().max(1),
                        None,
                        None,
                    );

                    // Pre-flight fast reachability check for network / UNC paths (3s timeout)
                    let mut preflight_err: Option<String> = None;
                    let mut any_network = false;
                    if let Some(ref dest_dir) = cmd.dest_dir {
                        if is_network_or_unc_path(dest_dir) {
                            any_network = true;
                            if let Err(e) = check_network_reachable(dest_dir, NET_PROBE_TIMEOUT_MS) {
                                preflight_err = Some(e);
                            }
                        }
                    }
                    if preflight_err.is_none() {
                        if let Some(first_src) = cmd.sources.first() {
                            if is_network_or_unc_path(first_src) {
                                any_network = true;
                                if let Err(e) =
                                    check_network_reachable(first_src, NET_PROBE_TIMEOUT_MS)
                                {
                                    preflight_err = Some(e);
                                }
                            }
                        }
                    }

                    if let Some(err) = preflight_err {
                        ctx.emit(
                            false,
                            false,
                            String::new(),
                            0,
                            0,
                            0,
                            cmd.sources.len().max(1),
                            None,
                            Some(err),
                        );
                        continue;
                    }

                    // Adaptive buffer slice: 256 KB for SMB/network paths, 2 MB for local drives
                    let chunk_len = if any_network {
                        NET_COPY_BUF_SIZE
                    } else {
                        LOCAL_COPY_BUF_SIZE
                    };
                    let active_buf = &mut buf[..chunk_len];

                    // Recycle Bin fast path for local paths (runs 100% off the UI thread!)
                    if cmd.kind == OpKind::DeleteRecycle && !any_network {
                        let count = cmd.sources.len();
                        ctx.emit(
                            true,
                            false,
                            format!("Moving {} item(s) to Recycle Bin...", count),
                            0,
                            0,
                            0,
                            count.max(1),
                            None,
                            None,
                        );
                        let res = delete_to_recycle_bin(&cmd.sources);
                        ctx.emit(
                            false,
                            false,
                            String::new(),
                            0,
                            0,
                            if res.is_ok() { count } else { 0 },
                            count.max(1),
                            if res.is_ok() {
                                Some(format!("Moved {} item(s) to Recycle Bin", count))
                            } else {
                                None
                            },
                            res.err(),
                        );
                        continue;
                    }

                    // Time-budgeted, cancellable pre-scan (max 2s so slow/massive NAS trees don't stall before byte 0)
                    let (files_total, bytes_total) = measure_sources_budgeted(&cmd.sources, &mut ctx);

                    let mut bytes_done = 0u64;
                    let mut files_done = 0usize;
                    let mut last_err: Option<String> = None;

                    for src in &cmd.sources {
                        if cancel_c.load(Ordering::Relaxed) {
                            break;
                        }
                        match cmd.kind {
                            OpKind::DeletePermanent | OpKind::DeleteRecycle => {
                                if let Err(e) =
                                    remove_recursive(src, &mut files_done, files_total, &mut ctx)
                                {
                                    last_err = Some(e);
                                }
                            }
                            OpKind::Copy | OpKind::Move => {
                                if let Some(ref dest_dir) = cmd.dest_dir {
                                    let file_name = match src.file_name() {
                                        Some(n) => n,
                                        None => continue,
                                    };
                                    let mut dst = dest_dir.join(file_name);

                                    // Prevent infinite recursion when copying/moving a folder into itself!
                                    if src.is_dir() && is_same_or_subpath(src, dest_dir) {
                                        last_err = Some(format!(
                                            "Cannot {} folder into itself: {}",
                                            cmd.kind.verb().to_lowercase(),
                                            src.display()
                                        ));
                                        continue;
                                    }

                                    let src_lp = PathBuf::from(to_long_path(src));
                                    let dst_lp_check = PathBuf::from(to_long_path(&dst));

                                    if dst == *src {
                                        dst = make_unique_copy_path(&dst);
                                    } else if dst_lp_check.exists()
                                        && !src_lp.is_dir()
                                        && !dst_lp_check.is_dir()
                                    {
                                        // Interactive Smart Overwrite Conflict Resolution (non-deadlocking!)
                                        let choice = if let Some(c) = apply_all_conflict {
                                            c
                                        } else {
                                            let src_sz = fs::metadata(&src_lp)
                                                .map(|m| m.len())
                                                .unwrap_or(0);
                                            let dst_sz = fs::metadata(&dst_lp_check)
                                                .map(|m| m.len())
                                                .unwrap_or(0);
                                            let _ = conflict_req_tx.send(ConflictRequest {
                                                src_path: src.clone(),
                                                dst_path: dst.clone(),
                                                src_size: src_sz,
                                                dst_size: dst_sz,
                                            });
                                            notify_ui(hwnd_raw);
                                            loop {
                                                if cancel_c.load(Ordering::Relaxed) {
                                                    break ConflictChoice::Cancel;
                                                }
                                                match conflict_rep_rx
                                                    .recv_timeout(Duration::from_millis(100))
                                                {
                                                    Ok(rep) => {
                                                        if rep.apply_to_all {
                                                            apply_all_conflict = Some(rep.choice);
                                                        }
                                                        break rep.choice;
                                                    }
                                                    Err(RecvTimeoutError::Timeout) => continue,
                                                    Err(RecvTimeoutError::Disconnected) => {
                                                        break ConflictChoice::Cancel;
                                                    }
                                                }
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
                                                cancel_c.store(true, Ordering::SeqCst);
                                                break;
                                            }
                                            ConflictChoice::Overwrite => {
                                                if cmd.kind == OpKind::Move {
                                                    let _ = fs::remove_file(&dst_lp_check);
                                                }
                                            }
                                        }
                                    }

                                    let dst_lp = PathBuf::from(to_long_path(&dst));

                                    // Fast-path: same-volume Move via instant MFT/SMB rename
                                    if cmd.kind == OpKind::Move && fs::rename(&src_lp, &dst_lp).is_ok()
                                    {
                                        files_done += 1;
                                        continue;
                                    }

                                    if let Err(e) = copy_recursive(
                                        src,
                                        &dst,
                                        active_buf,
                                        &mut bytes_done,
                                        &mut files_done,
                                        bytes_total,
                                        files_total,
                                        &mut ctx,
                                    ) {
                                        last_err = Some(e);
                                    } else if cmd.kind == OpKind::Move
                                        && !cancel_c.load(Ordering::Relaxed)
                                    {
                                        let mut dummy = 0usize;
                                        let _ =
                                            remove_recursive(src, &mut dummy, files_total, &mut ctx);
                                    }
                                }
                            }
                        }
                    }

                    let was_cancelled = cancel_c.load(Ordering::Relaxed);
                    let finished_msg = if was_cancelled {
                        Some(format!("Cancelled ({} item(s) done)", files_done))
                    } else if last_err.is_none() {
                        if cmd.kind == OpKind::DeleteRecycle && any_network {
                            Some(format!(
                                "Deleted {} network item(s) (no Recycle Bin)",
                                files_done
                            ))
                        } else {
                            Some(format!("Done ({} item(s))", files_done))
                        }
                    } else {
                        None
                    };

                    ctx.emit(
                        false,
                        false,
                        String::new(),
                        bytes_done,
                        bytes_total,
                        files_done,
                        files_total,
                        finished_msg,
                        if was_cancelled { None } else { last_err },
                    );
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
            worker_thread_handle,
        }
    }

    pub fn enqueue(&self, cmd: FileOpCommand) {
        let _ = self.tx.send(cmd);
    }

    pub fn reply_conflict(&self, reply: ConflictReply) {
        let _ = self.conflict_reply_tx.send(reply);
    }

    /// Immediately cancels the active file operation — including aborting any stalled
    /// synchronous SMB/network Win32 I/O via `CancelSynchronousIo`.
    pub fn cancel_current(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
        self.pause_flag.store(false, Ordering::SeqCst);
        let raw = self.worker_thread_handle.load(Ordering::Acquire);
        if raw != 0 {
            unsafe {
                let _ = CancelSynchronousIo(HANDLE(raw as *mut _));
            }
        }
    }
}

fn emit_progress(prog_tx: &Sender<CopyJobProgress>, hwnd_raw: isize, prog: CopyJobProgress) {
    let _ = prog_tx.send(prog);
    notify_ui(hwnd_raw);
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

/// Probes whether a network / UNC path is reachable within `timeout_ms` so offline NAS shares
/// fail cleanly in 3 seconds instead of hanging for 45–60s inside SMB.
fn check_network_reachable(path: &Path, timeout_ms: u64) -> Result<(), String> {
    if !is_network_or_unc_path(path) {
        return Ok(());
    }
    let probe = path.to_path_buf();
    let (tx, rx) = crossbeam_channel::bounded::<bool>(1);
    thread::spawn(move || {
        let lp = to_long_path(&probe);
        let ok = fs::symlink_metadata(&lp).is_ok()
            || probe
                .parent()
                .is_some_and(|p| fs::symlink_metadata(to_long_path(p)).is_ok());
        let _ = tx.send(ok);
    });
    match rx.recv_timeout(Duration::from_millis(timeout_ms)) {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!("Network path inaccessible: {}", path.display())),
        Err(_) => Err(format!(
            "Network path timed out ({}s, offline?): {}",
            (timeout_ms / 1000).max(1),
            path.display()
        )),
    }
}

fn is_same_or_subpath(src: &Path, dst_dir: &Path) -> bool {
    let mut s = src.to_string_lossy().to_lowercase();
    let mut d = dst_dir.to_string_lossy().to_lowercase();
    while s.ends_with('\\') && s.len() > 3 {
        s.pop();
    }
    while d.ends_with('\\') && d.len() > 3 {
        d.pop();
    }
    if d == s {
        return true;
    }
    if !s.ends_with('\\') {
        s.push('\\');
    }
    d.starts_with(&s)
}

/// Time-budgeted source measurement: caps pre-scan at 2 seconds and checks `cancel`
/// so copying/deleting massive network trees starts promptly in streaming mode instead of hanging.
fn measure_sources_budgeted(sources: &[PathBuf], ctx: &mut JobCtx<'_>) -> (usize, u64) {
    let deadline = Instant::now() + Duration::from_millis(MEASURE_TIME_BUDGET_MS);
    let mut last_emit = Instant::now();
    let mut count = 0usize;
    let mut bytes = 0u64;
    let mut stack: Vec<PathBuf> = sources.to_vec();

    while let Some(p) = stack.pop() {
        if ctx.cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
            return (count.max(1), 0);
        }
        let lp = to_long_path(&p);
        if let Ok(meta) = fs::symlink_metadata(&lp) {
            if meta.is_dir() {
                if let Ok(rd) = fs::read_dir(&lp) {
                    for entry in rd.flatten() {
                        if ctx.cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                            return (count.max(1), 0);
                        }
                        stack.push(entry.path());
                    }
                }
            } else {
                count += 1;
                bytes += meta.len();
            }
        }
        if last_emit.elapsed() >= Duration::from_millis(150) {
            last_emit = Instant::now();
            ctx.emit(
                true,
                false,
                format!("Scanning ({} files)...", count),
                0,
                0,
                0,
                count.max(1),
                None,
                None,
            );
        }
    }
    (count.max(1), bytes)
}

fn remove_recursive(
    target: &Path,
    files_done: &mut usize,
    files_total: usize,
    ctx: &mut JobCtx<'_>,
) -> Result<(), String> {
    if ctx.cancel.load(Ordering::Relaxed) {
        return Ok(());
    }
    while ctx.pause.load(Ordering::Relaxed) && !ctx.cancel.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(50));
    }

    let lp = PathBuf::from(to_long_path(target));
    let meta = fs::symlink_metadata(&lp).map_err(|e| format!("{}: {}", target.display(), e))?;

    if meta.is_dir() && !meta.file_type().is_symlink() {
        let rd = fs::read_dir(&lp).map_err(|e| format!("{}: {}", target.display(), e))?;
        for entry in rd.flatten() {
            if ctx.cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            remove_recursive(&entry.path(), files_done, files_total, ctx)?;
        }
        if ctx.cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        fs::remove_dir(&lp).map_err(|e| format!("{}: {}", target.display(), e))?;
    } else if meta.is_dir() {
        // Junction / directory symlink: remove link only, NEVER recurse into target!
        fs::remove_dir(&lp).map_err(|e| format!("{}: {}", target.display(), e))?;
    } else {
        fs::remove_file(&lp).map_err(|e| format!("{}: {}", target.display(), e))?;
    }

    *files_done += 1;
    if ctx.last_emit.elapsed() >= Duration::from_millis(PROGRESS_THROTTLE_MS) {
        ctx.last_emit = Instant::now();
        let fname = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        ctx.emit(
            true,
            false,
            fname,
            0,
            0,
            *files_done,
            files_total.max(*files_done),
            None,
            None,
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn copy_recursive(
    src: &Path,
    dst: &Path,
    buf: &mut [u8],
    bytes_done: &mut u64,
    files_done: &mut usize,
    bytes_total: u64,
    files_total: usize,
    ctx: &mut JobCtx<'_>,
) -> Result<(), String> {
    if ctx.cancel.load(Ordering::Relaxed) {
        return Ok(());
    }
    let src_lp = PathBuf::from(to_long_path(src));
    let dst_lp = PathBuf::from(to_long_path(dst));

    if src_lp.is_dir() {
        fs::create_dir_all(&dst_lp).map_err(|e| format!("{}: {}", dst.display(), e))?;
        for entry in fs::read_dir(&src_lp)
            .map_err(|e| format!("{}: {}", src.display(), e))?
            .flatten()
        {
            if ctx.cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            let child_src = entry.path();
            let child_dst = dst.join(entry.file_name());
            copy_recursive(
                &child_src,
                &child_dst,
                buf,
                bytes_done,
                files_done,
                bytes_total,
                files_total,
                ctx,
            )?;
        }
        Ok(())
    } else {
        let mut reader = File::open(&src_lp).map_err(|e| format!("{}: {}", src.display(), e))?;
        let mut writer = File::create(&dst_lp).map_err(|e| format!("{}: {}", dst.display(), e))?;
        let fname = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();

        let mut cancelled_mid_file = false;
        loop {
            if ctx.cancel.load(Ordering::Relaxed) {
                cancelled_mid_file = true;
                break;
            }
            if ctx.pause.load(Ordering::Relaxed) {
                ctx.emit(
                    true,
                    true,
                    fname.clone(),
                    *bytes_done,
                    bytes_total,
                    *files_done,
                    files_total,
                    None,
                    None,
                );
                while ctx.pause.load(Ordering::Relaxed) && !ctx.cancel.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(50));
                }
                if ctx.cancel.load(Ordering::Relaxed) {
                    cancelled_mid_file = true;
                    break;
                }
            }
            let n = match reader.read(buf) {
                Ok(n) => n,
                Err(_) if ctx.cancel.load(Ordering::Relaxed) => {
                    cancelled_mid_file = true;
                    break;
                }
                Err(e) => return Err(format!("{}: {}", src.display(), e)),
            };
            if n == 0 {
                break;
            }
            if let Err(e) = writer.write_all(&buf[..n]) {
                if ctx.cancel.load(Ordering::Relaxed) {
                    cancelled_mid_file = true;
                    break;
                }
                return Err(format!("{}: {}", dst.display(), e));
            }
            *bytes_done += n as u64;

            if ctx.last_emit.elapsed() >= Duration::from_millis(PROGRESS_THROTTLE_MS) {
                ctx.last_emit = Instant::now();
                ctx.emit(
                    true,
                    false,
                    fname.clone(),
                    *bytes_done,
                    bytes_total,
                    *files_done,
                    files_total,
                    None,
                    None,
                );
            }
        }

        drop(writer);
        if cancelled_mid_file {
            // Remove incomplete partial destination file so target isn't left corrupted
            let _ = fs::remove_file(&dst_lp);
            return Ok(());
        }

        *files_done += 1;
        Ok(())
    }
}

pub fn make_unique_copy_path(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = path.extension().and_then(|e| e.to_str());
    let max_tries = if is_network_or_unc_path(path) { 32 } else { 10_000 };
    for i in 1..max_tries {
        let candidate_name = match ext {
            Some(e) => format!("{} - Copy ({}).{}", stem, i, e),
            None => format!("{} - Copy ({})", stem, i),
        };
        let cand = parent.join(candidate_name);
        if !PathBuf::from(to_long_path(&cand)).exists() {
            return cand;
        }
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let fallback = match ext {
        Some(e) => format!("{} - Copy ({}).{}", stem, ts, e),
        None => format!("{} - Copy ({})", stem, ts),
    };
    parent.join(fallback)
}

/// Sends local files to Windows Recycle Bin using `SHFileOperationW` (called from background worker!).
pub fn delete_to_recycle_bin(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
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
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        fAnyOperationsAborted: false.into(),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };

    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("Recycle Bin delete failed (code {})", rc))
    }
}
