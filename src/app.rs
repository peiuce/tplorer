use crate::config::{
    AppConfig, FolderViewSetting, PaneLayoutMode, SortColumn, SortDirection, Theme, ThemeMode,
    ViewMode,
};
use crate::fs::{
    ConflictChoice, ConflictReply, ConflictRequest, CopyJobProgress, DirWatcher, DriveInfo,
    FileEntry, FileOpCommand, FileOpEngine, InstantIndex, MY_COMPUTER_URI, OpKind, ScannerWorker,
    SearchQuery, SearchWorker, UndoRecord, UndoStack, apply_filter_and_sort,
    is_network_or_unc_path, list_drives_categorized, list_subfolders_fast,
};
use crate::power::{
    ColorFilterEngine, LabelColor, MiniTree, PaperFolder, TagStore, compute_md5_file,
    compute_sha256_file,
};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputFocus {
    List,
    AddressBar,
    FilterBox,
    SearchBox,
    RenameInline,
    CommandPalette,
    SettingsModal,
    AddNetworkPath,
    ConflictModal,
    BatchRenameModal,
    QuickJumpModal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftPanelMode {
    Tree,
    Paper,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelResizeKind {
    Tree,
    Preview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    PreviewCols,
    ContextMenu,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiTarget {
    ToolbarBtn(&'static str),
    LeftModeTab(LeftPanelMode),
    LeftItem(usize),
    LeftTreeToggle(String),
    QuickAccessAdd,
    NetworkAdd,
    PaneTab(usize, usize),
    PaneTabClose(usize, usize),
    PaneNewTab(usize),
    ColHeader(usize, usize),
    ColResize(usize, usize),
    TreeSplitter,
    PreviewSplitter,
    Breadcrumb(usize),
    PaletteRow(usize),
    SettingsTab(SettingsTab),
    SettingsRow(String),
    SettingsDeleteTool(usize),
    SettingsAddTool,
    SettingsOpenToml,
    ConflictBtn(&'static str),
    BatchRenameField(usize),
    BatchRenameBtn(&'static str),
    QuickJumpRow(usize),
    StatusPauseOp,
    StatusCancelOp,
    ProgressCardToggle,
}

#[derive(Debug, Clone)]
pub struct TabState {
    pub id: u64,
    pub path: PathBuf,
    pub custom_label: Option<String>,
    pub locked: bool,
    pub pinned: bool,
    pub is_search_tab: bool,
    pub is_branch_view: bool,
    pub is_paper_view: bool,
    pub is_archive_view: bool,
    pub is_computer_view: bool,
    pub search_query: String,
    pub entries: Vec<FileEntry>,
    pub computer_drives: Vec<DriveInfo>,
    pub visible_indices: Vec<usize>,
    pub selected: HashSet<usize>,
    pub cursor: usize,
    pub scroll_y: f32,
    pub sort_col: SortColumn,
    pub sort_dir: SortDirection,
    pub view_mode: ViewMode,
    pub live_filter: String,
    pub history_back: Vec<PathBuf>,
    pub history_forward: Vec<PathBuf>,
    pub last_scan_ms: f64,
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub folder_sizes: std::collections::HashMap<String, u64>,
    pub max_folder_size: u64,
    pub loading: bool,
    pub error: Option<String>,
    pub pending_select_name: Option<String>,
}

/// Normalizes bare Windows drive paths like `D:` to `D:\` so `.join("books")` never becomes `D:books`.
pub fn normalize_dir_path(path: PathBuf) -> PathBuf {
    let s = path.to_string_lossy();
    let bytes = s.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return PathBuf::from(format!("{}\\", s));
    }
    path
}

/// Normalizes a folder path into a consistent lowercase lookup key for per-folder view/sort memory.
fn folder_view_key(path: &Path) -> String {
    let mut s = path.to_string_lossy().to_lowercase();
    while s.ends_with('\\') && s.len() > 3 {
        s.pop();
    }
    s
}

impl TabState {
    pub fn new(id: u64, path: PathBuf, cfg: &AppConfig) -> Self {
        let path = normalize_dir_path(path);
        let key = folder_view_key(&path);
        let (view_mode, sort_col, sort_dir) = if let Some(fvs) = cfg.folder_views.get(&key) {
            (fvs.view_mode, fvs.sort_col, fvs.sort_dir)
        } else {
            (cfg.default_view_mode, cfg.default_sort_col, cfg.default_sort_dir)
        };
        let is_computer_view = path == Path::new(MY_COMPUTER_URI);
        Self {
            id,
            path,
            custom_label: None,
            locked: false,
            pinned: false,
            is_search_tab: false,
            is_branch_view: false,
            is_paper_view: false,
            is_archive_view: false,
            is_computer_view,
            search_query: String::new(),
            entries: Vec::new(),
            computer_drives: Vec::new(),
            visible_indices: Vec::new(),
            selected: HashSet::new(),
            cursor: 0,
            scroll_y: 0.0,
            sort_col,
            sort_dir,
            view_mode,
            live_filter: String::new(),
            history_back: Vec::new(),
            history_forward: Vec::new(),
            last_scan_ms: 0.0,
            free_bytes: 0,
            total_bytes: 0,
            folder_sizes: std::collections::HashMap::new(),
            max_folder_size: 0,
            loading: true,
            error: None,
            pending_select_name: None,
        }
    }

    pub fn title(&self) -> String {
        if let Some(ref lbl) = self.custom_label {
            return lbl.clone();
        }
        if self.is_computer_view {
            return "My Computer".to_string();
        }
        if self.is_paper_view {
            return "Paper Folder".to_string();
        }
        if self.is_search_tab {
            return format!("Find: {}", self.search_query);
        }
        let base = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.path.to_string_lossy().into_owned());
        if self.is_archive_view {
            let fname = self
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("archive.zip");
            return format!("📦 {}", fname);
        }
        if self.is_branch_view {
            format!("🌿 {}", base)
        } else {
            base
        }
    }

    pub fn rebuild_visible(&mut self, cfg: &AppConfig) {
        if self.is_computer_view {
            let f = self.live_filter.trim().to_lowercase();
            self.visible_indices = self
                .computer_drives
                .iter()
                .enumerate()
                .filter(|(_, d)| {
                    f.is_empty()
                        || d.display_name.to_lowercase().contains(&f)
                        || d.drive_type.to_lowercase().contains(&f)
                        || d.file_system.to_lowercase().contains(&f)
                })
                .map(|(i, _)| i)
                .collect();
            self.selected.clear();
            if self.cursor >= self.visible_indices.len() {
                self.cursor = self.visible_indices.len().saturating_sub(1);
            }
            return;
        }
        self.visible_indices = apply_filter_and_sort(
            &self.entries,
            cfg.show_hidden,
            cfg.show_system,
            &self.live_filter,
            self.sort_col,
            self.sort_dir,
            cfg.folders_first,
        );
        self.selected.clear();
        if self.cursor >= self.visible_indices.len() {
            self.cursor = self.visible_indices.len().saturating_sub(1);
        }
    }

    pub fn entry_at_visible(&self, vis_idx: usize) -> Option<&FileEntry> {
        let raw_idx = *self.visible_indices.get(vis_idx)?;
        self.entries.get(raw_idx)
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut idxs: Vec<usize> = self.selected.iter().copied().collect();
        idxs.sort_unstable();
        if self.is_computer_view {
            for vis_idx in idxs {
                if let Some(&raw_idx) = self.visible_indices.get(vis_idx) {
                    if let Some(d) = self.computer_drives.get(raw_idx) {
                        out.push(d.root_path.clone());
                    }
                }
            }
            return out;
        }
        for vis_idx in idxs {
            if let Some(e) = self.entry_at_visible(vis_idx) {
                out.push(e.full_path(&self.path));
            }
        }
        out
    }

    pub fn selected_bytes(&self) -> u64 {
        self.selected
            .iter()
            .filter_map(|&vi| self.entry_at_visible(vi))
            .map(|e| e.size)
            .sum()
    }
}

pub struct PaneState {
    pub tabs: Vec<TabState>,
    pub active_tab: usize,
    pub watcher: DirWatcher,
}

impl PaneState {
    pub fn active(&self) -> &TabState {
        &self.tabs[self.active_tab.min(self.tabs.len() - 1)]
    }

    pub fn active_mut(&mut self) -> &mut TabState {
        let idx = self.active_tab.min(self.tabs.len() - 1);
        &mut self.tabs[idx]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropTargetKind {
    Folder(PathBuf),
    PaperFolder,
}

#[derive(Debug, Clone)]
pub struct DragState {
    pub source_pane: usize,
    pub start_x: f32,
    pub start_y: f32,
    pub active: bool,
    pub paths: Vec<PathBuf>,
    pub deferred_select_row: Option<usize>,
    pub drop_target: Option<DropTargetKind>,
    pub drop_label: String,
    pub drop_is_copy: bool,
    pub drop_highlight_row: Option<(usize, usize)>,
    pub drop_highlight_pane: Option<usize>,
    pub drop_highlight_target: Option<UiTarget>,
}

#[derive(Debug, Clone, Default)]
pub struct BatchRenameModalState {
    pub paths: Vec<PathBuf>,
    pub pattern: String,
    pub find: String,
    pub replace: String,
    pub active_field: usize, // 0 = pattern, 1 = find, 2 = replace
}

impl BatchRenameModalState {
    pub fn build_effective_pattern(&self) -> String {
        if !self.find.is_empty() {
            format!("s/{}/{}/", self.find, self.replace)
        } else if !self.pattern.trim().is_empty() {
            self.pattern.trim().to_string()
        } else {
            "<name>.<ext>".to_string()
        }
    }

    pub fn preview_rows(&self) -> Vec<(String, String)> {
        let pat = self.build_effective_pattern();
        let previews = crate::power::batch_rename::preview_batch_rename(&self.paths, &pat).unwrap_or_default();
        previews
            .into_iter()
            .map(|p| {
                let old = p
                    .from
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string();
                (old, p.new_name)
            })
            .collect()
    }
}

#[derive(Debug, Clone)]
pub struct InternalClipboard {
    pub is_cut: bool,
    pub paths: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct PreviewData {
    pub path: Option<PathBuf>,
    pub title: String,
    pub meta_lines: Vec<String>,
    pub text_preview: String,
    pub rich_blocks: Vec<crate::power::rich_preview::StyledBlock>,
    pub is_hex: bool,
    pub sha256: Option<String>,
    pub md5: Option<String>,
}

impl Default for PreviewData {
    fn default() -> Self {
        Self {
            path: None,
            title: "No selection".to_string(),
            meta_lines: Vec::new(),
            text_preview: String::new(),
            rich_blocks: Vec::new(),
            is_hex: false,
            sha256: None,
            md5: None,
        }
    }
}

pub struct AppState {
    pub data_dir: PathBuf,
    pub config: AppConfig,
    pub theme: Theme,
    pub panes: [PaneState; 2],
    pub active_pane: usize,
    pub next_tab_id: u64,
    pub drives: Vec<String>,
    pub net_drives: Vec<String>,
    pub left_mode: LeftPanelMode,
    pub focus: InputFocus,
    pub settings_tab: SettingsTab,
    pub input_buffer: String,
    pub input_select_all: bool,
    pub palette_cursor: usize,
    // Tactile UI hover / press states
    pub hover_row: Option<(usize, usize)>,
    pub hover_target: Option<UiTarget>,
    pub pressed_target: Option<UiTarget>,
    pub mouse_pos: (f32, f32),
    pub quick_peek: bool,
    pub quick_peek_scroll: f32,
    pub resizing_col: Option<(usize, f32, f32)>,
    pub resizing_panel: Option<(PanelResizeKind, f32, f32)>,
    pub marquee: Option<(usize, f32, f32, f32, f32)>,
    pub drag: Option<DragState>,
    // Power-user stores
    pub tags: TagStore,
    pub color_filter: ColorFilterEngine,
    pub mini_tree: MiniTree,
    pub paper_folder: PaperFolder,
    pub quick_jump_cursor: usize,
    pub quick_jump_results: Vec<PathBuf>,
    // Runtime state
    pub status_toast: Option<String>,
    pub clipboard: Option<InternalClipboard>,
    pub copy_progress: Option<CopyJobProgress>,
    pub progress_card_collapsed: bool,
    pub progress_card_force_open: bool,
    pub undo: UndoStack,
    pub preview: PreviewData,
    pub scanner: ScannerWorker,
    pub file_ops: FileOpEngine,
    pub search_worker: SearchWorker,
    pub instant_index: InstantIndex,
    pub tree_expanded: HashSet<String>,
    pub tree_children: HashMap<String, Vec<PathBuf>>,
    pub pending_conflict: Option<ConflictRequest>,
    pub conflict_apply_all: bool,
    pub batch_rename_modal: Option<BatchRenameModalState>,
    pub closed_tabs: Vec<(usize, PathBuf)>,
    pub hwnd_raw: isize,
}

impl AppState {
    pub fn new(hwnd_raw: isize) -> Self {
        let data_dir = AppConfig::resolve_data_dir();
        let config = AppConfig::load(&data_dir);
        let theme = Theme::for_mode(config.theme_mode);
        let scanner = ScannerWorker::spawn(hwnd_raw);
        let file_ops = FileOpEngine::spawn(hwnd_raw);
        let search_worker = SearchWorker::spawn(hwnd_raw);
        let instant_index = InstantIndex::spawn(&data_dir);
        let (drives, net_drives) = list_drives_categorized();
        let tags = TagStore::load(&data_dir);
        let mut mini_tree = MiniTree::load(&data_dir);
        let paper_folder = PaperFolder::load(&data_dir, "default");

        let mut next_id = 1u64;
        let build_tabs =
            |saved: &[crate::config::settings::SavedTab], next_id: &mut u64| -> Vec<TabState> {
                let mut out = Vec::new();
                for st in saved {
                    let p = PathBuf::from(&st.path);
                    let path = if st.path == MY_COMPUTER_URI || p.exists() {
                        p
                    } else {
                        PathBuf::from("C:\\")
                    };
                    let mut tab = TabState::new(*next_id, path, &config);
                    *next_id += 1;
                    tab.custom_label = st.label.clone();
                    tab.locked = st.locked;
                    tab.pinned = st.pinned;
                    out.push(tab);
                }
                if out.is_empty() {
                    let mut tab = TabState::new(*next_id, PathBuf::from("C:\\"), &config);
                    *next_id += 1;
                    tab.loading = true;
                    out.push(tab);
                }
                out
            };

        let mut left_tabs = build_tabs(&config.left_tabs, &mut next_id);
        let right_tabs = build_tabs(&config.right_tabs, &mut next_id);
        // CLI Switch (2.31): `tplorer.exe <path>` opens that folder immediately
        if let Some(arg_path) = std::env::args().nth(1) {
            let p = PathBuf::from(&arg_path);
            if p.exists() && p.is_dir() {
                if let Some(first) = left_tabs.first_mut() {
                    first.path = p;
                }
            }
        }
        if let Some(first) = left_tabs.first() {
            mini_tree.record_visit(&first.path);
        }

        let mut state = Self {
            data_dir,
            config,
            theme,
            panes: [
                PaneState {
                    tabs: left_tabs,
                    active_tab: 0,
                    watcher: DirWatcher::new(),
                },
                PaneState {
                    tabs: right_tabs,
                    active_tab: 0,
                    watcher: DirWatcher::new(),
                },
            ],
            active_pane: 0,
            next_tab_id: next_id,
            drives,
            net_drives,
            left_mode: LeftPanelMode::Tree,
            focus: InputFocus::List,
            settings_tab: SettingsTab::General,
            input_buffer: String::new(),
            input_select_all: false,
            palette_cursor: 0,
            hover_row: None,
            hover_target: None,
            pressed_target: None,
            mouse_pos: (0.0, 0.0),
            quick_peek: false,
            quick_peek_scroll: 0.0,
            resizing_col: None,
            resizing_panel: None,
            marquee: None,
            drag: None,
            tags,
            color_filter: ColorFilterEngine::default(),
            mini_tree,
            paper_folder,
            quick_jump_cursor: 0,
            quick_jump_results: Vec::new(),
            status_toast: None,
            clipboard: None,
            copy_progress: None,
            progress_card_collapsed: false,
            progress_card_force_open: false,
            undo: UndoStack::new(),
            preview: PreviewData::default(),
            scanner,
            file_ops,
            search_worker,
            instant_index,
            tree_expanded: HashSet::new(),
            tree_children: HashMap::new(),
            pending_conflict: None,
            conflict_apply_all: false,
            batch_rename_modal: None,
            closed_tabs: Vec::new(),
            hwnd_raw,
        };

        state.refresh_pane(0);
        state.refresh_pane(1);
        state
    }

    pub fn active_pane_ref(&self) -> &PaneState {
        &self.panes[self.active_pane]
    }

    pub fn should_show_progress_card(&self) -> bool {
        let Some(ref prog) = self.copy_progress else {
            return false;
        };
        if self.progress_card_collapsed {
            return false;
        }
        self.progress_card_force_open || prog.elapsed_ms >= 1000
    }

    pub fn toggle_progress_card(&mut self) {
        if self.copy_progress.is_none() {
            return;
        }
        if self.should_show_progress_card() {
            self.progress_card_collapsed = true;
            self.progress_card_force_open = false;
        } else {
            self.progress_card_collapsed = false;
            self.progress_card_force_open = true;
        }
    }

    pub fn active_pane_mut(&mut self) -> &mut PaneState {
        &mut self.panes[self.active_pane]
    }

    pub fn refresh_pane(&mut self, pane_idx: usize) {
        let tab = self.panes[pane_idx].active();
        if tab.is_search_tab || tab.is_paper_view || tab.is_branch_view || tab.is_archive_view {
            return;
        }
        let tab_id = tab.id;
        let path = tab.path.clone();
        let is_comp = tab.is_computer_view;
        self.panes[pane_idx].active_mut().loading = true;
        if !is_comp {
            self.panes[pane_idx].watcher.watch(pane_idx, &path, self.hwnd_raw);
        }
        self.scanner.request_scan(pane_idx, tab_id, path);
    }

    pub fn navigate_to(&mut self, pane_idx: usize, dest: PathBuf, push_history: bool) {
        let is_comp = dest == Path::new(MY_COMPUTER_URI);
        let dest = if is_comp {
            dest
        } else {
            normalize_dir_path(dest)
        };
        // For offline network/UNC paths, skip synchronous `exists()` on the UI thread so the UI never freezes!
        if !is_comp && !is_network_or_unc_path(&dest) && (!dest.exists() || !dest.is_dir()) {
            self.status_toast = Some(format!("Path not found: {}", dest.display()));
            return;
        }
        if !is_comp {
            self.mini_tree.record_visit(&dest);
        }
        let cfg_clone = self.config.clone();
        let tab = self.panes[pane_idx].active_mut();
        if tab.locked && tab.path != dest {
            self.open_new_tab(pane_idx, dest);
            return;
        }
        if push_history && tab.path != dest {
            let prev = tab.path.clone();
            tab.history_back.push(prev);
            tab.history_forward.clear();
        }
        tab.is_search_tab = false;
        tab.is_branch_view = false;
        tab.is_paper_view = false;
        tab.is_archive_view = false;
        tab.is_computer_view = is_comp;
        tab.path = dest.clone();
        tab.scroll_y = 0.0;
        tab.cursor = 0;
        tab.selected.clear();
        tab.live_filter.clear();
        tab.folder_sizes.clear();
        tab.max_folder_size = 0;
        if !is_comp {
            let key = folder_view_key(&dest);
            if let Some(fvs) = cfg_clone.folder_views.get(&key) {
                tab.view_mode = fvs.view_mode;
                tab.sort_col = fvs.sort_col;
                tab.sort_dir = fvs.sort_dir;
            } else {
                // Reset back to default view/sort (Name Asc) for folders without custom settings!
                tab.view_mode = cfg_clone.default_view_mode;
                tab.sort_col = cfg_clone.default_sort_col;
                tab.sort_dir = cfg_clone.default_sort_dir;
            }
        }
        self.refresh_pane(pane_idx);
    }

    pub fn go_back(&mut self, pane_idx: usize) {
        let prev = {
            let tab = self.panes[pane_idx].active_mut();
            let Some(p) = tab.history_back.pop() else {
                return;
            };
            let cur = tab.path.clone();
            tab.history_forward.push(cur);
            p
        };
        self.navigate_to(pane_idx, prev, false);
    }

    pub fn go_forward(&mut self, pane_idx: usize) {
        let next = {
            let tab = self.panes[pane_idx].active_mut();
            let Some(p) = tab.history_forward.pop() else {
                return;
            };
            let cur = tab.path.clone();
            tab.history_back.push(cur);
            p
        };
        self.navigate_to(pane_idx, next, false);
    }

    /// Stage 2 (2.24): Open a ZIP archive as a virtual folder inside the active tab
    pub fn open_zip_archive(&mut self, pane_idx: usize, zip_path: PathBuf) {
        match crate::power::archive::list_zip_entries(&zip_path) {
            Ok(entries) => {
                let count = entries.len();
                let cfg = self.config.clone();
                let tab = self.panes[pane_idx].active_mut();
                let prev = tab.path.clone();
                tab.history_back.push(prev);
                tab.history_forward.clear();
                tab.is_archive_view = true;
                tab.is_search_tab = false;
                tab.is_branch_view = false;
                tab.is_paper_view = false;
                tab.path = zip_path;
                tab.entries = entries;
                tab.scroll_y = 0.0;
                tab.cursor = 0;
                tab.loading = false;
                tab.error = None;
                tab.rebuild_visible(&cfg);
                self.status_toast = Some(format!("Opened ZIP archive ({} entries)", count));
                self.update_preview();
            }
            Err(e) => {
                self.status_toast = Some(format!("ZIP open error: {}", e));
            }
        }
    }

    pub fn go_up(&mut self, pane_idx: usize) {
        if self.panes[pane_idx].active().is_computer_view {
            return;
        }
        let parent = self.panes[pane_idx].active().path.parent().map(|p| p.to_path_buf());
        if let Some(p) = parent {
            self.navigate_to(pane_idx, p, true);
        } else {
            // At drive root (e.g. C:\) -> Go Up opens My Computer!
            self.navigate_to(pane_idx, PathBuf::from(MY_COMPUTER_URI), true);
        }
    }

    pub fn switch_tab(&mut self, pane_idx: usize, tab_idx: usize) {
        let len = self.panes[pane_idx].tabs.len();
        if len == 0 {
            return;
        }
        let idx = tab_idx.min(len - 1);
        self.active_pane = pane_idx;
        self.panes[pane_idx].active_tab = idx;
        let need_scan = {
            let tab = &self.panes[pane_idx].tabs[idx];
            tab.loading
                && !tab.is_search_tab
                && !tab.is_paper_view
                && !tab.is_branch_view
                && !tab.is_archive_view
        };
        if need_scan {
            self.refresh_pane(pane_idx);
        } else {
            let tab = &self.panes[pane_idx].tabs[idx];
            if !tab.is_search_tab && !tab.is_paper_view && !tab.is_archive_view {
                let path = tab.path.clone();
                self.panes[pane_idx].watcher.watch(pane_idx, &path, self.hwnd_raw);
            }
            self.update_preview();
        }
    }

    pub fn open_new_tab(&mut self, pane_idx: usize, path: PathBuf) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let tab = TabState::new(id, path, &self.config);
        self.panes[pane_idx].tabs.push(tab);
        self.panes[pane_idx].active_tab = self.panes[pane_idx].tabs.len() - 1;
        self.refresh_pane(pane_idx);
    }

    pub fn close_tab(&mut self, pane_idx: usize, tab_idx: usize) {
        if self.panes[pane_idx].tabs.len() <= 1 {
            return;
        }
        if self.panes[pane_idx].tabs[tab_idx].locked {
            self.status_toast = Some("Tab is locked".to_string());
            return;
        }
        let removed = self.panes[pane_idx].tabs.remove(tab_idx);
        if !removed.is_search_tab && !removed.is_paper_view {
            self.closed_tabs.push((pane_idx, removed.path));
            if self.closed_tabs.len() > 30 {
                self.closed_tabs.remove(0);
            }
        }
        if self.panes[pane_idx].active_tab >= self.panes[pane_idx].tabs.len() {
            self.panes[pane_idx].active_tab = self.panes[pane_idx].tabs.len() - 1;
        }
        self.refresh_pane(pane_idx);
    }

    pub fn reopen_closed_tab(&mut self) {
        if let Some((pane_idx, path)) = self.closed_tabs.pop() {
            let p = if self.config.pane_layout == PaneLayoutMode::Single {
                0
            } else {
                pane_idx.min(1)
            };
            self.active_pane = p;
            self.open_new_tab(p, path.clone());
            self.status_toast = Some(format!("Reopened tab: {}", path.display()));
        } else {
            self.status_toast = Some("No recently closed tabs".into());
        }
    }

    /// Cycle active tab forward (+1) or backward (-1) (`Ctrl+Tab` / `Ctrl+Shift+Tab`)
    pub fn cycle_tab(&mut self, pane_idx: usize, delta: isize) {
        let len = self.panes[pane_idx].tabs.len();
        if len <= 1 {
            return;
        }
        let cur = self.panes[pane_idx].active_tab as isize;
        let next = (cur + delta).rem_euclid(len as isize) as usize;
        self.switch_tab(pane_idx, next);
    }

    pub fn duplicate_tab(&mut self, pane_idx: usize, tab_idx: usize) {
        if let Some(t) = self.panes[pane_idx].tabs.get(tab_idx) {
            if !t.is_search_tab && !t.is_paper_view {
                let p = t.path.clone();
                self.open_new_tab(pane_idx, p);
            }
        }
    }

    pub fn close_other_tabs(&mut self, pane_idx: usize, keep_idx: usize) {
        if keep_idx >= self.panes[pane_idx].tabs.len() {
            return;
        }
        let mut idx = 0usize;
        let mut kept_pos = 0usize;
        self.panes[pane_idx].tabs.retain(|t| {
            let keep = idx == keep_idx || t.locked || t.pinned;
            if idx == keep_idx {
                kept_pos = if keep { 1 } else { 0 };
            }
            idx += 1;
            keep
        });
        let _ = kept_pos;
        if self.panes[pane_idx].tabs.is_empty() {
            self.open_new_tab(pane_idx, PathBuf::from("C:\\"));
        } else {
            self.panes[pane_idx].active_tab = self.panes[pane_idx]
                .active_tab
                .min(self.panes[pane_idx].tabs.len() - 1);
            let at = self.panes[pane_idx].active_tab;
            self.switch_tab(pane_idx, at);
        }
    }

    pub fn toggle_tab_lock(&mut self, pane_idx: usize, tab_idx: usize) {
        if let Some(t) = self.panes[pane_idx].tabs.get_mut(tab_idx) {
            t.locked = !t.locked;
            let locked = t.locked;
            self.status_toast = Some(if locked { "Tab Locked".into() } else { "Tab Unlocked".into() });
        }
    }

    /// Navigates to the containing folder of `target` (e.g. from Search / Paper Folder tab) and highlights it!
    pub fn open_containing_folder(&mut self, target: &Path) {
        let Some(parent) = target.parent().map(|p| p.to_path_buf()) else {
            return;
        };
        let fname = target
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase());
        let ap = self.active_pane;
        self.open_new_tab(ap, parent);
        self.panes[ap].active_mut().pending_select_name = fname;
    }

    /// Dual-Pane Folder Compare (`F8` / `compare`): highlights unique or newer/changed files on both panes!
    pub fn compare_panes(&mut self) {
        if self.config.pane_layout == PaneLayoutMode::Single {
            self.status_toast = Some("Compare requires Dual Pane mode (press Dual)".into());
            return;
        }
        let map0: HashMap<String, (u64, u64)> = self.panes[0]
            .active()
            .entries
            .iter()
            .filter(|e| !e.is_dir())
            .map(|e| (e.name_lower.clone(), (e.size, e.modified)))
            .collect();
        let map1: HashMap<String, (u64, u64)> = self.panes[1]
            .active()
            .entries
            .iter()
            .filter(|e| !e.is_dir())
            .map(|e| (e.name_lower.clone(), (e.size, e.modified)))
            .collect();

        let mut sel0 = 0usize;
        {
            let tab0 = self.panes[0].active_mut();
            tab0.selected.clear();
            for (vis_idx, &raw_idx) in tab0.visible_indices.iter().enumerate() {
                if let Some(e) = tab0.entries.get(raw_idx) {
                    if e.is_dir() {
                        continue;
                    }
                    let diff = match map1.get(&e.name_lower) {
                        None => true,
                        Some(&(sz1, m1)) => e.size != sz1 || e.modified > m1,
                    };
                    if diff {
                        tab0.selected.insert(vis_idx);
                        sel0 += 1;
                    }
                }
            }
        }
        let mut sel1 = 0usize;
        {
            let tab1 = self.panes[1].active_mut();
            tab1.selected.clear();
            for (vis_idx, &raw_idx) in tab1.visible_indices.iter().enumerate() {
                if let Some(e) = tab1.entries.get(raw_idx) {
                    if e.is_dir() {
                        continue;
                    }
                    let diff = match map0.get(&e.name_lower) {
                        None => true,
                        Some(&(sz0, m0)) => e.size != sz0 || e.modified > m0,
                    };
                    if diff {
                        tab1.selected.insert(vis_idx);
                        sel1 += 1;
                    }
                }
            }
        }
        self.status_toast = Some(format!(
            "Compare: Pane 1 has {} diff/newer, Pane 2 has {} diff/newer",
            sel0, sel1
        ));
    }

    /// `zoxide`-style Instant Fuzzy Folder Jump (`Ctrl+J`)
    pub fn open_quick_jump(&mut self) {
        self.focus = InputFocus::QuickJumpModal;
        self.input_buffer.clear();
        self.quick_jump_cursor = 0;
        self.update_quick_jump_results();
    }

    pub fn update_quick_jump_results(&mut self) {
        let q = self.input_buffer.trim();
        let mut out: Vec<PathBuf> = Vec::with_capacity(14);
        let tokens: Vec<String> = q
            .split_whitespace()
            .map(|s| s.to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();

        // 1. Recent & Favorite folders first (highest relevance, instant!)
        for fav in &self.config.favorites {
            let low = fav.to_lowercase();
            if tokens.is_empty() || tokens.iter().all(|t| low.contains(t.as_str())) {
                let p = PathBuf::from(fav);
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
        for rec in &self.mini_tree.paths {
            let low = rec.to_string_lossy().to_lowercase();
            if tokens.is_empty() || tokens.iter().all(|t| low.contains(t.as_str())) {
                if !out.contains(rec) {
                    out.push(rec.clone());
                }
            }
        }
        // 2. Built-in InstantIndex folders (< 2ms across all local drives!)
        if !tokens.is_empty() && out.len() < 10 {
            let need = 10 - out.len();
            for p in self.instant_index.query_folders(q, need + 6) {
                if !out.contains(&p) {
                    out.push(p);
                    if out.len() >= 10 {
                        break;
                    }
                }
            }
        }
        out.truncate(10);
        self.quick_jump_results = out;
        if self.quick_jump_cursor >= self.quick_jump_results.len() {
            self.quick_jump_cursor = 0;
        }
    }

    pub fn toggle_tree_node(&mut self, path: &str) {
        let norm = normalize_dir_path(PathBuf::from(path));
        let key = norm.to_string_lossy().to_lowercase();
        if self.tree_expanded.contains(&key) {
            self.tree_expanded.remove(&key);
        } else {
            if !self.tree_children.contains_key(&key) {
                let children = if is_network_or_unc_path(&norm) {
                    Vec::new()
                } else {
                    list_subfolders_fast(&norm, 48)
                };
                self.tree_children.insert(key.clone(), children);
            }
            self.tree_expanded.insert(key);
        }
    }

    pub fn open_batch_rename_modal(&mut self) {
        let paths = self.active_pane_ref().active().selected_paths();
        let paths = if paths.is_empty() {
            let tab = self.active_pane_ref().active();
            tab.entry_at_visible(tab.cursor)
                .map(|e| vec![e.full_path(&tab.path)])
                .unwrap_or_default()
        } else {
            paths
        };
        if paths.is_empty() {
            self.status_toast = Some("Select files first to Batch Rename".into());
            return;
        }
        self.batch_rename_modal = Some(BatchRenameModalState {
            paths,
            pattern: "<name>_<num:3>.<ext>".into(),
            find: String::new(),
            replace: String::new(),
            active_field: 1, // Default focus on Find so users can immediately type Find/Replace!
        });
        self.focus = InputFocus::BatchRenameModal;
    }

    pub fn apply_batch_rename_modal(&mut self) {
        let Some(modal) = self.batch_rename_modal.take() else {
            self.focus = InputFocus::List;
            return;
        };
        self.focus = InputFocus::List;
        let pat = modal.build_effective_pattern();
        let previews = crate::power::batch_rename::preview_batch_rename(&modal.paths, &pat).unwrap_or_default();
        let mut renamed = 0usize;
        for p in previews {
            if p.from != p.to && !p.to.exists() && fs::rename(&p.from, &p.to).is_ok() {
                self.tags.relocate(&p.from, &p.to);
                self.undo.push(UndoRecord::Rename {
                    from: p.from,
                    to: p.to,
                });
                renamed += 1;
            }
        }
        let ap = self.active_pane;
        self.refresh_pane(ap);
        self.status_toast = Some(format!("Batch renamed {} item(s) (Ctrl+Z to undo)", renamed));
    }

    pub fn resolve_pending_conflict(&mut self, choice: ConflictChoice) {
        if self.pending_conflict.take().is_some() {
            self.file_ops.reply_conflict(ConflictReply {
                choice,
                apply_to_all: self.conflict_apply_all,
            });
            self.conflict_apply_all = false;
            self.focus = InputFocus::List;
        }
    }

    pub fn start_find_in_new_tab(&mut self, pattern: String) {
        let pane_idx = self.active_pane;
        let root = self.panes[pane_idx].active().path.clone();
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut tab = TabState::new(id, root.clone(), &self.config);
        tab.is_search_tab = true;
        tab.search_query = pattern.clone();

        // Built-in Everything-style Instant Indexer (< 10 ms global search across all local drives!)
        let indexed_total = self.instant_index.count();
        if indexed_total > 0 {
            let (hits, ms) = self.instant_index.query(&pattern, None, 5000);
            let hit_count = hits.len();
            tab.entries = hits;
            tab.last_scan_ms = ms;
            tab.loading = false;
            let cfg = self.config.clone();
            tab.rebuild_visible(&cfg);
            self.panes[pane_idx].tabs.push(tab);
            self.panes[pane_idx].active_tab = self.panes[pane_idx].tabs.len() - 1;
            let mode_tag = if self.instant_index.used_mft() { "MFT" } else { "Index" };
            self.status_toast = Some(format!(
                "Instant Search ({}): {} hits in {:.1} ms ({} indexed)",
                mode_tag, hit_count, ms, indexed_total
            ));
            self.update_preview();
            return;
        }

        // Cold-start fallback while initial index is still warming up
        tab.loading = true;
        self.panes[pane_idx].tabs.push(tab);
        self.panes[pane_idx].active_tab = self.panes[pane_idx].tabs.len() - 1;

        self.search_worker.start_search(SearchQuery {
            pane_idx,
            tab_id: id,
            root,
            pattern,
            max_depth: None,
            min_size: None,
            max_size: None,
        });
    }

    /// Stage 2 (2.4): Branch View / Flat View — flattens current folder & all subfolders into one list!
    pub fn toggle_branch_view(&mut self) {
        let pane_idx = self.active_pane;
        let currently_branch = self.panes[pane_idx].active().is_branch_view;
        if currently_branch {
            self.panes[pane_idx].active_mut().is_branch_view = false;
            self.refresh_pane(pane_idx);
            self.status_toast = Some("Branch View OFF".to_string());
            return;
        }
        let root = self.panes[pane_idx].active().path.clone();
        let tab_id = self.panes[pane_idx].active().id;
        {
            let tab = self.panes[pane_idx].active_mut();
            tab.is_branch_view = true;
            tab.is_search_tab = false;
            tab.is_paper_view = false;
            tab.entries.clear();
            tab.visible_indices.clear();
            tab.loading = true;
        }
        self.search_worker.start_search(SearchQuery {
            pane_idx,
            tab_id,
            root,
            pattern: "*".to_string(),
            max_depth: Some(6),
            min_size: None,
            max_size: None,
        });
        self.status_toast = Some("Branch View ON (Flat View)".to_string());
    }

    /// Stage 2 (2.5): Add selected items to Paper Folder or open Paper Folder in active pane
    pub fn add_selection_to_paper_folder(&mut self) {
        let paths = self.active_pane_ref().active().selected_paths();
        if paths.is_empty() {
            return;
        }
        let added = self.paper_folder.add_paths(&paths);
        self.paper_folder.save(&self.data_dir);
        self.status_toast = Some(format!(
            "Paper Folder: +{} item(s) (total {})",
            added,
            self.paper_folder.items.len()
        ));
    }

    pub fn remove_paper_item_at(&mut self, idx: usize) {
        if idx < self.paper_folder.items.len() {
            let removed = self.paper_folder.items.remove(idx);
            self.paper_folder.save(&self.data_dir);
            self.refresh_open_paper_tabs();
            self.status_toast = Some(format!("Removed from Paper Folder: {}", removed.display()));
        }
    }

    pub fn clear_paper_folder(&mut self) {
        self.paper_folder.items.clear();
        self.paper_folder.save(&self.data_dir);
        self.refresh_open_paper_tabs();
        self.status_toast = Some("Cleared Paper Folder".into());
    }

    pub fn remove_selected_from_paper_folder(&mut self) {
        let paths = self.active_pane_ref().active().selected_paths();
        if paths.is_empty() {
            return;
        }
        let before = self.paper_folder.items.len();
        self.paper_folder.items.retain(|p| !paths.contains(p));
        let removed = before.saturating_sub(self.paper_folder.items.len());
        self.paper_folder.save(&self.data_dir);
        self.refresh_open_paper_tabs();
        self.status_toast = Some(format!("Removed {} item(s) from Paper Folder", removed));
    }

    fn refresh_open_paper_tabs(&mut self) {
        let entries = self.paper_folder.to_entries();
        let cfg = self.config.clone();
        for p in &mut self.panes {
            for t in &mut p.tabs {
                if t.is_paper_view {
                    t.entries = entries.clone();
                    t.rebuild_visible(&cfg);
                }
            }
        }
    }

    pub fn open_paper_folder_tab(&mut self) {
        let pane_idx = self.active_pane;
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut tab = TabState::new(id, PathBuf::from("paper://default"), &self.config);
        tab.is_paper_view = true;
        tab.loading = false;
        tab.entries = self.paper_folder.to_entries();
        tab.rebuild_visible(&self.config);
        self.panes[pane_idx].tabs.push(tab);
        self.panes[pane_idx].active_tab = self.panes[pane_idx].tabs.len() - 1;
        self.update_preview();
    }

    /// Apply color label (`Ctrl+1..6`, `Ctrl+0`) to selected files
    pub fn apply_label_to_selection(&mut self, label: LabelColor) {
        let paths = self.active_pane_ref().active().selected_paths();
        if paths.is_empty() {
            return;
        }
        for p in &paths {
            self.tags.set_label(p, label);
        }
        self.tags.save(&self.data_dir);
        self.status_toast = Some(format!("Label '{}' applied ({} item(s))", label.name(), paths.len()));
        self.update_preview();
    }

    /// Stage 2 (2.16): Compute SHA-256 + MD5 of currently selected file into Preview/Info Panel
    pub fn compute_selected_sha256(&mut self) {
        let Some(ref p) = self.preview.path.clone() else {
            return;
        };
        if p.is_dir() {
            return;
        }
        let sha = compute_sha256_file(p);
        let md5 = compute_md5_file(p);
        match (sha, md5) {
            (Ok(s), Ok(m)) => {
                self.preview.sha256 = Some(s.clone());
                self.preview.md5 = Some(m);
                self.status_toast = Some(format!("SHA-256: {}...", &s[..16]));
            }
            (Err(e), _) | (_, Err(e)) => self.status_toast = Some(format!("Hash failed: {}", e)),
        }
    }

    /// Stage 2 (2.22): Compute all subfolder sizes in parallel & populate inline bar chart data
    pub fn calculate_folder_sizes(&mut self) {
        let pane_idx = self.active_pane;
        let (dir, names): (PathBuf, Vec<String>) = {
            let tab = self.panes[pane_idx].active();
            let dirs = tab
                .entries
                .iter()
                .filter(|e| e.is_dir())
                .map(|e| e.name.clone())
                .collect();
            (tab.path.clone(), dirs)
        };
        if names.is_empty() {
            self.status_toast = Some("No subfolders to measure".into());
            return;
        }
        let sizes = crate::power::folder_tools::compute_folder_sizes(&dir, &names);
        let max_sz = sizes.values().copied().max().unwrap_or(0);
        let tab = self.panes[pane_idx].active_mut();
        tab.folder_sizes = sizes;
        tab.max_folder_size = max_sz;
        self.status_toast = Some(format!("Calculated sizes for {} folder(s)", names.len()));
    }

    /// Stage 2 (2.18): Run 3-stage SHA-256 Duplicate File Finder and display results in a new Tab
    pub fn run_duplicate_finder(&mut self) {
        let pane_idx = self.active_pane;
        let root = self.panes[pane_idx].active().path.clone();
        let dups = crate::power::sync_dup::find_duplicates(&root, 6);
        let count = dups.len();
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut tab = TabState::new(id, root, &self.config);
        tab.is_search_tab = true;
        tab.custom_label = Some(format!("Dups ({})", count));
        tab.loading = false;
        tab.entries = dups;
        tab.rebuild_visible(&self.config);
        self.panes[pane_idx].tabs.push(tab);
        self.panes[pane_idx].active_tab = self.panes[pane_idx].tabs.len() - 1;
        self.status_toast = Some(format!("Duplicate Finder: {} matching file(s)", count));
        self.update_preview();
    }

    /// SIMD Content Search (`grep`) into a new Finding Tab
    pub fn run_content_search(&mut self, query: String) {
        let pane_idx = self.active_pane;
        let root = self.panes[pane_idx].active().path.clone();
        let hits = crate::power::content_search::search_file_contents(&root, &query, 6);
        let count = hits.len();
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut tab = TabState::new(id, root, &self.config);
        tab.is_search_tab = true;
        tab.custom_label = Some(format!("Grep: {} ({})", query, count));
        tab.loading = false;
        tab.entries = hits;
        tab.rebuild_visible(&self.config);
        self.panes[pane_idx].tabs.push(tab);
        self.panes[pane_idx].active_tab = self.panes[pane_idx].tabs.len() - 1;
        self.status_toast = Some(format!("Content search '{}': {} file(s)", query, count));
        self.update_preview();
    }

    /// Command Palette action dispatcher (`Ctrl+K`)
    pub fn execute_script_command(&mut self, line: &str) {
        use crate::power::scripting::{ScriptCmd, parse_command};
        let Some(cmd) = parse_command(line) else {
            return;
        };
        let ap = self.active_pane;
        match cmd {
            ScriptCmd::Goto(p) => self.navigate_to(ap, PathBuf::from(p), true),
            ScriptCmd::NewDir(name) => {
                if name.is_empty() {
                    self.create_new_folder();
                } else {
                    let target = self.panes[ap].active().path.join(&name);
                    match fs::create_dir_all(&target) {
                        Ok(_) => {
                            self.undo.push(UndoRecord::CreateDir { path: target });
                            self.status_toast = Some(format!("Created dir '{}'", name));
                            self.refresh_pane(ap);
                        }
                        Err(e) => self.status_toast = Some(e.to_string()),
                    }
                }
            }
            ScriptCmd::NewFile(name) => {
                if !name.is_empty() {
                    let target = self.panes[ap].active().path.join(&name);
                    match fs::write(&target, b"") {
                        Ok(_) => {
                            self.undo.push(UndoRecord::CreateFile { path: target });
                            self.status_toast = Some(format!("Created file '{}'", name));
                            self.refresh_pane(ap);
                        }
                        Err(e) => self.status_toast = Some(e.to_string()),
                    }
                }
            }
            ScriptCmd::Filter(pat) => {
                let cfg = self.config.clone();
                let tab = self.panes[ap].active_mut();
                tab.live_filter = pat;
                tab.rebuild_visible(&cfg);
            }
            ScriptCmd::Find(pat) => {
                if !pat.is_empty() {
                    self.start_find_in_new_tab(pat);
                }
            }
            ScriptCmd::Grep(q) => {
                if !q.is_empty() {
                    self.run_content_search(q);
                }
            }
            ScriptCmd::Rename(spec) => {
                let paths = self.panes[ap].active().selected_paths();
                if paths.is_empty() {
                    self.status_toast = Some("Select files first for Batch Rename".into());
                    return;
                }
                match crate::power::batch_rename::preview_batch_rename(&paths, &spec) {
                    Ok(previews) => match crate::power::batch_rename::execute_batch_rename(&previews) {
                        Ok(pairs) => {
                            let n = pairs.len();
                            for (from, to) in &pairs {
                                self.tags.relocate(from, to);
                            }
                            self.tags.save(&self.data_dir);
                            self.undo.push(UndoRecord::Move { pairs });
                            self.status_toast = Some(format!("Batch renamed {} item(s)", n));
                            self.refresh_pane(ap);
                        }
                        Err(e) => self.status_toast = Some(e),
                    },
                    Err(e) => self.status_toast = Some(e),
                }
            }
            ScriptCmd::Label(name) => {
                let lbl = match name.to_lowercase().as_str() {
                    "red" => LabelColor::Red,
                    "orange" => LabelColor::Orange,
                    "yellow" => LabelColor::Yellow,
                    "green" => LabelColor::Green,
                    "blue" => LabelColor::Blue,
                    "purple" => LabelColor::Purple,
                    _ => LabelColor::None,
                };
                self.apply_label_to_selection(lbl);
            }
            ScriptCmd::AddTag(tag) => {
                let paths = self.panes[ap].active().selected_paths();
                for p in &paths {
                    self.tags.add_tag(p, &tag);
                }
                self.tags.save(&self.data_dir);
                self.status_toast = Some(format!("Added tag '{}' to {} item(s)", tag, paths.len()));
                self.update_preview();
            }
            ScriptCmd::Comment(text) => {
                let paths = self.panes[ap].active().selected_paths();
                for p in &paths {
                    self.tags.set_comment(p, text.clone());
                }
                self.tags.save(&self.data_dir);
                self.status_toast = Some(format!("Saved comment on {} item(s)", paths.len()));
                self.update_preview();
            }
            ScriptCmd::FindTag(query) => {
                let found = self.tags.find_by_tag(&query);
                let mut entries = Vec::new();
                for p in found {
                    if let Ok(meta) = fs::metadata(&p) {
                        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let parent = p.parent().map(|d| d.to_path_buf());
                        entries.push(FileEntry::new(name, meta.len(), 0, 0, if meta.is_dir() { 0x10 } else { 0 }, parent));
                    }
                }
                let count = entries.len();
                let id = self.next_tab_id;
                self.next_tab_id += 1;
                let mut tab = TabState::new(id, PathBuf::from("tags://search"), &self.config);
                tab.is_search_tab = true;
                tab.custom_label = Some(format!("Tag: {} ({})", query, count));
                tab.loading = false;
                tab.entries = entries;
                tab.rebuild_visible(&self.config);
                self.panes[ap].tabs.push(tab);
                self.panes[ap].active_tab = self.panes[ap].tabs.len() - 1;
                self.status_toast = Some(format!("Found {} tagged item(s)", count));
            }
            ScriptCmd::ReadOnly => {
                let paths = self.panes[ap].active().selected_paths();
                let mut cnt = 0;
                for p in &paths {
                    if crate::power::folder_tools::toggle_readonly(p).is_ok() {
                        cnt += 1;
                    }
                }
                self.status_toast = Some(format!("Toggled Read-Only on {} item(s)", cnt));
                self.refresh_pane(ap);
            }
            ScriptCmd::Report(fmt) => {
                let dir = self.panes[ap].active().path.clone();
                let entries = self.panes[ap].active().entries.clone();
                let out_dir = self.data_dir.join("reports");
                match crate::power::folder_tools::export_directory_report(&dir, &entries, &fmt, &out_dir) {
                    Ok(path) => {
                        self.status_toast = Some(format!("Report saved: {}", path.display()));
                        crate::shell::open_with_default_app(&path);
                    }
                    Err(e) => self.status_toast = Some(e),
                }
            }
            ScriptCmd::Branch => self.toggle_branch_view(),
            ScriptCmd::Dual => self.toggle_dual_pane(),
            ScriptCmd::Compare => self.compare_panes(),
            ScriptCmd::Theme => self.toggle_theme(),
            ScriptCmd::Duplicates => self.run_duplicate_finder(),
            ScriptCmd::Sync { verify_hash } => {
                let src = self.panes[ap].active().path.clone();
                let dst = self.panes[1 - ap].active().path.clone();
                if src == dst {
                    self.status_toast = Some("Sync requires two different folders in Dual Pane".into());
                    return;
                }
                let plan = crate::power::sync_dup::plan_folder_sync(&src, &dst, verify_hash);
                match crate::power::sync_dup::execute_sync_or_rich_copy(&plan.to_copy) {
                    Ok(n) => {
                        self.status_toast = Some(format!(
                            "Synced {} file(s) ({} identical skipped)",
                            n, plan.skipped_identical
                        ));
                        self.refresh_pane(1 - ap);
                    }
                    Err(e) => self.status_toast = Some(format!("Sync error: {}", e)),
                }
            }
            ScriptCmd::Sizes => self.calculate_folder_sizes(),
            ScriptCmd::CopyTree => {
                let src = self.panes[ap].active().path.clone();
                let dst = self.panes[1 - ap].active().path.clone();
                match crate::power::folder_tools::copy_folder_structure(&src, &dst) {
                    Ok(n) => {
                        self.status_toast = Some(format!("Copied {} empty folder(s)", n));
                        self.refresh_pane(1 - ap);
                    }
                    Err(e) => self.status_toast = Some(e),
                }
            }
            ScriptCmd::Hash => self.compute_selected_sha256(),
            ScriptCmd::Unknown(raw) => {
                self.status_toast = Some(format!("Unknown command: {}", raw));
            }
        }
    }

    pub fn pin_current_to_quick_access(&mut self) {
        let tab = self.active_pane_ref().active();
        if tab.is_search_tab || tab.is_paper_view || tab.is_archive_view || tab.is_computer_view {
            return;
        }
        let p = tab.path.to_string_lossy().into_owned();
        if self.config.favorites.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
            self.status_toast = Some("Already in Quick Access".into());
            return;
        }
        self.config.favorites.push(p.clone());
        self.save_session();
        self.status_toast = Some(format!("Pinned to Quick Access: {}", p));
    }

    pub fn remove_quick_access_at(&mut self, fav_idx: usize) {
        if fav_idx < self.config.favorites.len() {
            let removed = self.config.favorites.remove(fav_idx);
            self.save_session();
            self.status_toast = Some(format!("Removed from Quick Access: {}", removed));
        }
    }

    pub fn add_network_path(&mut self, raw: &str) {
        let trimmed = raw.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        if !self.config.network_paths.iter().any(|x| x.eq_ignore_ascii_case(&trimmed)) {
            self.config.network_paths.push(trimmed.clone());
            self.save_session();
            self.status_toast = Some(format!("Added network path: {}", trimmed));
        }
        let ap = self.active_pane;
        self.navigate_to(ap, PathBuf::from(trimmed), true);
    }

    pub fn remove_network_path(&mut self, path: &str) {
        let before = self.config.network_paths.len();
        self.config.network_paths.retain(|x| !x.eq_ignore_ascii_case(path));
        if self.config.network_paths.len() != before {
            self.save_session();
            self.status_toast = Some(format!("Removed network path: {}", path));
        } else {
            self.status_toast = Some("Mapped Windows drive — use Disconnect or OS explorer".into());
        }
    }

    pub fn refresh_drive_lists(&mut self) {
        let (local, net) = list_drives_categorized();
        self.drives = local;
        self.net_drives = net;
    }

    pub fn toggle_dual_pane(&mut self) {
        self.config.pane_layout = match self.config.pane_layout {
            PaneLayoutMode::Single => PaneLayoutMode::DualVertical,
            PaneLayoutMode::DualVertical => PaneLayoutMode::DualHorizontal,
            PaneLayoutMode::DualHorizontal => PaneLayoutMode::Single,
        };
        if self.config.pane_layout == PaneLayoutMode::Single {
            self.active_pane = 0;
        }
    }

    pub fn cycle_view_mode(&mut self) {
        let pane_idx = self.active_pane;
        let next = match self.panes[pane_idx].active().view_mode {
            ViewMode::Details => ViewMode::List,
            ViewMode::List => ViewMode::Tiles,
            ViewMode::Tiles => ViewMode::Thumbnails,
            ViewMode::Thumbnails => ViewMode::Details,
        };
        self.panes[pane_idx].active_mut().view_mode = next;
        self.save_current_fvs(pane_idx);
    }

    pub fn toggle_theme(&mut self) {
        self.config.theme_mode = match self.config.theme_mode {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        };
        self.theme = Theme::for_mode(self.config.theme_mode);
    }

    pub fn toggle_hidden(&mut self) {
        self.config.show_hidden = !self.config.show_hidden;
        let cfg = self.config.clone();
        for p in &mut self.panes {
            p.active_mut().rebuild_visible(&cfg);
        }
    }

    pub fn set_sort(&mut self, pane_idx: usize, col: SortColumn) {
        let cfg = self.config.clone();
        let tab = self.panes[pane_idx].active_mut();
        if tab.sort_col == col {
            tab.sort_dir = tab.sort_dir.toggle();
        } else {
            tab.sort_col = col;
            // Newest-first by default when clicking Modified (e.g. Downloads), Asc for Name/Ext
            tab.sort_dir = match col {
                SortColumn::Modified | SortColumn::Created | SortColumn::Size => SortDirection::Desc,
                _ => SortDirection::Asc,
            };
        }
        tab.rebuild_visible(&cfg);
        self.save_current_fvs(pane_idx);
    }

    fn save_current_fvs(&mut self, pane_idx: usize) {
        let tab = self.panes[pane_idx].active();
        if tab.is_search_tab || tab.is_paper_view || tab.is_computer_view {
            return;
        }
        let key = folder_view_key(&tab.path);
        let is_default = tab.view_mode == self.config.default_view_mode
            && tab.sort_col == self.config.default_sort_col
            && tab.sort_dir == self.config.default_sort_dir;
        if is_default {
            self.config.folder_views.remove(&key);
        } else {
            self.config.folder_views.insert(
                key,
                FolderViewSetting {
                    view_mode: tab.view_mode,
                    sort_col: tab.sort_col,
                    sort_dir: tab.sort_dir,
                },
            );
        }
        self.config.save(&self.data_dir);
    }

    pub fn create_new_folder(&mut self) {
        let pane_idx = self.active_pane;
        let base = self.panes[pane_idx].active().path.clone();
        let mut idx = 1;
        let mut target = base.join("New Folder");
        while target.exists() {
            idx += 1;
            target = base.join(format!("New Folder ({})", idx));
        }
        match fs::create_dir(&target) {
            Ok(_) => {
                self.undo.push(UndoRecord::CreateDir { path: target.clone() });
                self.status_toast = Some(format!("Created {}", target.display()));
                self.refresh_pane(pane_idx);
            }
            Err(e) => {
                self.status_toast = Some(format!("Create folder failed: {}", e));
            }
        }
    }

    pub fn commit_rename(&mut self, new_name: &str) {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return;
        }
        let pane_idx = self.active_pane;
        let (old_path, parent) = {
            let tab = self.panes[pane_idx].active();
            let Some(e) = tab.entry_at_visible(tab.cursor) else {
                return;
            };
            let full = e.full_path(&tab.path);
            let par = full
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| tab.path.clone());
            (full, par)
        };
        let new_path = parent.join(trimmed);
        if old_path == new_path {
            return;
        }
        match fs::rename(&old_path, &new_path) {
            Ok(_) => {
                self.tags.relocate(&old_path, &new_path);
                self.tags.save(&self.data_dir);
                self.undo.push(UndoRecord::Rename {
                    from: old_path,
                    to: new_path,
                });
                self.status_toast = Some(format!("Renamed to {}", trimmed));
                self.refresh_pane(pane_idx);
            }
            Err(e) => {
                self.status_toast = Some(format!("Rename failed: {}", e));
            }
        }
    }

    pub fn copy_or_move_to_other_pane(&mut self, kind: OpKind) {
        let src_pane = self.active_pane;
        let dst_pane = 1 - src_pane;
        let sources = self.panes[src_pane].active().selected_paths();
        if sources.is_empty() {
            return;
        }
        let dest_dir = self.panes[dst_pane].active().path.clone();
        self.file_ops.enqueue(FileOpCommand {
            kind,
            sources,
            dest_dir: Some(dest_dir),
        });
    }

    pub fn paste_internal(&mut self) {
        let Some(clip) = self.clipboard.clone() else {
            return;
        };
        let dst_dir = self.panes[self.active_pane].active().path.clone();
        let kind = if clip.is_cut { OpKind::Move } else { OpKind::Copy };
        self.file_ops.enqueue(FileOpCommand {
            kind,
            sources: clip.paths,
            dest_dir: Some(dst_dir),
        });
        if clip.is_cut {
            self.clipboard = None;
        }
    }

    pub fn update_preview(&mut self) {
        if !self.config.show_preview {
            return;
        }
        let tab = self.panes[self.active_pane].active();
        if tab.selected.is_empty() {
            self.preview = PreviewData::default();
            return;
        }
        if tab.is_computer_view {
            let Some(&raw_idx) = tab.visible_indices.get(tab.cursor) else {
                self.preview = PreviewData::default();
                return;
            };
            let Some(d) = tab.computer_drives.get(raw_idx) else {
                self.preview = PreviewData::default();
                return;
            };
            let meta = vec![
                format!("Drive: {}", d.root_path.display()),
                format!("Type: {}", d.drive_type),
                format!("File System: {}", if d.file_system.is_empty() { "-" } else { &d.file_system }),
                format!("Total: {}", crate::fs::format_gb_exact(d.total_bytes)),
                format!("Used: {} ({:.2}%)", crate::fs::format_gb_exact(d.used_bytes), d.full_pct),
                format!("Free: {}", crate::fs::format_gb_exact(d.free_bytes)),
                format!("Per Cluster: {}", crate::fs::format_cluster_size(d.bytes_per_cluster)),
                format!("Vol Serial: {}", if d.vol_serial.is_empty() { "-" } else { &d.vol_serial }),
            ];
            self.preview = PreviewData {
                path: Some(d.root_path.clone()),
                title: d.display_name.clone(),
                meta_lines: meta,
                text_preview: String::new(),
                rich_blocks: Vec::new(),
                is_hex: false,
                sha256: None,
                md5: None,
            };
            return;
        }
        let Some(entry) = tab.entry_at_visible(tab.cursor) else {
            self.preview = PreviewData::default();
            return;
        };
        let full = entry.full_path(&tab.path);
        let same_path = self.preview.path.as_ref() == Some(&full);

        let mut meta = Vec::new();
        meta.push(format!("Path: {}", full.display()));
        if entry.is_dir() {
            meta.push("Type: Folder".to_string());
        } else {
            meta.push(format!("Size: {}", crate::fs::format_size(entry.size)));
            meta.push(format!("Ext: .{}", entry.extension()));
        }
        meta.push(format!("Modified: {}", crate::fs::format_filetime(entry.modified)));

        if let Some(te) = self.tags.get(&full) {
            if let Some(lbl) = te.label {
                meta.push(format!("Label: {}", lbl.name()));
            }
            if !te.tags.is_empty() {
                meta.push(format!("Tags: {}", te.tags.join(", ")));
            }
        }

        if same_path {
            self.preview.meta_lines = meta;
            return;
        }

        let ext_l = entry.extension_lower();
        let (text_preview, rich_blocks, is_hex) = if entry.is_dir() {
            (String::from("[Directory]"), Vec::new(), false)
        } else if self.config.preview_rich_docs
            && (crate::power::rich_preview::is_markdown_ext(ext_l)
                || crate::power::rich_preview::is_html_ext(ext_l))
        {
            let raw = read_text_head(&full, 64 * 1024).unwrap_or_default();
            let blocks = if crate::power::rich_preview::is_markdown_ext(ext_l) {
                crate::power::rich_preview::parse_markdown(&raw)
            } else {
                crate::power::rich_preview::parse_html(&raw)
            };
            (raw, blocks, false)
        } else {
            let (tp, ih) = load_quick_preview(&full, self.config.preview_text, self.config.preview_hex);
            (tp, Vec::new(), ih)
        };

        self.quick_peek_scroll = 0.0;
        self.preview = PreviewData {
            path: Some(full),
            title: entry.name.clone(),
            meta_lines: meta,
            text_preview,
            rich_blocks,
            is_hex,
            sha256: None,
            md5: None,
        };
    }

    /// Prepares HTML or rendered Markdown path for opening in external Web View.
    /// IMPORTANT: Returns PathBuf so caller invokes `ShellExecuteW` AFTER releasing `RUNTIME.borrow_mut()`!
    pub fn prepare_quick_peek_web_view_path(&mut self) -> Option<PathBuf> {
        let p = self.preview.path.clone()?;
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        if crate::power::rich_preview::is_html_ext(&ext) {
            self.status_toast = Some("Opened HTML in Web View".into());
            Some(p)
        } else if crate::power::rich_preview::is_markdown_ext(&ext) {
            if let Ok(md) = fs::read_to_string(&p) {
                let html = crate::power::rich_preview::markdown_to_standalone_html(
                    &self.preview.title,
                    &md,
                    self.config.theme_mode == ThemeMode::Dark,
                );
                let tmp = self.data_dir.join("preview_md.html");
                if fs::write(&tmp, html).is_ok() {
                    self.status_toast = Some("Rendered Markdown -> Web View".into());
                    return Some(tmp);
                }
            }
            None
        } else {
            None
        }
    }

    pub fn drain_worker_events(&mut self) -> bool {
        let mut dirty = false;
        let mut preview_dirty = false;
        let cfg = self.config.clone();

        while let Ok(res) = self.scanner.rx.try_recv() {
            if let Some(tab) = self.panes[res.pane_idx]
                .tabs
                .iter_mut()
                .find(|t| t.id == res.tab_id)
            {
                if let Some(drives) = res.drives_info {
                    tab.computer_drives = drives;
                    tab.entries.clear();
                } else {
                    tab.entries = res.entries;
                }
                tab.last_scan_ms = res.elapsed_ms;
                tab.free_bytes = res.free_bytes;
                tab.total_bytes = res.total_bytes;
                tab.loading = false;
                tab.error = res.error;
                tab.rebuild_visible(&cfg);
                if let Some(target_name) = tab.pending_select_name.take() {
                    if let Some(vis_pos) = tab.visible_indices.iter().position(|&raw_idx| {
                        tab.entries
                            .get(raw_idx)
                            .is_some_and(|e| e.name_lower == target_name)
                    }) {
                        tab.cursor = vis_pos;
                        tab.selected.clear();
                        tab.selected.insert(vis_pos);
                        tab.scroll_y = (vis_pos as f32 * 28.0 - 120.0).max(0.0);
                    }
                }
                dirty = true;
                preview_dirty = true;
            }
        }

        while let Ok(req) = self.file_ops.conflict_rx.try_recv() {
            self.pending_conflict = Some(req);
            self.conflict_apply_all = false;
            self.focus = InputFocus::ConflictModal;
            dirty = true;
        }

        while let Ok(prog) = self.file_ops.rx.try_recv() {
            let was_active = self.copy_progress.is_some();
            let finished = !prog.active;
            if let Some(ref msg) = prog.finished_ok {
                self.status_toast = Some(msg.clone());
            } else if let Some(ref err) = prog.error {
                self.status_toast = Some(format!("Op error: {}", err));
            }
            if !was_active && prog.active {
                self.progress_card_collapsed = false;
                self.progress_card_force_open = false;
            }
            self.copy_progress = if prog.active { Some(prog) } else { None };
            if finished {
                self.progress_card_collapsed = false;
                self.progress_card_force_open = false;
                self.refresh_pane(0);
                if self.config.pane_layout != PaneLayoutMode::Single {
                    self.refresh_pane(1);
                }
                preview_dirty = true;
            }
            dirty = true;
        }

        while let Ok(item) = self.search_worker.rx.try_recv() {
            if let Some(tab) = self.panes[item.pane_idx]
                .tabs
                .iter_mut()
                .find(|t| t.id == item.tab_id)
            {
                tab.entries.extend(item.entries);
                tab.loading = !item.done;
                tab.rebuild_visible(&cfg);
                dirty = true;
                if item.done {
                    preview_dirty = true;
                }
            }
        }

        if preview_dirty {
            self.update_preview();
        }
        dirty
    }

    pub fn save_session(&mut self) {
        let to_saved = |tabs: &[TabState]| -> Vec<crate::config::settings::SavedTab> {
            tabs.iter()
                .filter(|t| !t.is_search_tab && !t.is_paper_view)
                .map(|t| crate::config::settings::SavedTab {
                    path: t.path.to_string_lossy().into_owned(),
                    label: t.custom_label.clone(),
                    locked: t.locked,
                    pinned: t.pinned,
                })
                .collect()
        };
        self.config.left_tabs = to_saved(&self.panes[0].tabs);
        self.config.right_tabs = to_saved(&self.panes[1].tabs);
        self.config.save(&self.data_dir);
        self.mini_tree.save(&self.data_dir);
        self.tags.save(&self.data_dir);
        self.paper_folder.save(&self.data_dir);
    }
}

fn read_file_head_safe(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    let read_sync = move |p: &Path| -> Result<Vec<u8>, String> {
        use std::io::Read;
        let open_res = fs::File::open(p).or_else(|_| {
            let lp = crate::fs::scanner::to_long_path(p);
            fs::File::open(lp)
        });
        let mut f = open_res.map_err(|e| format!("Unable to open file: {}", e))?;
        let mut buf = vec![0u8; max_bytes];
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("Unable to read file: {}", e))?;
        buf.truncate(n);
        Ok(buf)
    };

    // Guard network/UNC preview reads with a 400ms timeout so a busy/offline NAS NEVER hangs the UI!
    if crate::fs::is_network_or_unc_path(path) {
        let p_owned = path.to_path_buf();
        let (tx, rx) = crossbeam_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send(read_sync(&p_owned));
        });
        match rx.recv_timeout(std::time::Duration::from_millis(400)) {
            Ok(res) => res,
            Err(_) => Err("Network preview timed out (busy/offline)".into()),
        }
    } else {
        read_sync(path)
    }
}

/// Decodes UTF-16 LE/BE (with or without BOM), UTF-8 (handling 4KB edge truncation cleanly),
/// and Windows system ANSI/CP949 text files so Windows `.inf`, `.ini`, `.txt`, and `.log`
/// files always preview as readable text instead of being misclassified as binary.
fn decode_text_preview(buf: &[u8]) -> Option<String> {
    if buf.is_empty() {
        return Some(String::new());
    }
    // 1. UTF-16 LE with BOM (`FF FE`)
    if buf.len() >= 2 && buf[0] == 0xFF && buf[1] == 0xFE {
        let payload = &buf[2..];
        let units: Vec<u16> = payload
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    // 2. UTF-16 BE with BOM (`FE FF`)
    if buf.len() >= 2 && buf[0] == 0xFE && buf[1] == 0xFF {
        let payload = &buf[2..];
        let units: Vec<u16> = payload
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    // 3. BOM-less UTF-16 LE heuristic (common in Windows driver .inf/.ini files)
    if buf.len() >= 4 {
        let sample_pairs = (buf.len() / 2).min(64);
        let ascii_utf16_pairs = buf
            .chunks_exact(2)
            .take(sample_pairs)
            .filter(|c| c[1] == 0 && (c[0] == b'\t' || c[0] == b'\r' || c[0] == b'\n' || (0x20..=0x7E).contains(&c[0])))
            .count();
        if sample_pairs >= 4 && ascii_utf16_pairs * 10 >= sample_pairs * 7 {
            let units: Vec<u16> = buf
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            return Some(String::from_utf16_lossy(&units));
        }
    }

    // 4. Reject true binary files (contains NUL byte or excessive non-whitespace control bytes)
    if buf.contains(&0) {
        return None;
    }
    let bad_ctrl = buf
        .iter()
        .filter(|&&b| b < 0x20 && b != b'\t' && b != b'\r' && b != b'\n' && b != 0x0C && b != 0x1B)
        .count();
    if bad_ctrl * 50 > buf.len().max(1) {
        return None;
    }

    // 5. UTF-8 (strip optional UTF-8 BOM + safely ignore incomplete trailing char at 4KB head cutoff)
    let slice = if buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &buf[3..]
    } else {
        buf
    };
    match std::str::from_utf8(slice) {
        Ok(s) => return Some(s.to_string()),
        Err(e) if e.error_len().is_none() => {
            if let Ok(s) = std::str::from_utf8(&slice[..e.valid_up_to()]) {
                return Some(s.to_string());
            }
        }
        Err(_) => {}
    }

    // 6. Legacy Windows ANSI / CP949 (EUC-KR) text via Win32 MultiByteToWideChar(CP_ACP)
    use windows::Win32::Globalization::{CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
    unsafe {
        let needed = MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), slice, None);
        if needed > 0 {
            let mut wide = vec![0u16; needed as usize];
            let written = MultiByteToWideChar(
                CP_ACP,
                MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
                slice,
                Some(&mut wide),
            );
            if written > 0 {
                return Some(String::from_utf16_lossy(&wide[..written as usize]));
            }
        }
    }
    None
}

fn read_text_head(path: &Path, max_bytes: usize) -> Option<String> {
    let buf = read_file_head_safe(path, max_bytes).ok()?;
    decode_text_preview(&buf).or_else(|| Some(String::from_utf8_lossy(&buf).into_owned()))
}

fn load_quick_preview(path: &Path, allow_text: bool, allow_hex: bool) -> (String, bool) {
    if !allow_text && !allow_hex {
        return (String::from("(Text & Hex preview disabled in Settings F9)"), false);
    }
    // Fast skip for known large binary/media extensions when Hex preview is disabled (zero disk I/O!)
    if !allow_hex {
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            let ext_l = ext.to_lowercase();
            if ext_l == "pdf" {
                return (String::from("[PDF Document — Page 1 rendered above / Press Space for larger view]"), false);
            }
            if matches!(
                ext_l.as_str(),
                "exe" | "dll" | "msi" | "iso" | "zip" | "7z" | "rar" | "tar" | "gz" | "xz"
                    | "mp4" | "mkv" | "avi" | "mov" | "mp3" | "wav" | "flac" | "bin"
                    | "dat" | "pak" | "cab" | "vhd" | "vhdx"
            ) {
                return (String::from("[Binary file — Enable 'Preview: Binary Hex' in Settings (F9)]"), false);
            }
        }
    }
    let buf = match read_file_head_safe(path, 4096) {
        Ok(b) => b,
        Err(e) => return (format!("({})", e), false),
    };
    if buf.is_empty() {
        return (String::from("(Empty file)"), false);
    }
    if let Some(text) = decode_text_preview(&buf) {
        if allow_text {
            return (text, false);
        } else if !allow_hex {
            return (String::from("(Text preview disabled in Settings F9)"), false);
        }
    }
    if !allow_hex {
        return (String::from("[Binary file — Enable 'Preview: Binary Hex' in Settings (F9)]"), false);
    }
    let mut hex = String::with_capacity(2048);
    for (row, chunk) in buf.iter().take(512).collect::<Vec<_>>().chunks(16).enumerate() {
        hex.push_str(&format!("{:04X}: ", row * 16));
        for b in chunk {
            hex.push_str(&format!("{:02X} ", b));
        }
        hex.push('\n');
    }
    (hex, true)
}
