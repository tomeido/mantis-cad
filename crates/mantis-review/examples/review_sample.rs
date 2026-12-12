//! Reproducible public examples only. These demo keys are deliberately public
//! and must never be used to identify a real person or sign a production file.
use mantis_chain::Identity;
use mantis_protocol::ChainId;
use mantis_review::{review, Capture, Document};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read},
};

#[derive(Deserialize)]
struct Entry {
    author: String,
    message: String,
    capture: Capture,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let output = env::args()
        .nth(1)
        .ok_or("Usage: review_sample OUTPUT.mantis < captures.json")?;
    let mut input = Vec::new();
    io::stdin().read_to_end(&mut input)?;
    let entries: Vec<Entry> = serde_json::from_slice(&input)?;
    let id = ChainId::new(format!("{:x}", Sha256::digest(&input)))?;
    let mut doc = Document::new(id)?;
    for (i, entry) in entries.into_iter().enumerate() {
        let name = format!("Demo · {}", entry.author);
        let seed = Sha256::digest(format!("Public MantisCAD sample: {name}"));
        let author = Identity::from_secret_hex(&name, &format!("{seed:x}"))?;
        doc.append(
            entry.capture,
            &entry.message,
            &author,
            1797076800000 + i as u64 * 3600000,
        )?;
    }
    let bytes = doc.encode()?;
    review(&bytes, None, None)?;
    fs::write(output, bytes)?;
    Ok(())
}
