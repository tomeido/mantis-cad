//! Curve category: curve construction and interrogation.

use super::{util, FnComponent};
use crate::component::{Component, PortSpec};
use crate::value::{Value, ValueKind};
use mantis_kernel::ops::{self, curve_boolean, CurveRegionOp};
use mantis_kernel::polycurve::{close_curve, join_curves, DEFAULT_JOIN_TOLERANCE, MAX_JOIN_CURVES};
use mantis_kernel::{Curve, KnotSpacing, NurbsCurve, Plane, Vec3};
use std::sync::Arc;

fn world_xy_default() -> PortSpec {
    PortSpec::item_default("plane", ValueKind::Plane, Value::Plane(Plane::world_xy()))
}

fn profile_plane(inputs: &[Value]) -> Result<Plane, String> {
    let raw = util::plane(inputs, 0, "plane")?;
    let normal = raw.normal();
    let x_axis = raw.x_axis.normalized();
    let y_axis = normal.cross(x_axis).normalized();
    if y_axis == Vec3::ZERO || !y_axis.is_finite() {
        return Err("Provide a valid profile plane.".into());
    }
    Ok(Plane {
        origin: raw.origin,
        x_axis,
        y_axis,
    })
}

fn three_points() -> Vec<PortSpec> {
    vec![
        PortSpec::item("start", ValueKind::Vector),
        PortSpec::item("through", ValueKind::Vector),
        PortSpec::item("end", ValueKind::Vector),
    ]
}

fn point_profile(
    inputs: &[Value],
    constructor: fn([Vec3; 3]) -> Result<Curve, String>,
) -> Result<Vec<Value>, String> {
    let points = [
        util::vector(inputs, 0, "start")?,
        util::vector(inputs, 1, "through")?,
        util::vector(inputs, 2, "end")?,
    ];
    Ok(vec![Value::Curve(Arc::new(constructor(points)?))])
}

pub(crate) fn all() -> Vec<Arc<dyn Component>> {
    vec![
        Arc::new(FnComponent {
            type_name: "edit_curve_control_point",
            label: "Edit Curve Control Point",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item_default("index", ValueKind::Number, Value::Number(1.0)),
                    PortSpec::item("position", ValueKind::Vector),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let curve = util::curve(inputs, 0, "curve")?;
                let index = util::finite(inputs, 1, "index")?;
                if index < 1.0 || index.fract() != 0.0 {
                    return Err("Enter a whole control point index starting at 1.".into());
                }
                let point = util::vector(inputs, 2, "position")?;
                Ok(vec![Value::Curve(Arc::new(
                    curve.with_control_vertex(index as usize - 1, point)?,
                ))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "insert_curve_knot",
            label: "Insert Curve Knot",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item("parameter", ValueKind::Number),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let curve = util::curve(inputs, 0, "curve")?;
                let parameter = util::finite(inputs, 1, "parameter")?;
                Ok(vec![Value::Curve(Arc::new(curve.insert_knot(parameter)?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "remove_curve_knot",
            label: "Remove Curve Knot",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item("parameter", ValueKind::Number),
                    PortSpec::item_default("tolerance", ValueKind::Number, Value::Number(1e-6)),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let curve = util::curve(inputs, 0, "curve")?;
                let parameter = util::finite(inputs, 1, "parameter")?;
                let tolerance = util::finite(inputs, 2, "tolerance")?;
                Ok(vec![Value::Curve(Arc::new(
                    curve.remove_knot(parameter, tolerance)?,
                ))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "remove_multiple_curve_knots",
            label: "Remove Multiple Curve Knots",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item_default("tolerance", ValueKind::Number, Value::Number(1e-6)),
                    PortSpec::item_default("fully multiple", ValueKind::Bool, Value::Bool(false)),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let curve = util::curve(inputs, 0, "curve")?;
                let tolerance = util::finite(inputs, 1, "tolerance")?;
                let fully_multiple = util::boolean(inputs, 2, "fully multiple")?;
                Ok(vec![Value::Curve(Arc::new(
                    curve.remove_multiple_knots(tolerance, fully_multiple)?,
                ))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "reduce_polyline",
            label: "Reduce Polyline",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item("tolerance", ValueKind::Number),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let curve = util::curve(inputs, 0, "curve")?;
                let tolerance = util::finite(inputs, 1, "tolerance")?;
                Ok(vec![Value::Curve(Arc::new(
                    curve.reduce_polyline(tolerance)?,
                ))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "close_curve",
            label: "Close Curve",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item_default(
                        "tolerance",
                        ValueKind::Number,
                        Value::Number(DEFAULT_JOIN_TOLERANCE),
                    ),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let curve = util::curve(inputs, 0, "curve")?;
                let tolerance = util::finite(inputs, 1, "tolerance")?;
                Ok(vec![Value::Curve(Arc::new(close_curve(
                    &curve, tolerance,
                )?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "line",
            label: "Line",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("a", ValueKind::Vector),
                    PortSpec::item("b", ValueKind::Vector),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let a = util::vector(inputs, 0, "a")?;
                let b = util::vector(inputs, 1, "b")?;
                Ok(vec![Value::Curve(Arc::new(Curve::Line { a, b }))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "polyline",
            label: "Polyline",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::list("points", ValueKind::Vector),
                    PortSpec::item_default("closed", ValueKind::Bool, Value::Bool(false)),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let points = util::vectors(inputs, 0, "points")?;
                let closed = util::boolean(inputs, 1, "closed")?;
                if points.len() < 2 {
                    return Err(format!(
                        "polyline: need at least 2 points (got {})",
                        points.len()
                    ));
                }
                Ok(vec![Value::Curve(Arc::new(Curve::Polyline {
                    points,
                    closed,
                }))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "circle_three_points",
            label: "Circle 3 Points",
            category: "Curve",
            inputs: three_points,
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| point_profile(inputs, Curve::circle_through),
        }),
        Arc::new(FnComponent {
            type_name: "arc_three_points",
            label: "Arc 3 Points",
            category: "Curve",
            inputs: three_points,
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| point_profile(inputs, Curve::arc_through),
        }),
        Arc::new(FnComponent {
            type_name: "ellipse",
            label: "Ellipse",
            category: "Curve",
            inputs: || {
                vec![
                    world_xy_default(),
                    PortSpec::item_default("x radius", ValueKind::Number, Value::Number(5.0)),
                    PortSpec::item_default("y radius", ValueKind::Number, Value::Number(3.0)),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let plane = profile_plane(inputs)?;
                let x = util::positive(inputs, 1, "x radius")?;
                let y = util::positive(inputs, 2, "y radius")?;
                let output = Value::Curve(Arc::new(Curve::ellipse(&plane, x, y)));
                util::finite_geometry(&output)?;
                Ok(vec![output])
            },
        }),
        Arc::new(FnComponent {
            type_name: "regular_polygon",
            label: "Polygon",
            category: "Curve",
            inputs: || {
                vec![
                    world_xy_default(),
                    PortSpec::item_default("sides", ValueKind::Number, Value::Number(6.0)),
                    PortSpec::item_default("radius", ValueKind::Number, Value::Number(5.0)),
                    PortSpec::item_default("circumscribed", ValueKind::Bool, Value::Bool(false)),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let plane = profile_plane(inputs)?;
                let sides = util::count(inputs, 1, "sides", 128)?;
                if sides < 3 {
                    return Err("A polygon needs at least three sides.".into());
                }
                let radius = util::positive(inputs, 2, "radius")?;
                let half_angle = std::f64::consts::PI / sides as f64;
                let (radius, start_angle) = if util::boolean(inputs, 3, "circumscribed")? {
                    (radius / half_angle.cos(), half_angle)
                } else {
                    (radius, 0.0)
                };
                let points = (0..sides)
                    .map(|i| {
                        let angle = start_angle + 2.0 * half_angle * i as f64;
                        plane.point_at(radius * angle.cos(), radius * angle.sin())
                    })
                    .collect();
                let output = Value::Curve(Arc::new(Curve::Polyline {
                    points,
                    closed: true,
                }));
                util::finite_geometry(&output)?;
                Ok(vec![output])
            },
        }),
        Arc::new(FnComponent {
            type_name: "circle",
            label: "Circle",
            category: "Curve",
            inputs: || {
                vec![
                    world_xy_default(),
                    PortSpec::item_default("radius", ValueKind::Number, Value::Number(1.0)),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let plane = util::plane(inputs, 0, "plane")?;
                let radius = util::positive(inputs, 1, "radius")?;
                Ok(vec![Value::Curve(Arc::new(Curve::Circle {
                    plane,
                    radius,
                }))])
            },
        }),
        // Angles in radians, measured in-plane from x_axis toward y_axis.
        Arc::new(FnComponent {
            type_name: "arc",
            label: "Arc",
            category: "Curve",
            inputs: || {
                vec![
                    world_xy_default(),
                    PortSpec::item_default("radius", ValueKind::Number, Value::Number(1.0)),
                    PortSpec::item_default("a0", ValueKind::Number, Value::Number(0.0)),
                    PortSpec::item_default(
                        "a1",
                        ValueKind::Number,
                        Value::Number(std::f64::consts::PI),
                    ),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let plane = util::plane(inputs, 0, "plane")?;
                let radius = util::positive(inputs, 1, "radius")?;
                let a0 = util::finite(inputs, 2, "a0")?;
                let a1 = util::finite(inputs, 3, "a1")?;
                Ok(vec![Value::Curve(Arc::new(Curve::Arc {
                    plane,
                    radius,
                    start_angle: a0,
                    end_angle: a1,
                }))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "nurbs_curve",
            label: "Nurbs Curve",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::list("points", ValueKind::Vector),
                    PortSpec::item_default("degree", ValueKind::Number, Value::Number(3.0)),
                    PortSpec::item_default("closed", ValueKind::Bool, Value::Bool(false)),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let points = util::vectors(inputs, 0, "points")?;
                let degree = util::count(inputs, 1, "degree", 25)?.max(1);
                let closed = util::boolean(inputs, 2, "closed")?;
                match NurbsCurve::from_points(&points, degree, closed) {
                    Some(n) => Ok(vec![Value::Curve(Arc::new(Curve::Nurbs(n)))]),
                    None => Err(format!(
                        "nurbs_curve: need at least 2 points (got {})",
                        points.len()
                    )),
                }
            },
        }),
        // n segments -> n+1 points for open curves, n points for closed.
        Arc::new(FnComponent {
            type_name: "interpolate_curve",
            label: "Interpolate Curve",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::list("points", ValueKind::Vector),
                    PortSpec::item_default("degree", ValueKind::Number, Value::Number(3.0)),
                    PortSpec::item_default("closed", ValueKind::Bool, Value::Bool(false)),
                    PortSpec::item_default("knot spacing", ValueKind::Number, Value::Number(1.0)),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let points = util::vectors(inputs, 0, "points")?;
                let degree = util::finite(inputs, 1, "degree")?;
                if degree.fract() != 0.0 || !(1.0..=11.0).contains(&degree) {
                    return Err("InterpCrv degree must be a whole number from 1 to 11.".into());
                }
                let closed = util::boolean(inputs, 2, "closed")?;
                let spacing = match util::finite(inputs, 3, "knots")? {
                    0.0 => KnotSpacing::Uniform,
                    1.0 => KnotSpacing::Chord,
                    2.0 => KnotSpacing::Centripetal,
                    _ => {
                        return Err(
                            "Use knot spacing 0 (uniform), 1 (chord), or 2 (sqrt chord).".into(),
                        )
                    }
                };
                let curve = Curve::interpolate(&points, degree as usize, closed, spacing)?;
                Ok(vec![Value::Curve(Arc::new(curve))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "divide_curve",
            label: "Divide Curve",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item_default("n", ValueKind::Number, Value::Number(10.0)),
                ]
            },
            outputs: || vec![PortSpec::item("points", ValueKind::Vector)],
            eval: |inputs, _| {
                let c = util::curve(inputs, 0, "curve")?;
                let n = util::count(inputs, 1, "n", util::MAX_COUNT)?.max(1);
                let pts = c.divide(n).into_iter().map(Value::Vector).collect();
                Ok(vec![Value::List(pts)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "eval_curve",
            label: "Evaluate Curve",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item_default("t", ValueKind::Number, Value::Number(0.5)),
                ]
            },
            outputs: || {
                vec![
                    PortSpec::item("point", ValueKind::Vector),
                    PortSpec::item("tangent", ValueKind::Vector),
                ]
            },
            eval: |inputs, _| {
                let c = util::curve(inputs, 0, "curve")?;
                let t = util::finite(inputs, 1, "t")?.clamp(0.0, 1.0);
                Ok(vec![
                    Value::Vector(c.point_at(t)),
                    Value::Vector(c.tangent_at(t)),
                ])
            },
        }),
        Arc::new(FnComponent {
            type_name: "rebuild_curve",
            label: "Rebuild Curve",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item_default("points", ValueKind::Number, Value::Number(12.0)),
                    PortSpec::item_default("degree", ValueKind::Number, Value::Number(3.0)),
                    PortSpec::item_default("end tangents", ValueKind::Bool, Value::Bool(false)),
                ]
            },
            outputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item("sampled deviation", ValueKind::Number),
                ]
            },
            eval: |inputs, _| {
                let source = util::curve(inputs, 0, "curve")?;
                let points = util::finite(inputs, 1, "points")?;
                let degree = util::finite(inputs, 2, "degree")?;
                if points.fract() != 0.0 || degree.fract() != 0.0 {
                    return Err("Rebuild point count and degree must be whole numbers.".into());
                }
                let tangents = util::boolean(inputs, 3, "end tangents")?;
                let (curve, deviation) =
                    source.rebuild(points as usize, degree as usize, tangents)?;
                Ok(vec![
                    Value::Curve(Arc::new(curve)),
                    Value::Number(deviation),
                ])
            },
        }),
        Arc::new(FnComponent {
            type_name: "refit_curve",
            label: "Refit Curve",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item_default("tolerance", ValueKind::Number, Value::Number(0.01)),
                    PortSpec::item_default("degree", ValueKind::Number, Value::Number(3.0)),
                ]
            },
            outputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item("sampled deviation", ValueKind::Number),
                ]
            },
            eval: |inputs, _| {
                let source = util::curve(inputs, 0, "curve")?;
                let tolerance = util::positive(inputs, 1, "tolerance")?;
                let degree = util::finite(inputs, 2, "degree")?;
                if degree.fract() != 0.0 || !(1.0..=11.0).contains(&degree) {
                    return Err("FitCrv degree must be a whole number from 1 to 11.".into());
                }
                let (curve, deviation) = source.refit(tolerance, degree as usize)?;
                Ok(vec![
                    Value::Curve(Arc::new(curve)),
                    Value::Number(deviation),
                ])
            },
        }),
        Arc::new(FnComponent {
            type_name: "curve_radius",
            label: "Curve Radius",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item_default("parameter", ValueKind::Number, Value::Number(0.5)),
                ]
            },
            outputs: || vec![PortSpec::item("radius", ValueKind::Number)],
            eval: |inputs, _| {
                let curve = util::curve(inputs, 0, "curve")?;
                let t = util::finite(inputs, 1, "parameter")?;
                Ok(vec![Value::Number(curve.curvature_radius(t)?)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "curve_revision_cloud",
            label: "Revision Cloud from Curve",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item_default("divisions", ValueKind::Number, Value::Number(12.0)),
                    PortSpec::item_default("angle", ValueKind::Number, Value::Number(120.0)),
                    PortSpec::item_default("flip", ValueKind::Bool, Value::Bool(false)),
                    world_xy_default(),
                    PortSpec::item_default("chord_length", ValueKind::Number, Value::Number(0.0)),
                ]
            },
            outputs: || vec![PortSpec::item("cloud", ValueKind::Curve)],
            eval: |inputs, _| {
                let source = util::curve(inputs, 0, "curve")?;
                let angle = util::finite(inputs, 2, "angle")?;
                let flipped = util::boolean(inputs, 3, "flip")?;
                let reference = util::plane(inputs, 4, "plane")?;
                let chord_length = util::finite(inputs, 5, "chord_length")?;
                let cloud = if chord_length == 0.0 {
                    let count = util::finite(inputs, 1, "divisions")?;
                    if count.fract() != 0.0
                        || !(2.0..=ops::MAX_REVISION_CLOUD_SEGMENTS as f64).contains(&count)
                    {
                        return Err(format!(
                            "RevCloud needs a whole number of divisions from 2 to {}.",
                            ops::MAX_REVISION_CLOUD_SEGMENTS
                        ));
                    }
                    ops::revision_cloud(&source, count as usize, angle, flipped, reference)?
                } else {
                    ops::revision_cloud_by_chord_length(
                        &source,
                        chord_length,
                        angle,
                        flipped,
                        reference,
                    )?
                };
                Ok(vec![Value::Curve(Arc::new(cloud))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "revision_cloud_points",
            label: "Revision Cloud from Points",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::list("points", ValueKind::Vector),
                    PortSpec::item_default("angle", ValueKind::Number, Value::Number(120.0)),
                    PortSpec::item_default("closed", ValueKind::Bool, Value::Bool(false)),
                    PortSpec::item_default("flip", ValueKind::Bool, Value::Bool(false)),
                    world_xy_default(),
                ]
            },
            outputs: || vec![PortSpec::item("cloud", ValueKind::Curve)],
            eval: |inputs, _| {
                let points = util::vectors(inputs, 0, "points")?;
                let angle = util::finite(inputs, 1, "angle")?;
                let closed = util::boolean(inputs, 2, "closed")?;
                let flipped = util::boolean(inputs, 3, "flip")?;
                let plane = util::plane(inputs, 4, "plane")?;
                let cloud =
                    ops::revision_cloud_through_points(&points, closed, angle, flipped, plane)?;
                Ok(vec![Value::Curve(Arc::new(cloud))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "curve_length",
            label: "Curve Length",
            category: "Curve",
            inputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            outputs: || vec![PortSpec::item("length", ValueKind::Number)],
            eval: |inputs, _| {
                let c = util::curve(inputs, 0, "curve")?;
                Ok(vec![Value::Number(c.length())])
            },
        }),
        Arc::new(FnComponent {
            type_name: "rectangle",
            label: "Rectangle",
            category: "Curve",
            inputs: || {
                vec![
                    world_xy_default(),
                    PortSpec::item_default("x", ValueKind::Number, Value::Number(1.0)),
                    PortSpec::item_default("y", ValueKind::Number, Value::Number(1.0)),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let plane = util::plane(inputs, 0, "plane")?;
                let x = util::positive(inputs, 1, "x")?;
                let y = util::positive(inputs, 2, "y")?;
                let curve = Value::Curve(Arc::new(Curve::Polyline {
                    points: vec![
                        plane.origin,
                        plane.point_at(x, 0.0),
                        plane.point_at(x, y),
                        plane.point_at(0.0, y),
                    ],
                    closed: true,
                }));
                util::finite_geometry(&curve)?;
                Ok(vec![curve])
            },
        }),
        Arc::new(FnComponent {
            type_name: "extract_control_polygon",
            label: "Extract Control Polygon",
            category: "Curve",
            inputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            outputs: || vec![PortSpec::item("polygon", ValueKind::Curve)],
            eval: |inputs, _| {
                let curve = util::curve(inputs, 0, "curve")?;
                Ok(vec![Value::Curve(Arc::new(curve.control_polygon()?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "end_points",
            label: "End Points",
            category: "Curve",
            inputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            outputs: || {
                vec![
                    PortSpec::item("start", ValueKind::Vector),
                    PortSpec::item("end", ValueKind::Vector),
                ]
            },
            eval: |inputs, _| {
                let curve = util::curve(inputs, 0, "curve")?;
                util::finite_geometry(&Value::Curve(curve.clone()))?;
                let start = curve.point_at(0.0);
                let end = curve.point_at(1.0);
                if !start.is_finite() || !end.is_finite() {
                    return Err("end_points: curve evaluation overflow".into());
                }
                Ok(vec![Value::Vector(start), Value::Vector(end)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "curve_boolean",
            label: "Curve Boolean",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::list("curves", ValueKind::Curve),
                    PortSpec::item_default("operation", ValueKind::Number, Value::Number(0.0)),
                    PortSpec::item_default("segments", ValueKind::Number, Value::Number(128.0)),
                    PortSpec::item_default(
                        "region point",
                        ValueKind::Vector,
                        Value::Vector(Vec3::ZERO),
                    ),
                ]
            },
            outputs: || vec![PortSpec::list("boundaries", ValueKind::Curve)],
            eval: |inputs, _| {
                let items = util::list(inputs, 0, "curves")?;
                if !(2..=32).contains(&items.len()) {
                    return Err("CurveBoolean needs 2 to 32 closed curves.".into());
                }
                let mut bytes = 0usize;
                for item in items {
                    let curve = item.as_curve().ok_or("CurveBoolean needs curve inputs.")?;
                    bytes = bytes.saturating_add(curve.approx_byte_size());
                    if bytes > 16 * 1024 * 1024 {
                        return Err("CurveBoolean accepts at most 16 MiB of curve data.".into());
                    }
                    util::finite_geometry(item)?;
                }
                let curves = util::curves(inputs, 0, "curves")?;
                let operation = match util::finite(inputs, 1, "operation")? {
                    0.0 => CurveRegionOp::Union,
                    1.0 => CurveRegionOp::Intersection,
                    2.0 => CurveRegionOp::Difference,
                    3.0 => CurveRegionOp::Pick(util::vector(inputs, 3, "region point")?),
                    _ => return Err("Use operation 0 for union, 1 for intersection, 2 for difference, or 3 for pick.".into()),
                };
                let segments = util::finite(inputs, 2, "segments")?;
                if segments.fract() != 0.0 || !(3.0..=2048.0).contains(&segments) {
                    return Err(
                        "CurveBoolean segments must be a whole number from 3 to 2048.".into(),
                    );
                }
                let boundaries = curve_boolean(&curves, operation, segments as usize)?
                    .into_iter()
                    .map(|curve| Value::Curve(Arc::new(curve)))
                    .collect();
                Ok(vec![Value::List(boundaries)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "join_curves",
            label: "Join Curves",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::list("curves", ValueKind::Curve),
                    PortSpec::item_default(
                        "tolerance",
                        ValueKind::Number,
                        Value::Number(DEFAULT_JOIN_TOLERANCE),
                    ),
                ]
            },
            outputs: || vec![PortSpec::list("curves", ValueKind::Curve)],
            eval: |inputs, _| {
                let items = util::list(inputs, 0, "curves")?;
                if items.len() > MAX_JOIN_CURVES {
                    return Err(format!("Join accepts at most {MAX_JOIN_CURVES} curves."));
                }
                let mut bytes = 0usize;
                for item in items {
                    util::finite_geometry(item)?;
                    if let Value::Curve(curve) = item {
                        bytes = bytes.saturating_add(curve.approx_byte_size());
                    }
                }
                if bytes > 16 * 1024 * 1024 {
                    return Err("Join accepts at most 16 MiB of curve data.".into());
                }
                let curves = util::curves(inputs, 0, "curves")?;
                let tolerance = util::finite(inputs, 1, "tolerance")?;
                Ok(vec![Value::List(
                    join_curves(&curves, tolerance)?
                        .into_iter()
                        .map(|curve| Value::Curve(Arc::new(curve)))
                        .collect(),
                )])
            },
        }),
        Arc::new(FnComponent {
            type_name: "explode_curves",
            label: "Explode Curves",
            category: "Curve",
            inputs: || vec![PortSpec::list("curves", ValueKind::Curve)],
            outputs: || vec![PortSpec::list("segments", ValueKind::Curve)],
            eval: |inputs, _| {
                let mut segments = Vec::new();
                let items = util::list(inputs, 0, "curves")?;
                let mut bytes = 0usize;
                for item in items {
                    let Value::Curve(curve) = item else {
                        return Err(format!("Explode expects a curve, got {}.", item.describe()));
                    };
                    util::finite_geometry(item)?;
                    bytes = bytes.saturating_add(curve.approx_byte_size());
                    if bytes > 16 * 1024 * 1024 {
                        return Err("Explode accepts at most 16 MiB of curve data.".into());
                    }
                    segments.extend(
                        curve
                            .exploded()
                            .into_iter()
                            .map(|c| Value::Curve(Arc::new(c))),
                    );
                    if segments.len() > 100_000 {
                        return Err("Explode produces at most 100,000 segments.".into());
                    }
                }
                Ok(vec![Value::List(segments)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "subcurve",
            label: "Subcurve",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item_default("start", ValueKind::Number, Value::Number(0.0)),
                    PortSpec::item_default("end", ValueKind::Number, Value::Number(1.0)),
                ]
            },
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let source = util::curve(inputs, 0, "curve")?;
                util::finite_geometry(&Value::Curve(source.clone()))?;
                let start = util::finite(inputs, 1, "start")?;
                let end = util::finite(inputs, 2, "end")?;
                let result = Value::Curve(Arc::new(source.subcurve(start, end)?));
                util::finite_geometry(&result)?;
                Ok(vec![result])
            },
        }),
        Arc::new(FnComponent {
            type_name: "split_curve",
            label: "Split Curve",
            category: "Curve",
            inputs: || {
                vec![
                    PortSpec::list("curves", ValueKind::Curve),
                    PortSpec::item_default("parameter", ValueKind::Number, Value::Number(0.5)),
                ]
            },
            outputs: || vec![PortSpec::list("segments", ValueKind::Curve)],
            eval: |inputs, _| {
                let curves = util::list(inputs, 0, "curves")?;
                let parameter = util::finite(inputs, 1, "parameter")?;
                if parameter <= 0.0 || parameter >= 1.0 {
                    return Err("Split parameter must be strictly between 0 and 1.".into());
                }
                if curves.len() > MAX_JOIN_CURVES {
                    return Err(format!("Split accepts at most {MAX_JOIN_CURVES} curves."));
                }
                let mut segments = Vec::with_capacity(curves.len() * 2);
                let mut bytes = 0usize;
                for value in curves {
                    let Value::Curve(curve) = value else {
                        return Err(format!("Split expects a curve, got {}.", value.describe()));
                    };
                    util::finite_geometry(value)?;
                    bytes = bytes.saturating_add(curve.approx_byte_size());
                    if bytes > 16 * 1024 * 1024 {
                        return Err("Split accepts at most 16 MiB of curve data.".into());
                    }
                    for (start, end) in [(0.0, parameter), (parameter, 1.0)] {
                        let part = Value::Curve(Arc::new(curve.subcurve(start, end)?));
                        util::finite_geometry(&part)?;
                        segments.push(part);
                    }
                }
                Ok(vec![Value::List(segments)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "reverse_curve",
            label: "Reverse Curve",
            category: "Curve",
            inputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            outputs: || vec![PortSpec::item("curve", ValueKind::Curve)],
            eval: |inputs, _| {
                let curve = util::curve(inputs, 0, "curve")?;
                Ok(vec![util::reversed_curve(&curve)?])
            },
        }),
    ]
}
