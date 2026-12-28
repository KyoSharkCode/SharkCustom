//! Recent files of an app (the "jump list" Windows keeps for it), read through
//! the shell's public `IApplicationDocumentLists`. Only read when the app's menu
//! is opened.

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::*;
use windows::core::HSTRING;

/// A recent file: what the menu shows and the shell item to open.
pub struct Recent {
    pub name: String,
    item: IShellItem,
}

/// Up to `n` recent files for the app with this AppUserModelID.
pub fn recent(aumid: &str, n: u32) -> Vec<Recent> {
    if aumid.is_empty() {
        return Vec::new();
    }
    unsafe {
        let Ok(lists) = CoCreateInstance::<_, IApplicationDocumentLists>(
            &ApplicationDocumentLists,
            None,
            CLSCTX_INPROC_SERVER,
        ) else {
            return Vec::new();
        };
        if lists.SetAppID(&HSTRING::from(aumid)).is_err() {
            return Vec::new();
        }
        let Ok(arr) = lists.GetList::<IObjectArray>(ADLT_RECENT, n) else {
            return Vec::new();
        };
        let count = arr.GetCount().unwrap_or(0).min(n);
        (0..count)
            .filter_map(|i| {
                let item = arr.GetAt::<IShellItem>(i).ok()?;
                let p = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
                let name = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const _));
                (!name.is_empty()).then_some(Recent { name, item })
            })
            .collect()
    }
}

/// Opens a recent file with its usual program.
pub fn open(r: &Recent) {
    unsafe {
        let Ok(pidl) = SHGetIDListFromObject(&r.item) else {
            return;
        };
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_IDLIST,
            lpIDList: pidl as *mut _,
            nShow: 1,
            ..Default::default()
        };
        if let Err(e) = ShellExecuteExW(&mut info) {
            crate::log!("No pude abrir el archivo reciente: {e}");
        }
        CoTaskMemFree(Some(pidl as *const _));
    }
}

/// The AppUserModelID a window declares, if any.
pub fn window_aumid(h: HWND) -> Option<String> {
    // PKEY_AppUserModel_ID
    const KEY: PROPERTYKEY = PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
        let v = store.GetValue(&KEY).ok()?;
        let s = v.to_string();
        (!s.is_empty()).then_some(s)
    }
}
