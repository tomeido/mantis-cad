use super::{collect_scene, layers::contains_geometry, ViewportPanel};
use crate::{state::Document, util::new_node_id};
use mantis_graph::{Graph, GraphOp, Node, NodeId, ParamValue};
use std::collections::BTreeSet;

pub(crate) const DEFINITION: &str = "__group_definition";
pub(crate) const MEMBERSHIP: &str = "__group";

fn is_group(node: &Node) -> bool {
    node.type_name == "panel"
        && node.params.get(DEFINITION).and_then(ParamValue::as_bool) == Some(true)
}

fn group_name(node: &Node) -> &str {
    node.params
        .get("label")
        .and_then(ParamValue::as_text)
        .unwrap_or("")
}

pub(crate) fn names(graph: &Graph) -> BTreeSet<&str> {
    graph
        .nodes
        .values()
        .filter(|node| is_group(node))
        .map(group_name)
        .collect()
}

pub(crate) fn parent(graph: &Graph, node: NodeId) -> Option<NodeId> {
    let parent = NodeId::from_hex(graph.nodes.get(&node)?.params.get(MEMBERSHIP)?.as_text()?)?;
    graph.nodes.get(&parent).filter(|node| is_group(node))?;
    Some(parent)
}

fn ancestors(graph: &Graph, node: NodeId) -> Vec<NodeId> {
    let Some(mut group) = parent(graph, node) else {
        return Vec::new();
    };
    let mut visited = BTreeSet::from([node]);
    let mut groups = Vec::new();
    loop {
        if !visited.insert(group) {
            return Vec::new();
        }
        groups.push(group);
        let Some(next) = parent(graph, group) else {
            return groups;
        };
        group = next;
    }
}

fn root_group(graph: &Graph, node: NodeId) -> Option<NodeId> {
    ancestors(graph, node).last().copied()
}

pub(crate) fn set_membership(node: NodeId, group: Option<NodeId>) -> GraphOp {
    GraphOp::SetParam {
        id: node,
        key: MEMBERSHIP.into(),
        value: ParamValue::Text(group.map_or_else(String::new, |id| id.to_hex())),
    }
}

fn group_label(node: NodeId, name: String) -> GraphOp {
    GraphOp::SetParam {
        id: node,
        key: "label".into(),
        value: ParamValue::Text(name),
    }
}

fn valid_name(name: &str, names: &BTreeSet<&str>) -> Result<(), String> {
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err("Use a group name with 1 to 64 characters.".into());
    }
    if names.contains(name) {
        return Err(format!("Group ‘{name}’ already exists."));
    }
    Ok(())
}

impl ViewportPanel {
    pub(crate) fn picked_group(&self, graph: &Graph, node: NodeId) -> BTreeSet<NodeId> {
        let Some(root) = root_group(graph, node) else {
            return BTreeSet::from([node]);
        };
        self.scene
            .iter()
            .filter(|item| !item.locked)
            .map(|item| item.node)
            .filter(|id| root_group(graph, *id) == Some(root))
            .collect()
    }

    pub(crate) fn group_command(
        &self,
        doc: &mut Document,
        selection: &BTreeSet<NodeId>,
        command: &str,
        options: &[&str],
    ) -> Result<(BTreeSet<NodeId>, String), String> {
        let requested = options.join(" ");
        let graph = doc.display_graph();
        let names = names(graph);
        if command == "SelGroup" {
            if requested.is_empty() {
                let message = if names.is_empty() {
                    "No object groups yet.".into()
                } else {
                    format!(
                        "Object groups · {}",
                        names.into_iter().collect::<Vec<_>>().join(", ")
                    )
                };
                return Ok((selection.clone(), message));
            }
            let group = graph
                .nodes
                .values()
                .find(|node| is_group(node) && group_name(node) == requested)
                .map(|node| node.id)
                .ok_or_else(|| format!("Group ‘{requested}’ does not exist."))?;
            doc.evaluate();
            let graph = doc.display_graph();
            let members: BTreeSet<_> =
                collect_scene(graph, &doc.last_eval, &self.object_visibility)
                    .into_iter()
                    .filter(|item| !item.locked && ancestors(graph, item.node).contains(&group))
                    .map(|item| item.node)
                    .collect();
            let count = members.len();
            return Ok((
                members,
                format!("Selected {count} objects from ‘{requested}’."),
            ));
        }
        if !doc.editable() {
            return Err("History is read-only; return to the latest block first.".into());
        }
        if command == "Group" {
            let name = if requested.is_empty() {
                (1..)
                    .map(|index| format!("Group{index}"))
                    .find(|name| !names.contains(name.as_str()))
                    .expect("a finite graph cannot use every group name")
            } else {
                valid_name(&requested, &names)?;
                requested
            };
            doc.evaluate();
            let graph = &doc.graph;
            let members: BTreeSet<_> = selection
                .iter()
                .copied()
                .filter(|id| {
                    graph.nodes.get(id).is_some_and(is_group)
                        || doc.last_eval.outputs.get(id).is_some_and(|outputs| {
                            outputs.iter().any(|value| contains_geometry(value, 0))
                        })
                })
                .map(|id| root_group(graph, id).unwrap_or(id))
                .collect();
            if members.len() < 2 {
                return Err("Select at least two objects or groups to group.".into());
            }
            let group = new_node_id();
            let left = graph
                .nodes
                .values()
                .map(|node| node.pos.0 + 240.0)
                .fold(0., f32::max);
            let mut ops = vec![
                GraphOp::AddNode {
                    id: group,
                    type_name: "panel".into(),
                    pos: (left, 0.0),
                },
                GraphOp::SetParam {
                    id: group,
                    key: DEFINITION.into(),
                    value: ParamValue::Bool(true),
                },
                group_label(group, name.clone()),
            ];
            ops.extend(members.iter().map(|&id| set_membership(id, Some(group))));
            doc.apply_ops(ops)?;
            return Ok((selection.clone(), format!("Created group ‘{name}’.")));
        }
        let selected: BTreeSet<_> = selection
            .iter()
            .filter_map(|&id| {
                root_group(graph, id).or_else(|| {
                    graph
                        .nodes
                        .get(&id)
                        .filter(|node| is_group(node))
                        .map(|node| node.id)
                })
            })
            .collect();
        if selected.is_empty() {
            return Err("Select one or more groups first.".into());
        }
        if command == "SetGroupName" {
            if selected.len() != 1 {
                return Err("Select one group to rename.".into());
            }
            let group = *selected.first().unwrap();
            if group_name(&graph.nodes[&group]) != requested {
                valid_name(&requested, &names)?;
                doc.apply_op(group_label(group, requested.clone()))?;
            }
            return Ok((selection.clone(), format!("Group name is ‘{requested}’.")));
        }
        if !requested.is_empty() {
            return Err("Use Ungroup or UngroupAll with the selected groups.".into());
        }
        let mut remove = selected.clone();
        if command == "UngroupAll" {
            remove.extend(
                graph
                    .nodes
                    .values()
                    .filter(|node| is_group(node))
                    .filter(|node| {
                        root_group(graph, node.id).is_some_and(|root| selected.contains(&root))
                    })
                    .map(|node| node.id),
            );
        }
        let mut ops: Vec<_> = graph
            .nodes
            .keys()
            .filter(|&id| !remove.contains(id))
            .filter(|&&id| parent(graph, id).is_some_and(|group| remove.contains(&group)))
            .map(|&id| set_membership(id, None))
            .collect();
        ops.extend(remove.iter().map(|&id| GraphOp::RemoveNode { id }));
        doc.apply_ops(ops)?;
        let retained = selection.difference(&remove).copied().collect();
        Ok((retained, format!("Removed {} groups.", remove.len())))
    }
}
