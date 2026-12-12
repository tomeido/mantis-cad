//! A single local request per process. Never pass a password or identity on
//! the command line. The web bundle links only the library, never this binary.
mod storage;
#[cfg(windows)]
mod windows_identity;

use mantis_chain::Identity;
use mantis_review::{key_backup, review, Capture, MAX_BYTES};
use serde::Deserialize;
use serde_json::json;
use std::io::{self, Read, Write};
use std::path::PathBuf;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Identity,
    Init {
        name: String,
    },
    Backup {
        path: PathBuf,
        password: String,
    },
    Restore {
        path: PathBuf,
        password: String,
    },
    Review {
        path: PathBuf,
        from: Option<usize>,
        to: Option<usize>,
    },
    Save {
        path: PathBuf,
        expected_head: Option<String>,
        message: String,
        capture: Capture,
    },
}

#[cfg(windows)]
use windows_identity as keys;

#[cfg(not(windows))]
mod keys {
    use super::*;
    pub fn get() -> Result<Option<Identity>, String> {
        Ok(None)
    }
    pub fn install(_: &Identity) -> Result<(), String> {
        Err("Review signing requires a Windows user profile.".into())
    }
}

fn require_identity() -> Result<Identity, String> {
    keys::get()?.ok_or_else(|| "Set up a signing identity first.".into())
}

fn identity_info(identity: Option<&Identity>) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&json!({
        "name":identity.map(|i| i.name.as_str()).unwrap_or_default(),
        "public_key":identity.map(Identity::public_hex).unwrap_or_default()
    }))
    .map_err(|e| e.to_string())
}

fn handle(request: Request) -> Result<Vec<u8>, String> {
    match request {
        Request::Identity => identity_info(keys::get()?.as_ref()),
        Request::Init { name } => {
            let identity = Identity::generate(name.trim());
            keys::install(&identity)?;
            identity_info(Some(&identity))
        }
        Request::Backup { path, password } => {
            storage::extension(&path, "mantis-key")?;
            let identity = require_identity()?;
            let backup = key_backup::export(&identity, &password)?;
            storage::write(&path, backup.as_bytes(), false)?;
            identity_info(Some(&identity))
        }
        Request::Restore { path, password } => {
            storage::extension(&path, "mantis-key")?;
            let bytes = storage::read(&path, 64 * 1024)?;
            let backup = std::str::from_utf8(&bytes).map_err(|_| "Invalid key backup.")?;
            let identity = key_backup::import(backup, &password)?;
            keys::install(&identity)?;
            identity_info(Some(&identity))
        }
        Request::Review { path, from, to } => {
            storage::extension(&path, "mantis")?;
            let bytes = storage::read(&path, MAX_BYTES)?;
            let view = review(&bytes, from, to)?;
            serde_json::to_vec(&view).map_err(|e| e.to_string())
        }
        Request::Save {
            path,
            expected_head,
            message,
            capture,
        } => storage::save(
            &path,
            expected_head.as_deref(),
            &message,
            capture,
            &require_identity()?,
        ),
    }
}

fn run() -> Result<(), String> {
    let mut bytes = Vec::new();
    io::stdin()
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_BYTES {
        return Err("Request exceeds 32 MiB.".into());
    }
    // Do not echo any untrusted request fields (especially passwords) to logs.
    let request = serde_json::from_slice(&bytes).map_err(|_| "Invalid review request.")?;
    drop(bytes);
    let response = handle(request)?;
    io::stdout()
        .lock()
        .write_all(&response)
        .map_err(|e| e.to_string())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
