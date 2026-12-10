//! Surface category: mesh-generating verbs and primitives.

use super::{util, FnComponent};
use crate::component::{Component, PortSpec};
use crate::value::{Value, ValueKind};
use mantis_kernel::edge_surface::{
    control_point_grid, corner_surface, edge_surface, interpolated_point_grid,
};
use mantis_kernel::sweep::{sweep_one, sweep_two};
use mantis_kernel::{ops, Mesh, Plane, Vec3};
use std::sync::Arc;

fn world_xy_default() -> PortSpec {
    PortSpec::item_default("plane", ValueKind::Plane, Value::Plane(Plane::world_xy()))
}

fn segments_default(v: f64) -> PortSpec {
    PortSpec::item_default("segments", ValueKind::Number, Value::Number(v))
}

fn mesh_out() -> Vec<PortSpec> {
    vec![PortSpec::item("mesh", ValueKind::Mesh)]
}

fn hatch_line_inputs() -> Vec<PortSpec> {
    vec![
        PortSpec::list("boundaries", ValueKind::Curve),
        PortSpec::item_default("spacing", ValueKind::Number, Value::Number(1.0)),
        PortSpec::item_default("angle", ValueKind::Number, Value::Number(45.0)),
        world_xy_default(),
        segments_default(64.0),
    ]
}

fn evaluate_hatch_lines(inputs: &[Value], cross: bool) -> Result<Vec<Value>, String> {
    let boundaries = util::curves(inputs, 0, "boundaries")?;
    let spacing = util::finite(inputs, 1, "spacing")?;
    let angle = util::finite(inputs, 2, "angle")?
        .rem_euclid(360.0)
        .to_radians();
    let plane = util::plane(inputs, 3, "plane")?;
    let segments = util::segments(inputs, 4, "segments", 3)?;
    let lines = if cross {
        ops::planar_cross_hatch_lines(&boundaries, spacing, angle, plane, segments)?
    } else {
        ops::planar_hatch_lines(&boundaries, spacing, angle, plane, segments)?
    };
    Ok(vec![Value::List(
        lines
            .into_iter()
            .map(|line| Value::Curve(Arc::new(line)))
            .collect(),
    )])
}

fn point_grid_inputs(points: &'static str) -> Vec<PortSpec> {
    vec![
        PortSpec::list(points, ValueKind::Vector),
        PortSpec::item("u_count", ValueKind::Number),
        PortSpec::item("v_count", ValueKind::Number),
        PortSpec::item("u_degree", ValueKind::Number),
        PortSpec::item("v_degree", ValueKind::Number),
        segments_default(16.0),
    ]
}

fn evaluate_point_grid(inputs: &[Value], interpolate: bool) -> Result<Vec<Value>, String> {
    let points = util::vectors(inputs, 0, "points")?;
    let counts = [
        util::count(inputs, 1, "U point count", 100)?,
        util::count(inputs, 2, "V point count", 100)?,
    ];
    let degrees = [
        util::count(inputs, 3, "U degree", 11)?,
        util::count(inputs, 4, "V degree", 11)?,
    ];
    let segments = util::count(inputs, 5, "segments", 128)?;
    let mesh = if interpolate {
        interpolated_point_grid(&points, counts, degrees, segments)?
    } else {
        control_point_grid(&points, counts, degrees, segments)?
    };
    Ok(vec![Value::Mesh(Arc::new(mesh))])
}

pub(crate) fn all() -> Vec<Arc<dyn Component>> {
    vec![
        Arc::new(FnComponent {
            type_name: "extrude",
            label: "Extrude",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item_default(
                        "direction",
                        ValueKind::Vector,
                        Value::Vector(Vec3::new(0.0, 0.0, 1.0)),
                    ),
                    segments_default(32.0),
                ]
            },
            outputs: mesh_out,
            eval: |inputs, _| {
                let c = util::curve(inputs, 0, "curve")?;
                let dir = util::vector(inputs, 1, "direction")?;
                let segs = util::segments(inputs, 2, "segments", 1)?;
                Ok(vec![Value::Mesh(Arc::new(ops::extrude(&c, dir, segs)))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "extrude_planar_mesh",
            label: "Extrude Planar Mesh",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("surface", ValueKind::Mesh),
                    PortSpec::item("direction", ValueKind::Vector),
                ]
            },
            outputs: mesh_out,
            eval: |inputs, _| {
                let surface = util::mesh(inputs, 0, "surface")?;
                let direction = util::vector(inputs, 1, "direction")?;
                let solid = mantis_kernel::solid::extrude_planar_mesh(&surface, direction)?;
                Ok(vec![Value::Mesh(Arc::new(solid))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "revolve",
            label: "Revolve",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item_default(
                        "axis_origin",
                        ValueKind::Vector,
                        Value::Vector(Vec3::ZERO),
                    ),
                    PortSpec::item_default("axis_dir", ValueKind::Vector, Value::Vector(Vec3::Z)),
                    PortSpec::item_default(
                        "angle",
                        ValueKind::Number,
                        Value::Number(std::f64::consts::TAU),
                    ),
                    segments_default(32.0),
                ]
            },
            outputs: mesh_out,
            eval: |inputs, _| {
                let c = util::curve(inputs, 0, "curve")?;
                let origin = util::vector(inputs, 1, "axis_origin")?;
                let dir = util::vector(inputs, 2, "axis_dir")?;
                let angle = util::finite(inputs, 3, "angle")?;
                let segs = util::segments(inputs, 4, "segments", 3)?;
                Ok(vec![Value::Mesh(Arc::new(ops::revolve(
                    &c, origin, dir, angle, segs,
                )))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "loft",
            label: "Loft",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::list("curves", ValueKind::Curve),
                    segments_default(32.0),
                ]
            },
            outputs: mesh_out,
            eval: |inputs, _| {
                let sections = util::curves(inputs, 0, "curves")?;
                let segs = util::segments(inputs, 1, "segments", 3)?;
                let m = ops::loft(&sections, segs)?;
                Ok(vec![Value::Mesh(Arc::new(m))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "surface_from_corners",
            label: "Surface from Corners",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::list("corners", ValueKind::Vector),
                    segments_default(16.0),
                ]
            },
            outputs: mesh_out,
            eval: |inputs, _| {
                let corners = util::vectors(inputs, 0, "corners")?;
                let segments = util::count(inputs, 1, "segments", 128)?;
                Ok(vec![Value::Mesh(Arc::new(corner_surface(
                    &corners, segments,
                )?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "surface_control_grid",
            label: "Control Point Surface Grid",
            category: "Surface",
            inputs: || point_grid_inputs("controls"),
            outputs: mesh_out,
            eval: |inputs, _| evaluate_point_grid(inputs, false),
        }),
        Arc::new(FnComponent {
            type_name: "surface_point_grid",
            label: "Surface through Point Grid",
            category: "Surface",
            inputs: || point_grid_inputs("points"),
            outputs: mesh_out,
            eval: |inputs, _| evaluate_point_grid(inputs, true),
        }),
        Arc::new(FnComponent {
            type_name: "edge_surface",
            label: "Edge Surface",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::list("edges", ValueKind::Curve),
                    segments_default(32.0),
                    PortSpec::item_default("tolerance", ValueKind::Number, Value::Number(0.001)),
                ]
            },
            outputs: mesh_out,
            eval: |inputs, _| {
                let edges = util::curves(inputs, 0, "surface edges")?;
                let edges: Vec<_> = edges.iter().collect();
                let segments = util::count(inputs, 1, "segments", 128)?;
                let tolerance = util::positive(inputs, 2, "tolerance")?;
                Ok(vec![Value::Mesh(Arc::new(edge_surface(
                    &edges, segments, tolerance,
                )?))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "sweep_one",
            label: "Sweep 1 Rail",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("rail", ValueKind::Curve),
                    PortSpec::list("sections", ValueKind::Curve),
                    PortSpec::item_default("rail_segments", ValueKind::Number, Value::Number(32.0)),
                    PortSpec::item_default(
                        "section_segments",
                        ValueKind::Number,
                        Value::Number(32.0),
                    ),
                    PortSpec::item_default("tolerance", ValueKind::Number, Value::Number(0.001)),
                ]
            },
            outputs: mesh_out,
            eval: |inputs, _| {
                let rail = util::curve(inputs, 0, "rail")?;
                let sections = util::curves(inputs, 1, "sections")?;
                let rail_segments = util::segments(inputs, 2, "rail_segments", 3)?;
                let section_segments = util::segments(inputs, 3, "section_segments", 3)?;
                let tolerance = util::positive(inputs, 4, "tolerance")?;
                let mesh = sweep_one(&rail, &sections, rail_segments, section_segments, tolerance)?;
                Ok(vec![Value::Mesh(Arc::new(mesh))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "sweep_two",
            label: "Sweep 2 Rails",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("rail_a", ValueKind::Curve),
                    PortSpec::item("rail_b", ValueKind::Curve),
                    PortSpec::list("sections", ValueKind::Curve),
                    PortSpec::item_default("rail_segments", ValueKind::Number, Value::Number(32.0)),
                    PortSpec::item_default(
                        "section_segments",
                        ValueKind::Number,
                        Value::Number(32.0),
                    ),
                    PortSpec::item_default("tolerance", ValueKind::Number, Value::Number(0.001)),
                ]
            },
            outputs: mesh_out,
            eval: |inputs, _| {
                let first = util::curve(inputs, 0, "rail_a")?;
                let second = util::curve(inputs, 1, "rail_b")?;
                let sections = util::curves(inputs, 2, "sections")?;
                let rail_segments = util::segments(inputs, 3, "rail_segments", 3)?;
                let section_segments = util::segments(inputs, 4, "section_segments", 3)?;
                let tolerance = util::positive(inputs, 5, "tolerance")?;
                let mesh = sweep_two(
                    &first,
                    &second,
                    &sections,
                    rail_segments,
                    section_segments,
                    tolerance,
                )?;
                Ok(vec![Value::Mesh(Arc::new(mesh))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "pipe",
            label: "Pipe",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    PortSpec::item_default("radius", ValueKind::Number, Value::Number(0.2)),
                    segments_default(32.0),
                ]
            },
            outputs: mesh_out,
            eval: |inputs, _| {
                let c = util::curve(inputs, 0, "curve")?;
                let r = util::positive(inputs, 1, "radius")?;
                // One segment count drives both the rail sampling and the
                // tube ring (ring needs >= 3 to be a surface).
                let segs = util::segments(inputs, 2, "segments", 3)?;
                Ok(vec![Value::Mesh(Arc::new(ops::pipe(&c, r, segs, segs)))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "planar_srf",
            label: "Planar Surface",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item("curve", ValueKind::Curve),
                    segments_default(32.0),
                ]
            },
            outputs: mesh_out,
            eval: |inputs, _| {
                let c = util::curve(inputs, 0, "curve")?;
                let segs = util::segments(inputs, 1, "segments", 3)?;
                let m = ops::planar_surface(&c, segs)?;
                Ok(vec![Value::Mesh(Arc::new(m))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "planar_srf_regions",
            label: "Planar Surface Regions",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::list("boundaries", ValueKind::Curve),
                    segments_default(32.0),
                ]
            },
            outputs: || vec![PortSpec::list("meshes", ValueKind::Mesh)],
            eval: |inputs, _| {
                let boundaries = util::curves(inputs, 0, "boundaries")?;
                let segments = util::segments(inputs, 1, "segments", 3)?;
                let meshes = ops::planar_regions(&boundaries, segments)?;
                Ok(vec![Value::List(
                    meshes
                        .into_iter()
                        .map(|mesh| Value::Mesh(Arc::new(mesh)))
                        .collect(),
                )])
            },
        }),
        Arc::new(FnComponent {
            type_name: "planar_hatch_lines",
            label: "Planar Line Hatch",
            category: "Surface",
            inputs: hatch_line_inputs,
            outputs: || vec![PortSpec::list("lines", ValueKind::Curve)],
            eval: |inputs, _| evaluate_hatch_lines(inputs, false),
        }),
        Arc::new(FnComponent {
            type_name: "planar_hatch_cross",
            label: "Planar Crosshatch",
            category: "Surface",
            inputs: hatch_line_inputs,
            outputs: || vec![PortSpec::list("lines", ValueKind::Curve)],
            eval: |inputs, _| evaluate_hatch_lines(inputs, true),
        }),
        Arc::new(FnComponent {
            type_name: "planar_hatch_solid",
            label: "Solid Planar Hatch",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::list("boundaries", ValueKind::Curve),
                    segments_default(64.0),
                ]
            },
            outputs: || vec![PortSpec::list("fills", ValueKind::Mesh)],
            eval: |inputs, _| {
                let boundaries = util::curves(inputs, 0, "boundaries")?;
                let segments = util::segments(inputs, 1, "segments", 3)?;
                let fills = ops::planar_hatch_solid(&boundaries, segments)?;
                Ok(vec![Value::List(
                    fills
                        .into_iter()
                        .map(|mesh| Value::Mesh(Arc::new(mesh)))
                        .collect(),
                )])
            },
        }),
        Arc::new(FnComponent {
            type_name: "box_mesh",
            label: "Box",
            category: "Surface",
            inputs: || {
                vec![
                    world_xy_default(),
                    PortSpec::item_default("x", ValueKind::Number, Value::Number(1.0)),
                    PortSpec::item_default("y", ValueKind::Number, Value::Number(1.0)),
                    PortSpec::item_default("z", ValueKind::Number, Value::Number(1.0)),
                ]
            },
            outputs: mesh_out,
            eval: |inputs, _| {
                let plane = util::plane(inputs, 0, "plane")?;
                let x = util::finite(inputs, 1, "x")?;
                let y = util::finite(inputs, 2, "y")?;
                let z = util::finite(inputs, 3, "z")?;
                Ok(vec![Value::Mesh(Arc::new(Mesh::box_mesh(&plane, x, y, z)))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "sphere",
            label: "Sphere",
            category: "Surface",
            inputs: || {
                vec![
                    PortSpec::item_default("center", ValueKind::Vector, Value::Vector(Vec3::ZERO)),
                    PortSpec::item_default("radius", ValueKind::Number, Value::Number(1.0)),
                    segments_default(24.0),
                ]
            },
            outputs: mesh_out,
            eval: |inputs, _| {
                let center = util::vector(inputs, 0, "center")?;
                let r = util::positive(inputs, 1, "radius")?;
                let segs = util::segments(inputs, 2, "segments", 3)?;
                let v_segs = (segs / 2).max(2);
                Ok(vec![Value::Mesh(Arc::new(Mesh::sphere(
                    center, r, segs, v_segs,
                )))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "cylinder",
            label: "Cylinder",
            category: "Surface",
            inputs: || {
                vec![
                    world_xy_default(),
                    PortSpec::item_default("radius", ValueKind::Number, Value::Number(1.0)),
                    PortSpec::item_default("height", ValueKind::Number, Value::Number(2.0)),
                    segments_default(32.0),
                ]
            },
            outputs: mesh_out,
            eval: |inputs, _| {
                let plane = util::plane(inputs, 0, "plane")?;
                let r = util::positive(inputs, 1, "radius")?;
                let h = util::finite(inputs, 2, "height")?;
                let segs = util::segments(inputs, 3, "segments", 3)?;
                Ok(vec![Value::Mesh(Arc::new(Mesh::cylinder(
                    &plane, r, h, segs,
                )))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "cone",
            label: "Cone",
            category: "Surface",
            inputs: || {
                vec![
                    world_xy_default(),
                    PortSpec::item_default("radius", ValueKind::Number, Value::Number(1.0)),
                    PortSpec::item_default("height", ValueKind::Number, Value::Number(2.0)),
                    segments_default(32.0),
                ]
            },
            outputs: mesh_out,
            eval: |inputs, _| {
                let plane = util::plane(inputs, 0, "plane")?;
                let r = util::positive(inputs, 1, "radius")?;
                let h = util::finite(inputs, 2, "height")?;
                let segs = util::segments(inputs, 3, "segments", 3)?;
                Ok(vec![Value::Mesh(Arc::new(Mesh::cone(&plane, r, h, segs)))])
            },
        }),
        Arc::new(FnComponent {
            type_name: "torus",
            label: "Torus",
            category: "Surface",
            inputs: || {
                vec![
                    world_xy_default(),
                    PortSpec::item_default("major", ValueKind::Number, Value::Number(2.0)),
                    PortSpec::item_default("minor", ValueKind::Number, Value::Number(0.5)),
                    segments_default(24.0),
                ]
            },
            outputs: mesh_out,
            eval: |inputs, _| {
                let plane = util::plane(inputs, 0, "plane")?;
                let major = util::positive(inputs, 1, "major")?;
                let minor = util::positive(inputs, 2, "minor")?;
                let segs = util::segments(inputs, 3, "segments", 3)?;
                Ok(vec![Value::Mesh(Arc::new(Mesh::torus(
                    &plane, major, minor, segs, segs,
                )))])
            },
        }),
    ]
}
