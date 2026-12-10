//! Params category: sliders, toggles, panels, primitive constructors.

use super::{util, FnComponent};
use crate::component::{Access, Component, PortSpec};
use crate::value::{ParamValue, Value, ValueKind};
use mantis_kernel::Vec3;
use std::collections::BTreeMap;
use std::sync::Arc;

fn pnum(params: &BTreeMap<String, ParamValue>, key: &str, default: f64) -> f64 {
    params
        .get(key)
        .and_then(|p| p.as_number())
        .unwrap_or(default)
}

fn measurement_text(inputs: &[Value], label: &str) -> Result<Vec<Value>, String> {
    let origin = util::vector(inputs, 1, "origin")?;
    let right = util::vector(inputs, 2, "right")?;
    let up = util::vector(inputs, 3, "up")?;
    Ok(vec![Value::PlanarText(crate::PlanarText::new(
        origin, right, up, label,
    )?)])
}

fn measurement_leader(inputs: &[Value], label: &str) -> Result<Vec<Value>, String> {
    let points = util::vectors(inputs, 1, "points")?;
    Ok(vec![Value::LeaderAnnotation(crate::LeaderAnnotation::new(
        points, label,
    )?)])
}

pub(crate) fn all() -> Vec<Arc<dyn Component>> {
    vec![
        // Params: min(0), max(10), step(0 = continuous), value(5), label.
        // Output = value clamped to [min,max], snapped to step when step > 0.
        Arc::new(FnComponent {
            type_name: "number_slider",
            label: "Number Slider",
            category: "Params",
            inputs: Vec::new,
            outputs: || vec![PortSpec::item("value", ValueKind::Number)],
            eval: |_, params| {
                let min = pnum(params, "min", 0.0);
                let max = pnum(params, "max", 10.0);
                let step = pnum(params, "step", 0.0);
                let mut v = pnum(params, "value", 5.0);
                let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
                if step > 0.0 && step.is_finite() && v.is_finite() {
                    v = lo + ((v - lo) / step).round() * step;
                }
                // f64::max/min (not clamp): never panics, absorbs NaN.
                v = v.max(lo).min(hi);
                Ok(vec![Value::Number(v)])
            },
        }),
        // Param: value(Bool, default false).
        Arc::new(FnComponent {
            type_name: "bool_toggle",
            label: "Boolean Toggle",
            category: "Params",
            inputs: Vec::new,
            outputs: || vec![PortSpec::item("value", ValueKind::Bool)],
            eval: |_, params| {
                let v = params
                    .get("value")
                    .and_then(|p| p.as_bool())
                    .unwrap_or(false);
                Ok(vec![Value::Bool(v)])
            },
        }),
        // Display-only: the UI shows the wired input value, or the "text"
        // param when unwired. No outputs; eval is a no-op.
        Arc::new(FnComponent {
            type_name: "panel",
            label: "Panel",
            category: "Params",
            inputs: || {
                vec![PortSpec {
                    name: "value",
                    ty: ValueKind::Any,
                    access: Access::List,
                    // Null default so an unwired panel is not an error.
                    default: Some(Value::Null),
                }]
            },
            outputs: Vec::new,
            eval: |_, _| Ok(Vec::new()),
        }),
        Arc::new(FnComponent {
            type_name: "point_xyz",
            label: "Point XYZ",
            category: "Params",
            inputs: || {
                vec![
                    PortSpec::item_default("x", ValueKind::Number, Value::Number(0.0)),
                    PortSpec::item_default("y", ValueKind::Number, Value::Number(0.0)),
                    PortSpec::item_default("z", ValueKind::Number, Value::Number(0.0)),
                ]
            },
            outputs: || vec![PortSpec::item("point", ValueKind::Vector)],
            eval: |inputs, _| {
                let x = util::num(inputs, 0, "x")?;
                let y = util::num(inputs, 1, "y")?;
                let z = util::num(inputs, 2, "z")?;
                Ok(vec![Value::Vector(Vec3::new(x, y, z))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "annotation_dot",
            label: "Annotation Dot",
            category: "Params",
            inputs: || {
                vec![PortSpec::item_default(
                    "anchor",
                    ValueKind::Vector,
                    Value::Vector(Vec3::ZERO),
                )]
            },
            outputs: || vec![PortSpec::item("dot", ValueKind::AnnotationDot)],
            eval: |inputs, params| {
                let anchor = util::vector(inputs, 0, "anchor")?;
                let text = params
                    .get("text")
                    .and_then(ParamValue::as_text)
                    .unwrap_or("Note");
                Ok(vec![Value::AnnotationDot(crate::AnnotationDot::new(
                    anchor, text,
                )?)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "annotation_dot_text",
            label: "Set Annotation Dot Text",
            category: "Params",
            inputs: || vec![PortSpec::item("dot", ValueKind::AnnotationDot)],
            outputs: || vec![PortSpec::item("dot", ValueKind::AnnotationDot)],
            eval: |inputs, params| {
                let Value::AnnotationDot(dot) = util::any(inputs, 0, "dot")? else {
                    return Err("Select one annotation dot to edit its text.".into());
                };
                let text = params
                    .get("text")
                    .and_then(ParamValue::as_text)
                    .unwrap_or(&dot.text);
                Ok(vec![Value::AnnotationDot(dot.with_text(text)?)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "aligned_dimension",
            label: "Aligned Dimension",
            category: "Params",
            inputs: || {
                vec![
                    PortSpec::item("start", ValueKind::Vector),
                    PortSpec::item("end", ValueKind::Vector),
                    PortSpec::item("placement", ValueKind::Vector),
                ]
            },
            outputs: || vec![PortSpec::item("dimension", ValueKind::AlignedDimension)],
            eval: |inputs, _| {
                let start = util::vector(inputs, 0, "start")?;
                let end = util::vector(inputs, 1, "end")?;
                let placement = util::vector(inputs, 2, "placement")?;
                Ok(vec![Value::AlignedDimension(crate::AlignedDimension::new(
                    start, end, placement,
                )?)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "linear_dimension",
            label: "Linear Dimension",
            category: "Params",
            inputs: || {
                vec![
                    PortSpec::item("start", ValueKind::Vector),
                    PortSpec::item("end", ValueKind::Vector),
                    PortSpec::item("placement", ValueKind::Vector),
                    PortSpec::item_default(
                        "plane",
                        ValueKind::Plane,
                        Value::Plane(mantis_kernel::Plane::world_xy()),
                    ),
                ]
            },
            outputs: || vec![PortSpec::item("dimension", ValueKind::AlignedDimension)],
            eval: |inputs, params| {
                let start = util::vector(inputs, 0, "start")?;
                let end = util::vector(inputs, 1, "end")?;
                let placement = util::vector(inputs, 2, "placement")?;
                let plane = util::plane(inputs, 3, "plane")?;
                let axis = if params
                    .get("vertical")
                    .and_then(ParamValue::as_bool)
                    .unwrap_or(false)
                {
                    crate::DimensionAxis::Vertical
                } else {
                    crate::DimensionAxis::Horizontal
                };
                Ok(vec![Value::AlignedDimension(
                    crate::AlignedDimension::in_plane(start, end, placement, plane, axis)?,
                )])
            },
        }),
        Arc::new(FnComponent {
            type_name: "radial_dimension",
            label: "Radial Dimension",
            category: "Params",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item("placement", ValueKind::Vector),
                ]
            },
            outputs: || vec![PortSpec::item("dimension", ValueKind::RadialDimension)],
            eval: |inputs, params| {
                let curve = util::curve(inputs, 0, "curve")?;
                let placement = util::vector(inputs, 1, "placement")?;
                let diameter = params
                    .get("diameter")
                    .and_then(ParamValue::as_bool)
                    .unwrap_or(false);
                Ok(vec![Value::RadialDimension(crate::RadialDimension::new(
                    &curve, placement, diameter,
                )?)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "ordinate_dimension",
            label: "Ordinate Dimension",
            category: "Params",
            inputs: || {
                vec![
                    PortSpec::item("feature", ValueKind::Vector),
                    PortSpec::item("placement", ValueKind::Vector),
                    PortSpec::item_default(
                        "plane",
                        ValueKind::Plane,
                        Value::Plane(mantis_kernel::Plane::world_xy()),
                    ),
                ]
            },
            outputs: || vec![PortSpec::item("dimension", ValueKind::OrdinateDimension)],
            eval: |inputs, params| {
                let feature = util::vector(inputs, 0, "feature")?;
                let placement = util::vector(inputs, 1, "placement")?;
                let plane = util::plane(inputs, 2, "plane")?;
                let axis = if params
                    .get("vertical")
                    .and_then(ParamValue::as_bool)
                    .unwrap_or(false)
                {
                    crate::DimensionAxis::Vertical
                } else {
                    crate::DimensionAxis::Horizontal
                };
                let absolute = params
                    .get("absolute")
                    .and_then(ParamValue::as_bool)
                    .unwrap_or(false);
                Ok(vec![Value::OrdinateDimension(
                    crate::OrdinateDimension::new(plane, axis, feature, placement)?
                        .with_absolute_label(absolute),
                )])
            },
        }),
        Arc::new(FnComponent {
            type_name: "angular_dimension",
            label: "Angular Dimension",
            category: "Params",
            inputs: || {
                vec![
                    PortSpec::item("apex", ValueKind::Vector),
                    PortSpec::item("first point", ValueKind::Vector),
                    PortSpec::item("second point", ValueKind::Vector),
                    PortSpec::item("placement", ValueKind::Vector),
                ]
            },
            outputs: || vec![PortSpec::item("dimension", ValueKind::AngularDimension)],
            eval: |inputs, _| {
                let apex = util::vector(inputs, 0, "apex")?;
                let first = util::vector(inputs, 1, "first point")?;
                let second = util::vector(inputs, 2, "second point")?;
                let placement = util::vector(inputs, 3, "placement")?;
                Ok(vec![Value::AngularDimension(crate::AngularDimension::new(
                    apex, first, second, placement,
                )?)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "angular_dimension_arc",
            label: "Arc Angle Dimension",
            category: "Params",
            inputs: || {
                vec![
                    PortSpec::item("arc", ValueKind::Curve),
                    PortSpec::item("placement", ValueKind::Vector),
                ]
            },
            outputs: || vec![PortSpec::item("dimension", ValueKind::AngularDimension)],
            eval: |inputs, _| {
                let arc = util::curve(inputs, 0, "arc")?;
                let placement = util::vector(inputs, 1, "placement")?;
                Ok(vec![Value::AngularDimension(
                    crate::AngularDimension::from_arc(&arc, placement)?,
                )])
            },
        }),
        Arc::new(FnComponent {
            type_name: "angular_dimension_lines",
            label: "Line Angle Dimension",
            category: "Params",
            inputs: || {
                vec![
                    PortSpec::item("first line", ValueKind::Curve),
                    PortSpec::item("second line", ValueKind::Curve),
                    PortSpec::item("placement", ValueKind::Vector),
                ]
            },
            outputs: || vec![PortSpec::item("dimension", ValueKind::AngularDimension)],
            eval: |inputs, _| {
                let first = util::curve(inputs, 0, "first line")?;
                let second = util::curve(inputs, 1, "second line")?;
                let placement = util::vector(inputs, 2, "placement")?;
                Ok(vec![Value::AngularDimension(
                    crate::AngularDimension::from_lines(&first, &second, placement)?,
                )])
            },
        }),
        Arc::new(FnComponent {
            type_name: "annotation_leader",
            label: "Annotation Leader",
            category: "Params",
            inputs: || vec![PortSpec::list("points", ValueKind::Vector)],
            outputs: || vec![PortSpec::item("leader", ValueKind::LeaderAnnotation)],
            eval: |inputs, params| {
                let points = util::vectors(inputs, 0, "points")?;
                let text = params
                    .get("text")
                    .and_then(ParamValue::as_text)
                    .unwrap_or("Note");
                Ok(vec![Value::LeaderAnnotation(crate::LeaderAnnotation::new(
                    points, text,
                )?)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "annotation_leader_text",
            label: "Set Annotation Leader Text",
            category: "Params",
            inputs: || vec![PortSpec::item("leader", ValueKind::LeaderAnnotation)],
            outputs: || vec![PortSpec::item("leader", ValueKind::LeaderAnnotation)],
            eval: |inputs, params| {
                let Value::LeaderAnnotation(leader) = util::any(inputs, 0, "leader")? else {
                    return Err("Select one annotation leader to edit its text.".into());
                };
                let text = params
                    .get("text")
                    .and_then(ParamValue::as_text)
                    .unwrap_or(&leader.text);
                Ok(vec![Value::LeaderAnnotation(leader.with_text(text)?)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "annotation_planar_text",
            label: "Planar Annotation Text",
            category: "Params",
            inputs: || {
                vec![
                    PortSpec::item("origin", ValueKind::Vector),
                    PortSpec::item("right", ValueKind::Vector),
                    PortSpec::item("up", ValueKind::Vector),
                ]
            },
            outputs: || vec![PortSpec::item("annotation", ValueKind::PlanarText)],
            eval: |inputs, params| {
                let origin = util::vector(inputs, 0, "origin")?;
                let right = util::vector(inputs, 1, "right")?;
                let up = util::vector(inputs, 2, "up")?;
                let label = params
                    .get("text")
                    .and_then(ParamValue::as_text)
                    .unwrap_or("Text");
                Ok(vec![Value::PlanarText(crate::PlanarText::new(
                    origin, right, up, label,
                )?)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "annotation_area_dimension",
            label: "Area Dimension",
            category: "Params",
            inputs: || {
                vec![
                    PortSpec::item("area", ValueKind::Number),
                    PortSpec::item("origin", ValueKind::Vector),
                    PortSpec::item("right", ValueKind::Vector),
                    PortSpec::item("up", ValueKind::Vector),
                ]
            },
            outputs: || vec![PortSpec::item("annotation", ValueKind::PlanarText)],
            eval: |inputs, _| {
                let area = util::num(inputs, 0, "area")?;
                measurement_text(inputs, &crate::area_annotation_label(area)?)
            },
        }),
        Arc::new(FnComponent {
            type_name: "annotation_area_leader",
            label: "Area Dimension Leader",
            category: "Params",
            inputs: || {
                vec![
                    PortSpec::item("area", ValueKind::Number),
                    PortSpec::list("points", ValueKind::Vector),
                ]
            },
            outputs: || vec![PortSpec::item("annotation", ValueKind::LeaderAnnotation)],
            eval: |inputs, _| {
                let area = util::num(inputs, 0, "area")?;
                measurement_leader(inputs, &crate::area_annotation_label(area)?)
            },
        }),
        Arc::new(FnComponent {
            type_name: "annotation_curve_length_dimension",
            label: "Curve Length Dimension",
            category: "Params",
            inputs: || {
                vec![
                    PortSpec::item("length", ValueKind::Number),
                    PortSpec::item("origin", ValueKind::Vector),
                    PortSpec::item("right", ValueKind::Vector),
                    PortSpec::item("up", ValueKind::Vector),
                ]
            },
            outputs: || vec![PortSpec::item("annotation", ValueKind::PlanarText)],
            eval: |inputs, _| {
                let length = util::num(inputs, 0, "length")?;
                measurement_text(inputs, &crate::curve_length_annotation_label(length)?)
            },
        }),
        Arc::new(FnComponent {
            type_name: "annotation_curve_length_leader",
            label: "Curve Length Dimension Leader",
            category: "Params",
            inputs: || {
                vec![
                    PortSpec::item("length", ValueKind::Number),
                    PortSpec::list("points", ValueKind::Vector),
                ]
            },
            outputs: || vec![PortSpec::item("annotation", ValueKind::LeaderAnnotation)],
            eval: |inputs, _| {
                let length = util::num(inputs, 0, "length")?;
                measurement_leader(inputs, &crate::curve_length_annotation_label(length)?)
            },
        }),
        Arc::new(FnComponent {
            type_name: "annotation_volume_dimension",
            label: "Volume Dimension",
            category: "Params",
            inputs: || {
                vec![
                    PortSpec::item("volume", ValueKind::Number),
                    PortSpec::item("origin", ValueKind::Vector),
                    PortSpec::item("right", ValueKind::Vector),
                    PortSpec::item("up", ValueKind::Vector),
                ]
            },
            outputs: || vec![PortSpec::item("annotation", ValueKind::PlanarText)],
            eval: |inputs, _| {
                let volume = util::num(inputs, 0, "volume")?;
                measurement_text(inputs, &crate::volume_annotation_label(volume)?)
            },
        }),
        Arc::new(FnComponent {
            type_name: "annotation_volume_leader",
            label: "Volume Dimension Leader",
            category: "Params",
            inputs: || {
                vec![
                    PortSpec::item("volume", ValueKind::Number),
                    PortSpec::list("points", ValueKind::Vector),
                ]
            },
            outputs: || vec![PortSpec::item("annotation", ValueKind::LeaderAnnotation)],
            eval: |inputs, _| {
                let volume = util::num(inputs, 0, "volume")?;
                measurement_leader(inputs, &crate::volume_annotation_label(volume)?)
            },
        }),
        Arc::new(FnComponent {
            type_name: "annotation_planar_text_edit",
            label: "Set Planar Annotation Text",
            category: "Params",
            inputs: || vec![PortSpec::item("annotation", ValueKind::PlanarText)],
            outputs: || vec![PortSpec::item("annotation", ValueKind::PlanarText)],
            eval: |inputs, params| {
                let Value::PlanarText(text) = util::any(inputs, 0, "annotation")? else {
                    return Err("Select one planar text annotation.".into());
                };
                let label = params
                    .get("text")
                    .and_then(ParamValue::as_text)
                    .unwrap_or(&text.text);
                Ok(vec![Value::PlanarText(text.with_text(label)?)])
            },
        }),
        Arc::new(FnComponent {
            type_name: "pi_const",
            label: "Pi",
            category: "Params",
            inputs: Vec::new,
            outputs: || vec![PortSpec::item("value", ValueKind::Number)],
            eval: |_, _| Ok(vec![Value::Number(std::f64::consts::PI)]),
        }),
    ]
}
