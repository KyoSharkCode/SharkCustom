//! Keys kept encrypted by Windows (DPAPI) for this user on this PC only: the Claude
//! API key and the password of OBS's WebSocket server. They never go into config.toml
//! or the log. The files are useless on another PC.

pub use crate::settingsmodel::Secret;

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::core::w;

fn path_of(which: Secret) -> std::path::PathBuf {
    crate::config::data_dir().join(match which {
        Secret::Claude => "clave_claude.bin",
        Secret::Obs => "clave_obs.bin",
    })
}

pub fn has(which: Secret) -> bool {
    path_of(which).exists()
}

/// Something that could be the pasted secret.
pub fn plausible_for(which: Secret, text: &str) -> bool {
    match which {
        Secret::Claude => plausible(text),
        Secret::Obs => {
            let t = text.trim();
            (6..=128).contains(&t.len()) && !t.contains(char::is_whitespace)
        }
    }
}

/// Looks like an Anthropic API key.
pub fn plausible(key: &str) -> bool {
    let k = key.trim();
    k.starts_with("sk-ant-") && k.len() >= 40 && !k.contains(char::is_whitespace)
}

pub fn save_to(which: Secret, key: &str) -> bool {
    let data = key.trim().as_bytes().to_vec();
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if CryptProtectData(
            &input,
            w!("SharkCustom"),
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
        std::fs::write(path_of(which), bytes).is_ok()
    }
}

pub fn load() -> Option<String> {
    load_from(Secret::Claude)
}

pub fn load_from(which: Secret) -> Option<String> {
    let data = std::fs::read(path_of(which)).ok()?;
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

pub fn clear(which: Secret) {
    let _ = std::fs::remove_file(path_of(which));
}
