//! Desktop handoff of signed revisions and verification of received deliveries.
use crate::{delivery, state::Document, util::now_ms};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
};

#[derive(Default)]
pub struct DeliveryPanel {
    pub open: bool,
    inspect: bool,
    revision: usize,
    model: Option<PathBuf>,
    exporting: Option<PathBuf>,
    workspace: Option<PathBuf>,
    job: Option<mpsc::Receiver<Result<String, String>>>,
    result: Option<Result<String, String>>,
}

impl DeliveryPanel {
    pub fn show(&mut self, doc: &Document) {
        self.open = true;
        self.revision = doc.viewed_block();
    }

    fn run(
        &mut self,
        ctx: &egui::Context,
        job: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) {
        let (send, recv) = mpsc::channel();
        self.job = Some(recv);
        self.result = None;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(job());
            ctx.request_repaint();
        });
    }

    pub fn ui(&mut self, ctx: &egui::Context, doc: &mut Document) {
        if !self.open {
            return;
        }
        if let Some(job) = &self.job {
            match job.try_recv() {
                Ok(result) => {
                    if let Some(path) = self.exporting.take() {
                        if result.is_ok() {
                            self.model = Some(path);
                            self.workspace = None;
                            self.inspect = true;
                        }
                    }
                    self.result = Some(result);
                    self.job = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.exporting = None;
                    self.result = Some(Err(
                        "Delivery worker stopped. Check the destination files before retrying."
                            .into(),
                    ));
                    self.job = None;
                }
                Err(mpsc::TryRecvError::Empty) => (),
            }
        }
        let mut open = true;
        egui::Window::new("Version proof")
            .open(&mut open)
            .default_width(440.)
            .show(ctx, |ui| {
                ui.add_enabled_ui(self.job.is_none(), |ui| {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.inspect, false, "Export revision");
                        ui.selectable_value(&mut self.inspect, true, "Delivery files");
                    });
                    ui.separator();
                    if !self.inspect {
                        if !doc.pending.is_empty() && doc.editable() {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(format!("{} uncommitted operations", doc.pending.len()));
                                if ui.button("Commit these edits").clicked() {
                                    match doc.commit("Design delivery", now_ms()) {
                                        Ok(_) => self.revision = doc.viewed_block(),
                                        Err(e) => self.result = Some(Err(e)),
                                    }
                                }
                            });
                        }
                        let head = doc.chain.len() - 1;
                        if head > 0 {
                            self.revision = self.revision.clamp(1, head);
                            ui.horizontal(|ui| {
                                ui.label("Signed revision");
                                ui.add(egui::DragValue::new(&mut self.revision).range(1..=head));
                                let block = &doc.chain.blocks[self.revision];
                                ui.label(&block.message).on_hover_text(&block.hash);
                            });
                            if ui.button("Export GHX and receipt…").clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Grasshopper", &["ghx"])
                                    .set_file_name(format!("design-r{}.ghx", self.revision))
                                    .save_file()
                                {
                                    let path = with_ghx_extension(path);
                                    let rev = self.revision;
                                    let chain = doc.chain.clone();
                                    self.exporting = Some(path.clone());
                                    self.run(ctx, move || {
                                        let receipt = delivery::export_ghx(&path, &chain, rev)?;
                                        Ok(format!(
                                            "Saved revision {rev} to {}. Receipt: {}",
                                            path.display(),
                                            receipt.display()
                                        ))
                                    });
                                }
                            }
                        } else {
                            ui.label("Commit a design to export a signed revision.");
                        }
                    }
                    if self.inspect {
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Choose delivered GHX…").clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Grasshopper", &["ghx"])
                                    .pick_file()
                                {
                                    self.model = Some(path);
                                    self.result = None;
                                }
                            }
                            if let Some(model) = &self.model {
                                file_label(ui, model);
                            }
                        });
                    }
                    if let Some(path) = self.model.clone().filter(|_| self.inspect) {
                        let receipt = delivery::receipt_path(&path);
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Add .mantis history…").clicked() {
                                if let Some(file) = rfd::FileDialog::new()
                                    .add_filter("Mantis workspace", &["mantis"])
                                    .pick_file()
                                {
                                    self.workspace = Some(file);
                                    self.result = None;
                                }
                            }
                            if let Some(file) = &self.workspace {
                                file_label(ui, file);
                                if ui.small_button("Remove").clicked() {
                                    self.workspace = None;
                                    self.result = None;
                                }
                            }
                        });
                        if ui.button("Verify delivery").clicked() {
                            let workspace = self.workspace.clone();
                            let ghx = path.clone();
                            let metadata = receipt.clone();
                            self.run(ctx, move || {
                                delivery::verify(&ghx, &metadata, workspace.as_deref(), true)
                            });
                        }
                        ui.separator();
                        ui.label(
                            "Request a Bitcoin timestamp for the receipt. Only a digest is sent.",
                        );
                        ui.horizontal(|ui| {
                            if ui.button("Request timestamp").clicked() {
                                let file = receipt.clone();
                                let ghx = path.clone();
                                self.run(ctx, move || {
                                    delivery::verify(&ghx, &file, None, false)?;
                                    delivery::stamp(&file)
                                });
                            }
                            if ui.button("Refresh proof").clicked() {
                                self.run(ctx, move || delivery::upgrade(&receipt));
                            }
                        });
                    }
                });
                if self.job.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Processing delivery…");
                    });
                }
                if let Some(result) = &self.result {
                    ui.separator();
                    match result {
                        Ok(s) => {
                            ui.label(s);
                        }
                        Err(s) => {
                            ui.colored_label(ui.visuals().error_fg_color, s);
                        }
                    }
                }
            });
        self.open = open;
    }
}

pub fn with_ghx_extension(mut path: PathBuf) -> PathBuf {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ghx"))
    {
        path.set_extension("ghx");
    }
    path
}

fn file_label(ui: &mut egui::Ui, path: &Path) {
    ui.label(path.file_name().unwrap_or_default().to_string_lossy())
        .on_hover_text(path.display().to_string());
}
