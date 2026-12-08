use super::{util, FnComponent};
use crate::component::{Component, PortSpec};
use crate::value::{Value, ValueKind};
use mantis_kernel::curve::{curve_intersections, cut_curve, CurveIntersection};
use mantis_kernel::curve_corner::{fillet_corners, fillet_curves, line_corner, LineCorner};
use mantis_kernel::curve_extend::{extend_curve, ExtendEnd};
use mantis_kernel::curve_offset::{offset_curve, OffsetCorner};
use mantis_kernel::mesh_projection::MeshProjection;
use mantis_kernel::mesh_pull::MeshPull;
use mantis_kernel::{Curve, Vec3};
use std::sync::Arc;

const MAX_CURVES: usize = 32;

fn tolerance() -> PortSpec {
    PortSpec::item_default("tolerance", ValueKind::Number, Value::Number(1e-6))
}

fn corner_result(
    inputs: &[Value],
    corner: LineCorner,
    tolerance_index: usize,
) -> Result<Vec<Value>, String> {
    let first = util::curve(inputs, 0, "first")?;
    let second = util::curve(inputs, 1, "second")?;
    let tolerance = util::finite(inputs, tolerance_index, "tolerance")?;
    let curve = match corner {
        LineCorner::Fillet { radius } => fillet_curves(&first, &second, radius, tolerance)?,
        LineCorner::Chamfer { .. } => line_corner(&first, &second, corner, tolerance)?,
    };
    let value = Value::Curve(Arc::new(curve));
    util::finite_geometry(&value)?;
    Ok(vec![value])
}

fn checked_curves<'a>(values: &'a [Value], name: &str) -> Result<Vec<&'a Curve>, String> {
    if values.is_empty() || values.len() > MAX_CURVES {
        return Err(format!("Provide from 1 to {MAX_CURVES} {name}."));
    }
    let mut bytes = 0usize;
    values
        .iter()
        .map(|value| {
            let Value::Curve(curve) = value else {
                return Err(format!("The {name} input needs curves."));
            };
            util::finite_geometry(value)?;
            bytes = bytes.saturating_add(curve.approx_byte_size());
            if bytes > 16 * 1024 * 1024 {
                return Err(format!("The {name} input exceeds 16 MiB of curve data."));
            }
            Ok(curve.as_ref())
        })
        .collect()
}

fn cut(inputs: &[Value], discard: Option<f64>) -> Result<Vec<Value>, String> {
    let targets = checked_curves(util::list(inputs, 0, "targets")?, "targets")?;
    let cutters = checked_curves(util::list(inputs, 1, "cutters")?, "cutters")?;
    let tolerance = util::finite(inputs, 2, "tolerance")?;
    let mut parts = Vec::new();
    let mut changed = false;
    for target in targets {
        if let Some(result) = cut_curve(target, &cutters, tolerance, discard)? {
            changed = true;
            for curve in result {
                let value = Value::Curve(Arc::new(curve));
                util::finite_geometry(&value)?;
                parts.push(value);
            }
        } else {
            parts.push(Value::Curve(Arc::new(target.clone())));
        }
    }
    if !changed {
        return Err(
            "The cutters did not divide any target. Check 3-D crossings and curve endpoints."
                .into(),
        );
    }
    Ok(vec![Value::List(parts)])
}

fn map_to_mesh(
    sources: &[Value],
    verb: &str,
    empty_result: &str,
    mut operation: impl FnMut(&Value) -> Result<Vec<Value>, String>,
) -> Result<Vec<Value>, String> {
    if sources.is_empty() || sources.len() > MAX_CURVES {
        return Err(format!("{verb} requires 1 to {MAX_CURVES} sources."));
    }
    let mut result = Vec::new();
    for source in sources {
        util::finite_geometry(source)?;
        result.extend(operation(source)?);
        if result.len() > 8192 {
            return Err(format!("{verb} exceeds the output item limit."));
        }
    }
    if result.is_empty() {
        return Err(empty_result.into());
    }
    Ok(vec![Value::List(result)])
}

pub(crate) fn all() -> Vec<Arc<dyn Component>> {
    vec![
        Arc::new(FnComponent {
            type_name: "pull_onto_mesh",
            label: "Pull Onto Mesh",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("target", ValueKind::Mesh),
                    PortSpec::list("geometry", ValueKind::Any),
                    PortSpec::item_default("samples", ValueKind::Number, Value::Number(64.0)),
                    tolerance(),
                ]
            },
            outputs: || vec![PortSpec::list("pulled geometry", ValueKind::Any)],
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "target mesh")?;
                let sources = util::list(inputs, 1, "source geometry")?;
                let samples = util::count(inputs, 2, "samples", 2048)?;
                let tolerance = util::finite(inputs, 3, "tolerance")?;
                let mut pull = MeshPull::new(&mesh, tolerance)?;
                map_to_mesh(
                    sources,
                    "Pull",
                    "No curves remain after pulling onto the mesh.",
                    |source| match source {
                        Value::Vector(point) => Ok(vec![Value::Vector(pull.point(*point)?)]),
                        Value::Curve(curve) => Ok(pull
                            .curve(curve, samples)?
                            .into_iter()
                            .map(|curve| Value::Curve(Arc::new(curve)))
                            .collect()),
                        _ => Err("Pull sources must be points or curves.".into()),
                    },
                )
            },
        }),
        Arc::new(FnComponent {
            type_name: "project_onto_mesh",
            label: "Project Onto Mesh",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("target", ValueKind::Mesh),
                    PortSpec::list("geometry", ValueKind::Any),
                    PortSpec::item_default("direction", ValueKind::Vector, Value::Vector(-Vec3::Z)),
                    PortSpec::item_default("samples", ValueKind::Number, Value::Number(64.0)),
                    tolerance(),
                ]
            },
            outputs: || vec![PortSpec::list("projected geometry", ValueKind::Any)],
            eval: |inputs, _| {
                let mesh = util::mesh(inputs, 0, "target mesh")?;
                let sources = util::list(inputs, 1, "source geometry")?;
                let direction = util::vector(inputs, 2, "direction")?;
                let samples = util::count(inputs, 3, "samples", 2048)?;
                let tolerance = util::finite(inputs, 4, "tolerance")?;
                let mut projection = MeshProjection::new(&mesh, direction, tolerance)?;
                map_to_mesh(
                    sources,
                    "Project",
                    "No geometry hit the mesh in the specified direction.",
                    |source| match source {
                        Value::Vector(point) => Ok(projection
                            .point(*point)?
                            .into_iter()
                            .map(Value::Vector)
                            .collect()),
                        Value::Curve(curve) => Ok(projection
                            .curve(curve, samples)?
                            .into_iter()
                            .map(|curve| Value::Curve(Arc::new(curve)))
                            .collect()),
                        _ => Err("Project sources must be points or curves.".into()),
                    },
                )
            },
        }),
        Arc::new(FnComponent {
            type_name: "extend_curve",
            label: "Extend Curve",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item_default("length", ValueKind::Number, Value::Number(1.0)),
                    PortSpec::item_default("side", ValueKind::Number, Value::Number(0.0)),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let source = util::curve(inputs, 0, "curve")?;
                let length = util::positive(inputs, 1, "length")?;
                let side = match util::finite(inputs, 2, "side")? {
                    0.0 => ExtendEnd::End,
                    1.0 => ExtendEnd::Start,
                    2.0 => ExtendEnd::Both,
                    _ => return Err("Extend side uses 0 end, 1 start, or 2 both.".into()),
                };
                let curve = Value::Curve(Arc::new(extend_curve(&source, length, side)?));
                util::finite_geometry(&curve)?;
                Ok(vec![curve])
            },
        }),
        Arc::new(FnComponent {
            type_name: "fillet_corners",
            label: "Fillet Corners",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item_default("radius", ValueKind::Number, Value::Number(1.0)),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let curve = util::curve(inputs, 0, "curve")?;
                let radius = util::positive(inputs, 1, "radius")?;
                let curve = Value::Curve(Arc::new(fillet_corners(&curve, radius)?));
                util::finite_geometry(&curve)?;
                Ok(vec![curve])
            },
        }),
        Arc::new(FnComponent {
            type_name: "fillet_lines",
            label: "Fillet Curves",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("first", ValueKind::Curve),
                    PortSpec::item("second", ValueKind::Curve),
                    PortSpec::item_default("radius", ValueKind::Number, Value::Number(1.0)),
                    tolerance(),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let radius = util::finite(inputs, 2, "radius")?;
                corner_result(inputs, LineCorner::Fillet { radius }, 3)
            },
        }),
        Arc::new(FnComponent {
            type_name: "chamfer_lines",
            label: "Chamfer Lines",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("first", ValueKind::Curve),
                    PortSpec::item("second", ValueKind::Curve),
                    PortSpec::item_default("first distance", ValueKind::Number, Value::Number(1.0)),
                    PortSpec::item_default(
                        "second distance",
                        ValueKind::Number,
                        Value::Number(1.0),
                    ),
                    tolerance(),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let first = util::finite(inputs, 2, "first distance")?;
                let second = util::finite(inputs, 3, "second distance")?;
                corner_result(
                    inputs,
                    LineCorner::Chamfer {
                        distances: [first, second],
                    },
                    4,
                )
            },
        }),
        Arc::new(FnComponent {
            type_name: "intersect_curves",
            label: "Intersect Curves",
            category: "Curve",
            inputs: || vec![PortSpec::list("curves", ValueKind::Curve), tolerance()],
            outputs: || vec![PortSpec::list("intersections", ValueKind::Any)],
            eval: |inputs, _| {
                let curves = checked_curves(util::list(inputs, 0, "curves")?, "curves")?;
                if curves.len() < 2 {
                    return Err("Intersect requires at least two curves.".into());
                }
                let tolerance = util::finite(inputs, 1, "tolerance")?;
                let mut objects = Vec::new();
                for (i, a) in curves.iter().enumerate() {
                    for b in &curves[i + 1..] {
                        for event in curve_intersections(a, b, tolerance)? {
                            match event {
                                CurveIntersection::Point { position, .. } => {
                                    if !objects.iter().any(|e| matches!(e, Value::Vector(p) if p.distance(position) <= tolerance)) {
                                        objects.push(Value::Vector(position));
                                    }
                                }
                                CurveIntersection::Overlap { a: [first, last], .. } => {
                                    let overlap = Value::Curve(Arc::new(a.subcurve(first, last)?));
                                    util::finite_geometry(&overlap)?;
                                    objects.push(overlap);
                                }
                            }
                            if objects.len() > 8192 {
                                return Err("Intersect exceeds 8192 result objects.".into());
                            }
                        }
                    }
                }
                Ok(vec![Value::List(objects)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "offset_curve",
            label: "Offset Curve",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::list("curves", ValueKind::Curve),
                    PortSpec::item_default(
                        "signed distance",
                        ValueKind::Number,
                        Value::Number(1.0),
                    ),
                    PortSpec::item_default("corner style", ValueKind::Number, Value::Number(0.0)),
                    PortSpec::item_default(
                        "offset tolerance",
                        ValueKind::Number,
                        Value::Number(1e-4),
                    ),
                    PortSpec::item_default(
                        "normal (zero = automatic)",
                        ValueKind::Vector,
                        Value::Vector(Vec3::ZERO),
                    ),
                ]
            },
            outputs: || vec![PortSpec::list("offsets", ValueKind::Curve)],
            eval: |inputs, _| {
                let curves = checked_curves(util::list(inputs, 0, "curves")?, "curves")?;
                let distance = util::finite(inputs, 1, "signed distance")?;
                let corner = match util::finite(inputs, 2, "corner style")? {
                    0.0 => OffsetCorner::Sharp,
                    1.0 => OffsetCorner::Round,
                    2.0 => OffsetCorner::Chamfer,
                    3.0 => OffsetCorner::Smooth,
                    4.0 => OffsetCorner::Open,
                    _ => return Err("Offset corner styles use 0 sharp, 1 round, 2 chamfer, 3 smooth, or 4 open.".into()),
                };
                let tolerance = util::finite(inputs, 3, "offset tolerance")?;
                let normal = util::vector(inputs, 4, "normal")?;
                let normal = (normal != Vec3::ZERO).then_some(normal);
                let mut offsets = Vec::new();
                let mut bytes = 0usize;
                for curve in curves {
                    for offset in offset_curve(curve, distance, normal, corner, tolerance)? {
                        bytes = bytes.saturating_add(offset.approx_byte_size());
                        if bytes > 16 * 1024 * 1024 {
                            return Err("Offset exceeds 16 MiB of output curve data.".into());
                        }
                        let value = Value::Curve(Arc::new(offset));
                        util::finite_geometry(&value)?;
                        offsets.push(value);
                    }
                }
                Ok(vec![Value::List(offsets)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "split_with_cutters",
            label: "Split with Cutters",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::list("targets", ValueKind::Curve),
                    PortSpec::list("cutters", ValueKind::Curve),
                    tolerance(),
                ]
            },
            outputs: || vec![PortSpec::list("parts", ValueKind::Curve)],
            eval: |inputs, _| cut(inputs, None),
        }),
        Arc::new(FnComponent {
            type_name: "trim_with_cutters",
            label: "Trim with Cutters",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::list("targets", ValueKind::Curve),
                    PortSpec::list("cutters", ValueKind::Curve),
                    tolerance(),
                    PortSpec::item_default(
                        "discard parameter",
                        ValueKind::Number,
                        Value::Number(0.25),
                    ),
                ]
            },
            outputs: || vec![PortSpec::list("remaining parts", ValueKind::Curve)],
            eval: |inputs, _| cut(inputs, Some(util::finite(inputs, 3, "discard parameter")?)),
        }),
    ]
}
