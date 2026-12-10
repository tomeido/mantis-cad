//! A floor-and-bay elevation built entirely from editable Grasshopper-compatible nodes.

use crate::{commands::Recipe, state::Document};
use mantis_graph::{
    geometry::{GeometryData, GeometryRecord},
    NodeId, ParamValue, Value,
};
use mantis_kernel::Vec3;

pub const MAX_FLOORS: u32 = 40;
pub const MAX_BAYS: u32 = 100;
pub const MAX_FLOOR_HEIGHT: f64 = 100_000.0;
const SPACING_LABEL: &str = "Module spacing (mm)";

pub struct FacadeNodes {
    pub horizontals: NodeId,
    pub verticals: NodeId,
}

fn node(recipe: &mut Recipe, component: &str, label: &str, inputs: &[NodeId]) -> NodeId {
    let id = recipe.add(component);
    recipe.param(id, "label", ParamValue::Text(label.into()));
    recipe.param(id, "__preview", ParamValue::Bool(false));
    for (port, source) in inputs.iter().enumerate() {
        recipe.wire(*source, id, port as u16);
    }
    id
}

fn point(recipe: &mut Recipe, label: &str, point: Vec3) -> Result<NodeId, String> {
    let record = GeometryRecord {
        geometry: GeometryData::Point { point },
        name: label.into(),
        layer: String::new(),
        source: None,
    };
    let id = node(recipe, "imported_geometry", label, &[]);
    recipe.param(id, "data", ParamValue::Text(record.to_json()?));
    Ok(id)
}

fn slider(recipe: &mut Recipe, label: &str, value: f64, max: f64, step: f64) -> NodeId {
    let id = node(recipe, "number_slider", label, &[]);
    for (key, value) in [("value", value), ("min", 1.0), ("max", max), ("step", step)] {
        recipe.param(id, key, ParamValue::Number(value));
    }
    id
}

pub fn create(
    doc: &mut Document,
    start: Vec3,
    end: Vec3,
    floors: u32,
    floor_height: f64,
    bays: u32,
) -> Result<FacadeNodes, String> {
    if start.z != 0.0 || end.z != 0.0 || start == end {
        return Err("Choose two different points in the world XY plane.".into());
    }
    if !(1..=MAX_FLOORS).contains(&floors) || !(1..=MAX_BAYS).contains(&bays) {
        return Err(format!("Use 1–{MAX_FLOORS} floors and 1–{MAX_BAYS} bays."));
    }
    if !(1.0..=MAX_FLOOR_HEIGHT).contains(&floor_height) {
        return Err(format!(
            "Floor height must be between 1 and {MAX_FLOOR_HEIGHT} mm."
        ));
    }
    let mut recipe = Recipe::default();
    let a = point(&mut recipe, "Baseline start", start)?;
    let b = point(&mut recipe, "Baseline end", end)?;
    let floors = slider(&mut recipe, "Floors", floors.into(), MAX_FLOORS.into(), 1.0);
    let floor_height = slider(
        &mut recipe,
        "Floor height (mm)",
        floor_height,
        MAX_FLOOR_HEIGHT,
        0.0,
    );
    let bays = slider(&mut recipe, "Bays", bays.into(), MAX_BAYS.into(), 1.0);

    let height = node(
        &mut recipe,
        "multiply",
        "Total height (mm)",
        &[floors, floor_height],
    );
    let up = node(&mut recipe, "unit_z", "To roof", &[height]);
    let base = node(&mut recipe, "line", "Baseline", &[a, b]);
    let bay_points = node(&mut recipe, "divide_curve", "Bay divisions", &[base, bays]);
    let roof_points = node(&mut recipe, "move", "Roof divisions", &[bay_points, up]);
    let verticals = node(&mut recipe, "line", "Bay lines", &[bay_points, roof_points]);

    let mut levels = Vec::new();
    for (corner, label) in [(a, "Start"), (b, "End")] {
        let roof = node(
            &mut recipe,
            "move",
            &format!("{label} roof point"),
            &[corner, up],
        );
        let side = node(
            &mut recipe,
            "line",
            &format!("{label} wall edge"),
            &[corner, roof],
        );
        levels.push(node(
            &mut recipe,
            "divide_curve",
            &format!("{label} levels"),
            &[side, floors],
        ));
    }
    let horizontals = node(&mut recipe, "line", "Floor lines", &levels);
    recipe.param(verticals, "__preview", ParamValue::Bool(true));
    recipe.param(horizontals, "__preview", ParamValue::Bool(true));

    let index = node(&mut recipe, "constant_list", "Second grid point index", &[]);
    recipe.param(index, "values", ParamValue::Text("[1]".into()));
    let next = node(
        &mut recipe,
        "list_item",
        "First bay end",
        &[bay_points, index],
    );
    node(&mut recipe, "distance", SPACING_LABEL, &[a, next]);

    recipe.layout(doc);
    doc.apply_ops(recipe.ops)?;
    Ok(FacadeNodes {
        horizontals,
        verticals,
    })
}

/// Discover the measurement from the viewed graph, including restored documents
/// and GHX imports. Grasshopper's List Item may produce a single-item branch.
pub fn module_spacings(doc: &Document) -> impl Iterator<Item = (NodeId, f64)> + '_ {
    doc.display_graph().nodes.values().filter_map(|node| {
        if node.type_name != "distance"
            || node.params.get("label").and_then(ParamValue::as_text) != Some(SPACING_LABEL)
        {
            return None;
        }
        let output = doc.last_eval.outputs.get(&node.id)?.first()?;
        let value = match output {
            Value::List(values) if values.len() == 1 => values[0].as_number()?,
            other => other.as_number()?,
        };
        Some((node.id, value))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantis_chain::Identity;

    fn document() -> Document {
        Document::new_scoped(Identity::generate("Designer")).unwrap()
    }

    fn slider_id(doc: &Document, name: &str) -> NodeId {
        doc.graph
            .nodes
            .values()
            .find(|n| {
                n.type_name == "number_slider"
                    && n.params.get("label").and_then(ParamValue::as_text) == Some(name)
            })
            .unwrap()
            .id
    }

    fn change(doc: &mut Document, name: &str, value: f64) {
        doc.set_param(slider_id(doc, name), "value", ParamValue::Number(value))
            .unwrap();
    }

    // The Rhino exchange contract uses millimeters.
    const ENDPOINT_TOLERANCE_MM: f64 = 0.01;

    fn assert_grid(
        doc: &mut Document,
        nodes: &FacadeNodes,
        start: Vec3,
        end: Vec3,
        floors: usize,
        height: f64,
        bays: usize,
    ) {
        doc.evaluate();
        assert!(
            doc.last_eval.errors.is_empty(),
            "{:?}",
            doc.last_eval.errors
        );
        let lines = |id| match &doc.last_eval.outputs[&id][0] {
            Value::List(values) => values
                .iter()
                .map(|value| {
                    let line = value.as_curve().unwrap();
                    (line.point_at(0.0), line.point_at(1.0))
                })
                .collect::<Vec<_>>(),
            other => panic!("Expected lines, found {other:?}"),
        };
        let horizontals = lines(nodes.horizontals);
        assert_eq!(horizontals.len(), floors + 1);
        for (i, (a, b)) in horizontals.into_iter().enumerate() {
            let up = Vec3::Z * (i as f64 * height);
            assert!(
                a.distance(start + up) <= ENDPOINT_TOLERANCE_MM
                    && b.distance(end + up) <= ENDPOINT_TOLERANCE_MM
            );
        }
        let verticals = lines(nodes.verticals);
        assert_eq!(verticals.len(), bays + 1);
        for (i, (a, b)) in verticals.into_iter().enumerate() {
            let foot = start.lerp(end, i as f64 / bays as f64);
            assert!(
                a.distance(foot) <= ENDPOINT_TOLERANCE_MM
                    && b.distance(foot + Vec3::Z * (height * floors as f64))
                        <= ENDPOINT_TOLERANCE_MM
            );
        }
        assert!(module_spacings(doc).any(|(_, spacing)| (spacing
            - start.distance(end) / bays as f64)
            .abs()
            <= ENDPOINT_TOLERANCE_MM));
    }

    #[test]
    fn create_edit_undo_and_replay_a_complete_elevation() {
        let mut doc = document();
        let start = Vec3::new(3100.0, 4000.0, 0.0);
        let end = start + Vec3::new(-10800.0, 14400.0, 0.0);
        let nodes = create(&mut doc, start, end, 4, 3000.0, 6).unwrap();
        assert_grid(&mut doc, &nodes, start, end, 4, 3000.0, 6);
        assert_eq!(doc.graph.nodes.values().filter(|n| n.preview()).count(), 2);
        assert_eq!(doc.undo_depth(), 1);
        doc.undo_pending().unwrap();
        assert!(doc.graph.nodes.is_empty());
        doc.redo_pending().unwrap();
        change(&mut doc, "Floors", 5.0);
        change(&mut doc, "Bays", 9.0);
        assert_grid(&mut doc, &nodes, start, end, 5, 3000.0, 9);
        doc.commit("Facade R1", 10).unwrap();
        let mut reopened = Document::restore(
            Identity::generate("Reviewer"),
            doc.chain,
            vec![],
            vec![],
            None,
        )
        .unwrap();
        assert_grid(&mut reopened, &nodes, start, end, 5, 3000.0, 9);
        change(&mut reopened, "Floor height (mm)", 3250.5);
        assert_grid(&mut reopened, &nodes, start, end, 5, 3250.5, 9);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn ghx_reopens_with_editable_floor_and_bay_parameters_and_matching_geometry() {
        let start = Vec3::ZERO;
        let end = Vec3::X * 18000.0;
        let mut source = document();
        let nodes = create(&mut source, start, end, 4, 3000.0, 6).unwrap();
        let ghx = crate::grasshopper::export_ghx(&source.graph).unwrap();
        let report = crate::grasshopper::import_ghx(&ghx).unwrap();
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let mut reopened = document();
        reopened.apply_ops(report.ops).unwrap();
        assert_grid(&mut reopened, &nodes, start, end, 4, 3000.0, 6);
        change(&mut reopened, "Floors", 40.0);
        change(&mut reopened, "Bays", 100.0);
        assert_grid(&mut reopened, &nodes, start, end, 40, 3000.0, 100);
    }

    /// Run after a person has solved, changed, and saved the delivery in Rhino 8.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a Rhino 8-saved GHX from the Windows acceptance procedure"]
    fn verify_rhino8_saved_facade() {
        let path = std::env::var("MANTIS_RHINO8_RETURN")
            .expect("Set MANTIS_RHINO8_RETURN to the returned GHX path");
        let ghx = std::fs::read_to_string(path).unwrap();
        let report = crate::grasshopper::import_ghx(&ghx).unwrap();
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let mut doc = document();
        doc.apply_ops(report.ops).unwrap();
        let find = |label: &str| {
            let mut nodes = doc.graph.nodes.values().filter(|node| {
                node.type_name == "line"
                    && node.params.get("label").and_then(ParamValue::as_text) == Some(label)
            });
            let id = nodes.next().expect("missing named facade output").id;
            assert!(nodes.next().is_none(), "ambiguous output {label}");
            id
        };
        let nodes = FacadeNodes {
            horizontals: find("Floor lines"),
            verticals: find("Bay lines"),
        };
        assert_grid(
            &mut doc,
            &nodes,
            Vec3::ZERO,
            Vec3::X * 18_000.0,
            5,
            3_000.0,
            9,
        );
    }

    #[test]
    fn invalid_input_keeps_the_original_graph_and_multiple_facades_remain_independent() {
        let mut doc = document();
        let a = Vec3::ZERO;
        let b = Vec3::X * 18000.0;
        let first = create(&mut doc, a, b, 4, 3000.0, 6).unwrap();
        let original = doc.graph.clone();
        for (end, floors, height, bays) in [
            (a, 4, 3000.0, 6),
            (b + Vec3::Z, 4, 3000.0, 6),
            (Vec3::X * f64::NAN, 4, 3000.0, 6),
            (b, 0, 3000.0, 6),
            (b, MAX_FLOORS + 1, 3000.0, 6),
            (b, 4, f64::NAN, 6),
            (b, 4, 3000.0, MAX_BAYS + 1),
        ] {
            assert!(create(&mut doc, a, end, floors, height, bays).is_err());
            assert_eq!(doc.graph, original);
        }
        let second = create(&mut doc, b, a, 3, 2400.0, 10).unwrap();
        assert_grid(&mut doc, &first, a, b, 4, 3000.0, 6);
        assert_grid(&mut doc, &second, b, a, 3, 2400.0, 10);
        assert_eq!(module_spacings(&doc).count(), 2);
    }
}
