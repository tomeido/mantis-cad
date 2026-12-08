use mantis_kernel::{mesh_projection::MeshProjection, Curve, Mesh, Vec3};

fn panel(left: f64, right: f64, height: f64) -> Mesh {
    Mesh {
        positions: vec![
            Vec3::new(left, 0., height),
            Vec3::new(right, 0., height),
            Vec3::new(right, 2., height),
            Vec3::new(left, 2., height),
        ],
        indices: vec![[0, 1, 2], [0, 2, 3]],
        normals: Vec::new(),
    }
}

#[test]
fn line_projection_clips_to_the_footprint_and_joins_across_triangles() {
    let mesh = panel(0., 2., 0.);
    let mut projection = MeshProjection::new(&mesh, -Vec3::Z, 1e-6).unwrap();
    let curve = Curve::Line {
        a: Vec3::new(-1., 1., 2.),
        b: Vec3::new(3., 1., 2.),
    };
    let output = projection.curve(&curve, 8).unwrap();
    assert_eq!(output.len(), 1);
    assert!(output[0].point_at(0.).distance(Vec3::Y) < 1e-9);
    assert!(output[0].point_at(1.).distance(Vec3::new(2., 1., 0.)) < 1e-9);
}

#[test]
fn point_projection_returns_ordered_hits_without_duplicate_triangle_edges() {
    let mut mesh = panel(0., 2., 0.);
    mesh.append(&panel(0., 2., 2.));
    let mut projection = MeshProjection::new(&mesh, -Vec3::Z, 1e-6).unwrap();
    let hits = projection.point(Vec3::new(1., 1., 3.)).unwrap();
    assert_eq!(hits, vec![Vec3::new(1., 1., 2.), Vec3::new(1., 1., 0.)]);
    assert!(projection.point(Vec3::new(1., 1., -1.)).unwrap().is_empty());
}

#[test]
fn projection_keeps_separated_panels_as_distinct_curves() {
    let mut mesh = panel(0., 1., 0.);
    mesh.append(&panel(2., 3., 0.));
    let mut projection = MeshProjection::new(&mesh, -Vec3::Z, 1e-6).unwrap();
    let curve = Curve::Line {
        a: Vec3::new(-1., 1., 2.),
        b: Vec3::new(4., 1., 2.),
    };
    let output = projection.curve(&curve, 8).unwrap();
    assert_eq!(output.len(), 2);
    assert!(output
        .iter()
        .all(|curve| (curve.length() - 1.).abs() < 1e-9));
}

#[test]
fn projection_follows_the_fold_of_a_triangulated_target() {
    let mut mesh = panel(0., 2., 0.);
    mesh.positions[2].z = 2.0;
    let mut projection = MeshProjection::new(&mesh, -Vec3::Z, 1e-6).unwrap();
    let curve = Curve::Line {
        a: Vec3::new(0., 1., 3.),
        b: Vec3::new(2., 1., 3.),
    };
    let output = projection.curve(&curve, 8).unwrap();
    assert_eq!(output.len(), 1);
    let pieces = output[0].exploded();
    assert_eq!(pieces.len(), 2);
    assert!(pieces[0].point_at(1.).distance(Vec3::new(1., 1., 1.)) < 1e-9);
    assert!(pieces[1].point_at(0.).distance(Vec3::new(1., 1., 1.)) < 1e-9);
}
