use mantis_chain::Identity;
use mantis_protocol::ChainId;
use mantis_review::{review, Capture, Document, MAX_BYTES};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

pub fn extension(path: &Path, ext: &str) -> Result<(), String> {
    if !path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case(ext))
    {
        return Err(format!("Choose a .{ext} file."));
    }
    Ok(())
}

pub fn read(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("Cannot open file: {e}"))?;
    if bytes.len() > limit {
        return Err(format!("File exceeds the {limit} byte limit."));
    }
    Ok(bytes)
}

fn filename(path: &Path) -> Result<&str, String> {
    path.file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "Select a file.".into())
}

fn lock(path: &Path) -> Result<File, String> {
    // Use the CLI's lock naming and retain the sidecar so all processes lock
    // the same inode even while a complete workspace is atomically replaced.
    let sidecar = path.with_file_name(format!(".{}.mantis-lock", filename(path)?));
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(sidecar)
        .map_err(|e| format!("Cannot lock review: {e}"))?;
    file.try_lock()
        .map_err(|_| "Review in use. Reopen it and retry.")?;
    Ok(file)
}

pub fn write(path: &Path, bytes: &[u8], replace: bool) -> Result<(), String> {
    let nonce = ChainId::generate().map_err(|e| e.to_string())?;
    let tmp = path.with_file_name(format!(
        ".{}.mantis-tmp-{}",
        filename(path)?,
        &nonce.as_str()[..16]
    ));
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .create_new(true)
        .write(true)
        .open(&tmp)
        .map_err(|e| format!("Cannot start file save: {e}"))?;
    let result = (|| -> std::io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if replace {
            fs::rename(&tmp, path)?;
        } else {
            // Atomic create without ever replacing another file.
            fs::hard_link(&tmp, path)?;
        }
        Ok(())
    })();
    let _ = fs::remove_file(&tmp);
    result.map_err(|e| format!("Cannot save file: {e}"))
}

pub fn save(
    path: &Path,
    expected: Option<&str>,
    message: &str,
    capture: Capture,
    signer: &Identity,
) -> Result<Vec<u8>, String> {
    extension(path, "mantis")?;
    if path.is_symlink() {
        return Err("Select the review file directly.".into());
    }
    let _lock = lock(path)?;
    let mut doc = match expected {
        Some(hash) => Document::open(&read(path, MAX_BYTES)?, hash)?,
        None if path.exists() => {
            return Err("File already exists. Open it or choose another name.".into())
        }
        None => Document::new(ChainId::generate().map_err(|e| e.to_string())?)?,
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_millis() as u64;
    doc.append(capture, message, signer, now)?;
    let bytes = doc.encode()?;
    // Verify the actual serialized bytes before touching the destination.
    let response = serde_json::to_vec(&review(&bytes, None, None)?).map_err(|e| e.to_string())?;
    write(path, &bytes, expected.is_some())?;
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn capture(x: i32) -> Capture {
        serde_json::from_value(
            json!({"source":"rhino","objects":[{"kind":"point","id":"one","points":[[x,0,0]]}]}),
        )
        .unwrap()
    }

    #[test]
    fn exclusive_create_and_append_guard_against_stale_views_and_failures() {
        let key = Identity::generate("Lee");
        let dir =
            std::env::temp_dir().join(format!("review-test-{}", ChainId::generate().unwrap()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("설계 review.mantis");
        let bytes = save(&path, None, "first", capture(0), &key).unwrap();
        let out: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let head = out["head"].as_str();
        let original = fs::read(&path).unwrap();
        assert!(save(&path, None, "exists", capture(1), &key).is_err());
        assert!(save(&path, Some("bad"), "stale", capture(1), &key).is_err());
        assert!(save(&path, head, "same", capture(0), &key).is_err());
        let guard = lock(&path).unwrap();
        assert!(save(&path, head, "busy", capture(1), &key).is_err());
        drop(guard);
        assert_eq!(fs::read(&path).unwrap(), original);
        save(&path, head, "second", capture(1), &key).unwrap();
        assert!(save(&path, head, "fork", capture(2), &key).is_err());
        let current = fs::read(&path).unwrap();
        assert_eq!(review(&current, None, None).unwrap().revisions.len(), 2);
        assert!(write(&path, b"bad", false).is_err());
        assert_eq!(fs::read(&path).unwrap(), current);
        fs::remove_dir_all(dir).unwrap();
    }
}
