use crate::fs::FileEntry;
use crate::fs::scanner::scan_directory_sync;
use crossbeam_channel::{Receiver, Sender, unbounded};
use regex::Regex;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_SEARCH_RESULT: u32 = 0x8004; // WM_APP + 4

#[derive(Debug, Clone)]
pub struct SearchQuery {
    pub pane_idx: usize,
    pub tab_id: u64,
    pub root: PathBuf,
    pub pattern: String,
    pub max_depth: Option<usize>,
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
}

#[derive(Debug)]
pub struct SearchResultItem {
    pub pane_idx: usize,
    pub tab_id: u64,
    pub generation: u64,
    pub entries: Vec<FileEntry>,
    pub done: bool,
}

pub struct SearchWorker {
    tx: Sender<(u64, SearchQuery)>,
    pub rx: Receiver<SearchResultItem>,
    generation: Arc<AtomicU64>,
}

impl SearchWorker {
    pub fn spawn(hwnd_raw: isize) -> Self {
        let (q_tx, q_rx) = unbounded::<(u64, SearchQuery)>();
        let (r_tx, r_rx) = unbounded::<SearchResultItem>();
        let generation = Arc::new(AtomicU64::new(0));
        let gen_c = Arc::clone(&generation);

        thread::Builder::new()
            .name("tplorer-search".into())
            .spawn(move || {
                while let Ok((my_gen, query)) = q_rx.recv() {
                    if gen_c.load(Ordering::Relaxed) != my_gen {
                        continue;
                    }
                    let rx_opt = compile_search_regex(&query.pattern);
                    let q_lower = query.pattern.to_lowercase();

                    let mut stack: Vec<(PathBuf, usize)> = vec![(query.root.clone(), 0)];
                    let mut batch: Vec<FileEntry> = Vec::with_capacity(64);

                    while let Some((dir, depth)) = stack.pop() {
                        if gen_c.load(Ordering::Relaxed) != my_gen {
                            break;
                        }
                        let Ok(entries) = scan_directory_sync(&dir, None) else {
                            continue;
                        };
                        for mut e in entries {
                            let is_dir = e.is_dir();
                            let child_path = dir.join(&e.name);

                            if is_dir {
                                let allow_deeper = query
                                    .max_depth
                                    .map(|m| depth < m)
                                    .unwrap_or(true);
                                if allow_deeper {
                                    stack.push((child_path, depth + 1));
                                }
                            }

                            let name_ok = if let Some(ref rx) = rx_opt {
                                rx.is_match(&e.name)
                            } else {
                                e.name_lower.contains(&q_lower)
                            };

                            let size_ok = query.min_size.map(|m| e.size >= m).unwrap_or(true)
                                && query.max_size.map(|m| e.size <= m).unwrap_or(true);

                            if name_ok && size_ok {
                                e.parent_override = Some(dir.clone());
                                batch.push(e);
                                if batch.len() >= 128 {
                                    let _ = r_tx.send(SearchResultItem {
                                        pane_idx: query.pane_idx,
                                        tab_id: query.tab_id,
                                        generation: my_gen,
                                        entries: std::mem::take(&mut batch),
                                        done: false,
                                    });
                                    notify_search(hwnd_raw);
                                }
                            }
                        }
                    }

                    let _ = r_tx.send(SearchResultItem {
                        pane_idx: query.pane_idx,
                        tab_id: query.tab_id,
                        generation: my_gen,
                        entries: batch,
                        done: true,
                    });
                    notify_search(hwnd_raw);
                }
            })
            .expect("failed to spawn search thread");

        Self {
            tx: q_tx,
            rx: r_rx,
            generation,
        }
    }

    pub fn start_search(&self, query: SearchQuery) -> u64 {
        let g = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.tx.send((g, query));
        g
    }

    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }
}

fn compile_search_regex(pat: &str) -> Option<Regex> {
    let p = pat.trim();
    if let Some(raw) = p.strip_prefix('/') {
        return Regex::new(&format!("(?i){}", raw)).ok();
    }
    if p.contains('*') || p.contains('?') {
        let mut s = String::from("(?i)^");
        for ch in p.chars() {
            match ch {
                '*' => s.push_str(".*"),
                '?' => s.push('.'),
                _ => s.push_str(&regex::escape(&ch.to_string())),
            }
        }
        s.push('$');
        return Regex::new(&s).ok();
    }
    None
}

fn notify_search(hwnd_raw: isize) {
    if hwnd_raw != 0 {
        unsafe {
            let _ = PostMessageW(
                HWND(hwnd_raw as *mut _),
                WM_SEARCH_RESULT,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}
