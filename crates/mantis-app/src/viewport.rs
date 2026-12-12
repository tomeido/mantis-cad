//! 3D viewport: z-up CAD camera, scene collection from eval outputs, and a
//! small glow renderer driven through an egui paint callback.
//!
//! Camera/projection math is written with `mantis_kernel::Mat4` (f64) and
//! converted to f32 column-major arrays right before upload.

mod annotation;
mod boundary_selection;
pub(crate) mod clipping;
mod construction_plane;
mod control_grips;
mod curvature_graph;
mod curve_chain_selection;
mod curve_ends;
mod curve_snap;
mod draft_angle;
mod drawing;
mod duplicate_objects;
mod edge_overlay;
pub(crate) mod groups;
mod intersection_snaps;
pub(crate) mod layers;
mod named_selections;
mod named_views;
pub(crate) mod object_locks;
mod snapping;
mod transform_handles;

use crate::commands::{MeasurementDimension, RevisionCloudPointOptions};
use crate::state::Document;
use clipping::Clipping;
pub use construction_plane::{ConstructionPlanes, NamedConstructionPlanes};
use control_grips::{ControlGrips, ControlMode};
use curvature_graph::CurvatureGraph;
use curve_ends::CurveEnds;
use draft_angle::DraftAngle;
pub(crate) use drawing::AngleSource;
pub(crate) use drawing::CoordinateAxes;
use drawing::{Drawing, SnapPreview, Tool};
use edge_overlay::EdgeOverlay;
use mantis_graph::{EvalOutput, Graph, NodeId, Value};
use mantis_kernel::solid::MeshEdgeKind;
use mantis_kernel::{BBox, Curve, Mat4, Mesh, Plane, Vec3};
pub use named_selections::NamedSelections;
pub use named_views::NamedViewportViews;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use transform_handles::TransformHandles;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrawingSettings {
    pub grid_spacing: f64,
    pub snap_spacing: f64,
    pub ortho_angle: f64,
    pub show_grid: bool,
    pub show_move_handles: bool,
    pub project_object_snaps: bool,
    pub object_snaps_disabled: bool,
    pub snap_to_locked: bool,
    pub planar: bool,
    #[serde(skip_serializing_if = "snapping::SnapModes::is_empty")]
    snap_modes: snapping::SnapModes,
}

impl Default for DrawingSettings {
    fn default() -> Self {
        Self {
            grid_spacing: 1.0,
            snap_spacing: 1.0,
            ortho_angle: 90.0,
            show_grid: true,
            show_move_handles: false,
            project_object_snaps: false,
            object_snaps_disabled: false,
            snap_to_locked: true,
            planar: false,
            snap_modes: snapping::SnapModes::default(),
        }
    }
}

impl DrawingSettings {
    pub fn validate(self) -> Result<(), String> {
        if !(1e-9..=1e9).contains(&self.grid_spacing) || !(1e-9..=1e9).contains(&self.snap_spacing)
        {
            return Err("Grid and snap spacing must be between 1e-9 and 1e9 model units.".into());
        }
        if !(1e-6..=180.0).contains(&self.ortho_angle) {
            return Err("OrthoAngle must be between 0.000001 and 180 degrees.".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObjectVisibility {
    hidden: BTreeSet<NodeId>,
    isolated_hidden: BTreeSet<NodeId>,
}

impl ObjectVisibility {
    pub fn is_empty(&self) -> bool {
        self.hidden.is_empty() && self.isolated_hidden.is_empty()
    }

    fn shows(&self, node: NodeId) -> bool {
        !self.hidden.contains(&node) && !self.isolated_hidden.contains(&node)
    }
}

// ---------------------------------------------------------------------------
// colors
// ---------------------------------------------------------------------------

const BG: [f32; 4] = [0.110, 0.122, 0.141, 1.0]; // #1c1f24
const MESH_COLOR: [f32; 4] = [0.490, 0.624, 0.769, 1.0]; // #7d9fc4 steel blue
const SELECTED_COLOR: [f32; 4] = [0.910, 0.588, 0.235, 1.0]; // #e8963c orange
const CURVE_COLOR: [f32; 4] = [0.784, 0.804, 0.831, 1.0]; // #c8cdd4 light
const LOCKED_COLOR: [u8; 3] = [137, 149, 162];
const POINT_COLOR: [f32; 4] = [0.941, 0.784, 0.431, 1.0]; // #f0c86e
const GRID_COLOR: [f32; 4] = [0.227, 0.247, 0.278, 1.0]; // #3a3f47
const AXIS_X: [f32; 4] = [0.898, 0.325, 0.239, 1.0];
const AXIS_Y: [f32; 4] = [0.325, 0.769, 0.329, 1.0];
const AXIS_Z: [f32; 4] = [0.271, 0.463, 0.910, 1.0];

const FOVY: f64 = 45.0 * std::f64::consts::PI / 180.0;
pub const CAMERA_DISTANCE_RANGE: std::ops::RangeInclusive<f64> = 0.05..=100_000_000.0;
const ZNEAR: f64 = 0.05;
const ZFAR: f64 = 500.0;
/// Segments used to tessellate nonlinear preview curves.
const CURVE_SEGS: usize = 96;

/// Surface inspection is a display setting; it never changes the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceDisplay {
    #[default]
    Shaded,
    Wireframe,
    Zebra,
}

impl SurfaceDisplay {
    fn label(self) -> &'static str {
        match self {
            Self::Shaded => "Shaded",
            Self::Wireframe => "Wireframe",
            Self::Zebra => "Zebra",
        }
    }
}

const ZEBRA_HELP: &str = "Inspect reflected stripes on the preview mesh. Orbit to inspect different directions; adjust density for broad or local changes. Tessellation and vertex normals affect the result. This preview does not certify analytic G1/G2 or Class-A surface continuity.";

// ---------------------------------------------------------------------------
// camera math (pure — unit tested)
// ---------------------------------------------------------------------------

/// Right-handed perspective projection (OpenGL clip space, -1..1 depth).
pub fn perspective(fovy: f64, aspect: f64, znear: f64, zfar: f64) -> Mat4 {
    let f = 1.0 / (fovy * 0.5).tan();
    let aspect = if aspect.abs() < 1e-9 { 1.0 } else { aspect };
    let mut m = Mat4([[0.0; 4]; 4]);
    m.0[0][0] = f / aspect;
    m.0[1][1] = f;
    m.0[2][2] = (zfar + znear) / (znear - zfar);
    m.0[2][3] = -1.0;
    m.0[3][2] = 2.0 * zfar * znear / (znear - zfar);
    m
}

/// Right-handed look-at view matrix.
pub fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> Mat4 {
    let f = (target - eye).normalized();
    let mut s = f.cross(up).normalized();
    if s == Vec3::ZERO {
        // Looking straight along `up`: pick a stable side vector.
        s = f.cross(Vec3::X).normalized();
        if s == Vec3::ZERO {
            s = f.cross(Vec3::Y).normalized();
        }
    }
    let u = s.cross(f);
    let mut m = Mat4::identity();
    m.0[0][0] = s.x;
    m.0[1][0] = s.y;
    m.0[2][0] = s.z;
    m.0[0][1] = u.x;
    m.0[1][1] = u.y;
    m.0[2][1] = u.z;
    m.0[0][2] = -f.x;
    m.0[1][2] = -f.y;
    m.0[2][2] = -f.z;
    m.0[3][0] = -s.dot(eye);
    m.0[3][1] = -u.dot(eye);
    m.0[3][2] = f.dot(eye);
    m
}

/// Column-major f32 array for GL upload.
pub fn mat4_to_f32(m: &Mat4) -> [f32; 16] {
    let mut out = [0.0f32; 16];
    for c in 0..4 {
        for r in 0..4 {
            out[c * 4 + r] = m.0[c][r] as f32;
        }
    }
    out
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraView {
    #[default]
    Perspective,
    Top,
    Bottom,
    Front,
    Back,
    Right,
    Left,
}

impl CameraView {
    const ALL: [Self; 7] = [
        Self::Perspective,
        Self::Top,
        Self::Bottom,
        Self::Front,
        Self::Back,
        Self::Right,
        Self::Left,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Perspective => "Perspective",
            Self::Top => "Top",
            Self::Bottom => "Bottom",
            Self::Front => "Front",
            Self::Back => "Back",
            Self::Right => "Right",
            Self::Left => "Left",
        }
    }

    pub fn is_perspective(&self) -> bool {
        *self == Self::Perspective
    }

    fn direction(self) -> Option<Vec3> {
        match self {
            Self::Perspective => None,
            Self::Top => Some(-Vec3::Z),
            Self::Bottom => Some(Vec3::Z),
            Self::Front => Some(Vec3::Y),
            Self::Back => Some(-Vec3::Y),
            Self::Right => Some(-Vec3::X),
            Self::Left => Some(Vec3::X),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlanCamera {
    pub(crate) projection_plane: Plane,
    pub(crate) construction_plane: Plane,
}

/// Z-up orbit camera (spherical coordinates around a target point).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub view: CameraView,
    pub plan: Option<PlanCamera>,
    pub orientation: Option<Plane>,
    pub target: Vec3,
    pub distance: f64,
    /// Radians around +Z, 0 = looking from +X.
    pub yaw: f64,
    /// Radians above the XY plane, clamped to just under ±90°.
    pub pitch: f64,
}

pub(crate) enum DrawingView {
    Parallel(Plane),
    Perspective(mantis_kernel::solid::DrawingPerspective),
}

impl Default for Camera {
    fn default() -> Self {
        Camera {
            view: CameraView::default(),
            plan: None,
            orientation: None,
            target: Vec3::ZERO,
            distance: 14.0,
            yaw: 0.9,
            pitch: 0.55,
        }
    }
}

impl Camera {
    const MAX_PITCH: f64 = 1.55; // < pi/2, keeps look_at well-conditioned

    fn view_plane(&self) -> Option<Plane> {
        self.orientation
            .or_else(|| self.plan.map(|plan| plan.projection_plane))
    }

    /// Eye position in world space. Orthographic zoom changes the view width.
    pub fn eye(&self) -> Vec3 {
        self.target
            - self.forward()
                * if self.view.is_perspective() {
                    self.distance
                } else {
                    self.depth_range().1 * 0.5
                }
    }

    fn forward(&self) -> Vec3 {
        if let Some(plane) = self.view_plane() {
            return -plane.normal();
        }
        self.view.direction().unwrap_or_else(|| {
            let (sp, cp) = self.pitch.sin_cos();
            let (sy, cy) = self.yaw.sin_cos();
            -Vec3::new(cp * cy, cp * sy, sp)
        })
    }

    pub fn right(&self) -> Vec3 {
        if let Some(plane) = self.view_plane() {
            return plane.x_axis;
        }
        let up = if matches!(self.view, CameraView::Top | CameraView::Bottom) {
            Vec3::Y
        } else {
            Vec3::Z
        };
        let right = self.forward().cross(up).normalized();
        if right == Vec3::ZERO {
            Vec3::new(-self.yaw.sin(), self.yaw.cos(), 0.0)
        } else {
            right
        }
    }

    pub fn up(&self) -> Vec3 {
        self.right().cross(self.forward()).normalized()
    }

    pub(crate) fn drawing_view(&self) -> DrawingView {
        let basis = Plane {
            origin: Vec3::ZERO,
            x_axis: self.right(),
            y_axis: self.up(),
        };
        if self.view.is_perspective() {
            DrawingView::Perspective(mantis_kernel::solid::DrawingPerspective {
                frame: Plane {
                    origin: self.eye(),
                    ..basis
                },
                focus: self.distance,
                near: self.depth_range().0,
            })
        } else {
            DrawingView::Parallel(basis)
        }
    }

    fn half_height(&self) -> f64 {
        self.distance * (FOVY * 0.5).tan()
    }

    pub fn orbit(&mut self, dx: f64, dy: f64) {
        if let Some(plane) = &mut self.orientation {
            let yaw = Mat4::rotation_axis(Vec3::ZERO, plane.y_axis, -dx * 0.008);
            let right = yaw.transform_vector(plane.x_axis).normalized();
            let pitch = Mat4::rotation_axis(Vec3::ZERO, right, -dy * 0.008);
            let up = pitch.transform_vector(plane.y_axis);
            plane.x_axis = right;
            plane.y_axis = (up - right * right.dot(up)).normalized();
            return;
        }
        self.yaw -= dx * 0.008;
        self.pitch = (self.pitch + dy * 0.008).clamp(-Self::MAX_PITCH, Self::MAX_PITCH);
    }

    /// Screen-space pan: `px_height` is the viewport height in points.
    pub fn pan(&mut self, dx: f64, dy: f64, px_height: f64) {
        let world_per_px = 2.0 * self.half_height() / px_height.max(1.0);
        self.target =
            self.target - self.right() * (dx * world_per_px) + self.up() * (dy * world_per_px);
    }

    /// Exponential dolly from scroll.
    pub fn dolly(&mut self, scroll: f64) {
        self.distance = (self.distance * (-scroll * 0.0015).exp())
            .clamp(*CAMERA_DISTANCE_RANGE.start(), *CAMERA_DISTANCE_RANGE.end());
    }

    fn zoom_to_window(&mut self, viewport: egui::Rect, window: egui::Rect) {
        let window = viewport.intersect(window);
        if window.width() < 6.0 || window.height() < 6.0 {
            return;
        }
        let delta = window.center() - viewport.center();
        let fraction = (window.width() / viewport.width()).max(window.height() / viewport.height());
        self.pan(
            -f64::from(delta.x),
            -f64::from(delta.y),
            f64::from(viewport.height()),
        );
        self.distance = (self.distance * f64::from(fraction))
            .clamp(*CAMERA_DISTANCE_RANGE.start(), *CAMERA_DISTANCE_RANGE.end());
    }

    /// Frame the given bounding box (no-op target reset if empty).
    pub fn zoom_to_fit(&mut self, bbox: &BBox, aspect: f64) {
        if bbox.is_empty() {
            self.target = Vec3::ZERO;
            self.distance = 14.0;
            return;
        }
        self.target = bbox.center();
        let radius = (bbox.diagonal() * 0.5).max(0.001);
        let half_fov = ((FOVY * 0.5).tan() * aspect.clamp(0.05, 1.0)).atan();
        self.distance = (radius / half_fov.sin() * 1.15).clamp(0.1, *CAMERA_DISTANCE_RANGE.end());
    }

    // Expand the same depth interval for rendering, snapping and picking millimeter models.
    fn depth_range(&self) -> (f64, f64) {
        let scale = (self.distance / 400.0).max(1.0);
        (ZNEAR * scale, (self.distance * 2.0).max(ZFAR))
    }

    /// Combined projection * view matrix for the given aspect ratio.
    pub fn view_proj(&self, aspect: f64) -> Mat4 {
        let (near, far) = self.depth_range();
        let projection = if self.view.is_perspective() {
            perspective(FOVY, aspect, near, far)
        } else {
            let height = self.half_height();
            let width = height * aspect.max(1e-9);
            Mat4([
                [width.recip(), 0.0, 0.0, 0.0],
                [0.0, height.recip(), 0.0, 0.0],
                [0.0, 0.0, -2.0 / (far - near), 0.0],
                [0.0, 0.0, -(far + near) / (far - near), 1.0],
            ])
        };
        projection * look_at(self.eye(), self.target, self.up())
    }
}

// ---------------------------------------------------------------------------
// scene collection (pure — unit tested)
// ---------------------------------------------------------------------------

/// One previewable geometry item, tagged with its producing node.
#[derive(Debug, Clone)]
pub enum SceneGeom {
    Mesh(Arc<Mesh>),
    Curve(Arc<Curve>),
    Point(Vec3),
    AnnotationDot(mantis_graph::AnnotationDot),
    AlignedDimension(mantis_graph::AlignedDimension),
    RadialDimension(mantis_graph::RadialDimension),
    AngularDimension(mantis_graph::AngularDimension),
    OrdinateDimension(mantis_graph::OrdinateDimension),
    LeaderAnnotation(mantis_graph::LeaderAnnotation),
    PlanarText(mantis_graph::PlanarText),
}

impl SceneGeom {
    fn bounds(&self) -> BBox {
        match self {
            Self::Mesh(mesh) => mesh.bbox(),
            Self::Curve(curve) => curve.bbox(),
            Self::Point(point) => BBox::from_points([point]),
            Self::AnnotationDot(dot) => BBox::from_points([&dot.anchor]),
            Self::AlignedDimension(dimension) => dimension.bounds(),
            Self::RadialDimension(dimension) => dimension.bounds(),
            Self::AngularDimension(dimension) => dimension.bounds(),
            Self::OrdinateDimension(dimension) => dimension.bounds(),
            Self::LeaderAnnotation(leader) => leader.bounds(),
            Self::PlanarText(text) => text.bounds(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SceneItem {
    pub node: NodeId,
    pub geom: SceneGeom,
    locked: bool,
}

fn visible_selection(items: &[SceneItem], nodes: &BTreeSet<NodeId>) -> BTreeSet<NodeId> {
    items
        .iter()
        .filter(|item| !item.locked && nodes.contains(&item.node))
        .map(|item| item.node)
        .collect()
}

fn selection_bounds(items: &[SceneItem], selection: &BTreeSet<NodeId>) -> BBox {
    items
        .iter()
        .filter(|item| !item.locked && selection.contains(&item.node))
        .fold(BBox::EMPTY, |bbox, item| bbox.union(item.geom.bounds()))
}

struct ViewportProjection {
    near: f64,
    far: f64,
    rect: egui::Rect,
    eye: Vec3,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
    perspective: bool,
    half_height: f64,
}

impl ViewportProjection {
    fn new(camera: &Camera, rect: egui::Rect) -> Self {
        let (near, far) = camera.depth_range();
        Self {
            near,
            far,
            rect,
            eye: camera.eye(),
            forward: camera.forward(),
            right: camera.right(),
            up: camera.up(),
            perspective: camera.view.is_perspective(),
            half_height: camera.half_height(),
        }
    }

    fn ray(&self, pointer: egui::Pos2) -> (Vec3, Vec3) {
        let x = (2.0 * (pointer.x - self.rect.left()) / self.rect.width() - 1.0) as f64;
        let y = (1.0 - 2.0 * (pointer.y - self.rect.top()) / self.rect.height()) as f64;
        let offset = self.right * (x * self.rect.aspect_ratio() as f64) + self.up * y;
        if self.perspective {
            (
                self.eye,
                (self.forward + offset * (FOVY * 0.5).tan()).normalized(),
            )
        } else {
            (self.eye + offset * self.half_height, self.forward)
        }
    }

    fn depth(&self, point: Vec3) -> f64 {
        (point - self.eye).dot(self.forward)
    }

    fn view_coordinates(&self, point: Vec3) -> Option<[f64; 2]> {
        let delta = point - self.eye;
        let depth = self.depth(point);
        if !point.is_finite() || !(self.near - 1e-9..=self.far + 1e-9).contains(&depth) {
            return None;
        }
        let half_height = if self.perspective {
            depth * (FOVY * 0.5).tan()
        } else {
            self.half_height
        };
        Some([
            delta.dot(self.right) / half_height,
            delta.dot(self.up) / half_height,
        ])
    }

    fn point(&self, point: Vec3) -> Option<egui::Pos2> {
        let [x, y] = self.view_coordinates(point)?;
        Some(egui::pos2(
            self.rect.center().x + x as f32 * self.rect.height() * 0.5,
            self.rect.center().y - y as f32 * self.rect.height() * 0.5,
        ))
    }

    fn baseline_point(&self, pointer: egui::Pos2, endpoints: &[Vec3]) -> Option<(Vec3, bool)> {
        if !self.rect.contains(pointer) {
            return None;
        }
        let (origin, ray) = self.ray(pointer);
        let mut best = None;
        let mut best_distance = 8.0;
        for &point in endpoints {
            if let Some(pixel) = self.point(point) {
                let distance = pixel.distance(pointer);
                if distance < best_distance {
                    best_distance = distance;
                    best = Some(point);
                }
            }
        }
        if let Some(point) = best {
            return Some((point, true));
        }
        if ray.z.abs() <= 1e-10 {
            return None;
        }
        let distance = -origin.z / ray.z;
        if distance <= 0.0 {
            return None;
        }
        let world = origin + ray * distance;
        let point = Vec3::new(world.x, world.y, 0.0);
        self.point(point)?;
        Some((point, false))
    }
}

/// The viewport caches these targets only while picking a baseline.
fn ground_endpoints(scene: &[SceneItem]) -> Vec<Vec3> {
    let mut points = Vec::new();
    let mut add = |p: Vec3| {
        if p.is_finite() && p.z.abs() <= 1e-8 {
            points.push(Vec3::new(p.x, p.y, 0.0));
        }
    };
    for item in scene.iter().filter(|item| !item.locked) {
        match &item.geom {
            SceneGeom::Point(point) => add(*point),
            SceneGeom::Curve(curve) => match curve.as_ref() {
                Curve::Polyline { points, .. } => points.iter().copied().for_each(&mut add),
                curve if !curve.is_closed() => {
                    add(curve.point_at(0.0));
                    add(curve.point_at(1.0));
                }
                _ => {}
            },
            _ => {}
        }
    }
    points
}

fn viewport_curve_points(curve: &Curve) -> Vec<Vec3> {
    match curve {
        Curve::Line { a, b } => vec![*a, *b],
        Curve::PolyCurve(poly) => poly.tessellate(CURVE_SEGS),
        _ => curve.tessellate(CURVE_SEGS),
    }
}

/// Pick visible preview geometry in logical screen points. Meshes use exact
/// ray/triangle intersections; points and curves get a small screen-space target.
#[cfg(test)]
fn pick_scene(
    items: &[SceneItem],
    camera: &Camera,
    rect: egui::Rect,
    pointer: egui::Pos2,
    display: SurfaceDisplay,
) -> Option<NodeId> {
    pick_clipped_scene(items, camera, rect, pointer, display, &[])
}

fn pick_clipped_scene(
    items: &[SceneItem],
    camera: &Camera,
    rect: egui::Rect,
    pointer: egui::Pos2,
    display: SurfaceDisplay,
    clipping: &[(Vec3, Vec3)],
) -> Option<NodeId> {
    if !rect.contains(pointer) || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return None;
    }
    let project = ViewportProjection::new(camera, rect);
    let (origin, direction) = project.ray(pointer);
    let (eye, forward) = (project.eye, project.forward);
    let mut nearest: Option<(f64, NodeId)> = None;
    let mut hit = |point: Vec3, node: NodeId| {
        let depth = (point - eye).dot(forward);
        let distance = (point - eye).dot(direction);
        if (project.near..=project.far).contains(&depth)
            && distance.is_finite()
            && clipping::includes_point(clipping, point)
            && nearest.is_none_or(|(best, _)| distance < best - 1e-8)
        {
            nearest = Some((distance, node));
        }
    };
    for item in items.iter().filter(|item| !item.locked) {
        match &item.geom {
            SceneGeom::Mesh(mesh) if display == SurfaceDisplay::Wireframe => {
                for (a, b) in mesh_edges(mesh) {
                    let Some([a, b]) = clipping::clip_segment(
                        clipping,
                        mesh.positions[a as usize],
                        mesh.positions[b as usize],
                    ) else {
                        continue;
                    };
                    if let Some(point) = screen_segment_hit(&project, pointer, a, b, 6.0) {
                        hit(point, item.node);
                    }
                }
            }
            SceneGeom::Mesh(mesh) => {
                for [a, b, c] in mesh_triangles(mesh) {
                    if let Some(distance) = triangle_hit(origin, direction, a, b, c) {
                        hit(origin + direction * distance, item.node);
                    }
                }
            }
            SceneGeom::Point(point) => {
                if project
                    .point(*point)
                    .is_some_and(|screen| screen.distance(pointer) <= 7.0)
                {
                    hit(*point, item.node);
                }
            }
            SceneGeom::AnnotationDot(_)
            | SceneGeom::AlignedDimension(_)
            | SceneGeom::RadialDimension(_)
            | SceneGeom::AngularDimension(_)
            | SceneGeom::OrdinateDimension(_)
            | SceneGeom::LeaderAnnotation(_)
            | SceneGeom::PlanarText(_) => {}
            SceneGeom::Curve(curve) => {
                let mut points = viewport_curve_points(curve);
                if curve.is_closed() {
                    if let Some(first) = points.first().copied() {
                        points.push(first);
                    }
                }
                for pair in points.windows(2) {
                    let Some([a, b]) = clipping::clip_segment(clipping, pair[0], pair[1]) else {
                        continue;
                    };
                    if let Some(point) = screen_segment_hit(&project, pointer, a, b, 6.0) {
                        hit(point, item.node);
                    }
                }
            }
        }
    }
    nearest.map(|(_, node)| node)
}

fn mesh_triangles(mesh: &Mesh) -> impl Iterator<Item = [Vec3; 3]> + '_ {
    mesh.indices.iter().filter_map(|&[a, b, c]| {
        Some([
            *mesh.positions.get(a as usize)?,
            *mesh.positions.get(b as usize)?,
            *mesh.positions.get(c as usize)?,
        ])
    })
}

fn pick_mesh_face(
    items: &[SceneItem],
    project: &ViewportProjection,
    pointer: egui::Pos2,
    clipping: &[(Vec3, Vec3)],
) -> Option<(NodeId, [Vec3; 3])> {
    let (origin, direction) = project.ray(pointer);
    items
        .iter()
        .filter_map(|item| match &item.geom {
            SceneGeom::Mesh(mesh) => Some((item.node, mesh)),
            _ => None,
        })
        .flat_map(|(node, mesh)| mesh_triangles(mesh).map(move |triangle| (node, triangle)))
        .filter_map(|(node, triangle @ [a, b, c])| {
            let distance = triangle_hit(origin, direction, a, b, c)?;
            let point = origin + direction * distance;
            ((project.near..=project.far).contains(&project.depth(point))
                && clipping::includes_point(clipping, point))
            .then_some((distance, node, triangle))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, node, triangle)| (node, triangle))
}

fn mesh_edges(mesh: &Mesh) -> impl Iterator<Item = (u32, u32)> + '_ {
    mesh.indices
        .iter()
        .copied()
        .filter(|triangle| {
            triangle
                .iter()
                .all(|&index| (index as usize) < mesh.positions.len())
        })
        .flat_map(|[a, b, c]| [(a, b), (b, c), (c, a)])
        .filter(|&(a, b)| a != b)
        .map(|(a, b)| (a.min(b), a.max(b)))
}

fn screen_segment_hit(
    project: &ViewportProjection,
    pointer: egui::Pos2,
    start: Vec3,
    end: Vec3,
    tolerance: f32,
) -> Option<Vec3> {
    let [start, end] = clip_segment_depth(start, end, project)?;
    let a = project.point(start)?;
    let b = project.point(end)?;
    let edge = b - a;
    let t = screen_segment_fraction(pointer, a, edge);
    if (a + edge * t).distance(pointer) > tolerance {
        return None;
    }
    let t = f64::from(t);
    // Perspective-correct interpolation keeps features at the right depth.
    let weight = if project.perspective {
        let da = project.depth(start);
        let db = project.depth(end);
        (t / db) / ((1.0 - t) / da + t / db)
    } else {
        t
    };
    Some(start + (end - start) * weight)
}

fn screen_segment_fraction(pointer: egui::Pos2, start: egui::Pos2, edge: egui::Vec2) -> f32 {
    let length = edge.length_sq();
    if length > 1e-12 {
        ((pointer - start).dot(edge) / length).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn clip_segment_depth(a: Vec3, b: Vec3, project: &ViewportProjection) -> Option<[Vec3; 2]> {
    if !a.is_finite() || !b.is_finite() {
        return None;
    }
    let da = project.depth(a);
    let db = project.depth(b);
    let delta = db - da;
    if delta.abs() < 1e-12 {
        return (project.near..=project.far).contains(&da).then_some([a, b]);
    }
    let near = (project.near - da) / delta;
    let far = (project.far - da) / delta;
    let start = near.min(far).max(0.0);
    let end = near.max(far).min(1.0);
    (start <= end).then_some([a + (b - a) * start, a + (b - a) * end])
}

fn triangle_hit(origin: Vec3, direction: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f64> {
    let edge_a = b - a;
    let edge_b = c - a;
    let p = direction.cross(edge_b);
    let determinant = edge_a.dot(p);
    if !determinant.is_finite() || determinant.abs() < 1e-12 {
        return None;
    }
    let delta = origin - a;
    let u = delta.dot(p) / determinant;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = delta.cross(edge_a);
    let v = direction.dot(q) / determinant;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let distance = edge_b.dot(q) / determinant;
    (distance.is_finite() && distance > 0.0).then_some(distance)
}

pub enum ViewportEvent {
    FacadePoint(Vec3),
    OpenTower,
    Select {
        node: Option<NodeId>,
        additive: bool,
    },
    RestoreSelection(BTreeSet<NodeId>),
    SetLayerVisibility {
        layer: NodeId,
        visible: bool,
    },
    Draw(drawing::Draw),
    InvalidDraw(&'static str),
}

/// Collect all drawable geometry from the eval outputs of preview-enabled
/// nodes, recursing into `List` values (bounded depth against pathology).
pub fn collect_scene(
    graph: &Graph,
    eval: &EvalOutput,
    visibility: &ObjectVisibility,
) -> Vec<SceneItem> {
    let mut items = Vec::new();
    for (id, node) in &graph.nodes {
        if !node.preview() || !visibility.shows(*id) {
            continue;
        }
        if layers::membership(graph, node).is_some_and(|layer| !layers::visible(graph, layer)) {
            continue;
        }
        if let Some(outs) = eval.outputs.get(id) {
            let locked = object_locks::is_locked(node);
            for v in outs {
                collect_value(*id, locked, v, &mut items, 0);
            }
        }
    }
    items
}

fn collect_value(node: NodeId, locked: bool, v: &Value, items: &mut Vec<SceneItem>, depth: usize) {
    match v {
        Value::Mesh(m) => items.push(SceneItem {
            node,
            geom: SceneGeom::Mesh(m.clone()),
            locked,
        }),
        Value::Curve(c) => items.push(SceneItem {
            node,
            geom: SceneGeom::Curve(c.clone()),
            locked,
        }),
        Value::Vector(p) => items.push(SceneItem {
            node,
            geom: SceneGeom::Point(*p),
            locked,
        }),
        Value::AnnotationDot(dot) => items.push(SceneItem {
            node,
            geom: SceneGeom::AnnotationDot(dot.clone()),
            locked,
        }),
        Value::AlignedDimension(dimension) => items.push(SceneItem {
            node,
            geom: SceneGeom::AlignedDimension(*dimension),
            locked,
        }),
        Value::RadialDimension(dimension) => items.push(SceneItem {
            node,
            geom: SceneGeom::RadialDimension(*dimension),
            locked,
        }),
        Value::OrdinateDimension(dimension) => items.push(SceneItem {
            node,
            geom: SceneGeom::OrdinateDimension(*dimension),
            locked,
        }),
        Value::AngularDimension(dimension) => items.push(SceneItem {
            node,
            geom: SceneGeom::AngularDimension(*dimension),
            locked,
        }),
        Value::LeaderAnnotation(leader) => items.push(SceneItem {
            node,
            geom: SceneGeom::LeaderAnnotation(leader.clone()),
            locked,
        }),
        Value::PlanarText(text) => items.push(SceneItem {
            node,
            geom: SceneGeom::PlanarText(text.clone()),
            locked,
        }),
        Value::List(l) if depth < 8 => {
            for e in l {
                collect_value(node, locked, e, items, depth + 1);
            }
        }
        _ => {}
    }
}

/// Approximate "what this would weigh as geometry" for the chain-vs-geometry
/// size comparison in the menu bar.
pub fn scene_byte_size(items: &[SceneItem]) -> usize {
    items
        .iter()
        .map(|i| match &i.geom {
            SceneGeom::Mesh(m) => m.approx_byte_size(),
            SceneGeom::Curve(c) => match c.as_ref() {
                Curve::Polyline { points, .. } => points.len() * 24,
                Curve::Nurbs(n) => n.control_points.len() * 32 + n.knots.len() * 8,
                c @ Curve::PolyCurve(_) => c.approx_byte_size(),
                _ => 64,
            },
            SceneGeom::Point(_) => 24,
            SceneGeom::AnnotationDot(dot) => dot.approximate_bytes(),
            SceneGeom::AlignedDimension(_) => 72,
            SceneGeom::RadialDimension(_) => 73,
            SceneGeom::AngularDimension(_) => 96,
            SceneGeom::OrdinateDimension(_) => 121,
            SceneGeom::LeaderAnnotation(leader) => 24 * leader.points().len() + leader.text.len(),
            SceneGeom::PlanarText(text) => 72 + text.text.len(),
        })
        .sum()
}

// ---------------------------------------------------------------------------
// CPU-side draw batches (pure — unit tested)
// ---------------------------------------------------------------------------

/// Primitive mode of a batch, mapped to GL constants at draw time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BatchMode {
    Triangles,
    Lines,
    Points,
}

/// Interleaved (pos.xyz, normal.xyz) vertex data + optional indices.
#[derive(Debug, Clone)]
pub struct CpuBatch {
    pub vertices: Vec<f32>,
    pub indices: Vec<u32>,
    pub mode: BatchMode,
    pub color: [f32; 4],
    pub shaded: bool,
    pub point_size: f32,
}

impl CpuBatch {
    fn new(mode: BatchMode, color: [f32; 4], shaded: bool) -> CpuBatch {
        CpuBatch {
            vertices: Vec::new(),
            indices: Vec::new(),
            mode,
            color,
            shaded,
            point_size: 7.0,
        }
    }
    pub fn vertex_count(&self) -> usize {
        self.vertices.len() / 6
    }
    fn push_vertex(&mut self, p: Vec3, n: Vec3) {
        self.vertices.extend_from_slice(&[
            p.x as f32, p.y as f32, p.z as f32, n.x as f32, n.y as f32, n.z as f32,
        ]);
    }
    fn append_mesh(&mut self, m: &Mesh) {
        let base = self.vertex_count() as u32;
        // Imported meshes can lack usable normals. Repair only those meshes:
        // recomputing every mesh would discard intentional creases / normals.
        let repaired;
        let normals = if m.normals.len() != m.positions.len()
            || m.normals
                .iter()
                .any(|n| !n.is_finite() || n.length_sq() < 1e-18)
        {
            let mut mesh = m.clone();
            mesh.recompute_normals();
            repaired = mesh.normals;
            &repaired
        } else {
            &m.normals
        };
        for (i, p) in m.positions.iter().enumerate() {
            let n = normals[i].normalized();
            let n = if n.is_finite() && n != Vec3::ZERO {
                n
            } else {
                Vec3::Z
            };
            self.push_vertex(*p, n);
        }
        let vcount = m.positions.len() as u32;
        for t in &m.indices {
            // Skip out-of-range indices defensively (degenerate meshes).
            if t[0] < vcount && t[1] < vcount && t[2] < vcount {
                self.indices
                    .extend_from_slice(&[base + t[0], base + t[1], base + t[2]]);
            }
        }
    }
    fn append_mesh_wires(&mut self, mesh: &Mesh) {
        let mut edges: Vec<_> = mesh_edges(mesh)
            .filter(|&(a, b)| {
                mesh.positions[a as usize].is_finite() && mesh.positions[b as usize].is_finite()
            })
            .collect();
        if edges.is_empty() {
            return;
        }
        edges.sort_unstable();
        edges.dedup();
        let base = self.vertex_count() as u32;
        for &point in &mesh.positions {
            self.push_vertex(point, Vec3::ZERO);
        }
        self.indices
            .extend(edges.into_iter().flat_map(|(a, b)| [base + a, base + b]));
    }
    fn append_strip_as_lines(&mut self, pts: &[Vec3], closed: bool) {
        if pts.len() < 2 {
            return;
        }
        for w in pts.windows(2) {
            self.push_vertex(w[0], Vec3::ZERO);
            self.push_vertex(w[1], Vec3::ZERO);
        }
        if closed {
            self.push_vertex(pts[pts.len() - 1], Vec3::ZERO);
            self.push_vertex(pts[0], Vec3::ZERO);
        }
    }
}

/// Statistics gathered while building the scene batches.
#[derive(Debug, Clone, Copy)]
pub struct SceneStats {
    pub triangles: usize,
    pub vertices: usize,
    pub geometry_bytes: usize,
    pub bbox: BBox,
}

impl Default for SceneStats {
    fn default() -> Self {
        SceneStats {
            triangles: 0,
            vertices: 0,
            geometry_bytes: 0,
            bbox: BBox::EMPTY,
        }
    }
}

fn layer_batch<'a>(
    standard: &'a mut CpuBatch,
    colored: &'a mut BTreeMap<(BatchMode, [u8; 3]), CpuBatch>,
    color: Option<[u8; 3]>,
) -> &'a mut CpuBatch {
    let Some([r, g, b]) = color else {
        return standard;
    };
    colored
        .entry((standard.mode, [r, g, b]))
        .or_insert_with(|| {
            let channel = |value| f32::from(value) / 255.0;
            CpuBatch::new(
                standard.mode,
                [channel(r), channel(g), channel(b), 1.0],
                standard.shaded,
            )
        })
}

/// Turn scene items into GPU-ready batches; selected nodes' geometry gets the
/// highlight color.
fn build_batches(
    items: &[SceneItem],
    selection: &BTreeSet<NodeId>,
    display: SurfaceDisplay,
    draft_angle: Option<&DraftAngle>,
    layer_color: impl Fn(NodeId) -> Option<[u8; 3]>,
) -> (Vec<CpuBatch>, SceneStats) {
    let wireframe = display == SurfaceDisplay::Wireframe;
    let mesh_mode = if wireframe {
        BatchMode::Lines
    } else {
        BatchMode::Triangles
    };
    let mut mesh_n = CpuBatch::new(mesh_mode, MESH_COLOR, !wireframe);
    let mut mesh_s = CpuBatch::new(mesh_mode, SELECTED_COLOR, !wireframe);
    let mut curve_n = CpuBatch::new(BatchMode::Lines, CURVE_COLOR, false);
    let mut curve_s = CpuBatch::new(BatchMode::Lines, SELECTED_COLOR, false);
    let mut pts_n = CpuBatch::new(BatchMode::Points, POINT_COLOR, false);
    let mut pts_s = CpuBatch::new(BatchMode::Points, SELECTED_COLOR, false);
    let mut colored = BTreeMap::new();
    let mut colored_meshes = BTreeMap::new();
    let mut draft_batches = DraftAngle::batches();

    let mut stats = SceneStats {
        triangles: 0,
        vertices: 0,
        geometry_bytes: scene_byte_size(items),
        bbox: BBox::EMPTY,
    };

    for item in items {
        let sel = !item.locked && selection.contains(&item.node);
        let color = match (item.locked, sel) {
            (true, _) => Some(LOCKED_COLOR),
            (_, true) => None,
            _ => layer_color(item.node),
        };
        match &item.geom {
            SceneGeom::Mesh(m) => {
                stats.triangles += m.triangle_count();
                stats.vertices += m.vertex_count();
                stats.bbox = stats.bbox.union(m.bbox());
                if let Some(draft) = draft_angle.filter(|analysis| analysis.contains(item.node)) {
                    draft.append(m, &mut draft_batches);
                    continue;
                }
                let batch = if sel { &mut mesh_s } else { &mut mesh_n };
                // Meshes use indexed batches, including when both meshes and curves draw lines.
                let batch = layer_batch(batch, &mut colored_meshes, color);
                if wireframe {
                    batch.append_mesh_wires(m);
                } else {
                    batch.append_mesh(m);
                }
            }
            SceneGeom::Curve(c) => {
                // A line is already exact with two endpoints. This also keeps
                // curvature comb teeth from producing redundant subdivisions.
                let pts = viewport_curve_points(c);
                stats.vertices += pts.len();
                stats.bbox = stats.bbox.union(BBox::from_points(&pts));
                let closed = c.is_closed();
                let batch = if sel { &mut curve_s } else { &mut curve_n };
                layer_batch(batch, &mut colored, color).append_strip_as_lines(&pts, closed);
            }
            SceneGeom::Point(p) => {
                if p.is_finite() {
                    stats.vertices += 1;
                    stats.bbox.include(*p);
                    let batch = if sel { &mut pts_s } else { &mut pts_n };
                    layer_batch(batch, &mut colored, color).push_vertex(*p, Vec3::ZERO);
                }
            }
            SceneGeom::AnnotationDot(dot) => stats.bbox.include(dot.anchor),
            SceneGeom::AlignedDimension(dimension) => {
                stats.bbox = stats.bbox.union(dimension.bounds())
            }
            SceneGeom::RadialDimension(dimension) => {
                stats.bbox = stats.bbox.union(dimension.bounds())
            }
            SceneGeom::AngularDimension(dimension) => {
                stats.bbox = stats.bbox.union(dimension.bounds())
            }
            SceneGeom::OrdinateDimension(dimension) => {
                stats.bbox = stats.bbox.union(dimension.bounds())
            }
            SceneGeom::LeaderAnnotation(leader) => stats.bbox = stats.bbox.union(leader.bounds()),
            SceneGeom::PlanarText(text) => stats.bbox = stats.bbox.union(text.bounds()),
        }
    }

    let batches = [mesh_n, mesh_s, curve_n, curve_s, pts_n, pts_s]
        .into_iter()
        .chain(colored_meshes.into_values())
        .chain(colored.into_values())
        .chain(draft_batches)
        .filter(|b| !b.vertices.is_empty())
        .collect();
    (batches, stats)
}

/// Static scenery: XY grid (20×20 cells of 1.0) + origin axes (2 units).
pub fn build_static_batches() -> Vec<CpuBatch> {
    let mut grid = CpuBatch::new(BatchMode::Lines, GRID_COLOR, false);
    let n = 10i32;
    for i in -n..=n {
        let f = i as f64;
        grid.push_vertex(Vec3::new(f, -(n as f64), 0.0), Vec3::ZERO);
        grid.push_vertex(Vec3::new(f, n as f64, 0.0), Vec3::ZERO);
        grid.push_vertex(Vec3::new(-(n as f64), f, 0.0), Vec3::ZERO);
        grid.push_vertex(Vec3::new(n as f64, f, 0.0), Vec3::ZERO);
    }
    let mut ax = CpuBatch::new(BatchMode::Lines, AXIS_X, false);
    ax.push_vertex(Vec3::ZERO, Vec3::ZERO);
    ax.push_vertex(Vec3::new(2.0, 0.0, 0.0), Vec3::ZERO);
    let mut ay = CpuBatch::new(BatchMode::Lines, AXIS_Y, false);
    ay.push_vertex(Vec3::ZERO, Vec3::ZERO);
    ay.push_vertex(Vec3::new(0.0, 2.0, 0.0), Vec3::ZERO);
    let mut az = CpuBatch::new(BatchMode::Lines, AXIS_Z, false);
    az.push_vertex(Vec3::ZERO, Vec3::ZERO);
    az.push_vertex(Vec3::new(0.0, 0.0, 2.0), Vec3::ZERO);
    vec![grid, ax, ay, az]
}

// ---------------------------------------------------------------------------
// glow renderer (GL thread only)
// ---------------------------------------------------------------------------

/// Data shared between the UI thread (which prepares batches) and the paint
/// callback (which owns all GL objects).
pub struct ViewportShared {
    renderer: Option<Renderer>,
    /// `Some` = new batches awaiting upload (UI thread sets, GL thread takes).
    pending: Option<Vec<CpuBatch>>,
}

impl ViewportShared {
    pub fn new() -> Arc<Mutex<ViewportShared>> {
        Arc::new(Mutex::new(ViewportShared {
            renderer: None,
            pending: None,
        }))
    }
}

struct GpuBatch {
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    ebo: Option<glow::Buffer>,
    draw_count: i32,
    mode: u32,
    color: [f32; 4],
    shaded: bool,
    point_size: f32,
}

struct Renderer {
    program: glow::Program,
    u_mvp: Option<glow::UniformLocation>,
    u_color: Option<glow::UniformLocation>,
    u_light_dir: Option<glow::UniformLocation>,
    u_shaded: Option<glow::UniformLocation>,
    u_zebra: Option<glow::UniformLocation>,
    u_camera_eye: Option<glow::UniformLocation>,
    u_stripe_density: Option<glow::UniformLocation>,
    u_point_size: Option<glow::UniformLocation>,
    u_clipping: Option<glow::UniformLocation>,
    u_clip_count: Option<glow::UniformLocation>,
    static_batches: Vec<GpuBatch>,
    scene_batches: Vec<GpuBatch>,
}

struct ViewportPaint<'a> {
    mvp: &'a [f32; 16],
    grid_mvp: Option<&'a [f32; 16]>,
    camera_eye: Vec3,
    surface_display: SurfaceDisplay,
    stripe_density: f32,
    clipping: &'a [f32],
}

const VERT_SRC: &str = r#"
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_normal;
uniform mat4 u_mvp;
uniform float u_point_size;
out vec3 v_normal;
out vec3 v_position;
void main() {
    v_normal = a_normal;
    v_position = a_pos;
    gl_Position = u_mvp * vec4(a_pos, 1.0);
    gl_PointSize = u_point_size;
}
"#;

const FRAG_SRC: &str = r#"
in vec3 v_normal;
in vec3 v_position;
uniform vec4 u_color;
uniform vec3 u_light_dir;
uniform int u_shaded;
uniform int u_zebra;
uniform vec3 u_camera_eye;
uniform float u_stripe_density;
uniform vec4 u_clipping[MANTIS_MAX_CLIPPING_PLANES];
uniform int u_clip_count;
out vec4 frag_color;
void main() {
    for (int i = 0; i < u_clip_count; i++) {
        if (dot(u_clipping[i], vec4(v_position, 1.0)) < 0.0) {
            discard;
        }
    }
    if (u_shaded == 1) {
        // Smooth interpolated normals; a deterministic fallback also avoids
        // normalize(0) where opposing vertex normals cancel inside a face.
        vec3 n = dot(v_normal, v_normal) > 0.000001
            ? normalize(v_normal) : vec3(0.0, 0.0, 1.0);
        if (u_zebra == 1) {
            vec3 incident = normalize(v_position - u_camera_eye);
            vec3 reflection = reflect(incident, n);
            // A fixed world-space striped environment: highlights move with
            // the eye and reveal changes in surface normals, not screen UVs.
            float phase = dot(reflection, normalize(vec3(1.0, 0.35, 0.2)))
                * u_stripe_density * 3.14159265;
            float wave = sin(phase);
            float edge = max(fwidth(phase), 0.015);
            float stripe = smoothstep(-edge, edge, wave);
            vec3 light = mix(vec3(0.96), u_color.rgb, 0.25);
            frag_color = vec4(mix(vec3(0.025), light, stripe), u_color.a);
        } else {
            float ndl = abs(dot(n, normalize(u_light_dir)));
            float shade = 0.28 + 0.72 * ndl;
            frag_color = vec4(u_color.rgb * shade, u_color.a);
        }
    } else {
        frag_color = u_color;
    }
}
"#;

fn shader_prefix() -> &'static str {
    if cfg!(target_arch = "wasm32") {
        "#version 300 es\nprecision highp float;\nprecision mediump int;\n"
    } else {
        "#version 330 core\n"
    }
}

impl Renderer {
    fn new(gl: &glow::Context) -> Result<Renderer, String> {
        use glow::HasContext as _;
        unsafe {
            let program = gl.create_program()?;
            let sources = [
                (
                    glow::VERTEX_SHADER,
                    format!("{}{}", shader_prefix(), VERT_SRC),
                ),
                (
                    glow::FRAGMENT_SHADER,
                    format!(
                        "{}#define MANTIS_MAX_CLIPPING_PLANES {}\n{}",
                        shader_prefix(),
                        clipping::MAX_ACTIVE,
                        FRAG_SRC,
                    ),
                ),
            ];
            let mut shaders = Vec::new();
            for (kind, src) in &sources {
                let shader = gl.create_shader(*kind)?;
                gl.shader_source(shader, src);
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    let log = gl.get_shader_info_log(shader);
                    gl.delete_shader(shader);
                    return Err(format!("shader compile failed: {log}"));
                }
                gl.attach_shader(program, shader);
                shaders.push(shader);
            }
            gl.link_program(program);
            for s in shaders {
                gl.detach_shader(program, s);
                gl.delete_shader(s);
            }
            if !gl.get_program_link_status(program) {
                let log = gl.get_program_info_log(program);
                gl.delete_program(program);
                return Err(format!("program link failed: {log}"));
            }
            let mut r = Renderer {
                u_mvp: gl.get_uniform_location(program, "u_mvp"),
                u_color: gl.get_uniform_location(program, "u_color"),
                u_light_dir: gl.get_uniform_location(program, "u_light_dir"),
                u_shaded: gl.get_uniform_location(program, "u_shaded"),
                u_zebra: gl.get_uniform_location(program, "u_zebra"),
                u_camera_eye: gl.get_uniform_location(program, "u_camera_eye"),
                u_stripe_density: gl.get_uniform_location(program, "u_stripe_density"),
                u_point_size: gl.get_uniform_location(program, "u_point_size"),
                u_clipping: gl.get_uniform_location(program, "u_clipping[0]"),
                u_clip_count: gl.get_uniform_location(program, "u_clip_count"),
                program,
                static_batches: Vec::new(),
                scene_batches: Vec::new(),
            };
            r.static_batches = upload_batches(gl, &build_static_batches())?;
            Ok(r)
        }
    }

    fn replace_scene(&mut self, gl: &glow::Context, batches: &[CpuBatch]) {
        delete_batches(gl, std::mem::take(&mut self.scene_batches));
        match upload_batches(gl, batches) {
            Ok(b) => self.scene_batches = b,
            Err(_) => self.scene_batches = Vec::new(),
        }
    }

    fn paint(&self, gl: &glow::Context, viewport: ViewportPaint<'_>) {
        use glow::HasContext as _;
        let ViewportPaint {
            mvp,
            grid_mvp,
            camera_eye,
            surface_display,
            stripe_density,
            clipping,
        } = viewport;
        unsafe {
            gl.clear_color(BG[0], BG[1], BG[2], BG[3]);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LESS);
            gl.disable(glow::CULL_FACE); // open surfaces exist
            #[cfg(not(target_arch = "wasm32"))]
            gl.enable(glow::PROGRAM_POINT_SIZE);
            gl.use_program(Some(self.program));
            gl.uniform_3_f32(self.u_light_dir.as_ref(), 0.35, 0.25, 0.9);
            gl.uniform_1_i32(
                self.u_zebra.as_ref(),
                i32::from(surface_display == SurfaceDisplay::Zebra),
            );
            gl.uniform_3_f32(
                self.u_camera_eye.as_ref(),
                camera_eye.x as f32,
                camera_eye.y as f32,
                camera_eye.z as f32,
            );
            gl.uniform_1_f32(self.u_stripe_density.as_ref(), stripe_density);
            gl.uniform_1_i32(self.u_clip_count.as_ref(), 0);
            // Construction scenery is visual guidance and must not occlude coincident geometry.
            gl.depth_mask(false);
            for (i, b) in self
                .static_batches
                .iter()
                .chain(self.scene_batches.iter())
                .enumerate()
            {
                if i == self.static_batches.len() {
                    gl.depth_mask(true);
                    if !clipping.is_empty() {
                        gl.uniform_4_f32_slice(self.u_clipping.as_ref(), clipping);
                        gl.uniform_1_i32(self.u_clip_count.as_ref(), (clipping.len() / 4) as i32);
                    }
                }
                if i == 0 {
                    let Some(projection) = grid_mvp else { continue };
                    gl.uniform_matrix_4_f32_slice(self.u_mvp.as_ref(), false, projection);
                } else if i == 1 {
                    gl.uniform_matrix_4_f32_slice(self.u_mvp.as_ref(), false, mvp);
                }
                gl.uniform_4_f32(
                    self.u_color.as_ref(),
                    b.color[0],
                    b.color[1],
                    b.color[2],
                    b.color[3],
                );
                gl.uniform_1_i32(self.u_shaded.as_ref(), if b.shaded { 1 } else { 0 });
                gl.uniform_1_f32(self.u_point_size.as_ref(), b.point_size);
                gl.bind_vertex_array(Some(b.vao));
                match b.ebo {
                    Some(_) => gl.draw_elements(b.mode, b.draw_count, glow::UNSIGNED_INT, 0),
                    None => gl.draw_arrays(b.mode, 0, b.draw_count),
                }
            }
            gl.depth_mask(true);
            gl.bind_vertex_array(None);
            gl.disable(glow::DEPTH_TEST);
        }
    }

    fn destroy(&mut self, gl: &glow::Context) {
        use glow::HasContext as _;
        unsafe {
            gl.delete_program(self.program);
        }
        delete_batches(gl, std::mem::take(&mut self.static_batches));
        delete_batches(gl, std::mem::take(&mut self.scene_batches));
    }
}

fn delete_batches(gl: &glow::Context, batches: Vec<GpuBatch>) {
    use glow::HasContext as _;
    unsafe {
        for b in batches {
            gl.delete_vertex_array(b.vao);
            gl.delete_buffer(b.vbo);
            if let Some(ebo) = b.ebo {
                gl.delete_buffer(ebo);
            }
        }
    }
}

/// View an f32 slice as raw bytes for buffer upload.
fn as_bytes_f32(data: &[f32]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 4) }
}
fn as_bytes_u32(data: &[u32]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 4) }
}

fn upload_batches(gl: &glow::Context, batches: &[CpuBatch]) -> Result<Vec<GpuBatch>, String> {
    use glow::HasContext as _;
    let mut out = Vec::with_capacity(batches.len());
    for b in batches {
        if b.vertices.is_empty() {
            continue;
        }
        unsafe {
            let vao = gl.create_vertex_array()?;
            let vbo = gl.create_buffer()?;
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                as_bytes_f32(&b.vertices),
                glow::STATIC_DRAW,
            );
            let stride = 6 * 4;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, stride, 3 * 4);
            let (ebo, draw_count) = if !b.indices.is_empty() {
                let ebo = gl.create_buffer()?;
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ebo));
                gl.buffer_data_u8_slice(
                    glow::ELEMENT_ARRAY_BUFFER,
                    as_bytes_u32(&b.indices),
                    glow::STATIC_DRAW,
                );
                (Some(ebo), b.indices.len() as i32)
            } else {
                (None, b.vertex_count() as i32)
            };
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, None);
            out.push(GpuBatch {
                vao,
                vbo,
                ebo,
                draw_count,
                mode: match b.mode {
                    BatchMode::Triangles => glow::TRIANGLES,
                    BatchMode::Lines => glow::LINES,
                    BatchMode::Points => glow::POINTS,
                },
                color: b.color,
                shaded: b.shaded,
                point_size: b.point_size,
            });
        }
    }
    Ok(out)
}

/// Free all GL resources (called from `App::on_exit`).
pub fn destroy_gl(shared: &Arc<Mutex<ViewportShared>>, gl: &glow::Context) {
    if let Ok(mut s) = shared.lock() {
        if let Some(mut r) = s.renderer.take() {
            r.destroy(gl);
        }
    }
}

// ---------------------------------------------------------------------------
// egui integration
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum ZoomWindow {
    Ready,
    Dragging(egui::Pos2),
}

const CPLANE_FACE_HINT: &str = "Click a face of the selected mesh · Esc cancel";

/// Per-app viewport state (camera + shared GL handle + cached stats).
pub struct ViewportPanel {
    pub camera: Camera,
    pub construction_planes: ConstructionPlanes,
    construction_plane_history:
        BTreeMap<Option<CameraView>, construction_plane::ConstructionPlaneHistory>,
    pub named_construction_planes: NamedConstructionPlanes,
    pub current_layer: Option<NodeId>,
    pub ortho: bool,
    pub drawing_settings: DrawingSettings,
    pub object_visibility: ObjectVisibility,
    pub named_views: NamedViewportViews,
    pub named_selections: NamedSelections,
    edge_overlay: Option<EdgeOverlay>,
    draft_angle: Option<DraftAngle>,
    curvature_graph: Option<CurvatureGraph>,
    curve_ends: Option<CurveEnds>,
    control_grips: ControlGrips,
    drawing: Drawing,
    transform_handles: TransformHandles,
    selection_bbox: BBox,
    pub shared: Arc<Mutex<ViewportShared>>,
    pub stats: SceneStats,
    pub surface_display: SurfaceDisplay,
    pub maximized: bool,
    zoom_window: Option<ZoomWindow>,
    construction_plane_face: Option<NodeId>,
    layer_pick: bool,
    stripe_density: f32,
    last_aspect: f64,
    fit_requested: bool,
    fitted_camera: Option<Camera>,
    pinching: bool,
    scene: Vec<SceneItem>,
    clipping: Clipping,
    ground_endpoints: Option<Vec<Vec3>>,
}

impl ViewportPanel {
    pub fn new() -> ViewportPanel {
        ViewportPanel {
            camera: Camera::default(),
            construction_planes: ConstructionPlanes::new(),
            construction_plane_history: BTreeMap::new(),
            named_construction_planes: NamedConstructionPlanes::default(),
            current_layer: None,
            ortho: false,
            drawing_settings: DrawingSettings::default(),
            object_visibility: ObjectVisibility::default(),
            named_views: NamedViewportViews::default(),
            named_selections: NamedSelections::default(),
            edge_overlay: None,
            draft_angle: None,
            curvature_graph: None,
            curve_ends: None,
            control_grips: ControlGrips::default(),
            drawing: Drawing::default(),
            transform_handles: TransformHandles::default(),
            selection_bbox: BBox::EMPTY,
            shared: ViewportShared::new(),
            stats: SceneStats::default(),
            surface_display: SurfaceDisplay::default(),
            maximized: false,
            zoom_window: None,
            construction_plane_face: None,
            layer_pick: false,
            stripe_density: 14.0,
            last_aspect: 1.0,
            fit_requested: false,
            fitted_camera: None,
            pinching: false,
            scene: Vec::new(),
            clipping: Clipping::default(),
            ground_endpoints: None,
        }
    }

    /// Rebuild GPU batches from the current document state (call only when
    /// the scene actually changed).
    pub fn rebuild_scene(&mut self, doc: &Document, selection: &BTreeSet<NodeId>) {
        let graph = doc.display_graph();
        self.ground_endpoints = None;
        let items = collect_scene(graph, &doc.last_eval, &self.object_visibility);
        self.clipping = Clipping::collect(graph, &doc.last_eval, &self.object_visibility);
        self.drawing
            .clipping_planes
            .clone_from(&self.clipping.planes);
        if let Some(edges) = &mut self.edge_overlay {
            edges.refresh(&items);
        }
        if let Some(graph) = &mut self.curvature_graph {
            graph.refresh(&items);
        }
        if let Some(ends) = &mut self.curve_ends {
            ends.refresh(&items);
        }
        self.control_grips.refresh(doc, &items, selection);
        self.selection_bbox = selection_bounds(&items, selection);
        let plane = self.construction_plane();
        self.drawing
            .refresh_snaps(&items, plane, self.drawing_settings);
        self.scene = items;
        self.refresh_batches(graph, selection);
    }

    fn refresh_batches(&mut self, graph: &Graph, selection: &BTreeSet<NodeId>) {
        let (batches, stats) = build_batches(
            &self.scene,
            selection,
            self.surface_display,
            self.draft_angle.as_ref(),
            |id| {
                let layer = layers::membership(graph, graph.nodes.get(&id)?)?;
                layers::color(graph, layer)
            },
        );
        self.stats = stats;
        if let Ok(mut s) = self.shared.lock() {
            s.pending = Some(batches);
        }
    }

    fn set_surface_display(
        &mut self,
        graph: &Graph,
        selection: &BTreeSet<NodeId>,
        display: SurfaceDisplay,
    ) {
        let previous = std::mem::replace(&mut self.surface_display, display);
        if (previous == SurfaceDisplay::Wireframe) != (display == SurfaceDisplay::Wireframe) {
            self.refresh_batches(graph, selection);
        }
    }

    pub fn display_command(
        &mut self,
        graph: &Graph,
        selection: &BTreeSet<NodeId>,
        options: &[&str],
    ) -> Result<String, String> {
        let [mode] = options else {
            return Err("Use SetDisplayMode Shaded, Wireframe, or Zebra.".into());
        };
        let display = match mode.to_ascii_lowercase().as_str() {
            "shaded" => SurfaceDisplay::Shaded,
            "wireframe" => SurfaceDisplay::Wireframe,
            "zebra" => SurfaceDisplay::Zebra,
            _ => return Err("Use SetDisplayMode Shaded, Wireframe, or Zebra.".into()),
        };
        self.set_surface_display(graph, selection, display);
        Ok(format!("Display mode set to {}.", display.label()))
    }

    pub fn maximize_command(&mut self, options: &[&str]) -> Result<String, String> {
        self.maximized = match options {
            [] => !self.maximized,
            [option] if option.eq_ignore_ascii_case("on") => true,
            [option] if option.eq_ignore_ascii_case("off") => false,
            _ => return Err("Use MaxViewport, MaxViewport on, or MaxViewport off.".into()),
        };
        Ok(if self.maximized {
            "Viewport maximized."
        } else {
            "Workspace layout restored."
        }
        .into())
    }

    pub fn control_points_command(
        &mut self,
        doc: &Document,
        command: &str,
        options: &[&str],
        selection: &BTreeSet<NodeId>,
    ) -> Result<String, String> {
        if !options.is_empty() {
            return Err(format!("{command} takes no arguments."));
        }
        if command == "PointsOff" {
            self.control_grips.cancel();
            return Ok("Control points hidden.".into());
        }
        let (mode, kind) = if command == "CagePointsOn" {
            (ControlMode::Cage, "cage")
        } else {
            (ControlMode::Curve, "curve")
        };
        self.cancel_drawing();
        let count = self
            .control_grips
            .start(mode, doc, &self.scene, selection)?;
        Ok(format!("Showing {count} {kind} control points."))
    }

    pub fn change_object_visibility(
        &mut self,
        doc: &Document,
        selection: &BTreeSet<NodeId>,
        command: &str,
        options: &[&str],
    ) -> Result<(BTreeSet<NodeId>, String), String> {
        if !options.is_empty() {
            return Err(format!("{command} takes no arguments."));
        }
        let mut selection = selection.clone();
        let message = match command {
            "Hide" | "Isolate" => {
                let all: BTreeSet<_> = collect_scene(
                    doc.display_graph(),
                    &doc.last_eval,
                    &ObjectVisibility::default(),
                )
                .into_iter()
                .map(|item| item.node)
                .collect();
                let selected: BTreeSet<_> = all
                    .intersection(&selection)
                    .copied()
                    .filter(|id| self.object_visibility.shows(*id))
                    .collect();
                if selected.is_empty() {
                    return Err("Select visible objects in the viewport or graph.".into());
                }
                let count = selected.len();
                if command == "Hide" {
                    selection.retain(|id| !selected.contains(id));
                    self.object_visibility.hidden.extend(selected);
                    format!("Hid {count} object(s).")
                } else {
                    self.object_visibility.isolated_hidden =
                        all.difference(&selected).copied().collect();
                    format!("Isolated {count} object(s).")
                }
            }
            "Show" => {
                self.object_visibility.hidden.clear();
                "Hidden objects shown.".into()
            }
            "Unisolate" => {
                self.object_visibility.isolated_hidden.clear();
                "Isolation ended.".into()
            }
            _ => return Err("Unknown object visibility command.".into()),
        };
        self.rebuild_scene(doc, &selection);
        Ok((selection, message))
    }

    pub(crate) fn visible_selection(&self, nodes: &BTreeSet<NodeId>) -> BTreeSet<NodeId> {
        visible_selection(&self.scene, nodes)
    }

    pub(crate) fn select_history_geometry(
        &self,
        doc: &Document,
        selection: &BTreeSet<NodeId>,
        parents: bool,
        all: bool,
    ) -> BTreeSet<NodeId> {
        let mut links: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
        for edge in &doc.display_graph().edges {
            let nodes = (edge.from.0, edge.to.0);
            let (origin, related) = if parents { (nodes.1, nodes.0) } else { nodes };
            links.entry(origin).or_default().push(related);
        }

        let visible: BTreeSet<_> = self
            .scene
            .iter()
            .filter(|item| !item.locked)
            .map(|item| item.node)
            .collect();
        let mut pending = Vec::new();
        if all {
            for (node, outputs) in &doc.last_eval.outputs {
                if outputs
                    .iter()
                    .any(|value| layers::contains_geometry(value, 0))
                {
                    pending.extend(links.get(node).into_iter().flatten().copied());
                }
            }
        } else {
            for node in selection {
                pending.extend(links.get(node).into_iter().flatten().copied());
            }
        }

        let mut selected = BTreeSet::new();
        let mut visited = BTreeSet::new();
        while let Some(node) = pending.pop() {
            if !visited.insert(node) {
                continue;
            }
            if visible.contains(&node) && (all || !selection.contains(&node)) {
                selected.insert(node);
                if !all {
                    continue;
                }
            }
            pending.extend(links.get(&node).into_iter().flatten().copied());
        }
        selected
    }

    pub fn select_objects(
        &self,
        selection: &BTreeSet<NodeId>,
        command: &str,
        options: &[&str],
    ) -> Result<BTreeSet<NodeId>, String> {
        match command {
            "SelBoundary" => return self.select_curve_boundary(selection, options),
            "SelChain" => return self.select_curve_chain(selection, options),
            _ => {}
        }
        if matches!(command, "SelSmall" | "SelShortCrv") {
            let [size] = options else {
                return Err(format!("Use {command} with a size in model units."));
            };
            let size = size
                .parse::<f64>()
                .ok()
                .filter(|size| size.is_finite() && *size >= 0.0)
                .ok_or("Use a finite, non-negative size in model units.")?;
            return Ok(if command == "SelSmall" {
                self.select_small_objects(size)
            } else {
                self.select_short_curves(size)
            });
        }
        if !options.is_empty() {
            return Err(format!("{command} takes no arguments."));
        }
        if command == "SelBadObjects" {
            return self.select_invalid_geometry();
        }
        if matches!(command, "SelOpenMesh" | "SelClosedMesh" | "SelNonManifold") {
            let mut matching = BTreeSet::new();
            for item in self.scene.iter().filter(|item| !item.locked) {
                let SceneGeom::Mesh(mesh) = &item.geom else {
                    continue;
                };
                let report = mantis_kernel::solid::check_mesh_topology(mesh, 1e-7)
                    .map_err(|error| format!("{command}: {error}"))?;
                let matches = match command {
                    "SelOpenMesh" => report.boundary_edges > 0,
                    "SelNonManifold" => report.non_manifold_edges > 0,
                    _ => {
                        report.triangles > 0
                            && report.boundary_edges == 0
                            && report.invalid_vertices == 0
                            && report.invalid_triangles == 0
                            && report.degenerate_triangles == 0
                            && report.duplicate_triangles == 0
                    }
                };
                if matches {
                    matching.insert(item.node);
                }
            }
            return Ok(matching);
        }
        Ok(self
            .scene
            .iter()
            .filter(|item| !item.locked)
            .filter(|item| match (command, &item.geom) {
                ("SelAll", _) => true,
                ("Invert", _) => !selection.contains(&item.node),
                ("SelCrv", SceneGeom::Curve(_)) => true,
                ("SelPlanarCrv", SceneGeom::Curve(curve)) => curve.is_planar(),
                ("SelLine", SceneGeom::Curve(curve)) => curve.is_straight_segment(),
                ("SelPolyline", SceneGeom::Curve(curve)) => {
                    matches!(curve.as_ref(), Curve::Polyline { .. })
                }
                ("SelOpenCrv", SceneGeom::Curve(curve)) => !curve.is_closed(),
                ("SelClosedCrv", SceneGeom::Curve(curve)) => curve.is_closed(),
                ("SelMesh", SceneGeom::Mesh(_)) | ("SelPt", SceneGeom::Point(_)) => true,
                ("SelDot", SceneGeom::AnnotationDot(_)) => true,
                ("SelText", SceneGeom::PlanarText(_)) => true,
                _ => false,
            })
            .map(|item| item.node)
            .collect())
    }

    fn select_small_objects(&self, limit: f64) -> BTreeSet<NodeId> {
        let mut bounds = BTreeMap::new();
        for item in self.scene.iter().filter(|item| !item.locked) {
            let bbox = bounds.entry(item.node).or_insert(BBox::EMPTY);
            *bbox = bbox.union(item.geom.bounds());
        }
        bounds
            .into_iter()
            .filter_map(|(node, bbox)| {
                (!bbox.is_empty() && bbox.diagonal() < limit).then_some(node)
            })
            .collect()
    }

    fn select_invalid_geometry(&self) -> Result<BTreeSet<NodeId>, String> {
        let mut matching = BTreeSet::new();
        for item in self.scene.iter().filter(|item| !item.locked) {
            let invalid = match &item.geom {
                SceneGeom::Point(point) => !point.is_finite(),
                SceneGeom::AnnotationDot(dot) => !dot.anchor.is_finite(),
                SceneGeom::RadialDimension(dimension) => !dimension.is_valid(),
                SceneGeom::AngularDimension(dimension) => !dimension.arc().has_valid_structure(),
                SceneGeom::OrdinateDimension(dimension) => !dimension.is_valid(),
                SceneGeom::LeaderAnnotation(leader) => {
                    leader.points().iter().any(|point| !point.is_finite())
                }
                SceneGeom::PlanarText(text) => {
                    text.layout_corners().iter().any(|point| !point.is_finite())
                }
                SceneGeom::AlignedDimension(dimension) => !dimension.is_valid(),
                SceneGeom::Curve(curve) => !curve.has_valid_structure(),
                SceneGeom::Mesh(mesh) => mantis_kernel::solid::check_mesh_topology(mesh, 1e-7)
                    .map_err(|error| format!("SelBadObjects: {error}"))?
                    .has_integrity_issues(),
            };
            if invalid {
                matching.insert(item.node);
            }
        }
        Ok(matching)
    }

    fn select_short_curves(&self, limit: f64) -> BTreeSet<NodeId> {
        let mut matches = BTreeMap::new();
        for item in self.scene.iter().filter(|item| !item.locked) {
            let fits = matches.entry(item.node).or_insert(true);
            *fits =
                *fits && matches!(&item.geom, SceneGeom::Curve(curve) if curve.length() < limit);
        }
        matches
            .into_iter()
            .filter_map(|(node, fits)| fits.then_some(node))
            .collect()
    }

    pub fn show_edges(
        &mut self,
        selection: &BTreeSet<NodeId>,
        options: &[&str],
    ) -> Result<String, String> {
        let edges = EdgeOverlay::new(selection, options, &self.scene)?;
        let message = format!("Showing {}.", edges.status());
        self.edge_overlay = Some(edges);
        Ok(message)
    }

    pub fn clear_edge_overlay(&mut self) {
        self.edge_overlay = None;
    }

    pub fn draft_angle_command(
        &mut self,
        graph: &Graph,
        command: &str,
        options: &[&str],
        selection: &BTreeSet<NodeId>,
    ) -> Result<String, String> {
        let message = if command == "DraftAngleAnalysisOff" {
            if !options.is_empty() {
                return Err("DraftAngleAnalysisOff takes no arguments.".into());
            }
            self.draft_angle = None;
            "Draft angle colors hidden."
        } else {
            self.draft_angle = Some(DraftAngle::new(
                selection,
                options,
                self.construction_plane().normal(),
                self.camera.eye() - self.camera.target,
                &self.scene,
            )?);
            "Showing draft angle colors."
        };
        self.refresh_batches(graph, selection);
        Ok(message.into())
    }

    pub fn curvature_graph_command(
        &mut self,
        command: &str,
        options: &[&str],
        selection: &BTreeSet<NodeId>,
    ) -> Result<String, String> {
        if command == "CurvatureGraphOff" {
            if !options.is_empty() {
                return Err("CurvatureGraphOff takes no arguments.".into());
            }
            self.curvature_graph = None;
            return Ok("Curvature graph hidden.".into());
        }
        let graph = CurvatureGraph::new(selection, options, &self.scene)?;
        let message = format!(
            "Curvature graph shown for {} curve(s).",
            graph.curve_count()
        );
        self.curvature_graph = Some(graph);
        Ok(message)
    }

    pub fn curve_ends_command(
        &mut self,
        command: &str,
        options: &[&str],
        selection: &BTreeSet<NodeId>,
    ) -> Result<String, String> {
        if command == "ShowEndsOff" {
            if !options.is_empty() {
                return Err("ShowEndsOff takes no arguments.".into());
            }
            self.curve_ends = None;
            return Ok("Curve endpoint markers hidden.".into());
        }
        if let Some((mode, args)) = options.split_first() {
            if mode.eq_ignore_ascii_case("zoom") {
                let ends = self
                    .curve_ends
                    .as_mut()
                    .ok_or("Show curve ends before zooming.")?;
                let (bounds, message) = ends.zoom(args)?;
                if bounds.min == bounds.max {
                    self.camera.target = bounds.center();
                } else {
                    self.camera.zoom_to_fit(&bounds, self.last_aspect);
                }
                return Ok(message);
            }
        }
        let ends = CurveEnds::new(selection, options, &self.scene)?;
        let message = format!("Showing {} curve endpoint markers.", ends.count());
        self.curve_ends = Some(ends);
        Ok(message)
    }

    pub fn zoom_mesh_edges(
        &mut self,
        selection: &BTreeSet<NodeId>,
        kind: MeshEdgeKind,
        options: &[&str],
    ) -> Result<String, String> {
        let (bounds, message) = match &mut self.edge_overlay {
            Some(edges)
                if edges.kind == kind && (selection.is_empty() || selection == &edges.nodes) =>
            {
                edges.zoom(options)?
            }
            existing => {
                let targets = if selection.is_empty() {
                    existing.as_ref().map_or(selection, |edges| &edges.nodes)
                } else {
                    selection
                };
                let tolerance = existing.as_ref().map_or(1e-7, |edges| edges.tolerance);
                let mut edges = EdgeOverlay::with_kind(targets, kind, tolerance, &self.scene)?;
                let zoom = edges.zoom(options)?;
                self.edge_overlay = Some(edges);
                zoom
            }
        };
        self.camera.zoom_to_fit(&bounds, self.last_aspect);
        Ok(message)
    }

    pub fn zoom_command(
        &mut self,
        selection: &BTreeSet<NodeId>,
        options: &[&str],
    ) -> Result<String, String> {
        let factor = |value: &str| {
            value
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite() && *value > 0.0)
                .ok_or("Zoom factor must be a finite, positive number.")
        };
        let apply_factor = |camera: &mut Camera, value: f64| {
            camera.distance = (camera.distance / value)
                .clamp(*CAMERA_DISTANCE_RANGE.start(), *CAMERA_DISTANCE_RANGE.end());
        };
        let mode = options
            .first()
            .map_or_else(|| "extents".to_owned(), |mode| mode.to_ascii_lowercase());
        let arguments = options.get(1..).unwrap_or_default();
        let message = match (mode.as_str(), arguments) {
            ("window", []) => {
                self.zoom_window = Some(ZoomWindow::Ready);
                "Drag a rectangle to zoom."
            }
            ("extents", []) => {
                self.fit_visible_model();
                "Framed the visible model."
            }
            ("selected", []) => {
                let bbox = selection_bounds(&self.scene, selection);
                if bbox.is_empty() {
                    return Err("Select visible objects to frame.".into());
                }
                self.camera.zoom_to_fit(&bbox, self.last_aspect);
                "Framed the selected objects."
            }
            ("factor", [value]) => {
                apply_factor(&mut self.camera, factor(value)?);
                "Adjusted viewport magnification."
            }
            ("in" | "out", []) => {
                apply_factor(&mut self.camera, if mode == "in" { 2.0 } else { 0.5 });
                "Adjusted viewport magnification."
            }
            ("target", [x, y, z, scale @ ..]) if scale.len() <= 1 => {
                let coordinate = |value: &str| {
                    value.parse::<f64>().ok().filter(|value| value.is_finite() && value.abs() <= 1e9)
                        .ok_or("Zoom target coordinates must be finite and within ±1,000,000,000.")
                };
                let target = Vec3::new(coordinate(x)?, coordinate(y)?, coordinate(z)?);
                let scale = scale.first().map(|value| factor(value)).transpose()?;
                self.camera.target = target;
                if let Some(value) = scale {
                    apply_factor(&mut self.camera, value);
                }
                "Centered the viewport on the target."
            }
            _ => return Err("Use Zoom Window, Extents, Selected, In, Out, Factor n, or Target x y z with an optional factor.".into()),
        };
        Ok(message.into())
    }

    pub fn view_command(&mut self, command: &str, options: &[&str]) -> Result<String, String> {
        if command == "Plan" {
            return self.plan_command(options);
        }
        const USAGE: &str = "Use SetView World or SetView CPlane with Top, Bottom, Front, Back, Right, or Left. World also supports Perspective.";
        let (relative, name) = match options {
            [name] => (false, *name),
            [system, name] if system.eq_ignore_ascii_case("world") => (false, *name),
            [system, name] if system.eq_ignore_ascii_case("cplane") => (true, *name),
            _ => return Err(USAGE.into()),
        };
        let view = CameraView::ALL
            .into_iter()
            .filter(|view| !relative || !view.is_perspective())
            .find(|view| view.label().eq_ignore_ascii_case(name))
            .ok_or(USAGE)?;
        if relative {
            self.set_construction_plane_view(view);
            return Ok(format!("Viewport aligned to CPlane {}.", view.label()));
        }
        self.set_camera_view(view);
        Ok(format!("Viewport set to {}.", view.label()))
    }

    fn set_camera_view(&mut self, view: CameraView) {
        if self.camera.view != view || self.camera.view_plane().is_some() {
            self.camera.view = view;
            self.camera.plan = None;
            self.camera.orientation = None;
            self.cancel_drawing();
        }
    }

    fn set_construction_plane_view(&mut self, view: CameraView) {
        let plane = self.construction_plane();
        let basis = construction_plane::transform(&plane);
        let standard = Camera {
            view,
            ..Camera::default()
        };
        self.camera.orientation = Some(Plane {
            origin: plane.origin,
            x_axis: basis.transform_vector(standard.right()),
            y_axis: basis.transform_vector(standard.up()),
        });
        self.camera.target = plane.origin;
        self.cancel_drawing();
    }

    pub fn plan_command(&mut self, options: &[&str]) -> Result<String, String> {
        if !options.is_empty() {
            return Err("Use Plan to view the active construction plane.".into());
        }
        let plane = self.construction_plane();
        if self
            .camera
            .plan
            .is_none_or(|plan| plan.projection_plane != plane)
        {
            self.construction_plane_history.remove(&None);
        }
        self.camera.view = CameraView::Top;
        self.camera.plan = Some(PlanCamera {
            projection_plane: plane,
            construction_plane: plane,
        });
        self.camera.orientation = None;
        self.camera.target = plane.origin;
        self.cancel_drawing();
        Ok("Aligned the view to the active construction plane.".into())
    }

    fn drag_zoom_window(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        viewport: egui::Rect,
    ) -> Option<egui::Rect> {
        self.zoom_window?;
        if response.drag_started_by(egui::PointerButton::Primary) {
            if let Some(origin) = ui.input(|input| input.pointer.press_origin()) {
                self.zoom_window = Some(ZoomWindow::Dragging(viewport.clamp(origin)));
            }
        }
        let ZoomWindow::Dragging(origin) = self.zoom_window? else {
            return None;
        };
        let window = ui
            .input(|input| input.pointer.latest_pos())
            .map(|pointer| egui::Rect::from_two_pos(origin, viewport.clamp(pointer)));
        if response.drag_stopped_by(egui::PointerButton::Primary) {
            if let Some(window) = window {
                self.camera.zoom_to_window(viewport, window);
            }
            self.zoom_window = None;
            return None;
        }
        window
    }

    /// Wait for the rebuilt scene and the space left after this frame's panels.
    pub(crate) fn request_fit(&mut self) {
        self.fit_requested = true;
    }

    fn fit_visible_model(&mut self) {
        self.camera.zoom_to_fit(&self.stats.bbox, self.last_aspect);
        self.fitted_camera = Some(self.camera);
    }

    fn touch_navigation(&mut self, response: &egui::Response) -> bool {
        let (touch, touching) = response.ctx.input(|i| (i.multi_touch(), i.any_touches()));
        // The start position alone can fall under a floating panel or modal.
        let gesture = touch.filter(|touch| {
            response.is_pointer_button_down_on()
                && response.interact_rect.contains(touch.start_pos)
                && response.ctx.layer_id_at(touch.start_pos) == Some(response.layer_id)
        });
        // egui also emits a primary pointer for the first finger. Suppress its
        // drag and release until the entire gesture ends, including the last tap.
        let navigating = self.pinching || gesture.is_some();
        self.pinching = navigating && touching;
        if let Some(touch) = gesture {
            let zoom = f64::from(touch.zoom_delta);
            if zoom.is_finite() && zoom > 0.0 {
                self.camera.distance = (self.camera.distance / zoom)
                    .clamp(*CAMERA_DISTANCE_RANGE.start(), *CAMERA_DISTANCE_RANGE.end());
            }
            let delta = touch.translation_delta;
            if delta.is_finite() {
                self.camera.pan(
                    delta.x.into(),
                    delta.y.into(),
                    response.rect.height().into(),
                );
            }
        }
        navigating
    }

    /// Draw the viewport into the given ui (fills the available rect).
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        graph: &Graph,
        selection: &BTreeSet<NodeId>,
        editable: bool,
        draft: Option<&crate::facade_panel::FacadeDraft>,
    ) -> Option<ViewportEvent> {
        let bounds = ui.available_rect_before_wrap();
        if !bounds.is_finite() || !bounds.is_positive() {
            return None;
        }
        let compact = crate::app::compact_layout(ui.ctx().screen_rect().size());
        let selection = &*object_locks::unlocked_selection(graph, selection);
        if ui.ctx().memory(|memory| memory.focused().is_none()) {
            ui.input_mut(|input| {
                if input.consume_key(egui::Modifiers::NONE, egui::Key::F7) {
                    self.drawing_settings.show_grid = !self.drawing_settings.show_grid;
                }
                if input.consume_key(egui::Modifiers::NONE, egui::Key::F8) {
                    self.ortho = !self.ortho;
                }
            });
        }
        let mut world_view = None;
        let mut relative_view = None;
        let mut plan_view = false;
        let mut named_view = None;
        let mut named_construction_plane = None;
        let mut named_selection = None;
        let mut layer_visibility = None;
        let mut surface_display = self.surface_display;
        let mut finish_drawing = false;
        let toolbar = |ui: &mut egui::Ui| {
            if compact {
                let width = ui.available_width();
                let spacing = ui.spacing_mut();
                spacing.combo_width = ((width - 72.0) * 0.5).clamp(54.0, 152.0);
                spacing.item_spacing.x = 6.0;
                spacing.interact_size.y = 34.0;
                spacing.button_padding = egui::vec2(7.0, 7.0);
            }
            let view_label = if self.camera.orientation.is_some() {
                "CPlane"
            } else if self.camera.plan.is_some() {
                "Plan"
            } else {
                self.camera.view.label()
            };
            egui::ComboBox::from_id_salt("viewport_orientation")
                .selected_text(view_label)
                .show_ui(ui, |ui| {
                    for option in CameraView::ALL {
                        let selected =
                            self.camera.view_plane().is_none() && self.camera.view == option;
                        if ui.selectable_label(selected, option.label()).clicked() {
                            world_view = Some(option);
                        }
                    }
                    ui.menu_button("CPlane", |ui| {
                        for option in CameraView::ALL
                            .into_iter()
                            .filter(|view| !view.is_perspective())
                        {
                            if ui.button(option.label()).clicked() {
                                relative_view = Some(option);
                                ui.close_menu();
                            }
                        }
                    });
                    if ui
                        .selectable_label(
                            self.camera.orientation.is_none() && self.camera.plan.is_some(),
                            "Plan",
                        )
                        .on_hover_text("Look straight down on the active construction plane")
                        .clicked()
                    {
                        plan_view = true;
                    }
                    if !self.named_views.is_empty() {
                        ui.separator();
                        for (name, matches) in self
                            .named_views
                            .menu_entries(self.camera, self.explicit_construction_plane())
                        {
                            if ui.selectable_label(matches, name).clicked() {
                                named_view = Some(name.to_owned());
                            }
                        }
                    }
                })
                .response
                .on_hover_text("Viewport direction");
            let plane = self.construction_plane();
            self.drawing.tool_selector(
                ui,
                &self.scene,
                selection,
                editable,
                plane,
                self.drawing_settings,
            );
            let mut options = |ui: &mut egui::Ui| {
                if compact {
                    if self.drawing.tool.accepts_point_sequence()
                        && ui.button("Finish drawing").clicked()
                    {
                        finish_drawing = true;
                        ui.close_menu();
                    }
                    if self.drawing.tool != Tool::Select && ui.button("Cancel drawing").clicked() {
                        self.drawing.cancel();
                        ui.close_menu();
                    }
                    ui.checkbox(&mut self.drawing_settings.show_grid, "Grid");
                }
                self.drawing.tool_options(
                    ui,
                    &self.scene,
                    plane,
                    &mut self.drawing_settings,
                    compact,
                );
                if self.ortho || self.drawing.tool.draws_segments() {
                    ui.toggle_value(&mut self.ortho, "Ortho")
                        .on_hover_text(format!(
                            "Constrain drawing and movement to {}° increments. \
                             F8 toggles. Hold Shift to reverse temporarily.",
                            self.drawing_settings.ortho_angle
                        ));
                }
                if self.drawing_settings.planar || self.drawing.tool != Tool::Select {
                    ui.toggle_value(&mut self.drawing_settings.planar, "Planar")
                        .on_hover_text(
                            "Keep free picks at the previous point's construction-plane elevation",
                        );
                }
                ui.separator();
                ui.selectable_value(&mut surface_display, SurfaceDisplay::Shaded, "Shaded");
                ui.selectable_value(&mut surface_display, SurfaceDisplay::Wireframe, "Wireframe")
                    .on_hover_text("Show model wires and select meshes by their visible edges");
                ui.selectable_value(&mut surface_display, SurfaceDisplay::Zebra, "Zebra")
                    .on_hover_text(ZEBRA_HELP);
                if !self.named_construction_planes.is_empty() {
                    let current = self.construction_plane();
                    let planes = |ui: &mut egui::Ui| {
                        for (name, matches) in self.named_construction_planes.menu_entries(current)
                        {
                            if ui.selectable_label(matches, name).clicked() {
                                named_construction_plane = Some(name.to_owned());
                            }
                        }
                    };
                    if compact {
                        ui.collapsing("CPlanes", planes);
                    } else {
                        egui::ComboBox::from_id_salt("viewport_named_cplanes")
                            .selected_text("CPlanes")
                            .show_ui(ui, planes)
                            .response
                            .on_hover_text("Restore a named construction plane");
                    }
                } else if self.explicit_construction_plane().is_some() {
                    ui.weak("Custom CPlane")
                        .on_hover_text("CPlane reset restores the default grid for this view.");
                }
                if surface_display == SurfaceDisplay::Zebra {
                    ui.add(egui::Slider::new(&mut self.stripe_density, 4.0..=40.0).text("Density"));
                    ui.weak("Mesh preview").on_hover_text(ZEBRA_HELP);
                }
                if !self.named_selections.is_empty() {
                    named_selection = self.named_selections.menu(ui, &self.scene);
                }
                let layers = layers::entries(graph);
                if !layers.is_empty() {
                    let current = self.active_layer(graph);
                    ui.menu_button("Layers", |ui| {
                        if ui.selectable_label(current.is_none(), "Default").clicked() {
                            self.current_layer = None;
                            ui.close_menu();
                        }
                        egui::ScrollArea::vertical()
                            .max_height(240.0)
                            .show(ui, |ui| {
                                for (id, name) in layers {
                                    ui.push_id(id, |ui| {
                                        ui.horizontal(|ui| {
                                            let mut visible = layers::visible(graph, id);
                                            if ui
                                                .add_enabled(
                                                    editable,
                                                    egui::Checkbox::new(&mut visible, ""),
                                                )
                                                .on_hover_text("Toggle layer visibility")
                                                .changed()
                                            {
                                                layer_visibility = Some((id, visible));
                                            }
                                            if let Some([r, g, b]) = layers::color(graph, id) {
                                                let (rect, response) = ui.allocate_exact_size(
                                                    egui::vec2(12.0, 12.0),
                                                    egui::Sense::hover(),
                                                );
                                                ui.painter().rect_filled(
                                                    rect,
                                                    2.0,
                                                    egui::Color32::from_rgb(r, g, b),
                                                );
                                                response.on_hover_text(format!(
                                                    "#{r:02X}{g:02X}{b:02X}"
                                                ));
                                            }
                                            if ui
                                                .add_enabled_ui(visible, |ui| {
                                                    ui.selectable_label(current == Some(id), name)
                                                })
                                                .inner
                                                .on_hover_text("Make this the current layer")
                                                .clicked()
                                            {
                                                self.current_layer = Some(id);
                                                ui.close_menu();
                                            }
                                        });
                                    });
                                }
                            });
                    });
                }
                if self.drawing.tool == Tool::Select {
                    let selected = self.drawing_settings.show_move_handles;
                    let handles = egui::SelectableLabel::new(selected, "Transform handles");
                    if ui
                        .add_enabled(editable, handles)
                        .on_hover_text(
                            "Drag an inner handle to move, the ring to rotate, \
                             or an outer square to scale along its axis.",
                        )
                        .clicked()
                    {
                        self.drawing_settings.show_move_handles = !selected;
                    }
                }
                if ui
                    .selectable_label(self.zoom_window.is_some(), "Zoom window")
                    .on_hover_text("Drag a rectangle to frame part of the viewport")
                    .clicked()
                {
                    self.zoom_window = if self.zoom_window.is_some() {
                        None
                    } else {
                        Some(ZoomWindow::Ready)
                    };
                    if compact {
                        ui.close_menu();
                    }
                }
            };
            if compact {
                ui.menu_button("View", |ui| {
                    ui.spacing_mut().interact_size.y = 32.0;
                    let height = (ui.ctx().screen_rect().height() - 100.0).clamp(80.0, 420.0);
                    egui::ScrollArea::vertical()
                        .max_height(height)
                        .show(ui, options);
                });
            } else {
                options(ui);
            }
        };
        if compact {
            ui.horizontal(toolbar);
        } else {
            ui.horizontal_wrapped(toolbar);
        }
        if surface_display != self.surface_display {
            self.set_surface_display(graph, selection, surface_display);
        }
        if let Some(name) = named_view {
            let _ = self.named_view_command(&["restore", &name]);
        } else if plan_view {
            let _ = self.plan_command(&[]);
        } else if let Some(view) = relative_view {
            self.set_construction_plane_view(view);
        } else if let Some(view) = world_view {
            self.set_camera_view(view);
        }
        if let Some(name) = named_construction_plane {
            let _ = self.named_cplane_command(&["restore", &name]);
        }
        let mut plane = self.construction_plane();
        let rect = ui.available_rect_before_wrap().intersect(bounds);
        if !rect.is_finite() || !rect.is_positive() || !ui.is_rect_visible(rect) {
            return None;
        }
        // Follow viewport resizes after a full-model fit, but leave manual
        // navigation alone and keep the camera steady during parameter edits.
        if self.fitted_camera != Some(self.camera) {
            self.fitted_camera = None;
        }
        let aspect = f64::from(rect.width()) / f64::from(rect.height());
        let resized = self.last_aspect != aspect;
        self.last_aspect = aspect;
        if std::mem::take(&mut self.fit_requested) || (resized && self.fitted_camera.is_some()) {
            self.fit_visible_model();
        }
        let mut response = ui.allocate_rect(rect, egui::Sense::click_and_drag());

        // --- interaction -------------------------------------------------
        let modifiers = ui.input(|i| i.modifiers);
        let shift = modifiers.shift;
        let ortho = self.ortho != shift;
        let mut drawing_settings = self.drawing_settings;
        drawing_settings.object_snaps_disabled ^= modifiers.alt;
        let zooming = self.zoom_window.is_some();
        if zooming || self.drawing.tool != Tool::Select {
            self.layer_pick = false;
        }
        if zooming
            || self.drawing.tool != Tool::Select
            || self
                .construction_plane_face
                .is_some_and(|node| !selection.contains(&node))
        {
            self.construction_plane_face = None;
        }
        if zooming
            || self.drawing.tool != Tool::Select
            || self.layer_pick
            || self.construction_plane_face.is_some()
        {
            self.control_grips.cancel();
        }
        let can_cancel = zooming
            || self.construction_plane_face.is_some()
            || self.layer_pick
            || ((self.drawing.tool != Tool::Select || self.control_grips.enabled())
                && ui.ctx().memory(|memory| memory.focused().is_none()));
        if can_cancel
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            if zooming {
                self.zoom_window = None;
            } else if self.construction_plane_face.is_some() {
                self.construction_plane_face = None;
            } else if self.layer_pick {
                self.layer_pick = false;
            } else if self.control_grips.enabled() {
                self.control_grips.cancel();
            } else {
                self.drawing.cancel();
            }
        }
        let face_selection = self.construction_plane_face;
        let picking_layer = self.layer_pick;
        if self.zoom_window.is_some() || face_selection.is_some() || picking_layer {
            response = response.on_hover_cursor(egui::CursorIcon::Crosshair);
        }
        let navigating = self.touch_navigation(&response);
        let zoom_overlay = if navigating {
            if self.zoom_window.is_some() {
                self.zoom_window = Some(ZoomWindow::Ready);
            }
            None
        } else {
            self.drag_zoom_window(ui, &response, rect)
        };
        let project = ViewportProjection::new(&self.camera, rect);
        let painter = ui.painter_at(rect);
        let baseline = draft.and_then(|draft| draft.baseline());
        let cursor_point = if baseline.is_some() {
            let endpoints = self
                .ground_endpoints
                .get_or_insert_with(|| ground_endpoints(&self.scene));
            response
                .hover_pos()
                .and_then(|pointer| project.baseline_point(pointer, endpoints))
        } else {
            self.ground_endpoints = None;
            None
        };
        let pick_object = |pointer| {
            self.clipping
                .pick(&project, pointer)
                .or_else(|| {
                    annotation::pick(&self.scene, &project, &painter, pointer, &self.clipping)
                })
                .or_else(|| {
                    pick_clipped_scene(
                        &self.scene,
                        &self.camera,
                        rect,
                        pointer,
                        self.surface_display,
                        &self.clipping.planes,
                    )
                })
        };
        let drawing = self.drawing.tool != Tool::Select;
        let (moving_control, control_edit) = self.control_grips.interact(
            ui,
            &response,
            &project,
            editable && !navigating && baseline.is_none(),
        );
        let transform_frame = (editable
            && baseline.is_none()
            && !navigating
            && !zooming
            && face_selection.is_none()
            && !picking_layer
            && !drawing
            && !self.control_grips.enabled()
            && self.drawing_settings.show_move_handles
            && !self.selection_bbox.is_empty())
        .then_some((self.selection_bbox, plane));
        let (transforming, transform) = self.transform_handles.interact(
            ui,
            &response,
            &project,
            transform_frame,
            &self.scene,
            selection,
        );
        let enter = !zooming
            && (self.drawing.tool.accepts_point_sequence()
                || (self.drawing.tool.transforms_objects()
                    && !matches!(self.drawing.tool, Tool::Mirror | Tool::SetPoint)))
            && ui.ctx().memory(|memory| memory.focused().is_none())
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let mut event = if let Some((layer, visible)) = layer_visibility {
            Some(ViewportEvent::SetLayerVisibility { layer, visible })
        } else if let Some(selection) = named_selection {
            Some(ViewportEvent::RestoreSelection(selection))
        } else if let Some(control_edit) = control_edit {
            Some(ViewportEvent::Draw(control_edit))
        } else if let Some(transform) = transform {
            Some(ViewportEvent::Draw(transform))
        } else if (enter || finish_drawing) && self.drawing.tool.accepts_point_sequence() {
            self.drawing.finish_sequence().map(ViewportEvent::Draw)
        } else if enter {
            self.drawing
                .accept_transform(&self.scene)
                .err()
                .map(ViewportEvent::InvalidDraw)
        } else {
            None
        };
        let free_pointer = !navigating && !zooming && !transforming && !moving_control;
        if free_pointer && event.is_none() && response.clicked_by(egui::PointerButton::Primary) {
            if let Some(pointer) = response.interact_pointer_pos() {
                if baseline.is_some() {
                    event = cursor_point.map(|(point, _)| ViewportEvent::FacadePoint(point));
                } else if let Some(selected) = face_selection {
                    let chosen =
                        pick_mesh_face(&self.scene, &project, pointer, &self.clipping.planes)
                            .filter(|(node, _)| *node == selected)
                            .and_then(|(_, triangle)| {
                                construction_plane::aligned_to_mesh_face(triangle, plane)
                            });
                    if let Some(chosen) = chosen {
                        self.apply_construction_plane(Some(chosen));
                        plane = chosen;
                    } else {
                        event = Some(ViewportEvent::InvalidDraw(
                            "Click a visible face of the selected mesh.",
                        ));
                    }
                } else if picking_layer {
                    if let Some(selected) =
                        pick_object(pointer).and_then(|node| self.select_picked_layer(graph, node))
                    {
                        event = Some(ViewportEvent::RestoreSelection(selected));
                        self.layer_pick = false;
                    }
                } else if drawing {
                    event = match self.drawing.candidate(
                        &plane,
                        &project,
                        pointer,
                        ortho,
                        drawing_settings,
                    ) {
                        None if self.drawing.intersection_search_pending(drawing_settings) => None,
                        Some((point, _)) => match self.drawing.place(point, &plane) {
                            Ok(action) => {
                                self.drawing.set_one_shot_snap(
                                    None,
                                    &self.scene,
                                    plane,
                                    self.drawing_settings,
                                );
                                action.map(ViewportEvent::Draw)
                            }
                            Err(error) => Some(ViewportEvent::InvalidDraw(error)),
                        },
                        None => Some(ViewportEvent::InvalidDraw(
                            "This click does not reach the drawing plane. Choose a different view.",
                        )),
                    };
                } else if !response.double_clicked() {
                    event = Some(ViewportEvent::Select {
                        node: pick_object(pointer),
                        additive: shift,
                    });
                }
            }
        }
        if free_pointer {
            if response.dragged_by(egui::PointerButton::Middle)
                || (response.dragged_by(egui::PointerButton::Primary)
                    && (shift || !self.camera.view.is_perspective()))
            {
                let d = response.drag_delta();
                self.camera
                    .pan(d.x as f64, d.y as f64, rect.height() as f64);
            } else if response.dragged_by(egui::PointerButton::Primary) {
                let d = response.drag_delta();
                self.camera.orbit(d.x as f64, d.y as f64);
            }
        }
        if free_pointer && response.hovered() {
            let scroll = ui.input(|i| i.raw_scroll_delta.y);
            if scroll.abs() > 0.0 {
                self.camera.dolly(-scroll as f64);
            }
            let fit_key = ui.input(|i| i.key_pressed(egui::Key::F))
                && ui.ctx().memory(|m| m.focused().is_none());
            if (baseline.is_none()
                && !drawing
                && face_selection.is_none()
                && !picking_layer
                && response.double_clicked())
                || fit_key
            {
                self.fit_visible_model();
            }
        }

        // --- paint callback ----------------------------------------------
        let view_projection = self.camera.view_proj(self.last_aspect);
        let mvp = mat4_to_f32(&view_projection);
        let grid_mvp = self.drawing_settings.show_grid.then(|| {
            let spacing = self.drawing_settings.grid_spacing;
            let scale = Mat4::scaling(Vec3::new(spacing, spacing, 1.0));
            mat4_to_f32(&(view_projection * construction_plane::transform(&plane) * scale))
        });
        let camera_eye = self.camera.eye();
        let surface_display = self.surface_display;
        let stripe_density = self.stripe_density;
        let clip_uniforms = self.clipping.uniforms();
        let shared = self.shared.clone();
        let callback = egui::PaintCallback {
            rect,
            callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                let vp = info.viewport_in_pixels();
                if vp.width_px <= 0 || vp.height_px <= 0 {
                    return;
                }
                let gl = painter.gl();
                let Ok(mut s) = shared.lock() else { return };
                if s.renderer.is_none() {
                    s.renderer = Renderer::new(gl).ok();
                }
                let pending = s.pending.take();
                let Some(r) = s.renderer.as_mut() else { return };
                if let Some(batches) = pending {
                    r.replace_scene(gl, &batches);
                }
                use glow::HasContext as _;
                unsafe {
                    gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
                    gl.enable(glow::SCISSOR_TEST);
                    gl.scissor(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
                }
                r.paint(
                    gl,
                    ViewportPaint {
                        mvp: &mvp,
                        grid_mvp: grid_mvp.as_ref(),
                        camera_eye,
                        surface_display,
                        stripe_density,
                        clipping: &clip_uniforms,
                    },
                );
            })),
        };
        ui.painter().add(callback);

        // --- overlay text ---------------------------------------------------
        if let Some(points) = baseline {
            if let Some((point, snapped)) = cursor_point {
                if let Some(screen) = project.point(point) {
                    let color = egui::Color32::from_rgb(241, 184, 80);
                    if let Some(start) = points.first().and_then(|&p| project.point(p)) {
                        painter.line_segment([start, screen], (1.5, color));
                    }
                    painter.circle_stroke(screen, if snapped { 6.0 } else { 3.0 }, (1.5, color));
                    if snapped {
                        painter.text(
                            screen + egui::vec2(9.0, -6.0),
                            egui::Align2::LEFT_BOTTOM,
                            "Endpoint",
                            egui::FontId::proportional(12.0),
                            color,
                        );
                    }
                }
            }
        } else if let Some(draft) = draft {
            let stroke = (1.0, egui::Color32::from_rgb(241, 184, 80));
            for (a, b) in draft.preview_lines() {
                if let (Some(a), Some(b)) = (project.point(a), project.point(b)) {
                    painter.line_segment([a, b], stroke);
                }
            }
        } else if graph.nodes.is_empty() {
            if editable
                && !drawing
                && !zooming
                && !picking_layer
                && face_selection.is_none()
                && !self.control_grips.enabled()
                && rect.width() >= 180.0
                && rect.height() >= 96.0
            {
                let size = egui::vec2(176.0, 44.0);
                let button = egui::Rect::from_center_size(rect.center(), size);
                if ui
                    .put(
                        button,
                        egui::Button::new("Open tower example").min_size(size),
                    )
                    .clicked()
                    && !navigating
                {
                    event = Some(ViewportEvent::OpenTower);
                }
                if rect.height() >= 150.0 && rect.width() >= 244.0 {
                    painter.text(
                        button.center_bottom() + egui::vec2(0.0, 10.0),
                        egui::Align2::CENTER_TOP,
                        if compact {
                            "Or try Circle 5 in Commands"
                        } else {
                            "Or press Ctrl / Cmd + K and try Circle 5"
                        },
                        egui::FontId::proportional(13.0),
                        egui::Color32::from_rgb(170, 180, 193),
                    );
                }
            }
        } else if self.scene.is_empty() && self.clipping.is_empty() && !compact {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER,
                "Start a model with Ctrl / Cmd + K\nTry: Box 10 20 30 or Circle 5\nOpen a .mantis file from File, or drop it here",
                egui::FontId::proportional(14.0), egui::Color32::from_rgb(170, 180, 193));
        }
        let mut overlay = format!(
            "{} tris · {} verts",
            self.stats.triangles, self.stats.vertices
        );
        if self.scene.iter().any(|item| item.locked) {
            overlay.push_str(" · locked geometry");
        }
        if let Some(edges) = &self.edge_overlay {
            let project = ViewportProjection::new(&self.camera, rect);
            edges.paint(&painter, &project);
            overlay.push_str(" · ");
            overlay.push_str(&edges.status());
        }
        if let Some(draft) = &self.draft_angle {
            draft.paint_legend(&painter, rect);
        }
        if let Some(graph) = &self.curvature_graph {
            graph.paint(&painter, &ViewportProjection::new(&self.camera, rect));
        }
        if let Some(ends) = &self.curve_ends {
            ends.paint(&painter, &ViewportProjection::new(&self.camera, rect));
        }
        if self.control_grips.enabled() {
            self.control_grips
                .paint(&painter, &ViewportProjection::new(&self.camera, rect));
        }
        let project = ViewportProjection::new(&self.camera, rect);
        annotation::paint(&self.scene, &project, &painter, selection, &self.clipping);
        self.clipping.paint(&painter, &project, selection);
        painter.text(
            rect.left_top() + egui::vec2(8.0, 6.0),
            egui::Align2::LEFT_TOP,
            overlay,
            egui::FontId::proportional(12.0),
            egui::Color32::from_rgb(150, 158, 170),
        );
        painter.text(
            rect.left_bottom() + egui::vec2(8.0, -6.0),
            egui::Align2::LEFT_BOTTOM,
            if self.zoom_window.is_some() {
                if compact { "Drag a rectangle to zoom" } else { "Drag a rectangle to zoom · Esc cancel" }
            } else if self.construction_plane_face.is_some() {
                CPLANE_FACE_HINT
            } else if self.layer_pick {
                layers::PICK_LAYER_HINT
            } else if self.control_grips.enabled() {
                self.control_grips.hint(editable)
            } else if self.drawing.tool != Tool::Select {
                if response.hovered() && self.drawing.intersection_search_pending(drawing_settings) {
                    "Finding curve intersections · Esc cancel"
                } else if compact {
                    self.drawing.hint().split(" · ").next().unwrap_or_default()
                } else {
                    self.drawing.hint()
                }
            } else if compact {
                use egui::os::OperatingSystem;
                let touch = ui.input(|i| i.has_touch_screen())
                    || matches!(ui.ctx().os(), OperatingSystem::Android | OperatingSystem::IOS);
                match (touch, self.camera.view.is_perspective()) {
                    (true, true) => "Tap to select · Drag to orbit · Pinch to zoom",
                    (true, false) => "Tap to select · Drag to pan · Pinch to zoom",
                    (false, true) => "Click to select · Drag to orbit · Scroll to zoom",
                    (false, false) => "Click to select · Drag to pan · Scroll to zoom",
                }
            } else if self.camera.view.is_perspective() {
                "click select · shift-click add/remove · drag orbit · shift/middle-drag pan · scroll zoom · F fit"
            } else {
                "click select · shift-click add/remove · drag pan · scroll zoom · F fit"
            },
            egui::FontId::proportional(12.0),
            egui::Color32::from_rgb(184, 195, 210),
        );
        if let Some(window) = zoom_overlay {
            painter.rect_filled(
                window,
                0.0,
                egui::Color32::from_rgba_unmultiplied(91, 179, 238, 35),
            );
            painter.rect_stroke(
                window,
                0.0,
                egui::Stroke::new(1.25, egui::Color32::from_rgb(91, 179, 238)),
                egui::StrokeKind::Inside,
            );
        } else if !navigating && !zooming && self.drawing.tool != Tool::Select {
            let project = ViewportProjection::new(&self.camera, rect);
            if let Some(candidate) = response.hover_pos().and_then(|pointer| {
                self.drawing
                    .candidate(&plane, &project, pointer, ortho, drawing_settings)
            }) {
                if candidate.1 != SnapPreview::Free
                    || !self.drawing.intersection_search_pending(drawing_settings)
                {
                    self.drawing.preview(&painter, &project, candidate, &plane);
                }
            }
            if response.hover_pos().is_some()
                && self.drawing.intersection_search_pending(drawing_settings)
            {
                ui.ctx().request_repaint();
            }
        } else if let Some((bbox, plane)) = transform_frame {
            let project = ViewportProjection::new(&self.camera, rect);
            self.transform_handles
                .paint(&painter, &project, bbox, plane, response.hover_pos());
        }
        event
    }

    pub(crate) fn start_clipping_plane(&mut self, editable: bool) -> Result<String, String> {
        if !editable {
            return Err("History is read-only; return to the latest block first.".into());
        }
        self.cancel_drawing();
        self.drawing.tool = Tool::ClippingPlane;
        let plane = self.construction_plane();
        self.drawing
            .refresh_snaps(&self.scene, plane, self.drawing_settings);
        Ok("Click two opposite corners of the clipping plane.".into())
    }

    pub(crate) fn start_aligned_dimension(&mut self, editable: bool) -> Result<String, String> {
        if !editable {
            return Err("History is read-only; return to the latest block first.".into());
        }
        self.cancel_drawing();
        self.drawing.tool = Tool::AlignedDimension;
        Ok("Pick the first point to dimension.".into())
    }

    pub(crate) fn start_ordinate_dimension(
        &mut self,
        editable: bool,
        axis: Option<mantis_graph::DimensionAxis>,
        absolute: bool,
    ) -> Result<String, String> {
        if !editable {
            return Err("History is read-only; return to the latest block first.".into());
        }
        self.cancel_drawing();
        self.drawing.prepare_ordinate_dimension(axis, absolute);
        Ok("Pick the point whose coordinate you want to dimension.".into())
    }

    pub(crate) fn start_linear_dimension(
        &mut self,
        editable: bool,
        axis: Option<mantis_graph::DimensionAxis>,
        sequence: Option<crate::dimension_series::DimensionSequence>,
    ) -> Result<String, String> {
        if !editable {
            return Err("History is read-only; return to the latest block first.".into());
        }
        self.cancel_drawing();
        self.drawing.prepare_linear_dimension(axis, sequence);
        Ok("Pick the first point to dimension.".into())
    }

    pub(crate) fn start_rotated_dimension(
        &mut self,
        editable: bool,
        degrees: Option<f64>,
    ) -> Result<String, String> {
        if !editable {
            return Err("History is read-only; return to the latest block first.".into());
        }
        self.cancel_drawing();
        self.drawing.prepare_rotated_dimension(degrees);
        let prompt = if degrees.is_some() {
            "Pick the first point to dimension."
        } else {
            "Pick two points for the dimension direction."
        };
        Ok(prompt.into())
    }

    pub(crate) fn start_radial_dimension(
        &mut self,
        source: NodeId,
        curve: Arc<Curve>,
        diameter: bool,
    ) {
        self.cancel_drawing();
        self.drawing
            .prepare_radial_dimension(source, curve, diameter);
    }

    pub(crate) fn start_angular_dimension(
        &mut self,
        editable: bool,
        source: Option<AngleSource>,
    ) -> Result<String, String> {
        if !editable {
            return Err("History is read-only; return to the latest block first.".into());
        }
        self.cancel_drawing();
        let message = if source.is_some() {
            "Pick the dimension arc location."
        } else {
            "Pick the angle apex."
        };
        self.drawing.prepare_angular_dimension(source);
        Ok(message.into())
    }

    pub(crate) fn start_planar_text(
        &mut self,
        height: f64,
        text: &str,
        output: crate::text_outline::TextOutput,
    ) -> Result<String, String> {
        let text = mantis_graph::PlanarText::validate_text(text)?;
        self.cancel_drawing();
        self.drawing.prepare_planar_text(height, text, output);
        Ok("Pick the text origin.".into())
    }

    pub(crate) fn start_measurement_dimension(
        &mut self,
        source: NodeId,
        height: f64,
        label: &str,
        measurement: MeasurementDimension,
    ) -> Result<String, String> {
        let text = mantis_graph::PlanarText::validate_text(label)?;
        self.cancel_drawing();
        self.drawing
            .prepare_measurement_dimension(source, height, text, measurement);
        Ok(format!(
            "Pick the {} annotation origin.",
            measurement.noun()
        ))
    }

    pub(crate) fn start_measurement_leader(
        &mut self,
        source: NodeId,
        label: &str,
        measurement: MeasurementDimension,
    ) -> Result<String, String> {
        let text = mantis_graph::LeaderAnnotation::validate_text(label)?;
        self.cancel_drawing();
        self.drawing
            .prepare_measurement_leader(source, text, measurement);
        Ok(format!(
            "Pick the {} dimension leader arrow point.",
            measurement.noun()
        ))
    }

    pub(crate) fn start_revision_cloud(
        &mut self,
        editable: bool,
        options: RevisionCloudPointOptions,
    ) -> Result<String, String> {
        if !editable {
            return Err("History is read-only; return to the latest block first.".into());
        }
        self.cancel_drawing();
        self.drawing.prepare_revision_cloud(options);
        Ok("Pick the first revision cloud point.".into())
    }

    pub(crate) fn start_leader(&mut self, editable: bool, text: &str) -> Result<String, String> {
        if !editable {
            return Err("History is read-only; return to the latest block first.".into());
        }
        let text = mantis_graph::LeaderAnnotation::validate_text(text)?;
        self.cancel_drawing();
        self.drawing.prepare_leader(text);
        Ok("Pick the leader arrow point.".into())
    }

    pub fn cancel_drawing(&mut self) {
        self.fit_requested = false;
        self.fitted_camera = None;
        self.zoom_window = None;
        self.construction_plane_face = None;
        self.layer_pick = false;
        self.drawing.cancel();
        self.transform_handles.cancel();
        self.control_grips.cancel();
    }

    pub fn construction_plane(&self) -> Plane {
        self.explicit_construction_plane()
            .unwrap_or_else(|| construction_plane::default_plane(self.camera.view))
    }

    fn explicit_construction_plane(&self) -> Option<Plane> {
        self.camera
            .plan
            .map(|plan| plan.construction_plane)
            .or_else(|| self.construction_planes.get(&self.camera.view).copied())
    }

    pub fn construction_plane_command(
        &mut self,
        options: &[&str],
        selection: &BTreeSet<NodeId>,
    ) -> Result<(), String> {
        let Some((mode, values)) = options.split_first() else {
            return self.set_construction_plane(options);
        };
        let plane = if mode.eq_ignore_ascii_case("curve") {
            const USAGE: &str = "Use CPlane Curve with a normalized parameter from 0 to 1.";
            let parameter = match values {
                [] => 0.5,
                [value] => value
                    .parse::<f64>()
                    .ok()
                    .filter(|parameter| (0.0..=1.0).contains(parameter))
                    .ok_or(USAGE)?,
                _ => return Err(USAGE.into()),
            };
            let Some(SceneGeom::Curve(curve)) = self.selected_plane_geometry(selection, false)
            else {
                return Err("Select one visible curve for CPlane Curve.".into());
            };
            construction_plane::perpendicular_to_curve(curve, parameter, self.construction_plane())?
        } else if mode.eq_ignore_ascii_case("object") {
            const SOURCE: &str =
                "Select one visible circle, arc, or planar surface for CPlane Object.";
            if !values.is_empty() {
                return Err(SOURCE.into());
            }
            match self.selected_plane_geometry(selection, true) {
                Some(SceneGeom::Curve(curve)) => {
                    construction_plane::aligned_to_circular_curve(curve)?
                }
                Some(SceneGeom::Mesh(mesh)) => {
                    construction_plane::aligned_to_planar_mesh(mesh, self.construction_plane())?
                }
                _ => return Err(SOURCE.into()),
            }
        } else {
            return self.set_construction_plane(options);
        };
        self.apply_construction_plane(Some(plane));
        Ok(())
    }

    pub fn pick_construction_plane_face(
        &mut self,
        selection: &BTreeSet<NodeId>,
    ) -> Result<String, String> {
        let node = selection
            .first()
            .copied()
            .filter(|node| {
                matches!(
                    self.selected_plane_geometry(selection, true),
                    Some(SceneGeom::Mesh(_))
                ) && self
                    .scene
                    .iter()
                    .any(|item| item.node == *node && !item.locked)
            })
            .ok_or("Select one visible mesh for CPlane Object Face.")?;
        self.cancel_drawing();
        self.construction_plane_face = Some(node);
        Ok(CPLANE_FACE_HINT.into())
    }

    fn selected_plane_geometry(
        &self,
        selection: &BTreeSet<NodeId>,
        include_meshes: bool,
    ) -> Option<&SceneGeom> {
        let mut selection = selection.iter();
        let node = selection.next()?;
        if selection.next().is_some() {
            return None;
        }
        let mut geometry = self.scene.iter().filter(|item| {
            item.node == *node
                && (matches!(item.geom, SceneGeom::Curve(_))
                    || (include_meshes && matches!(item.geom, SceneGeom::Mesh(_))))
        });
        let item = geometry.next()?;
        geometry.next().is_none().then_some(&item.geom)
    }

    pub fn set_construction_plane(&mut self, options: &[&str]) -> Result<(), String> {
        match options {
            [mode, coordinates @ ..] if mode.eq_ignore_ascii_case("all") => {
                return self.move_all_construction_planes(coordinates, false);
            }
            [mode, scope, coordinates @ ..]
                if mode.eq_ignore_ascii_case("through") && scope.eq_ignore_ascii_case("all") =>
            {
                return self.move_all_construction_planes(coordinates, true);
            }
            [action] if action.eq_ignore_ascii_case("undo") => {
                return self.step_construction_plane(true)
            }
            [action] if action.eq_ignore_ascii_case("redo") => {
                return self.step_construction_plane(false)
            }
            _ => {}
        }
        let plane =
            construction_plane::from_command(options, self.construction_plane(), self.camera)?;
        self.apply_construction_plane(plane);
        Ok(())
    }

    pub fn set_transform_handles(&mut self, options: &[&str]) -> Result<String, String> {
        let enabled = match options {
            [] => !self.drawing_settings.show_move_handles,
            [value] if value.eq_ignore_ascii_case("on") => true,
            [value] if value.eq_ignore_ascii_case("off") => false,
            _ => return Err("Use Gumball on or Gumball off.".into()),
        };
        self.drawing_settings.show_move_handles = enabled;
        if !enabled {
            self.transform_handles.cancel();
        }
        Ok(if enabled {
            "Transform handles on."
        } else {
            "Transform handles off."
        }
        .into())
    }

    fn construction_plane_history_key(&self) -> Option<CameraView> {
        self.camera.plan.is_none().then_some(self.camera.view)
    }

    pub(crate) fn clear_construction_plane_history(&mut self) {
        self.construction_plane_history.clear();
    }

    fn apply_construction_plane(&mut self, plane: Option<Plane>) {
        let plane = plane.or_else(|| {
            self.camera
                .plan
                .map(|_| construction_plane::default_plane(self.camera.view))
        });
        let previous = self.explicit_construction_plane();
        if previous != plane {
            let view = self.construction_plane_history_key();
            self.construction_plane_history
                .entry(view)
                .or_default()
                .record(previous);
        }
        self.write_construction_plane(plane);
    }

    fn step_construction_plane(&mut self, undo: bool) -> Result<(), String> {
        let view = self.construction_plane_history_key();
        let current = self.explicit_construction_plane();
        let plane = self
            .construction_plane_history
            .get_mut(&view)
            .and_then(|history| {
                if undo {
                    history.undo(current)
                } else {
                    history.redo(current)
                }
            })
            .ok_or(if undo {
                "There is no construction plane change to undo in this view."
            } else {
                "There is no construction plane change to redo in this view."
            })?;
        self.write_construction_plane(plane);
        Ok(())
    }

    fn write_construction_plane(&mut self, plane: Option<Plane>) {
        if let Some(plan) = &mut self.camera.plan {
            plan.construction_plane =
                plane.unwrap_or_else(|| construction_plane::default_plane(self.camera.view));
        } else {
            match plane {
                Some(plane) => self.construction_planes.insert(self.camera.view, plane),
                None => self.construction_planes.remove(&self.camera.view),
            };
        }
        self.cancel_drawing();
    }

    pub fn geometry_bytes(&self) -> usize {
        self.stats.geometry_bytes
    }

    pub fn set_ortho(&mut self, options: &[&str]) -> Result<(), String> {
        self.ortho = match options {
            [] => !self.ortho,
            [mode] if mode.eq_ignore_ascii_case("toggle") => !self.ortho,
            [mode] if mode.eq_ignore_ascii_case("on") => true,
            [mode] if mode.eq_ignore_ascii_case("off") => false,
            _ => return Err("Use Ortho with on, off, or toggle.".into()),
        };
        Ok(())
    }

    pub fn set_snap_projection(&mut self, options: &[&str]) -> Result<String, String> {
        const USAGE: &str = "Use ProjectOsnap with Enable, Disable, or Toggle.";
        let mode = match options {
            [] => "toggle",
            [mode] => mode,
            _ => return Err(USAGE.into()),
        };
        let active = &mut self.drawing_settings.project_object_snaps;
        *active = match mode.to_ascii_lowercase().as_str() {
            "enable" | "on" => true,
            "disable" | "off" => false,
            "toggle" => !*active,
            _ => return Err(USAGE.into()),
        };
        Ok(if *active {
            "Object snap projection on."
        } else {
            "Object snaps use their original coordinates."
        }
        .into())
    }

    pub fn set_object_snap_suspension(&mut self, options: &[&str]) -> Result<String, String> {
        let disabled = &mut self.drawing_settings.object_snaps_disabled;
        *disabled = match options {
            [] => !*disabled,
            [mode] if mode.eq_ignore_ascii_case("toggle") => !*disabled,
            [mode] if mode.eq_ignore_ascii_case("on") => true,
            [mode] if mode.eq_ignore_ascii_case("off") => false,
            _ => return Err("Use DisableOsnap with On, Off, or Toggle.".into()),
        };
        Ok(if *disabled {
            "Object snaps suspended."
        } else {
            "Object snaps enabled."
        }
        .into())
    }

    pub fn one_shot_snap_command(&mut self, options: &[&str]) -> Result<String, String> {
        use snapping::Snap;
        const USAGE: &str = "Use Osnap Once followed by End, Mid, Cen, Quad, Vertex, MeshEdge, Int, Near, Perp, Tan, or Off.";
        let [once, name] = options else {
            return Err(USAGE.into());
        };
        if !once.eq_ignore_ascii_case("once") {
            return Err(USAGE.into());
        }
        let mode = match name.to_ascii_lowercase().as_str() {
            "end" => Some(Snap::Endpoints),
            "mid" => Some(Snap::Midpoints),
            "cen" => Some(Snap::Centers),
            "quad" => Some(Snap::Quadrants),
            "vertex" => Some(Snap::Vertices),
            "meshedge" => Some(Snap::MeshEdges),
            "int" => Some(Snap::Intersections),
            "near" => Some(Snap::NearCurves),
            "perp" => Some(Snap::Perpendicular),
            "tan" => Some(Snap::Tangent),
            "off" => None,
            _ => return Err(USAGE.into()),
        };
        if mode.is_some() && (self.drawing.tool == Tool::Select || self.zoom_window.is_some()) {
            return Err("Choose a viewport tool that is waiting for a point.".into());
        }
        let plane = self.construction_plane();
        self.drawing
            .set_one_shot_snap(mode, &self.scene, plane, self.drawing_settings);
        Ok(mode.map_or_else(
            || "One-time snap cleared.".into(),
            |mode| format!("Next pick uses {}.", mode.label().to_ascii_lowercase()),
        ))
    }

    pub fn set_snap_to_locked(&mut self, options: &[&str]) -> Result<String, String> {
        let was_enabled = self.drawing_settings.snap_to_locked;
        let enabled = match options {
            [] => !was_enabled,
            [mode] if mode.eq_ignore_ascii_case("toggle") => !was_enabled,
            [mode] if mode.eq_ignore_ascii_case("on") => true,
            [mode] if mode.eq_ignore_ascii_case("off") => false,
            _ => return Err("Use SnapToLocked with On, Off, or Toggle.".into()),
        };
        self.drawing_settings.snap_to_locked = enabled;
        let plane = self.construction_plane();
        self.drawing
            .refresh_snaps(&self.scene, plane, self.drawing_settings);
        Ok(if enabled {
            "Snapping to locked objects on."
        } else {
            "Snapping to locked objects off."
        }
        .into())
    }

    pub fn set_planar(&mut self, options: &[&str]) -> Result<String, String> {
        let planar = &mut self.drawing_settings.planar;
        *planar = match options {
            [] => !*planar,
            [mode] if mode.eq_ignore_ascii_case("toggle") => !*planar,
            [mode] if mode.eq_ignore_ascii_case("on") => true,
            [mode] if mode.eq_ignore_ascii_case("off") => false,
            _ => return Err("Use Planar with On, Off, or Toggle.".into()),
        };
        Ok(if *planar { "Planar on" } else { "Planar off" }.into())
    }

    pub fn set_grid(&mut self, options: &[&str]) -> Result<String, String> {
        let mut settings = self.drawing_settings;
        let spacing = |value: &str| {
            value
                .parse::<f64>()
                .map_err(|_| "Grid spacing must be a number.")
        };
        match options {
            [] => {}
            [mode] if mode.eq_ignore_ascii_case("show") => settings.show_grid = true,
            [mode] if mode.eq_ignore_ascii_case("hide") => settings.show_grid = false,
            [mode] if mode.eq_ignore_ascii_case("reset") => {
                settings.grid_spacing = 1.0;
                settings.snap_spacing = 1.0;
                settings.show_grid = true;
            }
            [value] => {
                let value = spacing(value)?;
                settings.grid_spacing = value;
                settings.snap_spacing = value;
            }
            [option, value]
                if option.eq_ignore_ascii_case("lines")
                    || option.eq_ignore_ascii_case("minorlinespacing") =>
            {
                settings.grid_spacing = spacing(value)?;
            }
            [option, value]
                if option.eq_ignore_ascii_case("snap")
                    || option.eq_ignore_ascii_case("snapspacing") =>
            {
                settings.snap_spacing = spacing(value)?;
            }
            _ => {
                return Err(
                    "Use Grid with spacing, lines spacing, snap spacing, show, hide, or reset."
                        .into(),
                )
            }
        }
        settings.validate()?;
        self.drawing_settings = settings;
        Ok(format!(
            "Grid {}. Line spacing {}. Snap spacing {}.",
            if settings.show_grid {
                "shown"
            } else {
                "hidden"
            },
            settings.grid_spacing,
            settings.snap_spacing
        ))
    }

    pub fn set_ortho_angle(&mut self, options: &[&str]) -> Result<String, String> {
        let mut settings = self.drawing_settings;
        match options {
            [] => {}
            [value] if value.eq_ignore_ascii_case("reset") => settings.ortho_angle = 90.0,
            [value] => {
                settings.ortho_angle = value
                    .parse()
                    .map_err(|_| "Enter an OrthoAngle in degrees.")?
            }
            _ => return Err("Enter one OrthoAngle in degrees or use reset.".into()),
        }
        settings.validate()?;
        self.drawing_settings = settings;
        Ok(format!("Ortho angle {}°", settings.ortho_angle))
    }
}

// ---------------------------------------------------------------------------
// tests (pure logic only — no GL)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use mantis_chain::Identity;
    use mantis_graph::{GraphOp, ParamValue};

    const EPS: f64 = 1e-9;

    // Exercise egui's layout and gesture routing without executing the GL callback.
    fn compact_frame(
        panel: &mut ViewportPanel,
        ctx: &egui::Context,
        height: f32,
        events: Vec<egui::Event>,
    ) -> (Option<egui::Rect>, Option<ViewportEvent>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, height),
            )),
            events,
            ..Default::default()
        };
        let mut event = None;
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::default())
                .show(ctx, |ui| {
                    event = panel.ui(ui, &Graph::new(), &BTreeSet::new(), true, None);
                });
        });
        let rect = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Callback(callback) => Some(callback.rect),
            _ => None,
        });
        (rect, event)
    }

    #[test]
    fn compact_toolbar_leaves_one_row_and_only_refits_on_resize_until_navigation() {
        let ctx = egui::Context::default();
        let mut panel = ViewportPanel::new();
        panel.stats.bbox = BBox::from_points(&[Vec3::ZERO, Vec3::new(7.0, 4.0, 2.0)]);
        panel.request_fit();
        assert!(compact_frame(&mut panel, &ctx, 12.0, vec![]).0.is_none());
        assert!(panel.fit_requested);
        let rect = compact_frame(&mut panel, &ctx, 320.0, vec![]).0.unwrap();
        assert!(rect.top() <= 52.0 && rect.width() <= 320.0);
        let mut expected = Camera::default();
        expected.zoom_to_fit(
            &panel.stats.bbox,
            f64::from(rect.width()) / f64::from(rect.height()),
        );
        assert_eq!(panel.camera, expected);
        // Slider edits alone must not recenter the user's view.
        panel.stats.bbox.include(Vec3::new(11.0, 6.0, 4.0));
        panel.drawing.tool = Tool::SetPoint;
        let next = compact_frame(&mut panel, &ctx, 320.0, vec![]).0.unwrap();
        assert_eq!(next, rect);
        assert_eq!(panel.camera, expected);

        // Hiding the Design sheet makes the viewport much taller.
        let tall = compact_frame(&mut panel, &ctx, 640.0, vec![]).0.unwrap();
        expected.zoom_to_fit(
            &panel.stats.bbox,
            f64::from(tall.width()) / f64::from(tall.height()),
        );
        assert_eq!(panel.camera, expected);
        compact_frame(&mut panel, &ctx, 320.0, vec![]);
        assert!(panel.camera.distance < expected.distance);

        panel.camera.dolly(300.0);
        let moved = panel.camera;
        compact_frame(&mut panel, &ctx, 640.0, vec![]);
        assert_eq!(panel.camera, moved);
        assert!(panel.fitted_camera.is_none());

        panel.request_fit();
        compact_frame(&mut panel, &ctx, 640.0, vec![]);
        assert_eq!(panel.camera, expected);
        panel.request_fit();
        panel.cancel_drawing();
        compact_frame(&mut panel, &ctx, 320.0, vec![]);
        assert_eq!(panel.camera, expected);
    }

    #[test]
    fn compact_empty_model_tap_opens_tower_but_drawing_keeps_the_canvas() {
        let ctx = egui::Context::default();
        let mut panel = ViewportPanel::new();
        let rect = compact_frame(&mut panel, &ctx, 640.0, vec![]).0.unwrap();
        let tap = |pressed| egui::Event::PointerButton {
            pos: rect.center(),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for open_tower in [true, false] {
            compact_frame(&mut panel, &ctx, 640.0, vec![tap(true)]);
            let (_, event) = compact_frame(&mut panel, &ctx, 640.0, vec![tap(false)]);
            assert_eq!(matches!(event, Some(ViewportEvent::OpenTower)), open_tower);
            panel.drawing.tool = Tool::Point;
            compact_frame(&mut panel, &ctx, 640.0, vec![]);
        }
    }

    #[test]
    fn compact_pinch_zooms_without_orbiting_or_selecting_on_release() {
        use egui::{Event, TouchPhase};
        // Start on the model, then repeat the same gesture on the toolbar.
        for (y, zoom) in [(160.0, 2.0), (12.0, 1.0)] {
            let ctx = egui::Context::default();
            let mut panel = ViewportPanel::new();
            let before = panel.camera;
            let pos = |x| egui::pos2(x, y);
            let touch = |id, phase, x| Event::Touch {
                device_id: egui::TouchDeviceId(0),
                id: egui::TouchId(id),
                phase,
                pos: pos(x),
                force: None,
            };
            let button = |pressed| Event::PointerButton {
                pos: pos(110.0),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let mut frame = |events| {
                assert!(compact_frame(&mut panel, &ctx, 640.0, events).1.is_none());
            };
            frame(vec![]);
            frame(vec![button(true), touch(1, TouchPhase::Start, 110.0)]);
            frame(vec![touch(2, TouchPhase::Start, 210.0)]);
            frame(vec![
                Event::PointerMoved(pos(60.0)),
                touch(1, TouchPhase::Move, 60.0),
                touch(2, TouchPhase::Move, 260.0),
            ]);
            frame(vec![touch(2, TouchPhase::End, 260.0)]);
            frame(vec![button(false), touch(1, TouchPhase::End, 60.0)]);
            assert_eq!(
                panel.camera,
                Camera {
                    distance: before.distance / zoom,
                    ..before
                }
            );
            assert!(!panel.pinching);
        }
    }

    #[test]
    fn grid_controls_change_individual_settings_and_round_trip() {
        let mut viewport = ViewportPanel::new();
        viewport.set_grid(&["0.5"]).unwrap();
        viewport.set_grid(&["lines", "2"]).unwrap();
        viewport.set_grid(&["hide"]).unwrap();
        viewport.set_ortho_angle(&["30"]).unwrap();
        viewport.set_snap_projection(&["Enable"]).unwrap();
        viewport.set_object_snap_suspension(&["On"]).unwrap();
        assert!(viewport.drawing_settings.object_snaps_disabled);
        assert!(viewport.set_object_snap_suspension(&["invalid"]).is_err());
        assert!(viewport.drawing_settings.snap_to_locked);
        viewport.set_snap_to_locked(&["Off"]).unwrap();
        assert!(!viewport.drawing_settings.snap_to_locked);
        assert!(viewport.set_snap_to_locked(&["invalid"]).is_err());
        viewport.set_planar(&["On"]).unwrap();
        assert!(viewport.drawing_settings.planar);
        assert!(viewport.set_planar(&["auto"]).is_err());
        assert!(viewport.drawing_settings.project_object_snaps);
        assert!(viewport.set_snap_projection(&["unknown"]).is_err());
        assert!(viewport.drawing_settings.project_object_snaps);
        assert!(viewport.set_grid(&["snap", "0"]).is_err());
        assert!(viewport.set_ortho_angle(&["NaN"]).is_err());
        let settings = viewport.drawing_settings;
        assert_eq!(settings.grid_spacing, 2.0);
        assert_eq!(settings.snap_spacing, 0.5);
        assert!(!settings.show_grid);
        assert_eq!(settings.ortho_angle, 30.0);
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(
            serde_json::from_str::<DrawingSettings>(&json).unwrap(),
            settings
        );
        viewport.set_grid(&["reset"]).unwrap();
        assert_eq!(viewport.drawing_settings.grid_spacing, 1.0);
        assert_eq!(viewport.drawing_settings.ortho_angle, 30.0);
        assert!(viewport.drawing_settings.project_object_snaps);
        viewport.set_snap_projection(&["Disable"]).unwrap();
        assert!(!viewport.drawing_settings.project_object_snaps);
        viewport.set_snap_projection(&["Toggle"]).unwrap();
        assert!(viewport.drawing_settings.project_object_snaps);
        viewport.set_object_snap_suspension(&["Toggle"]).unwrap();
        assert!(!viewport.drawing_settings.object_snaps_disabled);
        viewport.set_snap_to_locked(&["Toggle"]).unwrap();
        assert!(viewport.drawing_settings.snap_to_locked);
        assert!(
            serde_json::from_str::<DrawingSettings>("{}")
                .unwrap()
                .snap_to_locked
        );
        assert!(
            !serde_json::from_str::<DrawingSettings>("{}")
                .unwrap()
                .object_snaps_disabled
        );
        viewport.set_planar(&["Off"]).unwrap();
        assert!(!viewport.drawing_settings.planar);
        assert!(
            !serde_json::from_str::<DrawingSettings>("{}")
                .unwrap()
                .planar
        );
        assert!(
            !serde_json::from_str::<DrawingSettings>("{}")
                .unwrap()
                .project_object_snaps
        );
    }

    #[test]
    fn camera_eye_positions() {
        let mut cam = Camera {
            view: CameraView::Perspective,
            plan: None,
            orientation: None,
            target: Vec3::ZERO,
            distance: 5.0,
            yaw: 0.0,
            pitch: 0.0,
        };
        assert!((cam.eye() - Vec3::new(5.0, 0.0, 0.0)).length() < EPS);
        cam.yaw = std::f64::consts::FRAC_PI_2;
        assert!((cam.eye() - Vec3::new(0.0, 5.0, 0.0)).length() < EPS);
        cam.yaw = 0.0;
        cam.pitch = std::f64::consts::FRAC_PI_2;
        // pitch straight up: eye above target (z-up)
        assert!((cam.eye() - Vec3::new(0.0, 0.0, 5.0)).length() < EPS);
        // offset target carries through
        cam.target = Vec3::new(1.0, 2.0, 3.0);
        cam.pitch = 0.0;
        assert!((cam.eye() - Vec3::new(6.0, 2.0, 3.0)).length() < EPS);
    }

    #[test]
    fn camera_pitch_clamped() {
        let mut cam = Camera::default();
        for _ in 0..10_000 {
            cam.orbit(0.0, 100.0);
        }
        assert!(cam.pitch <= 1.55 + EPS);
        assert!(cam.eye().is_finite());
    }

    #[test]
    fn look_at_centers_target() {
        let eye = Vec3::new(10.0, -4.0, 6.0);
        let target = Vec3::new(1.0, 2.0, 3.0);
        let v = look_at(eye, target, Vec3::Z);
        let t = v.transform_point(target);
        // Target lies straight ahead on the -Z view axis.
        assert!(t.x.abs() < EPS, "{t:?}");
        assert!(t.y.abs() < EPS, "{t:?}");
        assert!((t.z + eye.distance(target)).abs() < 1e-9, "{t:?}");
        // Eye maps to origin.
        let e = v.transform_point(eye);
        assert!(e.length() < EPS);
    }

    #[test]
    fn perspective_projects_center_and_depth() {
        let p = perspective(FOVY, 1.5, 0.05, 500.0);
        // A point on the view axis stays centered in x/y after w-divide.
        let clip = p.transform_point(Vec3::new(0.0, 0.0, -10.0));
        assert!(clip.x.abs() < EPS && clip.y.abs() < EPS);
        // Near plane maps to -1, far to +1 (GL depth convention).
        let near = p.transform_point(Vec3::new(0.0, 0.0, -0.05));
        let far = p.transform_point(Vec3::new(0.0, 0.0, -500.0));
        assert!((near.z + 1.0).abs() < 1e-6, "{near:?}");
        assert!((far.z - 1.0).abs() < 1e-6, "{far:?}");
    }

    #[test]
    fn view_proj_keeps_target_on_axis() {
        let cam = Camera {
            view: CameraView::Perspective,
            plan: None,
            orientation: None,
            target: Vec3::new(3.0, -2.0, 5.0),
            distance: 8.0,
            yaw: 1.1,
            pitch: 0.7,
        };
        let m = cam.view_proj(1.7);
        let c = m.transform_point(cam.target);
        assert!(c.x.abs() < 1e-9 && c.y.abs() < 1e-9, "{c:?}");
    }

    #[test]
    fn set_view_uses_the_standard_direction_and_keeps_the_framing() {
        let mut viewport = ViewportPanel::new();
        viewport.camera.target = Vec3::new(2.0, 3.0, 4.0);
        viewport.camera.distance = 8.0;
        viewport
            .set_construction_plane(&["origin", "1", "2", "3"])
            .unwrap();
        let perspective = viewport.camera;
        let custom_plane = viewport.construction_plane();
        viewport.zoom_window = Some(ZoomWindow::Ready);
        viewport
            .view_command("SetView", &["World", "Front"])
            .unwrap();
        assert_eq!(viewport.camera.view, CameraView::Front);
        assert_eq!(viewport.camera.forward(), Vec3::Y);
        assert_eq!(viewport.camera.target, perspective.target);
        assert_eq!(viewport.camera.distance, perspective.distance);
        assert_eq!(
            viewport.construction_plane(),
            construction_plane::default_plane(CameraView::Front)
        );
        assert!(viewport.zoom_window.is_none());
        let front = viewport.camera;
        assert!(viewport
            .view_command("SetView", &["World", "missing"])
            .is_err());
        assert_eq!(viewport.camera, front);
        viewport.view_command("SetView", &["perspective"]).unwrap();
        assert_eq!(viewport.camera, perspective);
        assert_eq!(viewport.construction_plane(), custom_plane);
    }

    #[test]
    fn curve_construction_plane_uses_the_curve_point_and_tangent() {
        let mut viewport = ViewportPanel::new();
        let node = NodeId(17);
        viewport.scene = vec![SceneItem {
            node,
            locked: false,
            geom: SceneGeom::Curve(Arc::new(Curve::Line {
                a: Vec3::new(1.0, 2.0, 3.0),
                b: Vec3::new(7.0, 2.0, 3.0),
            })),
        }];
        let selected = BTreeSet::from([node]);
        viewport
            .construction_plane_command(&["Curve", "0.25"], &selected)
            .unwrap();
        let plane = viewport.construction_plane();
        assert_eq!(plane.origin, Vec3::new(2.5, 2.0, 3.0));
        assert_eq!(plane.x_axis, Vec3::Y);
        assert_eq!(plane.y_axis, Vec3::Z);
        assert_eq!(plane.normal(), Vec3::X);
        assert!(viewport
            .construction_plane_command(&["Curve", "1.5"], &selected)
            .is_err());
        assert!(viewport
            .construction_plane_command(&["Curve"], &BTreeSet::new())
            .is_err());
        assert_eq!(viewport.construction_plane(), plane);
        viewport.set_construction_plane(&["Undo"]).unwrap();
        assert_eq!(viewport.construction_plane(), Plane::world_xy());
    }

    #[test]
    fn object_construction_plane_follows_the_center_and_start_of_circular_curves() {
        let mut viewport = ViewportPanel::new();
        let camera = viewport.camera;
        let plane = Plane {
            origin: Vec3::new(2.0, 3.0, 4.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let circle = NodeId(17);
        let arc = NodeId(18);
        let line = NodeId(19);
        viewport.scene = [
            (circle, Curve::Circle { plane, radius: 4.0 }),
            (
                arc,
                Curve::Arc {
                    plane,
                    radius: 4.0,
                    start_angle: std::f64::consts::FRAC_PI_2,
                    end_angle: 0.0,
                },
            ),
            (
                line,
                Curve::Line {
                    a: Vec3::ZERO,
                    b: Vec3::X,
                },
            ),
        ]
        .into_iter()
        .map(|(node, curve)| SceneItem {
            node,
            geom: SceneGeom::Curve(Arc::new(curve)),
            locked: false,
        })
        .collect();
        viewport
            .construction_plane_command(&["Object"], &BTreeSet::from([circle]))
            .unwrap();
        assert_eq!(viewport.construction_plane(), plane);
        viewport
            .construction_plane_command(&["Object"], &BTreeSet::from([arc]))
            .unwrap();
        let aligned = viewport.construction_plane();
        assert_eq!(aligned.origin, plane.origin);
        assert!(aligned.x_axis.distance(Vec3::Z) < 1e-12);
        assert!(aligned.y_axis.distance(Vec3::Y) < 1e-12);
        assert!(aligned.normal().distance(-Vec3::X) < 1e-12);
        for selection in [BTreeSet::from([line]), BTreeSet::from([circle, arc])] {
            assert!(viewport
                .construction_plane_command(&["Object"], &selection)
                .is_err());
        }
        assert_eq!(viewport.construction_plane(), aligned);
        assert_eq!(viewport.camera, camera);
        viewport.set_construction_plane(&["Undo"]).unwrap();
        assert_eq!(viewport.construction_plane(), plane);
    }

    #[test]
    fn object_construction_plane_uses_the_area_center_and_normal_of_a_planar_surface() {
        let mut viewport = ViewportPanel::new();
        let node = NodeId(17);
        let mesh = Mesh {
            positions: vec![
                Vec3::new(2.0, 1.0, 3.0),
                Vec3::new(2.0, 5.0, 3.0),
                Vec3::new(2.0, 5.0, 9.0),
                Vec3::new(2.0, 1.0, 9.0),
            ],
            indices: vec![[0, 1, 2], [0, 2, 3]],
            ..Mesh::default()
        };
        viewport.scene = vec![SceneItem {
            node,
            geom: SceneGeom::Mesh(Arc::new(mesh.clone())),
            locked: false,
        }];
        viewport
            .construction_plane_command(&["Object"], &BTreeSet::from([node]))
            .unwrap();
        let aligned = viewport.construction_plane();
        assert_eq!(aligned.origin, Vec3::new(2.0, 3.0, 6.0));
        assert_eq!(aligned.x_axis, Vec3::Y);
        assert_eq!(aligned.y_axis, Vec3::Z);
        let mut bent = mesh;
        bent.positions[3].x = 2.1;
        viewport.scene[0].geom = SceneGeom::Mesh(Arc::new(bent));
        assert!(viewport
            .construction_plane_command(&["Object"], &BTreeSet::from([node]))
            .is_err());
        assert_eq!(viewport.construction_plane(), aligned);
        viewport.set_construction_plane(&["Undo"]).unwrap();
        assert_eq!(viewport.construction_plane(), Plane::world_xy());
    }

    #[test]
    fn construction_plane_face_pick_uses_the_frontmost_visible_mesh_triangle() {
        let mut viewport = ViewportPanel::new();
        viewport.set_camera_view(CameraView::Top);
        let selected = NodeId(17);
        let occluder = NodeId(18);
        let face = |node, z, locked| SceneItem {
            node,
            locked,
            geom: SceneGeom::Mesh(Arc::new(Mesh {
                positions: vec![
                    Vec3::new(-2.0, -2.0, z),
                    Vec3::new(2.0, -2.0, z),
                    Vec3::new(0.0, 2.0, z),
                ],
                indices: vec![[0, 1, 2]],
                ..Mesh::default()
            })),
        };
        viewport.scene = vec![face(selected, 2.0, false), face(occluder, 3.0, true)];
        assert!(viewport
            .pick_construction_plane_face(&BTreeSet::from([occluder]))
            .is_err());
        viewport
            .pick_construction_plane_face(&BTreeSet::from([selected]))
            .unwrap();
        assert_eq!(viewport.construction_plane_face, Some(selected));
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&viewport.camera, rect);
        assert_eq!(
            pick_mesh_face(&viewport.scene, &project, rect.center(), &[])
                .unwrap()
                .0,
            occluder
        );
        viewport.scene.pop();
        let (node, triangle) =
            pick_mesh_face(&viewport.scene, &project, rect.center(), &[]).unwrap();
        assert_eq!(node, selected);
        let plane =
            construction_plane::aligned_to_mesh_face(triangle, viewport.construction_plane())
                .unwrap();
        assert!(plane.origin.distance(Vec3::new(0.0, -2.0 / 3.0, 2.0)) < 1e-12);
        assert_eq!(plane.x_axis, Vec3::X);
        assert_eq!(plane.y_axis, Vec3::Y);
        viewport.apply_construction_plane(Some(plane));
        assert_eq!(viewport.construction_plane_face, None);
        viewport.set_construction_plane(&["Undo"]).unwrap();
        assert_eq!(viewport.construction_plane(), Plane::world_xy());
    }

    #[test]
    fn curve_shape_selection_recognizes_planarity_polylines_and_straight_spans() {
        let line = Curve::Line {
            a: Vec3::ZERO,
            b: Vec3::X,
        };
        let points = vec![
            Vec3::ZERO,
            Vec3::X + Vec3::Z,
            Vec3::X + Vec3::Y + Vec3::Z * 2.0,
            Vec3::Y + Vec3::Z,
        ];
        let tilted = Curve::Polyline {
            points: points.clone(),
            closed: true,
        };
        let mut nonplanar = points;
        nonplanar[3].z += 1.0;
        let spatial = Curve::Polyline {
            points: nonplanar,
            closed: true,
        };
        let straight = [Vec3::ZERO, Vec3::X, Vec3::X * 2.0, Vec3::X * 3.0];
        let single =
            Curve::Nurbs(mantis_kernel::NurbsCurve::from_points(&straight, 3, false).unwrap());
        let multiple =
            Curve::Nurbs(mantis_kernel::NurbsCurve::from_points(&straight, 2, false).unwrap());
        let mut viewport = ViewportPanel::new();
        viewport.scene = [
            (NodeId(1), line.clone(), false),
            (NodeId(2), tilted, false),
            (NodeId(3), spatial, false),
            (NodeId(4), single, false),
            (NodeId(5), multiple, false),
            (NodeId(6), line, true),
        ]
        .into_iter()
        .map(|(node, curve, locked)| SceneItem {
            node,
            geom: SceneGeom::Curve(Arc::new(curve)),
            locked,
        })
        .collect();
        let empty = BTreeSet::new();
        assert_eq!(
            viewport
                .select_objects(&empty, "SelPlanarCrv", &[])
                .unwrap(),
            BTreeSet::from([NodeId(1), NodeId(2), NodeId(4), NodeId(5)])
        );
        assert_eq!(
            viewport.select_objects(&empty, "SelPolyline", &[]).unwrap(),
            BTreeSet::from([NodeId(2), NodeId(3)])
        );
        assert_eq!(
            viewport.select_objects(&empty, "SelLine", &[]).unwrap(),
            BTreeSet::from([NodeId(1), NodeId(4)])
        );
    }

    #[test]
    fn selection_by_size_distinguishes_bounding_diagonals_from_curve_length() {
        let mut viewport = ViewportPanel::new();
        let line = |node, length, locked| SceneItem {
            node: NodeId(node),
            geom: SceneGeom::Curve(Arc::new(Curve::Line {
                a: Vec3::ZERO,
                b: Vec3::X * length,
            })),
            locked,
        };
        viewport.scene = vec![
            line(1, 3.0, false),
            line(2, 4.0, false),
            line(3, 2.0, true),
            SceneItem {
                node: NodeId(4),
                geom: SceneGeom::Curve(Arc::new(Curve::Circle {
                    plane: Plane::world_xy(),
                    radius: 1.0,
                })),
                locked: false,
            },
            SceneItem {
                node: NodeId(5),
                geom: SceneGeom::Mesh(Arc::new(Mesh::box_mesh(&Plane::world_xy(), 2.0, 2.0, 2.0))),
                locked: false,
            },
            line(6, 1.0, false),
            SceneItem {
                node: NodeId(6),
                geom: SceneGeom::Point(Vec3::Y * 10.0),
                locked: false,
            },
        ];
        let empty = BTreeSet::new();
        assert_eq!(
            viewport.select_objects(&empty, "SelSmall", &["4"]).unwrap(),
            BTreeSet::from([NodeId(1), NodeId(4), NodeId(5)])
        );
        assert_eq!(
            viewport
                .select_objects(&empty, "SelShortCrv", &["4"])
                .unwrap(),
            BTreeSet::from([NodeId(1)])
        );
        for value in ["-1", "NaN", "inf"] {
            assert!(viewport
                .select_objects(&empty, "SelSmall", &[value])
                .is_err());
        }
        assert!(viewport.select_objects(&empty, "SelShortCrv", &[]).is_err());
    }

    #[test]
    fn invalid_geometry_selection_keeps_healthy_open_meshes_and_skips_locked_objects() {
        let mut viewport = ViewportPanel::new();
        let open = Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            indices: vec![[0, 1, 2]],
            ..Mesh::default()
        };
        let mut duplicate = open.clone();
        duplicate.indices.push([2, 1, 0]);
        let collapsed = SceneGeom::Curve(Arc::new(Curve::Line {
            a: Vec3::ZERO,
            b: Vec3::ZERO,
        }));
        viewport.scene = [
            (1, SceneGeom::Mesh(Arc::new(open)), false),
            (2, SceneGeom::Mesh(Arc::new(duplicate)), false),
            (3, collapsed.clone(), false),
            (4, collapsed, true),
            (5, SceneGeom::Point(Vec3::ZERO), false),
        ]
        .into_iter()
        .map(|(node, geom, locked)| SceneItem {
            node: NodeId(node),
            geom,
            locked,
        })
        .collect();
        assert_eq!(
            viewport
                .select_objects(&BTreeSet::new(), "SelBadObjects", &[])
                .unwrap(),
            BTreeSet::from([NodeId(2), NodeId(3)])
        );
    }

    #[test]
    fn mesh_topology_selection_uses_welded_edges_and_skips_locked_meshes() {
        let mut viewport = ViewportPanel::new();
        let closed_node = NodeId(17);
        let open_node = NodeId(18);
        let locked_node = NodeId(19);
        let non_manifold_node = NodeId(20);
        let closed_non_manifold_node = NodeId(21);
        let closed = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        let mut open = closed.clone();
        open.indices.remove(0);
        let non_manifold = Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z],
            indices: vec![[0, 1, 2], [1, 0, 3], [0, 1, 4]],
            ..Mesh::default()
        };
        let closed_non_manifold = Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z, -Vec3::Y, -Vec3::Z],
            // Two tetrahedra share only the first edge.
            indices: vec![
                [0, 1, 2],
                [0, 3, 1],
                [1, 3, 2],
                [2, 3, 0],
                [0, 1, 4],
                [0, 5, 1],
                [1, 5, 4],
                [4, 5, 0],
            ],
            ..Mesh::default()
        };
        viewport.scene = [
            (closed_node, closed, false),
            (open_node, open.clone(), false),
            (locked_node, open, true),
            (non_manifold_node, non_manifold, false),
            (closed_non_manifold_node, closed_non_manifold, false),
        ]
        .into_iter()
        .map(|(node, mesh, locked)| SceneItem {
            node,
            geom: SceneGeom::Mesh(Arc::new(mesh)),
            locked,
        })
        .collect();
        assert_eq!(
            viewport
                .select_objects(&BTreeSet::new(), "SelClosedMesh", &[])
                .unwrap(),
            BTreeSet::from([closed_node, closed_non_manifold_node])
        );
        assert_eq!(
            viewport
                .select_objects(&BTreeSet::new(), "SelOpenMesh", &[])
                .unwrap(),
            BTreeSet::from([open_node, non_manifold_node])
        );
        assert_eq!(
            viewport
                .select_objects(&BTreeSet::new(), "SelNonManifold", &[])
                .unwrap(),
            BTreeSet::from([non_manifold_node, closed_non_manifold_node])
        );
    }

    #[test]
    fn plan_view_centers_the_work_plane_and_keeps_world_view_planes_separate() {
        let mut viewport = ViewportPanel::new();
        viewport.set_camera_view(CameraView::Top);
        let world_top_plane = Plane::world_xy_at(Vec3::Z * 8.0);
        viewport.apply_construction_plane(Some(world_top_plane));
        viewport.set_camera_view(CameraView::Perspective);
        let plane = Plane {
            origin: Vec3::new(2.0, 3.0, 4.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        viewport.apply_construction_plane(Some(plane));
        viewport.camera.distance = 12.0;
        viewport.plan_command(&[]).unwrap();
        assert_eq!(viewport.camera.target, plane.origin);
        assert_eq!(viewport.camera.distance, 12.0);
        assert_eq!(viewport.camera.forward(), -Vec3::X);
        assert_eq!(viewport.camera.right(), Vec3::Y);
        assert_eq!(viewport.camera.up(), Vec3::Z);
        assert_eq!(viewport.construction_plane(), plane);
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let projection = ViewportProjection::new(&viewport.camera, rect);
        let origin = projection.point(plane.origin).unwrap();
        assert!(origin.distance(rect.center()) < 1e-4);
        assert!(projection.point(plane.origin + plane.x_axis).unwrap().x > origin.x);
        assert!(projection.point(plane.origin + plane.y_axis).unwrap().y < origin.y);

        let active_plane = Plane::world_xy_at(Vec3::new(4.0, 5.0, 6.0));
        viewport.apply_construction_plane(Some(active_plane));
        assert_eq!(viewport.camera.forward(), -Vec3::X);
        assert_eq!(viewport.construction_plane(), active_plane);
        let saved = crate::workspace::CameraMetadataV1::from(viewport.camera);
        let restored: crate::workspace::CameraMetadataV1 =
            serde_json::from_value(serde_json::to_value(&saved).unwrap()).unwrap();
        restored.validate().unwrap();
        assert_eq!(Camera::from(&restored), viewport.camera);
        viewport
            .named_view_command(&["save", "Tilting", "plan"])
            .unwrap();
        viewport.view_command("SetView", &["World", "Top"]).unwrap();
        assert!(viewport.camera.plan.is_none());
        assert_eq!(viewport.construction_plane(), world_top_plane);
        viewport
            .named_view_command(&["restore", "Tilting", "plan"])
            .unwrap();
        assert_eq!(viewport.camera, Camera::from(&restored));
        assert_eq!(viewport.construction_plane(), active_plane);
    }

    #[test]
    fn construction_plane_views_keep_projection_and_the_active_working_plane() {
        let mut viewport = ViewportPanel::new();
        let plane = Plane {
            origin: Vec3::new(2.0, 3.0, 4.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        for projection in [CameraView::Perspective, CameraView::Right] {
            viewport.set_camera_view(projection);
            viewport.apply_construction_plane(Some(plane));
            let distance = viewport.camera.distance;
            for (name, forward, right, up) in [
                ("Top", -Vec3::X, Vec3::Y, Vec3::Z),
                ("Bottom", Vec3::X, -Vec3::Y, Vec3::Z),
                ("Front", Vec3::Z, Vec3::Y, Vec3::X),
                ("Back", -Vec3::Z, -Vec3::Y, Vec3::X),
                ("Right", -Vec3::Y, Vec3::Z, Vec3::X),
                ("Left", Vec3::Y, -Vec3::Z, Vec3::X),
            ] {
                viewport.view_command("SetView", &["CPlane", name]).unwrap();
                let camera = viewport.camera;
                assert_eq!(camera.view, projection);
                assert_eq!(camera.target, plane.origin);
                assert_eq!(camera.distance, distance);
                assert_eq!(camera.forward(), forward);
                assert_eq!(camera.right(), right);
                assert_eq!(camera.up(), up);
                assert_eq!(viewport.construction_plane(), plane);
            }
            let aligned = viewport.camera;
            assert!(viewport
                .view_command("SetView", &["CPlane", "Perspective"])
                .is_err());
            assert_eq!(viewport.camera, aligned);
            if projection.is_perspective() {
                viewport.camera.orbit(20.0, 15.0);
                assert!(viewport.camera.eye().distance(aligned.eye()) > 0.01);
                assert_eq!(viewport.camera.target, aligned.target);
            }
            let metadata = crate::workspace::CameraMetadataV1::from(viewport.camera);
            let restored: crate::workspace::CameraMetadataV1 =
                serde_json::from_value(serde_json::to_value(&metadata).unwrap()).unwrap();
            restored.validate().unwrap();
            assert_eq!(Camera::from(&restored), viewport.camera);
            viewport.set_camera_view(projection);
            assert!(viewport.camera.orientation.is_none());
            assert_eq!(viewport.construction_plane(), plane);
        }
        viewport.plan_command(&[]).unwrap();
        viewport
            .view_command("SetView", &["CPlane", "Front"])
            .unwrap();
        assert_eq!(viewport.camera.forward(), Vec3::Z);
        assert_eq!(viewport.construction_plane(), plane);
        viewport.plan_command(&[]).unwrap();
        assert_eq!(viewport.camera.forward(), -Vec3::X);
    }

    #[test]
    fn window_zoom_centers_the_region_at_the_camera_target_depth() {
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 640.0));
        let window = egui::Rect::from_min_max(egui::pos2(520.0, 180.0), egui::pos2(800.0, 320.0));
        for view in [CameraView::Top, CameraView::Perspective] {
            let before = Camera {
                view,
                ..Camera::default()
            };
            let original = ViewportProjection::new(&before, viewport);
            let on_target_plane = |pixel| {
                let (origin, direction) = original.ray(pixel);
                let plane_normal = before.forward();
                let distance =
                    (before.target - origin).dot(plane_normal) / direction.dot(plane_normal);
                origin + direction * distance
            };
            let mut after = before;
            after.zoom_to_window(viewport, window);
            assert_eq!(after.view, before.view);
            assert_eq!(after.forward(), before.forward());
            assert!((after.distance / before.distance - 0.28).abs() < 1e-7);
            let zoomed = ViewportProjection::new(&after, viewport);
            assert!(
                zoomed
                    .point(on_target_plane(window.center()))
                    .unwrap()
                    .distance(viewport.center())
                    < 1e-3
            );
            let left = on_target_plane(egui::pos2(window.left(), window.center().y));
            assert!((zoomed.point(left).unwrap().x - viewport.left()).abs() < 1e-3);
            let target = after.target;
            let distance = after.distance;
            let tiny = egui::Rect::from_center_size(window.center(), egui::Vec2::splat(2.0));
            after.zoom_to_window(viewport, tiny);
            assert_eq!(after.target, target);
            assert_eq!(after.distance, distance);
        }
    }

    #[test]
    fn zoom_to_fit_accounts_for_a_narrow_viewport() {
        let points = [Vec3::new(-5.0, -1.0, 0.0), Vec3::new(5.0, 1.0, 0.0)];
        let bbox = BBox::from_points(&points);
        for view in [CameraView::Top, CameraView::Perspective] {
            let mut camera = Camera {
                view,
                ..Default::default()
            };
            camera.zoom_to_fit(&bbox, 0.35);
            let transform = camera.view_proj(0.35);
            assert!(points
                .iter()
                .all(|&p| transform.transform_point(p).x.abs() < 1.0));
        }
    }

    #[test]
    fn zoom_to_fit_contains_bbox() {
        let mut bb = BBox::EMPTY;
        bb.include(Vec3::new(-3.0, -1.0, 0.0));
        bb.include(Vec3::new(5.0, 7.0, 4.0));
        let mut cam = Camera::default();
        cam.zoom_to_fit(&bb, 1.0);
        assert!((cam.target - bb.center()).length() < EPS);
        // Every corner projects inside the clip volume (x/y in [-1,1]).
        let m = cam.view_proj(1.0);
        for &x in &[bb.min.x, bb.max.x] {
            for &y in &[bb.min.y, bb.max.y] {
                for &z in &[bb.min.z, bb.max.z] {
                    let c = m.transform_point(Vec3::new(x, y, z));
                    assert!(c.x.abs() <= 1.0 + 1e-6 && c.y.abs() <= 1.0 + 1e-6, "{c:?}");
                }
            }
        }
        // Empty bbox resets to default framing without NaNs.
        cam.zoom_to_fit(&BBox::EMPTY, 1.0);
        assert!(cam.eye().is_finite());
    }

    // -- scene collection --------------------------------------------------

    #[test]
    fn facade_fit_keeps_large_models_visible_and_pickable_in_a_narrow_view() {
        let rect = egui::Rect::from_min_size(egui::pos2(50.0, 12.0), egui::vec2(400.0, 800.0));
        let bbox = BBox::from_points(&[
            Vec3::new(-5000.0, 120.0, 0.0),
            Vec3::new(15000.0, 320.0, 6000.0),
        ]);
        let mut cam = Camera::default();
        cam.zoom_to_fit(&bbox, rect.aspect_ratio().into());
        assert!(cam.distance > 10000.0);
        let view = ViewportProjection::new(&cam, rect);
        let center = view.point(cam.target).unwrap();
        assert!(center.distance(rect.center()) < 1e-4);
        let mesh = Mesh {
            positions: vec![
                bbox.center() - cam.right() * 1000.0,
                bbox.center() + cam.right() * 1000.0,
                bbox.center() + cam.up() * 1200.0,
            ],
            normals: vec![],
            indices: vec![[0, 1, 2]],
        };
        let items = [SceneItem {
            node: nid(8),
            locked: false,
            geom: SceneGeom::Mesh(Arc::new(mesh)),
        }];
        assert_eq!(
            pick_scene(
                &items,
                &cam,
                rect,
                center - egui::vec2(0.0, 1.0),
                SurfaceDisplay::default()
            ),
            Some(nid(8))
        );
        let matrix = cam.view_proj(rect.aspect_ratio().into());
        for x in [bbox.min.x, bbox.max.x] {
            for y in [bbox.min.y, bbox.max.y] {
                for z in [bbox.min.z, bbox.max.z] {
                    let p = Vec3::new(x, y, z);
                    assert!(rect.contains(view.point(p).unwrap()));
                    let clip = matrix.transform_point(p);
                    assert!((clip.z.abs() < 1.0) && (clip.x.abs() < 1.0) && (clip.y.abs() < 1.0));
                }
            }
        }
        let old = cam.distance;
        cam.dolly(-10.0);
        assert!(cam.distance > old);
    }

    #[test]
    fn baseline_projects_to_xy_and_snaps_to_ground_endpoints_in_screen_space() {
        let point = Vec3::new(2450.0, -975.0, 0.0);
        let curve = Curve::Line {
            a: point,
            b: Vec3::new(3000.0, 0.0, 1200.0),
        };
        let rect = picking_camera().1;
        let endpoints = ground_endpoints(&[SceneItem {
            node: nid(1),
            locked: false,
            geom: SceneGeom::Curve(Arc::new(curve)),
        }]);
        assert_eq!(endpoints, [point]);
        let cam = Camera {
            distance: 12_000.0,
            ..Camera::default()
        };
        let view = ViewportProjection::new(&cam, rect);
        let screen = view.point(point).unwrap();
        assert_eq!(
            view.baseline_point(screen + egui::vec2(5.0, 2.0), &endpoints),
            Some((point, true))
        );
        let (ground, snapped) = view.baseline_point(screen, &[]).unwrap();
        assert!(!snapped && ground.distance(point) < 0.01 && ground.z == 0.0);
        assert!(
            !view
                .baseline_point(screen + egui::vec2(10.0, 0.0), &endpoints)
                .unwrap()
                .1
        );
        let horizontal = ViewportProjection::new(&picking_camera().0, rect);
        assert!(horizontal.baseline_point(rect.center(), &[]).is_none());
        assert!(view
            .baseline_point(rect.min - egui::vec2(5.0, 0.0), &endpoints)
            .is_none());
    }

    #[test]
    fn viewport_clicks_collect_baseline_points_then_resume_selection() {
        use egui::{Event, Modifiers, PointerButton};

        let ctx = egui::Context::default();
        let mut viewport = ViewportPanel::new();
        let mut time = 0.0;
        let mut frame = |draft: Option<&crate::facade_panel::FacadeDraft>, events: Vec<Event>| {
            time += 0.5;
            let input = egui::RawInput {
                time: Some(time),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            let mut action = None;
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    action = viewport.ui(ui, &Graph::new(), &BTreeSet::new(), true, draft)
                });
            });
            action
        };
        let click = |pos| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        let mut draft = crate::facade_panel::FacadeDraft::default();
        draft.begin_picking();
        // Lay out the active tool before clicking. The empty canvas has a centered
        // example button and egui routes pointer events using the previous frame.
        frame(Some(&draft), vec![]);
        frame(Some(&draft), vec![]);
        let Some(ViewportEvent::FacadePoint(start)) =
            frame(Some(&draft), click(egui::pos2(350.0, 340.0)))
        else {
            panic!("first baseline click must pick the workplane");
        };
        draft.pick(start);
        let Some(ViewportEvent::FacadePoint(end)) =
            frame(Some(&draft), click(egui::pos2(520.0, 350.0)))
        else {
            panic!("second baseline click must pick the workplane");
        };
        draft.pick(end);
        assert!(draft.baseline().is_none());
        assert!(start != end && start.z == 0.0 && end.z == 0.0);
        assert!(matches!(
            frame(None, click(egui::pos2(410.0, 310.0))),
            Some(ViewportEvent::Select { .. })
        ));
    }

    fn nid(n: u128) -> NodeId {
        NodeId(n)
    }

    fn picking_camera() -> (Camera, egui::Rect) {
        (
            Camera {
                view: CameraView::Perspective,
                plan: None,
                orientation: None,
                target: Vec3::ZERO,
                distance: 10.0,
                yaw: 0.0,
                pitch: 0.0,
            },
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0)),
        )
    }

    #[test]
    fn named_views_keep_screen_size_at_different_depths() {
        for view in CameraView::ALL
            .into_iter()
            .filter(|view| !view.is_perspective())
        {
            let camera = Camera {
                view,
                ..Camera::default()
            };
            let project = camera.view_proj(4.0 / 3.0);
            let near_point = project.transform_point(camera.right() * 2.0 + camera.up());
            let far_point = project
                .transform_point(camera.right() * 2.0 + camera.up() + camera.forward() * 20.0);
            assert!((near_point.x - far_point.x).abs() < 1e-10);
            assert!((near_point.y - far_point.y).abs() < 1e-10);
            assert!(far_point.z > near_point.z);
            assert!(near_point.x > 0.0 && near_point.y > 0.0);
        }
    }

    #[test]
    fn clipped_mesh_is_not_picked_on_the_removed_side() {
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let node = NodeId(77);
        let mesh = Mesh::box_mesh(
            &Plane::world_xy_at(Vec3::new(-2.0, -2.0, 0.0)),
            4.0,
            4.0,
            2.0,
        );
        let items = [SceneItem {
            node,
            geom: SceneGeom::Mesh(Arc::new(mesh)),
            locked: false,
        }];
        let planes = [(Vec3::ZERO, Vec3::X)];
        let visible = project.point(Vec3::new(1.0, 0.0, 2.0)).unwrap();
        let removed = project.point(Vec3::new(-1.0, 0.0, 2.0)).unwrap();
        let pick = |pointer| {
            pick_clipped_scene(
                &items,
                &camera,
                rect,
                pointer,
                SurfaceDisplay::Shaded,
                &planes,
            )
        };
        assert_eq!(pick(visible), Some(node));
        assert_eq!(pick(removed), None);
        assert_eq!(
            pick_scene(&items, &camera, rect, removed, SurfaceDisplay::Shaded),
            Some(node)
        );
    }

    #[test]
    fn orthographic_point_and_mesh_picking_uses_parallel_rays() {
        let (mut camera, rect) = picking_camera();
        camera.view = CameraView::Top;
        let point = Vec3::new(1.5, 0.7, 6.0);
        let ndc = camera
            .view_proj(rect.aspect_ratio() as f64)
            .transform_point(point);
        let pointer = egui::pos2(
            rect.center().x + ndc.x as f32 * rect.width() * 0.5,
            rect.center().y - ndc.y as f32 * rect.height() * 0.5,
        );
        let background = SceneItem {
            locked: false,
            node: nid(1),
            geom: SceneGeom::Point(point - Vec3::Z * 20.0),
        };
        let foreground = SceneItem {
            locked: false,
            node: nid(2),
            geom: SceneGeom::Point(point),
        };
        let mut points = [background, foreground];
        assert_eq!(
            pick_scene(&points, &camera, rect, pointer, SurfaceDisplay::Shaded),
            Some(nid(2))
        );
        points[1].locked = true;
        assert_eq!(
            pick_scene(&points, &camera, rect, pointer, SurfaceDisplay::Shaded),
            Some(nid(1))
        );
        let plane = SceneItem {
            locked: false,
            node: nid(3),
            geom: SceneGeom::Mesh(Arc::new(Mesh {
                positions: vec![
                    point + Vec3::Z - Vec3::X - Vec3::Y,
                    point + Vec3::Z + Vec3::X - Vec3::Y,
                    point + Vec3::Z + Vec3::Y,
                ],
                indices: vec![[0, 1, 2]],
                normals: Vec::new(),
            })),
        };
        assert_eq!(
            pick_scene(&[plane], &camera, rect, pointer, SurfaceDisplay::Shaded),
            Some(nid(3))
        );
    }

    #[test]
    fn picking_chooses_frontmost_surface_and_ignores_invalid_triangles() {
        let (camera, rect) = picking_camera();
        let mesh = |x| {
            Arc::new(Mesh {
                positions: vec![
                    Vec3::new(x, -2.0, -2.0),
                    Vec3::new(x, 2.0, -2.0),
                    Vec3::new(x, 0.0, 2.0),
                ],
                normals: vec![],
                indices: vec![[0, 1, 2], [0, 1, 999]],
            })
        };
        let items = vec![
            SceneItem {
                locked: false,
                node: nid(1),
                geom: SceneGeom::Mesh(mesh(0.0)),
            },
            SceneItem {
                locked: false,
                node: nid(2),
                geom: SceneGeom::Mesh(mesh(2.0)),
            },
            SceneItem {
                locked: false,
                node: nid(3),
                geom: SceneGeom::Point(Vec3::new(-1.0, 0.0, 0.0)),
            },
        ];
        assert_eq!(
            pick_scene(&items, &camera, rect, rect.center(), SurfaceDisplay::Shaded),
            Some(nid(2))
        );
        assert_eq!(
            pick_scene(
                &items,
                &camera,
                rect,
                rect.left_top(),
                SurfaceDisplay::Shaded
            ),
            None
        );
        // A surface behind the eye must never be selected.
        let behind = [SceneItem {
            locked: false,
            node: nid(4),
            geom: SceneGeom::Mesh(mesh(11.0)),
        }];
        assert_eq!(
            pick_scene(
                &behind,
                &camera,
                rect,
                rect.center(),
                SurfaceDisplay::Shaded
            ),
            None
        );
    }

    #[test]
    fn curve_and_point_picking_use_screen_tolerance_at_different_zoom_levels() {
        let (mut camera, rect) = picking_camera();
        let items = [SceneItem {
            locked: false,
            node: nid(1),
            geom: SceneGeom::Curve(Arc::new(Curve::Line {
                a: Vec3::new(0.0, -1.0, 0.0),
                b: Vec3::new(0.0, 1.0, 0.0),
            })),
        }];
        for distance in [5.0, 100.0] {
            camera.distance = distance;
            assert_eq!(
                pick_scene(
                    &items,
                    &camera,
                    rect,
                    rect.center() + egui::vec2(0.0, 5.0),
                    SurfaceDisplay::Shaded
                ),
                Some(nid(1))
            );
            assert_eq!(
                pick_scene(
                    &items,
                    &camera,
                    rect,
                    rect.center() + egui::vec2(0.0, 12.0),
                    SurfaceDisplay::Shaded
                ),
                None
            );
            let points = [SceneItem {
                locked: false,
                node: nid(2),
                geom: SceneGeom::Point(Vec3::ZERO),
            }];
            assert_eq!(
                pick_scene(
                    &points,
                    &camera,
                    rect,
                    rect.center() + egui::vec2(6.0, 0.0),
                    SurfaceDisplay::Shaded
                ),
                Some(nid(2))
            );
            assert_eq!(
                pick_scene(
                    &points,
                    &camera,
                    rect,
                    rect.center() + egui::vec2(8.0, 0.0),
                    SurfaceDisplay::Shaded
                ),
                None
            );
        }
    }

    #[test]
    fn picking_curves_clips_segments_crossing_the_camera_planes() {
        let (camera, rect) = picking_camera();
        for (a, b) in [
            (Vec3::new(11.0, -1.0, 0.0), Vec3::new(0.0, 1.0, 0.0)),
            (Vec3::new(0.0, -1.0, 0.0), Vec3::new(-600.0, 1.0, 0.0)),
        ] {
            let items = [SceneItem {
                locked: false,
                node: nid(1),
                geom: SceneGeom::Curve(Arc::new(Curve::Line { a, b })),
            }];
            assert_eq!(
                pick_scene(&items, &camera, rect, rect.center(), SurfaceDisplay::Shaded),
                Some(nid(1))
            );
        }
    }

    #[test]
    fn collect_scene_recurses_lists_and_honors_preview() {
        let mut doc = Document::new(Identity::generate("t"));
        // slider(count=4) -> series -> point_xyz  ==> List of 4 Vectors
        doc.apply_op(GraphOp::AddNode {
            id: nid(1),
            type_name: "number_slider".into(),
            pos: (0.0, 0.0),
        })
        .unwrap();
        doc.set_param(nid(1), "value", ParamValue::Number(4.0))
            .unwrap();
        doc.apply_op(GraphOp::AddNode {
            id: nid(2),
            type_name: "series".into(),
            pos: (0.0, 0.0),
        })
        .unwrap();
        doc.apply_op(GraphOp::Connect {
            from: (nid(1), 0),
            to: (nid(2), 2),
        })
        .unwrap();
        doc.apply_op(GraphOp::AddNode {
            id: nid(3),
            type_name: "point_xyz".into(),
            pos: (0.0, 0.0),
        })
        .unwrap();
        doc.apply_op(GraphOp::Connect {
            from: (nid(2), 0),
            to: (nid(3), 0),
        })
        .unwrap();
        doc.evaluate();
        let items = collect_scene(
            doc.display_graph(),
            &doc.last_eval,
            &ObjectVisibility::default(),
        );
        // point_xyz previews 4 points; nothing else is geometric.
        let points: Vec<_> = items
            .iter()
            .filter(|i| matches!(i.geom, SceneGeom::Point(_)))
            .collect();
        assert_eq!(points.len(), 4);
        assert!(points.iter().all(|i| i.node == nid(3)));

        // Turning preview off removes the node's geometry.
        doc.set_param(nid(3), "__preview", ParamValue::Bool(false))
            .unwrap();
        doc.evaluate();
        let items = collect_scene(
            doc.display_graph(),
            &doc.last_eval,
            &ObjectVisibility::default(),
        );
        assert!(items.iter().all(|i| i.node != nid(3)));
    }

    #[test]
    fn collect_scene_includes_curves_and_meshes() {
        let mut doc = Document::new(Identity::generate("t"));
        doc.apply_op(GraphOp::AddNode {
            id: nid(1),
            type_name: "circle".into(),
            pos: (0.0, 0.0),
        })
        .unwrap();
        doc.apply_op(GraphOp::AddNode {
            id: nid(2),
            type_name: "sphere".into(),
            pos: (0.0, 0.0),
        })
        .unwrap();
        doc.evaluate();
        assert!(
            doc.last_eval.errors.is_empty(),
            "{:?}",
            doc.last_eval.errors
        );
        let items = collect_scene(
            doc.display_graph(),
            &doc.last_eval,
            &ObjectVisibility::default(),
        );
        assert!(items.iter().any(|i| matches!(i.geom, SceneGeom::Curve(_))));
        assert!(items.iter().any(|i| matches!(i.geom, SceneGeom::Mesh(_))));
        let bytes = scene_byte_size(&items);
        assert!(bytes > 1000, "sphere mesh should weigh in: {bytes}");
    }

    #[test]
    fn build_batches_splits_selection_and_counts() {
        let mesh = Arc::new(Mesh::box_mesh(
            &mantis_kernel::Plane::world_xy(),
            1.0,
            1.0,
            1.0,
        ));
        let items = vec![
            SceneItem {
                locked: false,
                node: nid(1),
                geom: SceneGeom::Mesh(mesh.clone()),
            },
            SceneItem {
                locked: false,
                node: nid(2),
                geom: SceneGeom::Mesh(mesh),
            },
            SceneItem {
                locked: false,
                node: nid(2),
                geom: SceneGeom::Point(Vec3::ZERO),
            },
        ];
        let sel: BTreeSet<NodeId> = [nid(2)].into_iter().collect();
        let (batches, stats) = build_batches(&items, &sel, SurfaceDisplay::Shaded, None, |_| None);
        assert_eq!(stats.triangles, 24);
        // one normal mesh batch, one selected mesh batch, one selected point batch
        assert_eq!(batches.len(), 3);
        let tri_batches: Vec<_> = batches
            .iter()
            .filter(|b| b.mode == BatchMode::Triangles)
            .collect();
        assert_eq!(tri_batches.len(), 2);
        assert_ne!(tri_batches[0].color, tri_batches[1].color);
        assert!(!stats.bbox.is_empty());
        // Index integrity: all indices in range.
        for b in &batches {
            for &i in &b.indices {
                assert!((i as usize) < b.vertex_count());
            }
        }
    }

    #[test]
    fn wireframe_draws_unique_mesh_edges_and_keeps_curve_picking() {
        let mesh = Mesh {
            positions: vec![
                Vec3::new(-4.0, -4.0, 0.0),
                Vec3::new(4.0, -4.0, 0.0),
                Vec3::new(4.0, 4.0, 0.0),
                Vec3::new(-4.0, 4.0, 0.0),
            ],
            indices: vec![[0, 1, 2], [0, 2, 3]],
            normals: Vec::new(),
        };
        let items = [
            SceneItem {
                locked: false,
                node: nid(1),
                geom: SceneGeom::Mesh(Arc::new(mesh)),
            },
            SceneItem {
                locked: false,
                node: nid(2),
                geom: SceneGeom::Curve(Arc::new(Curve::Line {
                    a: Vec3::new(-3.0, 2.0, -1.0),
                    b: Vec3::new(-1.0, 2.0, -1.0),
                })),
            },
        ];
        let mode = SurfaceDisplay::Wireframe;
        let (batches, stats) = build_batches(&items, &BTreeSet::new(), mode, None, |_| {
            Some([0, 180, 120])
        });
        assert_eq!(stats.triangles, 2);
        assert_eq!(batches.len(), 2);
        assert!(batches
            .iter()
            .all(|batch| batch.mode == BatchMode::Lines && !batch.shaded));
        let wires = batches
            .iter()
            .find(|batch| !batch.indices.is_empty())
            .unwrap();
        assert_eq!(wires.indices, [0, 1, 0, 2, 0, 3, 1, 2, 2, 3]);
        assert_eq!(wires.vertex_count(), 4);

        let (mut camera, rect) = picking_camera();
        camera.view = CameraView::Top;
        let project = ViewportProjection::new(&camera, rect);
        let pointer = project.point(Vec3::new(-2.0, 2.0, -1.0)).unwrap();
        assert_eq!(
            pick_scene(&items, &camera, rect, pointer, mode),
            Some(nid(2))
        );
        assert_eq!(
            pick_scene(&items, &camera, rect, pointer, SurfaceDisplay::Shaded),
            Some(nid(1))
        );
        let pointer = project.point(Vec3::new(-4.0, 0.0, 0.0)).unwrap();
        assert_eq!(
            pick_scene(&items, &camera, rect, pointer, mode),
            Some(nid(1))
        );
    }

    #[test]
    fn layer_colors_batch_geometry_and_preserve_selection_highlights() {
        let identity =
            mantis_chain::Identity::from_secret_hex("layer tests", &"19".repeat(32)).unwrap();
        let mut doc = Document::new(identity);
        let mut viewport = ViewportPanel::new();
        let empty = BTreeSet::new();
        viewport
            .layer_command(&mut doc, &empty, &["add", "Fixtures"])
            .unwrap();
        viewport
            .layer_command(&mut doc, &empty, &["current", "Fixtures"])
            .unwrap();
        let layer = viewport.active_layer(&doc.graph).unwrap();
        let items = [
            SceneItem {
                locked: false,
                node: nid(1),
                geom: SceneGeom::Point(Vec3::ZERO),
            },
            SceneItem {
                locked: false,
                node: nid(2),
                geom: SceneGeom::Point(Vec3::X),
            },
            SceneItem {
                locked: false,
                node: nid(3),
                geom: SceneGeom::Point(Vec3::Y),
            },
        ];
        assert!(viewport
            .layer_command(&mut doc, &empty, &["color", "Fixtures", "#short"])
            .is_err());
        viewport
            .layer_command(&mut doc, &empty, &["color", "Fixtures", "#8040FF"])
            .unwrap();
        let color = [128.0 / 255.0, 64.0 / 255.0, 1.0, 1.0];
        let (batches, _) = build_batches(
            &items,
            &BTreeSet::from([nid(2)]),
            SurfaceDisplay::Shaded,
            None,
            |_| layers::color(&doc.graph, layer),
        );
        assert_eq!(batches.len(), 2);
        assert!(batches
            .iter()
            .any(|batch| batch.color == color && batch.vertex_count() == 2));
        assert!(batches
            .iter()
            .any(|batch| batch.color == SELECTED_COLOR && batch.vertex_count() == 1));
        viewport
            .layer_command(&mut doc, &empty, &["color", "Fixtures", "default"])
            .unwrap();
        assert!(layers::color(&doc.graph, layer).is_none());
        doc.undo_pending().unwrap();
        assert_eq!(layers::color(&doc.graph, layer), Some([128, 64, 255]));
    }

    #[test]
    fn mesh_batches_repair_missing_and_invalid_normals_for_reflections() {
        for normals in [
            vec![],
            vec![Vec3::ZERO; 3],
            vec![Vec3::Z],
            vec![Vec3::new(f64::NAN, 0.0, 0.0); 3],
        ] {
            let mesh = Mesh {
                positions: vec![Vec3::ZERO, Vec3::Y * 2.0, Vec3::Z * 3.0],
                normals,
                indices: vec![[0, 1, 2], [0, 1, 99]],
            };
            let original_normal_count = mesh.normals.len();
            let mut batch = CpuBatch::new(BatchMode::Triangles, MESH_COLOR, true);
            batch.append_mesh(&mesh);
            assert_eq!(batch.indices, [0, 1, 2]);
            for vertex in batch.vertices.chunks_exact(6) {
                // The YZ face reflects with +X; a default +Z normal would
                // disguise the actual surface orientation in zebra mode.
                assert_eq!(&vertex[3..], &[1.0, 0.0, 0.0]);
            }
            assert_eq!(mesh.normals.len(), original_normal_count);
        }
    }

    #[test]
    fn mesh_batches_preserve_supplied_normal_directions() {
        let mesh = Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            normals: vec![Vec3::X * 2.0, Vec3::Y * 3.0, Vec3::Z * 4.0],
            indices: vec![[0, 1, 2]],
        };
        let mut batch = CpuBatch::new(BatchMode::Triangles, MESH_COLOR, true);
        batch.append_mesh(&mesh);
        let normals: Vec<_> = batch
            .vertices
            .chunks_exact(6)
            .map(|v| [v[3], v[4], v[5]])
            .collect();
        assert_eq!(normals, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    }

    #[test]
    fn line_curve_batches_use_only_exact_endpoints() {
        let items: Vec<_> = (0..32)
            .map(|i| SceneItem {
                locked: false,
                node: nid(1),
                geom: SceneGeom::Curve(Arc::new(Curve::Line {
                    a: Vec3::new(i as f64, 0.0, 0.0),
                    b: Vec3::new(i as f64, 1.0, 2.0),
                })),
            })
            .collect();
        let (batches, stats) = build_batches(
            &items,
            &BTreeSet::new(),
            SurfaceDisplay::Shaded,
            None,
            |_| None,
        );
        assert_eq!(batches.len(), 1);
        let batch = &batches[0];
        assert_eq!(batch.mode, BatchMode::Lines);
        assert_eq!(batch.vertex_count(), 64);
        assert_eq!(stats.vertices, 64);
        assert_eq!(stats.bbox.min, Vec3::ZERO);
        assert_eq!(stats.bbox.max, Vec3::new(31.0, 1.0, 2.0));
        for (i, segment) in batch.vertices.chunks_exact(12).enumerate() {
            assert_eq!(&segment[..3], &[i as f32, 0.0, 0.0]);
            assert_eq!(&segment[6..9], &[i as f32, 1.0, 2.0]);
        }
    }

    #[test]
    fn curve_batches_wrap_closed_curves() {
        let circle = Arc::new(Curve::Circle {
            plane: mantis_kernel::Plane::world_xy(),
            radius: 1.0,
        });
        let items = vec![SceneItem {
            locked: false,
            node: nid(1),
            geom: SceneGeom::Curve(circle),
        }];
        let (batches, _) = build_batches(
            &items,
            &BTreeSet::new(),
            SurfaceDisplay::Shaded,
            None,
            |_| None,
        );
        assert_eq!(batches.len(), 1);
        let b = &batches[0];
        assert_eq!(b.mode, BatchMode::Lines);
        assert!(!b.shaded, "curve overlays must bypass zebra shading");
        // closed curve with N sample points -> N segments -> 2N vertices
        assert_eq!(b.vertex_count(), CURVE_SEGS * 2);
    }

    #[test]
    fn static_batches_have_grid_and_axes() {
        let batches = build_static_batches();
        assert_eq!(batches.len(), 4);
        assert!(batches.iter().all(|b| !b.shaded));
        // grid: 21 lines each direction, 2 verts per line
        assert_eq!(batches[0].vertex_count(), 21 * 2 * 2);
        for b in &batches[1..] {
            assert_eq!(b.vertex_count(), 2);
        }
    }

    #[test]
    fn mat4_to_f32_is_column_major() {
        let m = Mat4::translation(Vec3::new(7.0, 8.0, 9.0));
        let a = mat4_to_f32(&m);
        assert_eq!(a[12], 7.0);
        assert_eq!(a[13], 8.0);
        assert_eq!(a[14], 9.0);
        assert_eq!(a[0], 1.0);
    }
}
