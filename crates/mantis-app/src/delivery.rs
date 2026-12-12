//! Native delivery workers. Local export and file/revision checks have no network dependency.
//! OpenTimestamps operates on a snapshot of the receipt in a private temporary directory.
use mantis_chain::Chain;
use mantis_protocol::{ChainId, HashHex};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::{NamedTempFile, TempDir};

// Receipts contain only a few fixed-width fields. Cap untrusted proof and workspace inputs too.
const MAX_RECEIPT: usize = 8192;
const MAX_PROOF: usize = 4 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    schema_version: u32,
    format: String,
    chain_id: Option<ChainId>,
    genesis_hash: HashHex,
    block_index: usize,
    block_hash: HashHex,
    artifact_sha256: HashHex,
    artifact_bytes: u64,
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

pub fn receipt_path(ghx: &Path) -> PathBuf {
    append_suffix(ghx, ".receipt.json")
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn regular_file(path: &Path) -> Result<File, String> {
    let metadata = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("{} is not a regular file.", path.display()));
    }
    File::open(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn read_limited(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let file = regular_file(path)?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err(format!(
            "{} exceeds the {limit} byte limit.",
            path.display()
        ));
    }
    Ok(bytes)
}

fn parse_receipt(bytes: &[u8]) -> Result<Receipt, String> {
    let receipt: Receipt =
        serde_json::from_slice(bytes).map_err(|e| format!("Invalid delivery receipt: {e}"))?;
    if receipt.schema_version != 1 || receipt.format != "ghx" || receipt.block_index == 0 {
        return Err("Unsupported delivery receipt format, version or revision.".into());
    }
    Ok(receipt)
}

fn staged(dir: &Path, bytes: &[u8]) -> Result<NamedTempFile, String> {
    let mut file = NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    file.write_all(bytes)
        .and_then(|()| file.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    Ok(file)
}

fn assert_unused(paths: &[&Path]) -> Result<(), String> {
    for path in paths {
        match fs::symlink_metadata(path) {
            Ok(_) => {
                return Err(format!(
                    "{} already exists. Choose a new delivery name.",
                    path.display()
                ))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Ok(())
}

/// Export one sealed revision. File names are local UI choices, never used as proof data.
pub fn export_ghx(path: &Path, chain: &Chain, revision: usize) -> Result<PathBuf, String> {
    let destination = receipt_path(path);
    assert_unused(&[&destination, &append_suffix(&destination, ".ots")])?;
    let block = chain
        .blocks
        .get(revision)
        .filter(|b| b.index != 0)
        .ok_or("Select a signed revision before exporting a delivery.")?;
    chain
        .validate()
        .map_err(|e| format!("Invalid delivery chain: {e}"))?;
    let graph = chain.replay(Some(revision)).map_err(|e| e.to_string())?;
    let ghx = crate::grasshopper::export_revision_ghx(&graph, &block.hash)?;
    let receipt = Receipt {
        schema_version: 1,
        format: "ghx".into(),
        chain_id: chain
            .chain_id()
            .map_err(|e| e.to_string())?
            .map(ChainId::new)
            .transpose()
            .map_err(|e| e.to_string())?,
        genesis_hash: HashHex::new(&chain.blocks[0].hash).map_err(|e| e.to_string())?,
        block_index: revision,
        block_hash: HashHex::new(&block.hash).map_err(|e| e.to_string())?,
        artifact_sha256: HashHex::new(format!("{:x}", Sha256::digest(ghx.as_bytes())))
            .map_err(|e| e.to_string())?,
        artifact_bytes: ghx.len() as u64,
    };
    let bytes = serde_json::to_vec_pretty(&receipt).map_err(|e| e.to_string())?;
    let model = staged(parent(path), ghx.as_bytes())?;
    let metadata = staged(parent(path), &bytes)?;
    if let Err(error) = model.persist_noclobber(path) {
        if error.error.kind() != io::ErrorKind::AlreadyExists {
            return Err(format!("{}: {error}", path.display()));
        }
        // Recover if a previous run published the GHX and was interrupted before its receipt.
        // Existing files are never overwritten. Require a regular file with precisely these bytes.
        let stored = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if !stored.is_file()
            || stored.len() != receipt.artifact_bytes
            || digest_file(path)? != (receipt.artifact_bytes, receipt.artifact_sha256.to_string())
        {
            return Err(format!(
                "{} already exists with different content. Choose a new delivery name.",
                path.display()
            ));
        }
    }
    // Publish the receipt last, so readers only see a complete delivery once it exists.
    if let Err(e) = metadata.persist_noclobber(&destination) {
        return Err(format!("GHX saved at {}, but its receipt could not be published: {e}. Retry the same revision to finish publishing the receipt.", path.display()));
    }
    Ok(destination)
}

fn digest_file(path: &Path) -> Result<(u64, String), String> {
    let mut file = regular_file(path)?;
    let mut hash = Sha256::new();
    let size = io::copy(&mut file, &mut hash).map_err(|e| e.to_string())?;
    Ok((size, format!("{:x}", hash.finalize())))
}

pub fn verify(
    ghx: &Path,
    receipt: &Path,
    workspace: Option<&Path>,
    check_timestamp: bool,
) -> Result<String, String> {
    let bytes = read_limited(receipt, MAX_RECEIPT)?;
    let record = parse_receipt(&bytes)?;
    let (size, digest) = digest_file(ghx)?;
    if size != record.artifact_bytes || digest != record.artifact_sha256.as_str() {
        return Err("GHX bytes do not match the delivery receipt.".into());
    }
    let history = if let Some(workspace) = workspace {
        let workspace = read_limited(workspace, crate::workspace_file::MAX_WORKSPACE_BYTES)?;
        let snapshot = crate::workspace_file::decode(&workspace)?;
        let chain = snapshot.chain;
        if chain.chain_id().map_err(|e| e.to_string())?
            != record.chain_id.as_ref().map(ChainId::as_str)
            || chain.blocks[0].hash != record.genesis_hash.as_str()
            || chain
                .blocks
                .get(record.block_index)
                .map(|b| b.hash.as_str())
                != Some(record.block_hash.as_str())
        {
            return Err("The receipt revision does not match the supplied workspace.".into());
        }
        let graph = chain
            .replay(Some(record.block_index))
            .map_err(|e| e.to_string())?;
        let expected = crate::grasshopper::export_revision_ghx(&graph, record.block_hash.as_str())?;
        if format!("{:x}", Sha256::digest(expected.as_bytes())) != record.artifact_sha256.as_str() {
            return Err(
                "Delivered GHX differs from the export of the signed workspace revision.".into(),
            );
        }
        format!(
            "GHX reproduced from verified signed revision {}.",
            record.block_index
        )
    } else {
        "Revision unchecked (no workspace supplied).".into()
    };
    let local = format!("GHX size and SHA-256 match the receipt. {history}");
    let timestamp = if !check_timestamp {
        "Timestamp unchecked.".into()
    } else if !append_suffix(receipt, ".ots")
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        "No timestamp proof supplied.".into()
    } else {
        timestamp_job(receipt, &bytes, Job::Verify)
            .map_err(|reason| format!("{local} Timestamp unverified. {reason}"))?
    };
    Ok(format!("{local} {timestamp}"))
}

#[derive(Clone, Copy, PartialEq)]
enum Job {
    Stamp,
    Upgrade,
    Verify,
}

pub fn stamp(receipt: &Path) -> Result<String, String> {
    let bytes = read_limited(receipt, MAX_RECEIPT)?;
    parse_receipt(&bytes)?;
    timestamp_job(receipt, &bytes, Job::Stamp)
}

pub fn upgrade(receipt: &Path) -> Result<String, String> {
    let bytes = read_limited(receipt, MAX_RECEIPT)?;
    parse_receipt(&bytes)?;
    timestamp_job(receipt, &bytes, Job::Upgrade)
}

struct OtsResult {
    success: bool,
    text: String,
}

fn ots(dir: &TempDir, args: &[&str]) -> Result<OtsResult, String> {
    // Avoid buffering arbitrary helper output in the GUI process. Even an individual
    // calendar timeout cannot bound requests for a proof with many pending attestations.
    let log_path = dir.path().join("ots.log");
    let log = File::create(&log_path).map_err(|e| e.to_string())?;
    let mut child = Command::new("ots")
        .current_dir(dir.path())
        .arg("--no-cache")
        .args(args)
        .stdin(Stdio::null())
        .stdout(log.try_clone().map_err(|e| e.to_string())?)
        .stderr(log)
        .spawn().map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                "OpenTimestamps client is unavailable. Install opentimestamps-client (ots), then retry this receipt.".to_string()
            } else {
                format!("Could not run OpenTimestamps: {e}")
            }
        })?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            let bytes = read_limited(&log_path, MAX_PROOF)?;
            return Ok(OtsResult {
                success: status.success(),
                text: String::from_utf8_lossy(&bytes).into_owned(),
            });
        }
        if started.elapsed() > Duration::from_secs(60)
            || fs::metadata(&log_path).is_ok_and(|m| m.len() > MAX_PROOF as u64)
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(
                "OpenTimestamps exceeded the time or output limit. Retry with the saved receipt."
                    .into(),
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn ots_error(action: &str, output: &OtsResult) -> String {
    let text = output.text.trim();
    let start = text
        .char_indices()
        .rev()
        .nth(500)
        .map(|(i, _)| i)
        .unwrap_or(0);
    format!("OpenTimestamps {action} failed: {}", &text[start..])
}

// 'ots info' parses the detached proof without contacting a server. Use its digest and structure
// only for validation and pending feedback. Bitcoin confirmation requires 'ots verify' success.
fn inspect_proof(
    dir: &TempDir,
    receipt: &[u8],
    run: &impl Fn(&TempDir, &[&str]) -> Result<OtsResult, String>,
) -> Result<bool, String> {
    let info = run(dir, &["info", "receipt.ots"])?;
    if !info.success {
        return Err(ots_error("info", &info));
    }
    let expected = format!("File sha256 hash: {:x}", Sha256::digest(receipt));
    if info.text.lines().next() != Some(&expected) {
        return Err("Timestamp proof does not match the exact receipt bytes.".into());
    }
    Ok(info.text.contains("PendingAttestation(")
        && !info.text.contains("BitcoinBlockHeaderAttestation("))
}

fn timestamp_job(path: &Path, bytes: &[u8], job: Job) -> Result<String, String> {
    timestamp_with(path, bytes, job, ots)
}

fn timestamp_with(
    path: &Path,
    bytes: &[u8],
    job: Job,
    run: impl Fn(&TempDir, &[&str]) -> Result<OtsResult, String>,
) -> Result<String, String> {
    let destination = append_suffix(path, ".ots");
    let dir = TempDir::new().map_err(|e| e.to_string())?;
    fs::write(dir.path().join("receipt"), bytes).map_err(|e| e.to_string())?;
    let temp_proof = dir.path().join("receipt.ots");
    let mut job = job;
    let mut original = None;
    if job != Job::Stamp || destination.try_exists().map_err(|e| e.to_string())? {
        let proof = read_limited(&destination, MAX_PROOF)?;
        fs::write(&temp_proof, &proof).map_err(|e| e.to_string())?;
        original = Some(proof);
        if job == Job::Stamp {
            job = Job::Upgrade; // Retrying an accepted submission uses the saved proof.
        }
    }
    let pending = if original.is_some() {
        inspect_proof(&dir, bytes, &run)?
    } else {
        false
    };
    let args: &[&str] = match job {
        Job::Stamp => &["stamp", "receipt"],
        Job::Upgrade => &["upgrade", "receipt.ots"],
        Job::Verify => &["verify", "-f", "receipt", "receipt.ots"],
    };
    let output = run(&dir, args)?;
    if job == Job::Verify {
        return if output.success {
            let detail = output
                .text
                .lines()
                .find_map(|line| {
                    let detail = line.strip_prefix("Success! Bitcoin block ")?;
                    let (height, date) = detail.split_once(" attests existence as of ")?;
                    Some((height.parse::<u64>().ok()?, date))
                })
                .ok_or("OpenTimestamps did not report a verified Bitcoin block.")?;
            Ok(format!(
                "Bitcoin timestamp confirmed at block {} ({}).",
                detail.0, detail.1
            ))
        } else if pending {
            Ok("Bitcoin timestamp pending; no Bitcoin attestation could be verified. Retry Upgrade later.".into())
        } else {
            Err(ots_error("verify", &output))
        };
    }
    let pending_upgrade = job == Job::Upgrade
        && output
            .text
            .lines()
            .any(|line| line.ends_with("Failed! Timestamp not complete"));
    if !output.success && !pending_upgrade {
        return Err(ots_error(args[0], &output));
    }
    let proof = read_limited(&temp_proof, MAX_PROOF)?;
    inspect_proof(&dir, bytes, &run)?;
    // Serialize competing publications at the immutable receipt; the helper never writes this file.
    // Only hold the lock for the local compare-and-write, not during any network request.
    let receipt_lock = File::open(path).map_err(|e| e.to_string())?;
    receipt_lock
        .try_lock()
        .map_err(|e| format!("Another process is using the receipt ({e}). Retry."))?;
    let mut current = Vec::new();
    (&receipt_lock)
        .take(MAX_RECEIPT as u64 + 1)
        .read_to_end(&mut current)
        .map_err(|e| e.to_string())?;
    if bytes != current {
        return Err("The receipt changed while OpenTimestamps was running. Retry with the intended receipt.".into());
    }
    if let Some(original) = original {
        if original != read_limited(&destination, MAX_PROOF)? {
            return Err("The saved timestamp changed during the upgrade. Retry.".into());
        }
        if proof != original {
            crate::workspace::atomic_write(&destination, &proof).map_err(|e| e.to_string())?;
        }
    } else {
        staged(parent(&destination), &proof)?
            .persist_noclobber(&destination)
            .map_err(|e| e.to_string())?;
    }
    if job == Job::Stamp || pending_upgrade {
        Ok(format!(
            "Timestamp pending. Proof saved at {}. Retry Upgrade later.",
            destination.display()
        ))
    } else {
        Ok("Timestamp upgraded. Run Verify to check its Bitcoin attestation.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantis_chain::Identity;
    use mantis_graph::{GraphOp, NodeId};

    fn sample() -> (Chain, Identity) {
        let signer = Identity::from_secret_hex("delivery", &"12".repeat(32)).unwrap();
        let mut chain = Chain::new_scoped(&"11".repeat(32)).unwrap();
        append_slider(&mut chain, &signer, 1);
        (chain, signer)
    }

    fn append_slider(chain: &mut Chain, signer: &Identity, id: u128) {
        chain
            .append(
                vec![GraphOp::AddNode {
                    id: NodeId(id),
                    type_name: "number_slider".into(),
                    pos: (0.0, 0.0),
                }],
                "model",
                signer,
                id as u64,
            )
            .unwrap();
    }

    #[test]
    fn exact_file_verified_with_and_without_later_workspace() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("납품 final.ghx");
        let (mut chain, signer) = sample();
        let receipt = export_ghx(&path, &chain, 1).unwrap();
        assert_eq!(receipt.file_name().unwrap(), "납품 final.ghx.receipt.json");
        // A crash between publishing the two files is recoverable without rewriting the GHX.
        fs::remove_file(&receipt).unwrap();
        export_ghx(&path, &chain, 1).unwrap();
        append_slider(&mut chain, &signer, 2);
        let workspace = dir.path().join("history.mantis");
        let mut snapshot = crate::workspace_file::decode(chain.to_json().as_bytes()).unwrap();
        snapshot.pending.push(GraphOp::RemoveNode { id: NodeId(1) });
        fs::write(
            &workspace,
            crate::workspace_file::encode(&snapshot).unwrap(),
        )
        .unwrap();
        assert!(verify(&path, &receipt, None, true)
            .unwrap()
            .contains("Revision unchecked"));
        assert!(verify(&path, &receipt, Some(&workspace), false)
            .unwrap()
            .contains("verified signed revision 1"));
        assert!(export_ghx(&path, &chain, 2).is_err());

        let bytes = fs::read(&path).unwrap();
        let mut receipt_data: Receipt =
            serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
        receipt_data.block_index = 2;
        receipt_data.block_hash = HashHex::new(&chain.blocks[2].hash).unwrap();
        fs::write(&receipt, serde_json::to_vec(&receipt_data).unwrap()).unwrap();
        assert!(verify(&path, &receipt, Some(&workspace), false)
            .unwrap_err()
            .contains("differs"));

        let mut corrupt = bytes;
        corrupt[0] ^= 1;
        fs::write(&path, corrupt).unwrap();
        assert!(verify(&path, &receipt, None, false)
            .unwrap_err()
            .contains("GHX bytes"));
    }

    #[test]
    fn v1_signed_revision_export_stays_byte_compatible() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("golden.ghx");
        let (chain, _) = sample();
        let receipt = export_ghx(&path, &chain, 1).unwrap();
        let record = parse_receipt(&fs::read(receipt).unwrap()).unwrap();
        assert_eq!(
            record.artifact_sha256.as_str(),
            "4b98d798da750e7b0bccdccafab7a594ed0d47373a90133238487d704da441d1"
        );
    }

    #[test]
    fn invalid_chain_or_collision_leaves_original_files_intact() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("part.ghx");
        let (mut chain, _) = sample();
        assert!(export_ghx(&path, &chain, 0).is_err());
        assert!(export_ghx(&path, &chain, 2).is_err());
        let receipt = receipt_path(&path);
        fs::write(&receipt, b"keep").unwrap();
        assert!(export_ghx(&path, &chain, 1).is_err());
        assert_eq!(fs::read(&receipt).unwrap(), b"keep");
        assert!(!path.exists());
        fs::remove_file(receipt).unwrap();
        chain.blocks[1].message.push('!');
        assert!(export_ghx(&path, &chain, 1).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn timestamp_retries_proof_in_isolation_and_never_changes_export() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("file.ghx");
        let (chain, _) = sample();
        let receipt = export_ghx(&path, &chain, 1).unwrap();
        let saved = fs::read(&receipt).unwrap();
        let model = fs::read(&path).unwrap();
        let sidecar = append_suffix(&receipt, ".ots");
        let run = |temp: &TempDir, args: &[&str]| -> Result<OtsResult, String> {
            let mut success = true;
            let proof = temp.path().join("receipt.ots");
            let text = match args[0] {
                "stamp" => {
                    assert!(!proof.exists());
                    fs::write(&proof, b"pending").unwrap();
                    String::new()
                }
                "info" => {
                    let kind = if fs::read(&proof).unwrap() == b"pending" {
                        "PendingAttestation("
                    } else {
                        "BitcoinBlockHeaderAttestation("
                    };
                    format!(
                        "File sha256 hash: {:x}\nTimestamp:\n{}",
                        Sha256::digest(&saved),
                        kind
                    )
                }
                "upgrade" => {
                    assert_eq!(fs::read(&proof).unwrap(), b"pending");
                    fs::write(&proof, b"upgraded").unwrap();
                    String::new()
                }
                "verify" => {
                    assert_eq!(args, ["verify", "-f", "receipt", "receipt.ots"]);
                    success = fs::read(&proof).unwrap() == b"upgraded";
                    "Success! Bitcoin block 123456 attests existence as of 2026-01-01 UTC".into()
                }
                _ => panic!("unexpected command"),
            };
            Ok(OtsResult { success, text })
        };
        let missing = |_: &TempDir, _: &[&str]| Err("ots unavailable".into());
        assert!(timestamp_with(&receipt, &saved, Job::Stamp, missing).is_err());
        assert!(!sidecar.exists());
        assert!(timestamp_with(&receipt, &saved, Job::Stamp, run)
            .unwrap()
            .contains("pending"));
        assert!(timestamp_with(&receipt, &saved, Job::Verify, run)
            .unwrap()
            .contains("pending"));
        let incomplete = |temp: &TempDir, args: &[&str]| {
            if args[0] == "upgrade" {
                Ok(OtsResult {
                    success: false,
                    text: "Failed! Timestamp not complete".into(),
                })
            } else {
                run(temp, args)
            }
        };
        assert!(timestamp_with(&receipt, &saved, Job::Upgrade, incomplete)
            .unwrap()
            .contains("pending"));
        assert_eq!(fs::read(&sidecar).unwrap(), b"pending");
        let wrong_verifier = |temp: &TempDir, args: &[&str]| {
            if args[0] == "verify" {
                Ok(OtsResult {
                    success: true,
                    text: "Bitcoin disabled".into(),
                })
            } else {
                run(temp, args)
            }
        };
        assert!(timestamp_with(&receipt, &saved, Job::Verify, wrong_verifier).is_err());
        let mut changed = saved.clone();
        changed.push(b' ');
        assert!(timestamp_with(&receipt, &changed, Job::Upgrade, run)
            .unwrap_err()
            .contains("does not match"));
        assert!(timestamp_with(&receipt, &saved, Job::Stamp, run)
            .unwrap()
            .contains("upgraded"));
        assert!(timestamp_with(&receipt, &saved, Job::Verify, run)
            .unwrap()
            .contains("confirmed"));
        assert_eq!(fs::read(&path).unwrap(), model);
        assert_eq!(fs::read(&receipt).unwrap(), saved);
    }
}
