use super::{collect_scene, ViewportPanel};
use crate::state::Document;
use mantis_graph::{Graph, GraphOp, Node, NodeId, ParamValue};
use std::borrow::Cow;
use std::collections::BTreeSet;

const LOCKED: &str = "__object_locked";

pub(super) fn is_locked(node: &Node) -> bool {
    node.params.get(LOCKED).and_then(ParamValue::as_bool) == Some(true)
}

pub(crate) fn unlocked_selection<'a>(
    graph: &Graph,
    selection: &'a BTreeSet<NodeId>,
) -> Cow<'a, BTreeSet<NodeId>> {
    let unlocked = |id: &NodeId| !graph.nodes.get(id).is_some_and(is_locked);
    if selection.iter().all(unlocked) {
        Cow::Borrowed(selection)
    } else {
        Cow::Owned(selection.iter().copied().filter(unlocked).collect())
    }
}

impl ViewportPanel {
    pub(crate) fn object_lock_command(
        &self,
        doc: &mut Document,
        selection: &BTreeSet<NodeId>,
        command: &str,
        options: &[&str],
    ) -> Result<(BTreeSet<NodeId>, String), String> {
        if !doc.editable() {
            return Err("Return to the latest block to change object locks.".into());
        }
        if !options.is_empty() {
            return Err(format!("{command} takes no arguments."));
        }
        let (nodes, locked, verb) = match command {
            "Lock" => {
                doc.evaluate();
                let nodes: BTreeSet<_> =
                    collect_scene(&doc.graph, &doc.last_eval, &self.object_visibility)
                        .into_iter()
                        .filter(|item| !item.locked && selection.contains(&item.node))
                        .map(|item| item.node)
                        .collect();
                if nodes.is_empty() {
                    return Err("Select one or more unlocked visible objects first.".into());
                }
                (nodes, true, "Locked")
            }
            "Unlock" => (
                doc.graph
                    .nodes
                    .values()
                    .filter(|node| is_locked(node))
                    .map(|node| node.id)
                    .collect(),
                false,
                "Unlocked",
            ),
            _ => return Err("Use Lock or Unlock.".into()),
        };
        let ops = nodes
            .iter()
            .map(|&id| GraphOp::SetParam {
                id,
                key: LOCKED.into(),
                value: ParamValue::Bool(locked),
            })
            .collect();
        let count = doc.apply_ops(ops)?;
        let selection = unlocked_selection(&doc.graph, selection).into_owned();
        Ok((selection, format!("{verb} {count} object(s).")))
    }
}
