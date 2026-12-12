//! Uncommitted facade placement. Pointer input and numeric entry share the same coordinates.
use crate::{facade, state::Document, viewport::ViewportPanel};
use mantis_graph::NodeId;
use mantis_kernel::{BBox, Vec3};
use std::collections::BTreeSet;

pub struct FacadeDraft {
    start: Vec3,
    end: Vec3,
    floors: u32,
    height: f64,
    bays: u32,
    picks: Option<Vec<Vec3>>,
    error: String,
}

impl Default for FacadeDraft {
    fn default() -> Self {
        Self {
            start: Vec3::ZERO,
            end: Vec3::new(18_000., 0., 0.),
            floors: 4,
            height: 3000.,
            bays: 6,
            picks: None,
            error: String::new(),
        }
    }
}

impl FacadeDraft {
    pub fn begin_picking(&mut self) {
        self.picks = Some(Vec::new());
        self.error.clear();
    }

    pub fn baseline(&self) -> Option<&[Vec3]> {
        self.picks.as_deref()
    }

    pub fn bounds(&self) -> BBox {
        let up = Vec3::Z * (self.height * f64::from(self.floors));
        BBox::from_points([&self.start, &self.end, &(self.start + up), &(self.end + up)])
    }

    pub fn preview_lines(&self) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
        let up = Vec3::Z * self.height;
        let levels = (0..=self.floors).map(move |floor| {
            let offset = up * f64::from(floor);
            (self.start + offset, self.end + offset)
        });
        let bays = (0..=self.bays).map(move |bay| {
            let foot = self
                .start
                .lerp(self.end, f64::from(bay) / f64::from(self.bays));
            (foot, foot + up * f64::from(self.floors))
        });
        levels.chain(bays)
    }

    pub fn pick(&mut self, point: Vec3) {
        let Some(points) = &mut self.picks else {
            return;
        };
        if let Some(&start) = points.first() {
            if (point - start).length() <= 1e-8 {
                self.error = "Choose a different endpoint.".into();
                return;
            }
            self.start = start;
            self.end = point;
            self.picks = None;
        } else {
            points.push(point);
        }
        self.error.clear();
    }

    /// Returns true when the editor should dismiss the form.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        doc: &mut Document,
        viewport: &mut ViewportPanel,
        selection: &mut BTreeSet<NodeId>,
    ) -> bool {
        let mut close = false;
        ui.heading("Facade grid");
        ui.label("Baseline on XY · millimeters");
        egui::Grid::new("facade_coordinates")
            .num_columns(3)
            .show(ui, |ui| {
                ui.label("");
                ui.label("X");
                ui.label("Y");
                ui.end_row();
                for (name, p) in [("Start", &mut self.start), ("End", &mut self.end)] {
                    ui.label(name);
                    for coord in [&mut p.x, &mut p.y] {
                        if ui.add(egui::DragValue::new(coord).speed(10.)).changed() {
                            self.picks = None;
                        }
                    }
                    ui.end_row();
                }
            });
        if self.picks.is_some() {
            if ui.button("Cancel point picking").clicked()
                || ui.input(|i| i.key_pressed(egui::Key::Escape))
            {
                self.picks = None;
            }
        } else if ui.button("Pick two points in viewport").clicked() {
            self.begin_picking();
            if doc.display_graph().nodes.is_empty() {
                viewport
                    .camera
                    .zoom_to_fit(&BBox::from_points([&self.start, &self.end]), 1.);
            }
        }
        ui.separator();
        egui::Grid::new("facade_dimensions").show(ui, |ui| {
            ui.label("Floors");
            ui.add(egui::DragValue::new(&mut self.floors).range(1..=facade::MAX_FLOORS));
            ui.end_row();
            ui.label("Floor height");
            ui.add(
                egui::DragValue::new(&mut self.height)
                    .range(1.0..=facade::MAX_FLOOR_HEIGHT)
                    .suffix(" mm"),
            );
            ui.end_row();
            ui.label("Bays");
            ui.add(egui::DragValue::new(&mut self.bays).range(1..=facade::MAX_BAYS));
            ui.end_row();
            ui.label("Bay spacing");
            ui.label(format!(
                "{:.2} mm",
                (self.end - self.start).length() / f64::from(self.bays)
            ));
            ui.end_row();
        });
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    doc.editable() && self.picks.is_none(),
                    egui::Button::new("Create grid"),
                )
                .clicked()
            {
                match facade::create(
                    doc,
                    self.start,
                    self.end,
                    self.floors,
                    self.height,
                    self.bays,
                ) {
                    Ok(nodes) => {
                        *selection = [nodes.horizontals, nodes.verticals].into();
                        doc.evaluate();
                        viewport.rebuild_scene(doc, selection);
                        viewport.request_fit();
                        close = true;
                    }
                    Err(err) => self.error = err,
                }
            }
            if ui.button("Cancel").clicked() {
                close = true;
            }
        });
        close
    }
}
