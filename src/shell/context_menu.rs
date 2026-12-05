use crate::fs::scanner::to_wide_null;
use std::path::Path;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    CMINVOKECOMMANDINFO, CMF_NORMAL, IContextMenu, IShellFolder, SHBindToObject, SHBindToParent,
    SHParseDisplayName,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, SW_SHOWNORMAL, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenuEx,
};
use windows::core::{PCSTR, PCWSTR};

/// Stage 1 (1.28): Displays the authentic native Windows Shell right-click context menu (`IContextMenu`)
/// including all installed shell extensions (7-Zip, VS Code, Git, Properties, Open With, etc.).
pub fn show_shell_context_menu(hwnd: HWND, screen_x: i32, screen_y: i32, path: &Path) -> bool {
    let wide = to_wide_null(&path.to_string_lossy());
    unsafe {
        let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        if SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None).is_err()
            || pidl.is_null()
        {
            return false;
        }

        let mut child_pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        let parent_folder: Result<IShellFolder, _> =
            SHBindToParent(pidl, Some(&mut child_pidl));
        let Ok(folder) = parent_folder else {
            CoTaskMemFree(Some(pidl as *const _));
            return false;
        };

        let child_arr = [child_pidl as *const ITEMIDLIST];
        let cm_res: Result<IContextMenu, _> = folder.GetUIObjectOf(hwnd, &child_arr, None);
        let Ok(cm) = cm_res else {
            CoTaskMemFree(Some(pidl as *const _));
            return false;
        };

        let Ok(hmenu) = CreatePopupMenu() else {
            CoTaskMemFree(Some(pidl as *const _));
            return false;
        };

        if cm.QueryContextMenu(hmenu, 0, 1, 0x7FFF, CMF_NORMAL).is_ok() {
            let cmd = TrackPopupMenuEx(
                hmenu,
                (TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD).0,
                screen_x,
                screen_y,
                hwnd,
                None,
            );
            if cmd.as_bool() && cmd.0 > 0 {
                let id_offset = (cmd.0 as u32).saturating_sub(1);
                let ici = CMINVOKECOMMANDINFO {
                    cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
                    hwnd,
                    lpVerb: PCSTR(id_offset as usize as *const u8),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                let _ = cm.InvokeCommand(&ici);
            }
        }

        let _ = DestroyMenu(hmenu);
        CoTaskMemFree(Some(pidl as *const _));
        true
    }
}

/// Displays the native Windows Shell background context menu for a folder (empty space right-click:
/// New -> Folder/Text Document, Paste, Open in Terminal, Git Bash, Properties, etc.).
pub fn show_folder_background_context_menu(
    hwnd: HWND,
    screen_x: i32,
    screen_y: i32,
    dir_path: &Path,
) -> bool {
    let wide = to_wide_null(&dir_path.to_string_lossy());
    unsafe {
        let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        if SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None).is_err()
            || pidl.is_null()
        {
            return false;
        }

        let folder_res: Result<IShellFolder, _> = SHBindToObject(None, pidl, None);
        let Ok(folder) = folder_res else {
            CoTaskMemFree(Some(pidl as *const _));
            return show_shell_context_menu(hwnd, screen_x, screen_y, dir_path);
        };

        let cm_res: Result<IContextMenu, _> = folder.CreateViewObject(hwnd);
        let Ok(cm) = cm_res else {
            CoTaskMemFree(Some(pidl as *const _));
            return show_shell_context_menu(hwnd, screen_x, screen_y, dir_path);
        };

        let Ok(hmenu) = CreatePopupMenu() else {
            CoTaskMemFree(Some(pidl as *const _));
            return false;
        };

        if cm.QueryContextMenu(hmenu, 0, 1, 0x7FFF, CMF_NORMAL).is_ok() {
            let cmd = TrackPopupMenuEx(
                hmenu,
                (TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD).0,
                screen_x,
                screen_y,
                hwnd,
                None,
            );
            if cmd.as_bool() && cmd.0 > 0 {
                let id_offset = (cmd.0 as u32).saturating_sub(1);
                let ici = CMINVOKECOMMANDINFO {
                    cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
                    hwnd,
                    lpVerb: PCSTR(id_offset as usize as *const u8),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                let _ = cm.InvokeCommand(&ici);
            }
        }

        let _ = DestroyMenu(hmenu);
        CoTaskMemFree(Some(pidl as *const _));
        true
    }
}
