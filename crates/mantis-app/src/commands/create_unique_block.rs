use super::{block_instance_links, named_block, validate_block_name, CommandResult, Recipe};
use crate::state::Document;
use mantis_graph::{GraphOp, NodeId, ParamValue};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn execute(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
) -> Result<CommandResult, String> {
    let graph = &doc.graph;
    let selected: Vec<_> = block_instance_links(graph)
        .filter(|(instance, _)| selection.contains(instance))
        .collect();
    let Some(&(_, source)) = selected.first() else {
        return Err("Select one or more unlocked instances of the same block first.".into());
    };
    if selected.iter().any(|(_, id)| *id != source) {
        return Err("The selected instances must share one block definition.".into());
    }
    let name = if args.is_empty() {
        let original = graph.nodes[&source]
            .params
            .get("label")
            .and_then(ParamValue::as_text)
            .unwrap_or("Block");
        let original: String = original.chars().take(80).collect();
        (1..)
            .map(|n| {
                if n == 1 {
                    format!("{original} Copy")
                } else {
                    format!("{original} Copy {n}")
                }
            })
            .find(|name| matches!(named_block(graph, name), Ok(None)))
            .expect("a finite graph cannot use all block names")
    } else {
        args.join(" ")
    };
    validate_block_name(&name)?;
    if named_block(graph, &name)?.is_some() {
        return Err(format!("A block named '{name}' already exists."));
    }

    let mut upstream = BTreeMap::<NodeId, Vec<NodeId>>::new();
    for edge in &graph.edges {
        upstream.entry(edge.to.0).or_default().push(edge.from.0);
    }
    let mut originals = BTreeSet::new();
    let mut remaining = vec![source];
    while let Some(id) = remaining.pop() {
        if id != source && graph.nodes[&id].type_name == "block_definition" {
            continue;
        }
        if originals.insert(id) {
            remaining.extend(upstream.get(&id).into_iter().flatten().copied());
        }
    }

    let mut recipe = Recipe::default();
    let copies: BTreeMap<_, _> = originals
        .into_iter()
        .map(|id| (id, recipe.add(&graph.nodes[&id].type_name)))
        .collect();
    for (&original, &copy) in &copies {
        for (key, value) in &graph.nodes[&original].params {
            if key != "__preview" && (original != source || key != "label") {
                recipe.param(copy, key, value.clone());
            }
        }
        recipe.param(copy, "__preview", ParamValue::Bool(false));
    }
    for edge in &graph.edges {
        if let Some(&to) = copies.get(&edge.to.0) {
            let from = copies.get(&edge.from.0).copied().unwrap_or(edge.from.0);
            recipe.ops.push(GraphOp::Connect {
                from: (from, edge.from.1),
                to: (to, edge.to.1),
            });
        }
    }
    let definition = copies[&source];
    recipe.param(definition, "label", ParamValue::Text(name.clone()));
    let mut selection = BTreeSet::new();
    for (id, _) in selected {
        recipe.wire(definition, id, 0);
        recipe.param(id, "label", ParamValue::Text(name.clone()));
        selection.insert(id);
    }
    recipe.layout(doc);
    doc.end_gesture();
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection,
        message: format!("Created independent block definition '{name}'."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::execute as run;
    use mantis_chain::Identity;
    use mantis_graph::Value;

    #[test]
    fn cloned_definition_can_change_without_affecting_the_original_instance() {
        let mut doc = Document::new(Identity::from_secret_hex("unique", &"35".repeat(32)).unwrap());
        let empty = BTreeSet::new();
        let source = run(&mut doc, &empty, "Line 0 0 0 2 0 0").unwrap().selection;
        let original = run(&mut doc, &source, "Block 0 0 0 Bracket")
            .unwrap()
            .selection;
        let placed = run(&mut doc, &empty, "Insert 11 0 0 Bracket Scale=2")
            .unwrap()
            .selection;
        let before = doc.graph.clone();
        let result = run(&mut doc, &placed, "CreateUniqueBlock Alternate").unwrap();
        assert_eq!(result.selection, placed);
        let after = doc.graph.clone();
        doc.undo_pending().unwrap();
        assert_eq!(doc.graph, before);
        doc.redo_pending().unwrap();
        assert_eq!(doc.graph, after);

        let copied_definition = named_block(&doc.graph, "Alternate").unwrap().unwrap();
        let source_at = |id, port| {
            doc.graph
                .edges
                .iter()
                .find(|edge| edge.to == (id, port))
                .unwrap()
                .from
                .0
        };
        let cloned_line = source_at(copied_definition, 0);
        assert_ne!(cloned_line, *source.first().unwrap());
        let cloned_end = source_at(cloned_line, 1);
        let cloned_x = source_at(cloned_end, 0);
        doc.apply_op(GraphOp::SetParam {
            id: cloned_x,
            key: "value".into(),
            value: ParamValue::Number(3.0),
        })
        .unwrap();
        doc.evaluate();
        let length = |id| {
            let Value::List(items) = &doc.last_eval.outputs[&id][0] else {
                panic!("expected placed geometry")
            };
            let [Value::Curve(curve)] = items.as_slice() else {
                panic!("expected one line")
            };
            curve.point_at(0.0).distance(curve.point_at(1.0))
        };
        assert_eq!(length(*original.first().unwrap()), 2.0);
        assert_eq!(length(*placed.first().unwrap()), 6.0);
    }
}
