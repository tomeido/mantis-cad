use mantis_kernel::{mesh_pull::MeshPull, Curve, Mesh, Plane, Vec3};

fn panel(left: f64, right: f64) -> Mesh {
    Mesh {
        positions: vec![
            Vec3::new(left, 0., 0.),
            Vec3::new(right, 0., 0.),
            Vec3::new(right, 2., 0.),
            Vec3::new(left, 2., 0.),
        ],
        indices: vec![[0, 1, 2], [0, 2, 3]],
        normals: Vec::new(),
    }
}

#[test]
fn closest_point_can_land_on_a_face_edge_or_vertex() {
    let mut pull = MeshPull::new(&panel(0., 2.), 1e-6).unwrap();
    assert_eq!(
        pull.point(Vec3::new(1., 1., 3.)).unwrap(),
        Vec3::new(1., 1., 0.)
    );
    assert_eq!(
        pull.point(Vec3::new(3., 1., 3.)).unwrap(),
        Vec3::new(2., 1., 0.)
    );
    assert_eq!(
        pull.point(Vec3::new(3., 4., 3.)).unwrap(),
        Vec3::new(2., 2., 0.)
    );
}

#[test]
fn the_target_surface_normal_controls_where_a_point_lands() {
    let mut mesh = panel(0., 2.);
    for position in &mut mesh.positions {
        *position = Vec3::new(1., position.x, position.y);
    }
    let mut pull = MeshPull::new(&mesh, 1e-6).unwrap();
    assert_eq!(
        pull.point(Vec3::new(4., 1., 1.)).unwrap(),
        Vec3::new(1., 1., 1.)
    );
}

#[test]
fn disconnected_components_produce_separate_curve_runs() {
    let mut mesh = panel(0., 1.);
    mesh.append(&panel(3., 4.));
    let mut pull = MeshPull::new(&mesh, 1e-6).unwrap();
    let source = Curve::Line {
        a: Vec3::new(0., 1., 2.),
        b: Vec3::new(4., 1., 2.),
    };
    let curves = pull.curve(&source, 24).unwrap();
    assert_eq!(curves.len(), 2);
    assert!(curves[0].bbox().max.x <= 1.);
    assert!(curves[1].bbox().min.x >= 3.);
    assert!(curves
        .iter()
        .all(|curve| (curve.length() - 1.).abs() < 1e-12));
}

#[test]
fn a_closed_curve_on_one_component_keeps_its_seam() {
    let mut pull = MeshPull::new(&panel(0., 2.), 1e-6).unwrap();
    let curve = Curve::Circle {
        plane: Plane::world_xy_at(Vec3::new(1., 1., 2.)),
        radius: 0.5,
    };
    let output = pull.curve(&curve, 32).unwrap();
    assert_eq!(output.len(), 1);
    assert!(output[0].is_closed());
    assert_eq!(output[0].bbox().max.z, 0.);
}
