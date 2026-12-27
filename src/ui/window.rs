use crate::app::{
    AppState, DragState, DropTargetKind, InputFocus, InternalClipboard, PanelResizeKind,
    PreviewData, UiTarget,
};
use crate::config::{PaneLayoutMode, SortColumn, ThemeMode, ViewMode};
use crate::fs::ops::{FileOpCommand, OpKind, WM_COPY_PROGRESS};
use crate::fs::scanner::WM_SCAN_COMPLETE;
use crate::fs::search::WM_SEARCH_RESULT;
use crate::fs::watcher::WM_DIR_CHANGED;
use crate::power::LabelColor;
use crate::shell::{
    WM_PREVIEW_READY, copy_files_to_os_clipboard, copy_text_to_clipboard, extract_hdrop_paths,
    open_with_default_app, paste_clipboard_image_or_text_to_dir, read_files_from_os_clipboard,
    read_text_from_clipboard, show_folder_background_context_menu, show_properties_dialog,
    show_shell_context_menu, start_ole_drag_drop,
};
use crate::ui::renderer::{
    LeftEntryAction, LeftItemKind, ROW_H, RenderOverlayRects, Renderer, UiLayout, compute_layout,
    compute_rename_box_rect,
};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, ClientToScreen, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET,
    DEFAULT_PITCH, EndPaint, FW_NORMAL, HBRUSH, HDC, InvalidateRect, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, ScreenToClient, SetBkColor, SetTextColor,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree,
};
use windows::Win32::System::Ole::{DROPEFFECT_MOVE, OleInitialize, OleUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN,
    VK_END, VK_ESCAPE, VK_F2, VK_F5, VK_F6, VK_F8, VK_F9, VK_F10, VK_HOME, VK_LEFT, VK_MENU,
    VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryPoint, FileOpenDialog, HDROP, IFileOpenDialog,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CallWindowProcW,
    CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, DispatchMessageW,
    ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_LEFT, ES_MULTILINE, ES_NOHIDESEL, ES_READONLY,
    GWLP_WNDPROC, GetClientRect, GetMessageW, GetWindowTextLengthW, GetWindowTextW, HTCLIENT,
    IDC_ARROW, IDC_SIZEWE, LoadCursorW, LoadIconW, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR,
    MF_STRING, MF_UNCHECKED, MSG, MoveWindow, PostQuitMessage, RegisterClassW, SW_HIDE, SW_SHOW,
    SendMessageW, SetCursor, SetWindowLongPtrW, SetWindowTextW, ShowWindow, TPM_LEFTALIGN,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, TranslateMessage, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_CHAR, WM_CLOSE, WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DROPFILES,
    WM_ERASEBKGND, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFONT,
    WM_SIZE, WM_SYSKEYDOWN, WM_XBUTTONDOWN, WNDCLASSW, WNDPROC, WS_CHILD, WS_CLIPCHILDREN,
    WS_CLIPSIBLINGS, WS_OVERLAPPEDWINDOW, WS_VSCROLL,
};
use windows::core::w;

const EM_SETSEL: u32 = 0x00B1;
const EM_SETLIMITTEXT: u32 = 0x00C5;

struct WindowRuntime {
    state: AppState,
    renderer: Renderer,
    addr_edit: HWND,
    orig_edit_proc: WNDPROC,
    preview_edit: HWND,
    quick_peek_edit: HWND,
    orig_readonly_edit_proc: WNDPROC,
    preview_edit_visible: bool,
    preview_edit_rect: Option<(i32, i32, i32, i32)>,
    preview_edit_text: String,
    qp_edit_visible: bool,
    qp_edit_rect: Option<(i32, i32, i32, i32)>,
    qp_edit_text: String,
    edit_last_theme: ThemeMode,
    brush_dark: HBRUSH,
    brush_light: HBRUSH,
    brush_panel_dark: HBRUSH,
    brush_panel_light: HBRUSH,
    brush_surface_dark: HBRUSH,
    brush_surface_light: HBRUSH,
    main_hwnd: HWND,
}

thread_local! {
    static RUNTIME: RefCell<Option<WindowRuntime>> = const { RefCell::new(None) };
}

fn open_native_address_edit(hwnd: HWND, initial_text: &str, select_all: bool, focus_mode: InputFocus) {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    let edit_opt = RUNTIME.with(|rt| {
        let mut guard = rt.borrow_mut();
        let r = guard.as_mut()?;
        r.state.quick_peek = false;
        r.state.focus = focus_mode;
        r.state.input_buffer = initial_text.to_string();
        let layout = compute_layout(
            (client.right - client.left) as f32,
            (client.bottom - client.top) as f32,
            &r.state,
        );
        let ab = layout.address_bar;
        Some((r.addr_edit, ab))
    });

    if let Some((edit_hwnd, ab)) = edit_opt {
        let wide = crate::fs::scanner::to_wide_null(initial_text);
        unsafe {
            let _ = MoveWindow(
                edit_hwnd,
                (ab.x + 8.0) as i32,
                (ab.y + 4.0) as i32,
                (ab.w - 16.0).max(40.0) as i32,
                (ab.h - 6.0).max(16.0) as i32,
                true,
            );
            let _ = SetWindowTextW(edit_hwnd, windows::core::PCWSTR(wide.as_ptr()));
            let _ = ShowWindow(edit_hwnd, SW_SHOW);
            let _ = SetFocus(edit_hwnd);
            if select_all {
                SendMessageW(edit_hwnd, EM_SETSEL, WPARAM(0), LPARAM(-1));
            } else {
                let len = initial_text.encode_utf16().count() as isize;
                SendMessageW(edit_hwnd, EM_SETSEL, WPARAM(len as usize), LPARAM(len));
            }
        }
        invalidate(hwnd);
    }
}

fn open_native_rename_edit(hwnd: HWND) {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    let req = RUNTIME.with(|rt| {
        let mut guard = rt.borrow_mut();
        let r = guard.as_mut()?;
        let ap = r.state.active_pane;
        let (name, is_dir) = {
            let tab = r.state.panes[ap].active();
            let e = tab.entry_at_visible(tab.cursor)?;
            (e.name.clone(), e.is_dir())
        };
        // Ensure cursor row is scrolled into view before placing the EDIT box
        let layout0 = compute_layout(
            (client.right - client.left) as f32,
            (client.bottom - client.top) as f32,
            &r.state,
        );
        if let Some(pl) = layout0.panes.get(ap) {
            let tab = r.state.panes[ap].active_mut();
            let row_y = tab.cursor as f32 * ROW_H;
            if row_y < tab.scroll_y {
                tab.scroll_y = row_y;
            } else if row_y + ROW_H > tab.scroll_y + pl.list_body.h {
                tab.scroll_y = (row_y + ROW_H - pl.list_body.h).max(0.0);
            }
        }
        r.state.quick_peek = false;
        r.state.focus = InputFocus::RenameInline;
        r.state.input_buffer = name.clone();
        let layout = compute_layout(
            (client.right - client.left) as f32,
            (client.bottom - client.top) as f32,
            &r.state,
        );
        let rr = compute_rename_box_rect(&layout, &r.state)?;
        Some((r.addr_edit, rr, name, is_dir))
    });

    if let Some((edit_hwnd, rr, name, is_dir)) = req {
        let wide = crate::fs::scanner::to_wide_null(&name);
        // Windows/XYplorer standard: select stem only (excluding .ext) for files, or full name for folders!
        let sel_end: isize = if !is_dir {
            match name.rfind('.') {
                Some(dot) if dot > 0 => name[..dot].encode_utf16().count() as isize,
                _ => -1,
            }
        } else {
            -1
        };
        unsafe {
            let _ = MoveWindow(
                edit_hwnd,
                (rr.x + 3.0) as i32,
                (rr.y + 3.0) as i32,
                (rr.w - 6.0).max(80.0) as i32,
                (rr.h - 6.0).max(16.0) as i32,
                true,
            );
            let _ = SetWindowTextW(edit_hwnd, windows::core::PCWSTR(wide.as_ptr()));
            let _ = ShowWindow(edit_hwnd, SW_SHOW);
            let _ = SetFocus(edit_hwnd);
            SendMessageW(edit_hwnd, EM_SETSEL, WPARAM(0), LPARAM(sel_end));
        }
        invalidate(hwnd);
    }
}

fn close_native_address_edit(commit: bool) {
    // Atomically grab mode & reset focus to List BEFORE ShowWindow(SW_HIDE) so the synchronous
    // WM_KILLFOCUS callback does not swallow `commit == true`!
    let info = RUNTIME.with(|rt| {
        let mut guard = rt.borrow_mut();
        let r = guard.as_mut()?;
        let mode = r.state.focus.clone();
        if mode != InputFocus::AddressBar
            && mode != InputFocus::AddNetworkPath
            && mode != InputFocus::RenameInline
        {
            return None;
        }
        r.state.focus = InputFocus::List;
        r.state.input_buffer.clear();
        r.state.input_select_all = false;
        Some((r.addr_edit, r.main_hwnd, mode))
    });
    let Some((edit_hwnd, main_hwnd, prev_mode)) = info else {
        return;
    };

    let text = if commit {
        unsafe {
            let len = GetWindowTextLengthW(edit_hwnd);
            if len > 0 {
                let mut buf = vec![0u16; len as usize + 1];
                let got = GetWindowTextW(edit_hwnd, &mut buf);
                String::from_utf16_lossy(&buf[..got as usize])
            } else {
                String::new()
            }
        }
    } else {
        String::new()
    };

    unsafe {
        let _ = ShowWindow(edit_hwnd, SW_HIDE);
        let _ = SetFocus(main_hwnd);
    }

    if commit {
        RUNTIME.with(|rt| {
            if let Some(ref mut r) = *rt.borrow_mut() {
                let trimmed = text.trim();
                match prev_mode {
                    InputFocus::AddressBar => {
                        let ap = r.state.active_pane;
                        if let Some(q) = trimmed.strip_prefix('?') {
                            if !q.trim().is_empty() {
                                r.state.start_find_in_new_tab(q.trim().to_string());
                            }
                        } else if !trimmed.is_empty() {
                            r.state.navigate_to(ap, PathBuf::from(trimmed), true);
                        }
                    }
                    InputFocus::AddNetworkPath => {
                        r.state.add_network_path(trimmed);
                    }
                    InputFocus::RenameInline => {
                        if !trimmed.is_empty() {
                            r.state.commit_rename(trimmed);
                        }
                    }
                    _ => {}
                }
            }
        });
    }
    invalidate(main_hwnd);
}

unsafe extern "system" fn addr_edit_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            // Clear stale splitter/hover highlight on parent when mouse crosses rapidly into child EDIT
            let cleared_main = RUNTIME.with(|rt| {
                let mut guard = rt.borrow_mut();
                let r = guard.as_mut()?;
                if r.state.resizing_panel.is_none()
                    && r.state.resizing_col.is_none()
                    && (r.state.hover_target.is_some() || r.state.hover_row.is_some())
                {
                    r.state.hover_target = None;
                    r.state.hover_row = None;
                    return Some(r.main_hwnd);
                }
                None
            });
            if let Some(mh) = cleared_main {
                invalidate(mh);
            }
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if vk == VK_RETURN.0 {
                close_native_address_edit(true);
                return LRESULT(0);
            }
            if vk == VK_ESCAPE.0 {
                close_native_address_edit(false);
                return LRESULT(0);
            }
            if vk == VK_F2.0 {
                // Pressing F2 again while renaming toggles between stem-only and full filename selection!
                let is_renaming = RUNTIME.with(|rt| {
                    rt.borrow()
                        .as_ref()
                        .is_some_and(|r| r.state.focus == InputFocus::RenameInline)
                });
                if is_renaming {
                    unsafe {
                        let len = GetWindowTextLengthW(hwnd);
                        if len > 0 {
                            let mut buf = vec![0u16; len as usize + 1];
                            let got = GetWindowTextW(hwnd, &mut buf);
                            let s = String::from_utf16_lossy(&buf[..got as usize]);
                            let mut sel_start: u32 = 0;
                            let mut sel_end: u32 = 0;
                            SendMessageW(
                                hwnd,
                                0x00B0, // EM_GETSEL
                                WPARAM(&mut sel_start as *mut u32 as usize),
                                LPARAM(&mut sel_end as *mut u32 as isize),
                            );
                            let total_u16 = got as u32;
                            if sel_start == 0 && sel_end == total_u16 {
                                if let Some(dot) = s.rfind('.') {
                                    if dot > 0 {
                                        let stem_u16 = s[..dot].encode_utf16().count() as isize;
                                        SendMessageW(hwnd, EM_SETSEL, WPARAM(0), LPARAM(stem_u16));
                                        return LRESULT(0);
                                    }
                                }
                            }
                            SendMessageW(hwnd, EM_SETSEL, WPARAM(0), LPARAM(-1));
                        }
                    }
                    return LRESULT(0);
                }
            }
            if is_key_down(VK_CONTROL.0) && (vk as u8 as char) == 'A' {
                unsafe {
                    SendMessageW(hwnd, EM_SETSEL, WPARAM(0), LPARAM(-1));
                }
                return LRESULT(0);
            }
        }
        WM_CHAR => {
            // Suppress system beep on Enter / Escape
            let ch = wparam.0 as u32;
            if ch == 13 || ch == 27 {
                return LRESULT(0);
            }
        }
        WM_KILLFOCUS => {
            close_native_address_edit(false);
        }
        _ => {}
    }
    let orig = RUNTIME.with(|rt| rt.borrow().as_ref().and_then(|r| r.orig_edit_proc));
    unsafe { CallWindowProcW(orig, hwnd, msg, wparam, lparam) }
}

fn normalize_crlf(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 64);
    let mut prev_cr = false;
    for ch in s.chars() {
        if ch == '\n' {
            if !prev_cr {
                out.push('\r');
            }
            out.push('\n');
            prev_cr = false;
        } else if ch == '\r' {
            out.push('\r');
            prev_cr = true;
        } else {
            if prev_cr {
                out.push('\n');
                prev_cr = false;
            }
            out.push(ch);
        }
    }
    out
}

fn format_rich_blocks_plain(blocks: &[crate::power::rich_preview::StyledBlock]) -> String {
    use crate::power::rich_preview::StyledBlock;
    let mut out = String::new();
    for blk in blocks {
        match blk {
            StyledBlock::H1(t) => {
                out.push_str(t);
                out.push_str("\n════════════════════════\n");
            }
            StyledBlock::H2(t) => {
                out.push_str("\n## ");
                out.push_str(t);
                out.push('\n');
            }
            StyledBlock::H3(t) => {
                out.push_str("\n### ");
                out.push_str(t);
                out.push('\n');
            }
            StyledBlock::Paragraph(t) => {
                out.push_str(t);
                out.push_str("\n\n");
            }
            StyledBlock::Bullet(t) => {
                out.push_str("• ");
                out.push_str(t);
                out.push('\n');
            }
            StyledBlock::Quote(t) => {
                out.push_str("│ ");
                out.push_str(t);
                out.push('\n');
            }
            StyledBlock::CodeLine(t) => {
                out.push_str("    ");
                out.push_str(t);
                out.push('\n');
            }
            StyledBlock::Rule => {
                out.push_str("────────────────────────\n");
            }
        }
    }
    out
}

fn is_html_preview(preview: &PreviewData) -> bool {
    preview
        .path
        .as_ref()
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .is_some_and(|e| crate::power::rich_preview::is_html_ext(&e.to_lowercase()))
}

fn build_preview_panel_text(preview: &PreviewData, has_image: bool) -> String {
    let mut out = String::new();
    for line in &preview.meta_lines {
        out.push_str(line);
        out.push('\n');
    }
    if let Some(ref sha) = preview.sha256 {
        out.push_str("\nSHA-256:\n");
        out.push_str(sha);
        out.push('\n');
    }
    if let Some(ref md5) = preview.md5 {
        out.push_str("\nMD5:\n");
        out.push_str(md5);
        out.push('\n');
    }
    if !has_image {
        let body = if !preview.rich_blocks.is_empty() && is_html_preview(preview) {
            format_rich_blocks_plain(&preview.rich_blocks)
        } else {
            preview.text_preview.clone()
        };
        if !body.is_empty() {
            if !out.is_empty() {
                out.push_str("\n──────────────────────────────\n");
            }
            out.push_str(&body);
        }
    }
    normalize_crlf(&out)
}

fn build_quick_peek_text(preview: &PreviewData) -> String {
    let body = if !preview.rich_blocks.is_empty() && is_html_preview(preview) {
        format_rich_blocks_plain(&preview.rich_blocks)
    } else if !preview.text_preview.is_empty() {
        preview.text_preview.clone()
    } else {
        return build_preview_panel_text(preview, false);
    };
    normalize_crlf(&body)
}

unsafe extern "system" fn readonly_edit_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            // Clear stale splitter/hover highlight on parent when mouse crosses rapidly into child EDIT
            let cleared_main = RUNTIME.with(|rt| {
                let mut guard = rt.borrow_mut();
                let r = guard.as_mut()?;
                if r.state.resizing_panel.is_none()
                    && r.state.resizing_col.is_none()
                    && (r.state.hover_target.is_some() || r.state.hover_row.is_some())
                {
                    r.state.hover_target = None;
                    r.state.hover_row = None;
                    return Some(r.main_hwnd);
                }
                None
            });
            if let Some(mh) = cleared_main {
                invalidate(mh);
            }
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if is_key_down(VK_CONTROL.0) && (vk as u8 as char) == 'A' {
                unsafe {
                    SendMessageW(hwnd, EM_SETSEL, WPARAM(0), LPARAM(-1));
                }
                return LRESULT(0);
            }
            let (is_qp_edit, main_hwnd, has_rich) = RUNTIME.with(|rt| {
                rt.borrow()
                    .as_ref()
                    .map(|r| {
                        (
                            r.quick_peek_edit == hwnd,
                            r.main_hwnd,
                            !r.state.preview.rich_blocks.is_empty(),
                        )
                    })
                    .unwrap_or((false, HWND::default(), false))
            });
            if vk == VK_ESCAPE.0 || (is_qp_edit && vk == VK_SPACE.0) {
                if is_qp_edit {
                    RUNTIME.with(|rt| {
                        if let Some(ref mut r) = *rt.borrow_mut() {
                            r.state.quick_peek = false;
                        }
                    });
                }
                unsafe {
                    let _ = SetFocus(main_hwnd);
                }
                invalidate(main_hwnd);
                return LRESULT(0);
            }
            if is_qp_edit && has_rich && !is_key_down(VK_CONTROL.0) && (vk as u8 as char) == 'W' {
                let deferred = RUNTIME.with(|rt| {
                    rt.borrow_mut()
                        .as_mut()
                        .and_then(|r| r.state.prepare_quick_peek_web_view_path())
                });
                if let Some(p) = deferred {
                    spawn_shell_open(p);
                }
                invalidate(main_hwnd);
                return LRESULT(0);
            }
        }
        WM_CHAR => {
            let ch = wparam.0 as u32;
            let is_qp_edit = RUNTIME.with(|rt| {
                rt.borrow()
                    .as_ref()
                    .is_some_and(|r| r.quick_peek_edit == hwnd)
            });
            if ch == 27 || (is_qp_edit && ch == 32) {
                return LRESULT(0);
            }
        }
        _ => {}
    }
    let orig = RUNTIME.with(|rt| rt.borrow().as_ref().and_then(|r| r.orig_readonly_edit_proc));
    unsafe { CallWindowProcW(orig, hwnd, msg, wparam, lparam) }
}

fn sync_preview_edits(rects: RenderOverlayRects) {
    struct EditUpdate {
        hwnd: HWND,
        show: Option<bool>,
        rect: Option<(i32, i32, i32, i32)>,
        text: Option<String>,
        focus_after_show: bool,
        theme_changed: bool,
    }

    let updates = RUNTIME.with(|rt| {
        let mut guard = rt.borrow_mut();
        let Some(r) = guard.as_mut() else {
            return None;
        };
        let cur_theme = r.state.config.theme_mode;
        let theme_changed = r.edit_last_theme != cur_theme;
        r.edit_last_theme = cur_theme;

        // 1. Right Preview Panel EDIT
        let mut p_upd = EditUpdate {
            hwnd: r.preview_edit,
            show: None,
            rect: None,
            text: None,
            focus_after_show: false,
            theme_changed,
        };
        if let Some(pr) = rects.preview_rect {
            let ir = (
                pr.x.round() as i32,
                pr.y.round() as i32,
                pr.w.round().max(20.0) as i32,
                pr.h.round().max(20.0) as i32,
            );
            let txt = build_preview_panel_text(&r.state.preview, rects.preview_has_image);
            if r.preview_edit_text != txt {
                r.preview_edit_text = txt.clone();
                p_upd.text = Some(txt);
            }
            if r.preview_edit_rect != Some(ir) {
                r.preview_edit_rect = Some(ir);
                p_upd.rect = Some(ir);
            }
            if !r.preview_edit_visible {
                r.preview_edit_visible = true;
                p_upd.show = Some(true);
            }
        } else if r.preview_edit_visible {
            r.preview_edit_visible = false;
            p_upd.show = Some(false);
        }

        // 2. Quick Peek Expanded EDIT
        let mut q_upd = EditUpdate {
            hwnd: r.quick_peek_edit,
            show: None,
            rect: None,
            text: None,
            focus_after_show: false,
            theme_changed,
        };
        if let Some(qr) = rects.quick_peek_rect {
            let ir = (
                qr.x.round() as i32,
                qr.y.round() as i32,
                qr.w.round().max(40.0) as i32,
                qr.h.round().max(40.0) as i32,
            );
            let txt = build_quick_peek_text(&r.state.preview);
            if r.qp_edit_text != txt {
                r.qp_edit_text = txt.clone();
                q_upd.text = Some(txt);
            }
            if r.qp_edit_rect != Some(ir) {
                r.qp_edit_rect = Some(ir);
                q_upd.rect = Some(ir);
            }
            if !r.qp_edit_visible {
                r.qp_edit_visible = true;
                q_upd.show = Some(true);
                q_upd.focus_after_show = true;
            }
        } else if r.qp_edit_visible {
            r.qp_edit_visible = false;
            q_upd.show = Some(false);
        }

        Some([p_upd, q_upd])
    });

    if let Some(arr) = updates {
        for u in arr {
            unsafe {
                if let Some(txt) = u.text {
                    let wide = crate::fs::scanner::to_wide_null(&txt);
                    let _ = SetWindowTextW(u.hwnd, windows::core::PCWSTR(wide.as_ptr()));
                }
                if let Some((x, y, w, h)) = u.rect {
                    let _ = MoveWindow(u.hwnd, x, y, w, h, true);
                }
                if let Some(vis) = u.show {
                    let _ = ShowWindow(u.hwnd, if vis { SW_SHOW } else { SW_HIDE });
                    if vis && u.focus_after_show {
                        let _ = SetFocus(u.hwnd);
                    }
                }
                if u.theme_changed {
                    let _ = InvalidateRect(u.hwnd, None, true);
                }
            }
        }
    }
}

pub fn run_app() -> windows::core::Result<()> {
    unsafe {
        let _ = OleInitialize(None);
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let hinstance = unsafe { GetModuleHandleW(None)? };
    let class_name = w!("TplorerMainWindow");

    let app_icon = unsafe { LoadIconW(hinstance, windows::core::PCWSTR(1 as *const u16)).unwrap_or_default() };
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        hIcon: app_icon,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&wc);
    }

    let title_wide = crate::fs::scanner::to_wide_null(&format!(
        "tplorer v{} — Fast Native Explorer",
        env!("CARGO_PKG_VERSION")
    ));
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class_name,
            windows::core::PCWSTR(title_wide.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1440,
            880,
            None,
            None,
            hinstance,
            None,
        )?
    };

    let state = AppState::new(hwnd.0 as isize);
    apply_dwm_theme(hwnd, state.config.theme_mode);
    unsafe {
        DragAcceptFiles(hwnd, true);
    }
    let renderer = Renderer::new()?;

    // Native Win32 EDIT control for Address Bar (full caret, mouse/keyboard selection, Korean IME, Ctrl+C/V/A/Z)
    let addr_edit = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_CLIPSIBLINGS | WINDOW_STYLE((ES_LEFT | ES_AUTOHSCROLL) as u32),
            16,
            46,
            600,
            22,
            hwnd,
            None,
            hinstance,
            None,
        )?
    };
    let edit_font = unsafe {
        CreateFontW(
            -15,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            0,
            CLEARTYPE_QUALITY.0 as u32,
            DEFAULT_PITCH.0 as u32,
            w!("Segoe UI"),
        )
    };
    let orig_edit_proc: WNDPROC = unsafe {
        SendMessageW(addr_edit, WM_SETFONT, WPARAM(edit_font.0 as usize), LPARAM(1));
        let prev = SetWindowLongPtrW(addr_edit, GWLP_WNDPROC, addr_edit_proc as *const () as isize);
        std::mem::transmute::<isize, WNDPROC>(prev)
    };

    // Native read-only multiline EDIT controls for selectable/copyable Preview Panel & Quick Peek text
    let mono_font_sm = unsafe {
        CreateFontW(
            -13,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            0,
            CLEARTYPE_QUALITY.0 as u32,
            DEFAULT_PITCH.0 as u32,
            w!("Consolas"),
        )
    };
    let mono_font_lg = unsafe {
        CreateFontW(
            -14,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            0,
            CLEARTYPE_QUALITY.0 as u32,
            DEFAULT_PITCH.0 as u32,
            w!("Consolas"),
        )
    };
    let ro_style = WS_CHILD
        | WS_CLIPSIBLINGS
        | WS_VSCROLL
        | WINDOW_STYLE((ES_LEFT | ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL | ES_NOHIDESEL) as u32);
    let preview_edit = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            w!(""),
            ro_style,
            0,
            0,
            200,
            200,
            hwnd,
            None,
            hinstance,
            None,
        )?
    };
    let quick_peek_edit = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            w!(""),
            ro_style,
            0,
            0,
            400,
            300,
            hwnd,
            None,
            hinstance,
            None,
        )?
    };
    let orig_readonly_edit_proc: WNDPROC = unsafe {
        SendMessageW(preview_edit, WM_SETFONT, WPARAM(mono_font_sm.0 as usize), LPARAM(1));
        SendMessageW(preview_edit, EM_SETLIMITTEXT, WPARAM(512 * 1024), LPARAM(0));
        SendMessageW(quick_peek_edit, WM_SETFONT, WPARAM(mono_font_lg.0 as usize), LPARAM(1));
        SendMessageW(quick_peek_edit, EM_SETLIMITTEXT, WPARAM(512 * 1024), LPARAM(0));
        let prev = SetWindowLongPtrW(preview_edit, GWLP_WNDPROC, readonly_edit_proc as *const () as isize);
        let _ = SetWindowLongPtrW(quick_peek_edit, GWLP_WNDPROC, readonly_edit_proc as *const () as isize);
        std::mem::transmute::<isize, WNDPROC>(prev)
    };

    let brush_dark = unsafe { CreateSolidBrush(COLORREF(0x0015_110F)) }; // #0F1115 (bg_input)
    let brush_light = unsafe { CreateSolidBrush(COLORREF(0x00FF_FFFF)) };
    let brush_panel_dark = unsafe { CreateSolidBrush(COLORREF(0x001B_1614)) }; // #14161B (bg_window)
    let brush_panel_light = unsafe { CreateSolidBrush(COLORREF(0x00F8_F3F1)) }; // #F1F3F8 (bg_window)
    let brush_surface_dark = unsafe { CreateSolidBrush(COLORREF(0x0022_1C1A)) }; // #1A1C22 (bg_surface)
    let brush_surface_light = unsafe { CreateSolidBrush(COLORREF(0x00FF_FFFF)) }; // #FFFFFF (bg_surface)
    let init_theme = state.config.theme_mode;

    RUNTIME.with(|rt| {
        *rt.borrow_mut() = Some(WindowRuntime {
            state,
            renderer,
            addr_edit,
            orig_edit_proc,
            preview_edit,
            quick_peek_edit,
            orig_readonly_edit_proc,
            preview_edit_visible: false,
            preview_edit_rect: None,
            preview_edit_text: String::new(),
            qp_edit_visible: false,
            qp_edit_rect: None,
            qp_edit_text: String::new(),
            edit_last_theme: init_theme,
            brush_dark,
            brush_light,
            brush_panel_dark,
            brush_panel_light,
            brush_surface_dark,
            brush_surface_light,
            main_hwnd: hwnd,
        });
    });

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    // Drop Direct2D / DirectWrite / COM / DirWatcher resources BEFORE OleUninitialize()
    // so TLS teardown can never deadlock against COM or Windows Loader Lock!
    RUNTIME.with(|rt| {
        *rt.borrow_mut() = None;
    });
    unsafe {
        OleUninitialize();
    }
    // Instant clean exit so background Rayon / COM MTA worker threads never stall shutdown
    std::process::exit(0);
}

fn apply_dwm_theme(hwnd: HWND, mode: ThemeMode) {
    let dark = BOOL::from(mode == ThemeMode::Dark);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            std::mem::size_of::<BOOL>() as u32,
        );
    }
}

fn invalidate(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(hwnd, None, false);
    }
}

fn is_key_down(vk: u16) -> bool {
    unsafe { (GetKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

fn get_xy(lparam: LPARAM) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    (x, y)
}

fn same_volume(a: &std::path::Path, b: &std::path::Path) -> bool {
    let sa = a.to_string_lossy();
    let sb = b.to_string_lossy();
    let ba = sa.as_bytes();
    let bb = sb.as_bytes();
    ba.len() >= 2
        && bb.len() >= 2
        && ba[1] == b':'
        && bb[1] == b':'
        && ba[0].eq_ignore_ascii_case(&bb[0])
}

fn is_valid_folder_drop(sources: &[PathBuf], dest: &std::path::Path, is_copy: bool) -> bool {
    // NEVER call synchronous `dest.exists()` / `dest.is_dir()` on network/UNC paths during WM_MOUSEMOVE!
    if !crate::fs::is_network_or_unc_path(dest) && (!dest.exists() || !dest.is_dir()) {
        return false;
    }
    for src in sources {
        // Cannot drop a folder into itself or inside one of its descendants
        if dest == src.as_path() || dest.starts_with(src) {
            return false;
        }
    }
    if !is_copy && sources.iter().all(|s| s.parent() == Some(dest)) {
        // Moving into the exact same directory is a no-op
        return false;
    }
    true
}

fn short_folder_name(p: &std::path::Path) -> String {
    p.file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| p.to_string_lossy().into_owned())
}

fn resolve_drop_target(
    layout: &UiLayout,
    state: &AppState,
    sources: &[PathBuf],
    mx: f32,
    my: f32,
    ctrl: bool,
    shift: bool,
) -> (
    Option<DropTargetKind>,
    String,
    bool,
    Option<(usize, usize)>,
    Option<usize>,
    Option<UiTarget>,
) {
    let n = sources.len();
    let calc_copy = |dst: &std::path::Path| -> bool {
        if ctrl {
            true
        } else if shift {
            false
        } else {
            sources
                .first()
                .map(|s| !same_volume(s, dst))
                .unwrap_or(true)
        }
    };

    // 1. Check Breadcrumbs, Tabs, and Left Panel items via hit_test_target
    if let Some(hit) = hit_test_target(layout, state, mx, my) {
        match &hit {
            UiTarget::Breadcrumb(bi) => {
                if let Some((_, _, dst)) = layout.breadcrumbs.get(*bi) {
                    let is_copy = calc_copy(dst);
                    if is_valid_folder_drop(sources, dst, is_copy) {
                        let verb = if is_copy { "Copy" } else { "Move" };
                        let lbl = format!("{} {} item(s) → {}", verb, n, short_folder_name(dst));
                        return (Some(DropTargetKind::Folder(dst.clone())), lbl, is_copy, None, None, Some(hit));
                    }
                }
            }
            UiTarget::PaneTab(p_idx, ti) => {
                if let Some(tab) = state.panes[*p_idx].tabs.get(*ti) {
                    if tab.is_paper_view {
                        let lbl = format!("Add {} item(s) → Paper Folder", n);
                        return (Some(DropTargetKind::PaperFolder), lbl, true, None, None, Some(hit));
                    } else if !tab.is_archive_view && !tab.is_search_tab {
                        let dst = &tab.path;
                        let is_copy = calc_copy(dst);
                        if is_valid_folder_drop(sources, dst, is_copy) {
                            let verb = if is_copy { "Copy" } else { "Move" };
                            let lbl = format!("{} {} item(s) → {}", verb, n, short_folder_name(dst));
                            return (Some(DropTargetKind::Folder(dst.clone())), lbl, is_copy, None, None, Some(hit));
                        }
                    }
                }
            }
            UiTarget::LeftItem(idx) => {
                if let Some(item) = layout.left_items.get(*idx) {
                    match &item.action {
                        LeftEntryAction::Navigate(dir) if dir != crate::fs::MY_COMPUTER_URI => {
                            let dst = crate::app::normalize_dir_path(PathBuf::from(dir));
                            let is_copy = calc_copy(&dst);
                            if is_valid_folder_drop(sources, &dst, is_copy) {
                                let verb = if is_copy { "Copy" } else { "Move" };
                                let lbl = format!("{} {} item(s) → {}", verb, n, short_folder_name(&dst));
                                return (Some(DropTargetKind::Folder(dst)), lbl, is_copy, None, None, Some(hit));
                            }
                        }
                        LeftEntryAction::Navigate(_) => {}
                        LeftEntryAction::OpenPaperTab => {
                            let lbl = format!("Add {} item(s) → Paper Folder", n);
                            return (Some(DropTargetKind::PaperFolder), lbl, true, None, None, Some(hit));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    // 2. Check Pane File List bodies (subfolder row first, then pane current folder)
    for (p_idx, pl) in layout.panes.iter().enumerate() {
        if !pl.list_body.contains(mx, my) {
            continue;
        }
        let tab = state.panes[p_idx].active();
        if let Some(row) = hit_test_list_item(pl, tab, mx, my) {
            if let Some(entry) = tab.entry_at_visible(row) {
                if entry.is_dir() && !tab.is_archive_view {
                    let dst = entry.full_path(&tab.path);
                    let is_copy = calc_copy(&dst);
                    if is_valid_folder_drop(sources, &dst, is_copy) {
                        let verb = if is_copy { "Copy" } else { "Move" };
                        let lbl = format!("{} {} item(s) → {}", verb, n, entry.name);
                        return (
                            Some(DropTargetKind::Folder(dst)),
                            lbl,
                            is_copy,
                            Some((p_idx, row)),
                            None,
                            None,
                        );
                    }
                }
            }
        }
        if tab.is_paper_view {
            let lbl = format!("Add {} item(s) → Paper Folder", n);
            return (Some(DropTargetKind::PaperFolder), lbl, true, None, Some(p_idx), None);
        }
        if !tab.is_archive_view && !tab.is_search_tab {
            let dst = &tab.path;
            let is_copy = calc_copy(dst);
            if is_valid_folder_drop(sources, dst, is_copy) {
                let verb = if is_copy { "Copy" } else { "Move" };
                let lbl = format!("{} {} item(s) → {}", verb, n, short_folder_name(dst));
                return (
                    Some(DropTargetKind::Folder(dst.clone())),
                    lbl,
                    is_copy,
                    None,
                    Some(p_idx),
                    None,
                );
            }
        }
    }

    (None, format!("Drag {} item(s)...", n), false, None, None, None)
}

fn open_terminal_at(dir: PathBuf, shell: crate::config::TerminalShell) {
    std::thread::spawn(move || {
        match shell {
            crate::config::TerminalShell::Cmd => {
                let _ = std::process::Command::new("cmd.exe")
                    .arg("/K")
                    .arg("cd")
                    .arg("/D")
                    .arg(&dir)
                    .spawn();
            }
            crate::config::TerminalShell::PowerShell => {
                let _ = std::process::Command::new("powershell.exe")
                    .arg("-NoExit")
                    .arg("-Command")
                    .arg(format!("Set-Location -LiteralPath '{}'", dir.display()))
                    .spawn();
            }
        }
    });
}

fn hit_test_target(layout: &UiLayout, state: &AppState, mx: f32, my: f32) -> Option<UiTarget> {
    if state.focus == InputFocus::ConflictModal {
        for &(rect, id, _) in &layout.conflict_btns {
            if rect.contains(mx, my) {
                return Some(UiTarget::ConflictBtn(id));
            }
        }
        return None;
    }
    if state.focus == InputFocus::BatchRenameModal {
        for &(rect, fi, _) in &layout.batch_rename_fields {
            if rect.contains(mx, my) {
                return Some(UiTarget::BatchRenameField(fi));
            }
        }
        for &(rect, id, _) in &layout.batch_rename_btns {
            if rect.contains(mx, my) {
                return Some(UiTarget::BatchRenameBtn(id));
            }
        }
        return None;
    }
    if state.focus == InputFocus::SettingsModal {
        for &(rect, stab, _) in &layout.settings_tabs {
            if rect.contains(mx, my) {
                return Some(UiTarget::SettingsTab(stab));
            }
        }
        for &(rect, ti) in &layout.settings_del_btns {
            if rect.contains(mx, my) {
                return Some(UiTarget::SettingsDeleteTool(ti));
            }
        }
        if let Some(add_r) = layout.settings_add_tool_btn {
            if add_r.contains(mx, my) {
                return Some(UiTarget::SettingsAddTool);
            }
        }
        if let Some(toml_r) = layout.settings_open_toml_btn {
            if toml_r.contains(mx, my) {
                return Some(UiTarget::SettingsOpenToml);
            }
        }
        for (rect, key, _, _, _) in &layout.settings_rows {
            if rect.contains(mx, my) {
                return Some(UiTarget::SettingsRow(key.clone()));
            }
        }
        return None;
    }
    if state.focus == InputFocus::QuickJumpModal {
        for (idx, (rect, _, _)) in layout.quick_jump_rows.iter().enumerate() {
            if rect.contains(mx, my) {
                return Some(UiTarget::QuickJumpRow(idx));
            }
        }
        return None;
    }
    if state.focus == InputFocus::CommandPalette {
        for (idx, &(rect, _, _)) in layout.palette_rows.iter().enumerate() {
            if rect.contains(mx, my) {
                return Some(UiTarget::PaletteRow(idx));
            }
        }
        return None;
    }
    if let Some(tr) = layout.tree_panel {
        if my >= tr.y && my <= tr.y + tr.h && (mx - (tr.x + tr.w)).abs() <= 5.0 {
            return Some(UiTarget::TreeSplitter);
        }
    }
    if let Some(pr) = layout.preview_panel {
        if my >= pr.y && my <= pr.y + pr.h && (mx - pr.x).abs() <= 5.0 {
            return Some(UiTarget::PreviewSplitter);
        }
    }
    for &(rect, id, _) in &layout.toolbar_buttons {
        if rect.contains(mx, my) {
            return Some(UiTarget::ToolbarBtn(id));
        }
    }
    if state.focus != InputFocus::AddressBar {
        for (bi, (rect, _, _)) in layout.breadcrumbs.iter().enumerate() {
            if rect.contains(mx, my) {
                return Some(UiTarget::Breadcrumb(bi));
            }
        }
    }
    for &(rect, mode, _) in &layout.left_mode_tabs {
        if rect.contains(mx, my) {
            return Some(UiTarget::LeftModeTab(mode));
        }
    }
    if let Some(add_r) = layout.quick_access_add_btn {
        if add_r.contains(mx, my) {
            return Some(UiTarget::QuickAccessAdd);
        }
    }
    if let Some(net_r) = layout.network_add_btn {
        if net_r.contains(mx, my) {
            return Some(UiTarget::NetworkAdd);
        }
    }
    for (idx, item) in layout.left_items.iter().enumerate() {
        if let (Some(tog_r), Some(ep)) = (item.toggle_rect, &item.expand_path) {
            if tog_r.contains(mx, my) {
                return Some(UiTarget::LeftTreeToggle(ep.clone()));
            }
        }
        if item.rect.contains(mx, my) {
            return Some(UiTarget::LeftItem(idx));
        }
    }
    // Non-modal floating progress card buttons (checked BEFORE file list beneath it!)
    if let Some(card) = layout.progress_card {
        if card.contains(mx, my) {
            if let Some(cr) = layout.progress_card_cancel_btn {
                if cr.contains(mx, my) {
                    return Some(UiTarget::StatusCancelOp);
                }
            }
            if let Some(pr) = layout.progress_card_pause_btn {
                if pr.contains(mx, my) {
                    return Some(UiTarget::StatusPauseOp);
                }
            }
            if let Some(mr) = layout.progress_card_min_btn {
                if mr.contains(mx, my) {
                    return Some(UiTarget::ProgressCardToggle);
                }
            }
            return None;
        }
    }
    if let Some(cr) = layout.status_cancel_btn {
        if cr.contains(mx, my) {
            return Some(UiTarget::StatusCancelOp);
        }
    }
    if let Some(pr) = layout.status_pause_btn {
        if pr.contains(mx, my) {
            return Some(UiTarget::StatusPauseOp);
        }
    }
    if let Some(tr) = layout.status_toggle_btn {
        if tr.contains(mx, my) {
            return Some(UiTarget::ProgressCardToggle);
        }
    }
    for (p_idx, pl) in layout.panes.iter().enumerate() {
        if pl.tab_bar.contains(mx, my) {
            let count = state.panes[p_idx].tabs.len();
            let tw = 164.0f32
                .min((pl.tab_bar.w - 48.0) / count.max(1) as f32)
                .max(76.0);
            let tabs_start = pl.tab_bar.x + 8.0;
            let tabs_end = tabs_start + count as f32 * (tw + 4.0);
            if mx >= tabs_end && mx <= tabs_end + 26.0 {
                return Some(UiTarget::PaneNewTab(p_idx));
            }
            let rel_x = mx - tabs_start;
            if rel_x >= 0.0 {
                let ti = (rel_x / (tw + 4.0)).floor() as usize;
                let within_tab = rel_x - ti as f32 * (tw + 4.0);
                if ti < count && within_tab <= tw {
                    let is_locked = state.panes[p_idx].tabs[ti].locked;
                    if count > 1 && !is_locked && within_tab >= tw - 22.0 && within_tab <= tw - 3.0 {
                        return Some(UiTarget::PaneTabClose(p_idx, ti));
                    }
                    return Some(UiTarget::PaneTab(p_idx, ti));
                }
            }
        }
        if pl.col_header.contains(mx, my) {
            let col_specs: [(usize, f32, bool); 6] = [
                (0, state.config.col_widths[0], state.config.visible_cols[0]),
                (1, state.config.col_widths[1], state.config.visible_cols[1]),
                (2, state.config.col_widths[2], state.config.visible_cols[2]),
                (5, state.config.col_age_width, state.config.col_age_visible),
                (3, state.config.col_widths[3], state.config.visible_cols[3]),
                (4, state.config.col_widths[4], state.config.visible_cols[4]),
            ];
            let mut cx = pl.col_header.x;
            for (ci, cw, vis) in col_specs {
                if !vis {
                    continue;
                }
                if (mx - (cx + cw)).abs() <= 5.0 {
                    return Some(UiTarget::ColResize(p_idx, ci));
                }
                if mx >= cx && mx < cx + cw {
                    return Some(UiTarget::ColHeader(p_idx, ci));
                }
                cx += cw;
            }
        }
    }
    None
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_CTLCOLORSTATIC => {
            let hdc = HDC(wparam.0 as *mut _);
            let ctrl = HWND(lparam.0 as *mut _);
            let res = RUNTIME.with(|rt| {
                let guard = rt.borrow();
                let r = guard.as_ref()?;
                let dark = r.state.config.theme_mode == ThemeMode::Dark;
                let is_qp = ctrl == r.quick_peek_edit;
                unsafe {
                    if dark {
                        SetTextColor(hdc, COLORREF(0x00F4_EEEC)); // #ECEEF4
                        if is_qp {
                            SetBkColor(hdc, COLORREF(0x0022_1C1A)); // #1A1C22
                            Some(LRESULT(r.brush_surface_dark.0 as isize))
                        } else {
                            SetBkColor(hdc, COLORREF(0x001B_1614)); // #14161B
                            Some(LRESULT(r.brush_panel_dark.0 as isize))
                        }
                    } else {
                        SetTextColor(hdc, COLORREF(0x0027_1811)); // #111827
                        if is_qp {
                            SetBkColor(hdc, COLORREF(0x00FF_FFFF)); // #FFFFFF
                            Some(LRESULT(r.brush_surface_light.0 as isize))
                        } else {
                            SetBkColor(hdc, COLORREF(0x00F8_F3F1)); // #F1F3F8
                            Some(LRESULT(r.brush_panel_light.0 as isize))
                        }
                    }
                }
            });
            res.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
        }
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wparam.0 as *mut _);
            let res = RUNTIME.with(|rt| {
                let guard = rt.borrow();
                let r = guard.as_ref()?;
                let dark = r.state.config.theme_mode == ThemeMode::Dark;
                unsafe {
                    if dark {
                        SetTextColor(hdc, COLORREF(0x00F4_EEEC));
                        SetBkColor(hdc, COLORREF(0x0015_110F));
                        Some(LRESULT(r.brush_dark.0 as isize))
                    } else {
                        SetTextColor(hdc, COLORREF(0x0027_1811));
                        SetBkColor(hdc, COLORREF(0x00FF_FFFF));
                        Some(LRESULT(r.brush_light.0 as isize))
                    }
                }
            });
            res.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
        }
        WM_SETCURSOR => {
            let target_hwnd = HWND(wparam.0 as *mut _);
            let hit_code = (lparam.0 & 0xFFFF) as u32;
            if hit_code == HTCLIENT {
                let is_resize = RUNTIME.with(|rt| {
                    rt.borrow().as_ref().is_some_and(|r| {
                        r.state.resizing_col.is_some()
                            || r.state.resizing_panel.is_some()
                            || (target_hwnd == hwnd
                                && matches!(
                                    r.state.hover_target,
                                    Some(
                                        UiTarget::ColResize(_, _)
                                            | UiTarget::TreeSplitter
                                            | UiTarget::PreviewSplitter
                                    )
                                ))
                    })
                });
                if is_resize {
                    unsafe {
                        if let Ok(cur) = LoadCursorW(None, IDC_SIZEWE) {
                            SetCursor(cur);
                            return LRESULT(1);
                        }
                    }
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_SIZE => {
            let w = (lparam.0 & 0xFFFF) as u32;
            let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
            RUNTIME.with(|rt| {
                if let Some(ref mut r) = *rt.borrow_mut() {
                    r.renderer.resize(w, h);
                }
            });
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let mut client = RECT::default();
            unsafe {
                let _ = BeginPaint(hwnd, &mut ps);
                let _ = GetClientRect(hwnd, &mut client);
            }
            let mut overlay_rects = RenderOverlayRects::default();
            RUNTIME.with(|rt| {
                if let Some(ref mut r) = *rt.borrow_mut() {
                    overlay_rects = r.renderer.render(hwnd, client, &r.state);
                }
            });
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            sync_preview_edits(overlay_rects);
            LRESULT(0)
        }
        WM_PREVIEW_READY => {
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_SCAN_COMPLETE | WM_COPY_PROGRESS | WM_SEARCH_RESULT => {
            let mut need_paint = false;
            RUNTIME.with(|rt| {
                if let Some(ref mut r) = *rt.borrow_mut() {
                    need_paint = r.state.drain_worker_events();
                }
            });
            if need_paint {
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_DIR_CHANGED => {
            let pane_idx = (wparam.0).min(1);
            RUNTIME.with(|rt| {
                if let Some(ref mut r) = *rt.borrow_mut() {
                    r.state.refresh_pane(pane_idx);
                }
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            let mut pt = POINT {
                x: (lparam.0 & 0xFFFF) as i16 as i32,
                y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            let mut client = RECT::default();
            unsafe {
                let _ = ScreenToClient(hwnd, &mut pt);
                let _ = GetClientRect(hwnd, &mut client);
            }
            let (mx, my) = (pt.x as f32, pt.y as f32);
            RUNTIME.with(|rt| {
                if let Some(ref mut r) = *rt.borrow_mut() {
                    if r.state.quick_peek {
                        r.state.quick_peek_scroll = (r.state.quick_peek_scroll - delta * 60.0).max(0.0);
                        return;
                    }
                    let layout = compute_layout(
                        (client.right - client.left) as f32,
                        (client.bottom - client.top) as f32,
                        &r.state,
                    );
                    let p_idx = layout
                        .panes
                        .iter()
                        .position(|pl| pl.bounds.contains(mx, my))
                        .unwrap_or_else(|| r.state.active_pane.min(layout.panes.len() - 1));
                    let list_h = layout.panes[p_idx].list_body.h;
                    let tab = r.state.panes[p_idx].active_mut();
                    let max_scroll = ((tab.visible_indices.len() as f32 + 1.0) * ROW_H - list_h).max(0.0);
                    tab.scroll_y = (tab.scroll_y - delta * ROW_H * 3.0).clamp(0.0, max_scroll);
                }
            });
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (mx, my) = get_xy(lparam);
            let mut client = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut client);
            }
            let cw = (client.right - client.left) as f32;
            let ch = (client.bottom - client.top) as f32;
            let ctrl = is_key_down(VK_CONTROL.0);
            let shift = is_key_down(VK_SHIFT.0);
            let mut changed = false;
            let mut need_capture = false;
            let mut ole_drag_paths: Option<Vec<PathBuf>> = None;

            RUNTIME.with(|rt| {
                if let Some(ref mut r) = *rt.borrow_mut() {
                    r.state.mouse_pos = (mx, my);
                    // Active column resize drag (1.16)
                    if let Some((ci, start_x, orig_w)) = r.state.resizing_col {
                        let new_w = (orig_w + (mx - start_x)).clamp(48.0, 900.0);
                        if ci == 5 {
                            r.state.config.col_age_width = new_w;
                        } else if ci < 5 {
                            r.state.config.col_widths[ci] = new_w;
                        }
                        changed = true;
                        return;
                    }
                    // Active left/right panel splitter resize drag
                    if let Some((kind, start_x, orig_w)) = r.state.resizing_panel {
                        match kind {
                            PanelResizeKind::Tree => {
                                r.state.config.tree_width = (orig_w + (mx - start_x)).clamp(150.0, 520.0);
                            }
                            PanelResizeKind::Preview => {
                                r.state.config.preview_width = (orig_w - (mx - start_x)).clamp(180.0, 680.0);
                            }
                        }
                        changed = true;
                        return;
                    }
                    // Active or Armed File Drag & Drop (Single / Multi-select, Internal + OLE Drag-Out!)
                    if r.state.drag.is_some() {
                        let mut start_active = false;
                        if let Some(ref mut d) = r.state.drag {
                            if !d.active && (mx - d.start_x).abs() + (my - d.start_y).abs() >= 6.0 {
                                d.active = true;
                                start_active = true;
                            }
                        }
                        if start_active {
                            need_capture = true;
                        }
                        let is_active = r.state.drag.as_ref().is_some_and(|d| d.active);
                        if is_active {
                            // Pointer left tplorer window -> hand off to native Windows OLE DoDragDrop!
                            if mx < 0.0 || my < 0.0 || mx > cw || my > ch {
                                if let Some(d) = r.state.drag.take() {
                                    ole_drag_paths = Some(d.paths);
                                }
                                changed = true;
                                return;
                            }
                            let layout = compute_layout(cw, ch, &r.state);
                            let paths = r.state.drag.as_ref().unwrap().paths.clone();
                            let (tgt, lbl, is_copy, h_row, h_pane, h_tgt) =
                                resolve_drop_target(&layout, &r.state, &paths, mx, my, ctrl, shift);
                            if let Some(ref mut d) = r.state.drag {
                                d.drop_target = tgt;
                                d.drop_label = lbl;
                                d.drop_is_copy = is_copy;
                                d.drop_highlight_row = h_row;
                                d.drop_highlight_pane = h_pane;
                                d.drop_highlight_target = h_tgt.clone();
                            }
                            r.state.hover_target = h_tgt;
                            changed = true;
                            return;
                        }
                    }
                    // Active Marquee box multi-selection drag (1.19)
                    if let Some((mp, sx, sy, _, _)) = r.state.marquee {
                        r.state.marquee = Some((mp, sx, sy, mx, my));
                        let layout = compute_layout(
                            (client.right - client.left) as f32,
                            (client.bottom - client.top) as f32,
                            &r.state,
                        );
                        if let Some(pl) = layout.panes.get(mp) {
                            let y_min = sy.min(my);
                            let y_max = sy.max(my);
                            let tab = r.state.panes[mp].active_mut();
                            let r_start = ((y_min - pl.list_body.y + tab.scroll_y) / ROW_H).floor().max(0.0) as usize;
                            let r_end = ((y_max - pl.list_body.y + tab.scroll_y) / ROW_H).floor().max(0.0) as usize;
                            let max_len = tab.visible_indices.len();
                            if max_len > 0 && (mx - sx).abs() + (my - sy).abs() > 6.0 {
                                tab.selected.clear();
                                for row in r_start.min(max_len - 1)..=r_end.min(max_len - 1) {
                                    tab.selected.insert(row);
                                }
                            }
                        }
                        changed = true;
                        return;
                    }
                    let layout = compute_layout(
                        (client.right - client.left) as f32,
                        (client.bottom - client.top) as f32,
                        &r.state,
                    );
                    let new_target = hit_test_target(&layout, &r.state, mx, my);
                    if r.state.hover_target != new_target {
                        r.state.hover_target = new_target;
                        changed = true;
                    }

                    let mut new_hover = None;
                    for (p_idx, pl) in layout.panes.iter().enumerate() {
                        if pl.list_body.contains(mx, my) {
                            let tab = r.state.panes[p_idx].active();
                            if let Some(row) = hit_test_list_item(pl, tab, mx, my) {
                                new_hover = Some((p_idx, row));
                            }
                        }
                    }
                    if r.state.hover_row != new_hover {
                        r.state.hover_row = new_hover;
                        changed = true;
                    }
                }
            });
            if need_capture {
                unsafe {
                    let _ = SetCapture(hwnd);
                }
            }
            if let Some(paths) = ole_drag_paths {
                unsafe {
                    let _ = ReleaseCapture();
                }
                invalidate(hwnd);
                if let Some(effect) = start_ole_drag_drop(hwnd, &paths) {
                    if effect == DROPEFFECT_MOVE {
                        RUNTIME.with(|rt| {
                            if let Some(ref mut r) = *rt.borrow_mut() {
                                let ap = r.state.active_pane;
                                r.state.refresh_pane(ap);
                                r.state.status_toast = Some(format!("Moved {} item(s) to external app", paths.len()));
                            }
                        });
                    }
                }
                invalidate(hwnd);
                return LRESULT(0);
            }
            if changed {
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (mx, my) = get_xy(lparam);
            handle_click(hwnd, mx, my, false);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let mut release_cap = false;
            RUNTIME.with(|rt| {
                if let Some(ref mut r) = *rt.borrow_mut() {
                    let save_needed = r.state.resizing_col.is_some() || r.state.resizing_panel.is_some();
                    let mut dirty = r.state.pressed_target.is_some()
                        || save_needed
                        || r.state.marquee.is_some();
                    if let Some(drag) = r.state.drag.take() {
                        dirty = true;
                        if drag.active {
                            release_cap = true;
                            if let Some(target) = drag.drop_target {
                                match target {
                                    DropTargetKind::PaperFolder => {
                                        let added = r.state.paper_folder.add_paths(&drag.paths);
                                        r.state.paper_folder.save(&r.state.data_dir);
                                        r.state.status_toast = Some(format!("Added {} item(s) to Paper Folder", added));
                                    }
                                    DropTargetKind::Folder(dst) => {
                                        let cnt = drag.paths.len();
                                        let kind = if drag.drop_is_copy { OpKind::Copy } else { OpKind::Move };
                                        let verb = if drag.drop_is_copy { "Copying" } else { "Moving" };
                                        r.state.file_ops.enqueue(FileOpCommand {
                                            kind,
                                            sources: drag.paths,
                                            dest_dir: Some(dst.clone()),
                                        });
                                        r.state.status_toast = Some(format!(
                                            "{} {} item(s) → {}",
                                            verb,
                                            cnt,
                                            short_folder_name(&dst)
                                        ));
                                    }
                                }
                            }
                        } else if let Some(row) = drag.deferred_select_row {
                            // Clicked an already-selected item in multi-select and released without dragging -> select only this item
                            let tab = r.state.panes[drag.source_pane].active_mut();
                            tab.selected.clear();
                            tab.selected.insert(row);
                            tab.cursor = row;
                            r.state.update_preview();
                        }
                    }
                    r.state.pressed_target = None;
                    r.state.resizing_col = None;
                    r.state.resizing_panel = None;
                    r.state.marquee = None;
                    if save_needed {
                        r.state.save_session();
                    }
                    if dirty {
                        invalidate(hwnd);
                    }
                }
            });
            if release_cap {
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (mx, my) = get_xy(lparam);
            handle_right_click(hwnd, mx, my);
            LRESULT(0)
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wparam.0 as *mut _);
            let mut pt = POINT::default();
            let mut client = RECT::default();
            unsafe {
                let _ = DragQueryPoint(hdrop, &mut pt);
                let _ = GetClientRect(hwnd, &mut client);
            }
            let paths = extract_hdrop_paths(hdrop);
            unsafe {
                DragFinish(hdrop);
            }
            if !paths.is_empty() {
                let ctrl = is_key_down(VK_CONTROL.0);
                let shift = is_key_down(VK_SHIFT.0);
                RUNTIME.with(|rt| {
                    if let Some(ref mut r) = *rt.borrow_mut() {
                        let layout = compute_layout(
                            (client.right - client.left) as f32,
                            (client.bottom - client.top) as f32,
                            &r.state,
                        );
                        let (tgt, _, is_copy, _, _, _) = resolve_drop_target(
                            &layout,
                            &r.state,
                            &paths,
                            pt.x as f32,
                            pt.y as f32,
                            ctrl,
                            shift,
                        );
                        let count = paths.len();
                        match tgt {
                            Some(DropTargetKind::PaperFolder) => {
                                let added = r.state.paper_folder.add_paths(&paths);
                                r.state.paper_folder.save(&r.state.data_dir);
                                r.state.status_toast = Some(format!("Added {} dropped item(s) to Paper Folder", added));
                            }
                            Some(DropTargetKind::Folder(dst)) => {
                                let kind = if is_copy { OpKind::Copy } else { OpKind::Move };
                                let verb = if is_copy { "Copying" } else { "Moving" };
                                r.state.file_ops.enqueue(FileOpCommand {
                                    kind,
                                    sources: paths,
                                    dest_dir: Some(dst.clone()),
                                });
                                r.state.status_toast = Some(format!(
                                    "{} {} dropped item(s) → {}",
                                    verb,
                                    count,
                                    short_folder_name(&dst)
                                ));
                            }
                            None => {
                                let dst = r.state.active_pane_ref().active().path.clone();
                                r.state.file_ops.enqueue(FileOpCommand {
                                    kind: OpKind::Copy,
                                    sources: paths,
                                    dest_dir: Some(dst),
                                });
                                r.state.status_toast = Some(format!("Dropped {} item(s) -> copying...", count));
                            }
                        }
                    }
                });
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let (mx, my) = get_xy(lparam);
            handle_click(hwnd, mx, my, true);
            LRESULT(0)
        }
        WM_MBUTTONDOWN => {
            let (mx, my) = get_xy(lparam);
            handle_middle_click(hwnd, mx, my);
            LRESULT(0)
        }
        WM_XBUTTONDOWN => {
            // Mouse side buttons: XBUTTON1 (1) = Back, XBUTTON2 (2) = Forward
            let xbtn = ((wparam.0 >> 16) & 0xFFFF) as u16;
            RUNTIME.with(|rt| {
                if let Some(ref mut r) = *rt.borrow_mut() {
                    if !r.state.quick_peek {
                        let ap = r.state.active_pane;
                        if xbtn == 1 {
                            r.state.go_back(ap);
                        } else if xbtn == 2 {
                            r.state.go_forward(ap);
                        }
                    }
                }
            });
            invalidate(hwnd);
            LRESULT(1)
        }
        WM_KEYDOWN => {
            handle_keydown(hwnd, wparam.0 as u16);
            LRESULT(0)
        }
        WM_SYSKEYDOWN => {
            // Alt+D focuses native Win32 Address Bar EDIT with entire path selected!
            let vk = wparam.0 as u16;
            if (vk as u8 as char) == 'D' {
                let path_s = RUNTIME.with(|rt| {
                    rt.borrow()
                        .as_ref()
                        .map(|r| r.state.active_pane_ref().active().path.to_string_lossy().into_owned())
                });
                if let Some(s) = path_s {
                    open_native_address_edit(hwnd, &s, true, InputFocus::AddressBar);
                }
                return LRESULT(0);
            }
            if vk == VK_LEFT.0 || vk == VK_RIGHT.0 || vk == VK_UP.0 {
                RUNTIME.with(|rt| {
                    if let Some(ref mut r) = *rt.borrow_mut() {
                        if r.state.focus == InputFocus::List && !r.state.quick_peek {
                            let ap = r.state.active_pane;
                            if vk == VK_LEFT.0 {
                                r.state.go_back(ap);
                            } else if vk == VK_RIGHT.0 {
                                r.state.go_forward(ap);
                            } else if vk == VK_UP.0 {
                                r.state.go_up(ap);
                            }
                        }
                    }
                });
                invalidate(hwnd);
                return LRESULT(0);
            }
            if vk == VK_RETURN.0 {
                handle_keydown(hwnd, vk);
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam.0 as u32) {
                handle_char(hwnd, ch);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            // Hide window immediately (0ms perceived close!), save session, then destroy cleanly
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            RUNTIME.with(|rt| {
                if let Some(ref mut r) = *rt.borrow_mut() {
                    r.state.file_ops.cancel_current();
                    r.state.save_session();
                }
            });
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn handle_right_click(hwnd: HWND, mx: f32, my: f32) {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }

    // Do not leak right-clicks to the file list while Quick Peek is open
    let is_quick_peek = RUNTIME.with(|rt| rt.borrow().as_ref().is_some_and(|r| r.state.quick_peek));
    if is_quick_peek {
        return;
    }

    // Right-click on a Tab in any pane's Tab Bar (Duplicate / Lock / Close Others / Close)
    let clicked_tab: Option<(usize, usize)> = RUNTIME.with(|rt| {
        let Some(ref r) = *rt.borrow() else {
            return None;
        };
        let layout = compute_layout(
            (client.right - client.left) as f32,
            (client.bottom - client.top) as f32,
            &r.state,
        );
        if let Some(UiTarget::PaneTab(p_idx, ti)) = hit_test_target(&layout, &r.state, mx, my) {
            Some((p_idx, ti))
        } else {
            None
        }
    });
    if let Some((p_idx, ti)) = clicked_tab {
        show_tab_context_menu(hwnd, mx, my, p_idx, ti);
        return;
    }

    // Right-click on Paper Folder items in Left Panel
    let clicked_paper: Option<usize> = RUNTIME.with(|rt| {
        let Some(ref r) = *rt.borrow() else {
            return None;
        };
        if r.state.left_mode != crate::app::LeftPanelMode::Paper {
            return None;
        }
        let layout = compute_layout(
            (client.right - client.left) as f32,
            (client.bottom - client.top) as f32,
            &r.state,
        );
        for (idx, item) in layout.left_items.iter().enumerate() {
            if item.rect.contains(mx, my) {
                return Some(idx);
            }
        }
        None
    });

    if let Some(idx) = clicked_paper {
        show_paper_item_menu(hwnd, mx, my, idx);
        return;
    }

    // Right-click on Quick Access OR Network item in Left Panel (My Computer is fixed & non-removable!)
    let clicked_left_special: Option<(bool, usize, String, bool)> = RUNTIME.with(|rt| {
        let Some(ref r) = *rt.borrow() else {
            return None;
        };
        if r.state.left_mode != crate::app::LeftPanelMode::Tree {
            return None;
        }
        let layout = compute_layout(
            (client.right - client.left) as f32,
            (client.bottom - client.top) as f32,
            &r.state,
        );
        for item in &layout.left_items {
            if item.rect.contains(mx, my) {
                match &item.kind {
                    LeftItemKind::QuickAccess(fav_idx, p) => {
                        return Some((false, *fav_idx, p.clone(), false));
                    }
                    LeftItemKind::NetworkDrive(p) => {
                        return Some((true, 0, p.clone(), true));
                    }
                    LeftItemKind::NetworkCustom(p) => {
                        return Some((true, 0, p.clone(), false));
                    }
                    _ => return None,
                }
            }
        }
        None
    });

    if let Some((is_network, idx, path_str, is_mapped_drive)) = clicked_left_special {
        if is_network {
            show_network_item_menu(hwnd, mx, my, &path_str, is_mapped_drive);
        } else {
            show_quick_access_menu(hwnd, mx, my, idx, &path_str);
        }
        return;
    }

    // Check if right-clicked on ANY pane's Column Header -> show Visible Columns popup menu!
    let clicked_col_header = RUNTIME.with(|rt| {
        let Some(ref r) = *rt.borrow() else {
            return false;
        };
        let layout = compute_layout(
            (client.right - client.left) as f32,
            (client.bottom - client.top) as f32,
            &r.state,
        );
        layout.panes.iter().any(|pl| pl.col_header.contains(mx, my))
    });

    if clicked_col_header {
        show_column_selector_menu(hwnd, mx, my);
        return;
    }

    let target: Option<(PathBuf, bool)> = RUNTIME.with(|rt| {
        let Some(ref mut r) = *rt.borrow_mut() else {
            return None;
        };
        let layout = compute_layout(
            (client.right - client.left) as f32,
            (client.bottom - client.top) as f32,
            &r.state,
        );
        for (p_idx, pl) in layout.panes.iter().enumerate() {
            if pl.list_body.contains(mx, my) {
                r.state.active_pane = p_idx;
                let hit = hit_test_list_item(pl, r.state.panes[p_idx].active(), mx, my);
                let tab = r.state.panes[p_idx].active_mut();
                if let Some(row) = hit {
                    if !tab.selected.contains(&row) {
                        tab.selected.clear();
                        tab.selected.insert(row);
                        tab.cursor = row;
                    }
                    let path = if tab.is_computer_view {
                        tab.visible_indices
                            .get(row)
                            .and_then(|&ri| tab.computer_drives.get(ri))
                            .map(|d| d.root_path.clone())
                    } else {
                        tab.entry_at_visible(row).map(|e| e.full_path(&tab.path))
                    };
                    r.state.update_preview();
                    invalidate(hwnd);
                    return path.map(|p| (p, false));
                } else if tab.is_computer_view {
                    invalidate(hwnd);
                    return None;
                } else {
                    // Right-clicked empty space -> current folder background context menu!
                    let dir = tab.path.clone();
                    invalidate(hwnd);
                    return Some((dir, true));
                }
            }
        }
        None
    });

    if let Some((path, is_bg)) = target {
        let mut pt = POINT {
            x: mx as i32,
            y: my as i32,
        };
        unsafe {
            let _ = ClientToScreen(hwnd, &mut pt);
        }
        let force_full = is_key_down(VK_SHIFT.0) || is_key_down(VK_CONTROL.0);
        let use_fast = !force_full
            && RUNTIME.with(|rt| {
                rt.borrow()
                    .as_ref()
                    .map(|r| r.state.config.context_menu.fast_custom_default)
                    .unwrap_or(true)
            });

        if use_fast {
            let open_full = show_fast_custom_context_menu(hwnd, pt.x, pt.y, &path, is_bg);
            if open_full {
                if is_bg {
                    show_folder_background_context_menu(hwnd, pt.x, pt.y, &path);
                } else {
                    show_shell_context_menu(hwnd, pt.x, pt.y, &path);
                }
            }
        } else if is_bg {
            show_folder_background_context_menu(hwnd, pt.x, pt.y, &path);
        } else {
            show_shell_context_menu(hwnd, pt.x, pt.y, &path);
        }

        RUNTIME.with(|rt| {
            if let Some(ref mut r) = *rt.borrow_mut() {
                let ap = r.state.active_pane;
                r.state.refresh_pane(ap);
            }
        });
        invalidate(hwnd);
    }
}

/// 0ms Zero-DLL Custom Context Menu! Returns `true` if the user clicked "Windows Full Menu...".
fn show_fast_custom_context_menu(
    hwnd: HWND,
    screen_x: i32,
    screen_y: i32,
    target_path: &PathBuf,
    is_bg: bool,
) -> bool {
    let (cm, is_virtual_list) = RUNTIME.with(|rt| {
        rt.borrow()
            .as_ref()
            .map(|r| {
                let tab = r.state.active_pane_ref().active();
                (
                    r.state.config.context_menu.clone(),
                    tab.is_search_tab || tab.is_paper_view || tab.is_branch_view,
                )
            })
            .unwrap_or_else(|| (Default::default(), false))
    });
    let is_dir = target_path.is_dir();

    let cmd_id: i32 = unsafe {
        let Ok(hmenu) = CreatePopupMenu() else {
            return false;
        };
        let mut need_sep = false;

        if is_bg {
            let _ = AppendMenuW(hmenu, MF_STRING, 310, w!("New Folder"));
            let _ = AppendMenuW(hmenu, MF_STRING, 311, w!("New Text File"));
            let _ = AppendMenuW(hmenu, MF_STRING, 312, w!("Refresh (F5)"));
            need_sep = true;
            if cm.show_clipboard {
                let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
                let _ = AppendMenuW(hmenu, MF_STRING, 322, w!("Paste (Ctrl+V)"));
            }
            if cm.show_copy_path {
                let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
                let _ = AppendMenuW(hmenu, MF_STRING, 340, w!("Copy Folder Path"));
                let _ = AppendMenuW(hmenu, MF_STRING, 342, w!("Pin Folder to Quick Access (Ctrl+D)"));
            }
            if cm.show_terminal {
                let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
                let _ = AppendMenuW(hmenu, MF_STRING, 360, w!("Open PowerShell Here"));
            }
            if cm.show_properties {
                let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
                let _ = AppendMenuW(hmenu, MF_STRING, 370, w!("Folder Properties (Alt+Enter)"));
            }
        } else {
            if cm.show_open_newtab {
                let _ = AppendMenuW(hmenu, MF_STRING, 301, w!("Open (Enter)"));
                if is_dir {
                    let _ = AppendMenuW(hmenu, MF_STRING, 302, w!("Open in New Tab"));
                }
                if is_virtual_list {
                    let _ = AppendMenuW(hmenu, MF_STRING, 305, w!("Open Containing Folder"));
                }
                need_sep = true;
            }
            if cm.show_clipboard {
                if need_sep {
                    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
                }
                let _ = AppendMenuW(hmenu, MF_STRING, 320, w!("Cut (Ctrl+X)"));
                let _ = AppendMenuW(hmenu, MF_STRING, 321, w!("Copy (Ctrl+C)"));
                let _ = AppendMenuW(hmenu, MF_STRING, 322, w!("Paste (Ctrl+V)"));
                need_sep = true;
            }
            if cm.show_rename_delete {
                if need_sep {
                    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
                }
                let _ = AppendMenuW(hmenu, MF_STRING, 330, w!("Rename (F2)"));
                let _ = AppendMenuW(hmenu, MF_STRING, 331, w!("Delete to Recycle Bin (Del)"));
                let _ = AppendMenuW(hmenu, MF_STRING, 332, w!("Permanent Delete (Shift+Del)"));
                need_sep = true;
            }
            if cm.show_copy_path {
                if need_sep {
                    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
                }
                let _ = AppendMenuW(hmenu, MF_STRING, 340, w!("Copy Full Path (Ctrl+Shift+C)"));
                let _ = AppendMenuW(hmenu, MF_STRING, 341, w!("Copy File Name"));
                if is_dir {
                    let _ = AppendMenuW(hmenu, MF_STRING, 342, w!("Pin to Quick Access"));
                }
                need_sep = true;
            }
            if cm.show_labels {
                if let Ok(sub) = CreatePopupMenu() {
                    let _ = AppendMenuW(sub, MF_STRING, 351, w!("Red (Ctrl+1)"));
                    let _ = AppendMenuW(sub, MF_STRING, 352, w!("Orange (Ctrl+2)"));
                    let _ = AppendMenuW(sub, MF_STRING, 353, w!("Yellow (Ctrl+3)"));
                    let _ = AppendMenuW(sub, MF_STRING, 354, w!("Green (Ctrl+4)"));
                    let _ = AppendMenuW(sub, MF_STRING, 355, w!("Blue (Ctrl+5)"));
                    let _ = AppendMenuW(sub, MF_STRING, 356, w!("Purple (Ctrl+6)"));
                    let _ = AppendMenuW(sub, MF_SEPARATOR, 0, None);
                    let _ = AppendMenuW(sub, MF_STRING, 350, w!("Clear Label (Ctrl+0)"));
                    if need_sep {
                        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
                    }
                    let _ = AppendMenuW(hmenu, MF_POPUP, sub.0 as usize, w!("Color Label"));
                    need_sep = true;
                }
            }
            if cm.show_power_tools {
                if need_sep {
                    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
                }
                let _ = AppendMenuW(hmenu, MF_STRING, 361, w!("Add to Paper Folder (Ctrl+Shift+P)"));
                if !is_dir {
                    let _ = AppendMenuW(hmenu, MF_STRING, 362, w!("Compute SHA-256 + MD5 (Ctrl+Shift+H)"));
                    let _ = AppendMenuW(hmenu, MF_STRING, 363, w!("Run as Administrator"));
                }
                need_sep = true;
            }
            // Enabled Zero-DLL Custom Tools
            let enabled_tools: Vec<(usize, &crate::config::settings::CustomToolItem)> = cm
                .custom_tools
                .iter()
                .enumerate()
                .filter(|(_, t)| t.enabled)
                .collect();
            if !enabled_tools.is_empty() {
                if need_sep {
                    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
                }
                for (ti, tool) in enabled_tools {
                    let wide = crate::fs::scanner::to_wide_null(&tool.name);
                    let _ = AppendMenuW(hmenu, MF_STRING, 400 + ti, windows::core::PCWSTR(wide.as_ptr()));
                }
                need_sep = true;
            }
            if cm.show_power_tools {
                if need_sep {
                    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
                }
                let _ = AppendMenuW(hmenu, MF_STRING, 364, w!("Batch Rename... (Ctrl+M)"));
                if crate::power::archive::is_zip_archive(target_path) {
                    let _ = AppendMenuW(hmenu, MF_STRING, 365, w!("Extract ZIP Here"));
                }
                let _ = AppendMenuW(hmenu, MF_STRING, 366, w!("Compress to ZIP"));
                need_sep = true;
            }
            if cm.show_terminal {
                if need_sep {
                    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
                }
                let _ = AppendMenuW(hmenu, MF_STRING, 360, w!("Open Terminal Here (Ctrl+~)"));
                need_sep = true;
            }
            if cm.show_properties {
                if need_sep {
                    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
                }
                let _ = AppendMenuW(hmenu, MF_STRING, 370, w!("Properties (Alt+Enter)"));
                need_sep = true;
            }
        }

        if cm.show_more_shell_item {
            if need_sep {
                let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
            }
            let _ = AppendMenuW(hmenu, MF_STRING, 399, w!("Windows Full Menu (Shift/Ctrl+Right-Click)..."));
        }

        let res = TrackPopupMenuEx(
            hmenu,
            (TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD).0,
            screen_x,
            screen_y,
            hwnd,
            None,
        );
        let _ = DestroyMenu(hmenu);
        if res.as_bool() { res.0 } else { 0 }
    };

    if cmd_id == 0 {
        return false;
    }
    if cmd_id == 399 {
        return true;
    }

    // Handle external actions cleanly outside RUNTIME.borrow_mut()
    match cmd_id {
        360 => {
            let dir = if target_path.is_dir() {
                target_path.clone()
            } else {
                target_path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| target_path.clone())
            };
            let shell = RUNTIME.with(|rt| {
                rt.borrow()
                    .as_ref()
                    .map(|r| r.state.config.terminal_shell)
                    .unwrap_or(crate::config::TerminalShell::PowerShell)
            });
            open_terminal_at(dir, shell);
            return false;
        }
        363 => {
            let p = target_path.clone();
            std::thread::spawn(move || {
                crate::shell::run_as_admin(&p);
            });
            return false;
        }
        370 => {
            show_properties_dialog(hwnd, target_path);
            return false;
        }
        400..=499 => {
            let ti = (cmd_id - 400) as usize;
            if let Some(tool) = cm.custom_tools.get(ti) {
                let cmd = tool.command.clone();
                let target_s = target_path.to_string_lossy().into_owned();
                let raw_args = tool.args.clone();
                std::thread::spawn(move || {
                    if raw_args.trim() == "\"%1\"" || raw_args.trim() == "%1" || raw_args.trim().is_empty() {
                        let _ = std::process::Command::new(&cmd).arg(&target_s).spawn();
                    } else {
                        let replaced = raw_args.replace("%1", &target_s);
                        let _ = std::process::Command::new(&cmd).arg(replaced).spawn();
                    }
                });
            }
            return false;
        }
        _ => {}
    }

    RUNTIME.with(|rt| {
        let Some(ref mut r) = *rt.borrow_mut() else {
            return;
        };
        let ap = r.state.active_pane;
        match cmd_id {
            301 => activate_cursor_item(&mut r.state),
            302 => r.state.open_new_tab(ap, target_path.clone()),
            305 => r.state.open_containing_folder(target_path),
            310 => r.state.create_new_folder(),
            311 => r.state.execute_script_command("newfile NewText.txt"),
            312 => r.state.refresh_pane(ap),
            320 => {
                let paths = r.state.panes[ap].active().selected_paths();
                if !paths.is_empty() {
                    copy_files_to_os_clipboard(hwnd, &paths, true);
                    r.state.clipboard = Some(InternalClipboard { is_cut: true, paths });
                    r.state.status_toast = Some("Cut to clipboard".into());
                }
            }
            321 => {
                let paths = r.state.panes[ap].active().selected_paths();
                if !paths.is_empty() {
                    copy_files_to_os_clipboard(hwnd, &paths, false);
                    r.state.clipboard = Some(InternalClipboard { is_cut: false, paths });
                    r.state.status_toast = Some("Copied to clipboard".into());
                }
            }
            322 => {
                let dst = r.state.panes[ap].active().path.clone();
                if let Some((paths, is_cut)) = read_files_from_os_clipboard(hwnd) {
                    r.state.file_ops.enqueue(FileOpCommand {
                        kind: if is_cut { OpKind::Move } else { OpKind::Copy },
                        sources: paths,
                        dest_dir: Some(dst),
                    });
                } else if r.state.clipboard.is_some() {
                    r.state.paste_internal();
                } else if let Some(res) = paste_clipboard_image_or_text_to_dir(hwnd, &dst) {
                    match res {
                        Ok((saved, true)) => {
                            r.state.file_ops.enqueue(FileOpCommand {
                                kind: OpKind::Move,
                                sources: vec![saved],
                                dest_dir: Some(dst),
                            });
                            r.state.status_toast = Some("Uploading pasted clipboard item...".into());
                        }
                        Ok((saved, false)) => {
                            let fname = saved.file_name().and_then(|s| s.to_str()).unwrap_or("file");
                            r.state.status_toast = Some(format!("Saved clipboard -> {}", fname));
                            r.state.refresh_pane(ap);
                        }
                        Err(e) => r.state.status_toast = Some(format!("Clipboard paste error: {}", e)),
                    }
                }
            }
            330 => {
                // Handled outside borrow below via open_native_rename_edit
            }
            331 => {
                let paths = r.state.panes[ap].active().selected_paths();
                if !paths.is_empty() {
                    r.state.file_ops.enqueue(FileOpCommand {
                        kind: OpKind::DeleteRecycle,
                        sources: paths,
                        dest_dir: None,
                    });
                }
            }
            332 => {
                let paths = r.state.panes[ap].active().selected_paths();
                if !paths.is_empty() {
                    r.state.file_ops.enqueue(FileOpCommand {
                        kind: OpKind::DeletePermanent,
                        sources: paths,
                        dest_dir: None,
                    });
                }
            }
            340 => {
                copy_text_to_clipboard(hwnd, &target_path.to_string_lossy());
                r.state.status_toast = Some("Copied full path".into());
            }
            341 => {
                if let Some(name) = target_path.file_name().and_then(|n| n.to_str()) {
                    copy_text_to_clipboard(hwnd, name);
                    r.state.status_toast = Some("Copied file name".into());
                }
            }
            342 => {
                let p = target_path.to_string_lossy().into_owned();
                if !r.state.config.favorites.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
                    r.state.config.favorites.push(p);
                    r.state.save_session();
                    r.state.status_toast = Some("Pinned to Quick Access".into());
                }
            }
            350 => r.state.apply_label_to_selection(LabelColor::None),
            351 => r.state.apply_label_to_selection(LabelColor::Red),
            352 => r.state.apply_label_to_selection(LabelColor::Orange),
            353 => r.state.apply_label_to_selection(LabelColor::Yellow),
            354 => r.state.apply_label_to_selection(LabelColor::Green),
            355 => r.state.apply_label_to_selection(LabelColor::Blue),
            356 => r.state.apply_label_to_selection(LabelColor::Purple),
            361 => r.state.add_selection_to_paper_folder(),
            362 => r.state.compute_selected_sha256(),
            364 => r.state.open_batch_rename_modal(),
            365 => {
                let stem = target_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("extracted");
                let dst = target_path
                    .parent()
                    .unwrap_or_else(|| std::path::Path::new("."))
                    .join(stem);
                match crate::power::archive::extract_zip_archive(target_path, &dst) {
                    Ok(msg) => {
                        r.state.status_toast = Some(msg);
                        r.state.refresh_pane(ap);
                    }
                    Err(e) => r.state.status_toast = Some(format!("Extract failed: {}", e)),
                }
            }
            366 => {
                let paths = r.state.panes[ap].active().selected_paths();
                if !paths.is_empty() {
                    let base_name = if paths.len() == 1 {
                        paths[0].file_stem().and_then(|s| s.to_str()).unwrap_or("archive")
                    } else {
                        "archive"
                    };
                    let out_zip = r.state.panes[ap].active().path.join(format!("{}.zip", base_name));
                    match crate::power::archive::create_zip_archive(&paths, &out_zip) {
                        Ok(msg) => {
                            r.state.status_toast = Some(msg);
                            r.state.refresh_pane(ap);
                        }
                        Err(e) => r.state.status_toast = Some(format!("ZIP failed: {}", e)),
                    }
                }
            }
            _ => {}
        }
    });
    if cmd_id == 330 {
        open_native_rename_edit(hwnd);
    }
    false
}

fn show_tab_context_menu(hwnd: HWND, mx: f32, my: f32, p_idx: usize, tab_idx: usize) {
    let is_locked = RUNTIME.with(|rt| {
        rt.borrow()
            .as_ref()
            .and_then(|r| r.state.panes[p_idx].tabs.get(tab_idx))
            .is_some_and(|t| t.locked)
    });
    let mut pt = POINT { x: mx as i32, y: my as i32 };
    let cmd = unsafe {
        let _ = ClientToScreen(hwnd, &mut pt);
        let Ok(hmenu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(hmenu, MF_STRING, 251, w!("Duplicate Tab"));
        let _ = AppendMenuW(
            hmenu,
            MF_STRING,
            252,
            if is_locked { w!("Unlock Tab") } else { w!("Lock Tab") },
        );
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(hmenu, MF_STRING, 253, w!("Close Other Tabs"));
        let _ = AppendMenuW(hmenu, MF_STRING, 254, w!("Close Tab (Ctrl+W)"));
        let res = TrackPopupMenuEx(hmenu, (TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD).0, pt.x, pt.y, hwnd, None);
        let _ = DestroyMenu(hmenu);
        if res.as_bool() { res.0 } else { 0 }
    };
    RUNTIME.with(|rt| {
        if let Some(ref mut r) = *rt.borrow_mut() {
            match cmd {
                251 => r.state.duplicate_tab(p_idx, tab_idx),
                252 => r.state.toggle_tab_lock(p_idx, tab_idx),
                253 => r.state.close_other_tabs(p_idx, tab_idx),
                254 => r.state.close_tab(p_idx, tab_idx),
                _ => {}
            }
        }
    });
    invalidate(hwnd);
}

fn show_paper_item_menu(hwnd: HWND, mx: f32, my: f32, list_idx: usize) {
    let mut pt = POINT { x: mx as i32, y: my as i32 };
    let is_header_btn = list_idx == 0;
    let cmd = unsafe {
        let _ = ClientToScreen(hwnd, &mut pt);
        let Ok(hmenu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(hmenu, MF_STRING, 241, w!("Open Paper Folder in Tab"));
        if !is_header_btn {
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(hmenu, MF_STRING, 242, w!("Remove from Paper Folder"));
        }
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(hmenu, MF_STRING, 243, w!("Clear All Items"));
        let res = TrackPopupMenuEx(hmenu, (TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD).0, pt.x, pt.y, hwnd, None);
        let _ = DestroyMenu(hmenu);
        if res.as_bool() { res.0 } else { 0 }
    };
    RUNTIME.with(|rt| {
        if let Some(ref mut r) = *rt.borrow_mut() {
            match cmd {
                241 => r.state.open_paper_folder_tab(),
                242 if !is_header_btn => r.state.remove_paper_item_at(list_idx - 1),
                243 => r.state.clear_paper_folder(),
                _ => {}
            }
        }
    });
    invalidate(hwnd);
}

fn show_network_item_menu(
    hwnd: HWND,
    mx: f32,
    my: f32,
    net_path: &str,
    is_mapped_drive: bool,
) {
    let mut pt = POINT {
        x: mx as i32,
        y: my as i32,
    };
    unsafe {
        let _ = ClientToScreen(hwnd, &mut pt);
        let Ok(hmenu) = CreatePopupMenu() else {
            return;
        };
        let _ = AppendMenuW(hmenu, MF_STRING, 221, w!("Open in New Tab"));
        let _ = AppendMenuW(hmenu, MF_STRING, 222, w!("Add Network Path (\\\\server\\share)..."));
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
        if is_mapped_drive {
            let _ = AppendMenuW(hmenu, MF_STRING, 224, w!("Disconnect Network Drive"));
        } else {
            let _ = AppendMenuW(hmenu, MF_STRING, 223, w!("Remove from Network"));
        }

        let cmd = TrackPopupMenuEx(
            hmenu,
            (TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD).0,
            pt.x,
            pt.y,
            hwnd,
            None,
        );
        let _ = DestroyMenu(hmenu);

        if cmd.as_bool() && cmd.0 > 0 {
            match cmd.0 {
                221 => {
                    RUNTIME.with(|rt| {
                        if let Some(ref mut r) = *rt.borrow_mut() {
                            let ap = r.state.active_pane;
                            r.state.open_new_tab(ap, PathBuf::from(net_path));
                        }
                    });
                }
                222 => {
                    RUNTIME.with(|rt| {
                        if let Some(ref mut r) = *rt.borrow_mut() {
                            r.state.focus = InputFocus::AddNetworkPath;
                            r.state.input_buffer = "\\\\".into();
                            r.state.input_select_all = false;
                        }
                    });
                }
                223 => {
                    RUNTIME.with(|rt| {
                        if let Some(ref mut r) = *rt.borrow_mut() {
                            r.state.remove_network_path(net_path);
                        }
                    });
                }
                224 => {
                    let drv_letter = net_path.trim_end_matches('\\').to_string();
                    let _ = std::process::Command::new("net")
                        .args(["use", &drv_letter, "/delete", "/y"])
                        .output();
                    RUNTIME.with(|rt| {
                        if let Some(ref mut r) = *rt.borrow_mut() {
                            r.state.refresh_drive_lists();
                            r.state.status_toast = Some(format!("Disconnected {}", drv_letter));
                        }
                    });
                }
                _ => {}
            }
            invalidate(hwnd);
        }
    }
}

fn show_quick_access_menu(hwnd: HWND, mx: f32, my: f32, fav_idx: usize, fav_path: &str) {
    let mut pt = POINT {
        x: mx as i32,
        y: my as i32,
    };
    unsafe {
        let _ = ClientToScreen(hwnd, &mut pt);
        let Ok(hmenu) = CreatePopupMenu() else {
            return;
        };
        let _ = AppendMenuW(hmenu, MF_STRING, 201, w!("Open in New Tab"));
        let _ = AppendMenuW(hmenu, MF_STRING, 202, w!("Pin Current Folder to Quick Access (Ctrl+D)"));
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(hmenu, MF_STRING, 203, w!("Remove from Quick Access"));

        let cmd = TrackPopupMenuEx(
            hmenu,
            (TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD).0,
            pt.x,
            pt.y,
            hwnd,
            None,
        );
        let _ = DestroyMenu(hmenu);

        if cmd.as_bool() && cmd.0 > 0 {
            RUNTIME.with(|rt| {
                if let Some(ref mut r) = *rt.borrow_mut() {
                    let ap = r.state.active_pane;
                    match cmd.0 {
                        201 => r.state.open_new_tab(ap, PathBuf::from(fav_path)),
                        202 => r.state.pin_current_to_quick_access(),
                        203 => r.state.remove_quick_access_at(fav_idx),
                        _ => {}
                    }
                }
            });
            invalidate(hwnd);
        }
    }
}

fn show_column_selector_menu(hwnd: HWND, mx: f32, my: f32) {
    let (visible, age_vis) = RUNTIME.with(|rt| {
        rt.borrow()
            .as_ref()
            .map(|r| (r.state.config.visible_cols, r.state.config.col_age_visible))
            .unwrap_or(([true; 5], true))
    });

    let mut pt = POINT {
        x: mx as i32,
        y: my as i32,
    };
    unsafe {
        let _ = ClientToScreen(hwnd, &mut pt);
        let Ok(hmenu) = CreatePopupMenu() else {
            return;
        };
        let _ = AppendMenuW(hmenu, MF_STRING | MF_CHECKED | MF_GRAYED, 100, w!("Name"));
        let labels = [
            (101usize, w!("Size"), visible[1]),
            (102, w!("Ext"), visible[2]),
            (105, w!("Age"), age_vis),
            (103, w!("Modified"), visible[3]),
            (104, w!("Created"), visible[4]),
        ];
        for (id, text, checked) in labels {
            let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
            let _ = AppendMenuW(hmenu, flags, id, text);
        }
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(hmenu, MF_STRING, 199, w!("Reset Column Widths"));

        let cmd = TrackPopupMenuEx(
            hmenu,
            (TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD).0,
            pt.x,
            pt.y,
            hwnd,
            None,
        );
        let _ = DestroyMenu(hmenu);

        if cmd.as_bool() && cmd.0 > 0 {
            RUNTIME.with(|rt| {
                if let Some(ref mut r) = *rt.borrow_mut() {
                    match cmd.0 {
                        101..=104 => {
                            let idx = (cmd.0 - 100) as usize;
                            r.state.config.visible_cols[idx] = !r.state.config.visible_cols[idx];
                            r.state.save_session();
                        }
                        105 => {
                            r.state.config.col_age_visible = !r.state.config.col_age_visible;
                            r.state.save_session();
                        }
                        199 => {
                            r.state.config.col_widths = [340.0, 100.0, 90.0, 150.0, 150.0];
                            r.state.config.visible_cols = [true; 5];
                            r.state.config.col_age_width = 76.0;
                            r.state.config.col_age_visible = true;
                            r.state.save_session();
                            r.state.status_toast = Some("Reset column widths & visibility".into());
                        }
                        _ => {}
                    }
                }
            });
            invalidate(hwnd);
        }
    }
}

fn handle_middle_click(hwnd: HWND, mx: f32, my: f32) {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    RUNTIME.with(|rt| {
        if let Some(ref mut r) = *rt.borrow_mut() {
            let layout = compute_layout(
                (client.right - client.left) as f32,
                (client.bottom - client.top) as f32,
                &r.state,
            );
            if let Some(UiTarget::PaneTab(p_idx, ti)) = hit_test_target(&layout, &r.state, mx, my) {
                r.state.close_tab(p_idx, ti);
                invalidate(hwnd);
            }
        }
    });
}

fn handle_click(hwnd: HWND, mx: f32, my: f32, double: bool) {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    let ctrl = is_key_down(VK_CONTROL.0);
    let shift = is_key_down(VK_SHIFT.0);

    let mut open_exe_picker = false;
    let mut open_toml_path: Option<PathBuf> = None;
    let mut open_addr_edit_req: Option<(String, bool, InputFocus)> = None;

    // Return keyboard focus to main window when clicking anywhere on the Direct2D surface
    // (e.g. clicking back on the file list after copying text from the preview panel!)
    unsafe {
        let _ = SetFocus(hwnd);
    }

    RUNTIME.with(|rt| {
        let Some(ref mut r) = *rt.borrow_mut() else {
            return;
        };
        let layout = compute_layout(
            (client.right - client.left) as f32,
            (client.bottom - client.top) as f32,
            &r.state,
        );

        let hit = hit_test_target(&layout, &r.state, mx, my);
        r.state.pressed_target = hit.clone();

        // Intercept ALL clicks while Quick Peek expanded overlay is open (prevents clicking files behind it!)
        if r.state.quick_peek {
            let cw = (client.right - client.left) as f32;
            let ch = (client.bottom - client.top) as f32;
            let mw = (cw * 0.78).clamp(480.0, 960.0);
            let mh = (ch * 0.80).clamp(320.0, 760.0);
            let fx = (cw - mw) * 0.5;
            let fy = (ch - mh) * 0.5;
            let inside = mx >= fx && mx <= fx + mw && my >= fy && my <= fy + mh;
            if !inside {
                r.state.quick_peek = false;
                invalidate(hwnd);
            }
            return;
        }

        // Intercept clicks while Conflict Modal is open
        if r.state.focus == InputFocus::ConflictModal {
            if let Some(UiTarget::ConflictBtn(id)) = hit {
                match id {
                    "apply_all" => r.state.conflict_apply_all = !r.state.conflict_apply_all,
                    "overwrite" => r.state.resolve_pending_conflict(crate::fs::ConflictChoice::Overwrite),
                    "keep" => r.state.resolve_pending_conflict(crate::fs::ConflictChoice::KeepBoth),
                    "skip" => r.state.resolve_pending_conflict(crate::fs::ConflictChoice::Skip),
                    "cancel" => r.state.resolve_pending_conflict(crate::fs::ConflictChoice::Cancel),
                    _ => {}
                }
            }
            invalidate(hwnd);
            return;
        }

        // Intercept clicks while Batch Rename Modal is open
        if r.state.focus == InputFocus::BatchRenameModal {
            if let Some(UiTarget::BatchRenameField(fi)) = hit {
                if let Some(ref mut bm) = r.state.batch_rename_modal {
                    bm.active_field = fi;
                }
            } else if let Some(UiTarget::BatchRenameBtn(id)) = hit {
                if id == "apply" {
                    r.state.apply_batch_rename_modal();
                } else {
                    r.state.batch_rename_modal = None;
                    r.state.focus = InputFocus::List;
                }
            } else if let Some(modal) = layout.batch_rename_modal {
                if !modal.contains(mx, my) {
                    r.state.batch_rename_modal = None;
                    r.state.focus = InputFocus::List;
                }
            }
            invalidate(hwnd);
            return;
        }

        // Intercept clicks while Settings Modal is open
        if r.state.focus == InputFocus::SettingsModal {
            if let Some(UiTarget::SettingsTab(stab)) = hit {
                r.state.settings_tab = stab;
            } else if let Some(UiTarget::SettingsDeleteTool(ti)) = hit {
                if ti < r.state.config.context_menu.custom_tools.len() {
                    let removed = r.state.config.context_menu.custom_tools.remove(ti);
                    r.state.save_session();
                    r.state.status_toast = Some(format!("Removed tool '{}'", removed.name));
                }
            } else if hit == Some(UiTarget::SettingsAddTool) {
                open_exe_picker = true;
            } else if hit == Some(UiTarget::SettingsOpenToml) {
                r.state.save_session();
                open_toml_path = Some(r.state.data_dir.join("tplorer.toml"));
            } else if let Some(UiTarget::SettingsRow(key)) = hit {
                apply_settings_toggle(hwnd, &mut r.state, &key);
            } else if let Some(modal) = layout.settings_modal {
                if !modal.contains(mx, my) {
                    r.state.focus = InputFocus::List;
                    r.state.save_session();
                }
            }
            invalidate(hwnd);
            return;
        }

        // Intercept clicks while Command Palette is open
        if r.state.focus == InputFocus::CommandPalette {
            if let Some(UiTarget::PaletteRow(idx)) = hit {
                if let Some(&(_, cmd_txt, _)) = layout.palette_rows.get(idx) {
                    run_or_prefill_palette_cmd(&mut r.state, cmd_txt);
                }
            } else if let Some(modal) = layout.palette_modal {
                if !modal.contains(mx, my) {
                    r.state.focus = InputFocus::List;
                    r.state.input_buffer.clear();
                }
            }
            invalidate(hwnd);
            return;
        }

        // Intercept clicks while Quick Jump Modal (Ctrl+J) is open
        if r.state.focus == InputFocus::QuickJumpModal {
            if let Some(UiTarget::QuickJumpRow(idx)) = hit {
                if let Some(target_dir) = r.state.quick_jump_results.get(idx).cloned() {
                    let ap = r.state.active_pane;
                    r.state.focus = InputFocus::List;
                    r.state.input_buffer.clear();
                    r.state.navigate_to(ap, target_dir, true);
                }
            } else if let Some(modal) = layout.quick_jump_modal {
                if !modal.contains(mx, my) {
                    r.state.focus = InputFocus::List;
                    r.state.input_buffer.clear();
                }
            }
            invalidate(hwnd);
            return;
        }

        // 1. Unified hit-tested controls (instant tactile press + action!)
        if let Some(tgt) = hit {
            match tgt {
                UiTarget::ToolbarBtn(id) => {
                    let ap = r.state.active_pane;
                    match id {
                        "back" => r.state.go_back(ap),
                        "fwd" => r.state.go_forward(ap),
                        "up" => r.state.go_up(ap),
                        "refresh" => r.state.refresh_pane(ap),
                        "dual" => r.state.toggle_dual_pane(),
                        "compare" => r.state.compare_panes(),
                        "view" => r.state.cycle_view_mode(),
                        "tree" => r.state.config.show_tree = !r.state.config.show_tree,
                        "preview" => {
                            r.state.config.show_preview = !r.state.config.show_preview;
                            r.state.update_preview();
                        }
                        "branch" => r.state.toggle_branch_view(),
                        "jump" => r.state.open_quick_jump(),
                        "hidden" => r.state.toggle_hidden(),
                        "newdir" => r.state.create_new_folder(),
                        "find" => {
                            r.state.focus = InputFocus::SearchBox;
                            r.state.input_buffer.clear();
                        }
                        "rename" => r.state.open_batch_rename_modal(),
                        "sizes" => r.state.calculate_folder_sizes(),
                        "hash" => r.state.compute_selected_sha256(),
                        "cmd" => {
                            r.state.focus = InputFocus::CommandPalette;
                            r.state.input_buffer.clear();
                            r.state.palette_cursor = 0;
                        }
                        "cfg" => {
                            r.state.focus = InputFocus::SettingsModal;
                        }
                        "theme" => {
                            r.state.toggle_theme();
                            apply_dwm_theme(hwnd, r.state.config.theme_mode);
                        }
                        _ => {}
                    }
                    invalidate(hwnd);
                    return;
                }
                UiTarget::LeftModeTab(mode) => {
                    r.state.left_mode = mode;
                    invalidate(hwnd);
                    return;
                }
                UiTarget::LeftTreeToggle(path) => {
                    r.state.toggle_tree_node(&path);
                    invalidate(hwnd);
                    return;
                }
                UiTarget::QuickAccessAdd => {
                    r.state.pin_current_to_quick_access();
                    invalidate(hwnd);
                    return;
                }
                UiTarget::NetworkAdd => {
                    open_addr_edit_req = Some(("\\\\".into(), false, InputFocus::AddNetworkPath));
                    return;
                }
                UiTarget::LeftItem(idx) => {
                    if let Some(item) = layout.left_items.get(idx) {
                        let ap = r.state.active_pane;
                        match &item.action {
                            LeftEntryAction::Navigate(p) => {
                                r.state.navigate_to(ap, PathBuf::from(p), true);
                            }
                            LeftEntryAction::OpenPaperTab => {
                                r.state.open_paper_folder_tab();
                            }
                        }
                    }
                    invalidate(hwnd);
                    return;
                }
                UiTarget::PaneTab(p_idx, ti) => {
                    r.state.switch_tab(p_idx, ti);
                    invalidate(hwnd);
                    return;
                }
                UiTarget::PaneTabClose(p_idx, ti) => {
                    r.state.close_tab(p_idx, ti);
                    invalidate(hwnd);
                    return;
                }
                UiTarget::PaneNewTab(p_idx) => {
                    r.state.active_pane = p_idx;
                    let cur_path = r.state.panes[p_idx].active().path.clone();
                    r.state.open_new_tab(p_idx, cur_path);
                    invalidate(hwnd);
                    return;
                }
                UiTarget::ColHeader(p_idx, ci) => {
                    r.state.active_pane = p_idx;
                    let col = match ci {
                        0 => SortColumn::Name,
                        1 => SortColumn::Size,
                        2 => SortColumn::Extension,
                        5 => SortColumn::Age,
                        3 => SortColumn::Modified,
                        _ => SortColumn::Created,
                    };
                    r.state.set_sort(p_idx, col);
                    invalidate(hwnd);
                    return;
                }
                UiTarget::ColResize(_, ci) => {
                    let orig_w = if ci == 5 {
                        r.state.config.col_age_width
                    } else {
                        r.state.config.col_widths[ci]
                    };
                    r.state.resizing_col = Some((ci, mx, orig_w));
                    invalidate(hwnd);
                    return;
                }
                UiTarget::TreeSplitter => {
                    let orig_w = r.state.config.tree_width;
                    r.state.resizing_panel = Some((PanelResizeKind::Tree, mx, orig_w));
                    invalidate(hwnd);
                    return;
                }
                UiTarget::PreviewSplitter => {
                    let orig_w = r.state.config.preview_width;
                    r.state.resizing_panel = Some((PanelResizeKind::Preview, mx, orig_w));
                    invalidate(hwnd);
                    return;
                }
                UiTarget::Breadcrumb(bi) => {
                    if let Some((_, _, target_path)) = layout.breadcrumbs.get(bi) {
                        let ap = r.state.active_pane;
                        r.state.navigate_to(ap, target_path.clone(), true);
                    }
                    invalidate(hwnd);
                    return;
                }
                UiTarget::StatusPauseOp => {
                    let was_paused = r.state.file_ops.pause_flag.load(Ordering::Relaxed);
                    r.state.file_ops.pause_flag.store(!was_paused, Ordering::SeqCst);
                    r.state.status_toast = Some(if !was_paused {
                        "File operation PAUSED".into()
                    } else {
                        "File operation RESUMED".into()
                    });
                    invalidate(hwnd);
                    return;
                }
                UiTarget::StatusCancelOp => {
                    r.state.file_ops.cancel_current();
                    r.state.status_toast = Some("Cancelling file operation...".into());
                    invalidate(hwnd);
                    return;
                }
                UiTarget::ProgressCardToggle => {
                    r.state.toggle_progress_card();
                    invalidate(hwnd);
                    return;
                }
                UiTarget::PaletteRow(_)
                | UiTarget::QuickJumpRow(_)
                | UiTarget::SettingsTab(_)
                | UiTarget::SettingsRow(_)
                | UiTarget::SettingsDeleteTool(_)
                | UiTarget::SettingsAddTool
                | UiTarget::SettingsOpenToml
                | UiTarget::ConflictBtn(_)
                | UiTarget::BatchRenameField(_)
                | UiTarget::BatchRenameBtn(_) => {}
            }
        }

        // 2. Address bar empty space click -> open native Win32 EDIT with all text selected!
        if layout.address_bar.contains(mx, my) {
            let cur = r.state.active_pane_ref().active().path.to_string_lossy().into_owned();
            open_addr_edit_req = Some((cur, true, InputFocus::AddressBar));
            return;
        }
        if layout.filter_box.contains(mx, my) {
            r.state.focus = InputFocus::FilterBox;
            r.state.input_buffer = r.state.active_pane_ref().active().live_filter.clone();
            invalidate(hwnd);
            return;
        }

        r.state.focus = InputFocus::List;

        // 2.4 Consume clicks on floating progress card body (non-modal: never leaks to files underneath!)
        if let Some(card) = layout.progress_card {
            if card.contains(mx, my) {
                invalidate(hwnd);
                return;
            }
        }

        // 2.5 Status bar click -> Expand/Collapse floating progress card
        if layout.status_bar.contains(mx, my) && r.state.copy_progress.is_some() {
            r.state.toggle_progress_card();
            invalidate(hwnd);
            return;
        }

        // 3. Pane File List body
        for (p_idx, pl) in layout.panes.iter().enumerate() {
            if !pl.bounds.contains(mx, my) {
                continue;
            }
            r.state.active_pane = p_idx;
            if pl.list_body.contains(mx, my) {
                let hit_row = {
                    let tab = r.state.panes[p_idx].active();
                    hit_test_list_item(pl, tab, mx, my)
                };
                if let Some(row) = hit_row {
                    let mut deferred_select_row = None;
                    {
                        let tab = r.state.panes[p_idx].active_mut();
                        if ctrl {
                            if !tab.selected.remove(&row) {
                                tab.selected.insert(row);
                            }
                            tab.cursor = row;
                        } else if shift {
                            let a = tab.cursor.min(row);
                            let b = tab.cursor.max(row);
                            tab.selected.clear();
                            for idx in a..=b {
                                tab.selected.insert(idx);
                            }
                            tab.cursor = row;
                        } else if tab.selected.contains(&row) && tab.selected.len() > 1 && !double {
                            // Keep multi-selection intact so user can drag ALL selected items!
                            // If released without dragging, WM_LBUTTONUP will collapse selection to `row`.
                            tab.cursor = row;
                            deferred_select_row = Some(row);
                        } else {
                            tab.selected.clear();
                            tab.selected.insert(row);
                            tab.cursor = row;
                        }
                    }
                    r.state.update_preview();
                    if double {
                        r.state.drag = None;
                        activate_cursor_item(&mut r.state);
                    } else if !ctrl && !shift {
                        let drag_paths = r.state.panes[p_idx].active().selected_paths();
                        if !drag_paths.is_empty() {
                            r.state.drag = Some(DragState {
                                source_pane: p_idx,
                                start_x: mx,
                                start_y: my,
                                active: false,
                                paths: drag_paths,
                                deferred_select_row,
                                drop_target: None,
                                drop_label: String::new(),
                                drop_is_copy: false,
                                drop_highlight_row: None,
                                drop_highlight_pane: None,
                                drop_highlight_target: None,
                            });
                        }
                    }
                } else {
                    // Clicking empty space clears any single/multi selection!
                    r.state.panes[p_idx].active_mut().selected.clear();
                    r.state.update_preview();
                    r.state.marquee = Some((p_idx, mx, my, mx, my));
                }
                invalidate(hwnd);
                return;
            }
            invalidate(hwnd);
            return;
        }
    });

    if let Some((text, sel_all, mode)) = open_addr_edit_req {
        open_native_address_edit(hwnd, &text, sel_all, mode);
    }
    if open_exe_picker {
        if let Some(exe_path) = pick_executable_dialog(hwnd) {
            let stem = exe_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("App")
                .to_string();
            let name = format!("Open in {}", stem);
            let cmd = exe_path.to_string_lossy().into_owned();
            RUNTIME.with(|rt| {
                if let Some(ref mut r) = *rt.borrow_mut() {
                    r.state.config.context_menu.custom_tools.push(
                        crate::config::settings::CustomToolItem {
                            name: name.clone(),
                            command: cmd,
                            args: "\"%1\"".into(),
                            enabled: true,
                        },
                    );
                    r.state.save_session();
                    r.state.status_toast = Some(format!("Added custom menu: {}", name));
                }
            });
            invalidate(hwnd);
        }
    }
    if let Some(toml_p) = open_toml_path {
        spawn_shell_open(toml_p);
    }
}

fn pick_executable_dialog(hwnd: HWND) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filters = [
            COMDLG_FILTERSPEC {
                pszName: w!("Programs (*.exe;*.bat;*.cmd)"),
                pszSpec: w!("*.exe;*.bat;*.cmd"),
            },
            COMDLG_FILTERSPEC {
                pszName: w!("All Files (*.*)"),
                pszSpec: w!("*.*"),
            },
        ];
        let _ = dialog.SetFileTypes(&filters);
        let _ = dialog.SetTitle(w!("Select Application for Right-Click Menu"));
        dialog.Show(hwnd).ok()?;
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const _));
        path_str.map(PathBuf::from)
    }
}

fn apply_settings_toggle(hwnd: HWND, state: &mut AppState, key: &str) {
    match key {
        "theme" => {
            state.toggle_theme();
            apply_dwm_theme(hwnd, state.config.theme_mode);
        }
        "pane_layout" => state.toggle_dual_pane(),
        "show_tree" => state.config.show_tree = !state.config.show_tree,
        "show_preview" => {
            state.config.show_preview = !state.config.show_preview;
            state.update_preview();
        }
        "preview_images" => {
            state.config.preview_images = !state.config.preview_images;
            state.preview.path = None;
            state.update_preview();
        }
        "preview_pdf" => {
            state.config.preview_pdf = !state.config.preview_pdf;
            state.preview.path = None;
            state.update_preview();
        }
        "preview_media" => {
            state.config.preview_media = !state.config.preview_media;
            state.preview.path = None;
            state.update_preview();
        }
        "preview_rich_docs" => {
            state.config.preview_rich_docs = !state.config.preview_rich_docs;
            state.preview.path = None;
            state.update_preview();
        }
        "preview_text" => {
            state.config.preview_text = !state.config.preview_text;
            state.preview.path = None;
            state.update_preview();
        }
        "preview_hex" => {
            state.config.preview_hex = !state.config.preview_hex;
            state.preview.path = None;
            state.update_preview();
        }
        "show_hidden" => state.toggle_hidden(),
        "show_system" => {
            state.config.show_system = !state.config.show_system;
            let cfg = state.config.clone();
            for p in &mut state.panes {
                p.active_mut().rebuild_visible(&cfg);
            }
        }
        "folders_first" => {
            state.config.folders_first = !state.config.folders_first;
            let cfg = state.config.clone();
            for p in &mut state.panes {
                p.active_mut().rebuild_visible(&cfg);
            }
        }
        "color_filter" => state.color_filter.enabled = !state.color_filter.enabled,
        "terminal_shell" => {
            state.config.terminal_shell = match state.config.terminal_shell {
                crate::config::TerminalShell::Cmd => crate::config::TerminalShell::PowerShell,
                crate::config::TerminalShell::PowerShell => crate::config::TerminalShell::Cmd,
            };
        }
        "rebuild_index" => {
            state.instant_index.trigger_rebuild();
            state.status_toast = Some("Rebuilding built-in Instant Search Index...".into());
        }
        "col_1" => state.config.visible_cols[1] = !state.config.visible_cols[1],
        "col_2" => state.config.visible_cols[2] = !state.config.visible_cols[2],
        "col_age" => state.config.col_age_visible = !state.config.col_age_visible,
        "col_3" => state.config.visible_cols[3] = !state.config.visible_cols[3],
        "col_4" => state.config.visible_cols[4] = !state.config.visible_cols[4],
        "cm_fast" => state.config.context_menu.fast_custom_default = !state.config.context_menu.fast_custom_default,
        "cm_more" => state.config.context_menu.show_more_shell_item = !state.config.context_menu.show_more_shell_item,
        "cm_open" => state.config.context_menu.show_open_newtab = !state.config.context_menu.show_open_newtab,
        "cm_clip" => state.config.context_menu.show_clipboard = !state.config.context_menu.show_clipboard,
        "cm_ren_del" => state.config.context_menu.show_rename_delete = !state.config.context_menu.show_rename_delete,
        "cm_path" => state.config.context_menu.show_copy_path = !state.config.context_menu.show_copy_path,
        "cm_labels" => state.config.context_menu.show_labels = !state.config.context_menu.show_labels,
        "cm_power" => state.config.context_menu.show_power_tools = !state.config.context_menu.show_power_tools,
        "cm_term" => state.config.context_menu.show_terminal = !state.config.context_menu.show_terminal,
        "cm_props" => state.config.context_menu.show_properties = !state.config.context_menu.show_properties,
        other => {
            if let Some(idx_s) = other.strip_prefix("cm_tool_") {
                if let Ok(ti) = idx_s.parse::<usize>() {
                    if let Some(tool) = state.config.context_menu.custom_tools.get_mut(ti) {
                        tool.enabled = !tool.enabled;
                    }
                }
            }
        }
    }
    state.save_session();
}

fn run_or_prefill_palette_cmd(state: &mut AppState, cmd_txt: &str) {
    // Commands containing placeholder `<...>` (like `grep <text>`) pre-fill the verb so the user can type the argument
    if cmd_txt.contains('<') && !cmd_txt.starts_with("rename ") {
        let verb = cmd_txt.split_whitespace().next().unwrap_or(cmd_txt);
        state.input_buffer = format!("{} ", verb);
        state.palette_cursor = 0;
    } else if cmd_txt.starts_with("rename ") || cmd_txt.starts_with("run ") {
        let verb = cmd_txt.split_whitespace().next().unwrap_or(cmd_txt);
        state.input_buffer = format!("{} ", verb);
        state.palette_cursor = 0;
    } else {
        state.focus = InputFocus::List;
        state.input_buffer.clear();
        state.palette_cursor = 0;
        state.execute_script_command(cmd_txt);
    }
}

fn hit_test_list_item(pl: &crate::ui::renderer::PaneLayout, tab: &crate::app::TabState, mx: f32, my: f32) -> Option<usize> {
    let idx = if tab.is_computer_view {
        ((my - pl.list_body.y + tab.scroll_y) / ROW_H).floor().max(0.0) as usize
    } else {
        match tab.view_mode {
            ViewMode::Tiles | ViewMode::Thumbnails => {
                let (cell_w, cell_h) = if tab.view_mode == ViewMode::Tiles {
                    (220.0f32, 52.0f32)
                } else {
                    (116.0f32, 96.0f32)
                };
                let cols = ((pl.list_body.w - 16.0) / cell_w).floor().max(1.0) as usize;
                let gc = ((mx - pl.list_body.x - 6.0) / cell_w).floor().max(0.0) as usize;
                let gr = ((my - pl.list_body.y - 4.0 + tab.scroll_y) / cell_h).floor().max(0.0) as usize;
                if gc >= cols {
                    return None;
                }
                gr * cols + gc
            }
            ViewMode::Details | ViewMode::List => {
                ((my - pl.list_body.y + tab.scroll_y) / ROW_H).floor().max(0.0) as usize
            }
        }
    };
    if idx < tab.visible_indices.len() {
        Some(idx)
    } else {
        None
    }
}

/// Opens a file or folder with its default Windows application on a detached thread
/// so `ShellExecuteW`'s internal COM/message loop never re-enters `wnd_proc` while `RUNTIME` is borrowed.
fn spawn_shell_open(path: PathBuf) {
    std::thread::spawn(move || {
        open_with_default_app(&path);
    });
}

fn activate_cursor_item(state: &mut AppState) {
    let p_idx = state.active_pane;
    let action = {
        let tab = state.panes[p_idx].active();
        if tab.is_archive_view {
            return;
        }
        if tab.is_computer_view {
            tab.visible_indices
                .get(tab.cursor)
                .and_then(|&ri| tab.computer_drives.get(ri))
                .map(|d| (true, d.root_path.clone()))
        } else {
            tab.entry_at_visible(tab.cursor)
                .map(|e| (e.is_dir(), e.full_path(&tab.path)))
        }
    };
    if let Some((is_dir, path)) = action {
        if is_dir {
            state.navigate_to(p_idx, path, true);
        } else if crate::power::archive::is_zip_archive(&path) {
            state.open_zip_archive(p_idx, path);
        } else {
            spawn_shell_open(path);
        }
    }
}

fn handle_keydown(hwnd: HWND, vk: u16) {
    let ctrl = is_key_down(VK_CONTROL.0);
    let shift = is_key_down(VK_SHIFT.0);
    let alt = is_key_down(VK_MENU.0);
    // Deferred external Shell actions run AFTER releasing RUNTIME.borrow_mut() so nested WM_PAINT never panics!
    let mut deferred_open: Option<PathBuf> = None;
    let mut deferred_props: Option<PathBuf> = None;
    let mut deferred_addr_edit: Option<String> = None;
    let mut deferred_rename_edit = false;

    RUNTIME.with(|rt| {
        let Some(ref mut r) = *rt.borrow_mut() else {
            return;
        };

        if r.state.focus == InputFocus::ConflictModal {
            match vk {
                x if x == VK_ESCAPE.0 => r.state.resolve_pending_conflict(crate::fs::ConflictChoice::Cancel),
                x if (x as u8 as char) == 'O' => r.state.resolve_pending_conflict(crate::fs::ConflictChoice::Overwrite),
                x if (x as u8 as char) == 'S' => r.state.resolve_pending_conflict(crate::fs::ConflictChoice::Skip),
                x if (x as u8 as char) == 'K' => r.state.resolve_pending_conflict(crate::fs::ConflictChoice::KeepBoth),
                _ => {}
            }
            invalidate(hwnd);
            return;
        }

        if r.state.focus == InputFocus::BatchRenameModal {
            if vk == VK_ESCAPE.0 {
                r.state.batch_rename_modal = None;
                r.state.focus = InputFocus::List;
            } else if vk == VK_TAB.0 {
                if let Some(ref mut bm) = r.state.batch_rename_modal {
                    bm.active_field = (bm.active_field + 1) % 3;
                }
            } else if vk == VK_RETURN.0 {
                r.state.apply_batch_rename_modal();
            } else if vk == VK_BACK.0 {
                if let Some(ref mut bm) = r.state.batch_rename_modal {
                    match bm.active_field {
                        0 => { bm.pattern.pop(); }
                        1 => { bm.find.pop(); }
                        _ => { bm.replace.pop(); }
                    }
                }
            }
            invalidate(hwnd);
            return;
        }

        if r.state.focus != InputFocus::List {
            if vk == VK_ESCAPE.0 {
                r.state.focus = InputFocus::List;
                r.state.input_buffer.clear();
                r.state.input_select_all = false;
                invalidate(hwnd);
                return;
            }
            if ctrl && (vk as u8 as char) == 'V' {
                if let Some(clip_txt) = read_text_from_clipboard(hwnd) {
                    let clean = clip_txt.lines().next().unwrap_or("").trim().to_string();
                    if r.state.input_select_all {
                        r.state.input_buffer = clean;
                        r.state.input_select_all = false;
                    } else {
                        r.state.input_buffer.push_str(&clean);
                    }
                    if r.state.focus == InputFocus::QuickJumpModal {
                        r.state.quick_jump_cursor = 0;
                        r.state.update_quick_jump_results();
                    }
                    invalidate(hwnd);
                }
                return;
            }
            if ctrl && (vk as u8 as char) == 'A' {
                r.state.input_select_all = true;
                invalidate(hwnd);
                return;
            }
            if r.state.focus == InputFocus::QuickJumpModal {
                let len = r.state.quick_jump_results.len();
                if vk == VK_DOWN.0 && len > 0 {
                    r.state.quick_jump_cursor = (r.state.quick_jump_cursor + 1) % len;
                    invalidate(hwnd);
                    return;
                }
                if vk == VK_UP.0 && len > 0 {
                    r.state.quick_jump_cursor = (r.state.quick_jump_cursor + len - 1) % len;
                    invalidate(hwnd);
                    return;
                }
                if vk == VK_RETURN.0 {
                    let ap = r.state.active_pane;
                    let target = r.state.quick_jump_results
                        .get(r.state.quick_jump_cursor.min(len.saturating_sub(1)))
                        .cloned()
                        .or_else(|| {
                            let s = r.state.input_buffer.trim();
                            if s.is_empty() {
                                return None;
                            }
                            let p = PathBuf::from(s);
                            if crate::fs::is_network_or_unc_path(&p) || p.is_dir() {
                                Some(p)
                            } else {
                                None
                            }
                        });
                    r.state.focus = InputFocus::List;
                    r.state.input_buffer.clear();
                    if let Some(dir) = target {
                        r.state.navigate_to(ap, dir, true);
                    }
                    invalidate(hwnd);
                    return;
                }
            }
            if r.state.focus == InputFocus::CommandPalette {
                let q = r.state.input_buffer.to_lowercase();
                let hints: Vec<&'static str> = crate::power::scripting::COMMAND_HINTS
                    .iter()
                    .copied()
                    .filter(|(c, d)| q.is_empty() || c.to_lowercase().contains(&q) || d.to_lowercase().contains(&q))
                    .take(10)
                    .map(|(c, _)| c)
                    .collect();

                if vk == VK_DOWN.0 && !hints.is_empty() {
                    r.state.palette_cursor = (r.state.palette_cursor + 1) % hints.len();
                    invalidate(hwnd);
                    return;
                }
                if vk == VK_UP.0 && !hints.is_empty() {
                    r.state.palette_cursor = (r.state.palette_cursor + hints.len() - 1) % hints.len();
                    invalidate(hwnd);
                    return;
                }
                if vk == VK_TAB.0 && !hints.is_empty() {
                    let chosen = hints[r.state.palette_cursor.min(hints.len() - 1)];
                    r.state.input_buffer = chosen.split_whitespace().next().unwrap_or(chosen).to_string() + " ";
                    r.state.palette_cursor = 0;
                    invalidate(hwnd);
                    return;
                }
                if vk == VK_RETURN.0 {
                    let typed = r.state.input_buffer.trim().to_string();
                    if typed.contains(' ') || crate::power::scripting::parse_command(&typed).is_some_and(|c| !matches!(c, crate::power::scripting::ScriptCmd::Unknown(_))) {
                        r.state.focus = InputFocus::List;
                        r.state.input_buffer.clear();
                        r.state.execute_script_command(&typed);
                    } else if let Some(&chosen) = hints.get(r.state.palette_cursor.min(hints.len().saturating_sub(1))) {
                        run_or_prefill_palette_cmd(&mut r.state, chosen);
                    } else {
                        r.state.focus = InputFocus::List;
                        r.state.input_buffer.clear();
                    }
                    invalidate(hwnd);
                    return;
                }
            }
            if vk == VK_RETURN.0 {
                let buf = r.state.input_buffer.clone();
                match r.state.focus {
                    InputFocus::AddressBar => {
                        let ap = r.state.active_pane;
                        let trimmed = buf.trim();
                        // XYplorer-style `?` instant search right in the Address Bar (2.17)!
                        if let Some(q) = trimmed.strip_prefix('?') {
                            if !q.trim().is_empty() {
                                r.state.start_find_in_new_tab(q.trim().to_string());
                            }
                        } else {
                            r.state.navigate_to(ap, PathBuf::from(trimmed), true);
                        }
                    }
                    InputFocus::FilterBox => {
                        let cfg = r.state.config.clone();
                        let tab = r.state.active_pane_mut().active_mut();
                        tab.live_filter = buf;
                        tab.rebuild_visible(&cfg);
                    }
                    InputFocus::SearchBox => {
                        let q = buf.trim();
                        if let Some(content_q) = q.strip_prefix(':') {
                            if !content_q.trim().is_empty() {
                                r.state.run_content_search(content_q.trim().to_string());
                            }
                        } else if !q.is_empty() {
                            r.state.start_find_in_new_tab(q.to_string());
                        }
                    }
                    InputFocus::RenameInline => {
                        r.state.commit_rename(&buf);
                    }
                    InputFocus::AddNetworkPath => {
                        r.state.add_network_path(&buf);
                    }
                    InputFocus::CommandPalette => {
                        r.state.execute_script_command(&buf);
                    }
                    InputFocus::SettingsModal
                    | InputFocus::ConflictModal
                    | InputFocus::BatchRenameModal
                    | InputFocus::QuickJumpModal
                    | InputFocus::List => {}
                }
                r.state.focus = InputFocus::List;
                r.state.input_buffer.clear();
                r.state.input_select_all = false;
                invalidate(hwnd);
                return;
            }
            if vk == VK_BACK.0 || vk == VK_DELETE.0 {
                if r.state.input_select_all {
                    r.state.input_buffer.clear();
                    r.state.input_select_all = false;
                } else {
                    r.state.input_buffer.pop();
                }
                if r.state.focus == InputFocus::CommandPalette {
                    r.state.palette_cursor = 0;
                }
                if r.state.focus == InputFocus::QuickJumpModal {
                    r.state.quick_jump_cursor = 0;
                    r.state.update_quick_jump_results();
                }
                if r.state.focus == InputFocus::FilterBox {
                    let cfg = r.state.config.clone();
                    let buf = r.state.input_buffer.clone();
                    let tab = r.state.active_pane_mut().active_mut();
                    tab.live_filter = buf;
                    tab.rebuild_visible(&cfg);
                }
                invalidate(hwnd);
                return;
            }
            return;
        }

        let ap = r.state.active_pane;

        if alt && vk == VK_RETURN.0 {
            if let Some(p) = r.state.panes[ap].active().selected_paths().first() {
                deferred_props = Some(p.clone());
            }
            return;
        }

        if ctrl && vk == 0xC0 {
            // Ctrl+~ (Backquote): Open configured Terminal Shell (CMD or PowerShell)!
            let dir = r.state.panes[ap].active().path.clone();
            let shell = r.state.config.terminal_shell;
            open_terminal_at(dir, shell);
            return;
        }

        if ctrl && vk == VK_TAB.0 {
            r.state.cycle_tab(ap, if shift { -1 } else { 1 });
            invalidate(hwnd);
            return;
        }

        if ctrl {
            match vk as u8 as char {
                '0' => r.state.apply_label_to_selection(LabelColor::None),
                '1' => r.state.apply_label_to_selection(LabelColor::Red),
                '2' => r.state.apply_label_to_selection(LabelColor::Orange),
                '3' => r.state.apply_label_to_selection(LabelColor::Yellow),
                '4' => r.state.apply_label_to_selection(LabelColor::Green),
                '5' => r.state.apply_label_to_selection(LabelColor::Blue),
                '6' => r.state.apply_label_to_selection(LabelColor::Purple),
                'B' => r.state.toggle_branch_view(),
                'D' => {
                    if shift {
                        r.state.run_duplicate_finder();
                    } else {
                        r.state.pin_current_to_quick_access();
                    }
                }
                'J' => r.state.open_quick_jump(),
                'K' => {
                    r.state.focus = InputFocus::CommandPalette;
                    r.state.input_buffer.clear();
                    r.state.palette_cursor = 0;
                }
                'P' if shift => r.state.add_selection_to_paper_folder(),
                'M' => r.state.open_batch_rename_modal(),
                'T' => {
                    if shift {
                        r.state.reopen_closed_tab();
                    } else {
                        let cur = r.state.panes[ap].active().path.clone();
                        r.state.open_new_tab(ap, cur);
                    }
                }
                'W' => {
                    let ti = r.state.panes[ap].active_tab;
                    r.state.close_tab(ap, ti);
                }
                'L' => {
                    deferred_addr_edit = Some(r.state.panes[ap].active().path.to_string_lossy().into_owned());
                }
                'F' => {
                    if shift {
                        r.state.focus = InputFocus::SearchBox;
                        r.state.input_buffer.clear();
                    } else {
                        r.state.focus = InputFocus::FilterBox;
                        r.state.input_buffer = r.state.panes[ap].active().live_filter.clone();
                    }
                }
                'H' => {
                    if shift {
                        r.state.compute_selected_sha256();
                    } else {
                        r.state.toggle_hidden();
                    }
                }
                'A' => {
                    let tab = r.state.panes[ap].active_mut();
                    tab.selected = (0..tab.visible_indices.len()).collect();
                }
                'C' => {
                    let paths = r.state.panes[ap].active().selected_paths();
                    if shift {
                        let joined = paths
                            .iter()
                            .map(|p| p.to_string_lossy().into_owned())
                            .collect::<Vec<_>>()
                            .join("\r\n");
                        copy_text_to_clipboard(hwnd, &joined);
                        r.state.status_toast = Some("Copied path(s) to clipboard".to_string());
                    } else if !paths.is_empty() {
                        copy_files_to_os_clipboard(hwnd, &paths, false);
                        r.state.clipboard = Some(InternalClipboard { is_cut: false, paths });
                        r.state.status_toast = Some("Copied to OS clipboard (CF_HDROP)".to_string());
                    }
                }
                'X' => {
                    let paths = r.state.panes[ap].active().selected_paths();
                    if !paths.is_empty() {
                        copy_files_to_os_clipboard(hwnd, &paths, true);
                        r.state.clipboard = Some(InternalClipboard { is_cut: true, paths });
                        r.state.status_toast = Some("Cut to OS clipboard (CF_HDROP)".to_string());
                    }
                }
                'V' => {
                    let dst = r.state.panes[ap].active().path.clone();
                    if let Some((paths, is_cut)) = read_files_from_os_clipboard(hwnd) {
                        r.state.file_ops.enqueue(FileOpCommand {
                            kind: if is_cut { OpKind::Move } else { OpKind::Copy },
                            sources: paths,
                            dest_dir: Some(dst),
                        });
                    } else if r.state.clipboard.is_some() {
                        r.state.paste_internal();
                    } else if let Some(res) = paste_clipboard_image_or_text_to_dir(hwnd, &dst) {
                        match res {
                            Ok((saved, true)) => {
                                r.state.file_ops.enqueue(FileOpCommand {
                                    kind: OpKind::Move,
                                    sources: vec![saved],
                                    dest_dir: Some(dst),
                                });
                                r.state.status_toast = Some("Uploading pasted clipboard item...".into());
                            }
                            Ok((saved, false)) => {
                                let fname = saved.file_name().and_then(|s| s.to_str()).unwrap_or("clipboard");
                                r.state.status_toast = Some(format!("Saved clipboard as {}", fname));
                                r.state.refresh_pane(ap);
                            }
                            Err(e) => r.state.status_toast = Some(e),
                        }
                    }
                }
                'Z' => match r.state.undo.undo() {
                    Ok(Some(msg)) => {
                        r.state.status_toast = Some(msg);
                        r.state.refresh_pane(ap);
                    }
                    Err(e) => r.state.status_toast = Some(e),
                    _ => {}
                },
                'Y' => match r.state.undo.redo() {
                    Ok(Some(msg)) => {
                        r.state.status_toast = Some(msg);
                        r.state.refresh_pane(ap);
                    }
                    Err(e) => r.state.status_toast = Some(e),
                    _ => {}
                },
                _ => {}
            }
            invalidate(hwnd);
            return;
        }

        match vk {
            x if x == VK_UP.0 => move_cursor(&mut r.state, -1),
            x if x == VK_DOWN.0 => move_cursor(&mut r.state, 1),
            x if x == VK_PRIOR.0 => move_cursor(&mut r.state, -15),
            x if x == VK_NEXT.0 => move_cursor(&mut r.state, 15),
            x if x == VK_HOME.0 => {
                let tab = r.state.panes[ap].active_mut();
                tab.cursor = 0;
                tab.scroll_y = 0.0;
                tab.selected.clear();
                tab.selected.insert(0);
                r.state.update_preview();
            }
            x if x == VK_END.0 => {
                let tab = r.state.panes[ap].active_mut();
                if !tab.visible_indices.is_empty() {
                    let last = tab.visible_indices.len() - 1;
                    tab.cursor = last;
                    tab.scroll_y = (last as f32 * ROW_H - 300.0).max(0.0);
                    tab.selected.clear();
                    tab.selected.insert(last);
                    r.state.update_preview();
                }
            }
            x if x == VK_RETURN.0 => activate_cursor_item(&mut r.state),
            x if x == VK_BACK.0 => r.state.go_up(ap),
            x if x == VK_TAB.0 => {
                if r.state.config.pane_layout != PaneLayoutMode::Single {
                    r.state.active_pane = 1 - r.state.active_pane;
                    r.state.update_preview();
                }
            }
            x if x == VK_F2.0 => {
                deferred_rename_edit = true;
            }
            x if x == VK_F5.0 => {
                if r.state.config.pane_layout != PaneLayoutMode::Single {
                    r.state.copy_or_move_to_other_pane(OpKind::Copy);
                } else {
                    r.state.refresh_pane(ap);
                }
            }
            x if x == VK_F6.0 => {
                if r.state.config.pane_layout != PaneLayoutMode::Single {
                    r.state.copy_or_move_to_other_pane(OpKind::Move);
                }
            }
            x if x == VK_F8.0 => r.state.compare_panes(),
            x if x == VK_F9.0 => {
                r.state.focus = InputFocus::SettingsModal;
            }
            x if x == VK_F10.0 => r.state.toggle_dual_pane(),
            x if x == VK_DELETE.0 => {
                if r.state.panes[ap].active().is_paper_view {
                    r.state.remove_selected_from_paper_folder();
                } else {
                    let paths = r.state.panes[ap].active().selected_paths();
                    if !paths.is_empty() {
                        r.state.file_ops.enqueue(FileOpCommand {
                            kind: if shift {
                                OpKind::DeletePermanent
                            } else {
                                OpKind::DeleteRecycle
                            },
                            sources: paths,
                            dest_dir: None,
                        });
                    }
                }
            }
            x if x == VK_SPACE.0 => {
                r.state.quick_peek = !r.state.quick_peek;
                r.state.quick_peek_scroll = 0.0;
            }
            x if r.state.quick_peek && (x as u8 as char) == 'W' => {
                deferred_open = r.state.prepare_quick_peek_web_view_path();
            }
            x if x == VK_ESCAPE.0 => {
                if r.state.drag.take().is_some() {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                } else if r.state.quick_peek {
                    r.state.quick_peek = false;
                } else {
                    let cfg = r.state.config.clone();
                    let tab = r.state.panes[ap].active_mut();
                    if !tab.live_filter.is_empty() {
                        tab.live_filter.clear();
                        tab.rebuild_visible(&cfg);
                    }
                }
            }
            _ => {}
        }
        invalidate(hwnd);
    });

    if let Some(addr_s) = deferred_addr_edit {
        open_native_address_edit(hwnd, &addr_s, true, InputFocus::AddressBar);
    }
    if deferred_rename_edit {
        open_native_rename_edit(hwnd);
    }
    if let Some(p) = deferred_open {
        spawn_shell_open(p);
    }
    if let Some(p) = deferred_props {
        show_properties_dialog(hwnd, &p);
    }
}

fn move_cursor(state: &mut AppState, delta: isize) {
    let ap = state.active_pane;
    let tab = state.panes[ap].active_mut();
    if tab.visible_indices.is_empty() {
        return;
    }
    let next = (tab.cursor as isize + delta).clamp(0, tab.visible_indices.len() as isize - 1) as usize;
    tab.cursor = next;
    tab.selected.clear();
    tab.selected.insert(next);
    let row_y = next as f32 * ROW_H;
    if row_y < tab.scroll_y {
        tab.scroll_y = row_y;
    } else if row_y > tab.scroll_y + 400.0 {
        tab.scroll_y = (row_y - 400.0).max(0.0);
    }
    state.update_preview();
}

fn handle_char(hwnd: HWND, ch: char) {
    if ch.is_control() {
        return;
    }

    RUNTIME.with(|rt| {
        let Some(ref mut r) = *rt.borrow_mut() else {
            return;
        };
        if r.state.focus == InputFocus::BatchRenameModal {
            if let Some(ref mut bm) = r.state.batch_rename_modal {
                match bm.active_field {
                    0 => bm.pattern.push(ch),
                    1 => bm.find.push(ch),
                    _ => bm.replace.push(ch),
                }
            }
            invalidate(hwnd);
            return;
        }
        if r.state.focus == InputFocus::ConflictModal {
            return;
        }
        if r.state.focus != InputFocus::List {
            if r.state.input_select_all {
                r.state.input_buffer.clear();
                r.state.input_select_all = false;
            }
            r.state.input_buffer.push(ch);
            if r.state.focus == InputFocus::CommandPalette {
                r.state.palette_cursor = 0;
            }
            if r.state.focus == InputFocus::QuickJumpModal {
                r.state.quick_jump_cursor = 0;
                r.state.update_quick_jump_results();
            }
            if r.state.focus == InputFocus::FilterBox {
                let cfg = r.state.config.clone();
                let buf = r.state.input_buffer.clone();
                let tab = r.state.active_pane_mut().active_mut();
                tab.live_filter = buf;
                tab.rebuild_visible(&cfg);
            }
            invalidate(hwnd);
        } else {
            let needle = ch.to_lowercase().to_string();
            let ap = r.state.active_pane;
            let tab = r.state.panes[ap].active_mut();
            let start = (tab.cursor + 1) % tab.visible_indices.len().max(1);
            for offset in 0..tab.visible_indices.len() {
                let idx = (start + offset) % tab.visible_indices.len();
                if let Some(e) = tab.entry_at_visible(idx) {
                    if e.name_lower.starts_with(&needle) {
                        tab.cursor = idx;
                        tab.selected.clear();
                        tab.selected.insert(idx);
                        tab.scroll_y = (idx as f32 * ROW_H - 120.0).max(0.0);
                        r.state.update_preview();
                        invalidate(hwnd);
                        break;
                    }
                }
            }
        }
    });
}
