//! The Claude API key, kept encrypted by Windows (DPAPI) for this user on this PC only.
//! It never goes into config.toml or the log. The file is useless on another PC.

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::core::w;

fn path() -> std::path::PathBuf {
    crate::config::data_dir().join("clave_claude.bin")
}

pub fn has_key() -> bool {
    path().exists()
}

/// Looks like an Anthropic API key.
pub fn plausible(key: &str) -> bool {
    let k = key.trim();
    k.starts_with("sk-ant-") && k.len() >= 40 && !k.contains(char::is_whitespace)
}

pub fn save(key: &str) -> bool {
    let data = key.trim().as_bytes().to_vec();
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if CryptProtectData(
            &input,
            w!("SharkCustom: clave de Claude"),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
        .is_err()
        {
            return false;
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        std::fs::write(path(), bytes).is_ok()
    }
}

pub fn load() -> Option<String> {
    let data = std::fs::read(path()).ok()?;
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
        .ok()?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        String::from_utf8(bytes).ok().filter(|k| !k.is_empty())
    }
}

pub fn clear() {
    let _ = std::fs::remove_file(path());
}
