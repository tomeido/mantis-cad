use super::{collect_scene, SceneItem, ViewportPanel};
use crate::state::Document;
use crate::util::new_node_id;
use mantis_graph::{Graph, GraphOp, Node, NodeId, ParamValue, Value};
use std::collections::BTreeSet;

pub(crate) const LAYER_COMPONENT: &str = "model_layer";
pub(crate) const LAYER_MEMBERSHIP: &str = "__layer";
const LAYER_HIDDEN: &str = "__layer_hidden";
const LAYER_COLOR: &str = "__layer_color";
pub(crate) const DEFAULT_LAYER: &str = "Default";
pub(super) const PICK_LAYER_HINT: &str = "Click an object on the layer to select · Esc cancel";
const LAYER_HELP: &str =
    "Use Layer add, current, show, hide, select, color, rename, or delete with a name.";

fn is_definition(node: &Node) -> bool {
    node.type_name == LAYER_COMPONENT
}

pub(crate) fn name(node: &Node) -> String {
    node.params
        .get("label")
        .and_then(ParamValue::as_text)
        .filter(|label| !label.trim().is_empty())
        .map_or_else(|| format!("Layer {}", node.id), str::to_owned)
}

pub(crate) fn membership(graph: &Graph, node: &Node) -> Option<NodeId> {
    let id = node.params.get(LAYER_MEMBERSHIP)?.as_text()?;
    let id = NodeId::from_hex(id)?;
    graph.nodes.get(&id).filter(|layer| is_definition(layer))?;
    Some(id)
}

fn layer_members(graph: &Graph, scene: &[SceneItem], layer: Option<NodeId>) -> BTreeSet<NodeId> {
    scene
        .iter()
        .filter(|item| !item.locked)
        .map(|item| item.node)
        .filter(|node| {
            graph
                .nodes
                .get(node)
                .is_some_and(|node| membership(graph, node) == layer)
        })
        .collect()
}

pub(crate) fn visible(graph: &Graph, layer: NodeId) -> bool {
    !graph
        .nodes
        .get(&layer)
        .and_then(|definition| definition.params.get(LAYER_HIDDEN))
        .and_then(ParamValue::as_bool)
        .unwrap_or(false)
}

fn parse_color(value: &str) -> Option<[u8; 3]> {
    let digits = value.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let rgb = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some([rgb[1], rgb[2], rgb[3]])
}

pub(crate) fn color(graph: &Graph, layer: NodeId) -> Option<[u8; 3]> {
    let value = graph
        .nodes
        .get(&layer)?
        .params
        .get(LAYER_COLOR)?
        .as_text()?;
    parse_color(value)
}

pub(crate) fn entries(graph: &Graph) -> Vec<(NodeId, String)> {
    let mut result: Vec<_> = graph
        .nodes
        .values()
        .filter(|node| is_definition(node))
        .map(|node| (node.id, name(node)))
        .collect();
    result.sort_by(|(a, a_name), (b, b_name)| {
        a_name
            .to_lowercase()
            .cmp(&b_name.to_lowercase())
            .then(a.cmp(b))
    });
    result
}

pub(crate) fn definition_ops(id: NodeId, name: String, pos: (f32, f32)) -> [GraphOp; 2] {
    [
        GraphOp::AddNode {
            id,
            type_name: LAYER_COMPONENT.into(),
            pos,
        },
        GraphOp::SetParam {
            id,
            key: "label".into(),
            value: ParamValue::Text(name),
        },
    ]
}

pub(crate) fn visibility_op(id: NodeId, visible: bool) -> GraphOp {
    GraphOp::SetParam {
        id,
        key: LAYER_HIDDEN.into(),
        value: ParamValue::Bool(!visible),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn color_op(id: NodeId, color: [u8; 3]) -> GraphOp {
    let [red, green, blue] = color;
    GraphOp::SetParam {
        id,
        key: LAYER_COLOR.into(),
        value: ParamValue::Text(format!("#{red:02x}{green:02x}{blue:02x}")),
    }
}

fn lookup(graph: &Graph, requested: &str) -> Result<Option<NodeId>, String> {
    if requested.eq_ignore_ascii_case(DEFAULT_LAYER) {
        return Ok(None);
    }
    let requested_key = requested.to_lowercase();
    let mut matches = graph
        .nodes
        .values()
        .filter(|node| is_definition(node) && name(node).to_lowercase() == requested_key);
    let layer = matches
        .next()
        .ok_or_else(|| format!("Layer ‘{requested}’ was not found."))?;
    if matches.next().is_some() {
        return Err(format!("More than one layer is named ‘{requested}’."));
    }
    Ok(Some(layer.id))
}

fn check_new_name(graph: &Graph, label: &str, except: Option<NodeId>) -> Result<(), String> {
    if label.is_empty()
        || label.chars().count() > 64
        || label
            .chars()
            .any(|character| character.is_control() || character == '|')
    {
        return Err("Use a layer name with 1 to 64 characters, excluding |.".into());
    }
    let key = label.to_lowercase();
    if label.eq_ignore_ascii_case(DEFAULT_LAYER)
        || graph.nodes.values().any(|node| {
            Some(node.id) != except && is_definition(node) && name(node).to_lowercase() == key
        })
    {
        return Err(format!("Layer ‘{label}’ already exists."));
    }
    Ok(())
}

pub(crate) fn contains_geometry(value: &Value, depth: usize) -> bool {
    match value {
        Value::Mesh(_)
        | Value::Curve(_)
        | Value::Vector(_)
        | Value::AnnotationDot(_)
        | Value::AlignedDimension(_)
        | Value::RadialDimension(_)
        | Value::AngularDimension(_)
        | Value::OrdinateDimension(_)
        | Value::LeaderAnnotation(_)
        | Value::PlanarText(_) => true,
        Value::List(items) if depth < 8 => {
            items.iter().any(|item| contains_geometry(item, depth + 1))
        }
        _ => false,
    }
}

impl ViewportPanel {
    pub(crate) fn select_layer_command(
        &mut self,
        doc: &mut Document,
        selection: &BTreeSet<NodeId>,
        command: &str,
        args: &[&str],
    ) -> Result<(BTreeSet<NodeId>, String), String> {
        let graph = doc.display_graph();
        let (layer, label) = if command == "SelLayerNumber" {
            let [number] = args else {
                return Err("Use SelLayerNumber with a layer number from Layer list.".into());
            };
            let number = number
                .parse::<usize>()
                .map_err(|_| "Use a non-negative layer number.")?;
            if number == 0 {
                (None, DEFAULT_LAYER.to_owned())
            } else {
                let (id, label) = entries(graph)
                    .into_iter()
                    .nth(number - 1)
                    .ok_or_else(|| format!("Layer number {number} was not found."))?;
                (Some(id), label)
            }
        } else if args.is_empty() || matches!(args, [option] if option.eq_ignore_ascii_case("Pick"))
        {
            if !self.scene.iter().any(|item| !item.locked) {
                return Err("Show an unlocked object before picking a layer.".into());
            }
            self.cancel_drawing();
            self.layer_pick = true;
            return Ok((selection.clone(), PICK_LAYER_HINT.into()));
        } else {
            let label = args.join(" ");
            (lookup(graph, &label)?, label)
        };
        self.layer_pick = false;
        Ok(self.select_visible_layer(doc, layer, &label))
    }

    pub(crate) fn select_picked_layer(
        &self,
        graph: &Graph,
        node: NodeId,
    ) -> Option<BTreeSet<NodeId>> {
        let layer = membership(graph, graph.nodes.get(&node)?);
        Some(layer_members(graph, &self.scene, layer))
    }

    fn select_visible_layer(
        &self,
        doc: &mut Document,
        layer: Option<NodeId>,
        label: &str,
    ) -> (BTreeSet<NodeId>, String) {
        doc.evaluate();
        let graph = doc.display_graph();
        let scene = collect_scene(graph, &doc.last_eval, &self.object_visibility);
        let selection = layer_members(graph, &scene, layer);
        let message = format!(
            "Selected {} visible object(s) on ‘{label}’.",
            selection.len()
        );
        (selection, message)
    }

    pub(crate) fn active_layer(&self, graph: &Graph) -> Option<NodeId> {
        self.current_layer
            .filter(|id| graph.nodes.get(id).is_some_and(is_definition) && visible(graph, *id))
    }

    pub(crate) fn set_layer_visibility(
        &mut self,
        doc: &mut Document,
        selection: &BTreeSet<NodeId>,
        id: NodeId,
        show: bool,
    ) -> Result<(BTreeSet<NodeId>, String), String> {
        let layer = doc
            .graph
            .nodes
            .get(&id)
            .filter(|node| is_definition(node))
            .ok_or("The layer no longer exists.")?;
        let name = name(layer);
        let mut selection = selection.clone();
        if visible(&doc.graph, id) != show {
            doc.apply_op(visibility_op(id, show))?;
        }
        if !show {
            if self.current_layer == Some(id) {
                self.current_layer = None;
            }
            selection.retain(|node| {
                doc.graph
                    .nodes
                    .get(node)
                    .is_none_or(|node| membership(&doc.graph, node) != Some(id))
            });
        }
        let state = if show { "visible" } else { "hidden" };
        Ok((selection, format!("Layer ‘{name}’ is {state}.")))
    }

    pub(crate) fn change_layer(
        &self,
        doc: &mut Document,
        selection: &BTreeSet<NodeId>,
        requested: &str,
    ) -> Result<(BTreeSet<NodeId>, String), String> {
        if !doc.editable() {
            return Err("Return to the latest block to change layers.".into());
        }
        let layer = if requested.is_empty() {
            self.active_layer(&doc.graph)
        } else {
            lookup(&doc.graph, requested)?
        };
        let label = layer.map_or_else(
            || DEFAULT_LAYER.to_owned(),
            |id| name(&doc.graph.nodes[&id]),
        );
        doc.evaluate();
        if selection.is_empty()
            || selection.iter().any(|id| {
                !doc.last_eval
                    .outputs
                    .get(id)
                    .is_some_and(|values| values.iter().any(|value| contains_geometry(value, 0)))
            })
        {
            return Err("Select geometry nodes to change their layer.".into());
        }
        let ops = selection
            .iter()
            .filter_map(|&id| {
                let current = membership(&doc.graph, &doc.graph.nodes[&id]);
                (current != layer).then(|| GraphOp::SetParam {
                    id,
                    key: LAYER_MEMBERSHIP.into(),
                    value: ParamValue::Text(layer.map(NodeId::to_hex).unwrap_or_default()),
                })
            })
            .collect();
        let count = doc.apply_ops(ops)?;
        let filtered = if layer.is_some_and(|id| !visible(&doc.graph, id)) {
            BTreeSet::new()
        } else {
            selection.clone()
        };
        Ok((
            filtered,
            format!("Moved {count} object(s) to layer ‘{label}’."),
        ))
    }

    pub(crate) fn layer_command(
        &mut self,
        doc: &mut Document,
        selection: &BTreeSet<NodeId>,
        args: &[&str],
    ) -> Result<(BTreeSet<NodeId>, String), String> {
        if args.is_empty() || matches!(args, [action] if action.eq_ignore_ascii_case("list")) {
            let details = std::iter::once((None, DEFAULT_LAYER.into()))
                .chain(
                    entries(doc.display_graph())
                        .into_iter()
                        .map(|(id, name)| (Some(id), name)),
                )
                .map(|(id, name)| {
                    if id == self.active_layer(doc.display_graph()) {
                        format!("{name} (current)")
                    } else if id.is_some_and(|id| !visible(doc.display_graph(), id)) {
                        format!("{name} (hidden)")
                    } else {
                        name
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            return Ok((selection.clone(), details));
        }
        let Some((action, words)) = args.split_first().filter(|(_, words)| !words.is_empty())
        else {
            return Err(LAYER_HELP.into());
        };
        let requested = words.join(" ");
        let message = match action.to_ascii_lowercase().as_str() {
            "add" | "new" => {
                check_new_name(&doc.graph, &requested, None)?;
                let id = new_node_id();
                let x = doc
                    .graph
                    .nodes
                    .values()
                    .map(|node| node.pos.0 + 240.0)
                    .fold(0.0_f32, f32::max);
                doc.apply_ops(definition_ops(id, requested.clone(), (x, 0.0)).into())?;
                format!("Created layer ‘{requested}’.")
            }
            "current" => {
                let layer = lookup(doc.display_graph(), &requested)?;
                if layer.is_some_and(|id| !visible(doc.display_graph(), id)) {
                    return Err("Show the layer before making it current.".into());
                }
                self.current_layer = layer;
                format!("Current layer is ‘{requested}’.")
            }
            "show" | "hide" => {
                let layer = lookup(doc.display_graph(), &requested)?
                    .ok_or("The default layer is always visible.")?;
                return self.set_layer_visibility(
                    doc,
                    selection,
                    layer,
                    action.eq_ignore_ascii_case("show"),
                );
            }
            "select" => {
                let layer = lookup(doc.display_graph(), &requested)?;
                return Ok(self.select_visible_layer(doc, layer, &requested));
            }
            "color" => {
                let (value, name) = words
                    .split_last()
                    .filter(|(_, name)| !name.is_empty())
                    .ok_or("Use Layer color Name #RRGGBB or Layer color Name default.")?;
                let requested = name.join(" ");
                let id = lookup(&doc.graph, &requested)?.ok_or("Choose a named layer.")?;
                let value = if value.eq_ignore_ascii_case("default") {
                    String::new()
                } else if parse_color(value).is_some() {
                    value.to_ascii_lowercase()
                } else {
                    return Err("Use a hexadecimal color in the form #RRGGBB, or default.".into());
                };
                let current = doc.graph.nodes[&id]
                    .params
                    .get(LAYER_COLOR)
                    .and_then(ParamValue::as_text)
                    .unwrap_or_default();
                if current != value {
                    doc.apply_op(GraphOp::SetParam {
                        id,
                        key: LAYER_COLOR.into(),
                        value: ParamValue::Text(value),
                    })?;
                }
                format!("Updated the color of layer ‘{requested}’.")
            }
            "rename" => {
                let split = words
                    .iter()
                    .position(|word| *word == "|")
                    .ok_or("Use Layer rename Old name | New name.")?;
                let old_name = words[..split].join(" ");
                let new_name = words[split + 1..].join(" ");
                let id =
                    lookup(&doc.graph, &old_name)?.ok_or("The default layer cannot be renamed.")?;
                check_new_name(&doc.graph, &new_name, Some(id))?;
                doc.apply_op(GraphOp::SetParam {
                    id,
                    key: "label".into(),
                    value: ParamValue::Text(new_name.clone()),
                })?;
                format!("Renamed layer ‘{new_name}’.")
            }
            "delete" => {
                let id = lookup(&doc.graph, &requested)?
                    .ok_or("The default layer cannot be deleted.")?;
                if doc
                    .graph
                    .nodes
                    .values()
                    .any(|node| membership(&doc.graph, node) == Some(id))
                {
                    return Err("Move the layer’s objects before deleting it.".into());
                }
                doc.apply_op(GraphOp::RemoveNode { id })?;
                if self.current_layer == Some(id) {
                    self.current_layer = None;
                }
                let mut selection = selection.clone();
                selection.remove(&id);
                return Ok((selection, format!("Deleted layer ‘{requested}’.")));
            }
            _ => return Err(LAYER_HELP.into()),
        };
        Ok((selection.clone(), message))
    }
}
