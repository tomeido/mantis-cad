//! Keep the desktop panel preferences intact when the window is narrow or short.
use super::{chain_panel, MantisApp};

pub(crate) fn compact_layout(size: egui::Vec2) -> bool {
    size.x < 1060.0 || size.y < 540.0
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum CompactPane {
    #[default]
    View,
    Design,
    Graph,
    History,
    Project,
}

impl CompactPane {
    fn full_screen(self) -> bool {
        matches!(self, Self::Graph | Self::Project)
    }
}

impl MantisApp {
    /// Return true when the central panel is available for the 3D view.
    pub(super) fn compact_panels(&mut self, ctx: &egui::Context, errors: &mut Vec<String>) -> bool {
        egui::TopBottomPanel::top("compact_tools").show(ctx, |ui| {
            ui.spacing_mut().interact_size.y = 44.0;
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().button_padding.x = 12.0;
            ui.horizontal(|ui| {
                self.file_menu(ui, errors);
                self.command_button(ui);
                if ui.button("Fit").clicked() {
                    if self.compact_pane == CompactPane::Graph {
                        self.editor.request_fit();
                    } else {
                        if self.compact_pane == CompactPane::Project {
                            self.compact_pane = CompactPane::View;
                        }
                        self.viewport.request_fit();
                    }
                }
                self.undo_controls(ui, errors);
                if ui.available_width() > 72.0 {
                    ui.add(egui::Label::new(&self.workspace_name).truncate());
                }
            });
            if self.storage_disabled {
                ui.colored_label(
                    egui::Color32::LIGHT_RED,
                    "Storage unavailable · Save a .mantis file",
                );
            }
            if self.doc.is_time_traveling() {
                ui.horizontal_wrapped(|ui| self.history_banner(ui, errors));
            }
        });
        egui::TopBottomPanel::bottom("compact_navigation").show(ctx, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                let tabs = [
                    (CompactPane::View, "3D"),
                    (CompactPane::Design, "Design"),
                    (CompactPane::Graph, "Graph"),
                    (CompactPane::History, "History"),
                    (CompactPane::Project, "Project"),
                ];
                let width = ((ui.available_width() - 8.0) / tabs.len() as f32).floor();
                for (pane, label) in tabs {
                    if ui
                        .add_sized(
                            [width, 44.0],
                            egui::Button::new(label)
                                .selected(self.compact_pane == pane)
                                .truncate(),
                        )
                        .clicked()
                    {
                        self.compact_pane = pane;
                    }
                }
            });
        });

        let pane = self.compact_pane;
        match pane {
            CompactPane::View => {}
            CompactPane::Graph => {
                egui::CentralPanel::default()
                    .frame(egui::Frame::default())
                    .show(ctx, |ui| {
                        self.editor.ui(ui, &mut self.doc, errors);
                    });
            }
            CompactPane::Project => {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.spacing_mut().interact_size.y = 36.0;
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.heading("Workspace");
                        ui.horizontal_wrapped(|ui| {
                            self.workspace_controls(ui, errors);
                            self.delete_button(ui);
                        });
                        ui.horizontal_wrapped(|ui| self.identity_controls(ui));
                        ui.separator();
                        ui.heading("Sync");
                        ui.horizontal_wrapped(|ui| self.sync_controls(ui, ctx));
                        ui.separator();
                        ui.heading("Export");
                        ui.horizontal_wrapped(|ui| self.mesh_controls(ui));
                        ui.weak(self.stats_label());
                    });
                });
            }
            CompactPane::Design | CompactPane::History => {
                let size = ctx.available_rect().size();
                if size.x >= 620.0 {
                    egui::SidePanel::left("compact_side")
                        .resizable(true)
                        .width_range(264.0..=(size.x * 0.50))
                        .default_width(300.0)
                        .show(ctx, |ui| self.compact_inspector(ui, errors));
                } else {
                    let height = size.y.max(1.0);
                    egui::TopBottomPanel::bottom("compact_sheet")
                        .resizable(true)
                        .height_range((height * 0.35).min(190.0)..=height * 0.60)
                        .default_height(height * 0.48)
                        .show(ctx, |ui| self.compact_inspector(ui, errors));
                }
            }
        }
        !pane.full_screen()
    }

    fn compact_inspector(&mut self, ui: &mut egui::Ui, errors: &mut Vec<String>) {
        ui.spacing_mut().interact_size.y = 30.0;
        if self.compact_pane == CompactPane::Design {
            ui.spacing_mut().slider_width = (ui.available_width() - 96.0).clamp(80.0, 280.0);
            self.design_controls(ui, errors);
        } else {
            ui.spacing_mut().slider_width = (ui.available_width() - 148.0).clamp(72.0, 260.0);
            egui::ScrollArea::vertical()
                .id_salt("compact_history")
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| self.commit_controls(ui, errors));
                    self.recovery_button(ui);
                    chain_panel::ui(ui, &mut self.doc, &self.log, errors);
                });
        }
    }
}
