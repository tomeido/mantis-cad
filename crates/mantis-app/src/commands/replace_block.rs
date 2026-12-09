use super::{explode_block::was_exploded, named_block, validate_block_name, CommandResult};
use crate::state::Document;
use mantis_graph::{Evaluator, GraphOp, NodeId, ParamValue};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn execute(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
) -> Result<CommandResult, String> {
    let mut all = None;
    let mut name = Vec::new();
    for arg in args {
        if arg.contains('=') {
            if all.is_none() && arg.eq_ignore_ascii_case("All=Yes") {
                all = Some(true);
            } else if all.is_none() && arg.eq_ignore_ascii_case("All=No") {
                all = Some(false);
            } else {
                return Err(
                    "Use ReplaceBlock with a definition name and optional All=Yes or =No.".into(),
                );
            }
        } else {
            name.push(*arg);
        }
    }
    let requested = name.join(" ");
    validate_block_name(&requested)?;
    let graph = &doc.graph;
    let target = named_block(graph, &requested)?
        .ok_or_else(|| format!("No block named '{requested}' exists in this model."))?;
    let name = graph.nodes[&target].params["label"].as_text().unwrap();
    let links: BTreeMap<_, _> = graph
        .edges
        .iter()
        .filter(|edge| {
            edge.from.1 == 0
                && edge.to.1 == 0
                && graph
                    .nodes
                    .get(&edge.from.0)
                    .is_some_and(|node| node.type_name == "block_definition")
                && graph
                    .nodes
                    .get(&edge.to.0)
                    .is_some_and(|node| node.type_name == "block_instance" && !was_exploded(node))
        })
        .map(|edge| (edge.to.0, edge.from.0))
        .collect();
    let selection: BTreeSet<_> = selection
        .iter()
        .copied()
        .filter(|id| links.contains_key(id))
        .collect();
    if selection.is_empty() {
        return Err("Select one or more unlocked named block instances first.".into());
    }
    let original: BTreeSet<_> = selection.iter().map(|id| links[id]).collect();
    let changed: Vec<_> = links
        .into_iter()
        .filter(|(id, source)| {
            *source != target
                && (selection.contains(id) || (all == Some(true) && original.contains(source)))
        })
        .map(|(id, _)| id)
        .collect();
    if changed.is_empty() {
        return Ok(CommandResult {
            selection,
            message: format!("The selected instances already use '{name}'."),
        });
    }
    let operations: Vec<_> = changed
        .iter()
        .flat_map(|id| {
            [
                GraphOp::Connect {
                    from: (target, 0),
                    to: (*id, 0),
                },
                GraphOp::SetParam {
                    id: *id,
                    key: "label".into(),
                    value: ParamValue::Text(name.into()),
                },
            ]
        })
        .collect();
    let message = format!(
        "Replaced the definition of {} block instance(s) with '{name}'.",
        changed.len()
    );
    let mut trial = graph.clone();
    trial
        .apply_all(&operations)
        .map_err(|(_, error)| format!("ReplaceBlock: {error}"))?;
    let evaluated = Evaluator::new().evaluate(&trial, &doc.registry);
    for id in changed {
        if let Some(error) = evaluated.errors.get(&id) {
            return Err(format!("ReplaceBlock: {error}"));
        }
    }
    doc.end_gesture();
    doc.apply_ops(operations)?;
    Ok(CommandResult { selection, message })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::execute as run;
    use mantis_chain::Identity;
    use mantis_graph::Value;
    use mantis_kernel::Vec3;

    #[test]
    fn replacing_a_definition_retains_placement_and_updates_one_or_all_instances() {
        let mut doc =
            Document::new(Identity::from_secret_hex("replace", &"34".repeat(32)).unwrap());
        let empty = BTreeSet::new();
        let box_nodes = run(&mut doc, &empty, "Box 1 2 3").unwrap().selection;
        let initial = run(&mut doc, &box_nodes, "Block 0 0 0 Bracket")
            .unwrap()
            .selection;
        let placed = run(
            &mut doc,
            &empty,
            "Insert 11 2 0 Bracket Rotation=90 Scale=2",
        )
        .unwrap()
        .selection;
        let line = run(&mut doc, &empty, "Line 0 0 0 2 0 0").unwrap().selection;
        let alternate = run(&mut doc, &line, "Block 0 0 0 Alternate Frame")
            .unwrap()
            .selection;
        let before = doc.graph.clone();
        let result = run(&mut doc, &placed, "ReplaceBlock alternate frame").unwrap();
        assert_eq!(result.selection, placed);
        doc.evaluate();
        let instance_values = |doc: &Document, id: NodeId| -> Vec<Value> {
            let Value::List(items) = &doc.last_eval.outputs[&id][0] else {
                panic!("expected placed block")
            };
            items.clone()
        };
        let replacement = instance_values(&doc, *placed.first().unwrap());
        let [Value::Curve(curve)] = replacement.as_slice() else {
            panic!("expected replacement line")
        };
        assert!(curve.point_at(0.0).distance(Vec3::new(11.0, 2.0, 0.0)) < 1e-9);
        assert!(curve.point_at(1.0).distance(Vec3::new(11.0, 6.0, 0.0)) < 1e-9);
        assert!(matches!(
            instance_values(&doc, *initial.first().unwrap()).as_slice(),
            [Value::Mesh(_)]
        ));
        doc.undo_pending().unwrap();
        assert_eq!(doc.graph, before);
        run(&mut doc, &placed, "ReplaceBlock Alternate Frame All=Yes").unwrap();
        doc.evaluate();
        for id in initial.iter().chain(&placed).chain(&alternate) {
            assert!(matches!(
                instance_values(&doc, *id).as_slice(),
                [Value::Curve(_)]
            ));
        }
        let outer = run(&mut doc, &placed, "Block 11 2 0 Outer")
            .unwrap()
            .selection;
        assert_eq!(outer.len(), 1);
        let before_cycle = doc.graph.clone();
        assert!(run(&mut doc, &placed, "ReplaceBlock Outer").is_err());
        assert_eq!(doc.graph, before_cycle);
    }
}
