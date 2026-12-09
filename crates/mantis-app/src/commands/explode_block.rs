use super::{ordered_selection, CommandResult, Recipe};
use crate::state::Document;
use crate::viewport::{groups, layers, object_locks, ViewportPanel};
use mantis_graph::{
    geometry::{GeometryData, GeometryRecord},
    Node, NodeId, ParamValue, Value,
};
use std::collections::BTreeSet;

const EXPLODED: &str = "__block_exploded";

pub(super) fn was_exploded(node: &Node) -> bool {
    node.params.get(EXPLODED).and_then(ParamValue::as_bool) == Some(true)
}

pub(super) fn execute(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
    viewport: Option<&ViewportPanel>,
) -> Result<CommandResult, String> {
    if !doc.editable() {
        return Err("History is read-only; return to the latest block first.".into());
    }
    let mut all = false;
    let mut group_output = None;
    for arg in args {
        if !all && arg.eq_ignore_ascii_case("AllBlocks") {
            all = true;
        } else if group_output.is_none() && arg.eq_ignore_ascii_case("GroupOutput=Yes") {
            group_output = Some(true);
        } else if group_output.is_none() && arg.eq_ignore_ascii_case("GroupOutput=No") {
            group_output = Some(false);
        } else {
            return Err(
                "Use ExplodeBlock with optional AllBlocks and GroupOutput=Yes or =No.".into(),
            );
        }
    }
    doc.evaluate();
    let graph = &doc.graph;
    let candidates = if all {
        graph
            .nodes
            .values()
            .filter(|node| {
                node.type_name == "block_instance"
                    && node.preview()
                    && layers::membership(graph, node)
                        .is_none_or(|layer| layers::visible(graph, layer))
            })
            .map(|node| node.id)
            .collect()
    } else {
        selection.clone()
    };
    let visible = viewport
        .filter(|_| all)
        .map(|view| view.visible_selection(&candidates));
    let unlocked = object_locks::unlocked_selection(graph, visible.as_ref().unwrap_or(&candidates));
    let placements: Vec<_> = ordered_selection(doc, &unlocked)
        .into_iter()
        .filter(|id| {
            graph.nodes[id].type_name == "block_instance" && !was_exploded(&graph.nodes[id])
        })
        .collect();
    if placements.is_empty() {
        return Err(
            "Select one or more unlocked block instances, or use ExplodeBlock AllBlocks.".into(),
        );
    }

    let mut recipe = Recipe::default();
    let mut results = BTreeSet::new();
    let mut group_number = 1;
    let names = groups::names(graph);
    let mut bytes = 0usize;
    for id in &placements {
        if let Some(error) = doc.last_eval.errors.get(id) {
            return Err(format!("ExplodeBlock: {error}"));
        }
        let Some(Value::List(members)) = doc
            .last_eval
            .outputs
            .get(id)
            .and_then(|ports| ports.first())
        else {
            return Err("ExplodeBlock could not evaluate the placed geometry.".into());
        };
        if members.is_empty() {
            return Err("ExplodeBlock requires at least one object in each block.".into());
        }
        let node = &graph.nodes[id];
        let label = node
            .params
            .get("label")
            .and_then(ParamValue::as_text)
            .unwrap_or("Block");
        let layer = layers::membership(graph, node);
        let mut parent = groups::parent(graph, *id);
        if group_output == Some(true) && members.len() > 1 {
            let name = loop {
                let name = format!("Group{group_number}");
                group_number += 1;
                if !names.contains(name.as_str()) {
                    break name;
                }
            };
            let group = recipe.add("panel");
            recipe.param(group, groups::DEFINITION, ParamValue::Bool(true));
            recipe.param(group, "label", ParamValue::Text(name));
            if parent.is_some() {
                recipe.ops.push(groups::set_membership(group, parent));
            }
            parent = Some(group);
        }
        for (index, member) in members.iter().enumerate() {
            let name = format!("{label} {}", index + 1);
            let record = if let Value::Plane(plane) = member {
                GeometryRecord {
                    name: name.clone(),
                    layer: String::new(),
                    geometry: GeometryData::Plane { plane: *plane },
                    source: None,
                }
            } else {
                GeometryRecord::from_value(member, name.clone())
                    .ok_or("ExplodeBlock supports point, plane, curve, and mesh members.")?
            };
            let data = record.to_json()?;
            bytes = bytes.saturating_add(data.len());
            if bytes > 64 * 1024 * 1024 || results.len() == 10_000 {
                return Err(
                    "ExplodeBlock supports up to 10000 objects and 64 MiB per edit.".into(),
                );
            }
            let piece = recipe.add("imported_geometry");
            results.insert(piece);
            recipe.param(piece, "data", ParamValue::Text(data));
            recipe.param(piece, "label", ParamValue::Text(name));
            if matches!(member, Value::Mesh(_)) {
                recipe.param(piece, "preserve_normals", ParamValue::Bool(true));
            }
            if let Some(layer) = layer {
                recipe.param(
                    piece,
                    layers::LAYER_MEMBERSHIP,
                    ParamValue::Text(layer.to_hex()),
                );
            }
            if parent.is_some() {
                recipe.ops.push(groups::set_membership(piece, parent));
            }
        }
        recipe.param(*id, "__preview", ParamValue::Bool(false));
        recipe.param(*id, EXPLODED, ParamValue::Bool(true));
    }
    recipe.layout(doc);
    doc.end_gesture();
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        message: format!(
            "Exploded {} block instance(s) into {} object(s).",
            placements.len(),
            results.len()
        ),
        selection: results,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::execute as run;
    use mantis_chain::Identity;
    use mantis_kernel::Vec3;

    #[test]
    fn explodes_nested_placed_geometry_as_one_edit() {
        let mut doc =
            Document::new(Identity::from_secret_hex("explode", &"32".repeat(32)).unwrap());
        let empty = BTreeSet::new();
        let line = run(&mut doc, &empty, "Line 1 2 0 3 2 0").unwrap().selection;
        let mesh = run(&mut doc, &empty, "Box 1 2 3").unwrap().selection;
        let members = line.union(&mesh).copied().collect();
        let original = run(&mut doc, &members, "Block 1 2 0 Bracket")
            .unwrap()
            .selection;
        let rotated = run(
            &mut doc,
            &empty,
            "Insert 11 2 0 Bracket Rotation=90 Scale=2",
        )
        .unwrap()
        .selection;
        let nested = run(&mut doc, &rotated, "Block 11 2 0 Outer")
            .unwrap()
            .selection;
        let before = doc.graph.clone();
        let parts = run(&mut doc, &nested, "ExplodeBlock GroupOutput=Yes")
            .unwrap()
            .selection;
        let after = doc.graph.clone();
        assert_eq!(parts.len(), 2);
        assert!(original.iter().all(|id| doc.graph.nodes[id].preview()));
        assert!(nested
            .iter()
            .all(|id| !doc.graph.nodes[id].preview() && was_exploded(&doc.graph.nodes[id])));
        assert!(run(&mut doc, &nested, "ExplodeBlock").is_err());
        let parent = groups::parent(&doc.graph, *parts.first().unwrap()).unwrap();
        assert!(parts
            .iter()
            .all(|id| groups::parent(&doc.graph, *id) == Some(parent)));
        assert!(!doc
            .graph
            .edges
            .iter()
            .any(|edge| parts.contains(&edge.to.0)));
        doc.evaluate();
        let outputs: Vec<_> = parts
            .iter()
            .map(|id| &doc.last_eval.outputs[id][0])
            .collect();
        let curve = outputs
            .iter()
            .find_map(|value| match value {
                Value::Curve(curve) => Some(curve),
                _ => None,
            })
            .unwrap();
        assert!(curve.point_at(0.0).distance(Vec3::new(11.0, 2.0, 0.0)) < 1e-9);
        assert!(curve.point_at(1.0).distance(Vec3::new(11.0, 6.0, 0.0)) < 1e-9);
        let mesh = outputs
            .iter()
            .find_map(|value| match value {
                Value::Mesh(mesh) => Some(mesh),
                _ => None,
            })
            .unwrap();
        assert_eq!(mesh.triangle_count(), 12);
        doc.undo_pending().unwrap();
        assert_eq!(doc.graph, before);
        doc.redo_pending().unwrap();
        assert_eq!(doc.graph, after);

        let viewport = ViewportPanel::new();
        viewport
            .object_lock_command(&mut doc, &original, "Lock", &[])
            .unwrap();
        assert!(run(&mut doc, &empty, "ExplodeBlock AllBlocks").is_err());
        viewport
            .object_lock_command(&mut doc, &empty, "Unlock", &[])
            .unwrap();
        let all_parts = run(&mut doc, &empty, "ExplodeBlock AllBlocks")
            .unwrap()
            .selection;
        assert_eq!(all_parts.len(), 2);
        assert!(original.iter().all(|id| was_exploded(&doc.graph.nodes[id])));
        assert!(rotated.iter().all(|id| !was_exploded(&doc.graph.nodes[id])));
    }
}
