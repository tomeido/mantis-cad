//! Current-user DPAPI only. Store the key outside projects and the Yak install
//! directory. An unreadable identity is never silently replaced.
use crate::storage;
use mantis_chain::Identity;
use std::{
    env, fs,
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    },
};
use zeroize::{Zeroize, Zeroizing};

fn path() -> Result<PathBuf, String> {
    let home = env::var_os("LOCALAPPDATA")
        .filter(|s| !s.is_empty())
        .ok_or("Windows user profile unavailable.")?;
    Ok(PathBuf::from(home)
        .join("MantisCAD")
        .join("Review")
        .join("identity-v1.dpapi"))
}

fn transform(bytes: &mut [u8], protect: bool) -> Result<Zeroizing<Vec<u8>>, String> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().map_err(|_| "Key too large.")?,
        pbData: bytes.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: input is a live mutable byte slice, output is a writable blob,
    // and all optional parameters are omitted. No machine-wide key is requested.
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if ok == 0 || output.pbData.is_null() {
        return Err(format!(
            "Windows could not access the signing key: {}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: on success DPAPI owns a LocalAlloc buffer of cbData bytes.
    // Copy before wiping and freeing it, even on the decrypt path.
    unsafe {
        let slice = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let copy = Zeroizing::new(slice.to_vec());
        slice.zeroize();
        LocalFree(output.pbData.cast());
        Ok(copy)
    }
}

pub fn get() -> Result<Option<Identity>, String> {
    let path = path()?;
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(None);
    }
    let mut protected = storage::read(&path, 64 * 1024)?;
    let bytes = transform(&mut protected, false)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "Invalid identity.")?;
    let (secret, name) = text.split_once('\n').ok_or("Invalid identity.")?;
    Identity::from_secret_hex(name, secret)
        .map(Some)
        .map_err(|_| "Invalid signing key.".into())
}

pub fn install(identity: &Identity) -> Result<(), String> {
    let name = &identity.name;
    if name.trim().is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err("Choose a display name of 1–80 printable characters.".into());
    }
    let path = path()?;
    if path.exists() {
        return Err("A signing identity already exists.".into());
    }
    fs::create_dir_all(path.parent().ok_or("No profile folder.")?).map_err(|e| e.to_string())?;
    let mut key = Zeroizing::new(identity.secret_hex().into_bytes());
    key.push(b'\n');
    key.extend_from_slice(name.as_bytes());
    let protected = transform(&mut key, true)?;
    storage::write(&path, &protected, false)
}
