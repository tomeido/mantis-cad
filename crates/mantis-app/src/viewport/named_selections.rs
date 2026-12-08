use super::{SceneItem, ViewportPanel};
use mantis_graph::NodeId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_SELECTIONS: usize = 64;
const MAX_MEMBERS: usize = 16_384;
const USAGE: &str =
    "Use NamedSelections list, or save, add, replace, select, or delete followed by a name.";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct NamedSelection {
    name: String,
    nodes: BTreeSet<NodeId>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NamedSelections(BTreeMap<String, NamedSelection>);

fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err("Use a selection name with 1 to 64 characters.".into());
    }
    Ok(())
}

impl NamedSelection {
    fn visible_members(&self, scene: &[SceneItem]) -> BTreeSet<NodeId> {
        scene
            .iter()
            .filter(|item| !item.locked)
            .map(|item| item.node)
            .filter(|node| self.nodes.contains(node))
            .collect()
    }
}

impl NamedSelections {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.0.len() > MAX_SELECTIONS {
            return Err(format!(
                "A workspace can save up to {MAX_SELECTIONS} named selections."
            ));
        }
        for (key, set) in &self.0 {
            check_name(&set.name)?;
            if *key != set.name.to_lowercase()
                || set.name.split_whitespace().collect::<Vec<_>>().join(" ") != set.name
                || set.nodes.is_empty()
                || set.nodes.len() > MAX_MEMBERS
            {
                return Err("Workspace contains an invalid named selection.".into());
            }
        }
        Ok(())
    }

    pub(super) fn menu(&self, ui: &mut egui::Ui, scene: &[SceneItem]) -> Option<BTreeSet<NodeId>> {
        let mut picked = None;
        ui.menu_button("Selections", |ui| {
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .show(ui, |ui| {
                    for set in self.0.values() {
                        if ui.button(&set.name).clicked() {
                            picked = Some(set.visible_members(scene));
                            ui.close_menu();
                        }
                    }
                });
        })
        .response
        .on_hover_text("Recall a selection saved with NamedSelections");
        picked
    }
}

impl ViewportPanel {
    pub fn named_selection_command(
        &mut self,
        selection: &BTreeSet<NodeId>,
        args: &[&str],
    ) -> Result<(BTreeSet<NodeId>, String), String> {
        let (action, name) = args.split_first().unwrap_or((&"list", &[]));
        let action = action.to_ascii_lowercase();
        let sets = &mut self.named_selections.0;
        if action == "list" && name.is_empty() {
            let names: Vec<_> = sets.values().map(|set| set.name.as_str()).collect();
            let message = if names.is_empty() {
                "No named selections saved.".into()
            } else {
                format!("Named selections: {}", names.join(", "))
            };
            return Ok((selection.clone(), message));
        }
        if !matches!(
            action.as_str(),
            "save" | "add" | "replace" | "select" | "delete"
        ) {
            return Err(USAGE.into());
        }
        let name = name.join(" ");
        check_name(&name)?;
        let key = name.to_lowercase();
        let missing = || format!("Named selection ‘{name}’ was not found.");
        match action.as_str() {
            "select" => {
                let set = sets.get(&key).ok_or_else(missing)?;
                let visible = set.visible_members(&self.scene);
                let message = format!("Selected {} object(s) from ‘{}’.", visible.len(), set.name);
                return Ok((visible, message));
            }
            "delete" => {
                let set = sets.remove(&key).ok_or_else(missing)?;
                return Ok((
                    selection.clone(),
                    format!("Deleted selection ‘{}’.", set.name),
                ));
            }
            _ => {}
        }

        let existing = sets.get(&key);
        let display = match (action.as_str(), existing) {
            ("save", Some(set)) => {
                return Err(format!(
                    "Named selection ‘{}’ exists. Use Add or Replace.",
                    set.name
                ));
            }
            ("save", None) => {
                if sets.len() >= MAX_SELECTIONS {
                    return Err(format!(
                        "A workspace can save up to {MAX_SELECTIONS} named selections."
                    ));
                }
                name
            }
            (_, Some(set)) => set.name.clone(),
            (_, None) => return Err(missing()),
        };
        let mut nodes: BTreeSet<_> = self
            .scene
            .iter()
            .filter(|item| !item.locked)
            .map(|item| item.node)
            .filter(|node| selection.contains(node))
            .collect();
        if nodes.is_empty() {
            return Err("Select visible objects before saving a selection.".into());
        }
        if action == "add" {
            if let Some(set) = existing {
                nodes.extend(&set.nodes);
            }
        }
        if nodes.len() > MAX_MEMBERS {
            return Err(format!(
                "A named selection can contain up to {MAX_MEMBERS} objects."
            ));
        }
        let count = nodes.len();
        sets.insert(
            key,
            NamedSelection {
                name: display.clone(),
                nodes,
            },
        );
        Ok((
            selection.clone(),
            format!("Saved {count} object(s) in ‘{display}’."),
        ))
    }
}
