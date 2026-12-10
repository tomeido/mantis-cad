//! Baked interchange geometry. Only validated, self-contained data enters
//! evaluation; importing and CAD engine execution happen outside the graph.

use crate::{
    AlignedDimension, AngularDimension, AnnotationDot, AnnotationDotStyle, DimensionAxis,
    LeaderAnnotation, OrdinateDimension, RadialDimension, Value,
};
use mantis_kernel::{Curve, Mesh, Plane, Vec3};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const MAX_RECORD_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GeometryRecord {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub layer: String,
    pub geometry: GeometryData,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<GeometrySource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GeometrySource {
    pub format: String,
    pub data: String,
    /// Unit system of the preview coordinates. Exact OCCT BREP data uses mm;
    /// a preview recovered from Rhino may instead use that document's units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_units: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GeometryData {
    Point {
        point: Vec3,
    },
    AnnotationDot {
        anchor: Vec3,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<AnnotationDotStyle>,
    },
    PlanarText {
        origin: Vec3,
        right: Vec3,
        up: Vec3,
        text: String,
        #[serde(default, skip_serializing_if = "is_false")]
        baseline: bool,
    },
    LinearDimension {
        start: Vec3,
        end: Vec3,
        placement: Vec3,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plane: Option<Plane>,
    },
    LeaderAnnotation {
        points: Vec<Vec3>,
        text: String,
    },
    OrdinateDimension {
        plane: Plane,
        feature: Vec3,
        placement: Vec3,
        vertical: bool,
    },
    AngularDimension {
        apex: Vec3,
        first: Vec3,
        second: Vec3,
        placement: Vec3,
    },
    RadialDimension {
        center: Vec3,
        rim: Vec3,
        label: Vec3,
        diameter: bool,
    },
    Plane {
        plane: Plane,
    },
    Curve {
        curve: Curve,
    },
    Mesh {
        mesh: Mesh,
    },
    Collection {
        items: Vec<GeometryData>,
    },
}

impl GeometryRecord {
    pub fn from_json(json: &str) -> Result<Self, String> {
        if json.len() > MAX_RECORD_BYTES {
            return Err("One geometry record exceeds the 32 MiB limit.".into());
        }
        let record: Self =
            serde_json::from_str(json).map_err(|e| format!("Invalid geometry record: {e}"))?;
        record.validate()?;
        Ok(record)
    }

    pub fn to_json(&self) -> Result<String, String> {
        self.validate()?;
        let json = serde_json::to_string(self).map_err(|e| e.to_string())?;
        if json.len() > MAX_RECORD_BYTES {
            return Err("One geometry record exceeds the 32 MiB limit.".into());
        }
        Ok(json)
    }

    pub fn from_value(value: &Value, name: String) -> Option<Self> {
        let geometry = match value {
            Value::Vector(point) => GeometryData::Point { point: *point },
            Value::AnnotationDot(dot) => GeometryData::AnnotationDot {
                anchor: dot.anchor,
                text: dot.text.to_string(),
                style: dot.style.as_deref().cloned(),
            },
            Value::Curve(curve) => GeometryData::Curve {
                curve: (**curve).clone(),
            },
            Value::Mesh(mesh) => GeometryData::Mesh {
                mesh: (**mesh).clone(),
            },
            _ => return None,
        };
        Some(Self {
            name,
            layer: String::new(),
            geometry,
            source: None,
        })
    }

    pub fn value(&self) -> Value {
        self.geometry.clone().into_value(false)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.len() > 4096 || self.layer.len() > 4096 {
            return Err("Geometry name or layer name is too long.".into());
        }
        if let Some(source) = &self.source {
            if source.format.len() > 64 || source.data.len() > MAX_RECORD_BYTES {
                return Err("Preserved CAD source exceeds the record limit.".into());
            }
        }
        self.geometry.validate()
    }
}

impl GeometryData {
    fn validate(&self) -> Result<(), String> {
        match self {
            Self::Point { point } => valid_point(*point),
            Self::AnnotationDot {
                anchor,
                text,
                style,
            } => {
                valid_point(*anchor)?;
                AnnotationDot::new(*anchor, text)?;
                if let Some(style) = style {
                    style.validate()?;
                }
                Ok(())
            }
            Self::PlanarText {
                origin,
                right,
                up,
                text,
                baseline,
            } => {
                valid_point(*origin)?;
                valid_point(*right)?;
                valid_point(*up)?;
                crate::PlanarText::new(*origin, *right, *up, text)?.with_baseline(*baseline)?;
                Ok(())
            }
            Self::LinearDimension {
                start,
                end,
                placement,
                plane,
            } => {
                valid_point(*start)?;
                valid_point(*end)?;
                valid_point(*placement)?;
                if let Some(frame) = plane {
                    valid_plane(frame)?;
                }
                linear_dimension(*start, *end, *placement, *plane).map_err(str::to_string)?;
                Ok(())
            }
            Self::LeaderAnnotation { points, text } => {
                for point in points {
                    valid_point(*point)?;
                }
                LeaderAnnotation::new(points.clone(), text)?;
                Ok(())
            }
            Self::OrdinateDimension {
                plane,
                feature,
                placement,
                vertical,
            } => {
                valid_plane(plane)?;
                valid_point(*feature)?;
                valid_point(*placement)?;
                ordinate_dimension(*plane, *feature, *placement, *vertical)?;
                Ok(())
            }
            Self::AngularDimension {
                apex,
                first,
                second,
                placement,
            } => {
                for point in [*apex, *first, *second, *placement] {
                    valid_point(point)?;
                }
                AngularDimension::new(*apex, *first, *second, *placement)?;
                Ok(())
            }
            Self::RadialDimension {
                center,
                rim,
                label,
                diameter,
            } => {
                valid_point(*center)?;
                valid_point(*rim)?;
                valid_point(*label)?;
                let dimension = RadialDimension {
                    center: *center,
                    rim: *rim,
                    label: *label,
                    diameter: *diameter,
                };
                if !dimension.is_valid() {
                    return Err("Geometry radial dimension must have a nonzero radius.".into());
                }
                Ok(())
            }
            Self::Plane { plane } => valid_plane(plane),
            Self::Curve { curve } => valid_curve(curve),
            Self::Mesh { mesh } => {
                if mesh.positions.len() > 500_000 || mesh.indices.len() > 1_000_000 {
                    return Err("Mesh exceeds 500,000 vertices or 1,000,000 triangles.".into());
                }
                for point in mesh.positions.iter().chain(&mesh.normals) {
                    valid_point(*point)?;
                }
                if mesh
                    .indices
                    .iter()
                    .flatten()
                    .any(|i| *i as usize >= mesh.positions.len())
                {
                    return Err("Mesh contains an out-of-range vertex index.".into());
                }
                Ok(())
            }
            Self::Collection { items } => {
                if items.len() > 1024
                    || items
                        .iter()
                        .any(|item| matches!(item, Self::Collection { .. }))
                {
                    return Err(
                        "A geometry collection contains at most 1024 individual objects.".into(),
                    );
                }
                items.iter().try_for_each(Self::validate)
            }
        }
    }

    pub(crate) fn into_value(self, preserve_normals: bool) -> Value {
        match self {
            Self::Point { point } => Value::Vector(point),
            Self::AnnotationDot {
                anchor,
                text,
                style,
            } => Value::AnnotationDot(AnnotationDot {
                anchor,
                text: text.into(),
                style: style.map(Arc::new),
            }),
            Self::PlanarText {
                origin,
                right,
                up,
                text,
                baseline,
            } => Value::PlanarText(crate::PlanarText {
                origin,
                right,
                up,
                text: text.into(),
                baseline,
            }),
            Self::LinearDimension {
                start,
                end,
                placement,
                plane,
            } => linear_dimension(start, end, placement, plane)
                .map(Value::AlignedDimension)
                .unwrap_or(Value::Null),
            Self::LeaderAnnotation { points, text } => LeaderAnnotation::new(points, &text)
                .map(Value::LeaderAnnotation)
                .unwrap_or(Value::Null),
            Self::OrdinateDimension {
                plane,
                feature,
                placement,
                vertical,
            } => ordinate_dimension(plane, feature, placement, vertical)
                .map(Value::OrdinateDimension)
                .unwrap_or(Value::Null),
            Self::AngularDimension {
                apex,
                first,
                second,
                placement,
            } => AngularDimension::new(apex, first, second, placement)
                .map(Value::AngularDimension)
                .unwrap_or(Value::Null),
            Self::RadialDimension {
                center,
                rim,
                label,
                diameter,
            } => Value::RadialDimension(RadialDimension {
                center,
                rim,
                label,
                diameter,
            }),
            Self::Plane { plane } => Value::Plane(plane),
            Self::Curve { curve } => Value::Curve(Arc::new(curve)),
            Self::Mesh { mut mesh } => {
                if !preserve_normals || mesh.normals.len() != mesh.positions.len() {
                    mesh.recompute_normals();
                }
                Value::Mesh(Arc::new(mesh))
            }
            Self::Collection { items } => Value::List(
                items
                    .into_iter()
                    .map(|item| item.into_value(preserve_normals))
                    .collect(),
            ),
        }
    }
}

fn ordinate_dimension(
    plane: Plane,
    feature: Vec3,
    placement: Vec3,
    vertical: bool,
) -> Result<OrdinateDimension, &'static str> {
    let axis = if vertical {
        DimensionAxis::Vertical
    } else {
        DimensionAxis::Horizontal
    };
    OrdinateDimension::new(plane, axis, feature, placement)
}

fn linear_dimension(
    start: Vec3,
    end: Vec3,
    placement: Vec3,
    plane: Option<Plane>,
) -> Result<AlignedDimension, &'static str> {
    match plane {
        Some(plane) => {
            AlignedDimension::in_plane(start, end, placement, plane, DimensionAxis::Horizontal)
        }
        None => AlignedDimension::new(start, end, placement),
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

fn valid_point(p: Vec3) -> Result<(), String> {
    if [p.x, p.y, p.z]
        .iter()
        .all(|v| v.is_finite() && v.abs() <= 1e12)
    {
        Ok(())
    } else {
        Err("Geometry coordinates must be finite and within ±1e12.".into())
    }
}

fn valid_plane(p: &Plane) -> Result<(), String> {
    valid_point(p.origin)?;
    valid_point(p.x_axis)?;
    valid_point(p.y_axis)?;
    if (p.x_axis.length() - 1.0).abs() > 1e-6
        || (p.y_axis.length() - 1.0).abs() > 1e-6
        || p.x_axis.dot(p.y_axis).abs() > 1e-6
    {
        return Err("Curve plane axes must be orthonormal.".into());
    }
    Ok(())
}

fn valid_curve(curve: &Curve) -> Result<(), String> {
    match curve {
        Curve::PolyCurve(poly) => poly.segments().iter().try_for_each(valid_curve),
        Curve::Line { a, b } => {
            valid_point(*a)?;
            valid_point(*b)
        }
        Curve::Polyline { points, .. } => {
            if !(2..=100_000).contains(&points.len()) {
                return Err("Polyline requires 2 to 100,000 points.".into());
            }
            points.iter().try_for_each(|p| valid_point(*p))
        }
        Curve::Circle { plane, radius } | Curve::Arc { plane, radius, .. } => {
            valid_plane(plane)?;
            if !radius.is_finite() || *radius <= 0.0 || *radius > 1e12 {
                return Err("Curve radius must be positive, finite and at most 1e12.".into());
            }
            if let Curve::Arc {
                start_angle,
                end_angle,
                ..
            } = curve
            {
                let sweep = end_angle - start_angle;
                if !start_angle.is_finite()
                    || !end_angle.is_finite()
                    || !sweep.is_finite()
                    || start_angle.abs() > 1e12
                    || end_angle.abs() > 1e12
                    || sweep.abs() > std::f64::consts::TAU + 1e-8
                    || sweep.abs() < 1e-12
                {
                    return Err(
                        "Imported arc requires a finite nonzero sweep of at most one revolution."
                            .into(),
                    );
                }
            }
            Ok(())
        }
        Curve::Nurbs(n) => {
            let count = n.control_points.len();
            if !(2..=100_000).contains(&count)
                || n.degree == 0
                || n.degree >= count
                || n.degree > 64
                || n.weights.len() != count
                || n.knots.len() != count + n.degree + 1
            {
                return Err("Invalid NURBS degree, control-point, weight or knot count.".into());
            }
            n.control_points.iter().try_for_each(|p| valid_point(*p))?;
            if n.weights
                .iter()
                .any(|v| !v.is_finite() || !(1e-12..=1e12).contains(v))
                || n.knots.iter().any(|v| !v.is_finite() || v.abs() > 1e12)
                || n.knots.windows(2).any(|w| w[0] > w[1])
                || n.knots[n.degree] >= n.knots[count]
            {
                return Err("Invalid NURBS weights or knot domain.".into());
            }
            for t in [0., 0.25, 0.5, 0.75, 1.] {
                valid_point(curve.point_at(t))?;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_collection_evaluates_as_one_group_of_geometry() {
        let point = GeometryData::Point { point: Vec3::X };
        let mut collection = GeometryRecord {
            name: "Fixture".into(),
            layer: "Assembly".into(),
            geometry: GeometryData::Collection {
                items: vec![
                    point,
                    GeometryData::Curve {
                        curve: Curve::Line {
                            a: Vec3::ZERO,
                            b: Vec3::Y,
                        },
                    },
                ],
            },
            source: None,
        };
        let restored = GeometryRecord::from_json(&collection.to_json().unwrap()).unwrap();
        assert_eq!(restored, collection);
        let Value::List(parts) = restored.value() else {
            panic!("a placed collection needs separate visible geometry members");
        };
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0], Value::Vector(Vec3::X));
        assert!(matches!(parts[1], Value::Curve(_)));
        collection.geometry = GeometryData::Collection {
            items: vec![collection.geometry.clone()],
        };
        assert!(collection.validate().is_err());
    }

    #[test]
    fn rejects_invalid_geometry_before_evaluation() {
        let mut record = GeometryRecord::from_value(
            &Value::Mesh(Arc::new(Mesh::box_mesh(&Plane::world_xy(), 2., 3., 4.))),
            "box".into(),
        )
        .unwrap();
        assert!(record.validate().is_ok());
        if let GeometryData::Mesh { mesh } = &mut record.geometry {
            mesh.indices[0][0] = u32::MAX;
        }
        assert!(record.validate().is_err());
        record.geometry = GeometryData::Point {
            point: Vec3::new(f64::NAN, 0., 0.),
        };
        assert!(record.validate().is_err());
        let mut n =
            mantis_kernel::NurbsCurve::from_points(&[Vec3::ZERO, Vec3::X], 1, false).unwrap();
        n.knots.clear();
        record.geometry = GeometryData::Curve {
            curve: Curve::Nurbs(n),
        };
        assert!(record.validate().is_err());
    }

    #[test]
    fn immutable_source_survives_serialization_and_mesh_has_normals() {
        let mut mesh = Mesh::box_mesh(&Plane::world_xy(), 2., 3., 4.);
        mesh.normals.clear();
        let record = GeometryRecord {
            name: "part".into(),
            layer: "solid".into(),
            geometry: GeometryData::Mesh { mesh },
            source: Some(GeometrySource {
                format: "ocp-brep".into(),
                data: "opaque".into(),
                preview_units: None,
            }),
        };
        let restored = GeometryRecord::from_json(&record.to_json().unwrap()).unwrap();
        assert_eq!(restored, record);
        let mesh = restored.value().as_mesh().unwrap();
        assert_eq!(mesh.normals.len(), mesh.positions.len());
        assert!((mesh.volume() - 24.).abs() < 1e-9);
    }
}
