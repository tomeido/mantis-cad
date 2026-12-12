//! A review is a constrained, signed Mantis workspace. Only geometry records
//! and a metadata panel are allowed. Neither reader runs a Grasshopper graph.
pub mod key_backup;
mod shapes;

use mantis_chain::{Chain, Identity};
use mantis_graph::{GraphOp, NodeId, ParamValue};
use mantis_history::{compare_revisions, GeometrySummary};
use mantis_protocol::{ChainId, PortableWorkspaceV1, PORTABLE_WORKSPACE_VERSION};
use serde::{Deserialize, Serialize};
pub use shapes::{Capture, Object, Source};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_OBJECTS: usize = 10_000;
const PANEL: NodeId = NodeId(0);
const GEOMETRY: &str = "imported_geometry";
const FORMAT: &str = "mantiscad.review.v1";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    format: String,
    source: Source,
    units: String,
    variables: BTreeMap<String, f64>,
}

#[derive(Serialize)]
pub struct Revision {
    pub index: u64,
    pub author: String,
    pub public_key: String,
    pub timestamp_ms: u64,
    pub message: String,
    pub hash: String,
}

#[derive(Serialize)]
pub struct Snapshot {
    pub index: usize,
    #[serde(flatten)]
    pub capture: Capture,
    pub summary: GeometrySummary,
}

#[derive(Serialize)]
pub struct View {
    pub head: String,
    pub revisions: Vec<Revision>,
    pub before: Snapshot,
    pub after: Snapshot,
}

fn check_text(text: &str, max: usize) -> Result<(), String> {
    if text.trim().is_empty() || text.chars().count() > max || text.chars().any(char::is_control) {
        return Err(format!("Expected 1–{max} printable characters."));
    }
    Ok(())
}

fn metadata(text: &str) -> Result<Metadata, String> {
    let meta: Metadata = serde_json::from_str(text).map_err(|_| "Invalid review metadata.")?;
    if meta.format != FORMAT || meta.units != "mm" {
        return Err("Unsupported review format or units.".into());
    }
    check_variables(&meta.variables)?;
    Ok(meta)
}

fn check_variables(vars: &BTreeMap<String, f64>) -> Result<(), String> {
    if vars.len() > 100 || vars.values().any(|n| !n.is_finite()) {
        return Err("Expected up to 100 finite design values.".into());
    }
    for name in vars.keys() {
        check_text(name, 120)?;
    }
    Ok(())
}

/// Check the review vocabulary *before* handing data to the graph evaluator.
/// In particular, a valid signature on an arbitrary Mantis project does not
/// make that project an acceptable review. Validate historical records too.
fn decode(bytes: &[u8]) -> Result<PortableWorkspaceV1, String> {
    if bytes.len() > MAX_BYTES {
        return Err("Review exceeds 32 MiB.".into());
    }
    let doc: PortableWorkspaceV1 = serde_json::from_slice(bytes)
        .map_err(|_| "Open a signed .mantis review exported by MantisCAD Review.")?;
    if !doc.pending.is_empty()
        || !doc.recovery_ops.is_empty()
        || doc.remote.is_some()
        || doc.chain.len() < 2
        || doc.chain.chain_id().map_err(|e| e.to_string())?.is_none()
    {
        return Err("Expected a local review containing only signed revisions.".into());
    }
    let mut active = BTreeSet::new();
    for block in doc.chain.blocks.iter().skip(1) {
        check_text(&block.author, 80)?;
        check_text(&block.message, 500)?;
        let mut uninitialized = BTreeSet::new();
        for op in &block.ops {
            match op {
                GraphOp::AddNode { id, type_name, .. }
                    if (*id == PANEL && type_name == "panel")
                        || (*id != PANEL && type_name == GEOMETRY) =>
                {
                    active.insert(*id);
                    uninitialized.insert(*id);
                }
                GraphOp::SetParam {
                    id,
                    key,
                    value: ParamValue::Text(text),
                } => {
                    if *id == PANEL && key == "text" {
                        metadata(text)?;
                    } else if *id != PANEL && key == "data" {
                        Object::decode(*id, text)?;
                    } else {
                        return Err("Unexpected review parameter.".into());
                    }
                    uninitialized.remove(id);
                }
                GraphOp::RemoveNode { id } if *id != PANEL => {
                    active.remove(id);
                }
                _ => return Err("Unsupported operation in review.".into()),
            }
        }
        if !uninitialized.is_empty()
            || !active.contains(&PANEL)
            || !(2..=MAX_OBJECTS + 1).contains(&active.len())
        {
            return Err("Incomplete review or too many objects.".into());
        }
    }
    doc.validate()
        .map_err(|e| format!("Review verification failed: {e}"))?;
    Ok(doc)
}

fn snapshot(chain: &Chain, index: usize, summary: GeometrySummary) -> Result<Snapshot, String> {
    let graph = chain.replay(Some(index)).map_err(|e| e.to_string())?;
    let mut meta = None;
    let mut objects = Vec::new();
    for (id, node) in graph.nodes {
        let key = if id == PANEL { "text" } else { "data" };
        let text = node
            .params
            .get(key)
            .and_then(ParamValue::as_text)
            .ok_or("Missing review data.")?;
        if id == PANEL {
            meta = Some(metadata(text)?);
        } else {
            objects.push(Object::decode(id, text)?);
        }
    }
    let Metadata {
        source, variables, ..
    } = meta.ok_or("Missing review metadata.")?;
    if summary.object_count != objects.len() || summary.bounds.is_none() {
        return Err("Incomplete review geometry.".into());
    }
    Ok(Snapshot {
        index,
        capture: Capture {
            source,
            variables,
            objects,
        },
        summary,
    })
}

/// Indices are the actual signed block numbers, starting at 1. Preserve the
/// caller's A/B order even though the history API expects chronological input.
pub fn review(bytes: &[u8], from: Option<usize>, to: Option<usize>) -> Result<View, String> {
    let doc = decode(bytes)?;
    let chain = &doc.chain;
    let b = to.unwrap_or(chain.len() - 1);
    let a = from.unwrap_or(b.saturating_sub(1).max(1));
    if a == 0 || b == 0 || a >= chain.len() || b >= chain.len() {
        return Err("Select a saved revision.".into());
    }
    let report = compare_revisions(chain, a.min(b), a.max(b)).map_err(|e| e.to_string())?;
    if !report.geometry.before.is_complete() || !report.geometry.after.is_complete() {
        return Err("Incomplete review geometry.".into());
    }
    let (mut first, mut second) = (
        report.geometry.before.summary,
        report.geometry.after.summary,
    );
    if a > b {
        std::mem::swap(&mut first, &mut second);
    }
    let mut revisions = Vec::with_capacity(chain.len() - 1);
    for block in chain.blocks.iter().skip(1) {
        revisions.push(Revision {
            index: block.index,
            author: block.author.clone(),
            public_key: block.author_pk.clone(),
            timestamp_ms: block.timestamp_ms,
            message: block.message.clone(),
            hash: block.hash.clone(),
        });
    }
    Ok(View {
        head: chain.head().hash.clone(),
        revisions,
        before: snapshot(chain, a, first)?,
        after: snapshot(chain, b, second)?,
    })
}

pub struct Document(PortableWorkspaceV1);

impl Document {
    pub fn new(id: ChainId) -> Result<Self, String> {
        let chain = Chain::new_scoped(id.as_str()).map_err(|e| e.to_string())?;
        Ok(Self(PortableWorkspaceV1 {
            format_version: PORTABLE_WORKSPACE_VERSION,
            id: format!("review-{id}"),
            name: "MantisCAD Review".into(),
            updated_ms: 0,
            chain,
            pending: Vec::new(),
            recovery_ops: Vec::new(),
            remote: None,
        }))
    }

    pub fn open(bytes: &[u8], expected_head: &str) -> Result<Self, String> {
        let doc = decode(bytes)?;
        if doc.chain.head().hash != expected_head {
            return Err("The review changed. Reopen it before saving.".into());
        }
        Ok(Self(doc))
    }

    /// One explicit capture is one signature. The selection represents the
    /// complete next scene. The host confirms selection changes before save.
    pub fn append(
        &mut self,
        capture: Capture,
        message: &str,
        signer: &Identity,
        timestamp_ms: u64,
    ) -> Result<(), String> {
        check_text(&signer.name, 80)?;
        check_text(message, 500)?;
        if !(1..=MAX_OBJECTS).contains(&capture.objects.len()) {
            return Err("Select between 1 and 10,000 objects.".into());
        }
        check_variables(&capture.variables)?;
        let metadata = Metadata {
            format: FORMAT.into(),
            source: capture.source,
            units: "mm".into(),
            variables: capture.variables,
        };
        let mut records = BTreeMap::new();
        records.insert(
            PANEL,
            serde_json::to_string(&metadata).map_err(|e| e.to_string())?,
        );
        for object in capture.objects {
            let id = object.node_id();
            if records.insert(id, object.encode()?).is_some() {
                return Err("Duplicate object ID in capture.".into());
            }
        }
        let graph = self.0.chain.replay(None).map_err(|e| e.to_string())?;
        let mut ops = Vec::new();
        let mut used = BTreeSet::new();
        for (id, node) in &graph.nodes {
            if !records.contains_key(id) {
                ops.push(GraphOp::RemoveNode { id: *id });
            } else {
                used.insert((node.pos.0 as i32, node.pos.1 as i32));
            }
        }
        let mut slots = (0..)
            .map(|i| (i % 8 * 280, i / 8 * 160))
            .filter(|p| !used.contains(p));
        for (id, text) in records {
            let (ty, key) = if id == PANEL {
                ("panel", "text")
            } else {
                (GEOMETRY, "data")
            };
            if let Some(node) = graph.nodes.get(&id) {
                if node.params.get(key).and_then(ParamValue::as_text) == Some(text.as_str()) {
                    continue;
                }
            } else {
                let (x, y) = slots.next().ok_or("No free node positions.")?;
                ops.push(GraphOp::AddNode {
                    id,
                    type_name: ty.into(),
                    pos: (x as f32, y as f32),
                });
            }
            ops.push(GraphOp::SetParam {
                id,
                key: key.into(),
                value: ParamValue::Text(text),
            });
        }
        if ops.is_empty() {
            return Err("No changes since the last revision.".into());
        }
        self.0
            .chain
            .append(ops, message, signer, timestamp_ms)
            .map_err(|e| e.to_string())?;
        self.0.updated_ms = timestamp_ms;
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let bytes = serde_json::to_vec(&self.0).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_BYTES {
            return Err(
                "Review exceeds 32 MiB. Start a new file or simplify the selection.".into(),
            );
        }
        Ok(bytes)
    }
}
