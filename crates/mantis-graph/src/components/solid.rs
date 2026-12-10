//! Polygonal mesh solid operations. These deliberately expose Mesh ports so
//! they cannot be mistaken for exact trimmed NURBS/B-rep modeling.

use super::{util, FnComponent};
use crate::component::{Component, PortSpec};
use crate::value::{ParamValue, Value, ValueKind};
use mantis_kernel::{
    solid::{self, BooleanOp},
    Curve, Mesh, Plane, Vec3,
};
use std::sync::Arc;

fn tolerance() -> PortSpec {
    PortSpec::item_default("tolerance", ValueKind::Number, Value::Number(1e-7))
}
fn plane() -> PortSpec {
    PortSpec::item_default("plane", ValueKind::Plane, Value::Plane(Plane::world_xy()))
}
fn boolean_inputs() -> Vec<PortSpec> {
    vec![
        PortSpec::item("a", ValueKind::Mesh),
        PortSpec::item("b", ValueKind::Mesh),
        tolerance(),
    ]
}
fn mesh_output() -> Vec<PortSpec> {
    vec![PortSpec::item("mesh", ValueKind::Mesh)]
}
fn boolean(inputs: &[Value], operation: BooleanOp) -> Result<Vec<Value>, String> {
    let a = util::mesh(inputs, 0, "a")?;
    let b = util::mesh(inputs, 1, "b")?;
    let tolerance = util::finite(inputs, 2, "tolerance")?;
    Ok(vec![Value::Mesh(Arc::new(solid::boolean(
        &a, &b, operation, tolerance,
    )?))])
}

fn curve_output() -> Vec<PortSpec> {
    vec![PortSpec::list("curves", ValueKind::Curve)]
}

fn curve_list(curves: Vec<Curve>) -> Value {
    Value::List(
        curves
            .into_iter()
            .map(|curve| Value::Curve(Arc::new(curve)))
            .collect(),
    )
}

fn curves(curves: Vec<Curve>) -> Vec<Value> {
    vec![curve_list(curves)]
}

fn drawing_meshes(inputs: &[Value]) -> Result<Vec<&Mesh>, String> {
    util::list(inputs, 0, "meshes")?
        .iter()
        .map(|value| match value {
            Value::Mesh(mesh) => Ok(mesh.as_ref()),
            _ => Err("Make2D expects mesh geometry".into()),
        })
        .collect()
}

pub(crate) fn all() -> Vec<Arc<dyn Component>> {
    vec![
        Arc::new(FnComponent {
            type_name: "rebuild_mesh_normals",
            label: "Rebuild Mesh Normals",
            category: "Surface",
            inputs: || vec![PortSpec::item("mesh", ValueKind::Mesh)],
            outputs: mesh_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                Ok(vec![Value::Mesh(Arc::new(solid::rebuild_mesh_normals(
                    &mesh,
                )?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "unify_mesh_normals",
            label: "Unify Mesh Normals",
            category: "Surface",
            inputs: || vec![PortSpec::item("mesh", ValueKind::Mesh), tolerance()],
            outputs: mesh_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let tolerance = util::finite(inputs, 1, "tolerance")?;
                Ok(vec![Value::Mesh(Arc::new(solid::unify_mesh_normals(
                    &mesh, tolerance,
                )?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "join_meshes",
            label: "Join Meshes",
            category: "Surface",
            inputs: || vec![PortSpec::list("meshes", ValueKind::Mesh)],
            outputs: mesh_output,
            eval: |inputs, _| {
                let meshes: Vec<_> = util::list(inputs, 0, "meshes")?
                    .iter()
                    .map(|value| match value {
                        Value::Mesh(mesh) => Ok(mesh.as_ref()),
                        _ => Err("Join Meshes requires only meshes."),
                    })
                    .collect::<Result<_, _>>()?;
                Ok(vec![Value::Mesh(Arc::new(solid::join_meshes(&meshes)?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "smooth_mesh",
            label: "Smooth Mesh",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("mesh", ValueKind::Mesh),
                    PortSpec::item_default("factor", ValueKind::Number, Value::Number(0.3)),
                    PortSpec::item_default("steps", ValueKind::Number, Value::Number(1.0)),
                    PortSpec::item_default(
                        "axes",
                        ValueKind::Vector,
                        Value::Vector(Vec3::new(1.0, 1.0, 1.0)),
                    ),
                    PortSpec::item_default("fix_boundaries", ValueKind::Bool, Value::Bool(true)),
                ]
            },
            outputs: mesh_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let factor = util::finite(inputs, 1, "factor")?;
                let steps = util::finite(inputs, 2, "steps")?;
                let mask = util::vector(inputs, 3, "axes")?;
                let boundary = util::boolean(inputs, 4, "fix boundaries")?;
                if !(1.0..=64.0).contains(&steps) || steps.fract() != 0.0 {
                    return Err("Smooth steps must be a whole number from 1 to 64.".into());
                }
                let axes = [mask.x, mask.y, mask.z];
                if axes.iter().any(|&value| !matches!(value, 0.0 | 1.0)) {
                    return Err(
                        "Smooth axes must use 1 to enable an axis or 0 to disable it.".into(),
                    );
                }
                Ok(vec![Value::Mesh(Arc::new(solid::smooth_mesh(
                    &mesh,
                    factor,
                    steps as usize,
                    axes.map(|value| value == 1.0),
                    boundary,
                )?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "reduce_mesh",
            label: "Reduce Mesh",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("mesh", ValueKind::Mesh),
                    PortSpec::item("amount", ValueKind::Number),
                    PortSpec::item_default("by_percent", ValueKind::Bool, Value::Bool(false)),
                    PortSpec::item_default("planar_only", ValueKind::Bool, Value::Bool(false)),
                ]
            },
            outputs: mesh_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let amount = util::finite(inputs, 1, "reduction amount")?;
                let by_percent = util::boolean(inputs, 2, "reduce by percent")?;
                let planar_only = util::boolean(inputs, 3, "planar only")?;
                let target = if by_percent {
                    if !(0.0 < amount && amount < 100.0) {
                        return Err(
                            "Reduction percentage must be greater than 0 and less than 100.".into(),
                        );
                    }
                    let count = mesh.triangle_count() as f64;
                    (count * (1.0 - amount / 100.0)).ceil().max(1.0) as usize
                } else {
                    if !(1.0..=mesh.triangle_count() as f64).contains(&amount)
                        || amount.fract() != 0.0
                    {
                        return Err("Target triangle count must be a positive whole number within the current mesh size.".into());
                    }
                    amount as usize
                };
                Ok(vec![Value::Mesh(Arc::new(solid::reduce_mesh(
                    &mesh,
                    target,
                    planar_only,
                )?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "cull_degenerate_mesh_faces",
            label: "Cull Degenerate Mesh Faces",
            category: "Surface",
            inputs: || vec![PortSpec::item("mesh", ValueKind::Mesh)],
            outputs: mesh_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                Ok(vec![Value::Mesh(Arc::new(
                    solid::cull_degenerate_mesh_faces(&mesh)?,
                ))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "extract_duplicate_mesh_faces",
            label: "Extract Duplicate Mesh Faces",
            category: "Surface",
            inputs: || vec![PortSpec::item("mesh", ValueKind::Mesh), tolerance()],
            outputs: || vec![PortSpec::list("remaining, duplicates", ValueKind::Mesh)],
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let tolerance = util::finite(inputs, 1, "tolerance")?;
                let (remaining, duplicates) =
                    solid::extract_duplicate_mesh_faces(&mesh, tolerance)?;
                Ok(vec![Value::List(
                    std::iter::once(remaining)
                        .chain(duplicates)
                        .map(|mesh| Value::Mesh(Arc::new(mesh)))
                        .collect(),
                )])
            },
        }),
        Arc::new(FnComponent {
            type_name: "extract_nonmanifold_mesh_faces",
            label: "Extract Non-Manifold Mesh Faces",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("mesh", ValueKind::Mesh),
                    PortSpec::item_default(
                        "minimum_face_count",
                        ValueKind::Number,
                        Value::Number(3.0),
                    ),
                    PortSpec::item_default("hanging_only", ValueKind::Bool, Value::Bool(false)),
                    tolerance(),
                ]
            },
            outputs: || {
                vec![PortSpec::list(
                    "remaining, non-manifold faces",
                    ValueKind::Mesh,
                )]
            },
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let minimum = util::finite(inputs, 1, "minimum face count")?;
                if !(3.0..=f64::from(u32::MAX)).contains(&minimum) || minimum.fract() != 0.0 {
                    return Err("MinimumFaceCount must be a whole number of at least 3.".into());
                }
                let hanging_only = util::boolean(inputs, 2, "hanging faces only")?;
                let tolerance = util::finite(inputs, 3, "tolerance")?;
                Ok(vec![Value::List(
                    solid::extract_nonmanifold_mesh_faces(
                        &mesh,
                        minimum as usize,
                        hanging_only,
                        tolerance,
                    )?
                    .into_iter()
                    .map(|mesh| Value::Mesh(Arc::new(mesh)))
                    .collect(),
                )])
            },
        }),
        Arc::new(FnComponent {
            type_name: "weld_mesh",
            label: "Weld Mesh",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("mesh", ValueKind::Mesh),
                    PortSpec::item_default(
                        "angle",
                        ValueKind::Number,
                        Value::Number(30.0_f64.to_radians()),
                    ),
                    tolerance(),
                ]
            },
            outputs: mesh_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let angle = util::finite(inputs, 1, "angle")?;
                let tolerance = util::finite(inputs, 2, "tolerance")?;
                Ok(vec![Value::Mesh(Arc::new(solid::weld_mesh(
                    &mesh, angle, tolerance,
                )?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "unweld_mesh",
            label: "Unweld Mesh",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("mesh", ValueKind::Mesh),
                    PortSpec::item_default(
                        "angle",
                        ValueKind::Number,
                        Value::Number(30.0_f64.to_radians()),
                    ),
                    PortSpec::item_default("modify_normals", ValueKind::Bool, Value::Bool(true)),
                ]
            },
            outputs: mesh_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let angle = util::finite(inputs, 1, "angle")?;
                let modify_normals = util::boolean(inputs, 2, "modify normals")?;
                Ok(vec![Value::Mesh(Arc::new(solid::unweld_mesh(
                    &mesh,
                    angle,
                    modify_normals,
                )?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "split_disjoint_mesh",
            label: "Split Disjoint Mesh",
            category: "Surface",
            inputs: || vec![PortSpec::item("mesh", ValueKind::Mesh), tolerance()],
            outputs: || vec![PortSpec::list("meshes", ValueKind::Mesh)],
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let tolerance = util::finite(inputs, 1, "tolerance")?;
                Ok(vec![Value::List(
                    solid::split_disjoint_mesh(&mesh, tolerance)?
                        .into_iter()
                        .map(|mesh| Value::Mesh(Arc::new(mesh)))
                        .collect(),
                )])
            },
        }),
        Arc::new(FnComponent {
            type_name: "mesh_border",
            label: "Mesh Border",
            category: "Surface",
            inputs: || vec![PortSpec::item("mesh", ValueKind::Mesh), tolerance()],
            outputs: curve_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let tolerance = util::finite(inputs, 1, "tolerance")?;
                Ok(curves(solid::mesh_border(&mesh, tolerance)?))
            },
        }),
        Arc::new(FnComponent {
            type_name: "mesh_wireframe",
            label: "Mesh Wireframe",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("mesh", ValueKind::Mesh),
                    PortSpec::item_default("all edges", ValueKind::Bool, Value::Bool(false)),
                    tolerance(),
                ]
            },
            outputs: curve_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let all_edges = util::boolean(inputs, 1, "all edges")?;
                let tolerance = util::finite(inputs, 2, "tolerance")?;
                Ok(curves(solid::mesh_wireframe(&mesh, all_edges, tolerance)?))
            },
        }),
        Arc::new(FnComponent {
            type_name: "mesh_make_2d",
            label: "Mesh Make2D",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::list("meshes", ValueKind::Mesh),
                    plane(),
                    PortSpec::item_default(
                        "drawing offset",
                        ValueKind::Vector,
                        Value::Vector(Vec3::ZERO),
                    ),
                    tolerance(),
                ]
            },
            outputs: curve_output,
            eval: |inputs, params| {
                let meshes = drawing_meshes(inputs)?;
                let plane = util::plane(inputs, 1, "plane")?;
                let offset = util::vector(inputs, 2, "drawing offset")?;
                let tolerance = util::finite(inputs, 3, "tolerance")?;
                let draw = if params
                    .get("hidden")
                    .and_then(ParamValue::as_bool)
                    .unwrap_or_default()
                {
                    solid::mesh_make_2d_hidden
                } else {
                    solid::mesh_make_2d
                };
                Ok(curves(draw(&meshes, plane, offset, tolerance)?))
            },
        }),
        Arc::new(FnComponent {
            type_name: "mesh_make_2d_perspective",
            label: "Mesh Make2D Perspective",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::list("meshes", ValueKind::Mesh),
                    plane(),
                    PortSpec::item_default(
                        "drawing offset",
                        ValueKind::Vector,
                        Value::Vector(Vec3::ZERO),
                    ),
                    PortSpec::item_default(
                        "focus distance",
                        ValueKind::Number,
                        Value::Number(10.0),
                    ),
                    PortSpec::item_default("near plane", ValueKind::Number, Value::Number(0.05)),
                    tolerance(),
                ]
            },
            outputs: curve_output,
            eval: |inputs, params| {
                let meshes = drawing_meshes(inputs)?;
                let camera = solid::DrawingPerspective {
                    frame: util::plane(inputs, 1, "eye frame")?,
                    focus: util::finite(inputs, 3, "focus distance")?,
                    near: util::finite(inputs, 4, "near plane")?,
                };
                let offset = util::vector(inputs, 2, "drawing offset")?;
                let tolerance = util::finite(inputs, 5, "tolerance")?;
                let hidden = params
                    .get("hidden")
                    .and_then(ParamValue::as_bool)
                    .unwrap_or_default();
                Ok(curves(solid::mesh_make_2d_perspective(
                    &meshes, camera, offset, hidden, tolerance,
                )?))
            },
        }),
        Arc::new(FnComponent {
            type_name: "mesh_make_2d_layout",
            label: "Mesh Make2D Layout",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::list("meshes", ValueKind::Mesh),
                    PortSpec::item_default(
                        "drawing offset",
                        ValueKind::Vector,
                        Value::Vector(Vec3::ZERO),
                    ),
                    tolerance(),
                ]
            },
            outputs: || {
                ["front", "top", "side", "isometric"]
                    .into_iter()
                    .map(|name| PortSpec::list(name, ValueKind::Curve))
                    .collect()
            },
            eval: |inputs, params| {
                let meshes = drawing_meshes(inputs)?;
                let offset = util::vector(inputs, 1, "drawing offset")?;
                let tolerance = util::finite(inputs, 2, "tolerance")?;
                let hidden = params
                    .get("hidden")
                    .and_then(ParamValue::as_bool)
                    .unwrap_or_default();
                let layout = if params
                    .get("first_angle")
                    .and_then(ParamValue::as_bool)
                    .unwrap_or_default()
                {
                    solid::DrawingLayout::FirstAngle
                } else {
                    solid::DrawingLayout::ThirdAngle
                };
                Ok(
                    solid::mesh_make_2d_layout(&meshes, offset, layout, hidden, tolerance)?
                        .into_iter()
                        .map(curve_list)
                        .collect(),
                )
            },
        }),
        Arc::new(FnComponent {
            type_name: "mesh_section",
            label: "Mesh Section",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("mesh", ValueKind::Mesh),
                    plane(),
                    tolerance(),
                ]
            },
            outputs: curve_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let plane = util::plane(inputs, 1, "plane")?;
                let tolerance = util::finite(inputs, 2, "tolerance")?;
                Ok(curves(
                    solid::MeshSections::new(&mesh, tolerance)?.section(&plane)?,
                ))
            },
        }),
        Arc::new(FnComponent {
            type_name: "mesh_contours",
            label: "Mesh Contours",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("mesh", ValueKind::Mesh),
                    plane(),
                    PortSpec::item_default("spacing", ValueKind::Number, Value::Number(1.0)),
                    tolerance(),
                ]
            },
            outputs: curve_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let plane = util::plane(inputs, 1, "base plane")?;
                let spacing = util::finite(inputs, 2, "spacing")?;
                let tolerance = util::finite(inputs, 3, "tolerance")?;
                Ok(curves(
                    solid::MeshSections::new(&mesh, tolerance)?.contours(&plane, spacing)?,
                ))
            },
        }),
        Arc::new(FnComponent {
            type_name: "offset_mesh",
            label: "Offset Mesh",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("mesh", ValueKind::Mesh),
                    PortSpec::item_default("distance", ValueKind::Number, Value::Number(1.0)),
                    PortSpec::item_default("solid", ValueKind::Bool, Value::Bool(false)),
                    tolerance(),
                ]
            },
            outputs: mesh_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let distance = util::finite(inputs, 1, "distance")?;
                let solid = util::boolean(inputs, 2, "solid")?;
                let tolerance = util::finite(inputs, 3, "tolerance")?;
                Ok(vec![Value::Mesh(Arc::new(solid::offset_mesh(
                    &mesh, distance, solid, tolerance,
                )?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "fill_mesh_hole",
            label: "Fill Mesh Hole",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("mesh", ValueKind::Mesh),
                    PortSpec::item_default("near", ValueKind::Any, Value::Null),
                    tolerance(),
                ]
            },
            outputs: mesh_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let guide = match inputs.get(1) {
                    Some(Value::Null) | None => None,
                    _ => Some(util::vector(inputs, 1, "point near the hole")?),
                };
                let tolerance = util::finite(inputs, 2, "tolerance")?;
                Ok(vec![Value::Mesh(Arc::new(solid::fill_mesh_hole(
                    &mesh, guide, tolerance,
                )?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "fill_mesh_holes",
            label: "Fill Mesh Holes",
            category: "Surface",
            inputs: || vec![PortSpec::item("mesh", ValueKind::Mesh), tolerance()],
            outputs: mesh_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let tolerance = util::finite(inputs, 1, "tolerance")?;
                Ok(vec![Value::Mesh(Arc::new(solid::fill_mesh_holes(
                    &mesh, tolerance,
                )?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "cap_planar_holes",
            label: "Cap Planar Holes",
            category: "Surface",
            inputs: || vec![PortSpec::item("mesh", ValueKind::Mesh), tolerance()],
            outputs: mesh_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let tolerance = util::finite(inputs, 1, "tolerance")?;
                Ok(vec![Value::Mesh(Arc::new(solid::cap_planar_holes(
                    &mesh, tolerance,
                )?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "mesh_boolean_union",
            label: "Mesh Boolean Union",
            category: "Surface",
            inputs: boolean_inputs,
            outputs: mesh_output,
            eval: |inputs, _| boolean(inputs, BooleanOp::Union),
        }),
        Arc::new(FnComponent {
            type_name: "mesh_boolean_difference",
            label: "Mesh Boolean Difference",
            category: "Surface",
            inputs: boolean_inputs,
            outputs: mesh_output,
            eval: |inputs, _| boolean(inputs, BooleanOp::Difference),
        }),
        Arc::new(FnComponent {
            type_name: "mesh_boolean_intersection",
            label: "Mesh Boolean Intersection",
            category: "Surface",
            inputs: boolean_inputs,
            outputs: mesh_output,
            eval: |inputs, _| boolean(inputs, BooleanOp::Intersection),
        }),
        Arc::new(FnComponent {
            type_name: "mesh_boolean_split",
            label: "Mesh Boolean Split",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("target", ValueKind::Mesh),
                    PortSpec::item("cutter", ValueKind::Mesh),
                    tolerance(),
                ]
            },
            outputs: || vec![PortSpec::list("outside, inside", ValueKind::Mesh)],
            eval: |inputs, _| {
                let target = util::mesh(inputs, 0, "target")?;
                let cutter = util::mesh(inputs, 1, "cutter")?;
                let tolerance = util::finite(inputs, 2, "tolerance")?;
                let (outside, inside) = solid::split_boolean(&target, &cutter, tolerance)?;
                Ok(vec![Value::List(vec![
                    Value::Mesh(Arc::new(outside)),
                    Value::Mesh(Arc::new(inside)),
                ])])
            },
        }),
        Arc::new(FnComponent {
            type_name: "mesh_split_plane",
            label: "Mesh Split Plane",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("mesh", ValueKind::Mesh),
                    plane(),
                    tolerance(),
                ]
            },
            outputs: || {
                vec![
                    PortSpec::item("negative", ValueKind::Mesh),
                    PortSpec::item("positive", ValueKind::Mesh),
                ]
            },
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let plane = util::plane(inputs, 1, "plane")?;
                let tolerance = util::finite(inputs, 2, "tolerance")?;
                let (negative, positive) = solid::split_plane(&mesh, &plane, tolerance)?;
                Ok(vec![
                    Value::Mesh(Arc::new(negative)),
                    Value::Mesh(Arc::new(positive)),
                ])
            },
        }),
        Arc::new(FnComponent {
            type_name: "mesh_trim_plane",
            label: "Mesh Trim Plane",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("mesh", ValueKind::Mesh),
                    plane(),
                    PortSpec::item_default("keep_positive", ValueKind::Bool, Value::Bool(false)),
                    tolerance(),
                ]
            },
            outputs: mesh_output,
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "mesh")?;
                let plane = util::plane(inputs, 1, "plane")?;
                let keep_positive = util::boolean(inputs, 2, "keep_positive")?;
                let tolerance = util::finite(inputs, 3, "tolerance")?;
                let (negative, positive) = solid::split_plane(&mesh, &plane, tolerance)?;
                Ok(vec![Value::Mesh(Arc::new(if keep_positive {
                    positive
                } else {
                    negative
                }))])
            },
        }),
    ]
}
