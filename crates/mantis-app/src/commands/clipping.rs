use super::{CommandResult, Recipe};
use crate::state::Document;
use crate::viewport::{clipping, layers};
use mantis_graph::{GraphOp, NodeId, ParamValue};
use mantis_kernel::Plane;
use std::collections::BTreeSet;

pub(super) fn create(
    doc: &mut Document,
    args: &[&str],
    construction_plane: Option<Plane>,
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    let [x1, y1, x2, y2, options @ ..] = args else {
        return Err("Use ClippingPlane x1 y1 x2 y2 with optional Offset n and Flip.".into());
    };
    let finite = |value: &str| {
        value
            .parse::<f64>()
            .ok()
            .filter(|coordinate| coordinate.is_finite())
            .ok_or("Clipping plane coordinates must be finite numbers.")
    };
    let [x1, y1, x2, y2] = [finite(x1)?, finite(y1)?, finite(x2)?, finite(y2)?];
    let width = (x2 - x1).abs();
    let height = (y2 - y1).abs();
    if !width.is_finite() || !height.is_finite() || width == 0.0 || height == 0.0 {
        return Err("ClippingPlane needs two corners that enclose a rectangle.".into());
    }
    let mut offset = None;
    let mut flipped = false;
    let mut options = options;
    while let Some((option, rest)) = options.split_first() {
        if option.eq_ignore_ascii_case("flip") && !flipped {
            flipped = true;
            options = rest;
        } else if option.eq_ignore_ascii_case("offset") && offset.is_none() {
            let (distance, rest) = rest.split_first().ok_or("Offset needs a distance.")?;
            offset = Some(finite(distance)?);
            options = rest;
        } else {
            return Err("Use ClippingPlane x1 y1 x2 y2 with optional Offset n and Flip.".into());
        }
    }
    check_clipping_plane_capacity(doc, 1)?;
    let frame = construction_plane.unwrap_or_else(Plane::world_xy);
    let origin = frame.point_at_3(x1.min(x2), y1.min(y2), offset.unwrap_or_default());
    if !origin.is_finite() {
        return Err("The clipping plane exceeds the supported coordinate range.".into());
    }
    let mut recipe = Recipe::default();
    let frame = recipe.frame(
        Plane { origin, ..frame },
        [
            "clipping plane origin",
            "clipping plane X",
            "clipping plane Y",
        ],
    );
    let id = recipe.add("clipping_plane");
    recipe.wire(frame, id, 0);
    recipe.param(id, clipping::WIDTH, ParamValue::Number(width));
    recipe.param(id, clipping::HEIGHT, ParamValue::Number(height));
    recipe.param(id, clipping::ENABLED, ParamValue::Bool(true));
    recipe.param(id, clipping::FLIPPED, ParamValue::Bool(flipped));
    if let Some(layer) = layer {
        recipe.param(
            id,
            layers::LAYER_MEMBERSHIP,
            ParamValue::Text(layer.to_hex()),
        );
    }
    recipe.layout(doc);
    recipe.evaluate(doc, "ClippingPlane")?;
    doc.end_gesture();
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: BTreeSet::from([id]),
        message: "Created a clipping plane.".into(),
    })
}

fn check_clipping_plane_capacity(doc: &Document, additional: usize) -> Result<(), String> {
    let active = doc
        .graph
        .nodes
        .values()
        .filter(|node| clipping::is_clipping_plane(node) && clipping::enabled(node))
        .count();
    if active + additional > clipping::MAX_ACTIVE {
        return Err(format!(
            "Enable up to {} clipping planes at once.",
            clipping::MAX_ACTIVE
        ));
    }
    Ok(())
}

pub(super) fn set_enabled(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
    enabled: bool,
) -> Result<CommandResult, String> {
    if !args.is_empty()
        || selection.is_empty()
        || !selection.iter().all(|id| {
            doc.graph
                .nodes
                .get(id)
                .is_some_and(clipping::is_clipping_plane)
        })
    {
        return Err(
            "Select clipping planes, then run EnableClippingPlane or DisableClippingPlane.".into(),
        );
    }
    let changed = selection
        .iter()
        .copied()
        .filter(|id| clipping::enabled(&doc.graph.nodes[id]) != enabled)
        .collect::<Vec<_>>();
    if enabled {
        check_clipping_plane_capacity(doc, changed.len())?;
    }
    if !changed.is_empty() {
        doc.end_gesture();
        doc.apply_ops(
            changed
                .into_iter()
                .map(|id| GraphOp::SetParam {
                    id,
                    key: clipping::ENABLED.into(),
                    value: ParamValue::Bool(enabled),
                })
                .collect(),
        )?;
    }
    let state = if enabled { "Enabled" } else { "Disabled" };
    Ok(CommandResult {
        selection: selection.clone(),
        message: format!("{state} {} clipping plane(s).", selection.len()),
    })
}
