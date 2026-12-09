//! Document state: chain + working graph + pending ops + evaluator.
//!
//! EVERY structural edit goes through [`Document::apply_op`]; interactive
//! gestures (slider drags, node drags) go through the live/gesture helpers so
//! the pending op list contains exactly one coalesced op per gesture.

use mantis_chain::{Block, Chain, ChainError, Identity};
use mantis_graph::{
    EvalOutput, Evaluator, Graph, GraphError, GraphOp, NodeId, ParamValue, Registry,
};
use mantis_protocol::ChainId;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct ChainSizes {
    head: String,
    blocks: Vec<usize>,
    block_bytes: usize,
    ops: usize,
}

/// An in-flight interactive gesture whose intermediate states must NOT be
/// recorded as ops.
enum Gesture {
    /// A slider/dragvalue/textedit gesture on one (node, param key).
    Param {
        id: NodeId,
        key: String,
        start: Option<ParamValue>,
        last: ParamValue,
    },
    /// Dragging one or more nodes; start positions keyed by node.
    Move { start: BTreeMap<NodeId, (f32, f32)> },
}

/// Result of merging remote blocks into the local document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MergeReport {
    /// Blocks appended to the local chain.
    pub appended: usize,
    /// Pending ops dropped because they no longer applied after the merge.
    pub dropped: usize,
}

/// The whole mutable state of one MantisCAD session.
pub struct Document {
    /// The op-log. Source of truth; starts as `Chain::new()` (genesis only).
    pub chain: Chain,
    /// Working graph = replay of chain + pending ops (+ live gesture state).
    pub graph: Graph,
    /// Uncommitted ops, in order. `chain.replay() + pending` == `graph`
    /// (modulo an in-flight gesture, which is finalized before commit).
    pub pending: Vec<GraphOp>,
    /// Pending operations that could not be replayed after a remote update.
    /// Kept separately so a conflict is recoverable instead of silently lost.
    pub recovery_ops: Vec<GraphOp>,
    /// Pending-op offsets before each user edit. The ledger is append-only
    /// between commits, so offsets avoid quadratic copies of the entire log.
    /// History stops at a commit: signed blocks are never rewritten by Undo.
    undo_history: Vec<usize>,
    /// Only the operation batches removed by Undo, available to Redo.
    redo_history: Vec<Vec<GraphOp>>,
    /// The most recent geometry edit in this session retained across a commit.
    last_sealed_model_edit: BTreeSet<NodeId>,
    pub evaluator: Evaluator,
    pub registry: Registry,
    pub identity: Identity,
    /// Output of the most recent evaluation of the *displayed* graph.
    pub last_eval: EvalOutput,
    /// Time travel: `Some(i)` = read-only view of the chain replayed through
    /// block `i`. `None` = head (editable).
    view_index: Option<usize>,
    view_graph: Option<Graph>,
    gesture: Option<Gesture>,
    /// Set whenever displayed geometry may have changed; the viewport drains
    /// it to rebuild GPU batches.
    scene_dirty: bool,
    /// Navigation and layout frames reuse the complete evaluated output,
    /// including lists, without traversing or cloning the graph's cache.
    eval_dirty: bool,
    /// Changes to the durable operation ledger. Live gesture frames do not
    /// count until their final operation is recorded.
    persistence_revision: u64,
    /// Signed blocks are immutable; their JSON sizes need measuring once.
    chain_sizes: RefCell<ChainSizes>,
}

impl Document {
    #[cfg(test)]
    pub fn new(identity: Identity) -> Document {
        Self::with_chain(identity, Chain::new())
    }

    /// Create a new personal workspace with an isolated v2 genesis. Legacy
    /// snapshots still restore through `restore`; only newly authored work
    /// uses scoped chains.
    pub fn new_scoped(identity: Identity) -> Result<Document, String> {
        let chain_id = ChainId::generate().map_err(|error| error.to_string())?;
        let chain = Chain::new_scoped(chain_id.as_str())
            .map_err(|error| format!("cannot create scoped chain: {error}"))?;
        Ok(Self::with_chain(identity, chain))
    }

    fn with_chain(identity: Identity, chain: Chain) -> Document {
        Document {
            chain,
            graph: Graph::new(),
            pending: Vec::new(),
            recovery_ops: Vec::new(),
            undo_history: Vec::new(),
            redo_history: Vec::new(),
            last_sealed_model_edit: BTreeSet::new(),
            evaluator: Evaluator::new(),
            registry: Registry::standard(),
            identity,
            last_eval: EvalOutput::default(),
            view_index: None,
            view_graph: None,
            gesture: None,
            scene_dirty: true,
            eval_dirty: true,
            persistence_revision: 0,
            chain_sizes: RefCell::default(),
        }
    }

    /// Restore and fully validate a durable workspace snapshot. Pending ops
    /// are all-or-nothing: a corrupt snapshot cannot partially mutate a doc.
    pub fn restore(
        identity: Identity,
        chain: Chain,
        pending: Vec<GraphOp>,
        recovery_ops: Vec<GraphOp>,
        view_index: Option<usize>,
    ) -> Result<Document, String> {
        chain
            .validate()
            .map_err(|e| format!("saved chain validation failed: {e}"))?;
        let mut graph = chain
            .replay(None)
            .map_err(|e| format!("saved chain replay failed: {e}"))?;
        graph.apply_all(&pending).map_err(|(i, e)| {
            format!("saved pending operation {} cannot be replayed: {e}", i + 1)
        })?;
        let mut doc = Document {
            chain,
            graph,
            pending,
            recovery_ops,
            undo_history: Vec::new(),
            redo_history: Vec::new(),
            last_sealed_model_edit: BTreeSet::new(),
            evaluator: Evaluator::new(),
            registry: Registry::standard(),
            identity,
            last_eval: EvalOutput::default(),
            view_index: None,
            view_graph: None,
            gesture: None,
            scene_dirty: true,
            eval_dirty: true,
            persistence_revision: 0,
            chain_sizes: RefCell::default(),
        };
        doc.set_view(view_index)?;
        Ok(doc)
    }

    // ------------------------------------------------------------------
    // display / read-only view
    // ------------------------------------------------------------------

    /// The graph currently shown in the UI (time-travel view or working).
    pub fn display_graph(&self) -> &Graph {
        self.view_graph.as_ref().unwrap_or(&self.graph)
    }

    /// True when editing is allowed (not time traveling).
    pub fn editable(&self) -> bool {
        self.view_graph.is_none()
    }

    /// Block index currently viewed (head index when at head).
    pub fn viewed_block(&self) -> usize {
        self.view_index.unwrap_or(self.chain.len() - 1)
    }

    pub fn is_time_traveling(&self) -> bool {
        self.view_index.is_some()
    }

    pub fn view_index(&self) -> Option<usize> {
        self.view_index
    }

    pub fn persistence_revision(&self) -> u64 {
        self.persistence_revision
    }

    fn persisted_change(&mut self) {
        self.persistence_revision = self.persistence_revision.wrapping_add(1);
    }

    fn cache_chain_sizes(&self) {
        let head = &self.chain.head().hash;
        let mut sizes = self.chain_sizes.borrow_mut();
        if sizes.head == *head {
            return;
        }
        let previous = sizes.blocks.len();
        let extends = previous > 0
            && previous <= self.chain.len()
            && self.chain.blocks[previous - 1].hash == sizes.head;
        if !extends {
            *sizes = ChainSizes::default();
        }
        for block in &self.chain.blocks[sizes.blocks.len()..] {
            let bytes = block.byte_size();
            sizes.blocks.push(bytes);
            sizes.block_bytes += bytes;
            sizes.ops += block.ops.len();
        }
        sizes.head.clone_from(head);
    }

    pub fn chain_byte_size(&self) -> usize {
        self.cache_chain_sizes();
        let sizes = self.chain_sizes.borrow();
        // Compact Chain JSON is {"blocks":[...]}: empty wrapper + values + commas.
        b"{\"blocks\":[]}".len() + sizes.block_bytes + sizes.blocks.len().saturating_sub(1)
    }

    pub fn chain_total_ops(&self) -> usize {
        self.cache_chain_sizes();
        self.chain_sizes.borrow().ops
    }

    pub fn block_byte_size(&self, index: usize) -> usize {
        self.cache_chain_sizes();
        self.chain_sizes
            .borrow()
            .blocks
            .get(index)
            .copied()
            .unwrap_or(0)
    }

    /// Whether this document has no authored work and may safely adopt the
    /// genesis/history of a remote project on its first explicit Pull.
    pub fn is_pristine(&self) -> bool {
        self.chain.len() == 1 && self.chain.total_ops() == 0 && self.pending.is_empty()
    }

    /// Enter/leave time travel. `Some(i)` with `i >= head` returns to head.
    pub fn set_view(&mut self, idx: Option<usize>) -> Result<(), String> {
        let head = self.chain.len() - 1;
        let target = match idx {
            Some(i) if i < head => Some(i),
            _ => None,
        };
        if target == self.view_index {
            return Ok(());
        }
        self.end_gesture();
        match target {
            Some(i) => {
                let g = self
                    .chain
                    .replay(Some(i))
                    .map_err(|e| format!("replay failed: {e}"))?;
                self.view_index = Some(i);
                self.view_graph = Some(g);
            }
            None => {
                self.view_index = None;
                self.view_graph = None;
            }
        }
        self.evaluator.invalidate_all();
        self.eval_dirty = true;
        self.scene_dirty = true;
        Ok(())
    }

    // ------------------------------------------------------------------
    // evaluation / scene dirtiness
    // ------------------------------------------------------------------

    /// Evaluate the displayed graph (cached — cheap when nothing changed).
    pub fn evaluate(&mut self) {
        if !self.eval_dirty {
            return;
        }
        let graph = self.view_graph.as_ref().unwrap_or(&self.graph);
        self.last_eval = self.evaluator.evaluate(graph, &self.registry);
        self.eval_dirty = false;
    }

    /// True once if displayed geometry may have changed since the last call.
    pub fn take_scene_dirty(&mut self) -> bool {
        std::mem::take(&mut self.scene_dirty)
    }

    /// Force a viewport rebuild (kept for callers that change display state
    /// outside `apply_op`, e.g. future display options).
    #[allow(dead_code)]
    pub fn mark_scene_dirty(&mut self) {
        self.scene_dirty = true;
        self.eval_dirty = true;
    }

    // ------------------------------------------------------------------
    // the single mutation path
    // ------------------------------------------------------------------

    /// Apply an op to the working graph and record it as pending.
    /// Rejected while time traveling.
    pub fn apply_op(&mut self, op: GraphOp) -> Result<(), String> {
        if !self.editable() {
            return Err("read-only: viewing chain history".into());
        }
        self.end_gesture();
        self.graph.apply(&op).map_err(|e| e.to_string())?;
        self.record_history_boundary();
        self.invalidate_for(&op);
        self.pending.push(op);
        self.persisted_change();
        Ok(())
    }

    /// Apply several ops as one user action (and therefore one Undo step).
    /// The batch is validated on a clone first so failures cannot leave a
    /// half-applied edit in the working graph.
    pub fn apply_ops(&mut self, ops: Vec<GraphOp>) -> Result<usize, String> {
        if !self.editable() {
            return Err("read-only: viewing chain history".into());
        }
        if ops.is_empty() {
            return Ok(0);
        }
        let mut next = self.graph.clone();
        next.apply_all(&ops)
            .map_err(|(i, e)| format!("operation {} failed: {e}", i + 1))?;
        self.end_gesture();
        self.record_history_boundary();
        self.graph = next;
        for op in &ops {
            self.invalidate_for(op);
        }
        let count = ops.len();
        self.pending.extend(ops);
        self.persisted_change();
        Ok(count)
    }

    fn record_history_boundary(&mut self) {
        self.undo_history.push(self.pending.len());
        self.redo_history.clear();
    }

    /// Apply an op to the working graph WITHOUT recording it (intermediate
    /// gesture frames). The caller is responsible for recording one final op.
    fn apply_live(&mut self, op: &GraphOp) -> Result<(), GraphError> {
        self.graph.apply(op)?;
        self.invalidate_for(op);
        Ok(())
    }

    fn invalidate_for(&mut self, op: &GraphOp) {
        if !matches!(op, GraphOp::MoveNode { .. }) {
            self.eval_dirty = true;
        }
        match op {
            GraphOp::MoveNode { .. } => {} // layout only: no eval, no scene
            GraphOp::RemoveNode { .. } => {
                // Downstream info is gone after removal: safe blanket refresh.
                self.evaluator.invalidate_all();
                self.scene_dirty = true;
            }
            GraphOp::AddNode { id, .. } | GraphOp::SetParam { id, .. } => {
                self.evaluator.invalidate(&self.graph, *id);
                self.scene_dirty = true;
            }
            GraphOp::Connect { to, .. } | GraphOp::Disconnect { to, .. } => {
                self.evaluator.invalidate(&self.graph, to.0);
                self.scene_dirty = true;
            }
        }
    }

    // ------------------------------------------------------------------
    // undo / redo (pending edits only)
    // ------------------------------------------------------------------

    /// Whether the current, uncommitted edit history can move backward.
    pub fn can_undo(&self) -> bool {
        self.editable() && (self.gesture.is_some() || !self.undo_history.is_empty())
    }

    /// Whether an undone, uncommitted edit can be restored.
    pub fn can_redo(&self) -> bool {
        self.editable() && !self.redo_history.is_empty()
    }

    /// Number of user-level pending edit steps available to undo.
    pub fn undo_depth(&self) -> usize {
        self.undo_history.len()
    }

    /// Number of user-level pending edit steps available to redo.
    pub fn redo_depth(&self) -> usize {
        self.redo_history.len()
    }

    /// Undo one uncommitted user edit. Returns the number of GraphOps removed
    /// from the pending ledger. Committed blocks are an intentional hard stop.
    pub fn undo_pending(&mut self) -> Result<usize, String> {
        if !self.editable() {
            return Err("read-only: viewing chain history".into());
        }
        self.end_gesture();
        let previous = self
            .undo_history
            .pop()
            .ok_or_else(|| "nothing uncommitted to undo".to_string())?;
        let graph = match self.replay_pending(&self.pending[..previous]) {
            Ok(graph) => graph,
            Err(e) => {
                self.undo_history.push(previous);
                return Err(e);
            }
        };
        let removed = self.pending.split_off(previous);
        let count = removed.len();
        self.graph = graph;
        self.redo_history.push(removed);
        self.invalidate_after_history_move();
        Ok(count)
    }

    /// Redo one uncommitted user edit. Returns the number of GraphOps restored.
    pub fn redo_pending(&mut self) -> Result<usize, String> {
        if !self.editable() {
            return Err("read-only: viewing chain history".into());
        }
        self.end_gesture();
        let next = self
            .redo_history
            .pop()
            .ok_or_else(|| "nothing to redo".to_string())?;
        let previous_len = self.pending.len();
        let restored = next.len();
        self.pending.extend(next);
        let graph = match self.replay_pending(&self.pending) {
            Ok(graph) => graph,
            Err(e) => {
                self.redo_history.push(self.pending.split_off(previous_len));
                return Err(e);
            }
        };
        self.undo_history.push(previous_len);
        self.graph = graph;
        self.invalidate_after_history_move();
        Ok(restored)
    }

    fn replay_pending(&self, pending: &[GraphOp]) -> Result<Graph, String> {
        let mut graph = self
            .chain
            .replay(None)
            .map_err(|e| format!("history replay failed: {e}"))?;
        graph
            .apply_all(pending)
            .map_err(|(i, e)| format!("pending operation {} failed during replay: {e}", i + 1))?;
        Ok(graph)
    }

    fn invalidate_after_history_move(&mut self) {
        self.persisted_change();
        self.evaluator.invalidate_all();
        self.eval_dirty = true;
        self.scene_dirty = true;
    }

    // ------------------------------------------------------------------
    // gesture coalescing: params
    // ------------------------------------------------------------------

    /// One frame of a param drag: applies the value live; records nothing.
    /// The first call of a gesture snapshots the pre-drag value.
    pub fn param_drag(&mut self, id: NodeId, key: &str, value: ParamValue) {
        if !self.editable() {
            return;
        }
        // A different (node, key) target ends the previous gesture first.
        let matches = matches!(
            &self.gesture,
            Some(Gesture::Param { id: gid, key: gkey, .. }) if *gid == id && gkey == key
        );
        if !matches {
            self.end_gesture();
            let start = self
                .graph
                .nodes
                .get(&id)
                .and_then(|n| n.params.get(key))
                .cloned();
            self.gesture = Some(Gesture::Param {
                id,
                key: key.to_string(),
                start,
                last: value.clone(),
            });
        } else if let Some(Gesture::Param { last, .. }) = &mut self.gesture {
            *last = value.clone();
        }
        let _ = self.apply_live(&GraphOp::SetParam {
            id,
            key: key.to_string(),
            value,
        });
    }

    /// Finish the active param gesture: exactly one `SetParam` op is recorded
    /// (none if the value ended where it started, or the node vanished).
    pub fn end_param_drag(&mut self) {
        if !matches!(self.gesture, Some(Gesture::Param { .. })) {
            return;
        }
        if let Some(Gesture::Param {
            id,
            key,
            start,
            last,
        }) = self.gesture.take()
        {
            if !self.graph.nodes.contains_key(&id) {
                return; // node deleted mid-gesture: nothing valid to record
            }
            if start.as_ref() == Some(&last) {
                return; // no net change
            }
            // The graph already holds `last` (applied live) — just record it.
            self.record_history_boundary();
            self.pending.push(GraphOp::SetParam {
                id,
                key,
                value: last,
            });
            self.persisted_change();
        }
    }

    /// Convenience: a one-shot param change (checkbox toggle, text commit).
    pub fn set_param(&mut self, id: NodeId, key: &str, value: ParamValue) -> Result<(), String> {
        self.apply_op(GraphOp::SetParam {
            id,
            key: key.to_string(),
            value,
        })
    }

    // ------------------------------------------------------------------
    // gesture coalescing: node moves
    // ------------------------------------------------------------------

    /// Start a node-drag gesture over `ids`, snapshotting start positions.
    pub fn begin_move(&mut self, ids: impl IntoIterator<Item = NodeId>) {
        if !self.editable() {
            return;
        }
        self.end_gesture();
        let mut start = BTreeMap::new();
        for id in ids {
            if let Some(n) = self.graph.nodes.get(&id) {
                start.insert(id, n.pos);
            }
        }
        if !start.is_empty() {
            self.gesture = Some(Gesture::Move { start });
        }
    }

    /// One frame of a node drag (live position update, nothing recorded).
    pub fn move_live(&mut self, id: NodeId, pos: (f32, f32)) {
        if !self.editable() {
            return;
        }
        if matches!(&self.gesture, Some(Gesture::Move { start }) if start.contains_key(&id)) {
            let _ = self.apply_live(&GraphOp::MoveNode { id, pos });
        }
    }

    /// Finish the node-drag gesture: one `MoveNode` per node that moved.
    pub fn end_move(&mut self) {
        if !matches!(self.gesture, Some(Gesture::Move { .. })) {
            return;
        }
        if let Some(Gesture::Move { start }) = self.gesture.take() {
            let mut ops = Vec::new();
            for (id, start_pos) in start {
                let Some(node) = self.graph.nodes.get(&id) else {
                    continue;
                };
                let pos = node.pos;
                if pos != start_pos {
                    ops.push(GraphOp::MoveNode { id, pos });
                }
            }
            if !ops.is_empty() {
                self.record_history_boundary();
                self.pending.extend(ops);
                self.persisted_change();
            }
        }
    }

    /// Finish whatever gesture is active (called before commits and merges).
    pub fn end_gesture(&mut self) {
        match self.gesture {
            Some(Gesture::Param { .. }) => self.end_param_drag(),
            Some(Gesture::Move { .. }) => self.end_move(),
            None => {}
        }
    }

    /// True while a param/move gesture is in flight.
    pub fn gesture_active(&self) -> bool {
        self.gesture.is_some()
    }

    /// Evaluated geometry from the latest user edit, including its dependent
    /// objects. The caller applies current viewport visibility and locks.
    pub fn last_model_edit(&mut self) -> BTreeSet<NodeId> {
        if !self.editable() {
            return BTreeSet::new();
        }
        self.end_gesture();
        if !self.undo_history.is_empty() {
            self.evaluate();
            let mut end = self.pending.len();
            for &start in self.undo_history.iter().rev() {
                let changed = self.changed_geometry(&self.pending[start..end]);
                if !changed.is_empty() {
                    return changed;
                }
                end = start;
            }
        }
        self.last_sealed_model_edit.clone()
    }

    fn changed_geometry(&self, ops: &[GraphOp]) -> BTreeSet<NodeId> {
        let mut targets: Vec<_> = ops
            .iter()
            .filter_map(|op| match op {
                GraphOp::AddNode { id, .. } => Some(*id),
                GraphOp::SetParam { id, key, .. } if !key.starts_with("__") => Some(*id),
                GraphOp::Connect { to, .. } | GraphOp::Disconnect { to, .. } => Some(to.0),
                _ => None,
            })
            .collect();
        let mut seen = BTreeSet::new();
        let mut changed = BTreeSet::new();
        while let Some(node) = targets.pop() {
            if !seen.insert(node) {
                continue;
            }
            if self.last_eval.outputs.get(&node).is_some_and(|values| {
                values
                    .iter()
                    .any(|value| crate::viewport::layers::contains_geometry(value, 0))
            }) {
                changed.insert(node);
            }
            targets.extend(self.graph.outgoing(node).map(|edge| edge.to.0));
        }
        changed
    }

    // ------------------------------------------------------------------
    // commit / merge
    // ------------------------------------------------------------------

    /// Seal pending ops into a signed block. Returns the op count sealed.
    pub fn commit(&mut self, message: &str, now_ms: u64) -> Result<usize, String> {
        self.end_gesture();
        if !self.editable() {
            return Err("read-only: viewing chain history".into());
        }
        if self.pending.is_empty() {
            return Err("nothing to commit".into());
        }
        let last_model_edit = self.last_model_edit();
        let ops = self.pending.clone();
        let count = ops.len();
        let msg = if message.trim().is_empty() {
            "(no message)"
        } else {
            message
        };
        self.chain
            .append(ops, msg, &self.identity, now_ms)
            .map_err(|e| format!("commit failed: {e}"))?;
        self.pending.clear();
        self.undo_history.clear();
        self.redo_history.clear();
        self.last_sealed_model_edit = last_model_edit;
        self.persisted_change();
        Ok(count)
    }

    /// Merge blocks pulled from the server: extend the chain, rebuild the
    /// working graph from a full replay, then re-apply pending ops one by
    /// one. Conflicts are moved into `recovery_ops`, never silently lost.
    pub fn merge_remote(&mut self, blocks: &[Block]) -> Result<MergeReport, ChainError> {
        self.end_gesture();
        let appended = self.chain.try_extend(blocks)?;
        if appended == 0 {
            return Ok(MergeReport {
                appended: 0,
                dropped: 0,
            });
        }
        let mut graph = self.chain.replay(None)?;
        let mut kept = Vec::with_capacity(self.pending.len());
        let mut conflicts = Vec::new();
        for op in self.pending.drain(..) {
            match graph.apply(&op) {
                Ok(()) => kept.push(op),
                Err(_) => conflicts.push(op),
            }
        }
        let dropped = conflicts.len();
        self.recovery_ops.extend(conflicts);
        self.pending = kept;
        self.graph = graph;
        // A changed chain is a new replay base. Stale local snapshots could
        // otherwise resurrect edits against a different remote history.
        self.undo_history.clear();
        self.redo_history.clear();
        self.last_sealed_model_edit.clear();
        // Leave any time-travel view in place (indices are still valid: the
        // chain only grew), but refresh everything.
        self.evaluator.invalidate_all();
        self.eval_dirty = true;
        self.scene_dirty = true;
        self.persisted_change();
        Ok(MergeReport { appended, dropped })
    }

    /// Replace a pristine local placeholder chain with a complete remote
    /// history (including its project-scoped genesis).
    pub fn adopt_remote(&mut self, blocks: Vec<Block>) -> Result<usize, String> {
        self.end_gesture();
        if !self.is_pristine() {
            return Err("remote history can only be adopted by a pristine workspace".into());
        }
        let chain = Chain { blocks };
        chain
            .validate()
            .map_err(|e| format!("remote chain validation failed: {e}"))?;
        let graph = chain
            .replay(None)
            .map_err(|e| format!("remote chain replay failed: {e}"))?;
        let len = chain.len();
        self.chain = chain;
        self.graph = graph;
        self.pending.clear();
        self.undo_history.clear();
        self.redo_history.clear();
        self.last_sealed_model_edit.clear();
        self.view_index = None;
        self.view_graph = None;
        self.evaluator.invalidate_all();
        self.eval_dirty = true;
        self.scene_dirty = true;
        self.persisted_change();
        Ok(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::now_ms;

    fn doc(name: &str) -> Document {
        Document::new(Identity::generate(name))
    }

    #[test]
    fn persistence_revision_tracks_ledger_changes_and_finished_gestures() {
        let mut d = doc("revision");
        let mut revision = d.persistence_revision();
        add(&mut d, 1, "number_slider");
        assert!(d.persistence_revision() > revision);
        revision = d.persistence_revision();
        d.param_drag(nid(1), "value", ParamValue::Number(7.0));
        d.evaluate();
        d.take_scene_dirty();
        assert_eq!(d.persistence_revision(), revision);
        d.end_param_drag();
        assert!(d.persistence_revision() > revision);
        revision = d.persistence_revision();
        d.param_drag(nid(1), "value", ParamValue::Number(8.0));
        d.param_drag(nid(1), "value", ParamValue::Number(7.0));
        d.end_param_drag();
        assert_eq!(d.persistence_revision(), revision);
        d.begin_move([nid(1)]);
        d.move_live(nid(1), (17.0, 9.0));
        assert_eq!(d.persistence_revision(), revision);
        d.end_move();
        assert!(d.persistence_revision() > revision);
        revision = d.persistence_revision();
        d.undo_pending().unwrap();
        assert!(d.persistence_revision() > revision);
        revision = d.persistence_revision();
        d.redo_pending().unwrap();
        assert!(d.persistence_revision() > revision);
        revision = d.persistence_revision();
        assert!(d.apply_op(GraphOp::RemoveNode { id: nid(999) }).is_err());
        assert_eq!(d.persistence_revision(), revision);
        d.commit("saved", 1).unwrap();
        assert!(d.persistence_revision() > revision);
        revision = d.persistence_revision();
        d.merge_remote(&[]).unwrap();
        assert_eq!(d.persistence_revision(), revision);
    }

    #[test]
    fn cached_chain_sizes_match_serialization_after_append_restore_and_remote_merge() {
        let mut d = doc("sizes");
        assert_eq!(d.chain_byte_size(), d.chain.byte_size());
        add(&mut d, 1, "number_slider");
        d.set_param(nid(1), "data", ParamValue::Text("payload".repeat(1000)))
            .unwrap();
        d.commit("payload", 1).unwrap();
        let check = |d: &Document| {
            assert_eq!(d.chain_byte_size(), d.chain.byte_size());
            assert_eq!(d.chain_total_ops(), d.chain.total_ops());
            for (index, block) in d.chain.blocks.iter().enumerate() {
                assert_eq!(d.block_byte_size(index), block.byte_size());
            }
        };
        check(&d);
        let mut restored = Document::restore(
            Identity::generate("restored"),
            d.chain.clone(),
            vec![],
            vec![],
            None,
        )
        .unwrap();
        check(&restored);
        let revision = restored.persistence_revision();
        add(&mut d, 2, "bool_toggle");
        d.commit("next", 2).unwrap();
        check(&d);
        restored.merge_remote(&d.chain.blocks[2..]).unwrap();
        assert!(restored.persistence_revision() > revision);
        check(&restored);
    }

    fn nid(n: u128) -> NodeId {
        NodeId(n)
    }

    fn add(doc: &mut Document, id: u128, ty: &str) {
        doc.apply_op(GraphOp::AddNode {
            id: nid(id),
            type_name: ty.into(),
            pos: (0.0, 0.0),
        })
        .unwrap();
    }

    #[test]
    fn apply_op_records_pending_and_mutates_graph() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        assert_eq!(d.pending.len(), 1);
        assert!(d.graph.nodes.contains_key(&nid(1)));
        // A bad op is rejected and NOT recorded.
        let err = d.apply_op(GraphOp::RemoveNode { id: nid(99) });
        assert!(err.is_err());
        assert_eq!(d.pending.len(), 1);
    }

    #[test]
    fn new_personal_workspace_uses_unique_scoped_v2_genesis() {
        let first = Document::new_scoped(Identity::generate("a")).unwrap();
        let second = Document::new_scoped(Identity::generate("b")).unwrap();
        assert_eq!(first.chain.format_version().unwrap(), 2);
        assert!(first.chain.chain_id().unwrap().is_some());
        assert_ne!(first.chain.blocks[0].hash, second.chain.blocks[0].hash);
    }

    #[test]
    fn undo_redo_round_trips_pending_graph_exactly() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        d.set_param(nid(1), "value", ParamValue::Number(7.5))
            .unwrap();
        let edited = d.graph.clone();
        let edited_pending = d.pending.clone();

        assert_eq!(d.undo_depth(), 2);
        assert_eq!(d.undo_pending().unwrap(), 1);
        assert_eq!(d.pending.len(), 1);
        assert!(!d.graph.nodes[&nid(1)].params.contains_key("value"));
        assert!(d.can_redo());

        assert_eq!(d.redo_pending().unwrap(), 1);
        assert_eq!(d.graph, edited);
        assert_eq!(d.pending, edited_pending);
        assert!(!d.can_redo());
    }

    #[test]
    fn new_edit_clears_redo_history() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        d.set_param(nid(1), "value", ParamValue::Number(2.0))
            .unwrap();
        d.undo_pending().unwrap();
        assert!(d.can_redo());

        d.apply_op(GraphOp::MoveNode {
            id: nid(1),
            pos: (20.0, 30.0),
        })
        .unwrap();
        assert!(!d.can_redo());
    }

    #[test]
    fn many_edits_undo_and_redo_in_order_without_losing_batches() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        d.set_param(nid(1), "max", ParamValue::Number(200.0))
            .unwrap();
        d.commit("base", 1).unwrap();
        for value in 1..=200 {
            d.apply_ops(vec![
                GraphOp::SetParam {
                    id: nid(1),
                    key: "value".into(),
                    value: ParamValue::Number(value as f64),
                },
                GraphOp::MoveNode {
                    id: nid(1),
                    pos: (value as f32, 0.0),
                },
            ])
            .unwrap();
        }
        let expected = d.graph.clone();
        for _ in 0..200 {
            assert_eq!(d.undo_pending().unwrap(), 2);
        }
        assert_eq!(d.graph, d.chain.replay(None).unwrap());
        assert!(d.pending.is_empty());
        for value in 1..=200 {
            assert_eq!(d.redo_pending().unwrap(), 2);
            d.evaluate();
            assert_eq!(
                d.last_eval.outputs[&nid(1)][0].as_number(),
                Some(value as f64)
            );
        }
        assert_eq!(d.graph, expected);
        assert_eq!(
            d.chain.len(),
            2,
            "Undo/Redo must not rewrite signed history"
        );
    }

    #[test]
    fn edits_after_restore_undo_to_the_restored_pending_base() {
        let mut original = doc("a");
        add(&mut original, 1, "number_slider");
        let mut restored = Document::restore(
            Identity::from_secret_hex(&original.identity.name, &original.identity.secret_hex())
                .unwrap(),
            original.chain.clone(),
            original.pending.clone(),
            Vec::new(),
            None,
        )
        .unwrap();
        restored
            .set_param(nid(1), "value", ParamValue::Number(7.0))
            .unwrap();
        restored.undo_pending().unwrap();
        assert_eq!(restored.graph, original.graph);
        assert_eq!(restored.pending, original.pending);
        assert!(!restored.can_undo());
        restored.redo_pending().unwrap();
        restored.evaluate();
        assert_eq!(
            restored.last_eval.outputs[&nid(1)][0].as_number(),
            Some(7.0)
        );
    }

    #[test]
    fn evaluation_follows_geometry_edits_history_and_live_gestures() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        d.set_param(nid(1), "value", ParamValue::Number(2.0))
            .unwrap();
        d.commit("two", 1).unwrap();
        d.evaluate();
        d.apply_op(GraphOp::MoveNode {
            id: nid(1),
            pos: (10.0, 20.0),
        })
        .unwrap();
        d.evaluate();
        assert_eq!(d.last_eval.outputs[&nid(1)][0].as_number(), Some(2.0));
        d.param_drag(nid(1), "value", ParamValue::Number(7.0));
        d.evaluate();
        assert_eq!(d.last_eval.outputs[&nid(1)][0].as_number(), Some(7.0));
        d.end_gesture();
        d.commit("seven", 2).unwrap();
        d.set_view(Some(1)).unwrap();
        d.evaluate();
        assert_eq!(d.last_eval.outputs[&nid(1)][0].as_number(), Some(2.0));
        d.set_view(None).unwrap();
        d.evaluate();
        assert_eq!(d.last_eval.outputs[&nid(1)][0].as_number(), Some(7.0));
    }

    #[test]
    fn scene_refresh_uses_the_current_registered_component() {
        use mantis_graph::{Component, PortSpec, Value, ValueKind};

        struct ReplacementSlider;
        impl Component for ReplacementSlider {
            fn type_name(&self) -> &'static str {
                "number_slider"
            }
            fn label(&self) -> &'static str {
                "Replacement slider"
            }
            fn category(&self) -> &'static str {
                "Params"
            }
            fn inputs(&self) -> Vec<PortSpec> {
                vec![]
            }
            fn outputs(&self) -> Vec<PortSpec> {
                vec![PortSpec::item("value", ValueKind::Number)]
            }
            fn eval(
                &self,
                _inputs: &[Value],
                _params: &BTreeMap<String, ParamValue>,
            ) -> Result<Vec<Value>, String> {
                Ok(vec![Value::Number(42.0)])
            }
        }

        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        d.set_param(nid(1), "value", ParamValue::Number(7.0))
            .unwrap();
        d.evaluate();
        assert_eq!(d.last_eval.outputs[&nid(1)][0], Value::Number(7.0));

        d.registry.register(std::sync::Arc::new(ReplacementSlider));
        d.mark_scene_dirty();
        d.evaluate();
        assert_eq!(d.last_eval.outputs[&nid(1)][0], Value::Number(42.0));
        assert_eq!(d.replay_pending(&d.pending).unwrap(), d.graph);
    }

    #[test]
    fn batch_edit_is_atomic_and_one_undo_step() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        add(&mut d, 2, "panel");
        let before_depth = d.undo_depth();
        let before_pending = d.pending.len();

        let count = d
            .apply_ops(vec![
                GraphOp::RemoveNode { id: nid(1) },
                GraphOp::RemoveNode { id: nid(2) },
            ])
            .unwrap();
        assert_eq!(count, 2);
        assert!(d.graph.nodes.is_empty());
        assert_eq!(d.undo_depth(), before_depth + 1);

        assert_eq!(d.undo_pending().unwrap(), 2);
        assert_eq!(d.pending.len(), before_pending);
        assert!(d.graph.nodes.contains_key(&nid(1)));
        assert!(d.graph.nodes.contains_key(&nid(2)));

        let pending = d.pending.clone();
        let graph = d.graph.clone();
        assert!(d
            .apply_ops(vec![
                GraphOp::RemoveNode { id: nid(1) },
                GraphOp::RemoveNode { id: nid(99) },
            ])
            .is_err());
        assert_eq!(d.pending, pending, "failed batch records no partial ops");
        assert_eq!(d.graph, graph, "failed batch leaves graph untouched");
    }

    #[test]
    fn commit_is_an_immutable_undo_boundary() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        d.commit("checkpoint", 1).unwrap();

        assert!(!d.can_undo());
        assert!(d.undo_pending().is_err());
        assert!(d.graph.nodes.contains_key(&nid(1)));
        assert_eq!(d.chain.len(), 2);
        d.chain.validate().unwrap();
    }

    #[test]
    fn last_model_edit_follows_batches_and_geometry_dependencies_across_history() {
        use mantis_graph::{InPort, OutPort};

        let mut d = doc("selection history");
        let points = BTreeSet::from([nid(1), nid(2)]);
        d.apply_ops(
            points
                .iter()
                .map(|id| GraphOp::AddNode {
                    id: *id,
                    type_name: "point_xyz".into(),
                    pos: (0.0, 0.0),
                })
                .collect(),
        )
        .unwrap();
        assert_eq!(d.last_model_edit(), points);

        d.apply_ops(vec![
            GraphOp::AddNode {
                id: nid(3),
                type_name: "line".into(),
                pos: (0.0, 0.0),
            },
            GraphOp::Connect {
                from: OutPort(nid(1), 0),
                to: InPort(nid(3), 0),
            },
            GraphOp::Connect {
                from: OutPort(nid(2), 0),
                to: InPort(nid(3), 1),
            },
        ])
        .unwrap();
        let line = BTreeSet::from([nid(3)]);
        assert_eq!(d.last_model_edit(), line);
        d.set_param(nid(1), "x", ParamValue::Number(2.0)).unwrap();
        let dependent_change = BTreeSet::from([nid(1), nid(3)]);
        assert_eq!(d.last_model_edit(), dependent_change);

        d.undo_pending().unwrap();
        assert_eq!(d.last_model_edit(), line);
        d.redo_pending().unwrap();
        d.apply_op(GraphOp::MoveNode {
            id: nid(2),
            pos: (5.0, 5.0),
        })
        .unwrap();
        d.set_param(nid(2), "__preview", ParamValue::Bool(false))
            .unwrap();
        add(&mut d, 4, "model_layer");
        assert_eq!(d.last_model_edit(), dependent_change);
        d.commit("save drawing", 1).unwrap();
        assert_eq!(d.last_model_edit(), dependent_change);

        d.set_view(Some(0)).unwrap();
        assert!(d.last_model_edit().is_empty());
        d.set_view(None).unwrap();
        assert_eq!(d.last_model_edit(), dependent_change);
    }

    #[test]
    fn undo_finishes_and_reverses_a_live_gesture() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        d.param_drag(nid(1), "value", ParamValue::Number(9.0));
        assert!(d.gesture_active());

        assert_eq!(d.undo_pending().unwrap(), 1);
        assert!(!d.gesture_active());
        assert!(!d.graph.nodes[&nid(1)].params.contains_key("value"));
        assert!(d.can_redo());
    }

    #[test]
    fn one_shot_edit_records_live_param_before_the_next_value() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        d.commit("base", 1).unwrap();
        d.param_drag(nid(1), "value", ParamValue::Number(7.0));
        d.set_param(nid(1), "value", ParamValue::Number(9.0))
            .unwrap();

        assert!(!d.gesture_active());
        assert_eq!(d.replay_pending(&d.pending).unwrap(), d.graph);
        assert_eq!(d.undo_pending().unwrap(), 1);
        assert_eq!(
            d.graph.nodes[&nid(1)].params["value"],
            ParamValue::Number(7.0)
        );
        assert_eq!(d.undo_pending().unwrap(), 1);
        assert!(!d.graph.nodes[&nid(1)].params.contains_key("value"));
        d.redo_pending().unwrap();
        d.redo_pending().unwrap();
        d.commit("edits", 2).unwrap();
        assert_eq!(d.chain.replay(None).unwrap(), d.graph);
        assert_eq!(
            d.graph.nodes[&nid(1)].params["value"],
            ParamValue::Number(9.0)
        );
    }

    #[test]
    fn deleting_nodes_during_a_move_preserves_the_move_for_undo() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        add(&mut d, 2, "panel");
        d.commit("base", 1).unwrap();
        d.begin_move([nid(1), nid(2)]);
        d.move_live(nid(1), (17.0, 9.0));
        d.move_live(nid(2), (30.0, 40.0));
        d.apply_ops(vec![
            GraphOp::RemoveNode { id: nid(1) },
            GraphOp::RemoveNode { id: nid(2) },
        ])
        .unwrap();

        assert!(!d.gesture_active());
        assert_eq!(d.undo_pending().unwrap(), 2);
        assert_eq!(d.graph.nodes[&nid(1)].pos, (17.0, 9.0));
        assert_eq!(d.graph.nodes[&nid(2)].pos, (30.0, 40.0));
        assert_eq!(d.undo_pending().unwrap(), 2);
        assert_eq!(d.graph, d.chain.replay(None).unwrap());
    }

    #[test]
    fn history_view_records_live_param_so_a_snapshot_can_restore_it() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        d.commit("base", 1).unwrap();
        d.param_drag(nid(1), "value", ParamValue::Number(7.0));
        d.set_view(Some(0)).unwrap();

        assert!(!d.gesture_active());
        assert!(d.display_graph().nodes.is_empty());
        let mut restored = Document::restore(
            Identity::generate("restored"),
            d.chain.clone(),
            d.pending.clone(),
            d.recovery_ops.clone(),
            d.view_index(),
        )
        .unwrap();
        restored.set_view(None).unwrap();
        assert_eq!(restored.graph, d.graph);
        assert_eq!(
            restored.graph.nodes[&nid(1)].params["value"],
            ParamValue::Number(7.0)
        );
        d.set_view(None).unwrap();
        assert_eq!(d.undo_pending().unwrap(), 1);
        assert!(!d.graph.nodes[&nid(1)].params.contains_key("value"));
    }

    #[test]
    fn finishing_another_gesture_kind_keeps_the_active_edit() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        d.commit("base", 1).unwrap();
        d.param_drag(nid(1), "value", ParamValue::Number(7.0));
        d.end_move();
        assert!(d.gesture_active());
        d.end_param_drag();
        assert_eq!(d.replay_pending(&d.pending).unwrap(), d.graph);

        d.begin_move([nid(1)]);
        d.move_live(nid(1), (17.0, 9.0));
        d.end_param_drag();
        assert!(d.gesture_active());
        d.end_move();
        assert_eq!(d.replay_pending(&d.pending).unwrap(), d.graph);
        d.commit("edits", 2).unwrap();
        assert_eq!(d.chain.replay(None).unwrap(), d.graph);
    }

    #[test]
    fn slider_drag_coalesces_to_one_op() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        let before = d.pending.len();
        // Simulate a drag: many frames, one release.
        for v in [1.0, 2.0, 3.5, 7.25] {
            d.param_drag(nid(1), "value", ParamValue::Number(v));
        }
        assert_eq!(d.pending.len(), before, "no ops recorded mid-drag");
        // Live value is visible in the graph during the drag.
        assert_eq!(
            d.graph.nodes[&nid(1)].params.get("value"),
            Some(&ParamValue::Number(7.25))
        );
        d.end_param_drag();
        assert_eq!(d.pending.len(), before + 1, "exactly one op per gesture");
        assert_eq!(
            d.pending.last(),
            Some(&GraphOp::SetParam {
                id: nid(1),
                key: "value".into(),
                value: ParamValue::Number(7.25)
            })
        );
        // Releasing again is a no-op.
        d.end_param_drag();
        assert_eq!(d.pending.len(), before + 1);
    }

    #[test]
    fn slider_drag_back_to_start_records_nothing() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        d.set_param(nid(1), "value", ParamValue::Number(4.0))
            .unwrap();
        let before = d.pending.len();
        d.param_drag(nid(1), "value", ParamValue::Number(9.0));
        d.param_drag(nid(1), "value", ParamValue::Number(4.0));
        d.end_param_drag();
        assert_eq!(d.pending.len(), before, "round trip drag records no op");
    }

    #[test]
    fn switching_param_target_ends_previous_gesture() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        add(&mut d, 2, "number_slider");
        let before = d.pending.len();
        d.param_drag(nid(1), "value", ParamValue::Number(1.0));
        d.param_drag(nid(2), "value", ParamValue::Number(2.0)); // implicit end of #1
        d.end_param_drag();
        assert_eq!(d.pending.len(), before + 2);
    }

    #[test]
    fn node_move_coalesces_one_op_per_node() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        add(&mut d, 2, "panel");
        let before = d.pending.len();
        d.begin_move([nid(1), nid(2)]);
        for i in 1..=5 {
            let f = i as f32;
            d.move_live(nid(1), (f, f));
            d.move_live(nid(2), (f * 2.0, f));
        }
        assert_eq!(d.pending.len(), before);
        d.end_move();
        assert_eq!(d.pending.len(), before + 2);
        assert_eq!(d.graph.nodes[&nid(1)].pos, (5.0, 5.0));
        assert_eq!(d.graph.nodes[&nid(2)].pos, (10.0, 5.0));
        // Unmoved gesture records nothing.
        d.begin_move([nid(1)]);
        d.end_move();
        assert_eq!(d.pending.len(), before + 2);
    }

    #[test]
    fn pending_replays_cleanly_on_committed_graph() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        d.param_drag(nid(1), "value", ParamValue::Number(2.0));
        d.param_drag(nid(1), "value", ParamValue::Number(8.0));
        d.end_param_drag();
        d.begin_move([nid(1)]);
        d.move_live(nid(1), (50.0, 60.0));
        d.end_move();
        // Invariant: committed replay + pending == working graph.
        let mut g = d.chain.replay(None).unwrap();
        g.apply_all(&d.pending).unwrap();
        assert_eq!(g, d.graph);
    }

    #[test]
    fn commit_seals_and_clears_pending() {
        let mut d = doc("alice");
        add(&mut d, 1, "number_slider");
        d.set_param(nid(1), "value", ParamValue::Number(3.0))
            .unwrap();
        let n = d.commit("first", now_ms()).unwrap();
        assert_eq!(n, 2);
        assert!(d.pending.is_empty());
        assert_eq!(d.chain.len(), 2);
        d.chain.validate().unwrap();
        assert_eq!(d.chain.replay(None).unwrap(), d.graph);
        // Empty commit rejected.
        assert!(d.commit("empty", now_ms()).is_err());
    }

    #[test]
    fn time_travel_is_read_only_and_reversible() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        d.commit("one", 1).unwrap();
        add(&mut d, 2, "panel");
        d.commit("two", 2).unwrap();
        add(&mut d, 3, "pi_const"); // pending on top of head

        d.set_view(Some(1)).unwrap();
        assert!(d.is_time_traveling());
        assert!(!d.editable());
        assert_eq!(d.display_graph().nodes.len(), 1);
        assert!(d.apply_op(GraphOp::RemoveNode { id: nid(1) }).is_err());
        // Gestures are ignored while read-only.
        d.param_drag(nid(1), "value", ParamValue::Number(9.0));
        d.end_param_drag();
        assert!(d.pending.len() == 1); // only the pi_const AddNode

        d.set_view(None).unwrap();
        assert!(d.editable());
        assert_eq!(d.display_graph().nodes.len(), 3);
        // Viewing the head index is the same as None.
        d.set_view(Some(d.chain.len() - 1)).unwrap();
        assert!(!d.is_time_traveling());
    }

    #[test]
    fn merge_remote_reapplies_pending_and_drops_conflicts() {
        // Alice commits a slider (id 1) and pushes.
        let mut alice = doc("alice");
        add(&mut alice, 1, "number_slider");
        alice.commit("slider", 1).unwrap();

        // Bob (fresh chain) has pending work: a panel (id 2, fine) and an
        // AddNode with the SAME id 1 (conflicts after merge) plus a param op
        // on it (also dropped once its AddNode is gone... but note id 1 DOES
        // exist post-merge from alice's block, so the SetParam survives).
        let mut bob = doc("bob");
        add(&mut bob, 2, "panel");
        add(&mut bob, 1, "number_slider"); // will collide with alice's node
        bob.set_param(nid(1), "value", ParamValue::Number(4.0))
            .unwrap();

        let report = bob.merge_remote(&alice.chain.blocks).unwrap();
        assert_eq!(report.appended, 1);
        assert_eq!(report.dropped, 1, "duplicate AddNode dropped");
        assert_eq!(bob.chain.len(), 2);
        assert_eq!(bob.pending.len(), 2, "panel add + set_param kept");
        assert_eq!(
            bob.recovery_ops.len(),
            1,
            "conflict is preserved for recovery"
        );
        assert_eq!(
            bob.recovery_ops[0],
            GraphOp::AddNode {
                id: nid(1),
                type_name: "number_slider".into(),
                pos: (0.0, 0.0),
            }
        );
        // Working graph = replay + surviving pending.
        assert!(bob.graph.nodes.contains_key(&nid(1)));
        assert!(bob.graph.nodes.contains_key(&nid(2)));
        assert_eq!(
            bob.graph.nodes[&nid(1)].params.get("value"),
            Some(&ParamValue::Number(4.0))
        );
        // Invariant still holds.
        let mut g = bob.chain.replay(None).unwrap();
        g.apply_all(&bob.pending).unwrap();
        assert_eq!(g, bob.graph);
    }

    #[test]
    fn merge_remote_no_new_blocks_is_noop() {
        let mut a = doc("a");
        add(&mut a, 1, "panel");
        let blocks = a.chain.blocks.clone(); // genesis only
        let report = a.merge_remote(&blocks).unwrap();
        assert_eq!(
            report,
            MergeReport {
                appended: 0,
                dropped: 0
            }
        );
        assert_eq!(a.pending.len(), 1);
    }

    #[test]
    fn durable_restore_replays_chain_and_pending_without_dropping_ops() {
        let mut original = doc("alice");
        add(&mut original, 1, "number_slider");
        original.commit("base", 1).unwrap();
        original
            .set_param(nid(1), "value", ParamValue::Number(12.0))
            .unwrap();
        let restored = Document::restore(
            Identity::generate("bob"),
            original.chain.clone(),
            original.pending.clone(),
            vec![GraphOp::MoveNode {
                id: nid(1),
                pos: (5.0, 6.0),
            }],
            None,
        )
        .unwrap();
        assert_eq!(restored.graph, original.graph);
        assert_eq!(restored.pending, original.pending);
        assert_eq!(restored.recovery_ops.len(), 1);
    }

    #[test]
    fn durable_restore_rejects_invalid_pending_atomically() {
        let result = Document::restore(
            Identity::generate("bob"),
            Chain::new(),
            vec![GraphOp::RemoveNode { id: nid(99) }],
            Vec::new(),
            None,
        );
        assert!(result.is_err());
    }

    #[test]
    fn pristine_workspace_can_adopt_scoped_remote_history() {
        let mut remote_chain = Chain::new_scoped(&"ab".repeat(32)).unwrap();
        remote_chain
            .append(
                vec![GraphOp::AddNode {
                    id: nid(1),
                    type_name: "panel".into(),
                    pos: (0.0, 0.0),
                }],
                "remote",
                &Identity::generate("remote"),
                1,
            )
            .unwrap();
        let mut local = doc("local");
        assert_eq!(local.adopt_remote(remote_chain.blocks.clone()).unwrap(), 2);
        assert_eq!(local.chain, remote_chain);
        assert!(local.graph.nodes.contains_key(&nid(1)));
        assert!(local.adopt_remote(remote_chain.blocks).is_err());
    }

    #[test]
    fn eval_runs_on_display_graph() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        d.set_param(nid(1), "value", ParamValue::Number(7.0))
            .unwrap();
        d.evaluate();
        assert_eq!(
            d.last_eval.outputs[&nid(1)][0],
            mantis_graph::Value::Number(7.0)
        );
        d.commit("c", 1).unwrap();
        // At view 0 (genesis) nothing exists.
        d.set_view(Some(0)).unwrap();
        d.evaluate();
        assert!(d.last_eval.outputs.is_empty());
        d.set_view(None).unwrap();
        d.evaluate();
        assert_eq!(d.last_eval.outputs.len(), 1);
    }

    #[test]
    fn deleting_dragged_node_mid_gesture_records_nothing() {
        let mut d = doc("a");
        add(&mut d, 1, "number_slider");
        d.begin_move([nid(1)]);
        d.move_live(nid(1), (9.0, 9.0));
        // Gesture interrupted by deletion (via direct pending edit path).
        let n = d.pending.len();
        d.graph.apply(&GraphOp::RemoveNode { id: nid(1) }).unwrap();
        d.end_move();
        assert_eq!(d.pending.len(), n, "no MoveNode for a removed node");
    }
}
