use super::{util, FnComponent};
use crate::component::{Component, PortSpec};
use crate::value::{Value, ValueKind};
use mantis_kernel::curve::{curve_intersections, cut_curve, CurveIntersection};
use mantis_kernel::Curve;
use std::sync::Arc;

const MAX_CURVES: usize = 32;

fn tolerance() -> PortSpec {
    PortSpec::item_default("tolerance", ValueKind::Number, Value::Number(1e-6))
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

pub(crate) fn all() -> Vec<Arc<dyn Component>> {
    vec![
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
