//! Native CAD exchange and optional exact B-rep engine. Workers never mutate
//! the document: a successful response is validated and inserted as one edit.

mod block_export;
mod model_layers;

use crate::viewport::layers;
use crate::{grasshopper, state::Document, util::new_node_id};
use mantis_graph::{
    geometry::{GeometryData, GeometryRecord},
    Graph, GraphOp, NodeId, ParamValue, Value,
};
use mantis_kernel::{Plane, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::{
    collections::{BTreeMap, BTreeSet},
    hash::Hasher,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

const MAX_IO: usize = 64 * 1024 * 1024;
const IMPORT_EXTENSIONS: &[&str] = &["ghx", "gh", "3dm", "step", "stp", "igs", "iges"];

#[derive(Default, Deserialize)]
struct BridgeResponse {
    #[serde(default)]
    objects: Vec<GeometryRecord>,
    #[serde(default)]
    unchanged_objects: Vec<usize>,
    #[serde(default)]
    warnings: Vec<String>,
    #[serde(default)]
    document: Option<Json>,
    #[serde(default)]
    written: usize,
    #[serde(default)]
    metrics: Option<Json>,
    #[serde(default)]
    measurements: Option<BrepMeasurements>,
}

#[derive(Deserialize)]
struct BrepMeasurements {
    total: BrepMeasurement,
    objects: Vec<BrepMeasurement>,
}

#[derive(Deserialize)]
struct BrepMeasurement {
    name: String,
    area: f64,
    area_centroid: Vec3,
    volume: Option<f64>,
    volume_centroid: Option<Vec3>,
}

enum Outcome {
    Geometry(BridgeResponse),
    Graph(grasshopper::ImportReport),
    Export(String, Vec<String>),
}

struct Job {
    receiver: mpsc::Receiver<Result<Outcome, String>>,
    cancel: Arc<AtomicBool>,
    workspace: String,
    hide: Vec<NodeId>,
    context: JobContext,
}

enum JobContext {
    Import,
    Export(PathBuf),
    Brep(u64),
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub struct CadIo {
    pub open: bool,
    tab: usize,
    import_path: String,
    selected_import_path: Option<PathBuf>,
    export_path: String,
    selected_only: bool,
    operation: usize,
    origin: [f64; 3],
    size: [f64; 3],
    normal: [f64; 3],
    radius: f64,
    cone_top_radius: f64,
    cone_solid: bool,
    torus_major_radius: f64,
    torus_minor_radius: f64,
    transform_mode: usize,
    transform_offset: [f64; 3],
    transform_pivot: [f64; 3],
    transform_axis: [f64; 3],
    transform_angle: f64,
    transform_factors: [f64; 3],
    transform_copy: bool,
    measure_centroid: usize,
    measurements: Option<BrepMeasurements>,
    chamfer_distance: f64,
    offset_distance: f64,
    offset_tolerance: f64,
    offset_round: bool,
    offset_solid: bool,
    offset_keep_input: bool,
    split_keep_input: bool,
    join_tolerance: f64,
    join_keep_input: bool,
    edge_trim_surfaces: bool,
    edge_keep_surfaces: bool,
    surface_chamfer_distances: [f64; 2],
    connect_surface_edges: [u32; 2],
    connect_surface_join: bool,
    connect_surface_keep: bool,
    loft_tolerance: f64,
    loft_ruled: bool,
    loft_solid: bool,
    loft_keep_input: bool,
    extrude_direction: [f64; 3],
    extrude_distance: f64,
    extrude_solid: bool,
    extrude_both_sides: bool,
    extrude_keep_input: bool,
    revolve_direction: [f64; 3],
    revolve_start: f64,
    revolve_sweep: f64,
    revolve_solid: bool,
    revolve_keep_input: bool,
    sweep_tolerance: f64,
    sweep_transition: usize,
    sweep_fixed_axis: bool,
    sweep_axis: [f64; 3],
    sweep_perpendicular: bool,
    sweep_solid: bool,
    sweep_keep_input: bool,
    cap_tolerance: f64,
    cap_keep_input: bool,
    project_custom_direction: bool,
    project_direction: [f64; 3],
    brep_face: usize,
    pull_tolerance: f64,
    iso_direction: usize,
    iso_u: f64,
    iso_v: f64,
    iso_ignore_trims: bool,
    surface_degree: [u32; 2],
    refit_degrees: [u32; 2],
    refit_tolerance: f64,
    refit_curve_degree: u32,
    curve_degree: u32,
    curve_knot_parameter: f64,
    knot_tolerance: f64,
    surface_direction: usize,
    extend_surface_side: usize,
    extend_surface_distance: f64,
    surface_control_index: [u32; 2],
    surface_control_offset: [f64; 3],
    surface_control_use_uvn: bool,
    surface_control_set_weight: bool,
    surface_control_weight: f64,
    surface_boundary_sides: [usize; 2],
    reverse_surface_reference: bool,
    surface_match_continuity: usize,
    match_tangent_scale: f64,
    blend_tangent_scales: [f64; 2],
    blend_surface_continuities: [usize; 2],
    grid_counts: [u32; 2],
    grid_degrees: [u32; 2],
    grid_keep_points: bool,
    refine_copy: bool,
    untrim_holes: String,
    untrim_keep_curves: bool,
    extract_faces: String,
    extract_copy: bool,
    pipe_radius: f64,
    pipe_taper: bool,
    pipe_end_radius: f64,
    pipe_cap: bool,
    drawing_view: usize,
    drawing_hidden: bool,
    drawing_tangent: bool,
    contour_spacing: f64,
    shell_thickness: f64,
    shell_faces: String,
    height: f64,
    keep_positive: bool,
    edges: String,
    status: String,
    warnings: Vec<String>,
    job: Option<Job>,
}

impl Default for CadIo {
    fn default() -> Self {
        Self {
            open: false,
            tab: 0,
            import_path: String::new(),
            selected_import_path: None,
            export_path: default_export_path(),
            selected_only: true,
            operation: 0,
            origin: [0.; 3],
            size: [10.; 3],
            normal: [0., 0., 1.],
            radius: 1.,
            cone_top_radius: 0.,
            cone_solid: true,
            torus_major_radius: 3.,
            torus_minor_radius: 1.,
            transform_mode: 0,
            transform_offset: [0.; 3],
            transform_pivot: [0.; 3],
            transform_axis: [0., 0., 1.],
            transform_angle: 45.,
            transform_factors: [1.; 3],
            transform_copy: false,
            measure_centroid: 0,
            measurements: None,
            chamfer_distance: 1.,
            offset_distance: 1.,
            offset_tolerance: 0.00001,
            offset_round: false,
            offset_solid: false,
            offset_keep_input: true,
            split_keep_input: true,
            join_tolerance: 0.00001,
            join_keep_input: true,
            edge_trim_surfaces: true,
            edge_keep_surfaces: false,
            surface_chamfer_distances: [1.; 2],
            connect_surface_edges: [1, 0],
            connect_surface_join: true,
            connect_surface_keep: false,
            loft_tolerance: 0.00001,
            loft_ruled: false,
            loft_solid: false,
            loft_keep_input: true,
            extrude_direction: [0., 0., 1.],
            extrude_distance: 10.,
            extrude_solid: false,
            extrude_both_sides: false,
            extrude_keep_input: true,
            revolve_direction: [0., 0., 1.],
            revolve_start: 0.,
            revolve_sweep: 360.,
            revolve_solid: false,
            revolve_keep_input: true,
            sweep_tolerance: 0.00001,
            sweep_transition: 0,
            sweep_fixed_axis: false,
            sweep_axis: [0., 0., 1.],
            sweep_perpendicular: false,
            sweep_solid: false,
            sweep_keep_input: true,
            cap_tolerance: 0.00001,
            cap_keep_input: false,
            project_custom_direction: false,
            project_direction: [0., 0., 1.],
            brep_face: 0,
            pull_tolerance: 0.00001,
            iso_direction: 2,
            iso_u: 0.5,
            iso_v: 0.5,
            iso_ignore_trims: false,
            surface_degree: [0; 2],
            refit_degrees: [3; 2],
            refit_tolerance: 0.01,
            refit_curve_degree: 3,
            curve_degree: 3,
            curve_knot_parameter: 0.5,
            knot_tolerance: 0.00001,
            surface_direction: 0,
            extend_surface_side: 1,
            extend_surface_distance: 1.0,
            surface_control_index: [1, 1],
            surface_control_offset: [0.; 3],
            surface_control_use_uvn: false,
            surface_control_set_weight: false,
            surface_control_weight: 1.,
            surface_boundary_sides: [1, 0],
            reverse_surface_reference: false,
            surface_match_continuity: 0,
            match_tangent_scale: 1.,
            blend_tangent_scales: [0.5; 2],
            blend_surface_continuities: [1; 2],
            grid_counts: [4; 2],
            grid_degrees: [3; 2],
            grid_keep_points: true,
            refine_copy: false,
            untrim_holes: String::new(),
            untrim_keep_curves: false,
            extract_faces: "0".into(),
            extract_copy: true,
            pipe_radius: 1.,
            pipe_taper: false,
            pipe_end_radius: 0.5,
            pipe_cap: true,
            drawing_view: 0,
            drawing_hidden: false,
            drawing_tangent: false,
            contour_spacing: 1.0,
            shell_thickness: 1.,
            shell_faces: String::new(),
            height: 10.,
            keep_positive: false,
            edges: String::new(),
            status: String::new(),
            warnings: Vec::new(),
            job: None,
        }
    }
}

impl CadIo {
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        doc: &mut Document,
        selection: &BTreeSet<NodeId>,
        workspace: &str,
        construction_plane: Plane,
    ) -> Option<BTreeSet<NodeId>> {
        let mut new_selection = self.poll(doc, workspace);
        let dropped_path = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.as_ref())
                .find(|path| IMPORT_EXTENSIONS.contains(&extension(path).as_str()))
                .cloned()
        });
        if let Some(path) = dropped_path {
            self.select_import_file(path);
            self.tab = 0;
            self.open = true;
        }
        if self.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if !self.open {
            return new_selection;
        }
        let selection =
            &*crate::viewport::object_locks::unlocked_selection(doc.display_graph(), selection);
        let mut open = self.open;
        egui::Window::new("CAD files & B-rep")
            .open(&mut open).default_width(570.).resizable(true).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.tab, 0, "Import");
                    ui.selectable_value(&mut self.tab, 1, "Export");
                    ui.selectable_value(&mut self.tab, 2, "Solids & fillets");
                });
                ui.separator();
                let idle = self.job.is_none();
                ui.add_enabled_ui(idle, |ui| match self.tab {
                    0 => {
                        ui.label("Open Rhino .3dm, Grasshopper .gh/.ghx, STEP or IGES files.");
                        let label = ui.label("File path");
                        let path = ui.add(egui::TextEdit::singleline(&mut self.import_path)
                            .hint_text("Paste a path or drop a file here")
                            .desired_width(f32::INFINITY)).labelled_by(label.id);
                        if path.changed() {
                            self.selected_import_path = None;
                            self.status.clear();
                            self.warnings.clear();
                        }
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Choose file…").clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("CAD and Grasshopper", IMPORT_EXTENSIONS)
                                    .pick_file()
                                {
                                    self.select_import_file(path);
                                }
                            }
                            let has_path = self.selected_import_path.is_some() || !self.import_path.trim().is_empty();
                            if ui.add_enabled(doc.editable() && has_path, egui::Button::new("Import file")).clicked() {
                                let path = self.selected_import_path.clone()
                                    .unwrap_or_else(|| PathBuf::from(self.import_path.trim()));
                                self.start(workspace, Vec::new(), JobContext::Import, move |cancel| import_file(&path, cancel));
                            }
                        });
                        ui.weak("Import adds supported items to this workspace as one Undo step.");
                    }
                    1 => {
                        ui.label("Use a .3dm, .ghx, .gh, .step or .igs filename.");
                        ui.add(egui::TextEdit::singleline(&mut self.export_path).desired_width(f32::INFINITY));
                        ui.checkbox(&mut self.selected_only, "Selected geometry only (.3dm / STEP / IGES)");
                        ui.weak("Grasshopper export includes the graph. Unsupported nodes are reported. Existing files are protected.");
                        if ui.button("Export file").clicked() {
                            let path = PathBuf::from(self.export_path.trim());
                            let ext = extension(&path);
                            let prepared = if matches!(ext.as_str(), "gh" | "ghx") {
                                grasshopper::export_ghx(doc.display_graph()).map(ExportPayload::Ghx)
                            } else {
                                let selected = self.selected_only.then_some(selection);
                                prepare_geometry_export(doc, selected, ext == "3dm")
                            };
                            match prepared {
                                Ok(payload) => self.start(workspace, Vec::new(), JobContext::Export(path.clone()), move |cancel| export_file(&path, payload, cancel)),
                                Err(error) => self.status = error,
                            }
                        }
                    }
                    _ => {
                        const OPS: &[(&str, &str)] = &[("box", "B-rep Box"), ("sphere", "B-rep Sphere"),
                            ("cylinder", "B-rep Cylinder"), ("union", "Boolean Union"),
                            ("difference", "Boolean Difference"), ("intersection", "Boolean Intersection"),
                            ("trim", "Trim with plane"), ("fillet", "Fillet edges"), ("chamfer", "Chamfer edges"),
                            ("fillet_surfaces", "Fillet Adjacent Surfaces"), ("chamfer_surfaces", "Chamfer Adjacent Surfaces"),
                            ("connect_planar_surfaces", "Connect Planar Surfaces"),
                            ("offset", "Offset surface"), ("shell", "Shell solid"),
                            ("split_plane", "Split solid with plane"), ("split_solid", "Boolean Split"),
                            ("join_surfaces", "Join B-rep surfaces"), ("loft", "B-rep Loft"),
                            ("extrude_curve", "B-rep Extrude curve"), ("revolve_curve", "B-rep Revolve"),
                            ("sweep_one", "B-rep Sweep 1 Rail"), ("cap_planar_holes", "Cap Planar Holes"),
                            ("duplicate_edges", "Duplicate B-rep edges"), ("duplicate_borders", "Duplicate B-rep borders"),
                            ("project_to_brep", "Project onto B-reps"), ("split_surface_curves", "Split surface with curves"),
                            ("make_brep_drawing", "B-rep Make2D"),
                            ("section_brep", "B-rep Section"), ("contour_brep", "B-rep Contour"),
                            ("sweep_two", "B-rep Sweep 2 Rails"), ("planar_srf", "B-rep Planar Surface"),
                            ("intersect_objects", "B-rep Intersect"), ("pull_to_brep", "Pull onto B-rep face"),
                            ("extract_isocurves", "Extract B-rep isocurves"), ("untrim_holes", "B-rep Untrim Holes"),
                            ("extract_surfaces", "Extract B-rep Surfaces"), ("pipe_curves", "B-rep Pipe"),
                            ("cone", "B-rep Cone"), ("torus", "B-rep Torus"), ("transform_brep", "Transform B-reps"),
                            ("measure_brep", "Measure B-reps"), ("insert_surface_knots", "Insert Surface Knots"),
                            ("elevate_surface_degree", "Increase Surface Degree"), ("elevate_curve_degree", "Increase Curve Degree"),
                            ("remove_curve_knot", "Remove Curve Knot"), ("remove_surface_knots", "Remove Surface Knots"),
                            ("reorient_surface", "Surface Direction"), ("surface_from_corners", "Surface from Corners"),
                            ("surface_control_point_grid", "Control Point Grid"), ("surface_through_point_grid", "Surface through Point Grid"),
                            ("surface_from_edge_curves", "Surface from Edge Curves"), ("refit_nurbs_surface", "Refit Surface"),
                            ("split_surface_at_isocurves", "Split at Isocurves"), ("refit_curves", "Refit Curves"),
                            ("extend_nurbs_surface", "Extend Surface"), ("extract_surface_control_points", "Extract Surface Control Points"),
                            ("edit_surface_control_point", "Edit Surface Control Point"),
                            ("match_surface_boundary", "Match Surface Boundary"), ("blend_surface_boundaries", "Blend Surface Boundaries")];
                        const SWEEP_TRANSITIONS: &[(&str, &str)] = &[
                            ("miter", "Miter"), ("round", "Round"), ("transformed", "Transformed")
                        ];
                        const ISO_DIRECTIONS: &[(&str, &str)] = &[("u", "U"), ("v", "V"), ("both", "U and V")];
                        const SURFACE_DIRECTIONS: &[(&str, &str)] = &[("reverse_u", "Reverse U"),
                            ("reverse_v", "Reverse V"), ("swap_uv", "Swap U and V"), ("flip_normal", "Flip normal")];
                        const SURFACE_SIDES: &[(&str, &str)] = &[("u_min", "U start"), ("u_max", "U end"),
                            ("v_min", "V start"), ("v_max", "V end")];
                        const SURFACE_MATCH_CONTINUITY: &[(&str, &str)] = &[("position", "Position"),
                            ("tangency", "Tangency"), ("curvature", "Curvature")];
                        const TRANSFORMS: &[(&str, &str)] = &[("move", "Move"), ("rotate", "Rotate 3D"), ("scale", "Scale")];
                        const CENTROIDS: &[(&str, &str)] = &[("none", "No point"), ("area", "Area centroid"), ("volume", "Volume centroid")];
                        const DRAWING_VIEWS: &[&str] = &["Construction plane", "Top", "Front", "Right"];
                        egui::ComboBox::from_id_salt("brep_operation").selected_text(OPS[self.operation].1)
                            .show_ui(ui, |ui| { for (index, (_, label)) in OPS.iter().enumerate() {
                                ui.selectable_value(&mut self.operation, index, *label);
                            }});
                        let operation = OPS[self.operation].0;
                        let primitive = matches!(operation, "box" | "sphere" | "cylinder" | "cone" | "torus");
                        ui.weak("B-rep dimensions use millimeters.");
                        if primitive || matches!(operation, "trim" | "split_plane") {
                            vector_ui(ui, "Origin / center", &mut self.origin);
                        }
                        if operation == "box" { vector_ui(ui, "Size X / Y / Z", &mut self.size); }
                        if matches!(operation, "sphere" | "cylinder" | "cone" | "fillet" | "fillet_surfaces") {
                            ui.horizontal(|ui| {
                                ui.label(if operation == "cone" { "Base radius" } else { "Radius" });
                                ui.add(egui::DragValue::new(&mut self.radius).speed(0.1).range(0.00001..=1e6));
                            });
                        }
                        if operation == "chamfer" {
                            ui.horizontal(|ui| {
                                ui.label("Chamfer distance");
                                ui.add(egui::DragValue::new(&mut self.chamfer_distance).speed(0.1).range(0.00001..=1e6));
                            });
                        }
                        if operation == "offset" {
                            ui.horizontal(|ui| {
                                ui.label("Offset distance");
                                ui.add(egui::DragValue::new(&mut self.offset_distance).speed(0.1).range(-1e6..=1e6));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Tolerance");
                                ui.add(egui::DragValue::new(&mut self.offset_tolerance).speed(0.00001).range(0.000001..=1e6));
                            });
                            ui.checkbox(&mut self.offset_round, "Round outside corners");
                            ui.checkbox(&mut self.offset_solid, "Create solid");
                            ui.checkbox(&mut self.offset_keep_input, "Keep input visible");
                        }
                        if matches!(operation, "cylinder" | "cone") {
                            ui.horizontal(|ui| { ui.label("Height"); ui.add(egui::DragValue::new(&mut self.height).speed(0.1).range(0.00001..=1e6)); });
                        }
                        if matches!(operation, "cylinder" | "cone" | "torus") {
                            vector_ui(ui, "Axis direction", &mut self.normal);
                        }
                        if operation == "cone" {
                            ui.horizontal(|ui| {
                                ui.label("Top radius (zero for a point)");
                                ui.add(egui::DragValue::new(&mut self.cone_top_radius).speed(0.1).range(0.0..=1e6));
                            });
                            ui.checkbox(&mut self.cone_solid, "Cap cone ends");
                        }
                        if operation == "torus" {
                            for (label, value) in [("Major radius", &mut self.torus_major_radius),
                                ("Tube radius", &mut self.torus_minor_radius)] {
                                ui.horizontal(|ui| {
                                    ui.label(label);
                                    ui.add(egui::DragValue::new(value).speed(0.1).range(0.00001..=1e6));
                                });
                            }
                        }
                        if operation == "transform_brep" {
                            egui::ComboBox::from_id_salt("brep_transform_mode")
                                .selected_text(TRANSFORMS[self.transform_mode].1)
                                .show_ui(ui, |ui| {
                                    for (index, (_, label)) in TRANSFORMS.iter().enumerate() {
                                        ui.selectable_value(&mut self.transform_mode, index, *label);
                                    }
                                });
                            match self.transform_mode {
                                0 => vector_ui(ui, "Displacement X / Y / Z", &mut self.transform_offset),
                                1 => {
                                    vector_ui(ui, "Axis origin", &mut self.transform_pivot);
                                    vector_ui(ui, "Axis direction", &mut self.transform_axis);
                                    ui.horizontal(|ui| {
                                        ui.label("Angle in degrees");
                                        ui.add(egui::DragValue::new(&mut self.transform_angle).speed(1.).range(-360.0..=360.0));
                                    });
                                }
                                _ => {
                                    vector_ui(ui, "Scale center", &mut self.transform_pivot);
                                    ui.horizontal(|ui| {
                                        ui.label("World X / Y / Z scale");
                                        for value in &mut self.transform_factors {
                                            ui.add(egui::DragValue::new(value).speed(0.01).range(0.00001..=1e6));
                                        }
                                    });
                                }
                            }
                            ui.checkbox(&mut self.transform_copy, "Keep original visible");
                        }
                        if operation == "measure_brep" {
                            ui.horizontal(|ui| {
                                ui.label("Add point");
                                egui::ComboBox::from_id_salt("brep_measure_centroid")
                                    .selected_text(CENTROIDS[self.measure_centroid].1)
                                    .show_ui(ui, |ui| {
                                        for (index, (_, label)) in CENTROIDS.iter().enumerate() {
                                            ui.selectable_value(&mut self.measure_centroid, index, *label);
                                        }
                                    });
                            });
                        }
                        if operation == "shell" {
                            ui.horizontal(|ui| {
                                ui.label("Wall thickness");
                                ui.add(egui::DragValue::new(&mut self.shell_thickness).speed(0.1).range(0.00001..=1e6));
                            });
                            ui.label("Faces to remove (zero-based indices)");
                            ui.text_edit_singleline(&mut self.shell_faces);
                        }
                        if matches!(operation, "trim" | "split_plane") {
                            vector_ui(ui, "Plane normal", &mut self.normal);
                        }
                        if operation == "trim" {
                            ui.checkbox(&mut self.keep_positive, "Keep the positive side of the plane");
                        }
                        if matches!(operation, "fillet" | "chamfer" | "duplicate_edges") {
                            ui.label("Edge indices (zero-based, comma-separated). Leave empty for all edges.");
                            ui.text_edit_singleline(&mut self.edges);
                        }
                        if !primitive {
                            ui.label(format!("{} selected node(s)", selection.len()));
                        }
                        if operation == "difference" {
                            ui.weak("Difference uses the topmost, then leftmost selected node as the body. The other nodes are cutters.");
                        }
                        if operation == "split_solid" {
                            ui.weak("The first selected solid in top-to-bottom, left-to-right graph order is the target. The remaining solids cut it.");
                            ui.checkbox(&mut self.split_keep_input, "Keep input visible");
                        }
                        if matches!(operation, "join_surfaces" | "fillet_surfaces" | "chamfer_surfaces" | "connect_planar_surfaces") {
                            ui.horizontal(|ui| {
                                ui.label("Boundary tolerance");
                                ui.add(egui::DragValue::new(&mut self.join_tolerance).speed(0.00001).range(0.000001..=1e6));
                            });
                            if operation == "connect_planar_surfaces" {
                                ui.horizontal(|ui| {
                                    for (label, edge) in ["First edge", "Second edge"].into_iter().zip(&mut self.connect_surface_edges) {
                                        ui.label(label);
                                        ui.add(egui::DragValue::new(edge).range(0..=3));
                                    }
                                });
                                ui.checkbox(&mut self.connect_surface_join, "Join connected faces");
                                ui.checkbox(&mut self.connect_surface_keep, "Keep input visible");
                            } else if operation != "join_surfaces" {
                                if operation == "chamfer_surfaces" {
                                    ui.horizontal(|ui| {
                                        for (label, distance) in ["First distance (mm)", "Second distance (mm)"].into_iter()
                                            .zip(&mut self.surface_chamfer_distances) {
                                            ui.label(label);
                                            ui.add(egui::DragValue::new(distance).range(0.000001..=1e6).speed(0.05));
                                        }
                                    });
                                }
                                ui.checkbox(&mut self.edge_trim_surfaces, "Trim and join input surfaces");
                                ui.add_enabled(self.edge_trim_surfaces,
                                    egui::Checkbox::new(&mut self.edge_keep_surfaces, "Keep input visible"));
                            } else {
                                ui.checkbox(&mut self.join_keep_input, "Keep input visible");
                            }
                        }
                        if operation == "loft" {
                            ui.weak("Profiles follow the graph order from top to bottom, then left to right.");
                            ui.horizontal(|ui| {
                                ui.label("Fit tolerance");
                                ui.add(egui::DragValue::new(&mut self.loft_tolerance).speed(0.00001).range(0.000001..=1e6));
                            });
                            ui.checkbox(&mut self.loft_ruled, "Straight sections");
                            ui.checkbox(&mut self.loft_solid, "Create capped solid");
                            ui.checkbox(&mut self.loft_keep_input, "Keep input visible");
                        }
                        if operation == "extrude_curve" {
                            vector_ui(ui, "Extrusion direction", &mut self.extrude_direction);
                            ui.horizontal(|ui| {
                                ui.label("Distance");
                                ui.add(egui::DragValue::new(&mut self.extrude_distance).speed(0.1).range(-1e6..=1e6));
                            });
                            ui.checkbox(&mut self.extrude_both_sides, "Both sides");
                            ui.checkbox(&mut self.extrude_solid, "Cap closed planar profiles");
                            ui.checkbox(&mut self.extrude_keep_input, "Keep input visible");
                        }
                        if operation == "revolve_curve" {
                            vector_ui(ui, "Axis origin", &mut self.origin);
                            vector_ui(ui, "Axis direction", &mut self.revolve_direction);
                            ui.horizontal(|ui| {
                                ui.label("Start angle");
                                ui.add(egui::DragValue::new(&mut self.revolve_start).suffix("°"));
                                ui.label("Sweep");
                                ui.add(egui::DragValue::new(&mut self.revolve_sweep).range(-360.0..=360.0).suffix("°"));
                            });
                            ui.checkbox(&mut self.revolve_solid, "Create solid from closed profiles");
                            ui.checkbox(&mut self.revolve_keep_input, "Keep input visible");
                        }
                        if operation == "sweep_one" {
                            ui.weak("In graph order, the first selected curve is the rail and the rest are profiles.");
                            ui.horizontal(|ui| {
                                ui.label("Fit tolerance");
                                ui.add(egui::DragValue::new(&mut self.sweep_tolerance).speed(0.00001).range(0.000001..=1e6));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Corner transition");
                                egui::ComboBox::from_id_salt("brep_sweep_transition")
                                    .selected_text(SWEEP_TRANSITIONS[self.sweep_transition].1)
                                    .show_ui(ui, |ui| {
                                        for (index, (_, label)) in SWEEP_TRANSITIONS.iter().enumerate() {
                                            ui.selectable_value(&mut self.sweep_transition, index, *label);
                                        }
                                    });
                            });
                            ui.checkbox(&mut self.sweep_fixed_axis, "Use fixed frame axis");
                            if self.sweep_fixed_axis {
                                vector_ui(ui, "Frame axis direction", &mut self.sweep_axis);
                            }
                            ui.checkbox(&mut self.sweep_perpendicular, "Align profiles perpendicular to rail");
                            ui.checkbox(&mut self.sweep_solid, "Cap closed profiles");
                            ui.checkbox(&mut self.sweep_keep_input, "Keep input visible");
                        }
                        if operation == "sweep_two" {
                            ui.weak("In graph order, the first two curves are rails. The remaining open curves are sections that touch both rails.");
                            ui.horizontal(|ui| {
                                ui.label("Fit tolerance");
                                ui.add(egui::DragValue::new(&mut self.sweep_tolerance).speed(0.00001).range(0.000001..=1e6));
                            });
                            ui.checkbox(&mut self.sweep_keep_input, "Keep input visible");
                        }
                        if operation == "pipe_curves" {
                            ui.horizontal(|ui| {
                                ui.label("Radius");
                                ui.add(egui::DragValue::new(&mut self.pipe_radius).range(0.00001..=1e6).speed(0.1));
                            });
                            ui.checkbox(&mut self.pipe_taper, "Use different end radius");
                            if self.pipe_taper {
                                ui.horizontal(|ui| {
                                    ui.label("End radius");
                                    ui.add(egui::DragValue::new(&mut self.pipe_end_radius).range(0.00001..=1e6).speed(0.1));
                                });
                            }
                            ui.checkbox(&mut self.pipe_cap, "Flat caps on open rails");
                            ui.horizontal(|ui| {
                                ui.label("Corners");
                                egui::ComboBox::from_id_salt("brep_pipe_transition")
                                    .selected_text(SWEEP_TRANSITIONS[self.sweep_transition].1)
                                    .show_ui(ui, |ui| {
                                        for (index, (_, label)) in SWEEP_TRANSITIONS.iter().enumerate() {
                                            ui.selectable_value(&mut self.sweep_transition, index, *label);
                                        }
                                    });
                            });
                        }
                        if operation == "cap_planar_holes" {
                            ui.horizontal(|ui| {
                                ui.label("Boundary tolerance");
                                ui.add(egui::DragValue::new(&mut self.cap_tolerance).speed(0.00001).range(0.000001..=1e6));
                            });
                            ui.checkbox(&mut self.cap_keep_input, "Keep input visible");
                        }
                        let section = matches!(operation, "section_brep" | "contour_brep");
                        if section {
                            vector_ui(ui, "Plane origin", &mut self.origin);
                            if operation == "contour_brep" {
                                ui.horizontal(|ui| {
                                    ui.label("Spacing");
                                    ui.add(egui::DragValue::new(&mut self.contour_spacing)
                                        .range(0.00001..=1e6).speed(0.1));
                                });
                            }
                        }
                        if section || matches!(operation, "project_to_brep" | "split_surface_curves") {
                            ui.checkbox(&mut self.project_custom_direction, "Use custom direction");
                            if self.project_custom_direction {
                                let label = if section { "Plane normal" } else { "Projection direction" };
                                vector_ui(ui, label, &mut self.project_direction);
                            } else {
                                ui.weak("Uses the current construction plane's Z direction.");
                            }
                        }
                        if operation == "make_brep_drawing" {
                            egui::ComboBox::from_id_salt("brep_drawing_view")
                                .selected_text(DRAWING_VIEWS[self.drawing_view])
                                .show_ui(ui, |ui| {
                                    for (index, label) in DRAWING_VIEWS.iter().enumerate() {
                                        ui.selectable_value(&mut self.drawing_view, index, *label);
                                    }
                                });
                            ui.checkbox(&mut self.drawing_hidden, "Include hidden lines");
                            ui.checkbox(&mut self.drawing_tangent, "Include tangent edges");
                        }
                        if matches!(operation, "pull_to_brep" | "extract_isocurves" | "untrim_holes") {
                            ui.horizontal(|ui| {
                                ui.label("Face index (0-based)");
                                ui.add(egui::DragValue::new(&mut self.brep_face).range(0..=1_000_000));
                            });
                        }
                        if operation == "pull_to_brep" {
                            ui.horizontal(|ui| {
                                ui.label("Curve fit tolerance");
                                ui.add(egui::DragValue::new(&mut self.pull_tolerance)
                                    .speed(0.00001).range(0.0000001..=1e6));
                            });
                        }
                        if matches!(operation, "extract_isocurves" | "insert_surface_knots" | "remove_surface_knots" | "split_surface_at_isocurves") {
                            egui::ComboBox::from_id_salt("brep_iso_direction")
                                .selected_text(ISO_DIRECTIONS[self.iso_direction].1)
                                .show_ui(ui, |ui| {
                                    for (index, (_, label)) in ISO_DIRECTIONS.iter().enumerate() {
                                        ui.selectable_value(&mut self.iso_direction, index, *label);
                                    }
                                });
                            let (u_direction, v_direction) = if operation == "extract_isocurves" { (1, 0) } else { (0, 1) };
                            for (direction, label, parameter) in [(v_direction, "Normalized V", &mut self.iso_v),
                                (u_direction, "Normalized U", &mut self.iso_u)] {
                                if self.iso_direction == direction || self.iso_direction == 2 {
                                    ui.horizontal(|ui| {
                                        ui.label(label);
                                        ui.add(egui::DragValue::new(parameter).range(0.0..=1.0).speed(0.01));
                                    });
                                }
                            }
                            if operation == "extract_isocurves" {
                                ui.checkbox(&mut self.iso_ignore_trims, "Ignore trims");
                            } else {
                                ui.checkbox(&mut self.refine_copy, "Keep original visible");
                            }
                        }
                        if operation == "elevate_surface_degree" {
                            for (label, degree) in ["U degree", "V degree"].into_iter().zip(&mut self.surface_degree) {
                                ui.horizontal(|ui| {
                                    ui.label(label);
                                    ui.add(egui::DragValue::new(degree).range(0..=25));
                                });
                            }
                            ui.checkbox(&mut self.refine_copy, "Keep original visible");
                        }
                        if operation == "refit_nurbs_surface" {
                            for (label, degree) in ["Max U degree", "Max V degree"].into_iter().zip(&mut self.refit_degrees) {
                                ui.horizontal(|ui| {
                                    ui.label(label);
                                    ui.add(egui::DragValue::new(degree).range(1..=11));
                                });
                            }
                            ui.horizontal(|ui| {
                                ui.label("Tolerance (mm)");
                                ui.add(egui::DragValue::new(&mut self.refit_tolerance).range(0.0000001..=1e6).speed(0.001));
                            });
                            ui.checkbox(&mut self.refine_copy, "Keep original visible");
                        }
                        if matches!(operation, "elevate_curve_degree" | "refit_curves") {
                            ui.horizontal(|ui| {
                                ui.label("Target degree");
                                let (degree, maximum) = if operation == "refit_curves" {
                                    (&mut self.refit_curve_degree, 11)
                                } else {
                                    (&mut self.curve_degree, 25)
                                };
                                ui.add(egui::DragValue::new(degree).range(1..=maximum));
                            });
                            if operation == "refit_curves" {
                                ui.horizontal(|ui| {
                                    ui.label("Tolerance (mm)");
                                    ui.add(egui::DragValue::new(&mut self.refit_tolerance).range(0.0000001..=1e6).speed(0.001));
                                });
                            }
                            ui.checkbox(&mut self.refine_copy, "Keep original visible");
                        }
                        if operation == "remove_curve_knot" {
                            ui.horizontal(|ui| {
                                ui.label("Normalized parameter");
                                ui.add(egui::DragValue::new(&mut self.curve_knot_parameter).range(0.0..=1.0).speed(0.01));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Tolerance (mm)");
                                ui.add(egui::DragValue::new(&mut self.knot_tolerance).range(0.0000001..=1e6).speed(0.00001));
                            });
                            ui.checkbox(&mut self.refine_copy, "Keep original visible");
                        }
                        if operation == "remove_surface_knots" {
                            ui.horizontal(|ui| {
                                ui.label("Tolerance (mm)");
                                ui.add(egui::DragValue::new(&mut self.knot_tolerance).range(0.0000001..=1e6).speed(0.00001));
                            });
                        }
                        if operation == "reorient_surface" {
                            ui.horizontal(|ui| {
                                ui.label("Change");
                                egui::ComboBox::from_id_salt("brep_surface_direction")
                                    .selected_text(SURFACE_DIRECTIONS[self.surface_direction].1)
                                    .show_ui(ui, |ui| {
                                        for (index, (_, label)) in SURFACE_DIRECTIONS.iter().enumerate() {
                                            ui.selectable_value(&mut self.surface_direction, index, *label);
                                        }
                                    });
                            });
                            ui.checkbox(&mut self.refine_copy, "Keep original visible");
                        }
                        if operation == "extend_nurbs_surface" {
                            egui::ComboBox::from_id_salt("extend_surface_side")
                                .selected_text(SURFACE_SIDES[self.extend_surface_side].1)
                                .show_ui(ui, |ui| {
                                    for (index, (_, label)) in SURFACE_SIDES.iter().enumerate() {
                                        ui.selectable_value(&mut self.extend_surface_side, index, *label);
                                    }
                                });
                            ui.horizontal(|ui| {
                                ui.label("Distance (mm)");
                                ui.add(egui::DragValue::new(&mut self.extend_surface_distance).range(0.000001..=1e6).speed(0.1));
                            });
                            ui.checkbox(&mut self.refine_copy, "Keep original visible");
                        }
                        if operation == "edit_surface_control_point" {
                            ui.horizontal(|ui| {
                                for (axis, index) in ["U index", "V index"].into_iter().zip(&mut self.surface_control_index) {
                                    ui.label(axis);
                                    ui.add(egui::DragValue::new(index).range(1..=10_000));
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Offset directions");
                                ui.selectable_value(&mut self.surface_control_use_uvn, false, "World X/Y/Z");
                                ui.selectable_value(&mut self.surface_control_use_uvn, true, "Surface U/V/N");
                            });
                            let axes = if self.surface_control_use_uvn { ["U", "V", "Normal"] } else { ["X", "Y", "Z"] };
                            ui.label("Offset (mm)");
                            ui.horizontal(|ui| {
                                for (axis, offset) in axes.into_iter().zip(&mut self.surface_control_offset) {
                                    ui.label(axis);
                                    ui.add(egui::DragValue::new(offset).speed(0.1));
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.surface_control_set_weight, "Change weight");
                                ui.add_enabled(self.surface_control_set_weight,
                                    egui::DragValue::new(&mut self.surface_control_weight).range(0.000001..=1e6).speed(0.05));
                            });
                            ui.checkbox(&mut self.refine_copy, "Keep original visible");
                        }
                        if matches!(operation, "match_surface_boundary" | "blend_surface_boundaries") {
                            let labels = if operation == "blend_surface_boundaries" {
                                ["First boundary", "Second boundary"]
                            } else {
                                ["Moving boundary", "Reference boundary"]
                            };
                            for (label, side) in labels.into_iter().zip(&mut self.surface_boundary_sides) {
                                ui.horizontal(|ui| {
                                    ui.label(label);
                                    egui::ComboBox::from_id_salt(label).selected_text(SURFACE_SIDES[*side].1)
                                        .show_ui(ui, |ui| {
                                            for (index, (_, label)) in SURFACE_SIDES.iter().enumerate() {
                                                ui.selectable_value(side, index, *label);
                                            }
                                        });
                                });
                            }
                            ui.checkbox(&mut self.reverse_surface_reference, "Reverse second boundary direction");
                            if operation == "blend_surface_boundaries" {
                                for (label, (continuity, scale)) in ["First continuity", "Second continuity"].into_iter()
                                    .zip(self.blend_surface_continuities.iter_mut().zip(&mut self.blend_tangent_scales)) {
                                    ui.horizontal(|ui| {
                                        ui.label(label);
                                        egui::ComboBox::from_id_salt(label).selected_text(SURFACE_MATCH_CONTINUITY[*continuity].1)
                                            .show_ui(ui, |ui| {
                                                for (index, (_, label)) in SURFACE_MATCH_CONTINUITY.iter().enumerate() {
                                                    ui.selectable_value(continuity, index, *label);
                                                }
                                            });
                                        ui.label("Tangent scale");
                                        ui.add_enabled(*continuity != 0,
                                            egui::DragValue::new(scale).range(0.000001..=1e6).speed(0.05));
                                    });
                                }
                            } else {
                                ui.horizontal(|ui| {
                                    ui.label("Continuity");
                                    egui::ComboBox::from_id_salt("surface_match_continuity")
                                        .selected_text(SURFACE_MATCH_CONTINUITY[self.surface_match_continuity].1)
                                        .show_ui(ui, |ui| {
                                            for (index, (_, label)) in SURFACE_MATCH_CONTINUITY.iter().enumerate() {
                                                ui.selectable_value(&mut self.surface_match_continuity, index, *label);
                                            }
                                        });
                                    ui.label("Tangent scale");
                                    ui.add_enabled(self.surface_match_continuity != 0,
                                        egui::DragValue::new(&mut self.match_tangent_scale).range(0.000001..=1e6).speed(0.05));
                                });
                                ui.checkbox(&mut self.refine_copy, "Keep original visible");
                            }
                        }
                        if matches!(operation, "surface_control_point_grid" | "surface_through_point_grid") {
                            for (axis, (count, degree)) in ["U points", "V points"].into_iter()
                                .zip(self.grid_counts.iter_mut().zip(&mut self.grid_degrees)) {
                                ui.horizontal(|ui| {
                                    ui.label(axis);
                                    ui.add(egui::DragValue::new(count).range(2..=10_000));
                                    if operation == "surface_control_point_grid" {
                                        ui.label("Degree");
                                        let maximum = (*count - 1).min(25);
                                        ui.add(egui::DragValue::new(degree).range(1..=maximum));
                                    }
                                });
                            }
                            ui.checkbox(&mut self.grid_keep_points, "Keep input points visible");
                        }
                        if operation == "untrim_holes" {
                            ui.label("Hole indices (0-based, empty for all)");
                            ui.add(egui::TextEdit::singleline(&mut self.untrim_holes).hint_text("0, 1"));
                            ui.checkbox(&mut self.untrim_keep_curves, "Keep removed trim curves");
                        }
                        if operation == "extract_surfaces" {
                            ui.label("Face indices (0-based, empty for all)");
                            ui.add(egui::TextEdit::singleline(&mut self.extract_faces).hint_text("0, 1"));
                            ui.checkbox(&mut self.extract_copy, "Copy faces");
                        }
                        ui.weak(match operation {
                            "fillet_surfaces" => "Select two standalone B-rep faces that share one boundary edge.",
                            "chamfer_surfaces" => "Select two standalone B-rep faces that share one boundary edge. Set each distance in graph order.",
                            "connect_planar_surfaces" => "Select two standalone planar faces with four straight edges. Enter the boundary edge indices in graph order, starting at 0.",
                            "duplicate_edges" => "Copies the edges of one object as editable curves.",
                            "duplicate_borders" => "Copies the free boundaries of the selected B-reps as editable curves.",
                            "project_to_brep" => "Select source points or curves and the target B-reps.",
                            "split_surface_curves" => "Select one open B-rep and the cutting curves.",
                            "make_brep_drawing" => "Creates editable drawing curves on the world XY plane.",
                            "section_brep" | "contour_brep" => "Creates curves and points where the planes intersect the selected B-reps.",
                            "planar_srf" => "Select closed curves in one plane. Inner boundaries form holes.",
                            "intersect_objects" => "Select curves or B-reps to find their intersection curves and points.",
                            "pull_to_brep" => "Select source points or curves and one target B-rep.",
                            "extract_isocurves" => "Select one B-rep. The curves follow the selected face's UV directions.",
                            "extract_surface_control_points" => "Select one standalone NURBS face to copy its control points in UV order.",
                            "edit_surface_control_point" => "Select one standalone NURBS face and specify the control point by its one-based U and V indices.",
                            "match_surface_boundary" => "Select two standalone NURBS faces. The first face in graph order is adjusted to match the reference boundary.",
                            "blend_surface_boundaries" => "Select two standalone NURBS faces in graph order. The blend joins the chosen boundaries with matching tangents.",
                            "insert_surface_knots" => "Select a standalone, nonperiodic NURBS face with four complete UV sides.",
                            "split_surface_at_isocurves" => "Select one standalone NURBS face. Choose the normalized U or V coordinates where the face will split.",
                            "extend_nurbs_surface" => "Select one standalone NURBS face. Choose the boundary to extend.",
                            "elevate_surface_degree" => "Select a standalone NURBS face. Enter 0 to keep the degree in that direction.",
                            "refit_nurbs_surface" => "Select a standalone NURBS face with four complete UV sides to reduce its control-point count.",
                            "elevate_curve_degree" => "Select curves to increase their degree while keeping their shape.",
                            "refit_curves" => "Select curves to fit nonrational NURBS curves at the specified degree and tolerance.",
                            "remove_curve_knot" => "Select NURBS curves. The closest interior knot is removed if the curve stays within tolerance.",
                            "remove_surface_knots" => "Select a standalone NURBS face. The closest interior knots are removed within tolerance.",
                            "reorient_surface" => "Select a standalone NURBS face to change its UV directions or flip its normal.",
                            "surface_from_corners" => "Select three or four point nodes in boundary order. Nodes are read top to bottom, then left to right.",
                            "surface_control_point_grid" => "Arrange the selected point nodes in rows. U runs across each row, V down the rows.",
                            "surface_through_point_grid" => "Arrange the selected points in rows. The surface passes through each point.",
                            "surface_from_edge_curves" => "Select two open profiles, or three or four open curves that form a closed boundary.",
                            "untrim_holes" => "Select one B-rep to create a face with selected holes removed.",
                            "extract_surfaces" => "Select one B-rep. Turning off Copy faces separates the faces from the original.",
                            "pipe_curves" => "Select one or more rail curves to create pipes.",
                            "transform_brep" => "Select the B-reps to transform.",
                            "measure_brep" => "Select B-reps or closed planar curves to measure.",
                            _ => "Creates an independent result with an exact B-rep and a mesh preview. Mesh inputs become faceted B-reps.",
                        });
                        let can_run = doc.editable() || (operation == "measure_brep" && self.measure_centroid == 0);
                        if ui.add_enabled(can_run, egui::Button::new("Run B-rep operation")).clicked() {
                            let mut owners = Vec::new();
                            let records = if primitive { Ok((Vec::new(), None)) }
                                else if matches!(operation, "cap_planar_holes" | "match_surface_boundary") {
                                    collect_geometry_records(doc, Some(selection), None, Some(&mut owners))
                                        .map(|(objects, document, _)| (objects, document))
                                }
                                else { collect_records(doc, Some(selection)) };
                            let indices = match operation {
                                "fillet" | "chamfer" | "duplicate_edges" => parse_indices(&self.edges, "edge"),
                                "shell" => parse_indices(&self.shell_faces, "face"),
                                "untrim_holes" => parse_indices(&self.untrim_holes, "hole"),
                                "extract_surfaces" => parse_indices(&self.extract_faces, "face"),
                                _ => Ok(Vec::new()),
                            };
                            match records.and_then(|r| indices.map(|e| (r, e))).and_then(|(r,e)| graph_revision(&doc.graph).map(|rev| (r,e,rev))) {
                                Ok(((objects, document), indices, revision)) => {
                                    let distance = match operation {
                                        "offset" => self.offset_distance,
                                        "extrude_curve" => self.extrude_distance,
                                        "extend_nurbs_surface" => self.extend_surface_distance,
                                        _ => self.chamfer_distance,
                                    };
                                    let index_key = match operation {
                                        "shell" | "extract_surfaces" => "faces",
                                        "untrim_holes" => "holes",
                                        _ => "edges",
                                    };
                                    let tolerance = match operation {
                                        "offset" => self.offset_tolerance,
                                        "join_surfaces" | "fillet_surfaces" | "chamfer_surfaces" | "connect_planar_surfaces" => self.join_tolerance,
                                        "loft" => self.loft_tolerance,
                                        "refit_nurbs_surface" | "refit_curves" => self.refit_tolerance,
                                        "sweep_one" | "sweep_two" => self.sweep_tolerance,
                                        "cap_planar_holes" => self.cap_tolerance,
                                        "planar_srf" => 0.0000001,
                                        "pull_to_brep" => self.pull_tolerance,
                                        _ => 0.00001,
                                    };
                                    let create_solid = match operation {
                                        "loft" => self.loft_solid,
                                        "extrude_curve" => self.extrude_solid,
                                        "revolve_curve" => self.revolve_solid,
                                        "sweep_one" => self.sweep_solid,
                                        "cone" => self.cone_solid,
                                        _ => self.offset_solid,
                                    };
                                    let direction = match operation {
                                        "extrude_curve" => self.extrude_direction,
                                        "revolve_curve" => self.revolve_direction,
                                        "transform_brep" => self.transform_axis,
                                        "project_to_brep" | "split_surface_curves" | "section_brep" | "contour_brep"
                                            if self.project_custom_direction => self.project_direction,
                                        "project_to_brep" | "split_surface_curves" | "section_brep" | "contour_brep" => {
                                            let normal = construction_plane.normal();
                                            [normal.x, normal.y, normal.z]
                                        }
                                        _ => self.normal,
                                    };
                                    let drawing_plane = match self.drawing_view {
                                        1 => Plane::world_xy(),
                                        2 => Plane { origin: Vec3::ZERO, x_axis: Vec3::X, y_axis: Vec3::Z },
                                        3 => Plane { origin: Vec3::ZERO, x_axis: Vec3::Y, y_axis: Vec3::Z },
                                        _ => construction_plane,
                                    };
                                    let (radius, end_radius) = match operation {
                                        "pipe_curves" => (self.pipe_radius, if self.pipe_taper { self.pipe_end_radius } else { self.pipe_radius }),
                                        "cone" => (self.radius, self.cone_top_radius),
                                        _ => (self.radius, self.radius),
                                    };
                                    let origin = if operation == "transform_brep" { self.transform_pivot } else { self.origin };
                                    let mut parameters = json!({"origin":xyz(origin), "center":xyz(self.origin),
                                        "size":xyz(self.size), "direction":xyz(direction), "normal":xyz(self.normal),
                                        "radius":radius, "end_radius":end_radius, "cap":self.pipe_cap,
                                        "major_radius":self.torus_major_radius, "minor_radius":self.torus_minor_radius,
                                        "transform":TRANSFORMS[self.transform_mode].0, "offset":xyz(self.transform_offset),
                                        "angle":self.transform_angle, "factors":xyz(self.transform_factors),
                                        "centroid":CENTROIDS[self.measure_centroid].0,
                                        "distance":distance, "height":self.height,
                                        "tolerance":tolerance, "corner":if self.offset_round {"round"} else {"sharp"},
                                        "solid":create_solid, "ruled":self.loft_ruled, "both_sides":self.extrude_both_sides,
                                        "start_angle":self.revolve_start, "sweep_angle":self.revolve_sweep,
                                        "transition":SWEEP_TRANSITIONS[self.sweep_transition].0,
                                        "fixed_axis":self.sweep_fixed_axis.then(|| xyz(self.sweep_axis)),
                                        "perpendicular":self.sweep_perpendicular,
                                        "view_plane":{"origin":drawing_plane.origin, "normal":drawing_plane.normal(),
                                            "x_axis":drawing_plane.x_axis}, "hidden_lines":self.drawing_hidden,
                                        "tangent_edges":self.drawing_tangent,
                                        "spacing":self.contour_spacing,
                                        "thickness":self.shell_thickness,
                                        "face_index":self.brep_face,
                                        "iso_direction":ISO_DIRECTIONS[self.iso_direction].0, "u":self.iso_u, "v":self.iso_v,
                                        "ignore_trims":self.iso_ignore_trims,
                                        "keep_trim_curves":self.untrim_keep_curves,
                                        "copy":self.extract_copy,
                                        "keep":if self.keep_positive {"positive"} else {"negative"}, (index_key):indices});
                                    if matches!(operation, "fillet_surfaces" | "chamfer_surfaces") {
                                        parameters["trim"] = json!(self.edge_trim_surfaces);
                                        if operation == "chamfer_surfaces" {
                                            parameters["first_distance"] = json!(self.surface_chamfer_distances[0]);
                                            parameters["second_distance"] = json!(self.surface_chamfer_distances[1]);
                                        }
                                    } else if operation == "connect_planar_surfaces" {
                                        parameters["boundary_edges"] = json!(self.connect_surface_edges);
                                        parameters["join"] = json!(self.connect_surface_join);
                                    } else if operation == "elevate_surface_degree" {
                                        parameters["degree_u"] = json!(self.surface_degree[0]);
                                        parameters["degree_v"] = json!(self.surface_degree[1]);
                                    } else if operation == "refit_nurbs_surface" {
                                        parameters["degree_u"] = json!(self.refit_degrees[0]);
                                        parameters["degree_v"] = json!(self.refit_degrees[1]);
                                    } else if operation == "elevate_curve_degree" {
                                        parameters["degree"] = json!(self.curve_degree);
                                    } else if operation == "refit_curves" {
                                        parameters["degree"] = json!(self.refit_curve_degree);
                                    } else if operation == "remove_curve_knot" {
                                        parameters["knot_parameter"] = json!(self.curve_knot_parameter);
                                        parameters["tolerance"] = json!(self.knot_tolerance);
                                    } else if operation == "remove_surface_knots" {
                                        parameters["tolerance"] = json!(self.knot_tolerance);
                                    } else if operation == "reorient_surface" {
                                        parameters["surface_direction"] = json!(SURFACE_DIRECTIONS[self.surface_direction].0);
                                    } else if operation == "extend_nurbs_surface" {
                                        parameters["surface_extend_side"] = json!(SURFACE_SIDES[self.extend_surface_side].0);
                                    } else if operation == "edit_surface_control_point" {
                                        parameters["u_index"] = json!(self.surface_control_index[0]);
                                        parameters["v_index"] = json!(self.surface_control_index[1]);
                                        parameters["offset"] = xyz(self.surface_control_offset);
                                        if self.surface_control_use_uvn {
                                            parameters["offset_directions"] = json!("surface");
                                        }
                                        if self.surface_control_set_weight {
                                            parameters["weight"] = json!(self.surface_control_weight);
                                        }
                                    } else if matches!(operation, "match_surface_boundary" | "blend_surface_boundaries") {
                                        parameters["moving_side"] = json!(SURFACE_SIDES[self.surface_boundary_sides[0]].0);
                                        parameters["reference_side"] = json!(SURFACE_SIDES[self.surface_boundary_sides[1]].0);
                                        parameters["reverse_reference"] = json!(self.reverse_surface_reference);
                                        if operation == "blend_surface_boundaries" {
                                            parameters["tangent_scales"] = json!(self.blend_tangent_scales);
                                            parameters["continuities"] = json!(self.blend_surface_continuities
                                                .map(|continuity| SURFACE_MATCH_CONTINUITY[continuity].0));
                                        } else if self.surface_match_continuity != 0 {
                                            parameters["continuity"] = json!(SURFACE_MATCH_CONTINUITY[self.surface_match_continuity].0);
                                            parameters["tangent_scale"] = json!(self.match_tangent_scale);
                                        }
                                    } else if matches!(operation, "surface_control_point_grid" | "surface_through_point_grid") {
                                        parameters["counts"] = json!(self.grid_counts);
                                        if operation == "surface_control_point_grid" {
                                            parameters["degrees"] = json!(self.grid_degrees);
                                        }
                                    }
                                    let request_operation = match operation {
                                        "edit_surface_control_point" if self.surface_control_use_uvn => "edit_surface_control_point_uvn",
                                        "match_surface_boundary" if SURFACE_MATCH_CONTINUITY[self.surface_match_continuity].0 == "curvature" => "match_surface_boundary_curvature",
                                        "blend_surface_boundaries" if self.blend_surface_continuities != [1; 2] => "blend_surface_boundaries_with_continuity",
                                        _ => operation,
                                    };
                                    let request = json!({"operation":request_operation,"objects":objects,"document":document,"parameters":parameters});
                                    let hide_input = match operation {
                                        "offset" => !self.offset_keep_input,
                                        "split_solid" => !self.split_keep_input,
                                        "join_surfaces" => !self.join_keep_input,
                                        "fillet_surfaces" | "chamfer_surfaces" => self.edge_trim_surfaces && !self.edge_keep_surfaces,
                                        "connect_planar_surfaces" => !self.connect_surface_keep,
                                        "loft" => !self.loft_keep_input,
                                        "extrude_curve" => !self.extrude_keep_input,
                                        "revolve_curve" => !self.revolve_keep_input,
                                        "sweep_one" | "sweep_two" => !self.sweep_keep_input,
                                        "cap_planar_holes" => !self.cap_keep_input,
                                        "extract_surfaces" => !self.extract_copy,
                                        "surface_control_point_grid" | "surface_through_point_grid" => !self.grid_keep_points,
                                        "transform_brep" => !self.transform_copy,
                                        "insert_surface_knots" | "split_surface_at_isocurves" | "elevate_surface_degree" | "elevate_curve_degree" | "refit_curves"
                                            | "remove_curve_knot" | "remove_surface_knots" | "reorient_surface" | "refit_nurbs_surface"
                                            | "extend_nurbs_surface" | "edit_surface_control_point" | "match_surface_boundary" => !self.refine_copy,
                                        "duplicate_edges" | "duplicate_borders" | "project_to_brep" | "split_surface_curves"
                                            | "make_brep_drawing" | "section_brep" | "contour_brep" | "planar_srf"
                                            | "intersect_objects" | "pull_to_brep" | "extract_isocurves" | "extract_surface_control_points" | "untrim_holes"
                                            | "pipe_curves" | "measure_brep" | "surface_from_corners" | "surface_from_edge_curves" | "blend_surface_boundaries" => false,
                                        _ => !primitive,
                                    };
                                    let hide = if !hide_input { Vec::new() } else if operation == "cap_planar_holes" {
                                        owners
                                    } else if operation == "match_surface_boundary" {
                                        match owners.as_slice() {
                                            [moving, reference] if moving != reference => vec![*moving],
                                            _ => Vec::new(),
                                        }
                                    } else {
                                        selection.iter().copied().collect()
                                    };
                                    self.start(workspace, hide, JobContext::Brep(revision), move |cancel| bridge("brep", request, cancel).map(Outcome::Geometry));
                                }
                                Err(error) => self.status = error,
                            }
                        }
                    }
                });
                if let Some(job) = &self.job {
                    ui.horizontal(|ui| {
                        ui.spinner(); ui.label("Working…");
                        if ui.button("Cancel").clicked() { job.cancel.store(true, Ordering::Relaxed); }
                    });
                }
                if !self.status.is_empty() { ui.separator(); ui.label(&self.status); }
                if let Some(measurements) = &self.measurements {
                    egui::ScrollArea::vertical().id_salt("brep_measurements").max_height(190.).show(ui, |ui| {
                        let total = (measurements.objects.len() > 1).then_some(&measurements.total);
                        for measurement in total.into_iter().chain(&measurements.objects) {
                            ui.strong(&measurement.name);
                            let center = measurement.area_centroid;
                            ui.label(format!("Area {:.6} mm² · Centroid ({:.6}, {:.6}, {:.6}) mm",
                                measurement.area, center.x, center.y, center.z));
                            if let (Some(volume), Some(center)) = (measurement.volume, measurement.volume_centroid) {
                                ui.label(format!("Volume {:.6} mm³ · Centroid ({:.6}, {:.6}, {:.6}) mm",
                                    volume, center.x, center.y, center.z));
                            }
                        }
                    });
                }
                if !self.warnings.is_empty() {
                    egui::ScrollArea::vertical().max_height(160.).show(ui, |ui| {
                        for warning in &self.warnings { ui.colored_label(egui::Color32::from_rgb(230,190,95), warning); }
                    });
                }
                ui.separator();
                ui.weak("GHX works in the base app. Rhino files and exact solids use the optional compatibility pack; binary GH uses the GH archive pack.");
            });
        self.open = open;
        new_selection.take()
    }

    fn select_import_file(&mut self, path: PathBuf) {
        self.import_path = path.to_string_lossy().into_owned();
        self.selected_import_path = Some(path);
        if self.job.is_none() {
            self.status.clear();
            self.warnings.clear();
        }
    }

    fn start(
        &mut self,
        workspace: &str,
        hide: Vec<NodeId>,
        context: JobContext,
        work: impl FnOnce(Arc<AtomicBool>) -> Result<Outcome, String> + Send + 'static,
    ) {
        if self.job.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(work(worker_cancel));
        });
        self.job = Some(Job {
            receiver,
            cancel,
            workspace: workspace.into(),
            hide,
            context,
        });
        self.status = "Working…".into();
        self.warnings.clear();
        self.measurements = None;
    }

    fn poll(&mut self, doc: &mut Document, workspace: &str) -> Option<BTreeSet<NodeId>> {
        let result = match self.job.as_ref()?.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err("CAD worker stopped unexpectedly.".into()),
        };
        let job = self.job.take()?;
        if let Ok(Outcome::Export(message, warnings)) = &result {
            self.status = message.clone();
            self.warnings = warnings.clone();
            return None;
        }
        if job.cancel.load(Ordering::Relaxed) {
            self.status = match &job.context {
                JobContext::Export(path) => format!("Cancellation requested. Check {}: an export may have completed before cancellation.", path.display()),
                _ => "Cancelled.".into(),
            };
            return None;
        }
        if let JobContext::Brep(revision) = job.context {
            if graph_revision(&doc.graph).ok() != Some(revision) {
                self.status = "Graph changed during the B-rep operation. Run again to use the current geometry.".into();
                return None;
            }
        }
        match result {
            Ok(Outcome::Export(message, warnings)) => {
                self.status = message;
                self.warnings = warnings;
                None
            }
            Ok(_) if job.workspace != workspace => {
                self.status = "Workspace changed during import. Return to the intended workspace and import again.".into();
                None
            }
            Ok(Outcome::Geometry(response)) => {
                self.warnings = response.warnings;
                self.measurements = response.measurements;
                if response.objects.is_empty() && self.measurements.is_some() {
                    self.status = "Measurement complete.".into();
                    return None;
                }
                let control_grid = response
                    .metrics
                    .as_ref()
                    .and_then(|m| m.get("surface_controls"))
                    .and_then(|grid| {
                        let count = |key| usize::try_from(grid.get(key)?.as_u64()?).ok();
                        let (u, v) = (count("u_count")?, count("v_count")?);
                        if u == 0 || v == 0 || u.checked_mul(v)? != response.objects.len() {
                            return None;
                        }
                        Some((u, v, count("u_degree")?, count("v_degree")?))
                    });
                let summary = response
                    .metrics
                    .as_ref()
                    .map(|m| {
                        if let Some((u, v, pu, pv)) = control_grid {
                            return format!(" {u} U × {v} V control points. Degrees {pu} and {pv}.");
                        }
                        if let Some(deviation) = m.get("curve_refit_deviation").and_then(Json::as_f64) {
                            return format!(" Estimated maximum deviation {deviation:.3e} mm.");
                        }
                        if let Some((before, after, deviation)) = m.get("surface_refit").and_then(|fit| {
                            Some((fit.get("before")?.as_u64()?, fit.get("after")?.as_u64()?, fit.get("deviation")?.as_f64()?))
                        }) {
                            return format!(" {before} → {after} control points. Estimated deviation {deviation:.3e} mm.");
                        }
                        format!(
                            " Exact volume: {:.6}; {} B-rep edges.",
                            m.get("volume").and_then(Json::as_f64).unwrap_or(0.),
                            m.get("edges").and_then(Json::as_u64).unwrap_or(0)
                        )
                    })
                    .unwrap_or_default();
                let mut hide = job.hide.clone();
                if !hide.is_empty() && !response.unchanged_objects.is_empty() {
                    let retained = response
                        .unchanged_objects
                        .iter()
                        .map(|&index| hide.get(index).copied())
                        .collect::<Option<BTreeSet<_>>>();
                    let Some(retained) = retained else {
                        self.status =
                            "CAD worker returned an invalid unchanged object index.".into();
                        return None;
                    };
                    // One graph node can emit several objects, including uncapped ones.
                    hide.retain(|id| !retained.contains(id));
                }
                let grid_columns = control_grid.map(|(u, _, _, _)| u);
                match insert_records(
                    doc,
                    response.objects,
                    response.document,
                    &hide,
                    grid_columns,
                ) {
                    Ok(ids) => {
                        self.status = format!("Added {} CAD object(s).{summary}", ids.len());
                        Some(ids)
                    }
                    Err(error) => {
                        self.status = error;
                        None
                    }
                }
            }
            Ok(Outcome::Graph(report)) => {
                let imported_count = report.node_ids.len();
                self.warnings = report.warnings;
                match insert_graph(doc, report.ops) {
                    Ok(ids) => {
                        self.status = format!("Imported {imported_count} Grasshopper object(s), {} Mantis nodes including inputs.", ids.len());
                        Some(ids)
                    }
                    Err(error) => {
                        self.status = error;
                        None
                    }
                }
            }
            Err(error) => {
                self.status = error;
                None
            }
        }
    }
}

fn graph_revision(graph: &Graph) -> Result<u64, String> {
    struct Digest(std::collections::hash_map::DefaultHasher);
    impl Write for Digest {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.write(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut digest = Digest(std::collections::hash_map::DefaultHasher::new());
    serde_json::to_writer(&mut digest, graph).map_err(|e| e.to_string())?;
    Ok(digest.0.finish())
}

fn vector_ui(ui: &mut egui::Ui, label: &str, vector: &mut [f64; 3]) {
    ui.horizontal(|ui| {
        ui.label(label);
        for v in vector {
            ui.add(egui::DragValue::new(v).speed(0.1).range(-1e9..=1e9));
        }
    });
}
fn xyz(v: [f64; 3]) -> Json {
    json!({"x":v[0],"y":v[1],"z":v[2]})
}
fn parse_indices(text: &str, object: &str) -> Result<Vec<usize>, String> {
    let values = text
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse::<usize>()
                .map_err(|_| format!("Invalid {object} index: {s}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if values.len() > 10_000 {
        return Err(format!("Select at most 10,000 {object}s."));
    }
    Ok(values)
}
fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

fn geometry_file_commands(extension: &str) -> Option<[&'static str; 2]> {
    match extension {
        "3dm" => Some(["import_3dm", "export_3dm"]),
        "step" | "stp" => Some(["import_step", "export_step"]),
        "igs" | "iges" => Some(["import_iges", "export_iges"]),
        _ => None,
    }
}

fn default_export_path() -> String {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    let base = home.map(PathBuf::from).unwrap_or_default();
    let downloads = base.join("Downloads");
    (if downloads.is_dir() { downloads } else { base })
        .join("mantis-model.3dm")
        .to_string_lossy()
        .into()
}

fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    if !path.is_file() {
        return Err(format!("File does not exist: {}", path.display()));
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    read_bounded(file, MAX_IO)
}
fn read_bounded(reader: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() > limit {
        Err(format!(
            "CAD data exceeds the {} MiB limit.",
            limit / 1024 / 1024
        ))
    } else {
        Ok(data)
    }
}

fn import_file(path: &Path, cancel: Arc<AtomicBool>) -> Result<Outcome, String> {
    let ext = extension(path);
    match ext.as_str() {
        "ghx" => {
            let xml = String::from_utf8(read_file(path)?).map_err(|_| "GHX must be UTF-8 XML.")?;
            grasshopper::import_ghx(&xml).map(Outcome::Graph)
        }
        "gh" => {
            let mut command = Command::new(gh_converter()?);
            command.arg("decode").arg(path);
            let xml = run_process(command, Vec::new(), cancel)?;
            let xml =
                String::from_utf8(xml).map_err(|_| "GH archive converter returned invalid XML.")?;
            grasshopper::import_ghx(&xml).map(Outcome::Graph)
        }
        ext => {
            let [import, _] = geometry_file_commands(ext)
                .ok_or("Choose a Rhino, Grasshopper, STEP or IGES file.")?;
            bridge(import, json!({"path":path}), cancel).map(Outcome::Geometry)
        }
    }
}

enum ExportPayload {
    Ghx(String),
    Geometry {
        objects: Vec<GeometryRecord>,
        document: Option<Json>,
        layers: BTreeMap<String, ExportLayer>,
        blocks: block_export::Blocks,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ExportLayer {
    color: Option<[u8; 3]>,
    visible: bool,
}

fn prepare_geometry_export(
    doc: &mut Document,
    selected: Option<&BTreeSet<NodeId>>,
    rhino: bool,
) -> Result<ExportPayload, String> {
    let mut layers = BTreeMap::new();
    let (objects, document, blocks) =
        collect_geometry_records(doc, selected, rhino.then_some(&mut layers), None)?;
    Ok(ExportPayload::Geometry {
        objects,
        document,
        layers,
        blocks,
    })
}

fn export_file(
    path: &Path,
    payload: ExportPayload,
    cancel: Arc<AtomicBool>,
) -> Result<Outcome, String> {
    if path.exists() {
        return Err("A file already exists at that path. Choose a new filename.".into());
    }
    match (extension(path).as_str(), payload) {
        ("ghx", ExportPayload::Ghx(xml)) => {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled.".into());
            }
            write_new(path, xml.as_bytes())?;
            Ok(Outcome::Export(
                format!("Saved {}", path.display()),
                Vec::new(),
            ))
        }
        ("gh", ExportPayload::Ghx(xml)) => {
            let mut command = Command::new(gh_converter()?);
            command.arg("encode").arg(path);
            run_process(command, xml.into_bytes(), cancel)?;
            Ok(Outcome::Export(
                format!("Saved {}", path.display()),
                Vec::new(),
            ))
        }
        (
            ext,
            ExportPayload::Geometry {
                objects,
                document,
                layers,
                blocks,
            },
        ) => {
            let [_, export] = geometry_file_commands(ext)
                .ok_or("Use a .3dm, .step, .stp, .igs or .iges filename.")?;
            let r = bridge(
                export,
                json!({"path":path,"objects":objects,"document":document,"layer_styles":layers,"blocks":blocks,"overwrite":false}),
                cancel,
            )?;
            Ok(Outcome::Export(
                format!("Saved {} object(s) to {}", r.written, path.display()),
                r.warnings,
            ))
        }
        _ => Err("Use a .ghx or .gh filename for a Grasshopper graph.".into()),
    }
}

pub(crate) fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    if let Err(error) = file.write_all(bytes).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(error.to_string());
    }
    Ok(())
}

fn addon_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(path) = std::env::var_os("MANTIS_COMPAT_DIR") {
        roots.push(path.into());
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            roots.push(parent.join("compat"));
            roots.push(parent.join("interop"));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("MantisCAD").join("compat"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(PathBuf::from(home).join(".local/share/mantis-cad/compat"));
    }
    roots.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../interop"));
    roots
}

fn bridge(action: &str, request: Json, cancel: Arc<AtomicBool>) -> Result<BridgeResponse, String> {
    let root = addon_roots().into_iter().find(|root| root.join("compat.py").is_file())
        .ok_or("Install the optional CAD compatibility pack for Rhino, STEP, IGES and B-rep operations. See docs/INTEROP.md.")?;
    let python = std::env::var_os("MANTIS_COMPAT_PYTHON").map(PathBuf::from).or_else(|| {
        ["python/python.exe", ".venv/bin/python", ".venv/Scripts/python.exe"]
            .iter().map(|p| root.join(p)).find(|p| p.is_file())
    }).ok_or("The CAD compatibility pack needs its Python runtime. Run the pack's installer; see docs/INTEROP.md.")?;
    let mut command = Command::new(python);
    command.arg("-I").arg(root.join("compat.py")).arg(action);
    let input = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
    let output = run_process(command, input, cancel)?;
    serde_json::from_slice(&output)
        .map_err(|e| format!("CAD engine returned an invalid response: {e}"))
}

fn gh_converter() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("MANTIS_GH_CONVERTER") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Ok(path);
        }
        return Err("MANTIS_GH_CONVERTER does not point to a file.".into());
    }
    let name = if cfg!(windows) {
        "mantis-gh-io.exe"
    } else {
        "mantis-gh-io"
    };
    for root in addon_roots() {
        for path in [root.join(name), root.join("grasshopper").join(name)] {
            if path.is_file() {
                return Ok(path);
            }
        }
    }
    Err("Binary .gh files need the optional GH archive pack. GHX XML files open directly. See docs/INTEROP.md.".into())
}

fn run_process(
    mut command: Command,
    input: Vec<u8>,
    cancel: Arc<AtomicBool>,
) -> Result<Vec<u8>, String> {
    if input.len() > MAX_IO {
        return Err("CAD request exceeds 64 MiB.".into());
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled.".into());
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW, keeping native UX quiet.
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("Cannot start CAD engine: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("CAD input pipe unavailable")?;
    let stdout = child.stdout.take().ok_or("CAD output pipe unavailable")?;
    let stderr = child
        .stderr
        .take()
        .ok_or("CAD diagnostic pipe unavailable")?;
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let output_reader = std::thread::spawn(move || read_bounded(stdout, MAX_IO));
    let error_reader = std::thread::spawn(move || read_bounded(stderr, 1024 * 1024));
    let started = Instant::now();
    let status = loop {
        if cancel.load(Ordering::Relaxed) || started.elapsed() > Duration::from_secs(120) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = writer.join();
            let _ = output_reader.join();
            let _ = error_reader.join();
            return Err(if cancel.load(Ordering::Relaxed) {
                "Cancelled."
            } else {
                "CAD operation exceeded two minutes."
            }
            .into());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error.to_string());
            }
        }
    };
    let written = writer.join().map_err(|_| "CAD writer stopped.")?;
    let output = output_reader.join().map_err(|_| "CAD reader stopped.")??;
    let error = error_reader
        .join()
        .map_err(|_| "CAD diagnostic reader stopped.")??;
    if !status.success() {
        let detail = String::from_utf8_lossy(&error);
        return Err(format!(
            "CAD engine failed: {}",
            if detail.trim().is_empty() {
                status.to_string()
            } else {
                detail.trim().into()
            }
        ));
    }
    written.map_err(|e| format!("Cannot send CAD request: {e}"))?;
    Ok(output)
}

fn collect_records(
    doc: &mut Document,
    selected: Option<&BTreeSet<NodeId>>,
) -> Result<(Vec<GeometryRecord>, Option<Json>), String> {
    let (objects, document, _) = collect_geometry_records(doc, selected, None, None)?;
    Ok((objects, document))
}

fn collect_geometry_records(
    doc: &mut Document,
    selected: Option<&BTreeSet<NodeId>>,
    mut layer_styles: Option<&mut BTreeMap<String, ExportLayer>>,
    mut owners: Option<&mut Vec<NodeId>>,
) -> Result<(Vec<GeometryRecord>, Option<Json>, block_export::Blocks), String> {
    doc.evaluate();
    if selected.is_some_and(BTreeSet::is_empty) {
        return Err("Select geometry nodes first, or turn off Selected geometry only.".into());
    }
    let graph = doc.display_graph();
    let mut nodes: Vec<_> = graph
        .nodes
        .values()
        .filter(|node| node.type_name != "cage_control")
        .filter(|n| {
            selected
                .map(|s| s.contains(&n.id))
                .unwrap_or_else(|| n.preview())
        })
        .collect();
    nodes.sort_by(|a, b| {
        a.pos
            .1
            .total_cmp(&b.pos.1)
            .then(a.pos.0.total_cmp(&b.pos.0))
            .then(a.id.cmp(&b.id))
    });
    let mut objects = Vec::new();
    let mut blocks = block_export::Blocks::default();
    let include_annotations = layer_styles.is_some();
    let connections: Option<block_export::Connections> = include_annotations.then(|| {
        graph
            .edges
            .iter()
            .map(|edge| (edge.to, edge.from))
            .collect()
    });
    let mut budget = MAX_IO;
    let document_text = inherited_document(graph, nodes.iter().map(|n| n.id))?;
    let document = document_text
        .map(|text| {
            spend_geometry(&mut budget, text.len())?;
            serde_json::from_str(text).map_err(|e| format!("Invalid CAD document metadata: {e}"))
        })
        .transpose()?;
    let imported_styles = if layer_styles.is_some() {
        model_layers::styles(document.as_ref())?
    } else {
        BTreeMap::new()
    };
    for node in nodes {
        if let Some(error) = doc.last_eval.errors.get(&node.id) {
            if selected.is_some() {
                return Err(format!(
                    "Selected {} cannot be evaluated: {error}",
                    node.type_name
                ));
            }
            continue;
        }
        let start = objects.len();
        let mut placement = if let Some(connections) = &connections {
            blocks.placement(doc, graph, node, connections, &mut budget)?
        } else {
            None
        };
        let imported = (node.type_name == "imported_geometry")
            .then(|| node.params.get("data").and_then(ParamValue::as_text))
            .flatten();
        if let Some(data) = imported {
            spend_geometry(&mut budget, data.len())?;
            let record = GeometryRecord::from_json(data)?;
            match record.geometry {
                // The native exchange bridge has no writer for these DXF annotations.
                GeometryData::PlanarText { .. }
                | GeometryData::LinearDimension { .. }
                | GeometryData::RadialDimension { .. }
                | GeometryData::AngularDimension { .. }
                | GeometryData::LeaderAnnotation { .. }
                | GeometryData::OrdinateDimension { .. } => {}
                GeometryData::AnnotationDot { .. } if !include_annotations => {}
                _ => objects.push(record),
            }
        } else if placement.is_none() {
            if let Some(values) = doc.last_eval.outputs.get(&node.id) {
                for value in values {
                    collect_value(
                        value,
                        &node.type_name,
                        &mut objects,
                        &mut budget,
                        0,
                        include_annotations,
                    )?;
                }
            }
        }
        if let Some(owners) = owners.as_deref_mut() {
            owners.extend(std::iter::repeat_n(node.id, objects.len() - start));
        }
        if let Some(styles) = layer_styles
            .as_deref_mut()
            .filter(|_| objects.len() > start || placement.is_some())
        {
            if node.params.contains_key(layers::LAYER_MEMBERSHIP) {
                let label = if let Some(layer) = layers::membership(graph, node) {
                    let mut label = layers::name(&graph.nodes[&layer]);
                    let style = model_layers::layer_style(graph, layer);
                    if imported.is_some() && model_layers::original_assignment(node, layer, &label)
                    {
                        let source_name = &objects[start].layer;
                        if let Some(original) = imported_styles.get(source_name) {
                            if original == &style {
                                continue;
                            }
                            label.clone_from(source_name);
                        }
                    }
                    if styles
                        .get(&label)
                        .is_some_and(|existing| existing != &style)
                    {
                        return Err(format!("Layer ‘{label}’ has conflicting export styles."));
                    }
                    styles.insert(label.clone(), style);
                    label
                } else {
                    "Default".into()
                };
                for object in &mut objects[start..] {
                    object.layer.clone_from(&label);
                }
                if let Some(placement) = &mut placement {
                    placement.layer = label;
                }
            }
        }
        if let Some(placement) = placement {
            blocks.placements.push(placement);
        }
    }
    if objects.is_empty() && blocks.placements.is_empty() {
        return Err("No geometry to export or operate on.".into());
    }
    let mut bytes = 0usize;
    for record in objects
        .iter()
        .chain(blocks.definitions.values().flat_map(|block| &block.members))
    {
        bytes += record.to_json()?.len();
        if bytes > MAX_IO {
            return Err("Selected geometry exceeds 64 MiB.".into());
        }
    }
    Ok((objects, document, blocks))
}

/// Units and definition tables follow geometry through ordinary graph
/// transforms; the exact geometry source itself is never reused after a transform.
fn inherited_document(
    graph: &Graph,
    nodes: impl Iterator<Item = NodeId>,
) -> Result<Option<&str>, String> {
    let mut incoming = BTreeMap::<NodeId, Vec<NodeId>>::new();
    for edge in &graph.edges {
        incoming.entry(edge.to.0).or_default().push(edge.from.0);
    }
    let mut stack: Vec<_> = nodes.collect();
    let mut seen = BTreeSet::new();
    let mut document: Option<&str> = None;
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(node) = graph.nodes.get(&id) else {
            continue;
        };
        let metadata_node = node
            .params
            .get("__cad_document_node")
            .and_then(ParamValue::as_text)
            .and_then(NodeId::from_hex)
            .and_then(|id| graph.nodes.get(&id));
        let text = metadata_node
            .unwrap_or(node)
            .params
            .get("__cad_document")
            .and_then(ParamValue::as_text);
        if node.params.contains_key("__cad_document_node") && text.is_none() {
            return Err("The shared CAD source document was removed. Undo its removal before exporting preserved objects or running B-rep operations.".into());
        }
        if let Some(text) = text {
            if document.is_some_and(|first| first != text) {
                return Err("The selection contains different imported document settings. Export one source document at a time to preserve units, materials and block definitions.".into());
            }
            document = Some(text);
        }
        if let Some(sources) = incoming.get(&id) {
            stack.extend(sources);
        }
    }
    Ok(document)
}

fn curve_export_bytes(curve: &mantis_kernel::Curve) -> usize {
    match curve {
        mantis_kernel::Curve::Polyline { points, .. } => points.len().saturating_mul(128),
        mantis_kernel::Curve::Nurbs(n) => n
            .control_points
            .len()
            .saturating_mul(192)
            .saturating_add(n.knots.len().saturating_mul(32)),
        mantis_kernel::Curve::PolyCurve(poly) => poly
            .segments()
            .iter()
            .map(curve_export_bytes)
            .fold(1024usize, usize::saturating_add),
        _ => 1024,
    }
}

fn spend_geometry(budget: &mut usize, bytes: usize) -> Result<(), String> {
    *budget = budget
        .checked_sub(bytes)
        .ok_or("Geometry selection exceeds 64 MiB. Select fewer objects.")?;
    Ok(())
}
fn collect_value(
    value: &Value,
    name: &str,
    out: &mut Vec<GeometryRecord>,
    budget: &mut usize,
    depth: usize,
    include_annotations: bool,
) -> Result<(), String> {
    if depth > 32 || out.len() >= 10_000 {
        return Err("Geometry selection exceeds the depth or 10,000-object limit.".into());
    }
    if let Value::List(values) = value {
        for value in values {
            collect_value(value, name, out, budget, depth + 1, include_annotations)?;
        }
    } else {
        // Reserve a conservative serialized geometry estimate BEFORE turning
        // shared Arc meshes into owned records. Repeat must not multiply a
        // large shared mesh into unbounded allocations before the limit check.
        let bytes = match value {
            Value::AnnotationDot(_) if !include_annotations => return Ok(()),
            Value::AnnotationDot(dot) => dot.approximate_bytes().saturating_mul(6),
            Value::Mesh(mesh) => mesh
                .positions
                .len()
                .saturating_add(mesh.normals.len())
                .saturating_mul(128)
                .saturating_add(mesh.indices.len().saturating_mul(48)),
            Value::Curve(curve) => curve_export_bytes(curve),
            Value::Vector(_) => 128,
            _ => 0,
        };
        spend_geometry(budget, bytes.saturating_add(name.len()).saturating_add(256))?;
        if let Some(record) = GeometryRecord::from_value(value, name.into()) {
            out.push(record);
        }
    }
    Ok(())
}

fn insert_records(
    doc: &mut Document,
    records: Vec<GeometryRecord>,
    document: Option<Json>,
    hide: &[NodeId],
    grid_columns: Option<usize>,
) -> Result<BTreeSet<NodeId>, String> {
    if records.is_empty() {
        return Err("No supported geometry was returned.".into());
    }
    if records.len() > 10_000 {
        return Err("Import exceeds 10,000 objects.".into());
    }
    let layer_styles = model_layers::styles(document.as_ref())?;
    let metadata = document
        .map(|d| serde_json::to_string(&d))
        .transpose()
        .map_err(|e| e.to_string())?;
    if metadata.as_ref().is_some_and(|m| m.len() > MAX_IO) {
        return Err("CAD document metadata exceeds 64 MiB.".into());
    }
    let left = doc
        .graph
        .nodes
        .values()
        .map(|n| n.pos.0 + 260.)
        .fold(0., f32::max);
    let mut ops = Vec::new();
    let mut selection = BTreeSet::new();
    let mut total = metadata.as_ref().map_or(0, String::len);
    let layer_bindings = model_layers::import(&doc.graph, &layer_styles, &mut ops, left);
    // One ordinary metadata panel retains original document tables and bytes.
    // Geometry nodes refer to it, so thousands of objects share one source.
    let metadata_id = metadata.map(|metadata| {
        let id = new_node_id();
        ops.push(GraphOp::AddNode {
            id,
            type_name: "panel".into(),
            pos: (left, -150.),
        });
        ops.push(GraphOp::SetParam {
            id,
            key: "text".into(),
            value: ParamValue::Text("CAD source document (shared metadata)".into()),
        });
        ops.push(GraphOp::SetParam {
            id,
            key: "__cad_document".into(),
            value: ParamValue::Text(metadata),
        });
        ops.push(GraphOp::SetParam {
            id,
            key: "__preview".into(),
            value: ParamValue::Bool(false),
        });
        id
    });
    for (i, record) in records.into_iter().enumerate() {
        let json = record.to_json()?;
        total += json.len() + record.name.len() + 256;
        if total > MAX_IO {
            return Err("Import exceeds 64 MiB of geometry.".into());
        }
        let id = new_node_id();
        selection.insert(id);
        let (column, row) = match grid_columns {
            Some(columns) => (i % columns, i / columns),
            None => (i / 20, i % 20),
        };
        ops.push(GraphOp::AddNode {
            id,
            type_name: "imported_geometry".into(),
            pos: (left + column as f32 * 260., row as f32 * 130.),
        });
        ops.push(GraphOp::SetParam {
            id,
            key: "data".into(),
            value: ParamValue::Text(json),
        });
        if !record.name.is_empty() {
            ops.push(GraphOp::SetParam {
                id,
                key: "label".into(),
                value: ParamValue::Text(record.name),
            });
        }
        if let Some(metadata_id) = metadata_id {
            ops.push(GraphOp::SetParam {
                id,
                key: "__cad_document_node".into(),
                value: ParamValue::Text(metadata_id.to_hex()),
            });
        }
        if let Some(layer) = layer_bindings.get(&record.layer) {
            layer.attach(id, &mut ops);
        }
    }
    for id in hide {
        if doc.graph.nodes.contains_key(id) {
            ops.push(GraphOp::SetParam {
                id: *id,
                key: "__preview".into(),
                value: ParamValue::Bool(false),
            });
        }
    }
    doc.end_gesture();
    doc.apply_ops(ops)?;
    Ok(selection)
}

fn insert_graph(doc: &mut Document, ops: Vec<GraphOp>) -> Result<BTreeSet<NodeId>, String> {
    if ops.len() > 100_000 {
        return Err("Imported graph exceeds 100,000 operations.".into());
    }
    let ids: BTreeMap<_, _> = ops
        .iter()
        .filter_map(|op| match op {
            GraphOp::AddNode { id, .. } => Some((*id, new_node_id())),
            _ => None,
        })
        .collect();
    if ids.is_empty() {
        return Err("No supported Grasshopper nodes to import.".into());
    }
    let left = doc
        .graph
        .nodes
        .values()
        .map(|n| n.pos.0 + 260.)
        .fold(0., f32::max);
    let positions = import_positions(&ops, &doc.registry)?;
    let map = |id: NodeId| {
        ids.get(&id)
            .copied()
            .ok_or_else(|| "Import references an unknown node.".to_string())
    };
    let mut remapped = Vec::with_capacity(ops.len());
    for op in ops {
        let op = match op {
            GraphOp::AddNode { id, type_name, .. } => {
                let pos = positions[&id];
                GraphOp::AddNode {
                    id: map(id)?,
                    type_name,
                    pos: (pos.0 + left, pos.1),
                }
            }
            GraphOp::SetParam { id, key, value } => GraphOp::SetParam {
                id: map(id)?,
                key,
                value,
            },
            GraphOp::Connect { from, to } => GraphOp::Connect {
                from: (map(from.0)?, from.1),
                to: (map(to.0)?, to.1),
            },
            _ => {
                return Err("Imported definitions may only add nodes, parameters and wires.".into())
            }
        };
        if !op.is_finite() {
            return Err("Import contains a non-finite value.".into());
        }
        remapped.push(op);
    }
    // Validate internally too: repeated node IDs are not silently overwritten.
    let mut isolated = Graph::new();
    isolated
        .apply_all(&remapped)
        .map_err(|(_, e)| e.to_string())?;
    doc.end_gesture();
    doc.apply_ops(remapped)?;
    Ok(ids.into_values().collect())
}

/// GH sliders are much shorter than Mantis' embedded controls. Preserve the
/// relative columns/order while reserving enough space for readable widgets.
fn import_positions(
    ops: &[GraphOp],
    registry: &mantis_graph::Registry,
) -> Result<BTreeMap<NodeId, (f32, f32)>, String> {
    let mut nodes: Vec<_> = ops
        .iter()
        .filter_map(|op| match op {
            GraphOp::AddNode { id, type_name, pos } => Some((*id, type_name, *pos)),
            _ => None,
        })
        .collect();
    if nodes
        .iter()
        .any(|(_, _, p)| !p.0.is_finite() || !p.1.is_finite() || p.0.abs() > 1e9 || p.1.abs() > 1e9)
    {
        return Err("Imported node position is outside the supported range.".into());
    }
    nodes.sort_by(|a, b| {
        a.2 .1
            .total_cmp(&b.2 .1)
            .then(a.2 .0.total_cmp(&b.2 .0))
            .then(a.0.cmp(&b.0))
    });
    let min_x = nodes.iter().map(|n| n.2 .0).fold(f32::INFINITY, f32::min);
    let min_y = nodes.iter().map(|n| n.2 .1).fold(f32::INFINITY, f32::min);
    let mut skyline = BTreeMap::<i64, f32>::new();
    let mut result = BTreeMap::new();
    for (id, ty, pos) in nodes {
        let x = (pos.0 - min_x) * 1.5;
        let mut y = (pos.1 - min_y) * 1.5;
        let start = (x / 120.).floor() as i64;
        let end = ((x + 210.) / 120.).floor() as i64;
        for column in start..=end {
            y = y.max(skyline.get(&column).copied().unwrap_or(0.));
        }
        let ports = registry
            .get(ty)
            .map(|c| c.inputs().len().max(c.outputs().len()))
            .unwrap_or(1);
        let height =
            (60. + ports as f32 * 20. + if ty == "number_slider" { 42. } else { 0. }).max(110.);
        for column in start..=end {
            skyline.insert(column, y + height + 24.);
        }
        result.insert(id, (x, y));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantis_chain::Identity;
    use mantis_graph::{geometry::GeometrySource, AnnotationDotStyle};
    use mantis_kernel::{Mesh, Plane};

    fn doc() -> Document {
        Document::new(Identity::from_secret_hex("CAD test", &"21".repeat(32)).unwrap())
    }
    fn record() -> GeometryRecord {
        GeometryRecord {
            name: "solid".into(),
            layer: "parts".into(),
            geometry: GeometryData::Mesh {
                mesh: Mesh::box_mesh(&Plane::world_xy(), 2., 3., 4.),
            },
            source: Some(GeometrySource {
                format: "ocp-brep".into(),
                data: "preserved".into(),
                preview_units: None,
            }),
        }
    }
    #[test]
    fn rhino_export_shares_authored_block_definitions_and_retains_placements() {
        let mut d =
            Document::new(Identity::from_secret_hex("block export", &"31".repeat(32)).unwrap());
        let run = |doc: &mut Document, selected: &BTreeSet<NodeId>, command| {
            crate::commands::execute(doc, selected, command)
                .unwrap()
                .selection
        };
        let empty = BTreeSet::new();
        let source = run(&mut d, &empty, "Line 1 2 0 3 2 0");
        let initial = run(&mut d, &source, "Block 1 2 0 Bracket");
        let inserted = run(&mut d, &empty, "Insert 11 2 0 Bracket Rotation=90 Scale=2");
        let selected: BTreeSet<_> = initial.union(&inserted).copied().collect();
        let ExportPayload::Geometry {
            objects, blocks, ..
        } = prepare_geometry_export(&mut d, Some(&selected), true).unwrap()
        else {
            panic!("expected geometry export")
        };
        assert!(objects.is_empty());
        assert_eq!(blocks.definitions.len(), 1);
        assert_eq!(blocks.definitions.values().next().unwrap().members.len(), 1);
        let blocks_json = serde_json::to_value(blocks).unwrap();
        let placements = blocks_json["placements"].as_array().unwrap();
        assert_eq!(placements.len(), 2);
        assert_eq!(placements[0]["definition"], placements[1]["definition"]);
        let placement = placements
            .iter()
            .find(|item| item["transform"][3][0] == 11.0)
            .unwrap();
        assert_eq!(placement["transform"][3][1], 2.0);
        assert_eq!(placement["transform"][0][1], 2.0);

        let ExportPayload::Geometry {
            objects, blocks, ..
        } = prepare_geometry_export(&mut d, Some(&selected), false).unwrap()
        else {
            panic!("expected geometry export")
        };
        assert_eq!(objects.len(), 2);
        assert!(blocks.placements.is_empty());
    }

    #[test]
    fn rhino_export_uses_the_model_layer_without_rewriting_the_archived_object() {
        let mut d = doc();
        let source = record();
        let ids = insert_records(&mut d, vec![source.clone()], None, &[], None).unwrap();
        let mut viewport = crate::viewport::ViewportPanel::new();
        viewport
            .layer_command(&mut d, &ids, &["add", "Build::Fixtures"])
            .unwrap();
        viewport
            .change_layer(&mut d, &ids, "Build::Fixtures")
            .unwrap();
        viewport
            .layer_command(&mut d, &ids, &["color", "Build::Fixtures", "#2080C0"])
            .unwrap();
        viewport
            .layer_command(&mut d, &ids, &["hide", "Build::Fixtures"])
            .unwrap();
        let ExportPayload::Geometry {
            objects, layers, ..
        } = prepare_geometry_export(&mut d, Some(&ids), true).unwrap()
        else {
            panic!("expected geometry export");
        };
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].layer, "Build::Fixtures");
        assert_eq!(objects[0].source, source.source);
        assert_eq!(
            layers["Build::Fixtures"],
            ExportLayer {
                color: Some([32, 128, 192]),
                visible: false
            }
        );
        let ExportPayload::Geometry {
            objects, layers, ..
        } = prepare_geometry_export(&mut d, Some(&ids), false).unwrap()
        else {
            panic!("expected geometry export");
        };
        assert_eq!(objects, [source]);
        assert!(layers.is_empty());
    }

    #[test]
    fn rhino_import_creates_model_layers_and_keeps_the_unchanged_archive_path() {
        use crate::viewport::ViewportPanel;
        let mut d = doc();
        let mut viewport = ViewportPanel::new();
        let empty = BTreeSet::new();
        viewport
            .layer_command(&mut d, &empty, &["add", "Assembly::Fasteners"])
            .unwrap();
        let old_layer_graph = d.graph.clone();
        let mut source = record();
        source.layer = "Assembly::Fasteners".into();
        let metadata = json!({
            "units": 2,
            "model_layer_styles": {
                "Assembly::Fasteners": { "color": [87, 112, 160], "visible": false }
            }
        });
        let imported = insert_records(
            &mut d,
            vec![source.clone()],
            Some(metadata.clone()),
            &[],
            None,
        )
        .unwrap();
        let object = &d.graph.nodes[imported.first().unwrap()];
        let layer = layers::membership(&d.graph, object).unwrap();
        assert_eq!(
            layers::name(&d.graph.nodes[&layer]),
            "Assembly::Fasteners (2)"
        );
        assert_eq!(layers::color(&d.graph, layer), Some([87, 112, 160]));
        assert!(!layers::visible(&d.graph, layer));
        let ExportPayload::Geometry {
            objects,
            document,
            layers: styles,
            ..
        } = prepare_geometry_export(&mut d, None, true).unwrap()
        else {
            panic!("expected a geometry export");
        };
        assert_eq!(objects, vec![source.clone()]);
        assert_eq!(document, Some(metadata));
        assert!(styles.is_empty());

        viewport
            .set_layer_visibility(&mut d, &empty, layer, true)
            .unwrap();
        let ExportPayload::Geometry {
            objects,
            layers: styles,
            ..
        } = prepare_geometry_export(&mut d, None, true).unwrap()
        else {
            panic!("expected a geometry export");
        };
        assert_eq!(objects, vec![source]);
        assert!(styles["Assembly::Fasteners"].visible);
        d.undo_pending().unwrap();
        d.undo_pending().unwrap();
        assert_eq!(d.graph, old_layer_graph);
    }

    #[test]
    fn rhino_export_retains_edited_dot_style_and_excludes_notes_from_solid_exchange() {
        let mut d = doc();
        let style = AnnotationDotStyle {
            font_height: 26,
            font_face: "Arial".into(),
            secondary_text: "후속 검토".into(),
        };
        let source = GeometryRecord {
            name: "Note".into(),
            layer: "Review".into(),
            geometry: GeometryData::AnnotationDot {
                anchor: Vec3::new(1.0, 2.0, 3.0),
                text: "검토".into(),
                style: Some(style.clone()),
            },
            source: None,
        };
        let metadata = json!({
            "model_layer_styles": {
                "Review": { "color": [87, 112, 160], "visible": true }
            }
        });
        let selected =
            insert_records(&mut d, vec![source.clone()], Some(metadata), &[], None).unwrap();
        let modified = crate::commands::execute(&mut d, &selected, "SetDotText 검토 완료")
            .unwrap()
            .selection;
        let moved = crate::commands::execute(&mut d, &modified, "Move 4 0 0")
            .unwrap()
            .selection;
        let ExportPayload::Geometry {
            objects, layers, ..
        } = prepare_geometry_export(&mut d, Some(&moved), true).unwrap()
        else {
            panic!("expected Rhino geometry export");
        };
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].layer, "Review");
        assert_eq!(
            layers["Review"],
            ExportLayer {
                color: Some([87, 112, 160]),
                visible: true
            }
        );
        assert_eq!(
            objects[0].geometry,
            GeometryData::AnnotationDot {
                anchor: Vec3::new(5.0, 2.0, 3.0),
                text: "검토 완료".into(),
                style: Some(style),
            }
        );
        assert!(collect_records(&mut d, Some(&moved)).is_err());

        let solid = record();
        let solid_nodes = insert_records(&mut d, vec![solid.clone()], None, &[], None).unwrap();
        let both: BTreeSet<_> = moved.union(&solid_nodes).copied().collect();
        assert_eq!(collect_records(&mut d, Some(&both)).unwrap().0, vec![solid]);
        assert_eq!(
            prepare_geometry_export(&mut d, Some(&selected), true)
                .ok()
                .map(|payload| {
                    let ExportPayload::Geometry { objects, .. } = payload else {
                        panic!("expected Rhino geometry export");
                    };
                    objects
                }),
            Some(vec![source])
        );
    }

    #[test]
    fn cad_import_is_atomic_undoable_and_preserves_exact_source() {
        let mut d = doc();
        let source = record();
        let ids = insert_records(
            &mut d,
            vec![source.clone()],
            Some(json!({"units":"Millimeters"})),
            &[],
            None,
        )
        .unwrap();
        let (export, metadata) = collect_records(&mut d, Some(&ids)).unwrap();
        assert_eq!(export, vec![source]);
        assert_eq!(metadata.unwrap()["units"], "Millimeters");
        d.undo_pending().unwrap();
        assert!(d.graph.nodes.is_empty());
        d.redo_pending().unwrap();
        assert_eq!(collect_records(&mut d, Some(&ids)).unwrap().0.len(), 1);
        let before = d.graph.clone();
        let mut bad = record();
        if let GeometryData::Mesh { mesh } = &mut bad.geometry {
            mesh.indices[0][0] = u32::MAX;
        }
        assert!(insert_records(&mut d, vec![record(), bad], None, &[], None).is_err());
        assert_eq!(d.graph, before);
    }
    #[test]
    fn repeated_graph_import_remaps_ids_and_keeps_existing_graph() {
        let mut d = doc();
        let original = NodeId(1);
        let ops = vec![
            GraphOp::AddNode {
                id: original,
                type_name: "number_slider".into(),
                pos: (0., 0.),
            },
            GraphOp::SetParam {
                id: original,
                key: "value".into(),
                value: ParamValue::Number(4.),
            },
        ];
        let first = insert_graph(&mut d, ops.clone()).unwrap();
        let second = insert_graph(&mut d, ops).unwrap();
        assert!(first.is_disjoint(&second));
        assert_eq!(d.graph.nodes.len(), 2);
        d.undo_pending().unwrap();
        assert_eq!(d.graph.nodes.len(), 1);
    }
    #[test]
    fn surface_control_points_import_in_uv_rows_and_undo_together() {
        let mut d = doc();
        let before = d.graph.clone();
        let records = (0..6)
            .map(|i| GeometryRecord {
                name: format!("Control U{} V{}", i % 3 + 1, i / 3 + 1),
                layer: "Control points".into(),
                geometry: GeometryData::Point {
                    point: mantis_kernel::Vec3::new((i % 3) as f64, (i / 3) as f64, 0.),
                },
                source: None,
            })
            .collect::<Vec<_>>();
        let ids = insert_records(&mut d, records.clone(), None, &[], Some(3)).unwrap();
        let sorted = collect_records(&mut d, Some(&ids)).unwrap().0;
        assert_eq!(
            sorted.iter().map(|record| &record.name).collect::<Vec<_>>(),
            records
                .iter()
                .map(|record| &record.name)
                .collect::<Vec<_>>()
        );
        let mut layout = ids
            .iter()
            .map(|id| d.graph.nodes[id].pos)
            .collect::<Vec<_>>();
        layout.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
        for pair in layout.chunks_exact(3) {
            assert_eq!(pair[0].1, pair[2].1);
            assert_eq!(pair[2].0 - pair[0].0, 520.);
        }
        assert_ne!(layout[0].1, layout[3].1);
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
    }

    #[test]
    fn changed_geometry_does_not_reuse_stale_cad_source() {
        let mut d = doc();
        let original = insert_records(&mut d, vec![record()], None, &[], None).unwrap();
        let moved = crate::commands::execute(&mut d, &original, "Move 10 0 0")
            .unwrap()
            .selection;
        let records = collect_records(&mut d, Some(&moved)).unwrap().0;
        assert!(records[0].source.is_none());
        let GeometryData::Mesh { mesh } = &records[0].geometry else {
            panic!()
        };
        assert_eq!(mesh.bbox().min.x, 10.);
    }
    #[test]
    fn data_limits_and_new_file_writes_protect_input() {
        assert!(read_bounded(&b"12345"[..], 4).is_err());
        assert_eq!(parse_indices("1, 2 3", "edge").unwrap(), vec![1, 2, 3]);
        assert!(parse_indices("1 -2", "edge").is_err());
        let path = std::env::temp_dir().join(format!("mantis-cad-test-{}", new_node_id().to_hex()));
        write_new(&path, b"original").unwrap();
        assert!(write_new(&path, b"changed").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn stale_brep_results_and_completed_export_cancellation_are_handled() {
        let mut d = doc();
        let revision = graph_revision(&d.graph).unwrap();
        insert_records(&mut d, vec![record()], None, &[], None).unwrap();
        let before = d.graph.clone();
        let (sender, receiver) = mpsc::channel();
        sender
            .send(Ok(Outcome::Geometry(BridgeResponse {
                objects: vec![record()],
                ..Default::default()
            })))
            .unwrap();
        let mut ui = CadIo {
            job: Some(Job {
                receiver,
                cancel: Arc::new(AtomicBool::new(false)),
                workspace: "one".into(),
                hide: vec![],
                context: JobContext::Brep(revision),
            }),
            ..Default::default()
        };
        assert!(ui.poll(&mut d, "one").is_none());
        assert_eq!(d.graph, before);
        assert!(ui.status.contains("Graph changed"));
        let (sender, receiver) = mpsc::channel();
        sender
            .send(Ok(Outcome::Export("Saved file.3dm".into(), vec![])))
            .unwrap();
        ui.job = Some(Job {
            receiver,
            cancel: Arc::new(AtomicBool::new(true)),
            workspace: "one".into(),
            hide: vec![],
            context: JobContext::Export("file.3dm".into()),
        });
        ui.poll(&mut d, "one");
        assert_eq!(ui.status, "Saved file.3dm");
    }
    #[test]
    fn cap_keeps_the_original_node_when_one_of_its_objects_is_unchanged() {
        let mut d = doc();
        let ids = insert_records(&mut d, vec![record(), record()], None, &[], None).unwrap();
        let mut owners = Vec::new();
        collect_geometry_records(&mut d, Some(&ids), None, Some(&mut owners)).unwrap();
        let (sender, receiver) = mpsc::channel();
        sender
            .send(Ok(Outcome::Geometry(BridgeResponse {
                objects: vec![record(), record()],
                unchanged_objects: vec![1],
                ..Default::default()
            })))
            .unwrap();
        let mut ui = CadIo {
            job: Some(Job {
                receiver,
                cancel: Arc::new(AtomicBool::new(false)),
                workspace: "one".into(),
                hide: vec![owners[1], owners[0], owners[0]],
                context: JobContext::Brep(graph_revision(&d.graph).unwrap()),
            }),
            ..Default::default()
        };
        let added = ui.poll(&mut d, "one").unwrap();
        assert_eq!(added.len(), 2);
        assert!(d.graph.nodes[&owners[0]].preview());
        assert!(!d.graph.nodes[&owners[1]].preview());
    }
    #[test]
    fn metadata_is_shared_and_geometry_budget_precedes_deep_copy() {
        let mut d = doc();
        let metadata = json!({"units":2,"source_3dm_base64":"A".repeat(100_000)});
        let ids = insert_records(
            &mut d,
            vec![record(); 100],
            Some(metadata.clone()),
            &[],
            None,
        )
        .unwrap();
        assert_eq!(
            d.graph
                .nodes
                .values()
                .filter(|n| n.params.contains_key("__cad_document"))
                .count(),
            1
        );
        let one = BTreeSet::from([*ids.iter().next_back().unwrap()]);
        assert_eq!(
            collect_records(&mut d, Some(&one)).unwrap().1,
            Some(metadata)
        );
        let mut out = Vec::new();
        let mut budget = 1024;
        assert!(collect_value(&record().value(), "box", &mut out, &mut budget, 0, false).is_err());
        assert!(out.is_empty());
    }
    #[test]
    fn imported_short_grasshopper_sliders_get_readable_spacing() {
        let ops = (1..=3)
            .map(|i| GraphOp::AddNode {
                id: NodeId(i),
                type_name: "number_slider".into(),
                pos: (0., i as f32 * 25.),
            })
            .collect::<Vec<_>>();
        let positions = import_positions(&ops, &mantis_graph::Registry::standard()).unwrap();
        assert!(positions[&NodeId(2)].1 - positions[&NodeId(1)].1 >= 140.);
        assert!(positions[&NodeId(3)].1 - positions[&NodeId(2)].1 >= 140.);
    }
    #[test]
    fn missing_document_tables_are_reported_instead_of_losing_units() {
        let mut d = doc();
        let ids =
            insert_records(&mut d, vec![record()], Some(json!({"units":8})), &[], None).unwrap();
        let metadata = d
            .graph
            .nodes
            .values()
            .find(|n| n.params.contains_key("__cad_document"))
            .unwrap()
            .id;
        d.apply_op(GraphOp::RemoveNode { id: metadata }).unwrap();
        assert!(collect_records(&mut d, Some(&ids))
            .unwrap_err()
            .contains("source document was removed"));
        d.undo_pending().unwrap();
        assert!(collect_records(&mut d, Some(&ids)).is_ok());
    }
    #[test]
    fn graph_transforms_keep_document_units_without_reusing_exact_shape() {
        let mut d = doc();
        let ids =
            insert_records(&mut d, vec![record()], Some(json!({"units":8})), &[], None).unwrap();
        let moved = crate::commands::execute(&mut d, &ids, "Move 10 0 0")
            .unwrap()
            .selection;
        let (objects, metadata) = collect_records(&mut d, Some(&moved)).unwrap();
        assert_eq!(metadata.unwrap()["units"], 8);
        assert!(objects[0].source.is_none());
    }
}
