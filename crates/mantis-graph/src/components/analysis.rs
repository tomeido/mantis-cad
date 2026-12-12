//! Analysis category: measuring geometry and data.

use super::{util, FnComponent};
use crate::component::{Component, PortSpec};
use crate::value::{Value, ValueKind};
use std::collections::BTreeSet;
use std::sync::Arc;

fn bounding_rectangle(
    origin: mantis_kernel::Vec3,
    a: mantis_kernel::Vec3,
    b: mantis_kernel::Vec3,
) -> Value {
    Value::Curve(Arc::new(mantis_kernel::Curve::Polyline {
        points: vec![origin, origin + a, origin + a + b, origin + b],
        closed: true,
    }))
}

fn bounding_geometry(
    geometry: &[Value],
    plane: mantis_kernel::Plane,
    curves: bool,
) -> Result<Value, String> {
    use mantis_kernel::{Curve, Mesh, Plane};

    let (bounds, plane) = crate::bounds_in_plane(geometry, plane)?;
    let x = plane.x_axis;
    let y = plane.y_axis;
    let normal = plane.normal();
    let extent = bounds.max - bounds.min;
    let origin = plane.point_at_3(bounds.min.x, bounds.min.y, bounds.min.z);
    let scale = [
        bounds.min.x,
        bounds.min.y,
        bounds.min.z,
        bounds.max.x,
        bounds.max.y,
        bounds.max.z,
    ]
    .into_iter()
    .map(f64::abs)
    .fold(1.0, f64::max);
    let epsilon = 64.0 * f64::EPSILON * scale;
    let edges = [(x, extent.x), (y, extent.y), (normal, extent.z)]
        .into_iter()
        .filter(|&(_, length)| length > epsilon)
        .map(|(axis, length)| axis * length)
        .collect::<Vec<_>>();
    match edges.as_slice() {
        [] => Ok(Value::Vector(origin)),
        [edge] => Ok(Value::Curve(Arc::new(Curve::Line {
            a: origin,
            b: origin + *edge,
        }))),
        [a, b] => Ok(bounding_rectangle(origin, *a, *b)),
        [x, y, z] if curves => Ok(Value::List(
            [(*x, *y, *z), (*y, *z, *x), (*z, *x, *y)]
                .into_iter()
                .flat_map(|(a, b, normal)| {
                    [
                        bounding_rectangle(origin, b, a),
                        bounding_rectangle(origin + normal, a, b),
                    ]
                })
                .collect(),
        )),
        _ => Ok(Value::Mesh(Arc::new(Mesh::box_mesh(
            &Plane {
                origin,
                x_axis: x,
                y_axis: y,
            },
            extent.x,
            extent.y,
            extent.z,
        )))),
    }
}

/// Approximate serialized byte size of a value (see `data_size`).
pub(super) fn approx_size(v: &Value) -> usize {
    match v {
        Value::Null => 0,
        Value::Number(_) => 8,
        Value::Bool(_) => 1,
        Value::Text(s) => s.len(),
        Value::Vector(_) => 24,
        Value::Plane(_) => 72,
        Value::Curve(c) => c.approx_byte_size(),
        Value::Mesh(m) => m.approx_byte_size(),
        Value::AnnotationDot(dot) => dot.approximate_bytes(),
        Value::AlignedDimension(_) => 72,
        Value::RadialDimension(_) => 73,
        Value::AngularDimension(_) => 96,
        Value::OrdinateDimension(_) => 121,
        Value::LeaderAnnotation(leader) => 24 * leader.points().len() + leader.text.len(),
        Value::PlanarText(text) => 72 + text.text.len(),
        Value::List(l) => l.iter().map(approx_size).sum(),
    }
}

pub(crate) fn all() -> Vec<Arc<dyn Component>> {
    vec![
        Arc::new(FnComponent {
            type_name: "extract_points",
            label: "Extract Points",
            category: "Analysis",
            inputs: || vec![PortSpec::item("geometry", ValueKind::Any)],
            outputs: || vec![PortSpec::list("points", ValueKind::Vector)],
            eval: |inputs, _| {
                let curve_points;
                let points = match util::any(inputs, 0, "geometry")? {
                    Value::Curve(curve) => {
                        curve_points = curve.control_vertices()?;
                        curve_points.as_slice()
                    }
                    Value::Mesh(mesh) => mesh.positions.as_slice(),
                    _ => return Err("ExtractPt requires a curve or mesh.".into()),
                };
                let mut seen = BTreeSet::new();
                let mut output = Vec::new();
                for &point in points {
                    if !point.is_finite() {
                        return Err("ExtractPt requires finite vertices.".into());
                    }
                    let key = [point.x, point.y, point.z].map(|coordinate| {
                        if coordinate == 0.0 {
                            0
                        } else {
                            coordinate.to_bits()
                        }
                    });
                    if seen.insert(key) {
                        output.push(Value::Vector(point));
                    }
                }
                if output.is_empty() {
                    return Err("ExtractPt found no vertices.".into());
                }
                Ok(vec![Value::List(output)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "bbox",
            label: "Bounding Box",
            category: "Analysis",
            inputs: || vec![PortSpec::item("geometry", ValueKind::Any)],
            outputs: || {
                vec![
                    PortSpec::item("min", ValueKind::Vector),
                    PortSpec::item("max", ValueKind::Vector),
                ]
            },
            eval: |inputs, _| {
                let g = util::any(inputs, 0, "geometry")?;
                let b = g.geometry_bounds(None)?;
                if b.is_empty() {
                    return Err("bbox: geometry has no extent".into());
                }
                Ok(vec![Value::Vector(b.min), Value::Vector(b.max)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "volume_centroid",
            label: "Volume Centroid",
            category: "Analysis",
            inputs: || vec![PortSpec::item("mesh", ValueKind::Mesh)],
            outputs: || vec![PortSpec::item("centroid", ValueKind::Vector)],
            eval: |inputs, _| {
                Ok(vec![Value::Vector(
                    util::mesh(inputs, 0, "mesh")?.volume_centroid()?,
                )])
            },
        }),
        Arc::new(FnComponent {
            type_name: "combined_volume_centroid",
            label: "Combined Volume Centroid",
            category: "Analysis",
            inputs: || vec![PortSpec::list("meshes", ValueKind::Mesh)],
            outputs: || vec![PortSpec::item("centroid", ValueKind::Vector)],
            eval: |inputs, _| {
                let meshes = util::list(inputs, 0, "meshes")?
                    .iter()
                    .map(|value| match value {
                        Value::Mesh(mesh) => Ok(mesh.as_ref()),
                        _ => Err("VolumeCentroid needs closed meshes."),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(vec![Value::Vector(
                    mantis_kernel::Mesh::combined_volume_centroid(meshes)?,
                )])
            },
        }),
        Arc::new(FnComponent {
            type_name: "bounding_box_geometry",
            label: "Bounding Box Geometry",
            category: "Analysis",
            inputs: || {
                vec![
                    PortSpec::list("geometry", ValueKind::Any),
                    PortSpec::item_default(
                        "plane",
                        ValueKind::Plane,
                        Value::Plane(mantis_kernel::Plane::world_xy()),
                    ),
                    PortSpec::item_default("output curves", ValueKind::Bool, Value::Bool(false)),
                ]
            },
            outputs: || vec![PortSpec::item("bounds geometry", ValueKind::Any)],
            eval: |inputs, _| {
                let geometry = util::list(inputs, 0, "geometry")?;
                let plane = util::plane(inputs, 1, "plane")?;
                let curves = util::boolean(inputs, 2, "output curves")?;
                Ok(vec![bounding_geometry(geometry, plane, curves)?])
            },
        }),
        Arc::new(FnComponent {
            type_name: "area",
            label: "Area",
            category: "Analysis",
            inputs: || vec![PortSpec::item("geometry", ValueKind::Any)],
            outputs: || vec![PortSpec::item("area", ValueKind::Number)],
            eval: |inputs, _| {
                let area = match util::any(inputs, 0, "geometry")? {
                    Value::Mesh(mesh) => mesh.area(),
                    Value::Curve(curve) => curve.area_properties()?.0,
                    _ => return Err("Area requires a mesh or a closed planar curve.".into()),
                };
                Ok(vec![Value::Number(area)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "area_centroid",
            label: "Area Centroid",
            category: "Analysis",
            inputs: || vec![PortSpec::item("geometry", ValueKind::Any)],
            outputs: || {
                vec![
                    PortSpec::item("centroid", ValueKind::Vector),
                    PortSpec::item("area", ValueKind::Number),
                ]
            },
            eval: |inputs, _| {
                let (area, centroid) = match util::any(inputs, 0, "geometry")? {
                    Value::Mesh(mesh) => mesh.area_properties()?,
                    Value::Curve(curve) => curve.area_properties()?,
                    _ => {
                        return Err("AreaCentroid requires a mesh or a closed planar curve.".into())
                    }
                };
                Ok(vec![Value::Vector(centroid), Value::Number(area)])
            },
        }),
        // Signed volume; meaningful for closed meshes.
        Arc::new(FnComponent {
            type_name: "volume",
            label: "Volume",
            category: "Analysis",
            inputs: || vec![PortSpec::item("mesh", ValueKind::Mesh)],
            outputs: || vec![PortSpec::item("volume", ValueKind::Number)],
            eval: |inputs, _| {
                let m = util::mesh(inputs, 0, "mesh")?;
                Ok(vec![Value::Number(m.volume())])
            },
        }),
        Arc::new(FnComponent {
            type_name: "closed_mesh_volume",
            label: "Closed Mesh Volume",
            category: "Analysis",
            inputs: || vec![PortSpec::item("mesh", ValueKind::Mesh)],
            outputs: || vec![PortSpec::item("volume", ValueKind::Number)],
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let topology = mantis_kernel::solid::check_mesh_topology(&mesh, 1e-7)?;
                if topology.boundary_edges != 0 || topology.has_integrity_issues() {
                    return Err(
                        "A volume dimension requires a closed, consistently oriented mesh.".into(),
                    );
                }
                let reference = mesh.positions[mesh.indices[0][0] as usize];
                let volume = mesh.signed_volume_about(reference).abs();
                if !volume.is_finite() || volume <= 0.0 {
                    return Err("The selected mesh must enclose a finite, positive volume.".into());
                }
                Ok(vec![Value::Number(volume)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "mesh_info",
            label: "Mesh Info",
            category: "Analysis",
            inputs: || vec![PortSpec::item("mesh", ValueKind::Mesh)],
            outputs: || {
                vec![
                    PortSpec::item("vertices", ValueKind::Number),
                    PortSpec::item("faces", ValueKind::Number),
                    PortSpec::item("bytes", ValueKind::Number),
                ]
            },
            eval: |inputs, _| {
                let m = util::mesh(inputs, 0, "mesh")?;
                Ok(vec![
                    Value::Number(m.vertex_count() as f64),
                    Value::Number(m.triangle_count() as f64),
                    Value::Number(m.approx_byte_size() as f64),
                ])
            },
        }),
        // Approximate serialized byte size of anything (numbers/vectors count
        // small fixed sizes; meshes use Mesh::approx_byte_size; lists sum).
        Arc::new(FnComponent {
            type_name: "data_size",
            label: "Data Size",
            category: "Analysis",
            inputs: || vec![PortSpec::list("data", ValueKind::Any)],
            outputs: || vec![PortSpec::item("bytes", ValueKind::Number)],
            eval: |inputs, _| {
                let l = util::list(inputs, 0, "data")?;
                let total: usize = l.iter().map(approx_size).sum();
                Ok(vec![Value::Number(total as f64)])
            },
        }),
    ]
}
