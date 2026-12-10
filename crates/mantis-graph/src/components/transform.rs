//! Transform category: rigid/affine transforms of geometry values.
//!
//! Geometry variants supported: Vector (treated as a point), Plane, Curve,
//! Mesh. Anything else errors. The engine maps over lists on the `geometry`
//! port automatically (Item access).

use super::{analysis, util, FnComponent};
use crate::component::{Component, PortSpec};
use crate::value::{AnnotationDot, Value, ValueKind};
use mantis_kernel::curve_projection::project_curve_to_plane;
use mantis_kernel::orient::{orient_three, orient_two, OrientScale};
use mantis_kernel::{
    ArrayCurveOrientation, ArrayCurveSpacing, Mat4, Plane, Vec3, MAX_CURVE_ARRAY_COUNT,
};
use std::sync::Arc;

/// Apply `m` to one geometry value, preserving its variant.
fn transform_geo(v: &Value, m: &Mat4, verb: &str) -> Result<Value, String> {
    match v {
        Value::Vector(p) => Ok(Value::Vector(m.transform_point(*p))),
        Value::AnnotationDot(dot) => Ok(Value::AnnotationDot(AnnotationDot {
            anchor: m.transform_point(dot.anchor),
            ..dot.clone()
        })),
        Value::AlignedDimension(dimension) => {
            Ok(Value::AlignedDimension(dimension.transformed(m)?))
        }
        Value::RadialDimension(dimension) => {
            let transformed = crate::RadialDimension {
                center: m.transform_point(dimension.center),
                rim: m.transform_point(dimension.rim),
                label: m.transform_point(dimension.label),
                diameter: dimension.diameter,
            };
            if !transformed.is_valid() {
                return Err(format!("{verb}: the radial dimension collapsed."));
            }
            Ok(Value::RadialDimension(transformed))
        }
        Value::OrdinateDimension(dimension) => {
            let transformed = crate::OrdinateDimension::new(
                dimension.plane.transformed(m),
                dimension.axis,
                m.transform_point(dimension.feature),
                m.transform_point(dimension.placement),
            )?;
            Ok(Value::OrdinateDimension(
                transformed.with_absolute_label(dimension.absolute_label),
            ))
        }
        Value::AngularDimension(dimension) => {
            Ok(Value::AngularDimension(crate::AngularDimension::new(
                m.transform_point(dimension.apex),
                m.transform_point(dimension.first),
                m.transform_point(dimension.second),
                m.transform_point(dimension.label()),
            )?))
        }
        Value::LeaderAnnotation(leader) => {
            let points = leader
                .points()
                .iter()
                .map(|point| m.transform_point(*point))
                .collect();
            Ok(Value::LeaderAnnotation(crate::LeaderAnnotation::new(
                points,
                &leader.text,
            )?))
        }
        Value::PlanarText(text) => Ok(Value::PlanarText(text.transformed(m)?)),
        Value::Plane(p) => Ok(Value::Plane(p.transformed(m))),
        Value::Curve(c) => Ok(Value::Curve(Arc::new(c.transformed(m)))),
        Value::Mesh(mesh) => Ok(Value::Mesh(Arc::new(mesh.transformed(m)))),
        other => Err(format!(
            "{verb}: cannot transform {} (expected point, plane, curve, mesh, or annotation)",
            other.describe()
        )),
    }
}

fn checked_transform(v: &Value, matrix: &Mat4, verb: &str) -> Result<Vec<Value>, String> {
    let mut transformed = transform_geo(v, matrix, verb)?;
    if let Value::Plane(plane) = &mut transformed {
        let normal = plane.normal();
        if normal == Vec3::ZERO {
            return Err(format!("{verb}: transformation collapses the input plane"));
        }
        plane.y_axis = normal.cross(plane.x_axis);
    }
    util::finite_geometry(&transformed)?;
    Ok(vec![transformed])
}

fn geo_in() -> PortSpec {
    PortSpec::item("geometry", ValueKind::Any)
}

fn geo_out() -> Vec<PortSpec> {
    vec![PortSpec::item("geometry", ValueKind::Any)]
}

fn twist_inputs(kind: ValueKind, name: &'static str) -> Vec<PortSpec> {
    vec![
        PortSpec::item(name, kind),
        PortSpec::item("axis start", ValueKind::Vector),
        PortSpec::item("axis end", ValueKind::Vector),
        PortSpec::item("angle", ValueKind::Number),
    ]
}

fn evaluate_twist(inputs: &[Value]) -> Result<Vec<Value>, String> {
    let geometry = util::any(inputs, 0, "geometry")?;
    let start = util::vector(inputs, 1, "axis start")?;
    let end = util::vector(inputs, 2, "axis end")?;
    let angle = util::finite(inputs, 3, "angle")?;
    let output = match geometry {
        Value::Curve(curve) => Value::Curve(Arc::new(mantis_kernel::twist::twist_curve(
            curve, start, end, angle,
        )?)),
        Value::Mesh(mesh) => Value::Mesh(Arc::new(mantis_kernel::twist::twist_mesh(
            mesh, start, end, angle,
        )?)),
        _ => return Err("Twist needs a curve or mesh.".into()),
    };
    Ok(vec![output])
}

fn bend_inputs(kind: ValueKind, name: &'static str) -> Vec<PortSpec> {
    vec![
        PortSpec::item(name, kind),
        PortSpec::item("spine start", ValueKind::Vector),
        PortSpec::item("spine end", ValueKind::Vector),
        PortSpec::item("bend side", ValueKind::Vector),
        PortSpec::item("angle", ValueKind::Number),
    ]
}

fn evaluate_bend(inputs: &[Value]) -> Result<Vec<Value>, String> {
    let geometry = util::any(inputs, 0, "geometry")?;
    let start = util::vector(inputs, 1, "spine start")?;
    let end = util::vector(inputs, 2, "spine end")?;
    let side = util::vector(inputs, 3, "bend side")?;
    let angle = util::finite(inputs, 4, "angle")?;
    let output = match geometry {
        Value::Mesh(mesh) => Value::Mesh(Arc::new(mantis_kernel::bend::bend_mesh(
            mesh, start, end, side, angle,
        )?)),
        Value::Curve(curve) => Value::Curve(Arc::new(mantis_kernel::bend::bend_curve(
            curve, start, end, side, angle,
        )?)),
        _ => return Err("Bend needs a curve or a mesh.".into()),
    };
    Ok(vec![output])
}

fn taper_inputs(kind: ValueKind, name: &'static str) -> Vec<PortSpec> {
    vec![
        PortSpec::item(name, kind),
        PortSpec::item("axis start", ValueKind::Vector),
        PortSpec::item("axis end", ValueKind::Vector),
        PortSpec::item("start distance", ValueKind::Number),
        PortSpec::item("end distance", ValueKind::Number),
    ]
}

fn evaluate_taper(inputs: &[Value]) -> Result<Vec<Value>, String> {
    let geometry = util::any(inputs, 0, "geometry")?;
    let start = util::vector(inputs, 1, "axis start")?;
    let end = util::vector(inputs, 2, "axis end")?;
    let first = util::finite(inputs, 3, "start distance")?;
    let last = util::finite(inputs, 4, "end distance")?;
    let output = match geometry {
        Value::Curve(curve) => Value::Curve(Arc::new(mantis_kernel::taper::taper_curve(
            curve, start, end, first, last,
        )?)),
        Value::Mesh(mesh) => Value::Mesh(Arc::new(mantis_kernel::taper::taper_mesh(
            mesh, start, end, first, last,
        )?)),
        _ => return Err("Taper needs a curve or a mesh.".into()),
    };
    Ok(vec![output])
}

fn flow_inputs(kind: ValueKind, name: &'static str) -> Vec<PortSpec> {
    vec![
        PortSpec::item(name, kind),
        PortSpec::item("base line", ValueKind::Curve),
        PortSpec::item("target curve", ValueKind::Curve),
        PortSpec::item_default("stretch", ValueKind::Bool, Value::Bool(false)),
        PortSpec::item_default("rigid", ValueKind::Bool, Value::Bool(false)),
    ]
}

fn evaluate_flow(inputs: &[Value]) -> Result<Vec<Value>, String> {
    let geometry = util::any(inputs, 0, "geometry")?;
    let base = util::curve(inputs, 1, "base line")?;
    let target = util::curve(inputs, 2, "target curve")?;
    let stretch = util::boolean(inputs, 3, "stretch")?;
    let rigid = util::boolean(inputs, 4, "rigid")?;
    let result = match geometry {
        Value::Mesh(mesh) => Value::Mesh(Arc::new(mantis_kernel::flow::flow_mesh(
            mesh, &base, &target, stretch, rigid,
        )?)),
        Value::Curve(curve) => Value::Curve(Arc::new(mantis_kernel::flow::flow_curve(
            curve, &base, &target, stretch, rigid,
        )?)),
        _ => return Err("Flow needs a curve or mesh.".into()),
    };
    Ok(vec![result])
}

fn stretch_inputs(kind: ValueKind, name: &'static str) -> Vec<PortSpec> {
    vec![
        PortSpec::item(name, kind),
        PortSpec::item("start", ValueKind::Vector),
        PortSpec::item("end", ValueKind::Vector),
        PortSpec::item("amount", ValueKind::Number),
        PortSpec::item_default("absolute length", ValueKind::Bool, Value::Bool(false)),
        PortSpec::item_default("rigid", ValueKind::Bool, Value::Bool(false)),
    ]
}

fn evaluate_stretch(inputs: &[Value]) -> Result<Vec<Value>, String> {
    let geometry = util::any(inputs, 0, "geometry")?;
    let start = util::vector(inputs, 1, "start")?;
    let end = util::vector(inputs, 2, "end")?;
    let amount = util::finite(inputs, 3, "amount")?;
    let absolute_length = util::boolean(inputs, 4, "absolute length")?;
    let rigid = util::boolean(inputs, 5, "rigid")?;
    let result = match geometry {
        Value::Mesh(mesh) => Value::Mesh(Arc::new(mantis_kernel::stretch::stretch_mesh(
            mesh,
            start,
            end,
            amount,
            absolute_length,
            rigid,
        )?)),
        Value::Curve(curve) => Value::Curve(Arc::new(mantis_kernel::stretch::stretch_curve(
            curve,
            start,
            end,
            amount,
            absolute_length,
            rigid,
        )?)),
        _ => return Err("Stretch needs a curve or mesh.".into()),
    };
    Ok(vec![result])
}

fn cage_control_inputs() -> Vec<PortSpec> {
    let mut ports = vec![
        PortSpec::item("rest minimum", ValueKind::Vector),
        PortSpec::item("rest maximum", ValueKind::Vector),
    ];
    ports.extend(
        mantis_kernel::cage::CAGE_CORNERS.map(|name| PortSpec::item(name, ValueKind::Vector)),
    );
    ports
}

fn cage_inputs(kind: ValueKind, name: &'static str) -> Vec<PortSpec> {
    let mut ports = vec![PortSpec::item(name, kind)];
    ports.extend(cage_control_inputs());
    ports.push(PortSpec::item_default(
        "rigid",
        ValueKind::Bool,
        Value::Bool(false),
    ));
    ports.push(PortSpec::item_default(
        "falloff distance",
        ValueKind::Number,
        Value::Number(0.0),
    ));
    ports
}

fn cage_control_values(inputs: &[Value]) -> Result<(mantis_kernel::BBox, [Vec3; 8]), String> {
    let min = util::vector(inputs, 0, "rest minimum")?;
    let max = util::vector(inputs, 1, "rest maximum")?;
    let mut controls = [Vec3::ZERO; 8];
    for ((i, point), name) in controls
        .iter_mut()
        .enumerate()
        .zip(mantis_kernel::cage::CAGE_CORNERS)
    {
        *point = util::vector(inputs, i + 2, name)?;
    }
    Ok((mantis_kernel::BBox { min, max }, controls))
}

fn evaluate_cage(inputs: &[Value]) -> Result<Vec<Value>, String> {
    let geometry = util::any(inputs, 0, "geometry")?;
    let (bounds, controls) = cage_control_values(&inputs[1..])?;
    let cage = mantis_kernel::cage::Cage::new(bounds, controls)?.with_falloff(util::finite(
        inputs,
        12,
        "falloff distance",
    )?)?;
    if util::boolean(inputs, 11, "rigid")? && matches!(geometry, Value::Curve(_) | Value::Mesh(_)) {
        let object = geometry.geometry_bounds(None)?;
        let transform = cage.rigid_transform(object)?;
        let result = transform_geo(geometry, &transform, "Rigid CageEdit")?;
        util::finite_geometry(&result)?;
        return Ok(vec![result]);
    }
    let result = match geometry {
        Value::Mesh(mesh) => Value::Mesh(Arc::new(cage.deform_mesh(mesh)?)),
        Value::Curve(curve) => Value::Curve(Arc::new(cage.deform_curve(curve)?)),
        _ => return Err("CageEdit needs a curve or mesh.".into()),
    };
    Ok(vec![result])
}

fn plane_in() -> PortSpec {
    PortSpec::item_default("plane", ValueKind::Plane, Value::Plane(Plane::world_xy()))
}

// A geometry copy has a much higher cost than a number in a Series. Bound
// both dimensions so an accidental array cannot exhaust a lightweight app.
const MAX_ARRAY_COUNT: usize = 4096;
const MAX_GEOMETRY_TRANSFORM_BYTES: usize = 64 * 1024 * 1024;

fn array_count(inputs: &[Value], index: usize, geometry: &Value) -> Result<usize, String> {
    let count = util::count(inputs, index, "count", MAX_ARRAY_COUNT)?;
    util::finite_geometry(geometry)?;
    // Fixed conservative overhead keeps the acceptance threshold identical
    // on wasm32 and native peers (size_of::<Value>() differs by target).
    let bytes = analysis::approx_size(geometry).saturating_add(128);
    if bytes.saturating_mul(count) > MAX_GEOMETRY_TRANSFORM_BYTES {
        return Err(
            "array: estimated output exceeds 64 MiB; reduce count or mesh resolution".into(),
        );
    }
    Ok(count)
}

fn block_geometry(geometry: &[Value], transform: &Mat4) -> Result<Vec<Value>, String> {
    fn append(
        items: &[Value],
        transform: &Mat4,
        depth: usize,
        bytes: &mut usize,
        result: &mut Vec<Value>,
    ) -> Result<(), String> {
        if depth > 16 {
            return Err("Block geometry is nested too deeply.".into());
        }
        for item in items {
            if let Value::List(children) = item {
                append(children, transform, depth + 1, bytes, result)?;
                continue;
            }
            *bytes = bytes.saturating_add(analysis::approx_size(item).saturating_add(128));
            if result.len() >= 1024 || *bytes > MAX_GEOMETRY_TRANSFORM_BYTES {
                return Err(
                    "Each block supports up to 1024 objects and 64 MiB of geometry.".into(),
                );
            }
            util::finite_geometry(item)?;
            let geometry = transform_geo(item, transform, "Block")?;
            util::finite_geometry(&geometry)?;
            result.push(geometry);
        }
        Ok(())
    }

    let mut result = Vec::new();
    let mut bytes = 0;
    append(geometry, transform, 0, &mut bytes, &mut result)?;
    if result.is_empty() {
        return Err("A block needs at least one geometry object.".into());
    }
    Ok(result)
}

pub(crate) fn all() -> Vec<Arc<dyn Component>> {
    vec![
        Arc::new(FnComponent {
            type_name: "flip_geometry",
            label: "Flip Geometry",
            category: "Transform",
            inputs: || vec![geo_in()],
            outputs: geo_out,
            eval: |inputs, _| {
                let result = match util::any(inputs, 0, "geometry")? {
                    Value::Curve(curve) => util::reversed_curve(curve)?,
                    Value::Mesh(mesh) => {
                        Value::Mesh(Arc::new(mantis_kernel::solid::flip_mesh(mesh)?))
                    }
                    _ => return Err("Flip requires a curve or mesh.".into()),
                };
                Ok(vec![result])
            },
        }),
        Arc::new(FnComponent {
            type_name: "project_to_cplane",
            label: "Project to CPlane",
            category: "Transform",
            inputs: || vec![geo_in(), plane_in()],
            outputs: geo_out,
            eval: |inputs, _| {
                let geometry = util::any(inputs, 0, "geometry")?;
                let plane = util::plane(inputs, 1, "plane")?;
                if plane.normal() == Vec3::ZERO {
                    return Err("Provide a valid projection plane.".into());
                }
                let transform = Mat4::project_to_plane(&plane);
                let projected = match geometry {
                    Value::Vector(point) => Value::Vector(transform.transform_point(*point)),
                    Value::Curve(curve) => {
                        Value::Curve(Arc::new(project_curve_to_plane(curve, &plane)?))
                    }
                    Value::Mesh(mesh) => {
                        let mut mesh = (**mesh).clone();
                        for point in &mut mesh.positions {
                            *point = transform.transform_point(*point);
                        }
                        mesh.recompute_normals();
                        Value::Mesh(Arc::new(mesh))
                    }
                    _ => return Err("ProjectToCPlane accepts points, curves, and meshes.".into()),
                };
                util::finite_geometry(&projected)?;
                Ok(vec![projected])
            },
        }),
        Arc::new(FnComponent {
            type_name: "block_definition",
            label: "Block Definition",
            category: "Transform",
            inputs: || {
                vec![
                    PortSpec::list("geometry", ValueKind::Any),
                    PortSpec::item_default(
                        "base point",
                        ValueKind::Vector,
                        Value::Vector(Vec3::ZERO),
                    ),
                ]
            },
            outputs: || vec![PortSpec::list("definition", ValueKind::Any)],
            eval: |inputs, _| {
                let geometry = util::list(inputs, 0, "geometry")?;
                let base = util::vector(inputs, 1, "base point")?;
                let transform = Mat4::translation(Vec3::ZERO - base);
                Ok(vec![Value::List(block_geometry(geometry, &transform)?)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "block_instance",
            label: "Block Instance",
            category: "Transform",
            inputs: || {
                vec![
                    PortSpec::list("definition", ValueKind::Any),
                    PortSpec::item_default(
                        "location",
                        ValueKind::Vector,
                        Value::Vector(Vec3::ZERO),
                    ),
                    PortSpec::item_default("angle", ValueKind::Number, Value::Number(0.0)),
                    PortSpec::item_default("scale", ValueKind::Number, Value::Number(1.0)),
                ]
            },
            outputs: || vec![PortSpec::list("instance", ValueKind::Any)],
            eval: |inputs, _| {
                let definition = util::list(inputs, 0, "definition")?;
                let location = util::vector(inputs, 1, "location")?;
                let angle = util::finite(inputs, 2, "angle")?;
                let scale = util::finite(inputs, 3, "scale")?;
                if !(1e-9..=1e6).contains(&scale) {
                    return Err("Block instance scale must be between 1e-9 and 1e6.".into());
                }
                let transform = Mat4::translation(location)
                    * Mat4::rotation_axis(Vec3::ZERO, Vec3::Z, angle)
                    * Mat4::scaling_uniform(Vec3::ZERO, scale);
                Ok(vec![Value::List(block_geometry(definition, &transform)?)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "move",
            label: "Move",
            category: "Transform",
            inputs: || {
                vec![
                    geo_in(),
                    PortSpec::item_default("motion", ValueKind::Vector, Value::Vector(Vec3::ZERO)),
                ]
            },
            outputs: geo_out,
            eval: |inputs, _| {
                let g = util::any(inputs, 0, "geometry")?;
                let motion = util::vector(inputs, 1, "motion")?;
                Ok(vec![transform_geo(g, &Mat4::translation(motion), "move")?])
            },
        }),
        // Rotation axis = plane origin + plane normal.
        Arc::new(FnComponent {
            type_name: "rotate",
            label: "Rotate",
            category: "Transform",
            inputs: || {
                vec![
                    geo_in(),
                    plane_in(),
                    PortSpec::item_default("angle", ValueKind::Number, Value::Number(0.0)),
                ]
            },
            outputs: geo_out,
            eval: |inputs, _| {
                let g = util::any(inputs, 0, "geometry")?;
                let plane = util::plane(inputs, 1, "plane")?;
                let angle = util::finite(inputs, 2, "angle")?;
                let m = Mat4::rotation_axis(plane.origin, plane.normal(), angle);
                Ok(vec![transform_geo(g, &m, "rotate")?])
            },
        }),
        Arc::new(FnComponent {
            type_name: "twist_mesh",
            label: "Twist Mesh",
            category: "Transform",
            inputs: || twist_inputs(ValueKind::Mesh, "mesh"),
            outputs: || vec![PortSpec::item("mesh", ValueKind::Mesh)],
            eval: |inputs, _| evaluate_twist(inputs),
        }),
        Arc::new(FnComponent {
            type_name: "twist_geometry",
            label: "Twist",
            category: "Transform",
            inputs: || twist_inputs(ValueKind::Any, "geometry"),
            outputs: geo_out,
            eval: |inputs, _| evaluate_twist(inputs),
        }),
        Arc::new(FnComponent {
            type_name: "taper_mesh",
            label: "Taper Mesh",
            category: "Transform",
            inputs: || taper_inputs(ValueKind::Mesh, "mesh"),
            outputs: || vec![PortSpec::item("mesh", ValueKind::Mesh)],
            eval: |inputs, _| evaluate_taper(inputs),
        }),
        Arc::new(FnComponent {
            type_name: "taper_geometry",
            label: "Taper",
            category: "Transform",
            inputs: || taper_inputs(ValueKind::Any, "geometry"),
            outputs: geo_out,
            eval: |inputs, _| evaluate_taper(inputs),
        }),
        Arc::new(FnComponent {
            type_name: "bend_mesh",
            label: "Bend Mesh",
            category: "Transform",
            inputs: || bend_inputs(ValueKind::Mesh, "mesh"),
            outputs: || vec![PortSpec::item("mesh", ValueKind::Mesh)],
            eval: |inputs, _| evaluate_bend(inputs),
        }),
        Arc::new(FnComponent {
            type_name: "bend_geometry",
            label: "Bend",
            category: "Transform",
            inputs: || bend_inputs(ValueKind::Any, "geometry"),
            outputs: geo_out,
            eval: |inputs, _| evaluate_bend(inputs),
        }),
        Arc::new(FnComponent {
            type_name: "flow_mesh",
            label: "Flow Mesh",
            category: "Transform",
            inputs: || flow_inputs(ValueKind::Mesh, "mesh"),
            outputs: || vec![PortSpec::item("mesh", ValueKind::Mesh)],
            eval: |inputs, _| evaluate_flow(inputs),
        }),
        Arc::new(FnComponent {
            type_name: "flow_geometry",
            label: "Flow",
            category: "Transform",
            inputs: || flow_inputs(ValueKind::Any, "geometry"),
            outputs: geo_out,
            eval: |inputs, _| evaluate_flow(inputs),
        }),
        Arc::new(FnComponent {
            type_name: "cage_control",
            label: "Cage",
            category: "Transform",
            inputs: cage_control_inputs,
            outputs: || vec![PortSpec::list("cage edges", ValueKind::Curve)],
            eval: |inputs, _| {
                let (bounds, controls) = cage_control_values(inputs)?;
                mantis_kernel::cage::Cage::new(bounds, controls)?;
                let edges = mantis_kernel::cage::CAGE_EDGES.map(|(a, b)| {
                    Value::Curve(Arc::new(mantis_kernel::Curve::Line {
                        a: controls[a],
                        b: controls[b],
                    }))
                });
                Ok(vec![Value::List(edges.into())])
            },
        }),
        Arc::new(FnComponent {
            type_name: "cage_edit_mesh",
            label: "Cage Edit Mesh",
            category: "Transform",
            inputs: || cage_inputs(ValueKind::Mesh, "mesh"),
            outputs: || vec![PortSpec::item("mesh", ValueKind::Mesh)],
            eval: |inputs, _| evaluate_cage(inputs),
        }),
        Arc::new(FnComponent {
            type_name: "cage_edit_geometry",
            label: "Cage Edit",
            category: "Transform",
            inputs: || cage_inputs(ValueKind::Any, "geometry"),
            outputs: geo_out,
            eval: |inputs, _| evaluate_cage(inputs),
        }),
        Arc::new(FnComponent {
            type_name: "stretch_mesh",
            label: "Stretch Mesh",
            category: "Transform",
            inputs: || stretch_inputs(ValueKind::Mesh, "mesh"),
            outputs: || vec![PortSpec::item("mesh", ValueKind::Mesh)],
            eval: |inputs, _| evaluate_stretch(inputs),
        }),
        Arc::new(FnComponent {
            type_name: "stretch_geometry",
            label: "Stretch",
            category: "Transform",
            inputs: || stretch_inputs(ValueKind::Any, "geometry"),
            outputs: geo_out,
            eval: |inputs, _| evaluate_stretch(inputs),
        }),
        Arc::new(FnComponent {
            type_name: "shear_geometry",
            label: "Shear",
            category: "Transform",
            inputs: || {
                vec![
                    geo_in(),
                    PortSpec::item("origin", ValueKind::Vector),
                    PortSpec::item("reference", ValueKind::Vector),
                    PortSpec::item_default("normal", ValueKind::Vector, Value::Vector(Vec3::Z)),
                    PortSpec::item("angle", ValueKind::Number),
                    PortSpec::item_default("rigid", ValueKind::Bool, Value::Bool(false)),
                ]
            },
            outputs: geo_out,
            eval: |inputs, _| {
                let geometry = util::any(inputs, 0, "geometry")?;
                let origin = util::vector(inputs, 1, "origin")?;
                let reference = util::vector(inputs, 2, "reference")?;
                let normal = util::vector(inputs, 3, "normal")?;
                let angle = util::finite(inputs, 4, "angle")?;
                let shear = Mat4::shear(origin, reference, normal, angle)?;
                let mapping = if util::boolean(inputs, 5, "rigid")? {
                    let bounds = geometry.geometry_bounds(None)?;
                    let center = bounds.center();
                    Mat4::translation(shear.transform_point(center) - center)
                } else {
                    shear
                };
                checked_transform(geometry, &mapping, "Shear")
            },
        }),
        Arc::new(FnComponent {
            type_name: "scale",
            label: "Scale",
            category: "Transform",
            inputs: || {
                vec![
                    geo_in(),
                    PortSpec::item_default("center", ValueKind::Vector, Value::Vector(Vec3::ZERO)),
                    PortSpec::item_default("factor", ValueKind::Number, Value::Number(1.0)),
                ]
            },
            outputs: geo_out,
            eval: |inputs, _| {
                let g = util::any(inputs, 0, "geometry")?;
                let center = util::vector(inputs, 1, "center")?;
                let factor = util::finite(inputs, 2, "factor")?;
                let m = Mat4::scaling_uniform(center, factor);
                Ok(vec![transform_geo(g, &m, "scale")?])
            },
        }),
        Arc::new(FnComponent {
            type_name: "orient_two",
            label: "Orient 2 Points",
            category: "Transform",
            inputs: || {
                vec![
                    geo_in(),
                    PortSpec::item("reference origin", ValueKind::Vector),
                    PortSpec::item("reference direction point", ValueKind::Vector),
                    PortSpec::item("target origin", ValueKind::Vector),
                    PortSpec::item("target direction point", ValueKind::Vector),
                    PortSpec::item_default("scale mode", ValueKind::Number, Value::Number(3.0)),
                ]
            },
            outputs: geo_out,
            eval: |inputs, _| {
                let geometry = util::any(inputs, 0, "geometry")?;
                let source = [
                    util::vector(inputs, 1, "reference origin")?,
                    util::vector(inputs, 2, "reference direction point")?,
                ];
                let target = [
                    util::vector(inputs, 3, "target origin")?,
                    util::vector(inputs, 4, "target direction point")?,
                ];
                let scale = match util::finite(inputs, 5, "scale mode")? {
                    0.0 => OrientScale::None,
                    1.0 => OrientScale::AlongAxis,
                    3.0 => OrientScale::Uniform,
                    _ => {
                        return Err("Use scale mode 0 (none), 1 (one axis), or 3 (uniform).".into())
                    }
                };
                let transform = orient_two(source, target, scale)?;
                checked_transform(geometry, &transform, "orient")
            },
        }),
        Arc::new(FnComponent {
            type_name: "orient_three",
            label: "Orient 3 Points",
            category: "Transform",
            inputs: || {
                vec![
                    geo_in(),
                    PortSpec::item("reference origin", ValueKind::Vector),
                    PortSpec::item("reference direction point", ValueKind::Vector),
                    PortSpec::item("reference plane point", ValueKind::Vector),
                    PortSpec::item("target origin", ValueKind::Vector),
                    PortSpec::item("target direction point", ValueKind::Vector),
                    PortSpec::item("target plane point", ValueKind::Vector),
                    PortSpec::item_default("scale mode", ValueKind::Number, Value::Number(0.0)),
                ]
            },
            outputs: geo_out,
            eval: |inputs, _| {
                let geometry = util::any(inputs, 0, "geometry")?;
                let source = [
                    util::vector(inputs, 1, "reference origin")?,
                    util::vector(inputs, 2, "reference direction point")?,
                    util::vector(inputs, 3, "reference plane point")?,
                ];
                let target = [
                    util::vector(inputs, 4, "target origin")?,
                    util::vector(inputs, 5, "target direction point")?,
                    util::vector(inputs, 6, "target plane point")?,
                ];
                let scale = match util::finite(inputs, 7, "scale mode")? {
                    0.0 => false,
                    3.0 => true,
                    _ => return Err("Use scale mode 0 (none) or 3 (uniform).".into()),
                };
                let transform = orient_three(source, target, scale)?;
                checked_transform(geometry, &transform, "orient three points")
            },
        }),
        Arc::new(FnComponent {
            type_name: "scale_axes",
            label: "Scale Axes",
            category: "Transform",
            inputs: || {
                vec![
                    geo_in(),
                    plane_in(),
                    PortSpec::item_default("x factor", ValueKind::Number, Value::Number(1.0)),
                    PortSpec::item_default("y factor", ValueKind::Number, Value::Number(1.0)),
                    PortSpec::item_default("z factor", ValueKind::Number, Value::Number(1.0)),
                ]
            },
            outputs: geo_out,
            eval: |inputs, _| {
                let geometry = util::any(inputs, 0, "geometry")?;
                let mut plane = util::plane(inputs, 1, "plane")?;
                let normal = plane.normal();
                plane.x_axis = plane.x_axis.normalized();
                plane.y_axis = normal.cross(plane.x_axis).normalized();
                if normal == Vec3::ZERO || plane.y_axis == Vec3::ZERO {
                    return Err("Provide a valid scaling plane.".into());
                }
                let factors = Vec3::new(
                    util::finite(inputs, 2, "x factor")?,
                    util::finite(inputs, 3, "y factor")?,
                    util::finite(inputs, 4, "z factor")?,
                );
                let transform = Mat4::scaling_in_plane(&plane, factors);
                checked_transform(geometry, &transform, "scale axes")
            },
        }),
        Arc::new(FnComponent {
            type_name: "mirror",
            label: "Mirror",
            category: "Transform",
            inputs: || vec![geo_in(), plane_in()],
            outputs: geo_out,
            eval: |inputs, _| {
                let g = util::any(inputs, 0, "geometry")?;
                let plane = util::plane(inputs, 1, "plane")?;
                Ok(vec![transform_geo(g, &Mat4::mirror(&plane), "mirror")?])
            },
        }),
        Arc::new(FnComponent {
            type_name: "array_linear",
            label: "Linear Array",
            category: "Transform",
            inputs: || {
                vec![
                    geo_in(),
                    PortSpec::item_default("motion", ValueKind::Vector, Value::Vector(Vec3::X)),
                    PortSpec::item_default("count", ValueKind::Number, Value::Number(5.0)),
                ]
            },
            outputs: geo_out,
            eval: |inputs, _| {
                let g = util::any(inputs, 0, "geometry")?;
                let motion = util::vector(inputs, 1, "motion")?;
                let count = array_count(inputs, 2, g)?;
                let mut copies = Vec::with_capacity(count);
                for i in 0..count {
                    // The first item is the original and shares its geometry.
                    let copy = if i == 0 {
                        g.clone()
                    } else {
                        let offset = motion * i as f64;
                        if !offset.is_finite() {
                            return Err("array_linear: translation overflow".into());
                        }
                        transform_geo(g, &Mat4::translation(offset), "array_linear")?
                    };
                    util::finite_geometry(&copy)?;
                    copies.push(copy);
                }
                Ok(vec![Value::List(copies)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "orient_on_surface",
            label: "Orient on Surface",
            category: "Transform",
            inputs: || {
                vec![
                    geo_in(),
                    PortSpec::item("surface mesh", ValueKind::Mesh),
                    PortSpec::item("target XYZ", ValueKind::Vector),
                    plane_in(),
                    PortSpec::item_default("uniform scale", ValueKind::Number, Value::Number(1.0)),
                    PortSpec::item_default("flip", ValueKind::Bool, Value::Bool(false)),
                    PortSpec::item_default("rotation", ValueKind::Number, Value::Number(0.0)),
                    PortSpec::item_default("smooth normal", ValueKind::Bool, Value::Bool(false)),
                ]
            },
            outputs: geo_out,
            eval: |inputs, _| {
                let geometry = util::any(inputs, 0, "geometry")?;
                let mesh = util::mesh(inputs, 1, "surface mesh")?;
                let target = util::vector(inputs, 2, "target XYZ")?;
                let plane = util::plane(inputs, 3, "plane")?;
                let scale = util::finite(inputs, 4, "uniform scale")?;
                let flip = util::boolean(inputs, 5, "flip")?;
                let rotation = util::finite(inputs, 6, "rotation")?;
                let smooth = util::boolean(inputs, 7, "smooth normal")?;
                let transform = mantis_kernel::mesh_pull::orient_on_mesh(
                    &mesh, &plane, target, scale, flip, rotation, smooth,
                )?;
                checked_transform(geometry, &transform, "OrientOnSrf")
            },
        }),
        Arc::new(FnComponent {
            type_name: "orient_on_curve",
            label: "Orient on Curve",
            category: "Transform",
            inputs: || {
                vec![
                    geo_in(),
                    PortSpec::item("path", ValueKind::Curve),
                    PortSpec::item("arc length fraction", ValueKind::Number),
                    plane_in(),
                    PortSpec::item_default("perpendicular", ValueKind::Bool, Value::Bool(false)),
                    PortSpec::item_default("flip", ValueKind::Bool, Value::Bool(false)),
                    PortSpec::item_default("rotation", ValueKind::Number, Value::Number(0.0)),
                ]
            },
            outputs: geo_out,
            eval: |inputs, _| {
                let geometry = util::any(inputs, 0, "geometry")?;
                let path = util::curve(inputs, 1, "path")?;
                let fraction = util::finite(inputs, 2, "arc length fraction")?;
                let plane = util::plane(inputs, 3, "plane")?;
                let perpendicular = util::boolean(inputs, 4, "perpendicular")?;
                let flip = util::boolean(inputs, 5, "flip")?;
                let rotation = util::finite(inputs, 6, "rotation")?;
                let transform =
                    path.orient_on_curve(fraction, &plane, perpendicular, flip, rotation)?;
                checked_transform(geometry, &transform, "OrientOnCrv")
            },
        }),
        Arc::new(FnComponent {
            type_name: "array_curve",
            label: "Array Along Curve",
            category: "Transform",
            inputs: || {
                vec![
                    PortSpec::list("geometry", ValueKind::Any),
                    PortSpec::item("path", ValueKind::Curve),
                    PortSpec::item_default("count", ValueKind::Number, Value::Number(5.0)),
                    PortSpec::item_default("distance", ValueKind::Number, Value::Number(0.0)),
                    PortSpec::item_default("orientation", ValueKind::Number, Value::Number(0.0)),
                    PortSpec::item_default("base point", ValueKind::Any, Value::Null),
                    plane_in(),
                    PortSpec::item_default("reverse", ValueKind::Bool, Value::Bool(false)),
                ]
            },
            outputs: || vec![PortSpec::list("copies", ValueKind::Any)],
            eval: |inputs, _| {
                let geometry = util::list(inputs, 0, "geometry")?;
                if geometry.is_empty() {
                    return Err("ArrayCrv needs at least one object.".into());
                }
                let path = util::curve(inputs, 1, "path")?;
                let distance = util::finite(inputs, 3, "distance")?;
                let spacing = if distance != 0.0 {
                    ArrayCurveSpacing::Distance(distance)
                } else {
                    ArrayCurveSpacing::Count(util::count(
                        inputs,
                        2,
                        "count",
                        MAX_CURVE_ARRAY_COUNT,
                    )?)
                };
                let orientation = match util::finite(inputs, 4, "orientation")? {
                    0.0 => ArrayCurveOrientation::NoRotation,
                    1.0 => ArrayCurveOrientation::Freeform,
                    2.0 => ArrayCurveOrientation::Roadlike,
                    3.0 => ArrayCurveOrientation::Stairlike,
                    _ => return Err("ArrayCrv orientation must be 0 (no rotation), 1 (freeform), 2 (roadlike), or 3 (stairlike).".into()),
                };
                let base = match inputs.get(5) {
                    None | Some(Value::Null) => None,
                    _ => Some(util::vector(inputs, 5, "base point")?),
                };
                let plane = util::plane(inputs, 6, "plane")?;
                let reversed;
                let curve = if util::boolean(inputs, 7, "reverse")? {
                    reversed = path.reversed()?;
                    &reversed
                } else {
                    path.as_ref()
                };
                let placements = curve.array_transforms(spacing, orientation, base, &plane)?;
                let bytes = geometry.iter().try_fold(0usize, |sum, value| {
                    util::finite_geometry(value)?;
                    Ok::<usize, String>(
                        sum.saturating_add(analysis::approx_size(value).saturating_add(128)),
                    )
                })?;
                if bytes.saturating_mul(placements.len()) > MAX_GEOMETRY_TRANSFORM_BYTES {
                    return Err(
                        "ArrayCrv output would exceed 64 MiB. Reduce count or mesh resolution."
                            .into(),
                    );
                }
                let mut copies = Vec::with_capacity(placements.len() * geometry.len());
                for placement in placements {
                    for source in geometry {
                        let copy = transform_geo(source, &placement, "ArrayCrv")?;
                        util::finite_geometry(&copy)?;
                        copies.push(copy);
                    }
                }
                Ok(vec![Value::List(copies)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "array_polar",
            label: "Polar Array",
            category: "Transform",
            inputs: || {
                vec![
                    geo_in(),
                    plane_in(),
                    PortSpec::item_default("count", ValueKind::Number, Value::Number(6.0)),
                    PortSpec::item_default(
                        "angle",
                        ValueKind::Number,
                        Value::Number(std::f64::consts::TAU),
                    ),
                ]
            },
            outputs: geo_out,
            eval: |inputs, _| {
                let g = util::any(inputs, 0, "geometry")?;
                let plane = util::plane(inputs, 1, "plane")?;
                let count = array_count(inputs, 2, g)?;
                let angle = util::finite(inputs, 3, "angle")?;
                if angle.abs() > std::f64::consts::TAU + 1e-10 {
                    return Err("array_polar: angle must be within -2π..2π radians".into());
                }
                let axis = plane.normal();
                if !axis.is_finite() || axis.length() < 1e-12 {
                    return Err("array_polar: plane must have a nonzero normal".into());
                }
                // A full circle excludes the coincident final copy; a partial
                // sweep includes both ends, matching Rhino's fill-angle mode.
                let full_circle = (angle.abs() - std::f64::consts::TAU).abs() < 1e-10;
                let divisions = if full_circle {
                    count
                } else {
                    count.saturating_sub(1)
                }
                .max(1);
                let mut copies = Vec::with_capacity(count);
                for i in 0..count {
                    let copy = if i == 0 {
                        g.clone()
                    } else {
                        let rotation = angle * (i as f64 / divisions as f64);
                        let matrix = Mat4::rotation_axis(plane.origin, axis, rotation);
                        transform_geo(g, &matrix, "array_polar")?
                    };
                    util::finite_geometry(&copy)?;
                    copies.push(copy);
                }
                Ok(vec![Value::List(copies)])
            },
        }),
    ]
}
