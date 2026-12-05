use crate::app::{AppState, InputFocus, LeftPanelMode, SettingsTab, UiTarget};
use crate::config::{ColorRgba, PaneLayoutMode, SortColumn, SortDirection, ThemeMode, ViewMode};
use crate::fs::{current_filetime_u64, format_age_badge, format_filetime, format_size};
use crate::power::catalog::CatalogAction;
use crate::shell::IconCache;
use std::path::PathBuf;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_ROUNDED_RECT, D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{PCWSTR, w};

pub const TOOLBAR_H: f32 = 40.0;
pub const ADDRESS_H: f32 = 34.0;
pub const TABBAR_H: f32 = 32.0;
pub const HEADER_H: f32 = 26.0;
pub const ROW_H: f32 = 26.0;
pub const LEFT_ROW_H: f32 = 28.0;
pub const STATUS_H: f32 = 26.0;

#[derive(Debug, Clone, Copy)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
    pub fn offset(&self, dx: f32, dy: f32) -> Self {
        Self::new(self.x + dx, self.y + dy, self.w, self.h)
    }
    pub fn to_d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RenderOverlayRects {
    pub preview_rect: Option<RectF>,
    pub quick_peek_rect: Option<RectF>,
    pub preview_has_image: bool,
}

#[derive(Debug, Clone)]
pub enum LeftEntryAction {
    Navigate(String),
    RunFilter(String),
    OpenApp(String),
    OpenPaperTab,
}

#[derive(Debug, Clone)]
pub struct LeftEntryItem {
    pub rect: RectF,
    pub label: String,
    pub icon: &'static str,
    pub match_path: Option<String>,
    pub action: LeftEntryAction,
    pub indent: u8,
    pub toggle_rect: Option<RectF>,
    pub expand_path: Option<String>,
    pub is_expanded: bool,
}

#[derive(Debug, Clone)]
pub struct PaneLayout {
    pub bounds: RectF,
    pub tab_bar: RectF,
    pub col_header: RectF,
    pub list_body: RectF,
}

#[derive(Debug, Clone)]
pub struct UiLayout {
    pub toolbar: RectF,
    pub address_bar: RectF,
    pub breadcrumbs: Vec<(RectF, String, PathBuf)>,
    pub filter_box: RectF,
    pub tree_panel: Option<RectF>,
    pub left_mode_tabs: Vec<(RectF, LeftPanelMode, &'static str)>,
    pub left_headers: Vec<(RectF, String)>,
    pub left_items: Vec<LeftEntryItem>,
    pub quick_access_add_btn: Option<RectF>,
    pub network_add_btn: Option<RectF>,
    pub catalog_add_tool_btn: Option<RectF>,
    pub preview_panel: Option<RectF>,
    pub panes: Vec<PaneLayout>,
    pub status_bar: RectF,
    pub toolbar_buttons: Vec<(RectF, &'static str, &'static str)>,
    pub palette_modal: Option<RectF>,
    pub palette_rows: Vec<(RectF, &'static str, &'static str)>,
    pub settings_modal: Option<RectF>,
    pub settings_tabs: Vec<(RectF, SettingsTab, &'static str)>,
    pub settings_rows: Vec<(RectF, String, String, String, bool)>,
    pub settings_del_btns: Vec<(RectF, usize)>,
    pub settings_add_tool_btn: Option<RectF>,
    pub settings_open_toml_btn: Option<RectF>,
    pub conflict_modal: Option<RectF>,
    pub conflict_btns: Vec<(RectF, &'static str, &'static str)>,
    pub batch_rename_modal: Option<RectF>,
    pub batch_rename_fields: Vec<(RectF, usize, &'static str)>,
    pub batch_rename_btns: Vec<(RectF, &'static str, &'static str)>,
}

pub fn compute_layout(width: f32, height: f32, state: &AppState) -> UiLayout {
    let toolbar = RectF::new(0.0, 0.0, width, TOOLBAR_H);

    let btn_specs: &[(&str, &str, f32)] = &[
        ("back", "◀", 32.0),
        ("fwd", "▶", 32.0),
        ("up", "▲", 32.0),
        ("refresh", "↻", 32.0),
        ("dual", "Dual", 46.0),
        ("view", "View", 46.0),
        ("tree", "Side", 44.0),
        ("preview", "Prev", 46.0),
        ("hidden", "Hid", 38.0),
        ("newdir", "+Dir", 44.0),
        ("find", "Find", 44.0),
        ("rename", "Rename", 58.0),
        ("sizes", "Sizes", 48.0),
        ("hash", "SHA", 44.0),
        ("cmd", "Cmd", 44.0),
        ("cfg", "Cfg", 42.0),
        ("theme", "Theme", 54.0),
    ];
    let mut toolbar_buttons = Vec::with_capacity(btn_specs.len());
    let mut bx = 8.0;
    for &(id, label, bw) in btn_specs {
        if bx + bw > width - 8.0 {
            break;
        }
        toolbar_buttons.push((RectF::new(bx, 6.0, bw, TOOLBAR_H - 12.0), id, label));
        bx += bw + 5.0;
    }

    let filter_w = 250.0f32.min((width * 0.28).max(120.0));
    let address_bar = RectF::new(
        8.0,
        TOOLBAR_H + 4.0,
        (width - filter_w - 24.0).max(120.0),
        ADDRESS_H - 8.0,
    );

    // Clickable Breadcrumb segments (1.9)
    let mut breadcrumbs = Vec::new();
    let cur_path_str = state.active_pane_ref().active().path.to_string_lossy().into_owned();
    let mut bc_x = address_bar.x + 6.0;
    let mut acc = PathBuf::new();
    for comp in std::path::Path::new(&cur_path_str).components() {
        acc.push(comp.as_os_str());
        let seg = comp.as_os_str().to_string_lossy().into_owned();
        if seg == "\\" {
            continue;
        }
        let target_p = crate::app::normalize_dir_path(acc.clone());
        let seg_w = (seg.chars().count() as f32 * 8.2 + 18.0).clamp(32.0, 180.0);
        if bc_x + seg_w > address_bar.x + address_bar.w - 16.0 {
            break;
        }
        breadcrumbs.push((
            RectF::new(bc_x, address_bar.y + 2.0, seg_w, address_bar.h - 4.0),
            seg,
            target_p,
        ));
        bc_x += seg_w + 10.0;
    }
    let filter_box = RectF::new(
        width - filter_w - 8.0,
        TOOLBAR_H + 4.0,
        filter_w,
        ADDRESS_H - 8.0,
    );

    let body_top = TOOLBAR_H + ADDRESS_H;
    let body_h = (height - body_top - STATUS_H).max(60.0);

    let mut center_x = 0.0;
    let mut center_w = width;

    let mut left_mode_tabs = Vec::new();
    let mut left_headers = Vec::new();
    let mut left_items = Vec::new();
    let mut quick_access_add_btn = None;
    let mut network_add_btn = None;
    let mut catalog_add_tool_btn = None;

    let tree_panel = if state.config.show_tree && width > 460.0 {
        let tw = state.config.tree_width.clamp(150.0, (width * 0.45).max(180.0));
        center_x += tw;
        center_w -= tw;
        let tr = RectF::new(0.0, body_top, tw, body_h);

        // Simplified Left Panel tabs: Tree | Paper (+ optional Cat when enabled in Settings F9)
        let mut modes: Vec<(LeftPanelMode, &'static str)> = vec![(LeftPanelMode::Tree, "Tree")];
        if state.config.show_catalog_tab {
            modes.push((LeftPanelMode::Catalog, "Cat"));
        }
        modes.push((LeftPanelMode::Paper, "Paper"));
        let tab_w = (tw - 14.0) / modes.len() as f32;
        for (i, &(m, lbl)) in modes.iter().enumerate() {
            left_mode_tabs.push((
                RectF::new(6.0 + i as f32 * (tab_w + 1.5), body_top + 6.0, tab_w - 2.0, 26.0),
                m,
                lbl,
            ));
        }

        let mut ty = body_top + 40.0;
        let max_y = body_top + body_h - 6.0;

        fn push_tree_children(
            parent_path: &str,
            depth: u8,
            tw: f32,
            ty: &mut f32,
            max_y: f32,
            state: &AppState,
            out: &mut Vec<LeftEntryItem>,
        ) {
            if depth > 3 || *ty + LEFT_ROW_H > max_y {
                return;
            }
            let key = crate::app::normalize_dir_path(PathBuf::from(parent_path))
                .to_string_lossy()
                .to_lowercase();
            let Some(children) = state.tree_children.get(&key) else {
                return;
            };
            for ch in children {
                if *ty + LEFT_ROW_H > max_y {
                    break;
                }
                let s = ch.to_string_lossy().into_owned();
                let ck = s.to_lowercase();
                let exp = state.tree_expanded.contains(&ck);
                let lbl = ch
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|x| !x.is_empty())
                    .unwrap_or(&s)
                    .to_string();
                let x_ind = 6.0 + depth as f32 * 14.0;
                let tog = if depth < 3 {
                    Some(RectF::new(x_ind + 2.0, *ty + 4.0, 16.0, LEFT_ROW_H - 10.0))
                } else {
                    None
                };
                out.push(LeftEntryItem {
                    rect: RectF::new(6.0, *ty, tw - 14.0, LEFT_ROW_H - 2.0),
                    label: lbl,
                    icon: "📁",
                    match_path: Some(ck),
                    action: LeftEntryAction::Navigate(s.clone()),
                    indent: depth,
                    toggle_rect: tog,
                    expand_path: if depth < 3 { Some(s.clone()) } else { None },
                    is_expanded: exp,
                });
                *ty += LEFT_ROW_H;
                if exp {
                    push_tree_children(&s, depth + 1, tw, ty, max_y, state, out);
                }
            }
        }

        let effective_mode = if state.left_mode == LeftPanelMode::MiniTree
            || (state.left_mode == LeftPanelMode::Catalog && !state.config.show_catalog_tab)
        {
            LeftPanelMode::Tree
        } else {
            state.left_mode
        };

        match effective_mode {
            LeftPanelMode::Tree => {
                left_headers.push((RectF::new(12.0, ty, tw - 44.0, 20.0), "QUICK ACCESS".into()));
                quick_access_add_btn = Some(RectF::new(tw - 30.0, ty - 1.0, 22.0, 20.0));
                ty += 22.0;
                for fav in &state.config.favorites {
                    if ty + LEFT_ROW_H > max_y {
                        break;
                    }
                    let lbl = std::path::Path::new(fav)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(fav)
                        .to_string();
                    left_items.push(LeftEntryItem {
                        rect: RectF::new(6.0, ty, tw - 14.0, LEFT_ROW_H - 2.0),
                        label: lbl,
                        icon: "★",
                        match_path: Some(fav.to_lowercase()),
                        action: LeftEntryAction::Navigate(fav.clone()),
                        indent: 0,
                        toggle_rect: None,
                        expand_path: None,
                        is_expanded: false,
                    });
                    ty += LEFT_ROW_H;
                }
                ty += 8.0;
                left_headers.push((RectF::new(12.0, ty, tw - 20.0, 20.0), "LOCAL DRIVES".into()));
                ty += 22.0;
                for drv in &state.drives {
                    if ty + LEFT_ROW_H > max_y {
                        break;
                    }
                    let dk = crate::app::normalize_dir_path(PathBuf::from(drv))
                        .to_string_lossy()
                        .to_lowercase();
                    let exp = state.tree_expanded.contains(&dk);
                    left_items.push(LeftEntryItem {
                        rect: RectF::new(6.0, ty, tw - 14.0, LEFT_ROW_H - 2.0),
                        label: drv.clone(),
                        icon: "💾",
                        match_path: Some(dk),
                        action: LeftEntryAction::Navigate(drv.clone()),
                        indent: 0,
                        toggle_rect: Some(RectF::new(8.0, ty + 4.0, 16.0, LEFT_ROW_H - 10.0)),
                        expand_path: Some(drv.clone()),
                        is_expanded: exp,
                    });
                    ty += LEFT_ROW_H;
                    if exp {
                        push_tree_children(drv, 1, tw, &mut ty, max_y, state, &mut left_items);
                    }
                }
                ty += 8.0;
                if ty + 22.0 <= max_y {
                    left_headers.push((RectF::new(12.0, ty, tw - 44.0, 20.0), "NETWORK".into()));
                    network_add_btn = Some(RectF::new(tw - 30.0, ty - 1.0, 22.0, 20.0));
                    ty += 22.0;
                    for ndrv in &state.net_drives {
                        if ty + LEFT_ROW_H > max_y {
                            break;
                        }
                        left_items.push(LeftEntryItem {
                            rect: RectF::new(6.0, ty, tw - 14.0, LEFT_ROW_H - 2.0),
                            label: ndrv.clone(),
                            icon: "🌐",
                            match_path: Some(ndrv.to_lowercase()),
                            action: LeftEntryAction::Navigate(ndrv.clone()),
                            indent: 0,
                            toggle_rect: None,
                            expand_path: None,
                            is_expanded: false,
                        });
                        ty += LEFT_ROW_H;
                    }
                    for npath in &state.config.network_paths {
                        if ty + LEFT_ROW_H > max_y {
                            break;
                        }
                        let lbl = npath.trim_start_matches('\\').to_string();
                        left_items.push(LeftEntryItem {
                            rect: RectF::new(6.0, ty, tw - 14.0, LEFT_ROW_H - 2.0),
                            label: lbl,
                            icon: "🌐",
                            match_path: Some(npath.to_lowercase()),
                            action: LeftEntryAction::Navigate(npath.clone()),
                            indent: 0,
                            toggle_rect: None,
                            expand_path: None,
                            is_expanded: false,
                        });
                        ty += LEFT_ROW_H;
                    }
                }
                // Compact RECENT section folded cleanly at bottom of Tree (replaces redundant Mini tab!)
                if !state.mini_tree.paths.is_empty() && ty + 48.0 <= max_y {
                    ty += 8.0;
                    left_headers.push((RectF::new(12.0, ty, tw - 20.0, 20.0), "RECENT".into()));
                    ty += 22.0;
                    for p in state.mini_tree.paths.iter().take(6) {
                        if ty + LEFT_ROW_H > max_y {
                            break;
                        }
                        let s = p.to_string_lossy().into_owned();
                        let lbl = p
                            .file_name()
                            .and_then(|n| n.to_str())
                            .filter(|x| !x.is_empty())
                            .unwrap_or(&s)
                            .to_string();
                        left_items.push(LeftEntryItem {
                            rect: RectF::new(6.0, ty, tw - 14.0, LEFT_ROW_H - 2.0),
                            label: lbl,
                            icon: "🕒",
                            match_path: Some(s.to_lowercase()),
                            action: LeftEntryAction::Navigate(s),
                            indent: 0,
                            toggle_rect: None,
                            expand_path: None,
                            is_expanded: false,
                        });
                        ty += LEFT_ROW_H;
                    }
                }
            }
            LeftPanelMode::MiniTree => {}
            LeftPanelMode::Catalog => {
                let mut last_cat = String::new();
                for item in &state.catalog.items {
                    if item.category != last_cat {
                        if !last_cat.is_empty() {
                            ty += 8.0;
                        }
                        if ty + 22.0 > max_y {
                            break;
                        }
                        left_headers.push((RectF::new(12.0, ty, tw - 44.0, 20.0), item.category.clone()));
                        if item.category.eq_ignore_ascii_case("TOOLS") {
                            catalog_add_tool_btn = Some(RectF::new(tw - 30.0, ty - 1.0, 22.0, 20.0));
                        }
                        ty += 22.0;
                        last_cat = item.category.clone();
                    }
                    if ty + LEFT_ROW_H > max_y {
                        break;
                    }
                    let (icon, match_path, action) = match &item.action {
                        CatalogAction::OpenFolder(p) => {
                            ("📂", Some(p.to_lowercase()), LeftEntryAction::Navigate(p.clone()))
                        }
                        CatalogAction::RunFilter(f) => ("🔎", None, LeftEntryAction::RunFilter(f.clone())),
                        CatalogAction::OpenApp(a) => ("⚡", None, LeftEntryAction::OpenApp(a.clone())),
                    };
                    left_items.push(LeftEntryItem {
                        rect: RectF::new(6.0, ty, tw - 14.0, LEFT_ROW_H - 2.0),
                        label: item.name.clone(),
                        icon,
                        match_path,
                        action,
                        indent: 0,
                        toggle_rect: None,
                        expand_path: None,
                        is_expanded: false,
                    });
                    ty += LEFT_ROW_H;
                }
            }
            LeftPanelMode::Paper => {
                left_headers.push((
                    RectF::new(12.0, ty, tw - 20.0, 20.0),
                    format!("PAPER FOLDER ({})", state.paper_folder.items.len()),
                ));
                ty += 22.0;
                left_items.push(LeftEntryItem {
                    rect: RectF::new(6.0, ty, tw - 14.0, LEFT_ROW_H - 2.0),
                    label: "Open in Tab (Ctrl+Shift+P adds)".into(),
                    icon: "📌",
                    match_path: None,
                    action: LeftEntryAction::OpenPaperTab,
                    indent: 0,
                    toggle_rect: None,
                    expand_path: None,
                    is_expanded: false,
                });
                ty += LEFT_ROW_H + 6.0;
                for p in &state.paper_folder.items {
                    if ty + LEFT_ROW_H > max_y {
                        break;
                    }
                    let lbl = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("item")
                        .to_string();
                    let parent = p
                        .parent()
                        .map(|d| d.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    left_items.push(LeftEntryItem {
                        rect: RectF::new(6.0, ty, tw - 14.0, LEFT_ROW_H - 2.0),
                        label: lbl,
                        icon: "📄",
                        match_path: None,
                        action: LeftEntryAction::Navigate(parent),
                        indent: 0,
                        toggle_rect: None,
                        expand_path: None,
                        is_expanded: false,
                    });
                    ty += LEFT_ROW_H;
                }
            }
        }

        Some(tr)
    } else {
        None
    };

    let preview_panel = if state.config.show_preview && center_w > 420.0 {
        let pw = state.config.preview_width.clamp(180.0, (center_w * 0.55).max(200.0));
        center_w -= pw;
        Some(RectF::new(center_x + center_w, body_top, pw, body_h))
    } else {
        None
    };

    let make_pane = |r: RectF| PaneLayout {
        bounds: r,
        tab_bar: RectF::new(r.x, r.y, r.w, TABBAR_H),
        col_header: RectF::new(r.x, r.y + TABBAR_H, r.w, HEADER_H),
        list_body: RectF::new(
            r.x,
            r.y + TABBAR_H + HEADER_H,
            r.w,
            (r.h - TABBAR_H - HEADER_H).max(20.0),
        ),
    };

    let panes = match state.config.pane_layout {
        PaneLayoutMode::Single => vec![make_pane(RectF::new(center_x, body_top, center_w, body_h))],
        PaneLayoutMode::DualVertical => {
            let half = (center_w / 2.0).floor();
            vec![
                make_pane(RectF::new(center_x, body_top, half - 2.0, body_h)),
                make_pane(RectF::new(center_x + half + 2.0, body_top, center_w - half - 2.0, body_h)),
            ]
        }
        PaneLayoutMode::DualHorizontal => {
            let half = (body_h / 2.0).floor();
            vec![
                make_pane(RectF::new(center_x, body_top, center_w, half - 2.0)),
                make_pane(RectF::new(center_x, body_top + half + 2.0, center_w, body_h - half - 2.0)),
            ]
        }
    };

    let status_bar = RectF::new(0.0, height - STATUS_H, width, STATUS_H);

    let (palette_modal, palette_rows) = if state.focus == InputFocus::CommandPalette {
        let pw = 580.0f32.min(width - 40.0);
        let q = state.input_buffer.to_lowercase();
        let hints: Vec<(&'static str, &'static str)> = crate::power::scripting::COMMAND_HINTS
            .iter()
            .copied()
            .filter(|(c, d)| q.is_empty() || c.to_lowercase().contains(&q) || d.to_lowercase().contains(&q))
            .take(10)
            .collect();
        let ph = 64.0 + hints.len() as f32 * 28.0;
        let px = ((width - pw) / 2.0).max(16.0);
        let py = TOOLBAR_H + ADDRESS_H + 18.0;
        let modal = RectF::new(px, py, pw, ph);
        let mut rows = Vec::with_capacity(hints.len());
        let mut hy = py + 52.0;
        for (cmd_txt, desc) in hints {
            rows.push((RectF::new(px + 10.0, hy, pw - 20.0, 26.0), cmd_txt, desc));
            hy += 28.0;
        }
        (Some(modal), rows)
    } else {
        (None, Vec::new())
    };

    let (settings_modal, settings_tabs, settings_rows, settings_del_btns, settings_add_tool_btn, settings_open_toml_btn) = if state.focus == InputFocus::SettingsModal {
        let sw = 580.0f32.min(width - 40.0);
        let cm = &state.config.context_menu;
        let items: Vec<(String, String, String, bool)> = match state.settings_tab {
            SettingsTab::General => vec![
                (
                    "theme".into(),
                    "Theme Mode (Dark / Light)".into(),
                    if state.config.theme_mode == ThemeMode::Dark { "Dark".into() } else { "Light".into() },
                    state.config.theme_mode == ThemeMode::Dark,
                ),
                (
                    "pane_layout".into(),
                    "Pane Layout (Single / Dual V / Dual H)".into(),
                    match state.config.pane_layout {
                        PaneLayoutMode::Single => "Single".into(),
                        PaneLayoutMode::DualVertical => "Dual V".into(),
                        PaneLayoutMode::DualHorizontal => "Dual H".into(),
                    },
                    state.config.pane_layout != PaneLayoutMode::Single,
                ),
                ("show_tree".into(), "Left Side Panel (Tree / Mini / Cat)".into(), on_off(state.config.show_tree), state.config.show_tree),
                ("show_preview".into(), "Right Preview / Info Panel".into(), on_off(state.config.show_preview), state.config.show_preview),
                ("show_hidden".into(), "Show Hidden Files (Ctrl+H)".into(), on_off(state.config.show_hidden), state.config.show_hidden),
                ("show_system".into(), "Show Protected System Files".into(), on_off(state.config.show_system), state.config.show_system),
                ("folders_first".into(), "Always Sort Folders First".into(), on_off(state.config.folders_first), state.config.folders_first),
                ("color_filter".into(), "Color Filters (Extension Highlight)".into(), on_off(state.color_filter.enabled), state.color_filter.enabled),
                ("ghost_filter".into(), "Ghost Filter (Hide Dotfiles / Clutter)".into(), on_off(state.ghost_filter.enabled), state.ghost_filter.enabled),
                ("show_catalog_tab".into(), "Show Catalog (Cat) Tab in Left Panel".into(), on_off(state.config.show_catalog_tab), state.config.show_catalog_tab),
                (
                    "terminal_shell".into(),
                    "Terminal Shell (Ctrl+~)".into(),
                    match state.config.terminal_shell {
                        crate::config::TerminalShell::Cmd => "CMD".into(),
                        crate::config::TerminalShell::PowerShell => "PowerShell".into(),
                    },
                    true,
                ),
                (
                    "rebuild_index".into(),
                    format!("Instant Search Index ({} items)", state.instant_index.count()),
                    if state.instant_index.is_indexing() { "Indexing".into() } else { "Rebuild".into() },
                    !state.instant_index.is_indexing(),
                ),
            ],
            SettingsTab::PreviewCols => vec![
                ("preview_images".into(), "Preview: Images (PNG / JPG / WebP / GIF)".into(), on_off(state.config.preview_images), state.config.preview_images),
                ("preview_pdf".into(), "Preview: PDF Documents (Page 1)".into(), on_off(state.config.preview_pdf), state.config.preview_pdf),
                ("preview_media".into(), "Preview: Video / Office / SVG Thumbnails".into(), on_off(state.config.preview_media), state.config.preview_media),
                ("preview_rich_docs".into(), "Preview: Markdown / HTML (Native Rich)".into(), on_off(state.config.preview_rich_docs), state.config.preview_rich_docs),
                ("preview_text".into(), "Preview: Text / Source Code".into(), on_off(state.config.preview_text), state.config.preview_text),
                ("preview_hex".into(), "Preview: Binary Hex Dump (May slow large files)".into(), on_off(state.config.preview_hex), state.config.preview_hex),
                ("col_1".into(), "Visible Column: Size".into(), on_off(state.config.visible_cols[1]), state.config.visible_cols[1]),
                ("col_2".into(), "Visible Column: Ext".into(), on_off(state.config.visible_cols[2]), state.config.visible_cols[2]),
                ("col_age".into(), "Visible Column: Age (OneCommander style)".into(), on_off(state.config.col_age_visible), state.config.col_age_visible),
                ("col_3".into(), "Visible Column: Modified".into(), on_off(state.config.visible_cols[3]), state.config.visible_cols[3]),
                ("col_4".into(), "Visible Column: Created".into(), on_off(state.config.visible_cols[4]), state.config.visible_cols[4]),
            ],
            SettingsTab::ContextMenu => {
                let mut v = vec![
                    (
                        "cm_fast".into(),
                        "Right-Click Mode (Shift/Ctrl+Click = Always Full Shell)".into(),
                        if cm.fast_custom_default { "Fast 0ms".into() } else { "Full OS".into() },
                        cm.fast_custom_default,
                    ),
                    ("cm_more".into(), "Show 'Windows Full Menu...' item at bottom".into(), on_off(cm.show_more_shell_item), cm.show_more_shell_item),
                    ("cm_open".into(), "Menu Group: Open / Open in New Tab".into(), on_off(cm.show_open_newtab), cm.show_open_newtab),
                    ("cm_clip".into(), "Menu Group: Cut / Copy / Paste".into(), on_off(cm.show_clipboard), cm.show_clipboard),
                    ("cm_ren_del".into(), "Menu Group: Rename / Delete".into(), on_off(cm.show_rename_delete), cm.show_rename_delete),
                    ("cm_path".into(), "Menu Group: Copy Full Path / File Name".into(), on_off(cm.show_copy_path), cm.show_copy_path),
                    ("cm_labels".into(), "Menu Group: Color Label Submenu".into(), on_off(cm.show_labels), cm.show_labels),
                    ("cm_power".into(), "Menu Group: Paper Folder / Hash / Run as Admin".into(), on_off(cm.show_power_tools), cm.show_power_tools),
                    ("cm_term".into(), "Menu Group: Open PowerShell Here".into(), on_off(cm.show_terminal), cm.show_terminal),
                    ("cm_props".into(), "Menu Group: Properties".into(), on_off(cm.show_properties), cm.show_properties),
                ];
                for (ti, tool) in cm.custom_tools.iter().enumerate() {
                    v.push((
                        format!("cm_tool_{}", ti),
                        format!("Tool: {}", tool.name),
                        on_off(tool.enabled),
                        tool.enabled,
                    ));
                }
                v
            }
        };

        let extra_bar = if state.settings_tab == SettingsTab::ContextMenu { 36.0 } else { 0.0 };
        let sh = (130.0 + extra_bar + items.len() as f32 * 30.0).min(height - 32.0);
        let sx = ((width - sw) / 2.0).max(16.0);
        let sy = ((height - sh) / 2.0).max(16.0);
        let modal = RectF::new(sx, sy, sw, sh);

        let tab_specs = [
            (SettingsTab::General, "General"),
            (SettingsTab::PreviewCols, "Preview & Cols"),
            (SettingsTab::ContextMenu, "Context Menu"),
        ];
        let mut stabs = Vec::new();
        let tw = (sw - 36.0) / 3.0;
        for (i, &(st, lbl)) in tab_specs.iter().enumerate() {
            stabs.push((RectF::new(sx + 14.0 + i as f32 * (tw + 4.0), sy + 46.0, tw, 28.0), st, lbl));
        }

        let mut rows = Vec::with_capacity(items.len());
        let mut del_btns = Vec::new();
        let mut ry = sy + 84.0;
        let footer_limit = sy + sh - 38.0 - extra_bar;
        for (key, lbl, val, is_on) in items {
            if ry + 28.0 > footer_limit {
                break;
            }
            if let Some(ti_s) = key.strip_prefix("cm_tool_") {
                if let Ok(ti) = ti_s.parse::<usize>() {
                    del_btns.push((RectF::new(sx + sw - 44.0, ry + 3.0, 28.0, 22.0), ti));
                    rows.push((RectF::new(sx + 14.0, ry, sw - 64.0, 28.0), key, lbl, val, is_on));
                    ry += 30.0;
                    continue;
                }
            }
            rows.push((RectF::new(sx + 14.0, ry, sw - 28.0, 28.0), key, lbl, val, is_on));
            ry += 30.0;
        }
        let add_btn = if state.settings_tab == SettingsTab::ContextMenu {
            Some(RectF::new(sx + 14.0, sy + sh - 70.0, 210.0, 28.0))
        } else {
            None
        };
        let toml_btn = Some(RectF::new(sx + sw - 148.0, sy + sh - 32.0, 134.0, 24.0));
        (Some(modal), stabs, rows, del_btns, add_btn, toml_btn)
    } else {
        (None, Vec::new(), Vec::new(), Vec::new(), None, None)
    };

    // Smart Overwrite Conflict Modal (1.24)
    let (conflict_modal, conflict_btns) = if state.focus == InputFocus::ConflictModal && state.pending_conflict.is_some() {
        let cw = 480.0f32.min(width - 32.0);
        let ch = 220.0f32;
        let cx = ((width - cw) * 0.5).max(16.0);
        let cy = ((height - ch) * 0.5).max(16.0);
        let m = RectF::new(cx, cy, cw, ch);
        let btns = vec![
            (RectF::new(cx + 16.0, cy + 132.0, 190.0, 24.0), "apply_all", "Apply to all conflicts"),
            (RectF::new(cx + 16.0, cy + ch - 44.0, 102.0, 30.0), "overwrite", "Overwrite"),
            (RectF::new(cx + 126.0, cy + ch - 44.0, 102.0, 30.0), "keep", "Keep Both"),
            (RectF::new(cx + 236.0, cy + ch - 44.0, 96.0, 30.0), "skip", "Skip"),
            (RectF::new(cx + cw - 110.0, cy + ch - 44.0, 94.0, 30.0), "cancel", "Cancel"),
        ];
        (Some(m), btns)
    } else {
        (None, Vec::new())
    };

    // Batch Rename Live Preview Modal (2.21)
    let (batch_rename_modal, batch_rename_fields, batch_rename_btns) =
        if state.focus == InputFocus::BatchRenameModal && state.batch_rename_modal.is_some() {
            let bw = 640.0f32.min(width - 32.0);
            let bh = 460.0f32.min(height - 32.0);
            let bx = ((width - bw) * 0.5).max(16.0);
            let by = ((height - bh) * 0.5).max(16.0);
            let m = RectF::new(bx, by, bw, bh);
            let fields = vec![
                (RectF::new(bx + 120.0, by + 48.0, bw - 136.0, 26.0), 0usize, "Pattern:"),
                (RectF::new(bx + 120.0, by + 82.0, (bw - 146.0) * 0.5, 26.0), 1usize, "Find:"),
                (
                    RectF::new(bx + 120.0 + (bw - 146.0) * 0.5 + 10.0, by + 82.0, (bw - 146.0) * 0.5, 26.0),
                    2usize,
                    "Replace:",
                ),
            ];
            let btns = vec![
                (RectF::new(bx + bw - 226.0, by + bh - 42.0, 114.0, 30.0), "apply", "Apply Rename"),
                (RectF::new(bx + bw - 104.0, by + bh - 42.0, 88.0, 30.0), "cancel", "Cancel"),
            ];
            (Some(m), fields, btns)
        } else {
            (None, Vec::new(), Vec::new())
        };

    UiLayout {
        toolbar,
        address_bar,
        breadcrumbs,
        filter_box,
        tree_panel,
        left_mode_tabs,
        left_headers,
        left_items,
        quick_access_add_btn,
        network_add_btn,
        catalog_add_tool_btn,
        preview_panel,
        panes,
        status_bar,
        toolbar_buttons,
        palette_modal,
        palette_rows,
        settings_modal,
        settings_tabs,
        settings_rows,
        settings_del_btns,
        settings_add_tool_btn,
        settings_open_toml_btn,
        conflict_modal,
        conflict_btns,
        batch_rename_modal,
        batch_rename_fields,
        batch_rename_btns,
    }
}

pub fn compute_rename_box_rect(layout: &UiLayout, state: &AppState) -> Option<RectF> {
    let ap = state.active_pane.min(layout.panes.len().saturating_sub(1));
    let pl = layout.panes.get(ap)?;
    let tab = state.panes[ap].active();
    let _entry = tab.entry_at_visible(tab.cursor)?;
    match tab.view_mode {
        ViewMode::Details | ViewMode::List => {
            let ry = (pl.list_body.y + tab.cursor as f32 * ROW_H - tab.scroll_y)
                .clamp(pl.list_body.y, (pl.list_body.y + pl.list_body.h - ROW_H).max(pl.list_body.y));
            let w = (state.config.col_widths[0] - 26.0)
                .max(260.0)
                .min((pl.list_body.w - 38.0).max(120.0));
            Some(RectF::new(pl.list_body.x + 26.0, ry, w, ROW_H))
        }
        ViewMode::Tiles | ViewMode::Thumbnails => {
            let (cell_w, cell_h) = if tab.view_mode == ViewMode::Tiles {
                (220.0f32, 52.0f32)
            } else {
                (116.0f32, 96.0f32)
            };
            let cols = ((pl.list_body.w - 16.0) / cell_w).floor().max(1.0) as usize;
            let row = tab.cursor / cols;
            let col = tab.cursor % cols;
            let cx = pl.list_body.x + 6.0 + col as f32 * cell_w;
            let cy = pl.list_body.y + 4.0 + row as f32 * cell_h - tab.scroll_y + (cell_h - 28.0);
            let w = 240.0f32.min((pl.list_body.w - 20.0).max(120.0));
            let x = cx.min((pl.list_body.x + pl.list_body.w - w - 10.0).max(pl.list_body.x + 6.0));
            let y = cy.clamp(pl.list_body.y, (pl.list_body.y + pl.list_body.h - 28.0).max(pl.list_body.y));
            Some(RectF::new(x, y, w, 26.0))
        }
    }
}

pub struct Renderer {
    d2d_factory: ID2D1Factory,
    #[allow(dead_code)]
    dwrite_factory: IDWriteFactory,
    target: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    icon_cache: IconCache,
    font_ui: IDWriteTextFormat,
    font_bold: IDWriteTextFormat,
    font_h1: IDWriteTextFormat,
    font_h2: IDWriteTextFormat,
    font_center: IDWriteTextFormat,
    font_right: IDWriteTextFormat,
    font_mono: IDWriteTextFormat,
}

impl Renderer {
    pub fn new() -> windows::core::Result<Self> {
        let d2d_factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite_factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let font_ui = create_text_format(&dwrite_factory, w!("Segoe UI"), 13.0, false, DWRITE_TEXT_ALIGNMENT_LEADING, false)?;
        let font_bold = create_text_format(&dwrite_factory, w!("Segoe UI"), 13.0, true, DWRITE_TEXT_ALIGNMENT_LEADING, false)?;
        let font_h1 = create_text_format(&dwrite_factory, w!("Segoe UI"), 18.0, true, DWRITE_TEXT_ALIGNMENT_LEADING, true)?;
        let font_h2 = create_text_format(&dwrite_factory, w!("Segoe UI"), 15.0, true, DWRITE_TEXT_ALIGNMENT_LEADING, true)?;
        let font_center = create_text_format(&dwrite_factory, w!("Segoe UI"), 12.0, true, DWRITE_TEXT_ALIGNMENT_CENTER, false)?;
        let font_right = create_text_format(&dwrite_factory, w!("Segoe UI"), 12.5, false, DWRITE_TEXT_ALIGNMENT_TRAILING, false)?;
        let font_mono = create_text_format(&dwrite_factory, w!("Consolas"), 12.0, false, DWRITE_TEXT_ALIGNMENT_LEADING, true)?;

        Ok(Self {
            d2d_factory,
            dwrite_factory,
            target: None,
            brush: None,
            icon_cache: IconCache::new(),
            font_ui,
            font_bold,
            font_h1,
            font_h2,
            font_center,
            font_right,
            font_mono,
        })
    }

    fn ensure_target(&mut self, hwnd: HWND, width: u32, height: u32) -> windows::core::Result<()> {
        if self.target.is_none() {
            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                ..Default::default()
            };
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U {
                    width: width.max(1),
                    height: height.max(1),
                },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            let target = unsafe { self.d2d_factory.CreateHwndRenderTarget(&rt_props, &hwnd_props)? };
            let brush = unsafe {
                target.CreateSolidColorBrush(&ColorRgba::from_hex(0xFFFFFF, 1.0).to_d2d(), None)?
            };
            self.target = Some(target);
            self.brush = Some(brush);
        }
        Ok(())
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if let Some(ref target) = self.target {
            unsafe {
                let _ = target.Resize(&D2D_SIZE_U {
                    width: width.max(1),
                    height: height.max(1),
                });
            }
        }
    }

    pub fn render(&mut self, hwnd: HWND, client: RECT, state: &AppState) -> RenderOverlayRects {
        let mut overlay_rects = RenderOverlayRects::default();
        let w = (client.right - client.left).max(1) as u32;
        let h = (client.bottom - client.top).max(1) as u32;
        if self.ensure_target(hwnd, w, h).is_err() {
            return overlay_rects;
        }
        let modal_covering = state.quick_peek
            || state.focus == InputFocus::CommandPalette
            || state.focus == InputFocus::SettingsModal
            || state.focus == InputFocus::ConflictModal
            || state.focus == InputFocus::BatchRenameModal;
        let target = self.target.as_ref().unwrap().clone();
        let brush = self.brush.as_ref().unwrap().clone();
        let layout = compute_layout(w as f32, h as f32, state);
        let th = &state.theme;
        let is_dark = state.config.theme_mode == ThemeMode::Dark;
        let now_ft = current_filetime_u64();
        let active_path_lower = state
            .active_pane_ref()
            .active()
            .path
            .to_string_lossy()
            .to_lowercase();

        unsafe {
            target.BeginDraw();
            target.Clear(Some(&th.bg_window.to_d2d()));

            // 1. Sleek Modern Ghost Toolbar (borderless idle, soft hover pill, subtle elevated active + thin 2px underline)
            fill_rect(&target, &brush, layout.toolbar, th.bg_toolbar);
            draw_hline(&target, &brush, 0.0, w as f32, TOOLBAR_H, th.border);
            let active_pill_bg = if is_dark {
                ColorRgba::from_hex(0x30303A, 1.0)
            } else {
                ColorRgba::from_hex(0xE2E8F0, 1.0)
            };
            let pressed_pill_bg = if is_dark {
                ColorRgba::from_hex(0x3B3B48, 1.0)
            } else {
                ColorRgba::from_hex(0xCBD5E1, 1.0)
            };
            for &(rect, id, label) in &layout.toolbar_buttons {
                let tgt = UiTarget::ToolbarBtn(id);
                let is_pressed = state.pressed_target.as_ref() == Some(&tgt);
                let is_hover = state.hover_target.as_ref() == Some(&tgt);
                let active_btn = (id == "dual" && state.config.pane_layout != PaneLayoutMode::Single)
                    || (id == "tree" && state.config.show_tree)
                    || (id == "preview" && state.config.show_preview)
                    || (id == "branch" && state.active_pane_ref().active().is_branch_view)
                    || (id == "ghost" && state.ghost_filter.enabled)
                    || (id == "preset" && state.visual_preset != crate::power::VisualFilterPreset::All)
                    || (id == "hoverbox" && state.hover_box_enabled)
                    || (id == "hidden" && state.config.show_hidden);

                let draw_r = if is_pressed { rect.offset(0.0, 1.0) } else { rect };
                if is_pressed {
                    fill_rounded(&target, &brush, draw_r, 6.0, pressed_pill_bg);
                } else if active_btn {
                    fill_rounded(&target, &brush, draw_r, 6.0, active_pill_bg);
                    let ind_w = (draw_r.w * 0.48).max(14.0);
                    let ind_x = draw_r.x + (draw_r.w - ind_w) * 0.5;
                    fill_rounded(
                        &target,
                        &brush,
                        RectF::new(ind_x, draw_r.y + draw_r.h - 2.5, ind_w, 2.5),
                        1.25,
                        th.accent,
                    );
                } else if is_hover {
                    fill_rounded(&target, &brush, draw_r, 6.0, th.bg_hover);
                }
                let display_lbl = if id == "preset" && state.visual_preset != crate::power::VisualFilterPreset::All {
                    state.visual_preset.label()
                } else {
                    label
                };
                let txt_col = if active_btn || is_hover || is_pressed {
                    th.text_primary
                } else {
                    th.text_secondary
                };
                draw_text(&target, &brush, &self.font_center, display_lbl, draw_r, txt_col);
            }

            // 2. Address bar & Live Filter box
            fill_rect(&target, &brush, RectF::new(0.0, TOOLBAR_H, w as f32, ADDRESS_H), th.bg_toolbar);
            draw_hline(&target, &brush, 0.0, w as f32, TOOLBAR_H + ADDRESS_H, th.border);

            let addr_focused = state.focus == InputFocus::AddressBar || state.focus == InputFocus::AddNetworkPath;
            fill_rounded(&target, &brush, layout.address_bar, 5.0, th.bg_input);
            stroke_rounded(
                &target,
                &brush,
                layout.address_bar,
                5.0,
                if addr_focused { th.border_active } else { th.border },
                if addr_focused { 1.5 } else { 1.0 },
            );
            if state.focus == InputFocus::AddressBar || state.focus == InputFocus::AddNetworkPath {
                // Native Win32 EDIT control is visible and handles full caret/selection/IME rendering!
            } else {
                for (bi, (br, seg, _)) in layout.breadcrumbs.iter().enumerate() {
                    let is_h = state.hover_target.as_ref() == Some(&UiTarget::Breadcrumb(bi));
                    if is_h {
                        fill_rounded(&target, &brush, *br, 4.0, th.bg_hover);
                        stroke_rounded(&target, &brush, *br, 4.0, th.border_active, 1.0);
                    }
                    draw_text(
                        &target,
                        &brush,
                        if bi + 1 == layout.breadcrumbs.len() { &self.font_bold } else { &self.font_ui },
                        seg,
                        inset(*br, 6.0, 0.0),
                        if is_h { th.accent } else { th.text_primary },
                    );
                    if bi + 1 < layout.breadcrumbs.len() {
                        draw_text(
                            &target,
                            &brush,
                            &self.font_center,
                            "›",
                            RectF::new(br.x + br.w, br.y, 10.0, br.h),
                            th.text_muted,
                        );
                    }
                }
            }

            let filter_focused = state.focus == InputFocus::FilterBox || state.focus == InputFocus::SearchBox;
            fill_rounded(&target, &brush, layout.filter_box, 5.0, th.bg_input);
            stroke_rounded(
                &target,
                &brush,
                layout.filter_box,
                5.0,
                if filter_focused { th.border_active } else { th.border },
                if filter_focused { 1.5 } else { 1.0 },
            );
            let cur_filter = &state.active_pane_ref().active().live_filter;
            let (filter_display, filter_color) = if state.focus == InputFocus::SearchBox {
                (format!("Find: {}|", state.input_buffer), th.accent)
            } else if state.focus == InputFocus::FilterBox {
                (format!("Filter: {}|", state.input_buffer), th.text_primary)
            } else if !cur_filter.is_empty() {
                (format!("Filter: {}", cur_filter), th.accent)
            } else {
                ("Filter (Ctrl+F) / Find (Ctrl+Shift+F)".to_string(), th.text_muted)
            };
            draw_text(&target, &brush, &self.font_ui, &filter_display, inset(layout.filter_box, 8.0, 0.0), filter_color);

            // 3. Left Panel (Tree / Mini Tree / Catalog / Paper) with TACTILE hover, press, & active selection pill!
            if let Some(tr) = layout.tree_panel {
                fill_rect(&target, &brush, tr, th.bg_window);
                let tree_split_active = state.hover_target == Some(UiTarget::TreeSplitter)
                    || matches!(state.resizing_panel, Some((crate::app::PanelResizeKind::Tree, _, _)));
                if tree_split_active {
                    fill_rect(&target, &brush, RectF::new(tr.x + tr.w - 2.0, tr.y, 2.0, tr.h), th.accent);
                } else {
                    draw_vline(&target, &brush, tr.x + tr.w - 1.0, tr.y, tr.y + tr.h, th.border);
                }

                // Sleek Segmented Control Track for Left Panel Modes (Tree | Mini | Cat | Paper)
                let seg_track = RectF::new(tr.x + 5.0, tr.y + 4.0, tr.w - 11.0, 30.0);
                let seg_track_bg = if is_dark {
                    ColorRgba::from_hex(0x121216, 1.0)
                } else {
                    ColorRgba::from_hex(0xE5E7EB, 1.0)
                };
                fill_rounded(&target, &brush, seg_track, 7.0, seg_track_bg);

                for &(mr, mode, lbl) in &layout.left_mode_tabs {
                    let tgt = UiTarget::LeftModeTab(mode);
                    let is_active = state.left_mode == mode;
                    let is_pressed = state.pressed_target.as_ref() == Some(&tgt);
                    let is_hover = state.hover_target.as_ref() == Some(&tgt);
                    let r = if is_pressed { mr.offset(0.0, 0.5) } else { mr };
                    if is_active {
                        fill_rounded(&target, &brush, r, 5.0, active_pill_bg);
                        let ind_w = (r.w * 0.44).max(12.0);
                        fill_rounded(
                            &target,
                            &brush,
                            RectF::new(r.x + (r.w - ind_w) * 0.5, r.y + r.h - 2.0, ind_w, 2.0),
                            1.0,
                            th.accent,
                        );
                    } else if is_hover {
                        fill_rounded(&target, &brush, r, 5.0, th.bg_hover);
                    }
                    draw_text(
                        &target,
                        &brush,
                        &self.font_center,
                        lbl,
                        r,
                        if is_active || is_hover { th.text_primary } else { th.text_muted },
                    );
                }

                // Section headers + Quick Access "+" Pin button
                for (hr, title) in &layout.left_headers {
                    draw_text(&target, &brush, &self.font_bold, title, *hr, th.text_muted);
                }
                if let Some(add_r) = layout.quick_access_add_btn {
                    let is_h = state.hover_target == Some(UiTarget::QuickAccessAdd);
                    let is_p = state.pressed_target == Some(UiTarget::QuickAccessAdd);
                    let r = if is_p { add_r.offset(0.0, 0.5) } else { add_r };
                    if is_p {
                        fill_rounded(&target, &brush, r, 4.0, pressed_pill_bg);
                    } else if is_h {
                        fill_rounded(&target, &brush, r, 4.0, th.bg_hover);
                    }
                    draw_text(&target, &brush, &self.font_center, "+", r, if is_h || is_p { th.text_primary } else { th.text_muted });
                }
                if let Some(net_r) = layout.network_add_btn {
                    let is_h = state.hover_target == Some(UiTarget::NetworkAdd);
                    let is_p = state.pressed_target == Some(UiTarget::NetworkAdd);
                    let r = if is_p { net_r.offset(0.0, 0.5) } else { net_r };
                    if is_p {
                        fill_rounded(&target, &brush, r, 4.0, pressed_pill_bg);
                    } else if is_h {
                        fill_rounded(&target, &brush, r, 4.0, th.bg_hover);
                    }
                    draw_text(&target, &brush, &self.font_center, "+", r, if is_h || is_p { th.text_primary } else { th.text_muted });
                }
                if let Some(cat_r) = layout.catalog_add_tool_btn {
                    let is_h = state.hover_target == Some(UiTarget::CatalogAddTool);
                    let is_p = state.pressed_target == Some(UiTarget::CatalogAddTool);
                    let r = if is_p { cat_r.offset(0.0, 0.5) } else { cat_r };
                    if is_p {
                        fill_rounded(&target, &brush, r, 4.0, pressed_pill_bg);
                    } else if is_h {
                        fill_rounded(&target, &brush, r, 4.0, th.bg_hover);
                    }
                    draw_text(&target, &brush, &self.font_center, "+", r, if is_h || is_p { th.text_primary } else { th.text_muted });
                }

                // Interactive items — EXACT SAME clean borderless Fluent style as File List rows!
                for (idx, item) in layout.left_items.iter().enumerate() {
                    let tgt = UiTarget::LeftItem(idx);
                    let is_pressed = state.pressed_target.as_ref() == Some(&tgt);
                    let is_hover = state.hover_target.as_ref() == Some(&tgt);
                    let is_selected = item.match_path.as_deref() == Some(active_path_lower.as_str());

                    let draw_r = if is_pressed {
                        item.rect.offset(1.0, 0.5)
                    } else {
                        item.rect
                    };

                    if is_pressed || is_selected {
                        fill_rounded(&target, &brush, draw_r, 4.0, th.bg_selected);
                        fill_rounded(
                            &target,
                            &brush,
                            RectF::new(draw_r.x + 1.0, draw_r.y + 3.0, 3.0, draw_r.h - 6.0),
                            1.5,
                            th.accent,
                        );
                    } else if is_hover {
                        fill_rounded(&target, &brush, draw_r, 4.0, th.bg_hover);
                    }

                    let txt_color = if is_pressed || is_selected || is_hover {
                        th.text_primary
                    } else {
                        th.text_secondary
                    };
                    let fmt = if is_selected { &self.font_bold } else { &self.font_ui };
                    let ind_px = item.indent as f32 * 14.0;
                    let text_left = if let Some(tog_r) = item.toggle_rect {
                        let chev = if item.is_expanded { "▾" } else { "▸" };
                        let chev_h = item
                            .expand_path
                            .as_ref()
                            .is_some_and(|ep| state.hover_target.as_ref() == Some(&UiTarget::LeftTreeToggle(ep.clone())));
                        draw_text(
                            &target,
                            &brush,
                            &self.font_center,
                            chev,
                            tog_r,
                            if chev_h { th.accent } else { th.text_muted },
                        );
                        ind_px + 22.0
                    } else {
                        ind_px + 11.0
                    };
                    draw_text(
                        &target,
                        &brush,
                        fmt,
                        &format!("{}  {}", item.icon, item.label),
                        RectF::new(draw_r.x + text_left, draw_r.y, (draw_r.w - text_left - 6.0).max(20.0), draw_r.h),
                        txt_color,
                    );
                }
            }

            // 4. File Panes (Single or Dual) with UNMISTAKABLE Active vs Inactive visual distinction!
            let is_dual = layout.panes.len() > 1;
            for (p_idx, pl) in layout.panes.iter().enumerate() {
                let is_active_pane = p_idx == state.active_pane;
                let pane = &state.panes[p_idx];
                let tab = pane.active();

                // Refined Fluent Dual-Pane Elevation (NO harsh blue outer border!)
                // Active pane = bright elevated surface; Inactive pane = subtly dimmed/recessed surface
                let inactive_bg = if is_dark {
                    ColorRgba::from_hex(0x131316, 1.0)
                } else {
                    ColorRgba::from_hex(0xEBEEF3, 1.0)
                };
                let pane_bg = if is_active_pane || !is_dual {
                    th.bg_surface
                } else {
                    inactive_bg
                };
                fill_rect(&target, &brush, pl.bounds, pane_bg);

                // Tab bar
                let tabbar_bg = if is_active_pane || !is_dual {
                    th.bg_tab_inactive
                } else {
                    inactive_bg
                };
                fill_rect(&target, &brush, pl.tab_bar, tabbar_bg);

                let mut tx = pl.tab_bar.x + 6.0;
                for (ti, t) in pane.tabs.iter().enumerate() {
                    let is_cur = ti == pane.active_tab;
                    let tgt = UiTarget::PaneTab(p_idx, ti);
                    let is_hover = state.hover_target.as_ref() == Some(&tgt);
                    let tw = 156.0f32
                        .min((pl.tab_bar.w - 44.0) / pane.tabs.len().max(1) as f32)
                        .max(68.0);
                    let tr = RectF::new(tx, pl.tab_bar.y + 4.0, tw, TABBAR_H - 4.0);
                    let tab_bg = if is_cur {
                        if is_active_pane { th.bg_tab_active } else { th.bg_surface }
                    } else if is_hover {
                        th.bg_hover
                    } else {
                        tabbar_bg
                    };
                    fill_rounded(&target, &brush, tr, 5.0, tab_bg);
                    if is_cur && is_active_pane {
                        fill_rect(
                            &target,
                            &brush,
                            RectF::new(tr.x + 6.0, tr.y + tr.h - 2.5, tr.w - 12.0, 2.5),
                            th.accent,
                        );
                    }
                    let prefix = if is_dual && is_cur && is_active_pane {
                        "● "
                    } else if t.locked {
                        "🔒 "
                    } else {
                        ""
                    };
                    let title = format!("{}{}", prefix, t.title());
                    draw_text(
                        &target,
                        &brush,
                        if is_cur { &self.font_bold } else { &self.font_ui },
                        &title,
                        inset(tr, 8.0, 0.0),
                        if is_cur && is_active_pane {
                            th.text_primary
                        } else if is_cur {
                            th.text_secondary
                        } else {
                            th.text_muted
                        },
                    );
                    tx += tw + 3.0;
                }
                // "+" New Tab button
                let plus_r = RectF::new(tx + 2.0, pl.tab_bar.y + 5.0, 24.0, TABBAR_H - 9.0);
                let plus_hover = state.hover_target.as_ref() == Some(&UiTarget::PaneNewTab(p_idx));
                fill_rounded(&target, &brush, plus_r, 4.0, if plus_hover { th.bg_hover } else { th.bg_surface });
                draw_text(&target, &brush, &self.font_center, "+", plus_r, th.text_secondary);

                // Column Headers
                fill_rect(
                    &target,
                    &brush,
                    pl.col_header,
                    if is_active_pane || !is_dual { th.bg_toolbar } else { th.bg_window },
                );
                draw_hline(&target, &brush, pl.bounds.x, pl.bounds.x + pl.bounds.w, pl.col_header.y + HEADER_H, th.border);
                let cols: [(&str, SortColumn, usize, f32, bool); 6] = [
                    ("Name", SortColumn::Name, 0, state.config.col_widths[0], state.config.visible_cols[0]),
                    ("Size", SortColumn::Size, 1, state.config.col_widths[1], state.config.visible_cols[1]),
                    ("Ext", SortColumn::Extension, 2, state.config.col_widths[2], state.config.visible_cols[2]),
                    ("Age", SortColumn::Age, 5, state.config.col_age_width, state.config.col_age_visible),
                    ("Modified", SortColumn::Modified, 3, state.config.col_widths[3], state.config.visible_cols[3]),
                    ("Created", SortColumn::Created, 4, state.config.col_widths[4], state.config.visible_cols[4]),
                ];
                let mut cx = pl.col_header.x;
                for (cname, scol, ci, cw, vis) in cols {
                    if !vis {
                        continue;
                    }
                    if cx >= pl.bounds.x + pl.bounds.w {
                        break;
                    }
                    let hr = RectF::new(cx, pl.col_header.y, cw.min(pl.bounds.x + pl.bounds.w - cx), HEADER_H);
                    let col_hover = state.hover_target.as_ref() == Some(&UiTarget::ColHeader(p_idx, ci));
                    let resize_hover = state.hover_target.as_ref() == Some(&UiTarget::ColResize(p_idx, ci))
                        || state.resizing_col.is_some_and(|(rc, _, _)| rc == ci);
                    if col_hover {
                        fill_rect(&target, &brush, hr, th.bg_hover);
                    }
                    let arrow = if tab.sort_col == scol {
                        match tab.sort_dir {
                            SortDirection::Asc => " ▲",
                            SortDirection::Desc => " ▼",
                        }
                    } else {
                        ""
                    };
                    draw_text(
                        &target,
                        &brush,
                        &self.font_bold,
                        &format!("{}{}", cname, arrow),
                        inset(hr, 8.0, 0.0),
                        if tab.sort_col == scol && is_active_pane {
                            th.accent
                        } else {
                            th.text_secondary
                        },
                    );
                    draw_vline(
                        &target,
                        &brush,
                        cx + cw - 1.0,
                        pl.col_header.y + 4.0,
                        pl.col_header.y + HEADER_H - 4.0,
                        if resize_hover { th.accent } else { th.border },
                    );
                    cx += cw;
                }

                // Virtualized File List Body
                let total_rows = tab.visible_indices.len();
                let first_row = (tab.scroll_y / ROW_H).floor().max(0.0) as usize;
                let visible_count = (pl.list_body.h / ROW_H).ceil() as usize + 1;
                let last_row = (first_row + visible_count).min(total_rows);

                target.PushAxisAlignedClip(&pl.list_body.to_d2d(), D2D1_ANTIALIAS_MODE_ALIASED);

                if let Some(ref err) = tab.error {
                    draw_text(&target, &brush, &self.font_ui, err, inset(pl.list_body, 16.0, 16.0), th.danger);
                } else if tab.view_mode == ViewMode::Tiles || tab.view_mode == ViewMode::Thumbnails {
                    // Grid rendering for Tiles (220x52) and Thumbnails (116x96) view modes (1.14)
                    let (cell_w, cell_h) = if tab.view_mode == ViewMode::Tiles {
                        (220.0f32, 52.0f32)
                    } else {
                        (116.0f32, 96.0f32)
                    };
                    let cols = ((pl.list_body.w - 16.0) / cell_w).floor().max(1.0) as usize;
                    let first_grid_row = (tab.scroll_y / cell_h).floor().max(0.0) as usize;
                    let vis_grid_rows = (pl.list_body.h / cell_h).ceil() as usize + 1;
                    let start_idx = first_grid_row * cols;
                    let end_idx = ((first_grid_row + vis_grid_rows) * cols).min(total_rows);

                    for vis_idx in start_idx..end_idx {
                        let Some(entry) = tab.entry_at_visible(vis_idx) else {
                            continue;
                        };
                        let gr = vis_idx / cols;
                        let gc = vis_idx % cols;
                        let cx = pl.list_body.x + 6.0 + gc as f32 * cell_w;
                        let cy = pl.list_body.y + 4.0 + gr as f32 * cell_h - tab.scroll_y;
                        let card = RectF::new(cx, cy, cell_w - 8.0, cell_h - 6.0);

                        let is_selected = tab.selected.contains(&vis_idx);
                        let is_focus_only = is_active_pane && tab.selected.is_empty() && tab.cursor == vis_idx;
                        let is_hover = state.hover_row == Some((p_idx, vis_idx));

                        let card_bg = if is_selected {
                            if is_active_pane { th.bg_selected } else { th.bg_selected_inactive }
                        } else if is_hover {
                            th.bg_hover
                        } else {
                            th.bg_row_alt
                        };
                        fill_rounded(&target, &brush, card, 6.0, card_bg);
                        if is_selected && is_active_pane {
                            stroke_rounded(&target, &brush, card, 6.0, th.accent, 1.5);
                        } else if is_focus_only {
                            stroke_rounded(&target, &brush, card, 6.0, th.text_muted, 1.0);
                        }

                        let name_color = if entry.is_hidden() {
                            th.text_hidden
                        } else if entry.is_dir() {
                            th.text_folder
                        } else if let Some(cf) = state.color_filter.color_for(entry, is_dark) {
                            cf
                        } else {
                            th.text_primary
                        };

                        let icon_path = entry.full_path(&tab.path);
                        if tab.view_mode == ViewMode::Tiles {
                            if let Some(bmp) = self.icon_cache.get_icon(&target, entry.is_dir(), entry.extension_lower(), Some(&icon_path)) {
                                let ir = RectF::new(card.x + 10.0, card.y + 11.0, 24.0, 24.0).to_d2d();
                                target.DrawBitmap(bmp, Some(&ir), 1.0, windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                            }
                            draw_text(&target, &brush, &self.font_bold, &entry.name, RectF::new(card.x + 42.0, card.y + 5.0, card.w - 48.0, 18.0), name_color);
                            let sub = if entry.is_dir() { "Folder".into() } else { format!("{}  •  .{}", format_size(entry.size), entry.extension()) };
                            draw_text(&target, &brush, &self.font_ui, &sub, RectF::new(card.x + 42.0, card.y + 24.0, card.w - 48.0, 16.0), th.text_muted);
                        } else {
                            if let Some(bmp) = self.icon_cache.get_icon(&target, entry.is_dir(), entry.extension_lower(), Some(&icon_path)) {
                                let ir = RectF::new(card.x + (card.w - 36.0) * 0.5, card.y + 12.0, 36.0, 36.0).to_d2d();
                                target.DrawBitmap(bmp, Some(&ir), 1.0, windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                            }
                            draw_text(&target, &brush, &self.font_center, &entry.name, RectF::new(card.x + 4.0, card.y + 54.0, card.w - 8.0, 30.0), name_color);
                        }
                    }
                } else {
                    for vis_row in first_row..last_row {
                        let Some(entry) = tab.entry_at_visible(vis_row) else {
                            continue;
                        };
                        let ry = pl.list_body.y + (vis_row as f32 * ROW_H) - tab.scroll_y;
                        let row_r = RectF::new(pl.list_body.x + 2.0, ry, pl.list_body.w - 12.0, ROW_H);

                        let is_selected = tab.selected.contains(&vis_row);
                        let is_focus_only = is_active_pane && tab.selected.is_empty() && tab.cursor == vis_row;
                        let is_hover = state.hover_row == Some((p_idx, vis_row));

                        if is_selected {
                            fill_rounded(
                                &target,
                                &brush,
                                row_r,
                                4.0,
                                if is_active_pane { th.bg_selected } else { th.bg_selected_inactive },
                            );
                            if is_active_pane {
                                fill_rounded(
                                    &target,
                                    &brush,
                                    RectF::new(row_r.x + 1.0, row_r.y + 3.0, 3.0, row_r.h - 6.0),
                                    1.5,
                                    th.accent,
                                );
                            }
                        } else if is_hover {
                            fill_rounded(&target, &brush, row_r, 4.0, th.bg_hover);
                        } else if vis_row % 2 == 1 && (is_active_pane || !is_dual) {
                            fill_rect(&target, &brush, row_r, th.bg_row_alt);
                        }
                        if is_focus_only {
                            stroke_rounded(&target, &brush, inset(row_r, 0.5, 0.5), 4.0, th.text_muted, 1.0);
                        }

                        // Name cell + Tag Label dot + Color Filter
                        let mut x = pl.list_body.x;
                        let w0 = state.config.col_widths[0];
                        let full_p = entry.full_path(&tab.path);
                        let tag_label_color = state
                            .tags
                            .get(&full_p)
                            .and_then(|te| te.label)
                            .and_then(|l| l.to_rgba());

                        let mut text_x = x + 10.0;
                        if let Some(lc) = tag_label_color {
                            fill_rounded(&target, &brush, RectF::new(text_x, ry + 8.0, 9.0, 9.0), 4.5, lc);
                            text_x += 14.0;
                        }

                        let name_color = if entry.is_hidden() {
                            th.text_hidden
                        } else if entry.is_dir() {
                            th.text_folder
                        } else if let Some(cf) = state.color_filter.color_for(entry, is_dark) {
                            cf
                        } else {
                            th.text_primary
                        };
                        // Real Native Windows Shell Icon (16x16 GPU bitmap — per-file icon for .exe/.lnk/.ico!)
                        let icon_path = entry.full_path(&tab.path);
                        if let Some(bmp) = self.icon_cache.get_icon(&target, entry.is_dir(), entry.extension_lower(), Some(&icon_path)) {
                            let icon_r = RectF::new(text_x, ry + 5.0, 16.0, 16.0).to_d2d();
                            target.DrawBitmap(
                                bmp,
                                Some(&icon_r),
                                1.0,
                                windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                            text_x += 22.0;
                        }

                        let is_renaming_this = is_active_pane
                            && state.focus == InputFocus::RenameInline
                            && tab.cursor == vis_row;
                        let display_name = if is_renaming_this {
                            String::new()
                        } else {
                            entry.name.clone()
                        };
                        draw_text(
                            &target,
                            &brush,
                            &self.font_ui,
                            &display_name,
                            RectF::new(text_x, ry, (w0 - (text_x - x) - 6.0).max(20.0), ROW_H),
                            name_color,
                        );
                        x += w0;

                        if state.config.visible_cols[1] {
                            let w1 = state.config.col_widths[1];
                            if x < pl.bounds.x + pl.bounds.w {
                                let sz = if entry.is_dir() {
                                    if let Some(&fsz) = tab.folder_sizes.get(&entry.name) {
                                        if tab.max_folder_size > 0 {
                                            let ratio = (fsz as f32 / tab.max_folder_size as f32).clamp(0.03, 1.0);
                                            let bar_w = (w1 - 12.0) * ratio;
                                            fill_rounded(
                                                &target,
                                                &brush,
                                                RectF::new(x + 4.0, ry + 4.0, bar_w, ROW_H - 8.0),
                                                3.0,
                                                ColorRgba::from_hex(0x3B82F6, 0.25),
                                            );
                                        }
                                        format_size(fsz)
                                    } else {
                                        String::from("<DIR>")
                                    }
                                } else {
                                    format_size(entry.size)
                                };
                                draw_text(&target, &brush, &self.font_right, &sz, RectF::new(x + 4.0, ry, w1 - 12.0, ROW_H), th.text_secondary);
                            }
                            x += w1;
                        }

                        if state.config.visible_cols[2] {
                            let w2 = state.config.col_widths[2];
                            if x < pl.bounds.x + pl.bounds.w {
                                draw_text(&target, &brush, &self.font_ui, entry.extension(), RectF::new(x + 8.0, ry, w2 - 12.0, ROW_H), th.text_secondary);
                            }
                            x += w2;
                        }

                        // OneCommander-style Color-Coded Age Badge Column (y / m / d / h / ')
                        if state.config.col_age_visible {
                            let wa = state.config.col_age_width;
                            if x < pl.bounds.x + pl.bounds.w {
                                if let Some((age_txt, badge_bg)) = format_age_badge(entry.created, entry.modified, now_ft) {
                                    let pill = RectF::new(x + 4.0, ry + 3.0, (wa - 8.0).max(24.0), ROW_H - 6.0);
                                    fill_rounded(&target, &brush, pill, 3.0, badge_bg);
                                    draw_text(
                                        &target,
                                        &brush,
                                        &self.font_right,
                                        &age_txt,
                                        RectF::new(pill.x + 2.0, pill.y, (pill.w - 8.0).max(12.0), pill.h),
                                        ColorRgba::from_hex(0x18181B, 1.0),
                                    );
                                }
                            }
                            x += wa;
                        }

                        if state.config.visible_cols[3] {
                            let w3 = state.config.col_widths[3];
                            if x < pl.bounds.x + pl.bounds.w {
                                draw_text(&target, &brush, &self.font_ui, &format_filetime(entry.modified), RectF::new(x + 8.0, ry, w3 - 12.0, ROW_H), th.text_secondary);
                            }
                            x += w3;
                        }

                        if state.config.visible_cols[4] {
                            let w4 = state.config.col_widths[4];
                            if x < pl.bounds.x + pl.bounds.w {
                                draw_text(&target, &brush, &self.font_ui, &format_filetime(entry.created), RectF::new(x + 8.0, ry, w4 - 12.0, ROW_H), th.text_muted);
                            }
                        }
                    }
                }

                // Scrollbar (includes +1 empty row at bottom so empty-space right-click is always reachable!)
                let content_h = ((total_rows as f32 + 1.0) * ROW_H).max(1.0);
                if content_h > pl.list_body.h {
                    let sb_x = pl.list_body.x + pl.list_body.w - 8.0;
                    fill_rect(&target, &brush, RectF::new(sb_x, pl.list_body.y, 8.0, pl.list_body.h), th.scrollbar_track);
                    let thumb_h = (pl.list_body.h / content_h * pl.list_body.h).clamp(24.0, pl.list_body.h);
                    let max_scroll = (content_h - pl.list_body.h).max(1.0);
                    let thumb_y = pl.list_body.y + (tab.scroll_y / max_scroll) * (pl.list_body.h - thumb_h);
                    fill_rounded(&target, &brush, RectF::new(sb_x + 1.0, thumb_y, 6.0, thumb_h), 3.0, th.scrollbar_thumb);
                }

                // Marquee Box Multi-Selection overlay (1.19)
                if let Some((mp, x1, y1, x2, y2)) = state.marquee {
                    if mp == p_idx {
                        let rx = x1.min(x2);
                        let ry = y1.min(y2);
                        let rw = (x2 - x1).abs();
                        let rh = (y2 - y1).abs();
                        if rw > 4.0 || rh > 4.0 {
                            let mr = RectF::new(rx, ry, rw, rh);
                            fill_rounded(&target, &brush, mr, 3.0, ColorRgba::from_hex(0x3B82F6, 0.22));
                            stroke_rounded(&target, &brush, mr, 3.0, th.accent, 1.5);
                        }
                    }
                }

                // Drag & Drop target highlight (folder row or pane body)
                if let Some(ref drag) = state.drag {
                    if drag.active {
                        if let Some((hp, hrow)) = drag.drop_highlight_row {
                            if hp == p_idx {
                                let ry = pl.list_body.y + hrow as f32 * ROW_H - tab.scroll_y;
                                if ry + ROW_H >= pl.list_body.y && ry <= pl.list_body.y + pl.list_body.h {
                                    let rr = RectF::new(pl.list_body.x + 3.0, ry + 1.0, pl.list_body.w - 14.0, ROW_H - 2.0);
                                    fill_rounded(&target, &brush, rr, 4.0, ColorRgba::from_hex(0x3B82F6, 0.22));
                                    stroke_rounded(&target, &brush, rr, 4.0, th.accent, 1.5);
                                }
                            }
                        } else if drag.drop_highlight_pane == Some(p_idx) {
                            let pr_in = inset(pl.list_body, 2.0, 2.0);
                            stroke_rounded(&target, &brush, pr_in, 6.0, th.accent, 2.0);
                        }
                    }
                }

                target.PopAxisAlignedClip();

                // Clean 1px neutral divider between panes in Dual Mode (no garish blue frame!)
                if is_dual && p_idx > 0 {
                    if state.config.pane_layout == PaneLayoutMode::DualVertical {
                        draw_vline(&target, &brush, pl.bounds.x - 1.0, pl.bounds.y, pl.bounds.y + pl.bounds.h, th.border);
                    } else {
                        draw_hline(&target, &brush, pl.bounds.x, pl.bounds.x + pl.bounds.w, pl.bounds.y - 1.0, th.border);
                    }
                }
            }

            // 5. Right Preview / Info Panel (includes Real WIC GPU Image Preview, Tag Info & SHA-256!)
            if let Some(pr) = layout.preview_panel {
                fill_rect(&target, &brush, pr, th.bg_window);
                let prev_split_active = state.hover_target == Some(UiTarget::PreviewSplitter)
                    || matches!(state.resizing_panel, Some((crate::app::PanelResizeKind::Preview, _, _)));
                if prev_split_active {
                    fill_rect(&target, &brush, RectF::new(pr.x, pr.y, 2.0, pr.h), th.accent);
                } else {
                    draw_vline(&target, &brush, pr.x, pr.y, pr.y + pr.h, th.border);
                }
                let mut py = pr.y + 10.0;
                draw_text(&target, &brush, &self.font_bold, &state.preview.title, RectF::new(pr.x + 12.0, py, pr.w - 24.0, 22.0), th.text_primary);
                py += 26.0;

                // WIC GPU Image / PDF / Video Thumbnail Preview if enabled in Settings
                let mut rendered_image = false;
                if state.config.preview_images || state.config.preview_pdf || state.config.preview_media {
                    if let Some(ref img_path) = state.preview.path {
                        if let Some((bmp, iw, ih)) = self.icon_cache.get_preview_image(
                            &target,
                            img_path,
                            state.config.preview_images,
                            state.config.preview_pdf,
                            state.config.preview_media,
                        ) {
                        let max_w = (pr.w - 24.0).max(40.0);
                        let max_h = (pr.h * 0.45).clamp(120.0, 320.0);
                        let scale = (max_w / iw.max(1) as f32).min(max_h / ih.max(1) as f32).min(1.0);
                        let dw = (iw as f32 * scale).max(16.0);
                        let dh = (ih as f32 * scale).max(16.0);
                        let dx = pr.x + (pr.w - dw) * 0.5;
                        let img_r = RectF::new(dx, py, dw, dh);
                        fill_rounded(&target, &brush, img_r, 4.0, th.bg_surface);
                        target.DrawBitmap(
                            bmp,
                            Some(&img_r.to_d2d()),
                            1.0,
                            windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                        stroke_rounded(&target, &brush, img_r, 4.0, th.border, 1.0);
                        py += dh + 6.0;
                        draw_text(
                            &target,
                            &brush,
                            &self.font_center,
                            &format!("{} × {} px", iw, ih),
                            RectF::new(pr.x + 12.0, py, pr.w - 24.0, 18.0),
                            th.accent,
                        );
                        py += 22.0;
                        rendered_image = true;
                        }
                    }
                }

                overlay_rects.preview_has_image = rendered_image;
                let text_area = RectF::new(
                    pr.x + 10.0,
                    py,
                    (pr.w - 16.0).max(20.0),
                    (pr.y + pr.h - py - 8.0).max(20.0),
                );
                if !modal_covering && text_area.h > 24.0 && text_area.w > 40.0 {
                    // Native read-only multiline EDIT overlays `text_area` for full drag-select & copy
                    overlay_rects.preview_rect = Some(text_area);
                } else {
                    for line in &state.preview.meta_lines {
                        draw_text(&target, &brush, &self.font_ui, line, RectF::new(pr.x + 12.0, py, pr.w - 24.0, 19.0), th.text_secondary);
                        py += 19.0;
                    }
                    if let Some(ref sha) = state.preview.sha256 {
                        py += 4.0;
                        draw_text(
                            &target,
                            &brush,
                            &self.font_mono,
                            &format!("SHA-256:\n{}", sha),
                            RectF::new(pr.x + 12.0, py, pr.w - 24.0, 38.0),
                            th.success,
                        );
                        py += 40.0;
                    }
                    if let Some(ref md5) = state.preview.md5 {
                        draw_text(
                            &target,
                            &brush,
                            &self.font_mono,
                            &format!("MD5:\n{}", md5),
                            RectF::new(pr.x + 12.0, py, pr.w - 24.0, 30.0),
                            th.accent,
                        );
                        py += 34.0;
                    }
                    if !rendered_image {
                        py += 8.0;
                        draw_hline(&target, &brush, pr.x + 10.0, pr.x + pr.w - 10.0, py, th.border);
                        py += 8.0;
                        let preview_box = RectF::new(pr.x + 12.0, py, pr.w - 24.0, (pr.y + pr.h - py - 10.0).max(20.0));
                        if !state.preview.rich_blocks.is_empty() {
                            draw_rich_blocks(
                                &target,
                                &brush,
                                &self.font_h1,
                                &self.font_h2,
                                &self.font_bold,
                                &self.font_ui,
                                &self.font_mono,
                                &state.preview.rich_blocks,
                                preview_box,
                                0.0,
                                th,
                            );
                        } else {
                            draw_text(
                                &target,
                                &brush,
                                &self.font_mono,
                                &state.preview.text_preview,
                                preview_box,
                                if state.preview.is_hex { th.accent } else { th.text_primary },
                            );
                        }
                    }
                }
            }

            // 6. Stage 2 (2.12) Hover Box Floating Preview Card
            if state.hover_box_enabled {
                if let Some((hp, hrow)) = state.hover_row {
                    if let Some(entry) = state.panes[hp].active().entry_at_visible(hrow) {
                        let (mx, my) = state.mouse_pos;
                        let bw = 280.0f32;
                        let bh = 86.0f32;
                        let bx = (mx + 18.0).min(w as f32 - bw - 12.0).max(8.0);
                        let by = (my + 18.0).min(h as f32 - bh - STATUS_H - 8.0).max(TOOLBAR_H + 8.0);
                        let card = RectF::new(bx, by, bw, bh);
                        fill_rounded(&target, &brush, card, 8.0, th.bg_toolbar);
                        stroke_rounded(&target, &brush, card, 8.0, th.accent, 1.5);
                        draw_text(&target, &brush, &self.font_bold, &entry.name, RectF::new(bx + 10.0, by + 8.0, bw - 20.0, 20.0), th.text_primary);
                        let info = format!(
                            "Size: {}  |  Ext: .{}\nModified: {}",
                            if entry.is_dir() { "<DIR>".into() } else { format_size(entry.size) },
                            entry.extension(),
                            format_filetime(entry.modified)
                        );
                        draw_text(&target, &brush, &self.font_mono, &info, RectF::new(bx + 10.0, by + 32.0, bw - 20.0, 44.0), th.text_secondary);
                    }
                }
            }

            // 7. Stage 2 Command Palette & Scripting Overlay (Ctrl+K)
            if let Some(modal) = layout.palette_modal {
                // Dimmed backdrop behind modal
                fill_rect(
                    &target,
                    &brush,
                    RectF::new(0.0, 0.0, w as f32, h as f32),
                    ColorRgba::from_hex(0x000000, 0.35),
                );
                fill_rounded(&target, &brush, modal, 10.0, th.bg_toolbar);
                stroke_rounded(&target, &brush, modal, 10.0, th.accent, 2.0);

                let input_r = RectF::new(modal.x + 12.0, modal.y + 12.0, modal.w - 24.0, 32.0);
                fill_rounded(&target, &brush, input_r, 6.0, th.bg_input);
                stroke_rounded(&target, &brush, input_r, 6.0, th.border_active, 1.5);
                let prompt = if state.input_buffer.is_empty() {
                    "Type command or click / ↑↓ + Enter (e.g. sizes, dup, sync, grep TODO)...".to_string()
                } else {
                    format!("> {}|", state.input_buffer)
                };
                draw_text(
                    &target,
                    &brush,
                    &self.font_ui,
                    &prompt,
                    inset(input_r, 10.0, 0.0),
                    if state.input_buffer.is_empty() { th.text_muted } else { th.text_primary },
                );

                for (idx, &(row_r, cmd_txt, desc)) in layout.palette_rows.iter().enumerate() {
                    let is_cur = idx == state.palette_cursor;
                    let is_hover = state.hover_target.as_ref() == Some(&UiTarget::PaletteRow(idx));
                    if is_cur {
                        fill_rounded(&target, &brush, row_r, 5.0, th.bg_selected);
                        fill_rounded(
                            &target,
                            &brush,
                            RectF::new(row_r.x + 2.0, row_r.y + 4.0, 3.0, row_r.h - 8.0),
                            1.5,
                            th.accent,
                        );
                    } else if is_hover {
                        fill_rounded(&target, &brush, row_r, 5.0, th.bg_hover);
                    }
                    draw_text(
                        &target,
                        &brush,
                        &self.font_mono,
                        cmd_txt,
                        RectF::new(row_r.x + 12.0, row_r.y, 185.0, row_r.h),
                        if is_cur { th.text_primary } else { th.accent },
                    );
                    draw_text(
                        &target,
                        &brush,
                        &self.font_ui,
                        desc,
                        RectF::new(row_r.x + 202.0, row_r.y, (row_r.w - 210.0).max(40.0), row_r.h),
                        if is_cur { th.text_primary } else { th.text_secondary },
                    );
                }
            }

            // 7.5 Settings Modal Overlay (F9 / Cfg button)
            if let Some(modal) = layout.settings_modal {
                fill_rect(
                    &target,
                    &brush,
                    RectF::new(0.0, 0.0, w as f32, h as f32),
                    ColorRgba::from_hex(0x000000, 0.42),
                );
                fill_rounded(&target, &brush, modal, 10.0, th.bg_toolbar);
                stroke_rounded(&target, &brush, modal, 10.0, th.accent, 2.0);

                draw_text(
                    &target,
                    &brush,
                    &self.font_bold,
                    &format!("Settings (F9)  —  v{} ({})", env!("CARGO_PKG_VERSION"), env!("TPLORER_GIT_HASH")),
                    RectF::new(modal.x + 16.0, modal.y + 10.0, 290.0, 28.0),
                    th.text_primary,
                );
                draw_text(
                    &target,
                    &brush,
                    &self.font_right,
                    "Click any row to toggle  |  Esc to close",
                    RectF::new(modal.x + 306.0, modal.y + 10.0, modal.w - 322.0, 28.0),
                    th.text_muted,
                );
                draw_hline(&target, &brush, modal.x + 12.0, modal.x + modal.w - 12.0, modal.y + 40.0, th.border);

                // Settings Category Tabs (clean borderless segmented style)
                for &(tr, stab, lbl) in &layout.settings_tabs {
                    let is_act = state.settings_tab == stab;
                    let is_h = state.hover_target == Some(UiTarget::SettingsTab(stab));
                    if is_act {
                        fill_rounded(&target, &brush, tr, 6.0, active_pill_bg);
                        let ind_w = (tr.w * 0.42).max(20.0);
                        fill_rounded(
                            &target,
                            &brush,
                            RectF::new(tr.x + (tr.w - ind_w) * 0.5, tr.y + tr.h - 2.5, ind_w, 2.5),
                            1.25,
                            th.accent,
                        );
                    } else if is_h {
                        fill_rounded(&target, &brush, tr, 6.0, th.bg_hover);
                    }
                    draw_text(
                        &target,
                        &brush,
                        &self.font_center,
                        lbl,
                        tr,
                        if is_act || is_h { th.text_primary } else { th.text_muted },
                    );
                }

                for (row_r, key, lbl, val, is_on) in &layout.settings_rows {
                    let is_hover = state.hover_target.as_ref() == Some(&UiTarget::SettingsRow(key.clone()));
                    if is_hover {
                        fill_rounded(&target, &brush, *row_r, 6.0, th.bg_hover);
                    }
                    draw_text(
                        &target,
                        &brush,
                        &self.font_ui,
                        lbl,
                        RectF::new(row_r.x + 10.0, row_r.y, row_r.w - 100.0, row_r.h),
                        th.text_primary,
                    );
                    let pill = RectF::new(row_r.x + row_r.w - 82.0, row_r.y + 3.0, 74.0, row_r.h - 6.0);
                    fill_rounded(
                        &target,
                        &brush,
                        pill,
                        11.0,
                        if *is_on { th.accent } else { th.bg_surface },
                    );
                    stroke_rounded(&target, &brush, pill, 11.0, if *is_on { th.accent } else { th.border }, 1.0);
                    draw_text(
                        &target,
                        &brush,
                        &self.font_center,
                        val,
                        pill,
                        if *is_on { ColorRgba::from_hex(0xFFFFFF, 1.0) } else { th.text_secondary },
                    );
                }

                // Delete (×) buttons next to each Custom Tool
                for &(dr, ti) in &layout.settings_del_btns {
                    let is_h = state.hover_target == Some(UiTarget::SettingsDeleteTool(ti));
                    fill_rounded(&target, &brush, dr, 4.0, if is_h { th.danger } else { th.bg_surface });
                    stroke_rounded(&target, &brush, dr, 4.0, if is_h { th.danger } else { th.border }, 1.0);
                    draw_text(&target, &brush, &self.font_center, "×", dr, if is_h { ColorRgba::from_hex(0xFFFFFF, 1.0) } else { th.danger });
                }

                // "+ Add Custom Tool (.exe)..." button in Context Menu tab
                if let Some(add_r) = layout.settings_add_tool_btn {
                    let is_h = state.hover_target == Some(UiTarget::SettingsAddTool);
                    fill_rounded(&target, &brush, add_r, 6.0, if is_h { th.accent } else { th.bg_selected });
                    stroke_rounded(&target, &brush, add_r, 6.0, th.accent, 1.2);
                    draw_text(&target, &brush, &self.font_center, "+ Add Custom App (.exe)...", add_r, ColorRgba::from_hex(0xFFFFFF, 1.0));
                }

                let footer_y = modal.y + modal.h - 32.0;
                draw_hline(&target, &brush, modal.x + 12.0, modal.x + modal.w - 12.0, footer_y - 4.0, th.border);
                draw_text(
                    &target,
                    &brush,
                    &self.font_ui,
                    &format!("Config: {}", state.data_dir.display()),
                    RectF::new(modal.x + 16.0, footer_y, modal.w - 170.0, 24.0),
                    th.text_muted,
                );
                if let Some(tb) = layout.settings_open_toml_btn {
                    let is_h = state.hover_target == Some(UiTarget::SettingsOpenToml);
                    fill_rounded(&target, &brush, tb, 4.0, if is_h { th.bg_hover } else { th.bg_surface });
                    stroke_rounded(&target, &brush, tb, 4.0, if is_h { th.accent } else { th.border }, 1.0);
                    draw_text(&target, &brush, &self.font_center, "Edit tplorer.toml", tb, th.text_primary);
                }
            }

            // 7.6 Stage 2 (2.13) Expanded Quick Peek Modal (Spacebar — Images, Rich Markdown/HTML, & Text/Code!)
            if state.quick_peek {
                fill_rect(
                    &target,
                    &brush,
                    RectF::new(0.0, 0.0, w as f32, h as f32),
                    ColorRgba::from_hex(0x000000, 0.65),
                );
                let mut showed_img = false;
                if let Some(ref img_path) = state.preview.path {
                    if let Some((bmp, iw, ih)) = self.icon_cache.get_preview_image(
                        &target,
                        img_path,
                        state.config.preview_images,
                        state.config.preview_pdf,
                        state.config.preview_media,
                    ) {
                        let max_w = (w as f32 * 0.82).max(120.0);
                        let max_h = (h as f32 * 0.78).max(120.0);
                        let scale = (max_w / iw.max(1) as f32).min(max_h / ih.max(1) as f32).min(1.0);
                        let dw = (iw as f32 * scale).max(64.0);
                        let dh = (ih as f32 * scale).max(64.0);
                        let dx = (w as f32 - dw) * 0.5;
                        let dy = (h as f32 - dh) * 0.5;
                        let frame = RectF::new(dx - 8.0, dy - 8.0, dw + 16.0, dh + 36.0);
                        fill_rounded(&target, &brush, frame, 10.0, th.bg_toolbar);
                        stroke_rounded(&target, &brush, frame, 10.0, th.accent, 2.0);
                        target.DrawBitmap(
                            bmp,
                            Some(&RectF::new(dx, dy, dw, dh).to_d2d()),
                            1.0,
                            windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                        draw_text(
                            &target,
                            &brush,
                            &self.font_center,
                            &format!("{}  ({} × {} px)  —  Space / Esc to close", state.preview.title, iw, ih),
                            RectF::new(frame.x + 8.0, dy + dh + 4.0, frame.w - 16.0, 22.0),
                            th.text_primary,
                        );
                        showed_img = true;
                    }
                }
                if !showed_img {
                    let mw = (w as f32 * 0.78).clamp(480.0, 960.0);
                    let mh = (h as f32 * 0.80).clamp(320.0, 760.0);
                    let mx = (w as f32 - mw) * 0.5;
                    let my = (h as f32 - mh) * 0.5;
                    let frame = RectF::new(mx, my, mw, mh);
                    fill_rounded(&target, &brush, frame, 10.0, th.bg_surface);
                    stroke_rounded(&target, &brush, frame, 10.0, th.accent, 2.0);

                    let hdr = RectF::new(mx, my, mw, 38.0);
                    fill_rounded(&target, &brush, hdr, 10.0, th.bg_toolbar);
                    draw_hline(&target, &brush, mx, mx + mw, my + 38.0, th.border);
                    draw_text(&target, &brush, &self.font_bold, &state.preview.title, RectF::new(mx + 16.0, my + 6.0, mw * 0.55, 26.0), th.text_primary);
                    let hint = if !state.preview.rich_blocks.is_empty() {
                        "W: Web View  |  Ctrl+C: Copy  |  Space / Esc: Close"
                    } else {
                        "Drag to Select  |  Ctrl+C: Copy  |  Space / Esc: Close"
                    };
                    draw_text(&target, &brush, &self.font_right, hint, RectF::new(mx + mw * 0.40, my + 6.0, mw * 0.60 - 16.0, 26.0), th.accent);

                    let body = RectF::new(mx + 16.0, my + 46.0, mw - 32.0, mh - 56.0);
                    if state.focus != InputFocus::CommandPalette && state.focus != InputFocus::SettingsModal {
                        // Native read-only multiline EDIT overlays `body` for full text selection & copy!
                        overlay_rects.quick_peek_rect = Some(body);
                    } else if !state.preview.rich_blocks.is_empty() {
                        draw_rich_blocks(
                            &target,
                            &brush,
                            &self.font_h1,
                            &self.font_h2,
                            &self.font_bold,
                            &self.font_ui,
                            &self.font_mono,
                            &state.preview.rich_blocks,
                            body,
                            state.quick_peek_scroll,
                            th,
                        );
                    } else {
                        target.PushAxisAlignedClip(&body.to_d2d(), D2D1_ANTIALIAS_MODE_ALIASED);
                        let shifted = RectF::new(body.x, body.y - state.quick_peek_scroll, body.w, body.h + state.quick_peek_scroll + 2000.0);
                        draw_text(&target, &brush, &self.font_mono, &state.preview.text_preview, shifted, th.text_primary);
                        target.PopAxisAlignedClip();
                    }
                }
            }

            // 7.65 Inline Rename Active Box Frame (native Win32 EDIT sits cleanly inside this accent frame!)
            if state.focus == InputFocus::RenameInline {
                if let Some(rr) = compute_rename_box_rect(&layout, state) {
                    let outer = RectF::new(rr.x - 1.0, rr.y - 1.0, rr.w + 2.0, rr.h + 2.0);
                    fill_rounded(&target, &brush, outer, 5.0, th.bg_input);
                    stroke_rounded(&target, &brush, outer, 5.0, th.accent, 2.0);
                }
            }

            // 7.7 Drag & Drop Floating Ghost Pill
            if let Some(ref drag) = state.drag {
                if drag.active {
                    let (mx, my) = state.mouse_pos;
                    let badge_txt = if drag.drop_label.is_empty() {
                        format!("{} item(s)", drag.paths.len())
                    } else {
                        drag.drop_label.clone()
                    };
                    let bw = (badge_txt.chars().count() as f32 * 7.6 + 26.0).clamp(110.0, 380.0);
                    let bh = 28.0f32;
                    let bx = (mx + 14.0).min(w as f32 - bw - 8.0).max(8.0);
                    let by = (my + 16.0).min(h as f32 - bh - STATUS_H - 6.0).max(TOOLBAR_H + 4.0);
                    let pill = RectF::new(bx, by, bw, bh);
                    let border_col = if drag.drop_target.is_none() {
                        th.border
                    } else if drag.drop_is_copy {
                        th.success
                    } else {
                        th.accent
                    };
                    fill_rounded(&target, &brush, pill, 6.0, th.bg_toolbar);
                    stroke_rounded(&target, &brush, pill, 6.0, border_col, 1.5);
                    draw_text(
                        &target,
                        &brush,
                        &self.font_ui,
                        &badge_txt,
                        inset(pill, 10.0, 0.0),
                        if drag.drop_target.is_none() { th.text_muted } else { th.text_primary },
                    );
                }
            }

            // 7.8 Smart Overwrite Conflict Modal (1.24)
            if let (Some(modal), Some(req)) = (layout.conflict_modal, state.pending_conflict.as_ref()) {
                fill_rect(&target, &brush, RectF::new(0.0, 0.0, w as f32, h as f32), ColorRgba::from_hex(0x000000, 0.48));
                fill_rounded(&target, &brush, modal, 10.0, th.bg_toolbar);
                stroke_rounded(&target, &brush, modal, 10.0, th.accent, 2.0);
                let fname = req.dst_path.file_name().and_then(|s| s.to_str()).unwrap_or("File");
                draw_text(&target, &brush, &self.font_bold, "File Already Exists", RectF::new(modal.x + 16.0, modal.y + 12.0, modal.w - 32.0, 24.0), th.text_primary);
                draw_hline(&target, &brush, modal.x + 12.0, modal.x + modal.w - 12.0, modal.y + 42.0, th.border);
                draw_text(&target, &brush, &self.font_bold, fname, RectF::new(modal.x + 16.0, modal.y + 52.0, modal.w - 32.0, 22.0), th.accent);
                let info = format!(
                    "Source: {}   |   Existing: {}",
                    format_size(req.src_size),
                    format_size(req.dst_size)
                );
                draw_text(&target, &brush, &self.font_ui, &info, RectF::new(modal.x + 16.0, modal.y + 82.0, modal.w - 32.0, 22.0), th.text_secondary);
                draw_text(&target, &brush, &self.font_ui, &req.dst_path.to_string_lossy(), RectF::new(modal.x + 16.0, modal.y + 104.0, modal.w - 32.0, 20.0), th.text_muted);

                for &(br, id, lbl) in &layout.conflict_btns {
                    let is_h = state.hover_target == Some(UiTarget::ConflictBtn(id));
                    if id == "apply_all" {
                        let chk = if state.conflict_apply_all { "☑" } else { "☐" };
                        draw_text(&target, &brush, &self.font_ui, &format!("{}  {}", chk, lbl), br, if is_h { th.text_primary } else { th.text_secondary });
                    } else {
                        let bg = if id == "overwrite" {
                            if is_h { th.accent } else { th.bg_selected }
                        } else if is_h {
                            th.bg_hover
                        } else {
                            th.bg_surface
                        };
                        fill_rounded(&target, &brush, br, 6.0, bg);
                        stroke_rounded(&target, &brush, br, 6.0, if id == "overwrite" || is_h { th.accent } else { th.border }, 1.0);
                        draw_text(&target, &brush, &self.font_center, lbl, br, th.text_primary);
                    }
                }
            }

            // 7.9 Batch Rename Live Preview Modal (2.21)
            if let (Some(modal), Some(bm)) = (layout.batch_rename_modal, state.batch_rename_modal.as_ref()) {
                fill_rect(&target, &brush, RectF::new(0.0, 0.0, w as f32, h as f32), ColorRgba::from_hex(0x000000, 0.48));
                fill_rounded(&target, &brush, modal, 10.0, th.bg_toolbar);
                stroke_rounded(&target, &brush, modal, 10.0, th.accent, 2.0);
                draw_text(
                    &target,
                    &brush,
                    &self.font_bold,
                    &format!("Batch Rename ({} items)  —  Tab: Next Field  |  Enter: Apply  |  Esc: Cancel", bm.paths.len()),
                    RectF::new(modal.x + 16.0, modal.y + 10.0, modal.w - 32.0, 26.0),
                    th.text_primary,
                );
                draw_hline(&target, &brush, modal.x + 12.0, modal.x + modal.w - 12.0, modal.y + 40.0, th.border);

                for &(fr, fi, lbl) in &layout.batch_rename_fields {
                    let is_act = bm.active_field == fi;
                    if fi == 0 || fi == 1 {
                        draw_text(&target, &brush, &self.font_ui, lbl, RectF::new(modal.x + 16.0, fr.y, 98.0, fr.h), th.text_secondary);
                    }
                    fill_rounded(&target, &brush, fr, 5.0, th.bg_input);
                    stroke_rounded(&target, &brush, fr, 5.0, if is_act { th.accent } else { th.border }, if is_act { 1.5 } else { 1.0 });
                    let raw_val = match fi {
                        0 => &bm.pattern,
                        1 => &bm.find,
                        _ => &bm.replace,
                    };
                    let display_txt = if raw_val.is_empty() && !is_act {
                        match fi {
                            0 => "<name>_<num:3>.<ext>".to_string(),
                            1 => "Find text or regex...".to_string(),
                            _ => "Replace with...".to_string(),
                        }
                    } else if is_act {
                        format!("{}|", raw_val)
                    } else {
                        raw_val.clone()
                    };
                    draw_text(
                        &target,
                        &brush,
                        &self.font_mono,
                        &display_txt,
                        inset(fr, 8.0, 0.0),
                        if raw_val.is_empty() && !is_act { th.text_muted } else { th.text_primary },
                    );
                }

                // Live Before -> After preview table
                let tbl_top = modal.y + 120.0;
                let tbl_h = (modal.h - 172.0).max(80.0);
                let tbl = RectF::new(modal.x + 16.0, tbl_top, modal.w - 32.0, tbl_h);
                fill_rounded(&target, &brush, tbl, 6.0, th.bg_surface);
                stroke_rounded(&target, &brush, tbl, 6.0, th.border, 1.0);
                let half_w = (tbl.w - 28.0) * 0.5;
                draw_text(&target, &brush, &self.font_bold, "Original Name", RectF::new(tbl.x + 10.0, tbl.y + 4.0, half_w, 22.0), th.text_muted);
                draw_text(&target, &brush, &self.font_bold, "New Name (Live Preview)", RectF::new(tbl.x + 24.0 + half_w, tbl.y + 4.0, half_w, 22.0), th.accent);
                draw_hline(&target, &brush, tbl.x + 4.0, tbl.x + tbl.w - 4.0, tbl.y + 28.0, th.border);

                let rows = bm.preview_rows();
                let mut ry = tbl.y + 32.0;
                for (old_n, new_n) in rows.iter().take(12) {
                    if ry + 22.0 > tbl.y + tbl.h - 4.0 {
                        break;
                    }
                    let changed = old_n != new_n;
                    draw_text(&target, &brush, &self.font_mono, old_n, RectF::new(tbl.x + 10.0, ry, half_w, 21.0), th.text_secondary);
                    draw_text(&target, &brush, &self.font_center, "→", RectF::new(tbl.x + 10.0 + half_w, ry, 14.0, 21.0), th.text_muted);
                    draw_text(&target, &brush, &self.font_mono, new_n, RectF::new(tbl.x + 24.0 + half_w, ry, half_w, 21.0), if changed { th.success } else { th.text_muted });
                    ry += 22.0;
                }

                for &(br, id, lbl) in &layout.batch_rename_btns {
                    let is_h = state.hover_target == Some(UiTarget::BatchRenameBtn(id));
                    let bg = if id == "apply" {
                        if is_h { th.accent } else { th.bg_selected }
                    } else if is_h {
                        th.bg_hover
                    } else {
                        th.bg_surface
                    };
                    fill_rounded(&target, &brush, br, 6.0, bg);
                    stroke_rounded(&target, &brush, br, 6.0, if id == "apply" || is_h { th.accent } else { th.border }, 1.0);
                    draw_text(&target, &brush, &self.font_center, lbl, br, th.text_primary);
                }
            }

            // 8. Status Bar
            fill_rect(&target, &brush, layout.status_bar, th.bg_toolbar);
            draw_hline(&target, &brush, 0.0, w as f32, layout.status_bar.y, th.border);
            let active_tab = state.active_pane_ref().active();
            let sel_cnt = active_tab.selected.len();
            let pane_tag = if is_dual {
                if state.active_pane == 0 { "[Pane 1] " } else { "[Pane 2] " }
            } else {
                ""
            };
            let view_lbl = match active_tab.view_mode {
                ViewMode::Details => "Details",
                ViewMode::List => "List",
                ViewMode::Tiles => "Tiles",
                ViewMode::Thumbnails => "Thumbs",
            };
            let left_status = format!(
                "{}{} items ({:.1} ms)  |  Sel: {} ({})  |  Free: {}  |  View: {}",
                pane_tag,
                active_tab.visible_indices.len(),
                active_tab.last_scan_ms,
                sel_cnt,
                format_size(active_tab.selected_bytes()),
                format_size(active_tab.free_bytes),
                view_lbl
            );
            draw_text(
                &target,
                &brush,
                &self.font_ui,
                &left_status,
                RectF::new(12.0, layout.status_bar.y, (w as f32 * 0.68).max(200.0), STATUS_H),
                th.text_secondary,
            );

            if let Some(ref prog) = state.copy_progress {
                let pct = if prog.bytes_total > 0 {
                    (prog.bytes_done as f64 / prog.bytes_total as f64 * 100.0).min(100.0)
                } else {
                    0.0
                };
                let txt = format!("{:.0}% ({:.1} MB/s) {}", pct, prog.speed_mb_s, prog.current_file);
                draw_text(
                    &target,
                    &brush,
                    &self.font_right,
                    &txt,
                    RectF::new(w as f32 * 0.68, layout.status_bar.y, w as f32 * 0.32 - 12.0, STATUS_H),
                    th.accent,
                );
            } else if let Some(ref toast) = state.status_toast {
                draw_text(
                    &target,
                    &brush,
                    &self.font_right,
                    toast,
                    RectF::new(w as f32 * 0.68, layout.status_bar.y, w as f32 * 0.32 - 12.0, STATUS_H),
                    th.success,
                );
            } else {
                let idx_txt = if state.instant_index.is_indexing() {
                    format!("Indexing... ({})", state.instant_index.count())
                } else {
                    let m = if state.instant_index.used_mft() { "MFT" } else { "Idx" };
                    format!("{}: {} ({}ms)", m, state.instant_index.count(), state.instant_index.last_index_ms())
                };
                draw_text(
                    &target,
                    &brush,
                    &self.font_right,
                    &idx_txt,
                    RectF::new(w as f32 * 0.68, layout.status_bar.y, w as f32 * 0.32 - 12.0, STATUS_H),
                    th.text_muted,
                );
            }

            if target.EndDraw(None, None).is_err() {
                self.target = None;
                self.brush = None;
                self.icon_cache.clear_device_resources();
            }
        }
        overlay_rects
    }
}

fn create_text_format(
    factory: &IDWriteFactory,
    font_name: PCWSTR,
    size: f32,
    bold: bool,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
    wrap: bool,
) -> windows::core::Result<IDWriteTextFormat> {
    unsafe {
        let fmt = factory.CreateTextFormat(
            font_name,
            None,
            if bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL },
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("ko-KR"),
        )?;
        fmt.SetTextAlignment(align)?;
        fmt.SetParagraphAlignment(if wrap {
            DWRITE_PARAGRAPH_ALIGNMENT_NEAR
        } else {
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER
        })?;
        fmt.SetWordWrapping(if wrap {
            DWRITE_WORD_WRAPPING_WRAP
        } else {
            DWRITE_WORD_WRAPPING_NO_WRAP
        })?;
        Ok(fmt)
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_rich_blocks(
    rt: &ID2D1HwndRenderTarget,
    br: &ID2D1SolidColorBrush,
    font_h1: &IDWriteTextFormat,
    font_h2: &IDWriteTextFormat,
    font_bold: &IDWriteTextFormat,
    font_ui: &IDWriteTextFormat,
    font_mono: &IDWriteTextFormat,
    blocks: &[crate::power::rich_preview::StyledBlock],
    area: RectF,
    scroll_y: f32,
    th: &crate::config::Theme,
) {
    use crate::power::rich_preview::StyledBlock;
    unsafe {
        rt.PushAxisAlignedClip(&area.to_d2d(), D2D1_ANTIALIAS_MODE_ALIASED);
        let mut y = area.y - scroll_y;
        let max_y = area.y + area.h;

        for blk in blocks {
            if y > max_y {
                break;
            }
            match blk {
                StyledBlock::H1(t) => {
                    let h = 30.0;
                    if y + h >= area.y {
                        draw_text(rt, br, font_h1, t, RectF::new(area.x, y, area.w, h), th.accent);
                        draw_hline(rt, br, area.x, area.x + area.w, y + h - 2.0, th.border);
                    }
                    y += h + 6.0;
                }
                StyledBlock::H2(t) => {
                    let h = 25.0;
                    if y + h >= area.y {
                        draw_text(rt, br, font_h2, t, RectF::new(area.x, y, area.w, h), th.accent);
                    }
                    y += h + 4.0;
                }
                StyledBlock::H3(t) => {
                    let h = 22.0;
                    if y + h >= area.y {
                        draw_text(rt, br, font_bold, t, RectF::new(area.x, y, area.w, h), th.text_primary);
                    }
                    y += h + 3.0;
                }
                StyledBlock::Paragraph(t) => {
                    let chars_per_line = (area.w / 7.5).max(18.0) as usize;
                    let lines = ((t.chars().count() / chars_per_line) + 1).min(6) as f32;
                    let h = lines * 19.0;
                    if y + h >= area.y {
                        draw_text(rt, br, font_ui, t, RectF::new(area.x, y, area.w, h), th.text_primary);
                    }
                    y += h + 5.0;
                }
                StyledBlock::Bullet(t) => {
                    let h = 20.0;
                    if y + h >= area.y {
                        draw_text(rt, br, font_ui, &format!("•  {}", t), RectF::new(area.x + 8.0, y, area.w - 8.0, h), th.text_primary);
                    }
                    y += h + 2.0;
                }
                StyledBlock::Quote(t) => {
                    let h = 22.0;
                    if y + h >= area.y {
                        fill_rounded(rt, br, RectF::new(area.x + 2.0, y + 2.0, 3.0, h - 4.0), 1.5, th.accent);
                        draw_text(rt, br, font_ui, t, RectF::new(area.x + 12.0, y, area.w - 12.0, h), th.text_secondary);
                    }
                    y += h + 3.0;
                }
                StyledBlock::CodeLine(t) => {
                    let h = 18.0;
                    if y + h >= area.y {
                        fill_rect(rt, br, RectF::new(area.x, y, area.w, h), th.bg_toolbar);
                        draw_text(rt, br, font_mono, t, RectF::new(area.x + 8.0, y, area.w - 12.0, h), th.success);
                    }
                    y += h;
                }
                StyledBlock::Rule => {
                    if y + 10.0 >= area.y {
                        draw_hline(rt, br, area.x, area.x + area.w, y + 5.0, th.border);
                    }
                    y += 12.0;
                }
            }
        }
        rt.PopAxisAlignedClip();
    }
}

fn on_off(b: bool) -> String {
    if b { "ON".into() } else { "OFF".into() }
}

fn inset(r: RectF, dx: f32, dy: f32) -> RectF {
    RectF::new(r.x + dx, r.y + dy, (r.w - dx * 2.0).max(1.0), (r.h - dy * 2.0).max(1.0))
}

unsafe fn fill_rect(rt: &ID2D1HwndRenderTarget, br: &ID2D1SolidColorBrush, r: RectF, c: ColorRgba) {
    unsafe {
        br.SetColor(&c.to_d2d());
        rt.FillRectangle(&r.to_d2d(), br);
    }
}

unsafe fn fill_rounded(rt: &ID2D1HwndRenderTarget, br: &ID2D1SolidColorBrush, r: RectF, rad: f32, c: ColorRgba) {
    unsafe {
        br.SetColor(&c.to_d2d());
        let rr = D2D1_ROUNDED_RECT { rect: r.to_d2d(), radiusX: rad, radiusY: rad };
        rt.FillRoundedRectangle(&rr, br);
    }
}

unsafe fn stroke_rounded(
    rt: &ID2D1HwndRenderTarget,
    br: &ID2D1SolidColorBrush,
    r: RectF,
    rad: f32,
    c: ColorRgba,
    width: f32,
) {
    unsafe {
        br.SetColor(&c.to_d2d());
        let rr = D2D1_ROUNDED_RECT { rect: r.to_d2d(), radiusX: rad, radiusY: rad };
        rt.DrawRoundedRectangle(&rr, br, width, None);
    }
}

unsafe fn draw_hline(rt: &ID2D1HwndRenderTarget, br: &ID2D1SolidColorBrush, x1: f32, x2: f32, y: f32, c: ColorRgba) {
    unsafe {
        br.SetColor(&c.to_d2d());
        rt.DrawLine(D2D_POINT_2F { x: x1, y }, D2D_POINT_2F { x: x2, y }, br, 1.0, None);
    }
}

unsafe fn draw_vline(rt: &ID2D1HwndRenderTarget, br: &ID2D1SolidColorBrush, x: f32, y1: f32, y2: f32, c: ColorRgba) {
    unsafe {
        br.SetColor(&c.to_d2d());
        rt.DrawLine(D2D_POINT_2F { x, y: y1 }, D2D_POINT_2F { x, y: y2 }, br, 1.0, None);
    }
}

unsafe fn draw_text(
    rt: &ID2D1HwndRenderTarget,
    br: &ID2D1SolidColorBrush,
    fmt: &IDWriteTextFormat,
    text: &str,
    r: RectF,
    c: ColorRgba,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        br.SetColor(&c.to_d2d());
        rt.DrawText(
            &wide,
            fmt,
            &r.to_d2d(),
            br,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}
