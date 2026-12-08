use super::ExportLayer;
use crate::{util::new_node_id, viewport::layers};
use mantis_graph::{Graph, GraphOp, Node, NodeId, ParamValue};
use serde_json::Value as Json;
use std::collections::{BTreeMap, BTreeSet};

const SOURCE_LAYER: &str = "__cad_source_layer";

pub(super) fn styles(document: Option<&Json>) -> Result<BTreeMap<String, ExportLayer>, String> {
    let Some(styles) = document.and_then(|doc| doc.get("model_layer_styles")) else {
        return Ok(BTreeMap::new());
    };
    serde_json::from_value(styles.clone()).map_err(|e| format!("Invalid CAD layer styles: {e}"))
}

pub(super) struct LayerBinding {
    id: NodeId,
    name: String,
}

pub(super) fn import(
    graph: &Graph,
    styles: &BTreeMap<String, ExportLayer>,
    ops: &mut Vec<GraphOp>,
    left: f32,
) -> BTreeMap<String, LayerBinding> {
    let mut available = BTreeMap::new();
    let mut occupied = BTreeSet::from([layers::DEFAULT_LAYER.to_lowercase()]);
    for (id, name) in layers::entries(graph) {
        let key = name.to_lowercase();
        occupied.insert(key.clone());
        available
            .entry(key)
            .or_insert_with(|| (id, name, layer_style(graph, id)));
    }
    let mut bindings = BTreeMap::new();
    let mut suffixes = BTreeMap::new();
    let mut added = 0;
    for (source, style) in styles {
        let name: String = source
            .trim()
            .chars()
            .map(|c| if c == '|' || c.is_control() { '_' } else { c })
            .take(64)
            .collect();
        let base = name.trim_end_matches([' ', ':']);
        let base = if base.is_empty() {
            "Imported layer"
        } else {
            base
        };
        let key = base.to_lowercase();
        if let Some((id, name, current)) = available.remove(&key) {
            if &current == style {
                bindings.insert(source.clone(), LayerBinding { id, name });
                continue;
            }
        }
        let mut name = base.to_owned();
        let number = suffixes.entry(key).or_insert(2);
        while !occupied.insert(name.to_lowercase()) {
            let suffix = format!(" ({number})");
            name = base.chars().take(64 - suffix.len()).collect();
            name.push_str(&suffix);
            *number += 1;
        }
        let id = new_node_id();
        let pos = (
            left + (added / 20) as f32 * 240.0,
            -280.0 - (added % 20) as f32 * 100.0,
        );
        ops.extend(layers::definition_ops(id, name.clone(), pos));
        if let Some(color) = style.color {
            ops.push(layers::color_op(id, color));
        }
        if !style.visible {
            ops.push(layers::visibility_op(id, false));
        }
        bindings.insert(source.clone(), LayerBinding { id, name });
        added += 1;
    }
    bindings
}

impl LayerBinding {
    pub(super) fn attach(&self, object: NodeId, ops: &mut Vec<GraphOp>) {
        let layer = self.id.to_hex();
        ops.extend([
            GraphOp::SetParam {
                id: object,
                key: layers::LAYER_MEMBERSHIP.into(),
                value: ParamValue::Text(layer.clone()),
            },
            GraphOp::SetParam {
                id: object,
                key: SOURCE_LAYER.into(),
                value: ParamValue::Text(format!("{layer} {}", self.name)),
            },
        ]);
    }
}

pub(super) fn layer_style(graph: &Graph, layer: NodeId) -> ExportLayer {
    ExportLayer {
        color: layers::color(graph, layer),
        visible: layers::visible(graph, layer),
    }
}

pub(super) fn original_assignment(object: &Node, layer: NodeId, name: &str) -> bool {
    object
        .params
        .get(SOURCE_LAYER)
        .and_then(ParamValue::as_text)
        .and_then(|value| value.split_once(' '))
        .is_some_and(|(id, label)| NodeId::from_hex(id) == Some(layer) && label == name)
}
