use super::CommandResult;
use crate::state::Document;
use crate::viewport::ViewportPanel;
use mantis_graph::{Graph, GraphOp, NodeId, ParamValue};
use std::collections::{BTreeMap, BTreeSet};

struct Definition {
    id: NodeId,
    name: String,
    instances: BTreeSet<NodeId>,
}

fn definitions(graph: &Graph) -> Vec<Definition> {
    let mut blocks: BTreeMap<_, _> = graph
        .nodes
        .values()
        .filter(|node| node.type_name == "block_definition")
        .map(|node| {
            (
                node.id,
                Definition {
                    id: node.id,
                    name: node
                        .params
                        .get("label")
                        .and_then(ParamValue::as_text)
                        .unwrap_or("")
                        .into(),
                    instances: BTreeSet::new(),
                },
            )
        })
        .collect();
    for edge in &graph.edges {
        if edge.from.1 == 0
            && edge.to.1 == 0
            && graph.nodes.get(&edge.to.0).is_some_and(|node| {
                node.type_name == "block_instance" && !super::explode_block::was_exploded(node)
            })
        {
            if let Some(block) = blocks.get_mut(&edge.from.0) {
                block.instances.insert(edge.to.0);
            }
        }
    }
    let mut blocks: Vec<_> = blocks.into_values().collect();
    blocks.sort_by_cached_key(|block| (block.name.to_lowercase(), block.id));
    blocks
}

fn rename(
    doc: &mut Document,
    blocks: &[Definition],
    block: &Definition,
    input: &str,
) -> Result<String, String> {
    let name = input.split_whitespace().collect::<Vec<_>>().join(" ");
    super::validate_block_name(&name)?;
    let key = name.to_lowercase();
    if blocks
        .iter()
        .any(|other| other.id != block.id && other.name.to_lowercase() == key)
    {
        return Err(format!("A block named '{name}' already exists."));
    }
    let operations = std::iter::once(block.id)
        .chain(block.instances.iter().copied())
        .map(|id| GraphOp::SetParam {
            id,
            key: "label".into(),
            value: ParamValue::Text(name.clone()),
        })
        .collect();
    doc.end_gesture();
    doc.apply_ops(operations)?;
    Ok(name)
}

#[derive(Default)]
pub(super) struct BlockManager {
    pub(super) open: bool,
    definition: Option<NodeId>,
    name: String,
    error: String,
}

impl BlockManager {
    pub(super) fn ui(
        &mut self,
        ctx: &egui::Context,
        doc: &mut Document,
        selection: &BTreeSet<NodeId>,
        viewport: &ViewportPanel,
    ) -> Option<CommandResult> {
        if !self.open {
            return None;
        }

        let blocks = definitions(doc.display_graph());
        if !blocks.iter().any(|block| Some(block.id) == self.definition) {
            self.definition = blocks.first().map(|block| block.id);
            self.name = blocks
                .first()
                .map(|block| block.name.clone())
                .unwrap_or_default();
            self.error.clear();
        }
        let mut open = self.open;
        let mut result = None;
        let width = (ctx.screen_rect().width() - 32.0).clamp(220.0, 415.0);
        egui::Window::new("Block Manager")
            .id(egui::Id::new("mantis_block_manager"))
            .open(&mut open)
            .default_width(width)
            .max_width(width)
            .show(ctx, |ui| {
                if blocks.is_empty() {
                    ui.label("Define a block with the Block command to see it here.");
                    return;
                }
                egui::ScrollArea::vertical()
                    .max_height(200.0)
                    .show(ui, |ui| {
                        for block in &blocks {
                            ui.horizontal(|ui| {
                                let name = if block.name.is_empty() {
                                    "Unnamed block"
                                } else {
                                    &block.name
                                };
                                let name_width = (ui.available_width() - 110.0).max(95.0);
                                let label = egui::Button::new(name)
                                    .selected(self.definition == Some(block.id))
                                    .truncate();
                                if ui.add_sized([name_width, 22.0], label).clicked() {
                                    self.definition = Some(block.id);
                                    self.name = block.name.clone();
                                    self.error.clear();
                                }
                                let item = if block.instances.len() == 1 {
                                    "instance"
                                } else {
                                    "instances"
                                };
                                ui.label(format!("{} {item}", block.instances.len()));
                            });
                        }
                    });

                let Some(block) = blocks
                    .iter()
                    .find(|block| Some(block.id) == self.definition)
                else {
                    return;
                };
                ui.separator();
                let visible = viewport.visible_selection(&block.instances);
                if ui
                    .add_enabled(!visible.is_empty(), egui::Button::new("Select instances"))
                    .on_disabled_hover_text("No visible, unlocked instances.")
                    .clicked()
                {
                    result = Some(CommandResult {
                        message: format!("Selected {} block instance(s).", visible.len()),
                        selection: visible,
                    });
                }

                let editable = doc.editable();
                let mut submit = false;
                ui.horizontal(|ui| {
                    let name_label = ui.label("Name");
                    let width = (ui.available_width() - 72.0).max(90.0);
                    let field = egui::TextEdit::singleline(&mut self.name)
                        .char_limit(100)
                        .desired_width(width);
                    let response = ui.add_enabled(editable, field).labelled_by(name_label.id);
                    if response.changed() {
                        self.error.clear();
                    }
                    let changed = self.name.trim() != block.name;
                    submit = editable
                        && changed
                        && response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    submit |= ui
                        .add_enabled(editable && changed, egui::Button::new("Rename"))
                        .on_disabled_hover_text(if editable {
                            "Enter a new name."
                        } else {
                            "Return to the latest history block to rename."
                        })
                        .clicked();
                });
                if submit {
                    match rename(doc, &blocks, block, &self.name) {
                        Ok(name) => {
                            self.name = name.clone();
                            self.error.clear();
                            result = Some(CommandResult {
                                selection: selection.clone(),
                                message: format!("Renamed block to '{name}'."),
                            });
                        }
                        Err(error) => self.error = error,
                    }
                }
                if !self.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &self.error);
                }
            });
        self.open = open;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::execute;
    use mantis_chain::Identity;

    #[test]
    fn rename_updates_linked_labels_in_one_model_edit() {
        let identity = Identity::from_secret_hex("block manager test", &"23".repeat(32)).unwrap();
        let mut doc = Document::new(identity);
        let empty = BTreeSet::new();
        let member = execute(&mut doc, &empty, "Box 1 2 3").unwrap().selection;
        execute(&mut doc, &member, "Block 0 0 0 Bracket").unwrap();
        execute(&mut doc, &empty, "Insert 10 0 0 Bracket").unwrap();
        let original = doc.graph.clone();
        let blocks = definitions(&doc.graph);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].instances.len(), 2);
        let name = rename(&mut doc, &blocks, &blocks[0], " Frame   Bracket ").unwrap();
        assert_eq!(name, "Frame Bracket");
        for id in std::iter::once(&blocks[0].id).chain(blocks[0].instances.iter()) {
            assert_eq!(
                doc.graph.nodes[id].params["label"],
                ParamValue::Text(name.clone())
            );
        }
        assert_eq!(doc.graph.edges, original.edges);
        doc.undo_pending().unwrap();
        assert_eq!(doc.graph, original);
    }
}
