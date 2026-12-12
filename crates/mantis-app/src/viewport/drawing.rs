use super::intersection_snaps::IntersectionSnaps;
use super::snapping::{self, Snap, SnapTarget, SNAP_DISTANCE};
use super::{annotation, selection_bounds, DrawingSettings, SceneItem, ViewportProjection};
use crate::commands::{MeasurementDimension, RevisionCloudPointOptions};
use crate::dimension_series::DimensionSequence;
use crate::text_outline::TextOutput;
use mantis_graph::{
    AlignedDimension, AngularDimension, DimensionAxis, NodeId, OrdinateDimension, RadialDimension,
    MAX_LEADER_POINTS,
};
use mantis_kernel::{Curve, KnotSpacing, Mat4, Plane, Vec3};
use std::collections::BTreeSet;
use std::sync::Arc;

const MAX_PROFILE_POINTS: usize = 100;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CoordinateAxes {
    X,
    Y,
    #[default]
    Z,
    Xy,
    Xz,
    Yz,
    Xyz,
}

impl CoordinateAxes {
    const ALL: [Self; 7] = [
        Self::X,
        Self::Y,
        Self::Z,
        Self::Xy,
        Self::Xz,
        Self::Yz,
        Self::Xyz,
    ];

    pub(crate) fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|axes| axes.name().eq_ignore_ascii_case(value))
    }

    fn name(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
            Self::Z => "z",
            Self::Xy => "xy",
            Self::Xz => "xz",
            Self::Yz => "yz",
            Self::Xyz => "xyz",
        }
    }

    pub(crate) fn mask(self) -> [bool; 3] {
        ['x', 'y', 'z'].map(|axis| self.name().contains(axis))
    }
}

fn plane_coordinates(point: Vec3, plane: &Plane) -> [f64; 3] {
    let delta = point - plane.origin;
    [
        delta.dot(plane.x_axis),
        delta.dot(plane.y_axis),
        delta.dot(plane.normal()),
    ]
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Tool {
    #[default]
    Select,
    Point,
    Line,
    Polyline,
    RevisionCloud,
    Rectangle,
    ClippingPlane,
    Circle,
    InterpCrv,
    AlignedDimension,
    LinearDimension,
    RotatedDimension,
    LinearDimensionChain,
    LinearDimensionBaseline,
    OrdinateDimension,
    RadialDimension,
    AngularDimension,
    Leader,
    PlanarText,
    TextObject,
    Move,
    Copy,
    Rotate,
    Scale,
    Mirror,
    SetPoint,
}

impl Tool {
    pub fn draws_segments(self) -> bool {
        matches!(
            self,
            Self::Line | Self::Polyline | Self::InterpCrv | Self::Leader | Self::RevisionCloud
        ) || self.transforms_objects() && self != Self::SetPoint
    }

    pub fn transforms_objects(self) -> bool {
        matches!(
            self,
            Self::Move | Self::Copy | Self::Rotate | Self::Scale | Self::Mirror | Self::SetPoint
        )
    }

    fn picks_reference_points(self) -> bool {
        matches!(self, Self::Rotate | Self::Scale | Self::Mirror)
    }

    fn dimension_sequence(self) -> Option<DimensionSequence> {
        match self {
            Self::LinearDimensionChain => Some(DimensionSequence::Continue),
            Self::LinearDimensionBaseline => Some(DimensionSequence::Baseline),
            _ => None,
        }
    }

    pub fn accepts_point_sequence(self) -> bool {
        matches!(
            self,
            Self::Polyline
                | Self::RevisionCloud
                | Self::InterpCrv
                | Self::Leader
                | Self::LinearDimensionChain
                | Self::LinearDimensionBaseline
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Draw {
    Point(Vec3),
    Line(Vec3, Vec3),
    ClippingPlane {
        corners: [[f64; 2]; 2],
        offset: f64,
    },
    AlignedDimension(AlignedDimension),
    OrdinateDimension(OrdinateDimension),
    LinearDimension {
        points: [Vec3; 3],
        axis: DimensionAxis,
    },
    RotatedDimension {
        points: [Vec3; 3],
        degrees: f64,
    },
    LinearDimensionSeries {
        points: Vec<Vec3>,
        axis: DimensionAxis,
        sequence: DimensionSequence,
    },
    RadialDimension {
        sources: BTreeSet<NodeId>,
        location: Vec3,
        diameter: bool,
    },
    AngularDimension([Vec3; 4]),
    Leader {
        points: Vec<Vec3>,
        text: Arc<str>,
    },
    PlanarText {
        origin: Vec3,
        height: f64,
        text: Arc<str>,
        output: TextOutput,
    },
    MeasuredDimension {
        sources: BTreeSet<NodeId>,
        measurement: MeasurementDimension,
        origin: Vec3,
        height: f64,
    },
    MeasurementLeader {
        sources: BTreeSet<NodeId>,
        measurement: MeasurementDimension,
        points: Vec<Vec3>,
    },
    CurveAngle {
        sources: BTreeSet<NodeId>,
        placement: Vec3,
    },
    Polyline(Vec<Vec3>, bool),
    RevisionCloud {
        points: Vec<Vec3>,
        options: RevisionCloudPointOptions,
    },
    InterpolatedCurve(Vec<Vec3>, bool),
    Translation {
        sources: BTreeSet<NodeId>,
        displacement: Vec3,
        copy: bool,
    },
    Rotation {
        sources: BTreeSet<NodeId>,
        center: Vec3,
        normal: Vec3,
        radians: f64,
        copy: bool,
    },
    Scale {
        sources: BTreeSet<NodeId>,
        center: Vec3,
        factor: f64,
        copy: bool,
    },
    ScaleAlongAxis {
        sources: BTreeSet<NodeId>,
        center: Vec3,
        axis: usize,
        factor: f64,
    },
    Mirror {
        sources: BTreeSet<NodeId>,
        start: Vec3,
        end: Vec3,
        normal: Vec3,
        copy: bool,
    },
    SetCoordinates {
        sources: BTreeSet<NodeId>,
        axes: CoordinateAxes,
        coordinates: [f64; 3],
        copy: bool,
    },
    MoveControlPoint {
        sources: BTreeSet<NodeId>,
        index: usize,
        position: Vec3,
    },
    MoveCagePoint {
        sources: BTreeSet<NodeId>,
        index: usize,
        position: Vec3,
    },
    Circle {
        center: Vec3,
        normal: Vec3,
        radius: f64,
    },
}

impl Draw {
    pub fn preserves_selection(&self) -> bool {
        matches!(self, Self::Translation { copy: true, .. })
    }

    pub fn sources(&self) -> Option<&BTreeSet<NodeId>> {
        match self {
            Self::Translation { sources, .. }
            | Self::Rotation { sources, .. }
            | Self::Scale { sources, .. }
            | Self::ScaleAlongAxis { sources, .. }
            | Self::Mirror { sources, .. }
            | Self::SetCoordinates { sources, .. }
            | Self::RadialDimension { sources, .. }
            | Self::MeasuredDimension { sources, .. }
            | Self::MeasurementLeader { sources, .. }
            | Self::CurveAngle { sources, .. }
            | Self::MoveControlPoint { sources, .. }
            | Self::MoveCagePoint { sources, .. } => Some(sources),
            _ => None,
        }
    }

    pub fn command(self) -> String {
        use std::fmt::Write as _;
        match self {
            Self::Point(p) => format!("Point {} {} {}", p.x, p.y, p.z),
            Self::MoveControlPoint {
                index, position, ..
            } => {
                let Vec3 { x, y, z } = position;
                format!("SetControlPoint {} {x} {y} {z}", index + 1)
            }
            Self::MoveCagePoint {
                index, position, ..
            } => {
                let Vec3 { x, y, z } = position;
                format!("CageEdit Point {} {x} {y} {z}", index + 1)
            }
            Self::Line(a, b) => format!("Line {} {} {} {} {} {}", a.x, a.y, a.z, b.x, b.y, b.z),
            Self::ClippingPlane {
                corners: [[x1, y1], [x2, y2]],
                offset,
            } => {
                format!("ClippingPlane {x1} {y1} {x2} {y2} Offset {offset}")
            }
            Self::AlignedDimension(dimension) => {
                let mut command = String::from("DimAligned");
                for Vec3 { x, y, z } in [dimension.start, dimension.end, dimension.placement] {
                    let _ = write!(command, " {x} {y} {z}");
                }
                command
            }
            Self::RadialDimension {
                location, diameter, ..
            } => {
                let command = if diameter { "DimDiameter" } else { "DimRadius" };
                let Vec3 { x, y, z } = location;
                format!("{command} {x} {y} {z}")
            }
            Self::OrdinateDimension(dimension) => {
                let Vec3 { x, y, z } = dimension.feature;
                let Vec3 {
                    x: lx,
                    y: ly,
                    z: lz,
                } = dimension.placement;
                let mode = if dimension.absolute_label {
                    "Absolute"
                } else {
                    "Signed"
                };
                format!(
                    "DimOrdinate {} {mode} {x} {y} {z} {lx} {ly} {lz}",
                    dimension.axis_name()
                )
            }
            Self::LinearDimension { points, axis } => {
                let mut command = format!("Dim {}", axis.name());
                for Vec3 { x, y, z } in points {
                    let _ = write!(command, " {x} {y} {z}");
                }
                command
            }
            Self::RotatedDimension { points, degrees } => {
                let mut command = format!("DimRotated {degrees}");
                for Vec3 { x, y, z } in points {
                    let _ = write!(command, " {x} {y} {z}");
                }
                command
            }
            Self::LinearDimensionSeries {
                points,
                axis,
                sequence,
            } => {
                let mut command = format!("Dim {} {}", sequence.option(), axis.name());
                for Vec3 { x, y, z } in points {
                    let _ = write!(command, " {x} {y} {z}");
                }
                command
            }
            Self::AngularDimension(points) => {
                let mut command = String::from("DimAngle Points");
                for Vec3 { x, y, z } in points {
                    let _ = write!(command, " {x} {y} {z}");
                }
                command
            }
            Self::PlanarText {
                origin: Vec3 { x, y, z },
                height,
                text,
                output,
            } => match output {
                TextOutput::Solid(thickness) => {
                    format!("TextObject Solid {height} {thickness} {x} {y} {z} | {text}")
                }
                _ => format!("{} {height} {x} {y} {z} | {text}", output.command()),
            },
            Self::MeasuredDimension {
                origin: Vec3 { x, y, z },
                measurement,
                height,
                ..
            } => {
                format!("{} Text {height} {x} {y} {z}", measurement.command())
            }
            Self::MeasurementLeader {
                points,
                measurement,
                ..
            } => {
                let mut command = String::from(measurement.leader_command());
                for Vec3 { x, y, z } in points {
                    let _ = write!(command, " {x} {y} {z}");
                }
                command
            }
            Self::Leader { points, text } => {
                let mut command = String::from("Leader");
                for Vec3 { x, y, z } in points {
                    let _ = write!(command, " {x} {y} {z}");
                }
                let _ = write!(command, " | {text}");
                command
            }
            Self::CurveAngle {
                placement: Vec3 { x, y, z },
                ..
            } => format!("DimAngle {x} {y} {z}"),
            Self::RevisionCloud { points, options } => {
                let mut command = format!("RevCloud Points Angle {}", options.angle);
                if options.closed {
                    command.push_str(" Close");
                }
                if options.flipped {
                    command.push_str(" Flip");
                }
                for point in points {
                    let _ = write!(command, " {} {} {}", point.x, point.y, point.z);
                }
                command
            }
            Self::Polyline(ref points, closed) | Self::InterpolatedCurve(ref points, closed) => {
                let mut command = String::from(match self {
                    Self::Polyline(..) => "Polyline",
                    _ => "InterpCrv",
                });
                if closed {
                    command.push_str(" closed");
                }
                for p in points {
                    let _ = write!(command, " {} {} {}", p.x, p.y, p.z);
                }
                command
            }
            Self::Translation {
                displacement, copy, ..
            } => {
                let command = if copy { "Copy" } else { "Move" };
                let Vec3 { x, y, z } = displacement;
                format!("{command} {x} {y} {z}")
            }
            Self::Rotation {
                center,
                normal,
                radians,
                copy,
                ..
            } => {
                let tip = center + normal;
                let copy_option = if copy { " copy" } else { "" };
                format!(
                    "Rotate3D {} {} {} {} {} {} {}{copy_option}",
                    center.x,
                    center.y,
                    center.z,
                    tip.x,
                    tip.y,
                    tip.z,
                    radians.to_degrees()
                )
            }
            Self::Scale {
                center,
                factor,
                copy,
                ..
            } => {
                let copy_option = if copy { " copy" } else { "" };
                format!(
                    "Scale {factor} {} {} {}{copy_option}",
                    center.x, center.y, center.z
                )
            }
            Self::ScaleAlongAxis {
                center,
                axis,
                factor,
                ..
            } => {
                let axis = ["x", "y", "z"][axis];
                format!(
                    "Scale1D {factor} {axis} {} {} {} CPlane",
                    center.x, center.y, center.z
                )
            }
            Self::Mirror {
                start,
                end,
                normal,
                copy,
                ..
            } => {
                let third = start + normal;
                let copy_option = if copy { " copy" } else { "" };
                format!(
                    "Mirror 3Point {} {} {} {} {} {} {} {} {}{copy_option}",
                    start.x, start.y, start.z, end.x, end.y, end.z, third.x, third.y, third.z
                )
            }
            Self::SetCoordinates {
                axes,
                coordinates,
                copy,
                ..
            } => {
                let mut command = format!("SetPt {}", axes.name());
                for (coordinate, set) in coordinates.into_iter().zip(axes.mask()) {
                    if set {
                        let _ = write!(command, " {coordinate}");
                    }
                }
                command.push_str(" CPlane");
                if copy {
                    command.push_str(" Copy");
                }
                command
            }
            Self::Circle {
                center,
                normal,
                radius,
            } => format!(
                "Circle {radius} {} {} {} {} {} {}",
                center.x, center.y, center.z, normal.x, normal.y, normal.z,
            ),
        }
    }
}

#[derive(Default)]
pub(super) struct Drawing {
    pub tool: Tool,
    pub clipping_planes: Vec<(Vec3, Vec3)>,
    one_shot_snap: Option<Snap>,
    snap_targets: Vec<SnapTarget>,
    curve_targets: Vec<SnapTarget>,
    mesh_edges: Vec<SnapTarget>,
    intersection_snaps: IntersectionSnaps,
    points: Vec<Vec3>,
    transform_sources: BTreeSet<NodeId>,
    transform_copy: bool,
    coordinate_axes: CoordinateAxes,
    curve_reference: Option<CurveDimensionReference>,
    dimension_axis: Option<DimensionAxis>,
    signed_ordinate_label: bool,
    dimension_rotation: Option<f64>,
    angle_source: Option<AngleSource>,
    leader_text: Option<Arc<str>>,
    planar_text: Option<(f64, Arc<str>, TextOutput)>,
    measurement_source: Option<(NodeId, MeasurementDimension)>,
    revision_cloud: RevisionCloudPointOptions,
}

struct CurveDimensionReference {
    source: NodeId,
    curve: Arc<Curve>,
    diameter: bool,
}

pub(crate) enum AngleSource {
    Arc(NodeId, Arc<Curve>),
    Lines([(NodeId, Arc<Curve>); 2]),
}

impl AngleSource {
    fn plane(&self) -> Option<Plane> {
        match self {
            Self::Arc(_, curve) => match curve.as_ref() {
                Curve::Arc { plane, .. } => Some(*plane),
                _ => None,
            },
            Self::Lines([(_, first), (_, second)]) => {
                AngularDimension::line_plane(first, second).ok()
            }
        }
    }

    pub(crate) fn dimension(&self, point: Vec3) -> Result<AngularDimension, &'static str> {
        match self {
            Self::Arc(_, curve) => AngularDimension::from_arc(curve, point),
            Self::Lines([(_, first), (_, second)]) => {
                AngularDimension::from_lines(first, second, point)
            }
        }
    }

    fn nodes(&self) -> BTreeSet<NodeId> {
        match self {
            Self::Arc(id, _) => BTreeSet::from([*id]),
            Self::Lines([(first, _), (second, _)]) => BTreeSet::from([*first, *second]),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum SnapPreview {
    Free,
    Snapped,
    Projected(Vec3),
}

impl Drawing {
    pub(super) fn prepare_planar_text(&mut self, height: f64, text: Arc<str>, output: TextOutput) {
        self.tool = if output == TextOutput::Annotation {
            Tool::PlanarText
        } else {
            Tool::TextObject
        };
        self.planar_text = Some((height, text, output));
    }

    pub(super) fn prepare_measurement_dimension(
        &mut self,
        source: NodeId,
        height: f64,
        text: Arc<str>,
        measurement: MeasurementDimension,
    ) {
        self.prepare_planar_text(height, text, TextOutput::Annotation);
        self.measurement_source = Some((source, measurement));
    }

    pub(super) fn prepare_measurement_leader(
        &mut self,
        source: NodeId,
        text: Arc<str>,
        measurement: MeasurementDimension,
    ) {
        self.prepare_leader(text);
        self.measurement_source = Some((source, measurement));
    }

    pub(super) fn prepare_revision_cloud(&mut self, options: RevisionCloudPointOptions) {
        self.tool = Tool::RevisionCloud;
        self.revision_cloud = options;
    }

    pub(super) fn prepare_leader(&mut self, text: Arc<str>) {
        self.tool = Tool::Leader;
        self.leader_text = Some(text);
    }

    pub(super) fn prepare_angular_dimension(&mut self, source: Option<AngleSource>) {
        self.tool = Tool::AngularDimension;
        self.angle_source = source;
    }

    pub(super) fn prepare_ordinate_dimension(
        &mut self,
        axis: Option<DimensionAxis>,
        absolute: bool,
    ) {
        self.tool = Tool::OrdinateDimension;
        self.dimension_axis = axis;
        self.signed_ordinate_label = !absolute;
    }

    pub(super) fn prepare_linear_dimension(
        &mut self,
        axis: Option<DimensionAxis>,
        sequence: Option<DimensionSequence>,
    ) {
        self.tool = match sequence {
            Some(DimensionSequence::Continue) => Tool::LinearDimensionChain,
            Some(DimensionSequence::Baseline) => Tool::LinearDimensionBaseline,
            None => Tool::LinearDimension,
        };
        self.dimension_axis = axis;
    }

    pub(super) fn prepare_rotated_dimension(&mut self, degrees: Option<f64>) {
        self.tool = Tool::RotatedDimension;
        self.dimension_rotation = degrees;
    }

    pub(super) fn prepare_radial_dimension(
        &mut self,
        source: NodeId,
        curve: Arc<Curve>,
        diameter: bool,
    ) {
        self.tool = Tool::RadialDimension;
        self.curve_reference = Some(CurveDimensionReference {
            source,
            curve,
            diameter,
        });
    }

    pub fn tool_selector(
        &mut self,
        ui: &mut egui::Ui,
        items: &[SceneItem],
        selection: &BTreeSet<NodeId>,
        editable: bool,
        plane: Plane,
        settings: DrawingSettings,
    ) {
        if !editable
            && (self.tool.transforms_objects()
                || matches!(
                    self.tool,
                    Tool::AlignedDimension
                        | Tool::LinearDimension
                        | Tool::RotatedDimension
                        | Tool::LinearDimensionChain
                        | Tool::LinearDimensionBaseline
                        | Tool::OrdinateDimension
                        | Tool::RadialDimension
                        | Tool::AngularDimension
                        | Tool::Leader
                        | Tool::PlanarText
                        | Tool::RevisionCloud
                        | Tool::TextObject
                ))
        {
            self.cancel();
        }
        let can_transform = editable && items.iter().any(|item| selection.contains(&item.node));
        let previous_tool = self.tool;
        let previous_override = self.one_shot_snap;
        let selected = match self.tool {
            Tool::Select => "Select",
            Tool::Point => "Point",
            Tool::Line => "Line",
            Tool::Polyline => "Polyline",
            Tool::RevisionCloud => "RevCloud",
            Tool::Rectangle => "Rectangle",
            Tool::ClippingPlane => "Clipping Plane",
            Tool::Circle => "Circle",
            Tool::InterpCrv => "InterpCrv",
            Tool::AlignedDimension => "DimAligned",
            Tool::LinearDimension => "Dim",
            Tool::RotatedDimension => "DimRotated",
            Tool::LinearDimensionChain => "Dim Continue",
            Tool::LinearDimensionBaseline => "Dim Baseline",
            Tool::OrdinateDimension => "DimOrdinate",
            Tool::RadialDimension
                if self
                    .curve_reference
                    .as_ref()
                    .is_some_and(|reference| reference.diameter) =>
            {
                "DimDiameter"
            }
            Tool::RadialDimension => "DimRadius",
            Tool::AngularDimension => "DimAngle",
            Tool::Leader => self
                .measurement_source
                .map_or("Leader", |(_, kind)| kind.leader_command()),
            Tool::PlanarText => self
                .measurement_source
                .map_or("Text", |(_, kind)| kind.command()),
            Tool::TextObject => "TextObject",
            Tool::Move => "Move",
            Tool::Copy => "Copy",
            Tool::Rotate => "Rotate",
            Tool::Scale => "Scale",
            Tool::Mirror => "Mirror",
            Tool::SetPoint => "SetPt",
        };
        egui::ComboBox::from_id_salt("viewport_tool")
            .selected_text(selected)
            .height(280.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.tool, Tool::Select, "Select");
                ui.selectable_value(&mut self.tool, Tool::Point, "Point");
                ui.selectable_value(&mut self.tool, Tool::Line, "Line");
                ui.selectable_value(&mut self.tool, Tool::Polyline, "Polyline");
                ui.selectable_value(&mut self.tool, Tool::RevisionCloud, "RevCloud");
                ui.selectable_value(&mut self.tool, Tool::Rectangle, "Rectangle");
                ui.selectable_value(&mut self.tool, Tool::ClippingPlane, "Clipping Plane");
                ui.selectable_value(&mut self.tool, Tool::Circle, "Circle");
                ui.selectable_value(&mut self.tool, Tool::InterpCrv, "InterpCrv");
                ui.add_enabled_ui(editable, |ui| {
                    ui.selectable_value(&mut self.tool, Tool::LinearDimension, "Dim");
                    ui.selectable_value(&mut self.tool, Tool::RotatedDimension, "DimRotated");
                    ui.selectable_value(&mut self.tool, Tool::LinearDimensionChain, "Dim Continue");
                    ui.selectable_value(
                        &mut self.tool,
                        Tool::LinearDimensionBaseline,
                        "Dim Baseline",
                    );
                    ui.selectable_value(&mut self.tool, Tool::AlignedDimension, "DimAligned");
                    ui.selectable_value(&mut self.tool, Tool::OrdinateDimension, "DimOrdinate");
                });
                ui.add_enabled_ui(can_transform, |ui| {
                    ui.selectable_value(&mut self.tool, Tool::Move, "Move");
                    ui.selectable_value(&mut self.tool, Tool::Copy, "Copy");
                    ui.selectable_value(&mut self.tool, Tool::Rotate, "Rotate");
                    ui.selectable_value(&mut self.tool, Tool::Scale, "Scale");
                    ui.selectable_value(&mut self.tool, Tool::Mirror, "Mirror");
                    ui.selectable_value(&mut self.tool, Tool::SetPoint, "SetPt");
                });
            })
            .response
            .on_hover_text("Viewport tool");
        if self.tool != previous_tool {
            self.one_shot_snap = None;
            self.points.clear();
            self.transform_sources.clear();
            self.curve_reference = None;
            self.dimension_axis = None;
            self.signed_ordinate_label = false;
            self.dimension_rotation = None;
            self.angle_source = None;
            self.leader_text = None;
            self.planar_text = None;
            self.measurement_source = None;
            self.revision_cloud = RevisionCloudPointOptions::default();
            if self.tool.transforms_objects() {
                self.transform_sources.extend(
                    items
                        .iter()
                        .map(|item| item.node)
                        .filter(|node| selection.contains(node)),
                );
            }
            if self.tool == Tool::Select {
                self.snap_targets.clear();
                self.curve_targets.clear();
                self.mesh_edges.clear();
                self.intersection_snaps = IntersectionSnaps::default();
            } else if previous_tool == Tool::Select || previous_override.is_some() {
                // Initialise snapping even when the compact View menu is closed.
                self.refresh_snaps(items, plane, settings);
            }
        }
    }

    pub fn tool_options(
        &mut self,
        ui: &mut egui::Ui,
        items: &[SceneItem],
        plane: Plane,
        settings: &mut DrawingSettings,
        compact: bool,
    ) {
        if self.tool != Tool::Select {
            let previous_modes = settings.snap_modes;
            let previous_locked = settings.snap_to_locked;
            let effective_modes = self.effective_snap_modes(*settings);
            let mut modes = effective_modes.active();
            let first = modes.next().unwrap_or_default();
            let override_label;
            let selected = if settings.object_snaps_disabled
                && effective_modes.active().any(|mode| mode != Snap::Grid)
            {
                "Object snaps suspended"
            } else if let Some(mode) = self.one_shot_snap {
                override_label = format!("Next pick · {}", mode.label());
                &override_label
            } else if modes.next().is_some() {
                "Multiple snaps"
            } else {
                first.description()
            };
            let snap_options = |ui: &mut egui::Ui| {
                if ui
                    .selectable_label(settings.snap_modes.is_empty(), "Off")
                    .clicked()
                {
                    settings.snap_modes = Default::default();
                }
                for mode in Snap::MODES {
                    let mut enabled = settings.snap_modes.contains(mode);
                    let response = ui.checkbox(&mut enabled, mode.label());
                    if response.changed() {
                        settings.snap_modes.set(mode, enabled);
                    }
                    match mode {
                        Snap::Endpoints => response.on_hover_text(
                            "Snap to points, segment ends, polyline corners, and closed curve seams",
                        ),
                        Snap::Perpendicular => response.on_hover_text(
                            "Snap the next pick perpendicular to a curve from the previous point",
                        ),
                        Snap::Tangent => response.on_hover_text(
                            "Snap the next pick tangent to a smooth curve from the previous point",
                        ),
                        _ => response,
                    };
                }
                ui.separator();
                ui.checkbox(&mut settings.project_object_snaps, "Project to CPlane")
                    .on_hover_text("Place object snaps on the active construction plane");
                ui.checkbox(&mut settings.object_snaps_disabled, "Suspend object snaps")
                    .on_hover_text(
                        "Keep the chosen object snaps. Hold Alt to reverse temporarily.",
                    );
                ui.checkbox(&mut settings.snap_to_locked, "Snap to locked objects")
                    .on_hover_text("Use locked geometry as a drawing reference");
            };
            if compact {
                egui::CollapsingHeader::new(format!("Snaps · {selected}"))
                    .id_salt("viewport_snap")
                    .show(ui, snap_options);
            } else {
                egui::ComboBox::from_id_salt("viewport_snap")
                    .selected_text(selected)
                    .height(280.0)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show_ui(ui, snap_options);
            }
            if settings.snap_modes != previous_modes || settings.snap_to_locked != previous_locked {
                self.refresh_snaps(items, plane, *settings);
            }
        }
        if self.tool == Tool::SetPoint {
            let axes_label = self.coordinate_axes.name().to_ascii_uppercase();
            let axes_options = |ui: &mut egui::Ui| {
                for axes in CoordinateAxes::ALL {
                    ui.selectable_value(
                        &mut self.coordinate_axes,
                        axes,
                        axes.name().to_ascii_uppercase(),
                    );
                }
            };
            if compact {
                egui::CollapsingHeader::new(format!("Align · {axes_label}"))
                    .id_salt("viewport_set_point_axes")
                    .show(ui, axes_options);
            } else {
                egui::ComboBox::from_id_salt("viewport_set_point_axes")
                    .selected_text(axes_label)
                    .show_ui(ui, axes_options)
                    .response
                    .on_hover_text("Coordinates to align in the active construction plane");
            }
        }
        if self.tool.picks_reference_points() || self.tool == Tool::SetPoint {
            ui.checkbox(&mut self.transform_copy, "Copy")
                .on_hover_text("Keep the original objects");
        }
    }

    fn effective_snap_modes(&self, settings: DrawingSettings) -> snapping::SnapModes {
        if let Some(mode) = self.one_shot_snap {
            let mut active = snapping::SnapModes::default();
            active.set(mode, true);
            active
        } else {
            settings.snap_modes
        }
    }

    pub fn set_one_shot_snap(
        &mut self,
        mode: Option<Snap>,
        items: &[SceneItem],
        plane: Plane,
        settings: DrawingSettings,
    ) {
        if self.one_shot_snap != mode {
            self.one_shot_snap = mode;
            self.refresh_snaps(items, plane, settings);
        }
    }

    pub fn refresh_snaps(&mut self, items: &[SceneItem], plane: Plane, settings: DrawingSettings) {
        if self.tool == Tool::Select {
            return;
        }
        let modes = self.effective_snap_modes(settings);
        let unlocked;
        let items = if settings.snap_to_locked || !modes.active().any(|mode| mode != Snap::Grid) {
            items
        } else {
            unlocked = items
                .iter()
                .filter(|item| !item.locked)
                .cloned()
                .collect::<Vec<_>>();
            &unlocked
        };
        self.snap_targets = modes
            .active()
            .filter(|mode| {
                matches!(
                    mode,
                    Snap::Endpoints
                        | Snap::Midpoints
                        | Snap::Centers
                        | Snap::Quadrants
                        | Snap::Vertices
                )
            })
            .flat_map(|mode| snapping::targets(mode, items, plane))
            .collect();
        self.curve_targets = if [Snap::NearCurves, Snap::Perpendicular, Snap::Tangent]
            .into_iter()
            .any(|mode| modes.contains(mode))
        {
            snapping::targets(Snap::NearCurves, items, plane)
        } else {
            Vec::new()
        };
        self.mesh_edges = if modes.contains(Snap::MeshEdges) {
            snapping::targets(Snap::MeshEdges, items, plane)
        } else {
            Vec::new()
        };
        if modes.contains(Snap::Intersections) {
            self.intersection_snaps.refresh(items);
        } else {
            self.intersection_snaps = IntersectionSnaps::default();
        }
    }

    pub fn intersection_search_pending(&self, settings: DrawingSettings) -> bool {
        !settings.object_snaps_disabled
            && self
                .effective_snap_modes(settings)
                .contains(Snap::Intersections)
            && self.intersection_snaps.pending()
    }

    pub fn hint(&self) -> &'static str {
        match (self.tool, self.points.is_empty()) {
            (Tool::Point, _) => "Click a point · Esc cancel",
            (Tool::Leader, true) => "Click the leader arrow point · Esc cancel",
            (Tool::PlanarText | Tool::TextObject, _) => "Click the text origin · Esc cancel",
            (Tool::Leader, false) => "Click leader vertices · Enter finish · Esc cancel",
            (Tool::Line, true) => "Click the line start · Esc cancel",
            (Tool::Line, false) => "Click the line end · Esc cancel",
            (Tool::OrdinateDimension, true) => "Click the measured point · Esc cancel",
            (Tool::OrdinateDimension, false) => "Click the label position · Esc cancel",
            (Tool::RotatedDimension, true) if self.dimension_rotation.is_none() => {
                "Click the dimension direction start · Esc cancel"
            }
            (Tool::RotatedDimension, false) if self.dimension_rotation.is_none() => {
                "Click the dimension direction end · Esc cancel"
            }
            (
                Tool::AlignedDimension
                | Tool::LinearDimension
                | Tool::RotatedDimension
                | Tool::LinearDimensionChain
                | Tool::LinearDimensionBaseline,
                true,
            ) => "Click the first measured point · Esc cancel",
            (
                Tool::AlignedDimension
                | Tool::LinearDimension
                | Tool::RotatedDimension
                | Tool::LinearDimensionChain
                | Tool::LinearDimensionBaseline,
                false,
            ) if self.points.len() == 1 => "Click the second measured point · Esc cancel",
            (Tool::LinearDimensionChain | Tool::LinearDimensionBaseline, false)
                if self.points.len() >= 3 =>
            {
                "Click more measured points · Enter finish · Esc cancel"
            }
            (
                Tool::AlignedDimension
                | Tool::LinearDimension
                | Tool::RotatedDimension
                | Tool::LinearDimensionChain
                | Tool::LinearDimensionBaseline,
                false,
            ) => "Click where the dimension line belongs · Esc cancel",
            (Tool::RadialDimension, _) => "Click where the dimension label belongs · Esc cancel",
            (Tool::AngularDimension, _)
                if self.angle_source.is_some() || self.points.len() == 3 =>
            {
                "Click where the dimension arc belongs · Esc cancel"
            }
            (Tool::AngularDimension, true) => "Click the angle apex · Esc cancel",
            (Tool::AngularDimension, false) if self.points.len() == 1 => {
                "Click the first ray point · Esc cancel"
            }
            (Tool::AngularDimension, false) => "Click the second ray point · Esc cancel",
            (Tool::Rectangle | Tool::ClippingPlane, true) => "Click the first corner · Esc cancel",
            (Tool::Rectangle | Tool::ClippingPlane, false) => {
                "Click the opposite corner · Esc cancel"
            }
            (Tool::Circle, true) => "Click the center · Esc cancel",
            (Tool::Circle, false) => "Click to set the radius · Esc cancel",
            (Tool::RevisionCloud, true) => "Click the first cloud point · Esc cancel",
            (Tool::RevisionCloud, false) => {
                "Click cloud points · Enter finish · click first point to close · Esc cancel"
            }
            (Tool::Polyline, true) => "Click the first vertex · Esc cancel",
            (Tool::Polyline, false) => {
                "Click vertices · Enter finish · click first vertex to close · Esc cancel"
            }
            (Tool::InterpCrv, true) => "Click the first fit point · Esc cancel",
            (Tool::InterpCrv, false) => {
                "Click fit points · Enter finish · click first point to close · Esc cancel"
            }
            (Tool::Move | Tool::Copy, true) => {
                "Click the base point · Enter use selection center · Esc cancel"
            }
            (Tool::Move, false) => "Click the destination · Esc cancel",
            (Tool::Copy, false) => "Click destinations · Enter finish · Esc cancel",
            (Tool::Rotate, true) => {
                "Click the rotation center · Enter use selection center · Esc cancel"
            }
            (Tool::Rotate, false) if self.points.len() == 1 => {
                "Click the starting direction · Esc cancel"
            }
            (Tool::Rotate, false) => "Click the ending direction · Esc cancel",
            (Tool::Scale, true) => {
                "Click the scale center · Enter use selection center · Esc cancel"
            }
            (Tool::Scale, false) if self.points.len() == 1 => {
                "Click a point to set the original size · Esc cancel"
            }
            (Tool::Scale, false) => "Click a point to set the new size · Esc cancel",
            (Tool::Mirror, true) => "Click the mirror line start · Esc cancel",
            (Tool::Mirror, false) => "Click the mirror line end · Esc cancel",
            (Tool::SetPoint, _) => "Click or snap to match the chosen coordinates · Esc cancel",
            (Tool::Select, _) => "",
        }
    }

    pub fn cancel(&mut self) {
        self.tool = Tool::Select;
        self.one_shot_snap = None;
        self.points.clear();
        self.snap_targets.clear();
        self.intersection_snaps = IntersectionSnaps::default();
        self.transform_sources.clear();
        self.curve_reference = None;
        self.dimension_axis = None;
        self.signed_ordinate_label = false;
        self.dimension_rotation = None;
        self.angle_source = None;
        self.leader_text = None;
        self.planar_text = None;
        self.measurement_source = None;
        self.revision_cloud = RevisionCloudPointOptions::default();
    }

    pub fn accept_transform(&mut self, scene: &[SceneItem]) -> Result<(), &'static str> {
        if !self.points.is_empty() {
            if self.tool == Tool::Copy {
                self.cancel();
            }
            return Ok(());
        }
        let bounds = selection_bounds(scene, &self.transform_sources);
        if bounds.is_empty() || !bounds.center().is_finite() {
            return Err("The selected objects have no usable center. Click a base point.");
        }
        self.points.push(bounds.center());
        Ok(())
    }

    pub fn finish_sequence(&mut self) -> Option<Draw> {
        if let Some(sequence) = self.tool.dimension_sequence() {
            if self.points.len() < 3 {
                return None;
            }
            let axis = self.dimension_axis?;
            let points = std::mem::take(&mut self.points);
            self.cancel();
            return Some(Draw::LinearDimensionSeries {
                points,
                axis,
                sequence,
            });
        }
        let close_cloud = self.tool == Tool::RevisionCloud && self.revision_cloud.closed;
        let minimum = if close_cloud { 3 } else { 2 };
        if !self.tool.accepts_point_sequence() || self.points.len() < minimum {
            return None;
        }
        Some(self.take_sequence(close_cloud))
    }

    fn take_sequence(&mut self, closed: bool) -> Draw {
        let points = std::mem::take(&mut self.points);
        let tool = self.tool;
        let leader_text = self.leader_text.take();
        let measurement_source = self.measurement_source;
        let mut cloud_options = self.revision_cloud;
        self.cancel();
        if let Some((source, measurement)) = measurement_source {
            return Draw::MeasurementLeader {
                sources: BTreeSet::from([source]),
                measurement,
                points,
            };
        }
        match tool {
            Tool::InterpCrv => Draw::InterpolatedCurve(points, closed),
            Tool::RevisionCloud => {
                cloud_options.closed |= closed;
                Draw::RevisionCloud {
                    points,
                    options: cloud_options,
                }
            }
            Tool::Leader => Draw::Leader {
                points,
                text: leader_text.unwrap_or_else(|| Arc::from("Note")),
            },
            _ => Draw::Polyline(points, closed),
        }
    }

    pub fn place(&mut self, point: Vec3, plane: &Plane) -> Result<Option<Draw>, &'static str> {
        let first = self.points.first().copied();
        let action = match (self.tool, first) {
            (Tool::Select, _) => return Ok(None),
            (Tool::AngularDimension, _) => {
                if let Some(reference) = &self.angle_source {
                    reference.dimension(point)?;
                    Draw::CurveAngle {
                        sources: reference.nodes(),
                        placement: point,
                    }
                } else if let [apex, first, second] = self.points.as_slice() {
                    AngularDimension::new(*apex, *first, *second, point)?;
                    Draw::AngularDimension([*apex, *first, *second, point])
                } else {
                    if first.is_some_and(|apex| point.distance(apex) <= 1e-9) {
                        return Err("Pick a ray point away from the angle apex.");
                    }
                    if let [apex, first] = self.points.as_slice() {
                        let previous = (*first - *apex).normalized();
                        let next = (point - *apex).normalized();
                        if previous.dot(next) > 0.0 && previous.cross(next).length() <= 1e-10 {
                            return Err("Pick a second ray forming a nonzero angle.");
                        }
                    }
                    self.points.push(point);
                    return Ok(None);
                }
            }
            (Tool::RadialDimension, _) => {
                let reference = self
                    .curve_reference
                    .as_ref()
                    .ok_or("Select a circle or arc to dimension.")?;
                RadialDimension::new(&reference.curve, point, reference.diameter)?;
                Draw::RadialDimension {
                    sources: BTreeSet::from([reference.source]),
                    location: point,
                    diameter: reference.diameter,
                }
            }
            (Tool::Point, _) => Draw::Point(point),
            (Tool::PlanarText | Tool::TextObject, _) => {
                let (height, text, output) = self
                    .planar_text
                    .as_ref()
                    .ok_or("Enter the annotation text.")?;
                if let Some((source, measurement)) = self.measurement_source {
                    Draw::MeasuredDimension {
                        sources: BTreeSet::from([source]),
                        measurement,
                        origin: point,
                        height: *height,
                    }
                } else {
                    Draw::PlanarText {
                        origin: point,
                        height: *height,
                        text: Arc::clone(text),
                        output: *output,
                    }
                }
            }
            (Tool::SetPoint, _) => Draw::SetCoordinates {
                sources: self.transform_sources.clone(),
                axes: self.coordinate_axes,
                coordinates: plane_coordinates(point, plane),
                copy: self.transform_copy,
            },
            (Tool::RotatedDimension, _) if self.dimension_rotation.is_none() => {
                if let Some(start) = first {
                    let direction = point - start;
                    let (x, y) = (direction.dot(plane.x_axis), direction.dot(plane.y_axis));
                    if x.hypot(y) <= 1e-9 {
                        return Err("Pick two distinct points along the construction plane.");
                    }
                    self.dimension_rotation = Some(y.atan2(x).to_degrees().rem_euclid(360.0));
                    self.points.clear();
                } else {
                    self.points.push(point);
                }
                return Ok(None);
            }
            (_, None) => {
                self.points.push(point);
                return Ok(None);
            }
            (Tool::Line, Some(start)) => {
                if point.distance(start) < 1e-9 {
                    return Err("Choose a different line endpoint.");
                }
                Draw::Line(start, point)
            }
            (Tool::OrdinateDimension, Some(feature)) => {
                let axis = self.dimension_axis.unwrap_or_else(|| {
                    OrdinateDimension::axis_for_placement(*plane, feature, point)
                });
                let ordinate = OrdinateDimension::new(*plane, axis, feature, point)?
                    .with_absolute_label(!self.signed_ordinate_label);
                Draw::OrdinateDimension(ordinate)
            }
            (tool @ (Tool::LinearDimensionChain | Tool::LinearDimensionBaseline), Some(start))
                if self.points.len() >= 3 =>
            {
                let end = self.points[1];
                let placement = self.points[2];
                let previous = self.points[3..].last().copied().unwrap_or(end);
                let axis = self.linear_axis(start, end, placement, *plane);
                let sequence = tool
                    .dimension_sequence()
                    .ok_or("Choose a dimension sequence.")?;
                sequence
                    .layout([start, end, placement], *plane, axis)
                    .dimension(previous, point, self.points.len() - 2)?;
                self.points.push(point);
                return Ok(None);
            }
            (
                Tool::AlignedDimension
                | Tool::LinearDimension
                | Tool::RotatedDimension
                | Tool::LinearDimensionChain
                | Tool::LinearDimensionBaseline,
                Some(start),
            ) => {
                let Some(&end) = self.points.get(1) else {
                    if point.distance(start) <= 1e-9 {
                        return Err("Choose a different second measured point.");
                    }
                    self.points.push(point);
                    return Ok(None);
                };
                if self.tool == Tool::AlignedDimension {
                    Draw::AlignedDimension(AlignedDimension::new(start, end, point)?)
                } else if let Some(degrees) = self.dimension_rotation {
                    rotated_dimension(start, end, point, *plane, degrees)?;
                    Draw::RotatedDimension {
                        points: [start, end, point],
                        degrees,
                    }
                } else {
                    let axis = self.linear_axis(start, end, point, *plane);
                    AlignedDimension::in_plane(start, end, point, *plane, axis)?;
                    if self.tool.dimension_sequence().is_some() {
                        self.dimension_axis = Some(axis);
                        self.points.push(point);
                        return Ok(None);
                    }
                    Draw::LinearDimension {
                        points: [start, end, point],
                        axis,
                    }
                }
            }
            (Tool::Move | Tool::Copy, Some(start)) => {
                let displacement = point - start;
                if !displacement.is_finite() || displacement.length() < 1e-9 {
                    return Err("Choose a different destination.");
                }
                let copy = self.tool == Tool::Copy;
                let action = Draw::Translation {
                    sources: self.transform_sources.clone(),
                    displacement,
                    copy,
                };
                if copy {
                    return Ok(Some(action));
                }
                action
            }
            (Tool::Rotate, Some(center)) => {
                let normal = plane.normal();
                let endpoint = planar_offset(center, point, normal);
                if !endpoint.is_finite() || endpoint.length() < 1e-9 {
                    return Err("Choose a direction away from the rotation center.");
                }
                let Some(&reference) = self.points.get(1) else {
                    self.points.push(point);
                    return Ok(None);
                };
                let initial = planar_offset(center, reference, normal);
                let radians = rotation_angle(initial, endpoint, normal);
                if !radians.is_finite() || radians.abs() < 1e-9 {
                    return Err("Choose an ending direction that changes the angle.");
                }
                Draw::Rotation {
                    sources: self.transform_sources.clone(),
                    center,
                    normal,
                    radians,
                    copy: self.transform_copy,
                }
            }
            (Tool::Scale, Some(center)) => {
                let distance = center.distance(point);
                if !distance.is_finite() || distance < 1e-9 {
                    return Err("Choose a point away from the scale center.");
                }
                let Some(&reference) = self.points.get(1) else {
                    self.points.push(point);
                    return Ok(None);
                };
                let factor = distance / center.distance(reference);
                if !factor.is_finite() || factor > 1e9 {
                    return Err("Choose a new size within 1,000,000,000 times the original.");
                }
                Draw::Scale {
                    sources: self.transform_sources.clone(),
                    center,
                    factor,
                    copy: self.transform_copy,
                }
            }
            (Tool::Mirror, Some(start)) => {
                let normal = plane.normal();
                let direction = planar_offset(start, point, normal);
                if !direction.is_finite() || direction.length() < 1e-9 {
                    return Err("Choose a different endpoint for the mirror line.");
                }
                Draw::Mirror {
                    sources: self.transform_sources.clone(),
                    start,
                    end: start + direction,
                    normal,
                    copy: self.transform_copy,
                }
            }
            (Tool::Polyline | Tool::InterpCrv | Tool::RevisionCloud, Some(start)) => {
                if self.points.len() >= 3 && point.distance(start) < 1e-9 {
                    return Ok(Some(self.take_sequence(true)));
                }
                if self
                    .points
                    .last()
                    .is_some_and(|last| last.distance(point) < 1e-9)
                {
                    return Err(match self.tool {
                        Tool::Polyline => "Choose a different polyline vertex.",
                        Tool::RevisionCloud => "Choose a different revision cloud point.",
                        _ => "Choose a different fit point.",
                    });
                }
                if self.points.len() == MAX_PROFILE_POINTS {
                    return Err(match self.tool {
                        Tool::Polyline => "Press Enter to finish this 100-point polyline.",
                        Tool::RevisionCloud => {
                            "Press Enter to finish this 100-point revision cloud."
                        }
                        _ => "Press Enter to finish this 100-point curve.",
                    });
                }
                self.points.push(point);
                return Ok(None);
            }
            (Tool::Leader, Some(_)) => {
                if self.points.len() == MAX_LEADER_POINTS {
                    return Err("Press Enter to finish this 32-point leader.");
                }
                if self
                    .points
                    .last()
                    .is_some_and(|last| last.distance(point) <= 1e-9)
                {
                    return Err("Choose a different leader point.");
                }
                self.points.push(point);
                return Ok(None);
            }
            (Tool::Rectangle, Some(start)) => {
                let corners = rectangle(start, point, plane)
                    .ok_or("Choose an opposite corner with nonzero width and height.")?;
                Draw::Polyline(corners.to_vec(), true)
            }
            (Tool::ClippingPlane, Some(start)) => {
                rectangle(start, point, plane)
                    .ok_or("Choose an opposite corner with nonzero width and height.")?;
                let [x1, y1, offset] = plane_coordinates(start, plane);
                let [x2, y2, _] = plane_coordinates(point, plane);
                Draw::ClippingPlane {
                    corners: [[x1, y1], [x2, y2]],
                    offset,
                }
            }
            (Tool::Circle, Some(center)) => {
                let normal = plane.normal();
                let radius = circle_radius(center, point, normal);
                if radius < 1e-9 {
                    return Err("Choose a radius greater than zero.");
                }
                Draw::Circle {
                    center,
                    normal,
                    radius,
                }
            }
        };
        self.cancel();
        Ok(Some(action))
    }

    fn linear_axis(&self, start: Vec3, end: Vec3, placement: Vec3, plane: Plane) -> DimensionAxis {
        self.dimension_axis
            .unwrap_or_else(|| DimensionAxis::for_placement(start, end, placement, plane))
    }

    pub fn candidate(
        &mut self,
        plane: &Plane,
        project: &ViewportProjection,
        pointer: egui::Pos2,
        ortho: bool,
        settings: DrawingSettings,
    ) -> Option<(Vec3, SnapPreview)> {
        if matches!(
            self.tool,
            Tool::Polyline | Tool::InterpCrv | Tool::RevisionCloud
        ) && self.points.len() >= 3
        {
            let first = self.points[0];
            if project
                .point(first)
                .is_some_and(|screen| screen.distance(pointer) <= SNAP_DISTANCE)
            {
                self.intersection_snaps.clear_search();
                return Some((first, SnapPreview::Snapped));
            }
        }
        let planar_reference = self.points.last().copied().filter(|_| settings.planar);
        let picking_plane = planar_reference.map_or(*plane, |last| {
            let normal = plane.normal();
            Plane {
                origin: plane.origin + normal * (last - plane.origin).dot(normal),
                ..*plane
            }
        });
        let picking_plane = self
            .curve_reference
            .as_ref()
            .map_or(picking_plane, |reference| match reference.curve.as_ref() {
                Curve::Circle { plane, .. } | Curve::Arc { plane, .. } => *plane,
                _ => picking_plane,
            });
        let picking_plane = match (self.tool, self.points.as_slice()) {
            (Tool::AngularDimension, [apex, first, second]) => {
                Plane::from_points(*apex, *first, *second).unwrap_or(picking_plane)
            }
            _ => picking_plane,
        };
        let picking_plane = self
            .angle_source
            .as_ref()
            .and_then(AngleSource::plane)
            .unwrap_or(picking_plane);
        let plane = &picking_plane;
        let snap = self.closest_object_snap(project, pointer, settings);
        if let Some(point) = snap {
            if settings.project_object_snaps {
                let [u, v, _] = plane_coordinates(point, plane);
                return Some((plane.point_at(u, v), SnapPreview::Projected(point)));
            }
            return Some((point, SnapPreview::Snapped));
        }
        if self.intersection_search_pending(settings) {
            return None;
        }
        let mut point = point_on_grid(plane, project, pointer)?;
        let grid = self.effective_snap_modes(settings).contains(Snap::Grid);
        if grid {
            let local = point - plane.origin;
            let spacing = settings.snap_spacing;
            let u = (local.dot(plane.x_axis) / spacing).round() * spacing;
            let v = (local.dot(plane.y_axis) / spacing).round() * spacing;
            point = plane.point_at(u, v);
        }
        let anchor = if self.tool.picks_reference_points() {
            self.points.first()
        } else {
            self.points.last()
        };
        if let Some(&anchor) = anchor.filter(|_| ortho && self.tool.draws_segments()) {
            let anchor = if planar_reference.is_some() {
                let [u, v, _] = plane_coordinates(anchor, plane);
                plane.point_at(u, v)
            } else {
                anchor
            };
            let local = point - anchor;
            let u = local.dot(plane.x_axis);
            let v = local.dot(plane.y_axis);
            let direction = ortho_direction(u, v, settings.ortho_angle);
            point = anchor
                + (plane.x_axis * direction[0] + plane.y_axis * direction[1])
                    * (u * direction[0] + v * direction[1]);
        }
        Some((
            point,
            if grid {
                SnapPreview::Snapped
            } else {
                SnapPreview::Free
            },
        ))
    }

    fn closest_object_snap(
        &mut self,
        project: &ViewportProjection,
        pointer: egui::Pos2,
        settings: DrawingSettings,
    ) -> Option<Vec3> {
        if settings.object_snaps_disabled {
            return None;
        }
        let modes = self.effective_snap_modes(settings);
        let clipping = &self.clipping_planes;
        let mut closest = snapping::closest(project, &self.snap_targets, pointer, None, clipping);
        if modes.contains(Snap::Intersections) {
            snapping::keep_closer(
                &mut closest,
                self.intersection_snaps.closest(project, pointer, clipping),
            );
        }
        if let Some(&reference) = self.points.last() {
            for (mode, relation) in [
                (Snap::Perpendicular, snapping::CurveRelation::Perpendicular),
                (Snap::Tangent, snapping::CurveRelation::Tangent),
            ] {
                if modes.contains(mode) {
                    snapping::keep_closer(
                        &mut closest,
                        snapping::closest(
                            project,
                            &self.curve_targets,
                            pointer,
                            Some((relation, reference)),
                            clipping,
                        ),
                    );
                }
            }
        }
        if closest.is_none() && !self.intersection_search_pending(settings) {
            closest = snapping::closest(project, &self.mesh_edges, pointer, None, clipping);
            if modes.contains(Snap::NearCurves) {
                snapping::keep_closer(
                    &mut closest,
                    snapping::closest(project, &self.curve_targets, pointer, None, clipping),
                );
            }
        }
        closest.map(|candidate| candidate.point)
    }

    pub fn preview(
        &self,
        painter: &egui::Painter,
        project: &ViewportProjection,
        candidate: (Vec3, SnapPreview),
        plane: &Plane,
    ) {
        let (point, snap) = candidate;
        let Some(screen) = project.point(point) else {
            return;
        };
        let color = if snap != SnapPreview::Free {
            egui::Color32::from_rgb(107, 220, 171)
        } else {
            egui::Color32::from_rgb(226, 231, 239)
        };
        let stroke = egui::Stroke::new(1.4, color);
        if let SnapPreview::Projected(source) = snap {
            if let Some(source) = project.point(source) {
                painter.line_segment(
                    [source, screen],
                    egui::Stroke::new(1.0, egui::Color32::WHITE),
                );
            }
            painter.text(
                screen + egui::vec2(10.0, 8.0),
                egui::Align2::LEFT_TOP,
                "Projected snap",
                egui::FontId::proportional(11.0),
                color,
            );
        }
        if self.tool == Tool::SetPoint {
            let coordinates = plane_coordinates(point, plane);
            let label = ["X", "Y", "Z"]
                .into_iter()
                .zip(coordinates)
                .zip(self.coordinate_axes.mask())
                .filter(|(_, set)| *set)
                .map(|((axis, value), _)| format!("{axis} {value:.3}"))
                .collect::<Vec<_>>()
                .join("  ");
            painter.text(
                screen + egui::vec2(10.0, -10.0),
                egui::Align2::LEFT_BOTTOM,
                label,
                egui::FontId::proportional(13.0),
                color,
            );
        }
        let start = self.points.first().copied();
        if let Some(source) = &self.angle_source {
            if let Ok(dimension) = source.dimension(point) {
                annotation::paint_angular_dimension(dimension, project, painter, color);
            }
        }
        match (self.tool, &self.curve_reference, self.points.as_slice()) {
            (Tool::RadialDimension, Some(reference), _) => {
                if let Ok(dimension) =
                    RadialDimension::new(&reference.curve, point, reference.diameter)
                {
                    annotation::paint_radial_dimension(dimension, project, painter, color);
                }
            }
            (Tool::AngularDimension, None, [apex, first, second]) => {
                if let Ok(dimension) = AngularDimension::new(*apex, *first, *second, point) {
                    annotation::paint_angular_dimension(dimension, project, painter, color);
                }
            }
            _ => {}
        }
        if let (Tool::OrdinateDimension, [feature]) = (self.tool, self.points.as_slice()) {
            let axis = self
                .dimension_axis
                .unwrap_or_else(|| OrdinateDimension::axis_for_placement(*plane, *feature, point));
            if let Ok(dimension) = OrdinateDimension::new(*plane, axis, *feature, point) {
                let dimension = dimension.with_absolute_label(!self.signed_ordinate_label);
                annotation::paint_ordinate_dimension(dimension, project, painter, color);
                painter.text(
                    screen + egui::vec2(8.0, -8.0),
                    egui::Align2::LEFT_BOTTOM,
                    format!(
                        "{} {:.3}",
                        dimension.axis_name(),
                        dimension.label_coordinate()
                    ),
                    egui::FontId::proportional(13.0),
                    color,
                );
            }
        }
        if let (
            Tool::AlignedDimension
            | Tool::LinearDimension
            | Tool::RotatedDimension
            | Tool::LinearDimensionChain
            | Tool::LinearDimensionBaseline,
            [start, end],
        ) = (self.tool, self.points.as_slice())
        {
            let dimension = if self.tool == Tool::AlignedDimension {
                AlignedDimension::new(*start, *end, point)
            } else if let Some(degrees) = self.dimension_rotation {
                rotated_dimension(*start, *end, point, *plane, degrees)
            } else {
                let axis = self.linear_axis(*start, *end, point, *plane);
                AlignedDimension::in_plane(*start, *end, point, *plane, axis)
            };
            if let Ok(dimension) = dimension {
                annotation::paint_dimension(dimension, project, painter, color);
            }
        }
        if let (Some(sequence), [start, end, placement, rest @ ..], Some(axis)) = (
            self.tool.dimension_sequence(),
            self.points.as_slice(),
            self.dimension_axis,
        ) {
            let series = sequence.layout([*start, *end, *placement], *plane, axis);
            let measured = [*start, *end].into_iter().chain(rest.iter().copied());
            for (index, (first, second)) in measured
                .clone()
                .zip(measured.skip(1).chain([point]))
                .enumerate()
            {
                if let Ok(dimension) = series.dimension(first, second, index) {
                    annotation::paint_dimension(dimension, project, painter, color);
                }
            }
        }
        if let Some((height, text, output)) = self.planar_text.as_ref() {
            if let Ok(annotation) = mantis_graph::PlanarText::new(
                point,
                plane.x_axis * *height,
                plane.y_axis * *height,
                text,
            )
            .and_then(|annotation| annotation.with_baseline(*output != TextOutput::Annotation))
            {
                annotation::paint_planar_text(&annotation, project, painter, color);
            }
        }
        let points: Vec<Vec3> = match (self.tool, start) {
            (Tool::AngularDimension, Some(apex)) if self.points.len() == 1 => vec![apex, point],
            (Tool::AngularDimension, Some(apex)) if self.points.len() == 2 => {
                vec![self.points[1], apex, point]
            }
            (
                Tool::AlignedDimension
                | Tool::LinearDimension
                | Tool::RotatedDimension
                | Tool::LinearDimensionChain
                | Tool::LinearDimensionBaseline,
                Some(start),
            ) if self.points.len() == 1 => {
                vec![start, point]
            }
            (Tool::Mirror, Some(start)) => {
                vec![start, start + planar_offset(start, point, plane.normal())]
            }
            (Tool::Scale, Some(center)) => {
                if let Some(&reference) = self.points.get(1) {
                    let factor = center.distance(point) / center.distance(reference);
                    painter.text(
                        screen + egui::vec2(10.0, -10.0),
                        egui::Align2::LEFT_BOTTOM,
                        format!("{factor:.3}×"),
                        egui::FontId::proportional(13.0),
                        color,
                    );
                    vec![reference, center, point]
                } else {
                    vec![center, point]
                }
            }
            (Tool::Rotate, Some(center)) => {
                let normal = plane.normal();
                let endpoint = planar_offset(center, point, normal);
                if let Some(&reference) = self.points.get(1) {
                    let reference = planar_offset(center, reference, normal);
                    let angle = rotation_angle(reference, endpoint, normal);
                    if let Some(label_position) = project.point(center + endpoint) {
                        painter.text(
                            label_position + egui::vec2(10.0, -10.0),
                            egui::Align2::LEFT_BOTTOM,
                            format!("{:.1}°", angle.to_degrees()),
                            egui::FontId::proportional(13.0),
                            color,
                        );
                    }
                    std::iter::once(center)
                        .chain((0..=24).map(|i| {
                            center
                                + Mat4::rotation_axis(
                                    Vec3::ZERO,
                                    normal,
                                    angle * f64::from(i) / 24.0,
                                )
                                .transform_vector(reference)
                        }))
                        .chain([center])
                        .collect()
                } else {
                    vec![center, center + endpoint]
                }
            }
            (Tool::Rectangle | Tool::ClippingPlane, Some(first)) => rectangle(first, point, plane)
                .map(|corners| corners.into_iter().chain([first]).collect())
                .unwrap_or_default(),
            (Tool::Circle, Some(center)) => {
                let radius = circle_radius(center, point, plane.normal());
                let plane = Plane {
                    origin: center,
                    ..*plane
                };
                (0..=48)
                    .map(|i| {
                        let t = std::f64::consts::TAU * i as f64 / 48.0;
                        plane.point_at(radius * t.cos(), radius * t.sin())
                    })
                    .collect()
            }
            (Tool::InterpCrv, Some(first)) => {
                let mut fit_points = self.points.clone();
                let closed = fit_points.len() >= 3 && point == first;
                if !closed
                    && fit_points.len() < MAX_PROFILE_POINTS
                    && fit_points.last() != Some(&point)
                {
                    fit_points.push(point);
                }
                let segments = (fit_points.len() * 8).clamp(24, 128);
                match Curve::interpolate(&fit_points, 3, closed, KnotSpacing::Chord) {
                    Ok(curve) => (0..=segments)
                        .map(|i| curve.point_at(i as f64 / segments as f64))
                        .collect(),
                    Err(_) => fit_points,
                }
            }
            _ => self.points.iter().copied().chain([point]).collect(),
        };
        for pair in points.windows(2) {
            if let (Some(a), Some(b)) = (project.point(pair[0]), project.point(pair[1])) {
                painter.line_segment([a, b], stroke);
            }
        }
        if let Some(start) = start.and_then(|start| project.point(start)) {
            painter.circle_filled(start, 2.5, color);
        }
        if snap != SnapPreview::Free {
            painter.rect_stroke(
                egui::Rect::from_center_size(screen, egui::Vec2::splat(9.0)),
                egui::CornerRadius::ZERO,
                stroke,
                egui::StrokeKind::Middle,
            );
        } else {
            painter.line_segment(
                [screen - egui::vec2(5.0, 0.0), screen + egui::vec2(5.0, 0.0)],
                stroke,
            );
            painter.line_segment(
                [screen - egui::vec2(0.0, 5.0), screen + egui::vec2(0.0, 5.0)],
                stroke,
            );
        }
    }
}

fn ortho_direction(u: f64, v: f64, degrees: f64) -> [f64; 2] {
    if degrees == 90.0 {
        return if u.abs() >= v.abs() {
            [1.0, 0.0]
        } else {
            [0.0, 1.0]
        };
    }
    let step = degrees.to_radians();
    let turn = std::f64::consts::TAU;
    let angle = v.atan2(u).rem_euclid(turn);
    let floor = (angle / step).floor() * step;
    let ceiling = (floor + step).min(turn);
    let nearest = if angle - floor <= ceiling - angle {
        floor
    } else {
        ceiling
    };
    let (sin, cos) = nearest.rem_euclid(turn).sin_cos();
    [cos, sin]
}

fn rectangle(start: Vec3, opposite: Vec3, plane: &Plane) -> Option<[Vec3; 4]> {
    let plane = Plane {
        origin: start,
        ..*plane
    };
    let delta = opposite - start;
    let width = delta.dot(plane.x_axis);
    let height = delta.dot(plane.y_axis);
    if width.abs() < 1e-9 || height.abs() < 1e-9 {
        return None;
    }
    Some([
        start,
        plane.point_at(width, 0.0),
        plane.point_at(width, height),
        plane.point_at(0.0, height),
    ])
}

fn rotated_dimension(
    start: Vec3,
    end: Vec3,
    placement: Vec3,
    plane: Plane,
    degrees: f64,
) -> Result<AlignedDimension, &'static str> {
    let rotated = plane.rotated_about(plane.origin, plane.normal(), degrees.to_radians());
    AlignedDimension::in_plane(start, end, placement, rotated, DimensionAxis::Horizontal)
}

fn circle_radius(center: Vec3, point: Vec3, normal: Vec3) -> f64 {
    planar_offset(center, point, normal).length()
}

fn planar_offset(center: Vec3, point: Vec3, normal: Vec3) -> Vec3 {
    let delta = point - center;
    delta - normal * delta.dot(normal)
}

fn rotation_angle(start: Vec3, end: Vec3, normal: Vec3) -> f64 {
    let start = start.normalized();
    let end = end.normalized();
    normal.dot(start.cross(end)).atan2(start.dot(end))
}

fn point_on_grid(plane: &Plane, project: &ViewportProjection, pointer: egui::Pos2) -> Option<Vec3> {
    let (origin, direction) = project.ray(pointer);
    let normal = plane.normal();
    let divisor = direction.dot(normal);
    if divisor.abs() < 1e-9 {
        return None;
    }
    let distance = (plane.origin - origin).dot(normal) / divisor;
    let hit = origin + direction * distance;
    let point = hit - normal * (hit - plane.origin).dot(normal);
    project.point(point)?;
    (distance > 0.0).then_some(point)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::{construction_plane::default_plane, Camera, CameraView, SceneGeom};

    fn snap_settings(mode: Snap) -> DrawingSettings {
        let mut settings = DrawingSettings::default();
        settings.snap_modes.set(mode, true);
        settings
    }

    #[test]
    fn viewport_rotated_dimension_picks_its_direction_before_the_measured_points() {
        let plane = Plane::world_xy();
        let mut drawing = Drawing::default();
        drawing.prepare_rotated_dimension(None);
        assert_eq!(drawing.place(Vec3::ZERO, &plane).unwrap(), None);
        assert!(drawing.place(Vec3::Z, &plane).is_err());
        assert_eq!(drawing.place(Vec3::Y, &plane).unwrap(), None);
        let measured_end = Vec3::new(4.0, 5.0, 0.0);
        assert_eq!(drawing.place(Vec3::ZERO, &plane).unwrap(), None);
        assert_eq!(drawing.place(measured_end, &plane).unwrap(), None);
        let line_point = Vec3::new(-2.0, 3.0, 0.0);
        let dimension = drawing.place(line_point, &plane).unwrap().unwrap();
        assert_eq!(
            dimension,
            Draw::RotatedDimension {
                points: [Vec3::ZERO, measured_end, line_point],
                degrees: 90.0,
            }
        );
        assert_eq!(dimension.command(), "DimRotated 90 0 0 0 4 5 0 -2 3 0");
        assert_eq!(drawing.tool, Tool::Select);
    }

    #[test]
    fn viewport_continued_dimensions_need_a_line_before_finishing() {
        let plane = Plane::world_xy();
        let mut drawing = Drawing::default();
        drawing.prepare_linear_dimension(
            Some(DimensionAxis::Horizontal),
            Some(DimensionSequence::Continue),
        );
        let first = Vec3::ZERO;
        let second = Vec3::X * 3.0;
        let line = Vec3::Y * 2.0;
        let last = Vec3::X * 8.0 + Vec3::Y;

        assert_eq!(drawing.finish_sequence(), None);
        assert_eq!(drawing.place(first, &plane).unwrap(), None);
        assert_eq!(drawing.place(second, &plane).unwrap(), None);
        assert_eq!(drawing.finish_sequence(), None);
        assert_eq!(drawing.place(line, &plane).unwrap(), None);
        assert!(drawing.place(second + Vec3::Y, &plane).is_err());
        assert_eq!(drawing.place(last, &plane).unwrap(), None);
        let chain = drawing.finish_sequence().unwrap();
        assert_eq!(
            chain,
            Draw::LinearDimensionSeries {
                points: vec![first, second, line, last],
                axis: DimensionAxis::Horizontal,
                sequence: DimensionSequence::Continue,
            }
        );
        assert_eq!(
            chain.command(),
            "Dim Continue Horizontal 0 0 0 3 0 0 0 2 0 8 1 0"
        );
        assert_eq!(drawing.tool, Tool::Select);
    }

    #[test]
    fn viewport_polyline_finishes_open_or_closes_at_first_point() {
        let mut drawing = Drawing {
            tool: Tool::Polyline,
            ..Drawing::default()
        };
        assert_eq!(drawing.finish_sequence(), None);
        assert_eq!(drawing.place(Vec3::ZERO, &Plane::world_xy()).unwrap(), None);
        assert_eq!(drawing.place(Vec3::X, &Plane::world_xy()).unwrap(), None);
        assert_eq!(
            drawing.finish_sequence(),
            Some(Draw::Polyline(vec![Vec3::ZERO, Vec3::X], false))
        );
        drawing.tool = Tool::Polyline;
        for p in [Vec3::ZERO, Vec3::X, Vec3::Y] {
            assert_eq!(drawing.place(p, &Plane::world_xy()).unwrap(), None);
        }
        assert_eq!(
            drawing.place(Vec3::ZERO, &Plane::world_xy()).unwrap(),
            Some(Draw::Polyline(vec![Vec3::ZERO, Vec3::X, Vec3::Y], true))
        );
    }

    #[test]
    fn viewport_interpolation_emits_open_and_closed_fit_point_recipes() {
        for closed in [false, true] {
            let mut drawing = Drawing {
                tool: Tool::InterpCrv,
                ..Drawing::default()
            };
            let points = [Vec3::ZERO, Vec3::X, Vec3::Y];
            for point in points {
                assert_eq!(drawing.place(point, &Plane::world_xy()).unwrap(), None);
            }
            let result = if closed {
                drawing.place(points[0], &Plane::world_xy()).unwrap()
            } else {
                drawing.finish_sequence()
            };
            let result = result.unwrap();
            assert_eq!(result, Draw::InterpolatedCurve(points.to_vec(), closed));
            assert_eq!(
                result.command(),
                if closed {
                    "InterpCrv closed 0 0 0 1 0 0 0 1 0"
                } else {
                    "InterpCrv 0 0 0 1 0 0 0 1 0"
                }
            );
            assert_eq!(drawing.tool, Tool::Select);
        }
    }

    #[test]
    fn viewport_profiles_use_the_selected_plane() {
        let origin = Vec3::new(1.0, 2.0, 3.0);
        let opposite = Vec3::new(4.0, 7.0, 5.0);
        let corners = rectangle(origin, opposite, &default_plane(CameraView::Front)).unwrap();
        assert_eq!(corners[0], origin);
        assert_eq!(corners[2], Vec3::new(4.0, 2.0, 5.0));
        assert!(corners.iter().all(|point| point.y == origin.y));
        assert!((circle_radius(origin, opposite, Vec3::Y) - 13.0_f64.sqrt()).abs() < 1e-12);
    }

    #[test]
    fn viewport_move_uses_the_source_center_and_clears_after_placement() {
        let sources = BTreeSet::from([NodeId(1), NodeId(2)]);
        let mut drawing = Drawing {
            tool: Tool::Move,
            transform_sources: sources.clone(),
            ..Drawing::default()
        };
        let scene = [
            SceneItem {
                locked: false,
                node: NodeId(1),
                geom: SceneGeom::Point(Vec3::ZERO),
            },
            SceneItem {
                locked: false,
                node: NodeId(2),
                geom: SceneGeom::Point(Vec3::new(2.0, 4.0, 0.0)),
            },
            SceneItem {
                locked: false,
                node: NodeId(3),
                geom: SceneGeom::Point(Vec3::new(50.0, 50.0, 0.0)),
            },
        ];
        drawing.accept_transform(&scene).unwrap();
        assert_eq!(drawing.points, [Vec3::new(1.0, 2.0, 0.0)]);
        let action = drawing
            .place(Vec3::new(4.0, 1.0, 0.0), &Plane::world_xy())
            .unwrap()
            .unwrap();
        assert_eq!(action.sources(), Some(&sources));
        assert!(!action.preserves_selection());
        assert_eq!(action.command(), "Move 3 -1 0");
        assert_eq!(drawing.tool, Tool::Select);
    }

    #[test]
    fn viewport_copy_reuses_the_original_base_and_sources_until_enter() {
        let sources = BTreeSet::from([NodeId(4)]);
        let mut drawing = Drawing {
            tool: Tool::Copy,
            transform_sources: sources.clone(),
            ..Drawing::default()
        };
        let plane = Plane::world_xy();
        assert_eq!(drawing.place(Vec3::X, &plane).unwrap(), None);
        assert!(drawing.place(Vec3::X, &plane).is_err());
        for (point, command) in [
            (Vec3::new(3.0, 0.0, 0.0), "Copy 2 0 0"),
            (Vec3::new(1.0, 5.0, 0.0), "Copy 0 5 0"),
        ] {
            let action = drawing.place(point, &plane).unwrap().unwrap();
            assert_eq!(action.sources(), Some(&sources));
            assert!(action.preserves_selection());
            assert_eq!(action.command(), command);
        }
        drawing.accept_transform(&[]).unwrap();
        assert_eq!(drawing.tool, Tool::Select);
    }

    #[test]
    fn viewport_rotate_uses_the_active_plane_normal_and_builds_a_copy() {
        let sources = BTreeSet::from([NodeId(4)]);
        let center = Vec3::new(3.0, 4.0, 5.0);
        let plane = Plane {
            origin: center,
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let mut drawing = Drawing {
            tool: Tool::Rotate,
            transform_sources: sources.clone(),
            transform_copy: true,
            ..Default::default()
        };
        assert_eq!(drawing.place(center, &plane).unwrap(), None);
        assert!(drawing.place(center + Vec3::X, &plane).is_err());
        assert_eq!(
            drawing.place(center + Vec3::Y + Vec3::X, &plane).unwrap(),
            None
        );
        assert!(drawing.place(center + Vec3::Y * 2.0, &plane).is_err());
        let action = drawing.place(center + Vec3::Z, &plane).unwrap().unwrap();
        assert_eq!(action.sources(), Some(&sources));
        assert_eq!(action.command(), "Rotate3D 3 4 5 4 4 5 90 copy");
        assert_eq!(drawing.tool, Tool::Select);
    }

    #[test]
    fn viewport_scale_uses_the_ratio_of_reference_distances() {
        let sources = BTreeSet::from([NodeId(4)]);
        let center = Vec3::new(3.0, 4.0, 5.0);
        let mut drawing = Drawing {
            tool: Tool::Scale,
            transform_sources: sources.clone(),
            transform_copy: true,
            ..Default::default()
        };
        let plane = Plane::world_xy();
        assert_eq!(drawing.place(center, &plane).unwrap(), None);
        assert!(drawing.place(center, &plane).is_err());
        assert_eq!(drawing.place(center + Vec3::X * 2.0, &plane).unwrap(), None);
        let action = drawing
            .place(center + Vec3::Z * 4.0, &plane)
            .unwrap()
            .unwrap();
        assert_eq!(action.sources(), Some(&sources));
        assert_eq!(action.command(), "Scale 2 3 4 5 copy");
        assert_eq!(drawing.tool, Tool::Select);
    }

    #[test]
    fn viewport_set_point_projects_the_reference_into_the_working_axes() {
        let sources = BTreeSet::from([NodeId(17)]);
        let mut drawing = Drawing {
            tool: Tool::SetPoint,
            coordinate_axes: CoordinateAxes::Xz,
            transform_sources: sources.clone(),
            transform_copy: true,
            ..Default::default()
        };
        let plane = Plane {
            origin: Vec3::new(7.0, 8.0, 9.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let point = plane.point_at_3(-1.0, 4.0, 3.0);
        let action = drawing.place(point, &plane).unwrap().unwrap();
        assert_eq!(action.sources(), Some(&sources));
        assert_eq!(action.command(), "SetPt xz -1 3 CPlane Copy");
        assert_eq!(drawing.tool, Tool::Select);
    }

    #[test]
    fn viewport_mirror_uses_a_plane_perpendicular_to_the_construction_plane() {
        let sources = BTreeSet::from([NodeId(4)]);
        let start = Vec3::new(3.0, 4.0, 5.0);
        let plane = Plane {
            origin: start,
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let mut drawing = Drawing {
            tool: Tool::Mirror,
            transform_sources: sources.clone(),
            transform_copy: true,
            ..Default::default()
        };
        assert_eq!(drawing.place(start, &plane).unwrap(), None);
        assert!(drawing.place(start + Vec3::X, &plane).is_err());
        let action = drawing
            .place(start + Vec3::X + Vec3::Y, &plane)
            .unwrap()
            .unwrap();
        assert_eq!(action.sources(), Some(&sources));
        assert_eq!(action.command(), "Mirror 3Point 3 4 5 3 5 5 4 4 5 copy");
        assert_eq!(drawing.tool, Tool::Select);
    }

    #[test]
    fn viewport_line_waits_for_two_distinct_points_and_resets() {
        let mut drawing = Drawing {
            tool: Tool::Line,
            ..Drawing::default()
        };
        assert_eq!(drawing.place(Vec3::X, &Plane::world_xy()).unwrap(), None);
        assert!(drawing.place(Vec3::X, &Plane::world_xy()).is_err());
        assert_eq!(
            drawing.place(Vec3::Y, &Plane::world_xy()).unwrap(),
            Some(Draw::Line(Vec3::X, Vec3::Y))
        );
        assert_eq!(drawing.tool, Tool::Select);
        assert!(drawing.points.is_empty());
    }

    #[test]
    fn viewport_grid_and_endpoint_snaps_return_world_points() {
        let camera = Camera {
            view: CameraView::Front,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let plane = default_plane(camera.view);
        let point = Vec3::new(1.2, -2.0, 2.8);
        let pointer = project.point(point).unwrap();
        let other = Vec3::new(-3.0, -1.0, 2.0);
        let items = [
            SceneItem {
                locked: true,
                node: NodeId(1),
                geom: SceneGeom::Point(point),
            },
            SceneItem {
                locked: false,
                node: NodeId(2),
                geom: SceneGeom::Point(other),
            },
        ];
        let mut drawing = Drawing {
            tool: Tool::Point,
            ..Drawing::default()
        };
        let mut settings = snap_settings(Snap::Endpoints);
        settings.snap_to_locked = false;
        drawing.refresh_snaps(&items, plane, settings);
        let (_, snap) = drawing
            .candidate(&plane, &project, pointer, false, settings)
            .unwrap();
        assert_eq!(snap, SnapPreview::Free);
        let other_pointer = project.point(other).unwrap();
        assert_eq!(
            drawing.candidate(&plane, &project, other_pointer, false, settings),
            Some((other, SnapPreview::Snapped))
        );
        settings.snap_to_locked = true;
        drawing.refresh_snaps(&items, plane, settings);
        assert_eq!(
            drawing.candidate(&plane, &project, pointer, false, settings),
            Some((point, SnapPreview::Snapped))
        );
        let suspended = DrawingSettings {
            object_snaps_disabled: true,
            ..settings
        };
        let (unsnapped, snap) = drawing
            .candidate(&plane, &project, pointer, false, suspended)
            .unwrap();
        assert_eq!(snap, SnapPreview::Free);
        assert!(unsnapped.distance(Vec3::new(point.x, 0.0, point.z)) < 1e-6);
        assert!(settings.snap_modes.contains(Snap::Endpoints));
        assert_eq!(
            drawing.candidate(&plane, &project, pointer, false, settings),
            Some((point, SnapPreview::Snapped))
        );
        let grid = DrawingSettings {
            object_snaps_disabled: true,
            ..snap_settings(Snap::Grid)
        };
        drawing.refresh_snaps(&items, plane, grid);
        assert_eq!(
            drawing.candidate(&plane, &project, pointer, false, grid),
            Some((Vec3::new(1.0, 0.0, 3.0), SnapPreview::Snapped))
        );
        let (free, snapped) = drawing
            .candidate(&plane, &project, pointer, false, DrawingSettings::default())
            .unwrap();
        assert_eq!(snapped, SnapPreview::Free);
        assert!(free.distance(Vec3::new(point.x, 0.0, point.z)) < 1e-6);
    }

    #[test]
    fn object_snap_modes_round_trip_and_use_precise_targets_before_near_and_grid() {
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let plane = Plane::world_xy();
        let point = Vec3::new(-3.0, 1.0, 2.0);
        let midpoint = Vec3::new(2.0, 0.0, 3.0);
        let items = [
            SceneItem {
                locked: false,
                node: NodeId(1),
                geom: SceneGeom::Point(point),
            },
            SceneItem {
                locked: false,
                node: NodeId(2),
                geom: SceneGeom::Curve(std::sync::Arc::new(mantis_kernel::Curve::Line {
                    a: Vec3::new(0.0, 0.0, 3.0),
                    b: Vec3::new(4.0, 0.0, 3.0),
                })),
            },
        ];
        let legacy: DrawingSettings = serde_json::from_str("{}").unwrap();
        assert!(legacy.snap_modes.is_empty());
        let mut settings = legacy;
        for mode in [
            Snap::Grid,
            Snap::Endpoints,
            Snap::Midpoints,
            Snap::NearCurves,
        ] {
            settings.snap_modes.set(mode, true);
        }
        let saved = serde_json::to_value(settings).unwrap();
        assert_eq!(
            saved["snap_modes"],
            serde_json::json!(["grid", "endpoints", "midpoints", "near_curves"])
        );
        let mut settings: DrawingSettings = serde_json::from_value(saved).unwrap();
        let mut drawing = Drawing {
            tool: Tool::Point,
            ..Drawing::default()
        };
        drawing.refresh_snaps(&items, plane, settings);
        let shift = egui::vec2(4.0, 3.0);
        for target in [point, midpoint] {
            let pointer = project.point(target).unwrap() + shift;
            assert_eq!(
                drawing.candidate(&plane, &project, pointer, false, settings),
                Some((target, SnapPreview::Snapped))
            );
        }
        settings.snap_modes.set(Snap::Midpoints, false);
        drawing.refresh_snaps(&items, plane, settings);
        let pointer = project.point(midpoint).unwrap() + shift;
        let (near, preview) = drawing
            .candidate(&plane, &project, pointer, false, settings)
            .unwrap();
        assert_eq!(preview, SnapPreview::Snapped);
        assert!(near.x > midpoint.x && near.z == 3.0);
        assert!(settings.snap_modes.contains(Snap::Endpoints));
        let pointer = project.point(Vec3::new(-2.7, -2.8, 0.0)).unwrap();
        assert_eq!(
            drawing.candidate(&plane, &project, pointer, false, settings),
            Some((Vec3::new(-3.0, -3.0, 0.0), SnapPreview::Snapped))
        );
    }

    #[test]
    fn one_shot_snap_overrides_only_the_next_point() {
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let plane = Plane::world_xy();
        let start = Vec3::new(-4.0, 0.0, 3.0);
        let end = Vec3::new(4.0, 0.0, 3.0);
        let midpoint = (start + end) * 0.5;
        let items = [SceneItem {
            locked: false,
            node: NodeId(1),
            geom: SceneGeom::Curve(std::sync::Arc::new(mantis_kernel::Curve::Line {
                a: start,
                b: end,
            })),
        }];
        let settings = snap_settings(Snap::Endpoints);
        let mut drawing = Drawing {
            tool: Tool::Line,
            ..Drawing::default()
        };
        drawing.set_one_shot_snap(Some(Snap::Midpoints), &items, plane, settings);
        let pointer = project.point(start).unwrap();
        assert_eq!(
            drawing.candidate(&plane, &project, pointer, false, settings),
            Some((midpoint, SnapPreview::Snapped))
        );
        let pointer = project.point(midpoint).unwrap() + egui::vec2(4.0, 3.0);
        assert_eq!(
            drawing.candidate(&plane, &project, pointer, false, settings),
            Some((midpoint, SnapPreview::Snapped))
        );
        assert_eq!(drawing.place(midpoint, &plane), Ok(None));
        drawing.set_one_shot_snap(None, &items, plane, settings);
        let pointer = project.point(start).unwrap() + egui::vec2(4.0, 3.0);
        assert_eq!(
            drawing.candidate(&plane, &project, pointer, false, settings),
            Some((start, SnapPreview::Snapped))
        );
        assert_eq!(
            drawing.place(start, &plane),
            Ok(Some(Draw::Line(midpoint, start)))
        );
        assert!(settings.snap_modes.contains(Snap::Endpoints));
        assert!(!settings.snap_modes.contains(Snap::Midpoints));
    }

    #[test]
    fn perpendicular_drawing_snap_requires_a_previous_pick() {
        let plane = Plane::world_xy();
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let foot = Vec3::new(1.0, 0.0, 3.0);
        let pointer = project.point(foot).unwrap() + egui::vec2(4.0, -4.0);
        let items = [SceneItem {
            locked: false,
            node: NodeId(1),
            geom: SceneGeom::Curve(std::sync::Arc::new(mantis_kernel::Curve::Line {
                a: Vec3::new(-3.0, 0.0, 3.0),
                b: Vec3::new(3.0, 0.0, 3.0),
            })),
        }];
        let mut drawing = Drawing {
            tool: Tool::Line,
            ..Drawing::default()
        };
        let settings = snap_settings(Snap::Perpendicular);
        drawing.refresh_snaps(&items, plane, settings);
        let (_, preview) = drawing
            .candidate(&plane, &project, pointer, false, settings)
            .unwrap();
        assert_eq!(preview, SnapPreview::Free);
        drawing.place(Vec3::new(1.0, 4.0, 0.0), &plane).unwrap();
        assert_eq!(
            drawing.candidate(&plane, &project, pointer, false, settings),
            Some((foot, SnapPreview::Snapped))
        );
        let settings = DrawingSettings {
            project_object_snaps: true,
            ..settings
        };
        assert_eq!(
            drawing.candidate(&plane, &project, pointer, false, settings),
            Some((Vec3::X, SnapPreview::Projected(foot)))
        );
    }

    #[test]
    fn projected_snap_tracks_the_source_and_places_on_the_tilted_plane() {
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let plane = Plane::from_points(
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(0.0, 1.0, 2.0),
        )
        .unwrap();
        let source = Vec3::new(2.0, 0.0, 5.0);
        let point_on_plane = Vec3::new(2.0, 2.0, 3.0);
        let pointer = project.point(source).unwrap() + egui::vec2(3.0, 1.0);
        let mut drawing = Drawing {
            tool: Tool::Point,
            ..Drawing::default()
        };
        let settings = DrawingSettings {
            project_object_snaps: true,
            ..snap_settings(Snap::Endpoints)
        };
        drawing.refresh_snaps(
            &[SceneItem {
                locked: false,
                node: NodeId(9),
                geom: SceneGeom::Point(source),
            }],
            plane,
            settings,
        );
        let (point, snap) = drawing
            .candidate(&plane, &project, pointer, false, settings)
            .unwrap();
        assert_eq!(snap, SnapPreview::Projected(source));
        assert!(point.distance(point_on_plane) < 1e-12);
        let (_, snap) = drawing
            .candidate(
                &plane,
                &project,
                project.point(point_on_plane).unwrap(),
                false,
                settings,
            )
            .unwrap();
        assert_eq!(snap, SnapPreview::Free);
    }

    #[test]
    fn planar_picks_use_the_previous_elevation_and_can_be_overridden_by_object_snaps() {
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let plane = Plane::from_points(
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(0.0, 1.0, 2.0),
        )
        .unwrap();
        let first = plane.point_at_3(-1.0, 0.0, 3.0);
        let target = plane.point_at_3(3.0, 1.0, 3.0);
        let source = plane.point_at_3(-2.0, 2.0, 5.0);
        let mut drawing = Drawing {
            tool: Tool::Polyline,
            points: vec![first],
            ..Drawing::default()
        };
        let mut settings = DrawingSettings {
            planar: true,
            ..snap_settings(Snap::Endpoints)
        };
        drawing.refresh_snaps(
            &[SceneItem {
                locked: false,
                node: NodeId(7),
                geom: SceneGeom::Point(source),
            }],
            plane,
            settings,
        );
        let cursor = project.point(target).unwrap();
        let (point, snap) = drawing
            .candidate(&plane, &project, cursor, false, settings)
            .unwrap();
        assert_eq!(snap, SnapPreview::Free);
        assert!(point.distance(target) < 1e-6);
        let source_cursor = project.point(source).unwrap();
        assert_eq!(
            drawing.candidate(&plane, &project, source_cursor, false, settings),
            Some((source, SnapPreview::Snapped))
        );
        settings.project_object_snaps = true;
        let (point, snap) = drawing
            .candidate(&plane, &project, source_cursor, false, settings)
            .unwrap();
        assert_eq!(snap, SnapPreview::Projected(source));
        assert!(point.distance(plane.point_at_3(-2.0, 2.0, 3.0)) < 1e-12);
        drawing.place(source, &plane).unwrap();
        let (point, _) = drawing
            .candidate(&plane, &project, cursor, false, settings)
            .unwrap();
        assert!((plane_coordinates(point, &plane)[2] - 5.0).abs() < 1e-12);
    }

    #[test]
    fn grid_snap_uses_the_local_axes_and_origin_of_a_tilted_plane() {
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let plane = Plane {
            origin: Vec3::new(0.25, 0.5, 2.0),
            x_axis: Vec3::X,
            y_axis: Vec3::new(0.0, 1.0, 1.0).normalized(),
        };
        let point = plane.point_at(1.2, 2.8);
        let pointer = project.point(point).unwrap();
        let mut drawing = Drawing {
            tool: Tool::Point,
            ..Drawing::default()
        };
        assert_eq!(
            drawing.candidate(&plane, &project, pointer, false, snap_settings(Snap::Grid)),
            Some((plane.point_at(1.0, 3.0), SnapPreview::Snapped))
        );
    }

    #[test]
    fn drawing_settings_control_snap_spacing_and_angle_independently() {
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let plane = Plane::world_xy();
        let mut drawing = Drawing {
            tool: Tool::Line,
            ..Drawing::default()
        };
        let mut settings = DrawingSettings {
            grid_spacing: 2.0,
            snap_spacing: 0.25,
            ortho_angle: 30.0,
            show_grid: false,
            ..snap_settings(Snap::Grid)
        };
        let cursor = project.point(Vec3::new(0.64, 1.12, 0.0)).unwrap();
        assert_eq!(
            drawing.candidate(&plane, &project, cursor, false, settings),
            Some((Vec3::new(0.75, 1.0, 0.0), SnapPreview::Snapped))
        );
        drawing.points.push(Vec3::ZERO);
        settings.snap_modes.set(Snap::Grid, false);
        let cursor = project.point(Vec3::new(4.0, 2.0, 0.0)).unwrap();
        let (point, snapped) = drawing
            .candidate(&plane, &project, cursor, true, settings)
            .unwrap();
        assert_eq!(snapped, SnapPreview::Free);
        assert!((point.y.atan2(point.x).to_degrees() - 30.0).abs() < 1e-10);
        assert_eq!(ortho_direction(2.0, -0.1, 100.0), [1.0, 0.0]);
    }

    #[test]
    fn ortho_uses_the_latest_segment_endpoint_and_preserves_object_snaps() {
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let plane = Plane {
            origin: Vec3::new(0.25, 0.5, 2.0),
            x_axis: Vec3::X,
            y_axis: Vec3::new(0.0, 1.0, 1.0).normalized(),
        };
        let mut drawing = Drawing {
            tool: Tool::Polyline,
            points: vec![plane.origin, plane.point_at(1.0, 1.0)],
            ..Drawing::default()
        };
        let mut settings = snap_settings(Snap::Grid);
        let target = plane.point_at(4.0, 2.0);
        let pointer = project.point(target).unwrap();
        let (aligned, snapped) = drawing
            .candidate(&plane, &project, pointer, true, settings)
            .unwrap();
        assert_eq!(snapped, SnapPreview::Snapped);
        assert!(aligned.distance(plane.point_at(4.0, 1.0)) < 1e-12);
        assert_eq!(
            drawing.candidate(&plane, &project, pointer, false, settings),
            Some((target, SnapPreview::Snapped))
        );

        settings.snap_modes.set(Snap::Endpoints, true);
        drawing.refresh_snaps(
            &[SceneItem {
                locked: false,
                node: NodeId(9),
                geom: SceneGeom::Point(target),
            }],
            plane,
            settings,
        );
        assert_eq!(
            drawing.candidate(&plane, &project, pointer, true, settings),
            Some((target, SnapPreview::Snapped))
        );
    }
}
