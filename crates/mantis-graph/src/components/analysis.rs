//! Analysis category: measuring geometry and data.

use super::{util, FnComponent};
use crate::component::{Component, PortSpec};
use crate::value::{Value, ValueKind};
use mantis_kernel::BBox;
use std::sync::Arc;

/// Grow `b` by the extent of one value (recurses into lists).
fn include_bbox(v: &Value, b: &mut BBox) -> Result<(), String> {
    match v {
        Value::Vector(p) => {
            b.include(*p);
            Ok(())
        }
        Value::Plane(p) => {
            b.include(p.origin);
            Ok(())
        }
        Value::Curve(c) => {
            *b = b.union(c.bbox());
            Ok(())
        }
        Value::Mesh(m) => {
            *b = b.union(m.bbox());
            Ok(())
        }
        Value::List(l) => {
            for e in l {
                include_bbox(e, b)?;
            }
            Ok(())
        }
        other => Err(format!("bbox: unsupported input {}", other.describe())),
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
        Value::List(l) => l.iter().map(approx_size).sum(),
    }
}

pub(crate) fn all() -> Vec<Arc<dyn Component>> {
    vec![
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
                let mut b = BBox::EMPTY;
                include_bbox(g, &mut b)?;
                if b.is_empty() {
                    return Err("bbox: geometry has no extent".into());
                }
                Ok(vec![Value::Vector(b.min), Value::Vector(b.max)])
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
