//! Reading and writing this user's part of the registry (HKEY_CURRENT_USER).

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::*;
use windows::core::{HSTRING, Result};

pub fn get(key: &str, name: &str) -> Option<String> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut b = vec![0u16; 2048];
    let mut size = (b.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &key,
            &name,
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
            None,
            Some(b.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    let end = b.iter().position(|&c| c == 0)?;
    (r == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&b[..end]))
}

pub fn put(key: &str, name: &str, value: &str) -> Result<()> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let v: Vec<u16> = value.encode_utf16().chain([0]).collect();
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &key,
            &name,
            REG_SZ.0,
            Some(v.as_ptr() as *const _),
            (v.len() * 2) as u32,
        )
        .ok()
    }
}

pub fn put_number(key: &str, name: &str, value: u32) -> Result<()> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &key,
            &name,
            REG_DWORD.0,
            Some(&value as *const u32 as *const _),
            size_of::<u32>() as u32,
        )
        .ok()
    }
}

pub fn delete_value(key: &str, name: &str) -> Result<()> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name) };
    if r == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    r.ok()
}

pub fn delete_tree(key: &str) -> Result<()> {
    let r = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
    if r == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    r.ok()
}

/// Deletes a key only if nothing is left in it.
pub fn delete_empty(key: &str) {
    let key = HSTRING::from(key);
    let mut h = HKEY::default();
    let (mut keys, mut values) = (1u32, 1u32);
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, &key, None, KEY_READ, &mut h).is_err() {
            return;
        }
        let r = RegQueryInfoKeyW(
            h,
            None,
            None,
            None,
            Some(&mut keys),
            None,
            None,
            Some(&mut values),
            None,
            None,
            None,
            None,
        );
        let _ = RegCloseKey(h);
        if r.is_ok() && keys == 0 && values == 0 {
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &key);
        }
    }
}
