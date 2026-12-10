//! Values flowing along wires, and node parameter values.

use mantis_kernel::{BBox, Curve, Mat4, Mesh, Plane, Vec3};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnnotationDotStyle {
    pub font_height: u16,
    pub font_face: String,
    pub secondary_text: String,
}

impl AnnotationDotStyle {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if !(1..=4096).contains(&self.font_height)
            || self.font_face.len() > 255
            || self.secondary_text.len() > 4096
            || self.font_face.contains('\0')
            || self.secondary_text.contains('\0')
        {
            return Err("Rhino dot font or secondary text exceeds its annotation limits.".into());
        }
        Ok(())
    }

    pub fn text_bytes(&self) -> usize {
        self.font_face.len() + self.secondary_text.len()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnnotationDot {
    pub anchor: Vec3,
    pub text: Arc<str>,
    pub style: Option<Arc<AnnotationDotStyle>>,
}

impl AnnotationDot {
    pub fn new(anchor: Vec3, text: &str) -> Result<Self, String> {
        if !anchor.is_finite() {
            return Err("An annotation dot needs a finite anchor point.".into());
        }
        let text = crate::annotations::annotation_text(text)
            .ok_or("Annotation dots need between 1 and 160 characters.")?;
        Ok(Self {
            anchor,
            text,
            style: None,
        })
    }

    pub fn approximate_bytes(&self) -> usize {
        24 + self.text.len()
            + self
                .style
                .as_ref()
                .map_or(0, |style| 2 + style.text_bytes())
    }

    pub fn with_text(&self, text: &str) -> Result<Self, String> {
        let mut edited = Self::new(self.anchor, text)?;
        edited.style.clone_from(&self.style);
        Ok(edited)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlignedDimension {
    pub start: Vec3,
    pub end: Vec3,
    pub placement: Vec3,
    extension_ends: [Vec3; 2],
    axis: Option<DimensionAxis>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DimensionAxis {
    Horizontal,
    Vertical,
}

impl DimensionAxis {
    pub fn name(self) -> &'static str {
        match self {
            Self::Horizontal => "Horizontal",
            Self::Vertical => "Vertical",
        }
    }

    pub fn for_placement(start: Vec3, end: Vec3, placement: Vec3, plane: Plane) -> Self {
        let midpoint = start + (end - start) * 0.5;
        let span = (end - start) * 0.5;
        let offset = placement - midpoint;
        let half_width = span.dot(plane.x_axis).abs();
        let half_height = span.dot(plane.y_axis).abs();
        let outside_x = offset.dot(plane.x_axis).abs() - half_width;
        let outside_y = offset.dot(plane.y_axis).abs() - half_height;
        if half_height <= 1e-9 || (half_width > 1e-9 && outside_y >= outside_x) {
            Self::Horizontal
        } else {
            Self::Vertical
        }
    }
}

impl AlignedDimension {
    pub fn new(start: Vec3, end: Vec3, placement: Vec3) -> Result<Self, &'static str> {
        if ![start, end, placement].into_iter().all(Vec3::is_finite) {
            return Err("Dimension points must be finite.");
        }
        let length = start.distance(end);
        if !length.is_finite() || length <= 1e-9 {
            return Err("Choose two distinct points to dimension.");
        }
        let direction = (end - start) / length;
        let relative = placement - start;
        let offset = relative - direction * relative.dot(direction);
        let dimension = Self {
            start,
            end,
            placement,
            extension_ends: [start + offset, end + offset],
            axis: None,
        };
        if !dimension.is_valid() {
            return Err("Place the dimension line away from the measured points.");
        }
        Ok(dimension)
    }

    pub fn length(&self) -> f64 {
        self.extension_ends[0].distance(self.extension_ends[1])
    }

    pub fn extension_ends(&self) -> [Vec3; 2] {
        self.extension_ends
    }

    pub fn axis(&self) -> Option<DimensionAxis> {
        self.axis
    }

    pub fn in_plane(
        start: Vec3,
        end: Vec3,
        placement: Vec3,
        plane: Plane,
        axis: DimensionAxis,
    ) -> Result<Self, &'static str> {
        let coordinates = |point| {
            let relative: Vec3 = point - plane.origin;
            [relative.dot(plane.x_axis), relative.dot(plane.y_axis)]
        };
        let [a, b] = [start, end].map(coordinates);
        let [x, y] = coordinates(placement);
        let planar = |[u, v]: [f64; 2]| plane.point_at(u, v);
        let extension_uv = match axis {
            DimensionAxis::Horizontal => [[a[0], y], [b[0], y]],
            DimensionAxis::Vertical => [[x, a[1]], [x, b[1]]],
        };
        let dimension = Self {
            start: planar(a),
            end: planar(b),
            placement,
            extension_ends: extension_uv.map(planar),
            axis: Some(axis),
        };
        if dimension.length() <= 1e-9 {
            return Err("Pick points with different coordinates on the dimension axis.");
        }
        if !dimension.is_valid() {
            return Err("Place the dimension line away from the measured points.");
        }
        Ok(dimension)
    }

    pub fn transformed(&self, matrix: &Mat4) -> Result<Self, &'static str> {
        let transform = |point| matrix.transform_point(point);
        let [start, end, placement] = [self.start, self.end, self.placement].map(transform);
        let Some(axis) = self.axis else {
            return Self::new(start, end, placement);
        };
        let dimension = Self {
            start,
            end,
            placement,
            extension_ends: self.extension_ends.map(transform),
            axis: Some(axis),
        };
        if !dimension.is_valid() {
            return Err("The dimension collapsed during the transformation.");
        }
        Ok(dimension)
    }

    pub fn is_valid(&self) -> bool {
        let length = self.length();
        let [first, second] = self.extension_ends;
        let offset = self.start.distance(first).max(self.end.distance(second));
        [self.start, self.end, self.placement, first, second]
            .into_iter()
            .all(Vec3::is_finite)
            && length.is_finite()
            && length > 1e-9
            && offset.is_finite()
            && offset > 1e-9
    }

    pub fn segments(&self) -> [[Vec3; 2]; 3] {
        let [first, second] = self.extension_ends();
        [[self.start, first], [self.end, second], [first, second]]
    }

    pub fn bounds(&self) -> BBox {
        let [first, second] = self.extension_ends();
        BBox::from_points([&self.start, &self.end, &first, &second])
    }
}

/// A value on a wire. Heavy geometry is Arc'd — clones are cheap.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Number(f64),
    Bool(bool),
    Text(String),
    Vector(Vec3),
    Plane(Plane),
    Curve(Arc<Curve>),
    Mesh(Arc<Mesh>),
    AnnotationDot(AnnotationDot),
    AlignedDimension(AlignedDimension),
    RadialDimension(crate::RadialDimension),
    AngularDimension(crate::AngularDimension),
    OrdinateDimension(crate::OrdinateDimension),
    LeaderAnnotation(crate::LeaderAnnotation),
    PlanarText(crate::PlanarText),
    List(Vec<Value>),
}

/// Declared type of a port. `Any` accepts every variant (geometry verbs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ValueKind {
    Any,
    Number,
    Bool,
    Text,
    Vector,
    Plane,
    Curve,
    Mesh,
    AnnotationDot,
    AlignedDimension,
    RadialDimension,
    AngularDimension,
    OrdinateDimension,
    LeaderAnnotation,
    PlanarText,
}

impl Value {
    pub fn kind_matches(&self, k: ValueKind) -> bool {
        match (self, k) {
            (_, ValueKind::Any) => true,
            (Value::Number(_), ValueKind::Number) => true,
            (Value::Bool(_), ValueKind::Bool) => true,
            (Value::Text(_), ValueKind::Text) => true,
            (Value::Vector(_), ValueKind::Vector) => true,
            (Value::Plane(_), ValueKind::Plane) => true,
            (Value::Curve(_), ValueKind::Curve) => true,
            (Value::Mesh(_), ValueKind::Mesh) => true,
            (Value::AnnotationDot(_), ValueKind::AnnotationDot) => true,
            (Value::AlignedDimension(_), ValueKind::AlignedDimension) => true,
            (Value::RadialDimension(_), ValueKind::RadialDimension) => true,
            (Value::AngularDimension(_), ValueKind::AngularDimension) => true,
            (Value::OrdinateDimension(_), ValueKind::OrdinateDimension) => true,
            (Value::LeaderAnnotation(_), ValueKind::LeaderAnnotation) => true,
            (Value::PlanarText(_), ValueKind::PlanarText) => true,
            // Grasshopper-style implicit coercions the `as_*` helpers implement:
            // a point stands in for a world-XY plane at that origin, and a
            // number stands in for a bool (0 = false). Kept in lockstep with
            // `as_plane` / `as_bool` so a wired input is accepted wherever the
            // component can consume it.
            (Value::Vector(_), ValueKind::Plane) => true,
            (Value::Number(_), ValueKind::Bool) => true,
            (Value::Null, _) => false,
            (Value::List(_), _) => false, // engine unwraps lists before checking
            _ => false,
        }
    }
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            Value::Number(n) => Some(*n != 0.0),
            _ => None,
        }
    }
    pub fn as_vector(&self) -> Option<Vec3> {
        match self {
            Value::Vector(v) => Some(*v),
            _ => None,
        }
    }
    pub fn as_plane(&self) -> Option<Plane> {
        match self {
            Value::Plane(p) => Some(*p),
            // GH-style convenience: a point makes a world-XY plane there.
            Value::Vector(v) => Some(Plane::world_xy_at(*v)),
            _ => None,
        }
    }
    pub fn as_curve(&self) -> Option<Arc<Curve>> {
        match self {
            Value::Curve(c) => Some(c.clone()),
            _ => None,
        }
    }
    pub fn as_mesh(&self) -> Option<Arc<Mesh>> {
        match self {
            Value::Mesh(m) => Some(m.clone()),
            _ => None,
        }
    }

    /// Bounds of geometry in world coordinates or in a supplied coordinate frame.
    pub fn geometry_bounds(&self, coordinates: Option<&Mat4>) -> Result<BBox, String> {
        let point_in_frame = |point| coordinates.map_or(point, |m| m.transform_point(point));
        let bounds = match self {
            Value::Vector(point) => BBox::from_points([&point_in_frame(*point)]),
            Value::AnnotationDot(dot) => BBox::from_points([&point_in_frame(dot.anchor)]),
            Value::AlignedDimension(dimension) => {
                let [first, second] = dimension.extension_ends();
                let points = [dimension.start, dimension.end, first, second].map(point_in_frame);
                BBox::from_points(&points)
            }
            Value::RadialDimension(dimension) => {
                let [[start, rim], [_, label]] = dimension.segments();
                BBox::from_points(&[start, rim, label].map(point_in_frame))
            }
            Value::OrdinateDimension(dimension) => {
                BBox::from_points(&dimension.points().map(point_in_frame))
            }
            Value::AngularDimension(dimension) => {
                let arc = dimension.arc();
                let bbox =
                    coordinates.map_or_else(|| arc.bbox(), |matrix| arc.transformed(matrix).bbox());
                let endpoints = [dimension.first, dimension.second].map(point_in_frame);
                bbox.union(BBox::from_points(&endpoints))
            }
            Value::LeaderAnnotation(leader) => {
                let points: Vec<_> = leader
                    .points()
                    .iter()
                    .copied()
                    .map(point_in_frame)
                    .collect();
                BBox::from_points(&points)
            }
            Value::PlanarText(text) => {
                let points = text.layout_corners().map(point_in_frame);
                BBox::from_points(&points)
            }
            Value::Plane(plane) => BBox::from_points([&point_in_frame(plane.origin)]),
            Value::Curve(curve) => match coordinates {
                Some(matrix) => curve.transformed(matrix).bbox(),
                None => curve.bbox(),
            },
            Value::Mesh(mesh) => match coordinates {
                Some(_) => {
                    let mut bounds = BBox::EMPTY;
                    for point in &mesh.positions {
                        bounds.include(point_in_frame(*point));
                    }
                    bounds
                }
                None => mesh.bbox(),
            },
            Value::List(values) => {
                let mut bounds = BBox::EMPTY;
                for value in values {
                    bounds = bounds.union(value.geometry_bounds(coordinates)?);
                }
                bounds
            }
            other => return Err(format!("bbox: unsupported input {}", other.describe())),
        };
        Ok(bounds)
    }

    /// One-line human description ("Mesh (482 v, 960 f)", "3.14", ...).
    pub fn describe(&self) -> String {
        match self {
            Value::Null => "∅".into(),
            Value::Number(n) => format!("{n:.4}"),
            Value::Bool(b) => b.to_string(),
            Value::Text(s) => s.clone(),
            Value::Vector(v) => format!("({:.3}, {:.3}, {:.3})", v.x, v.y, v.z),
            Value::Plane(_) => "Plane".into(),
            Value::Curve(_) => "Curve".into(),
            Value::Mesh(m) => format!("Mesh ({} v, {} f)", m.vertex_count(), m.triangle_count()),
            Value::AnnotationDot(dot) => format!("Dot: {}", dot.text),
            Value::AlignedDimension(dimension) => {
                format!("Aligned Dimension ({:.3})", dimension.length())
            }
            Value::RadialDimension(dimension) => {
                format!("Radial Dimension ({:.3})", dimension.length())
            }
            Value::OrdinateDimension(dimension) => {
                format!("Ordinate Dimension ({:.3})", dimension.label_coordinate())
            }
            Value::AngularDimension(dimension) => format!(
                "Angular Dimension ({:.3}°)",
                dimension.radians().to_degrees()
            ),
            Value::List(l) => format!("List [{}]", l.len()),
            Value::LeaderAnnotation(leader) => format!("Leader: {}", leader.text),
            Value::PlanarText(text) => format!("Text: {}", text.text),
        }
    }
}

/// Persistent, serializable node parameters (slider values, panel text, the
/// "__preview" flag...). These are what `GraphOp::SetParam` carries — part of
/// the on-chain format, so keep this enum stable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ParamValue {
    Number(f64),
    Text(String),
    Bool(bool),
}

impl ParamValue {
    pub fn as_number(&self) -> Option<f64> {
        match self {
            ParamValue::Number(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            ParamValue::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_text(&self) -> Option<&str> {
        match self {
            ParamValue::Text(t) => Some(t),
            _ => None,
        }
    }
    /// False if this is a non-finite `Number` (NaN / ±Infinity). Such values
    /// cannot survive JSON serialization (serde_json emits `null`), so anything
    /// that gets recorded on-chain must reject them first.
    pub fn is_finite(&self) -> bool {
        match self {
            ParamValue::Number(n) => n.is_finite(),
            _ => true,
        }
    }
}
/// Find the bounds in the chosen coordinate plane and return its normalized frame.
pub fn bounds_in_plane<'a>(
    geometry: impl IntoIterator<Item = &'a Value>,
    plane: Plane,
) -> Result<(BBox, Plane), String> {
    let x = plane.x_axis.normalized();
    let normal = x.cross(plane.y_axis).normalized();
    if !plane.origin.is_finite() || !normal.is_finite() || normal == Vec3::ZERO {
        return Err("BoundingBox needs a finite coordinate plane.".into());
    }
    let y = normal.cross(x);
    let to_local = Mat4([
        [x.x, y.x, normal.x, 0.0],
        [x.y, y.y, normal.y, 0.0],
        [x.z, y.z, normal.z, 0.0],
        [
            -plane.origin.dot(x),
            -plane.origin.dot(y),
            -plane.origin.dot(normal),
            1.0,
        ],
    ]);
    let coordinates = (plane != Plane::world_xy()).then_some(&to_local);
    let bounds = geometry
        .into_iter()
        .try_fold(BBox::EMPTY, |bounds, value| {
            value
                .geometry_bounds(coordinates)
                .map(|object| bounds.union(object))
        })?;
    if bounds.is_empty() || !(bounds.max - bounds.min).length().is_finite() {
        return Err("BoundingBox needs geometry with finite bounds.".into());
    }
    Ok((
        bounds,
        Plane {
            origin: plane.origin,
            x_axis: x,
            y_axis: y,
        },
    ))
}
