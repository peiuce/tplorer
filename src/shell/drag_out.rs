use crate::fs::scanner::to_wide_null;
use std::ffi::c_void;
use std::path::PathBuf;
use windows::Win32::Foundation::{
    BOOL, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, E_NOINTERFACE, HWND,
    S_OK,
};
use windows::Win32::System::Com::{CoTaskMemFree, IDataObject};
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE, DoDragDrop,
    IDropSource, IDropSource_Vtbl,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{IShellFolder, SHBindToParent, SHParseDisplayName};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR};

#[repr(C)]
struct StaticDropSource {
    vtbl: *const IDropSource_Vtbl,
}

unsafe impl Sync for StaticDropSource {}

unsafe extern "system" fn ds_query_interface(
    this: *mut c_void,
    iid: *const GUID,
    interface: *mut *mut c_void,
) -> HRESULT {
    unsafe {
        if interface.is_null() || iid.is_null() {
            return E_NOINTERFACE;
        }
        let g = *iid;
        if g == IUnknown::IID || g == IDropSource::IID {
            *interface = this;
            S_OK
        } else {
            *interface = std::ptr::null_mut();
            E_NOINTERFACE
        }
    }
}

unsafe extern "system" fn ds_add_ref(_this: *mut c_void) -> u32 {
    1
}

unsafe extern "system" fn ds_release(_this: *mut c_void) -> u32 {
    1
}

unsafe extern "system" fn ds_query_continue_drag(
    _this: *mut c_void,
    fescapepressed: BOOL,
    grfkeystate: MODIFIERKEYS_FLAGS,
) -> HRESULT {
    if fescapepressed.as_bool() {
        return DRAGDROP_S_CANCEL;
    }
    if (grfkeystate.0 & MK_LBUTTON.0) == 0 {
        return DRAGDROP_S_DROP;
    }
    S_OK
}

unsafe extern "system" fn ds_give_feedback(_this: *mut c_void, _dweffect: DROPEFFECT) -> HRESULT {
    DRAGDROP_S_USEDEFAULTCURSORS
}

static DROP_SOURCE_VTBL: IDropSource_Vtbl = IDropSource_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: ds_query_interface,
        AddRef: ds_add_ref,
        Release: ds_release,
    },
    QueryContinueDrag: ds_query_continue_drag,
    GiveFeedback: ds_give_feedback,
};

static DROP_SOURCE_SINGLETON: StaticDropSource = StaticDropSource {
    vtbl: &DROP_SOURCE_VTBL,
};

/// Starts a native Windows OLE `DoDragDrop` operation for dragging files out of `tplorer`
/// into Windows Explorer, Desktop, Notepad++, VS Code, browsers, etc.
/// Returns `Some(effect)` if the drop completed, or `None` if cancelled/failed.
pub fn start_ole_drag_drop(hwnd: HWND, paths: &[PathBuf]) -> Option<DROPEFFECT> {
    if paths.is_empty() {
        return None;
    }
    let first_parent = paths[0].parent().map(|p| p.to_path_buf());
    unsafe {
        let mut full_pidls: Vec<*mut ITEMIDLIST> = Vec::with_capacity(paths.len());
        let mut child_pidls: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());
        let mut parent_folder: Option<IShellFolder> = None;

        for p in paths {
            // `IShellFolder::GetUIObjectOf` requires all child PIDLs to belong to the same parent folder.
            if p.parent().map(|pp| pp.to_path_buf()) != first_parent {
                continue;
            }
            let wide = to_wide_null(&p.to_string_lossy());
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            if SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None).is_ok()
                && !pidl.is_null()
            {
                let mut child: *mut ITEMIDLIST = std::ptr::null_mut();
                if let Ok(folder) = SHBindToParent::<IShellFolder>(pidl, Some(&mut child)) {
                    if parent_folder.is_none() {
                        parent_folder = Some(folder);
                    }
                    child_pidls.push(child as *const ITEMIDLIST);
                    full_pidls.push(pidl);
                } else {
                    CoTaskMemFree(Some(pidl as *const _));
                }
            }
        }

        let mut result_effect = None;
        if let Some(folder) = parent_folder {
            if !child_pidls.is_empty() {
                if let Ok(data_obj) = folder.GetUIObjectOf::<_, IDataObject>(hwnd, &child_pidls, None) {
                    let drop_source = IDropSource::from_raw(
                        &DROP_SOURCE_SINGLETON as *const StaticDropSource as *mut c_void,
                    );
                    let mut out_effect = DROPEFFECT_NONE;
                    let hr = DoDragDrop(
                        &data_obj,
                        &drop_source,
                        DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
                        &mut out_effect,
                    );
                    if hr == DRAGDROP_S_DROP {
                        result_effect = Some(out_effect);
                    }
                }
            }
        }

        for pidl in full_pidls {
            CoTaskMemFree(Some(pidl as *const _));
        }
        result_effect
    }
}
