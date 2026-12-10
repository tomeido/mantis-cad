use super::collect_value;
use crate::state::Document;
use mantis_graph::{geometry::GeometryRecord, Graph, Node, NodeId, ParamValue, Value};
use mantis_kernel::{Mat4, Vec3};
use serde::Serialize;
use std::collections::BTreeMap;

pub(super) type Connections = BTreeMap<(NodeId, u16), (NodeId, u16)>;

#[derive(Default, Serialize)]
pub(super) struct Blocks {
    pub(super) definitions: BTreeMap<String, Definition>,
    pub(super) placements: Vec<Placement>,
}

#[derive(Serialize)]
pub(super) struct Definition {
    name: String,
    pub(super) members: Vec<GeometryRecord>,
}

#[derive(Serialize)]
pub(super) struct Placement {
    definition: String,
    name: String,
    pub(super) layer: String,
    transform: Mat4,
}

impl Blocks {
    pub(super) fn placement(
        &mut self,
        doc: &Document,
        graph: &Graph,
        node: &Node,
        connections: &Connections,
        budget: &mut usize,
    ) -> Result<Option<Placement>, String> {
        if node.type_name != "block_instance" {
            return Ok(None);
        }
        let Some((definition_id, 0)) = connections.get(&(node.id, 0)).copied() else {
            return Ok(None);
        };
        let Some(definition) = graph
            .nodes
            .get(&definition_id)
            .filter(|node| node.type_name == "block_definition")
        else {
            return Ok(None);
        };
        let Some(name) = definition
            .params
            .get("label")
            .and_then(ParamValue::as_text)
            .filter(|name| !name.trim().is_empty())
        else {
            return Ok(None);
        };
        let input = |port| {
            let (source, output) = connections.get(&(node.id, port))?;
            doc.last_eval.outputs.get(source)?.get(usize::from(*output))
        };
        let position = match input(1) {
            Some(Value::Vector(point)) => *point,
            None => Vec3::ZERO,
            _ => return Ok(None),
        };
        let rotation = match input(2) {
            Some(Value::Number(angle)) => *angle,
            None => 0.0,
            _ => return Ok(None),
        };
        let scale = match input(3) {
            Some(Value::Number(scale)) => *scale,
            None => 1.0,
            _ => return Ok(None),
        };
        let key = definition_id.to_hex();
        if let std::collections::btree_map::Entry::Vacant(entry) =
            self.definitions.entry(key.clone())
        {
            let Some(Value::List(items)) = doc
                .last_eval
                .outputs
                .get(&definition_id)
                .and_then(|values| values.first())
            else {
                return Ok(None);
            };
            let mut members = Vec::new();
            for value in items {
                collect_value(value, name, &mut members, budget, 0, true)?;
            }
            if members.is_empty() {
                return Ok(None);
            }
            entry.insert(Definition {
                name: name.into(),
                members,
            });
        }
        let transform = Mat4::translation(position)
            * Mat4::rotation_axis(Vec3::ZERO, Vec3::Z, rotation)
            * Mat4::scaling_uniform(Vec3::ZERO, scale);
        let name = node
            .params
            .get("label")
            .and_then(ParamValue::as_text)
            .unwrap_or(name);
        Ok(Some(Placement {
            definition: key,
            name: name.into(),
            layer: String::new(),
            transform,
        }))
    }
}
