//! A triangulated Coons patch bounded by two, three, or four curves.

use crate::{curve::curve_intersections, ops::planar_surface, Curve, Mesh, Vec3};

#[derive(Clone, Copy)]
struct Edge<'a> {
    curve: &'a Curve,
    reversed: bool,
}

impl Edge<'_> {
    fn at(self, t: f64) -> Vec3 {
        self.curve.point_at(if self.reversed { 1.0 - t } else { t })
    }
}

fn chain<'a>(
    curves: &[&'a Curve],
    path: &mut Vec<Edge<'a>>,
    used: u8,
    closed: bool,
    tolerance: f64,
) -> bool {
    if path.len() == curves.len() {
        return !closed || path[0].at(0.0).distance(path[path.len() - 1].at(1.0)) <= tolerance;
    }
    let previous = path.last().map(|edge| edge.at(1.0));
    for (i, &curve) in curves.iter().enumerate() {
        if used & (1 << i) != 0 {
            continue;
        }
        for reversed in [false, true] {
            let edge = Edge { curve, reversed };
            if previous.is_some_and(|point| point.distance(edge.at(0.0)) > tolerance) {
                continue;
            }
            path.push(edge);
            if chain(curves, path, used | (1 << i), closed, tolerance) {
                return true;
            }
            path.pop();
        }
    }
    false
}

fn boundary<'a>(curves: &[&'a Curve], tolerance: f64) -> Result<[Option<Edge<'a>>; 4], String> {
    if let [first, second] = curves {
        let first = Edge {
            curve: first,
            reversed: false,
        };
        let mut second = Edge {
            curve: second,
            reversed: false,
        };
        let straight =
            first.at(0.0).distance(second.at(1.0)) + first.at(1.0).distance(second.at(0.0));
        let crossed =
            first.at(0.0).distance(second.at(0.0)) + first.at(1.0).distance(second.at(1.0));
        second.reversed = crossed < straight;
        return Ok([Some(first), None, Some(second), None]);
    }
    let mut path = Vec::with_capacity(curves.len());
    if chain(curves, &mut path, 0, true, tolerance) {
        return Ok(if curves.len() == 3 {
            [Some(path[0]), Some(path[1]), None, Some(path[2])]
        } else {
            [Some(path[0]), Some(path[1]), Some(path[2]), Some(path[3])]
        });
    }
    if curves.len() == 3 && chain(curves, &mut path, 0, false, tolerance) {
        return Ok([Some(path[0]), Some(path[1]), Some(path[2]), None]);
    }
    Err("Surface edges must meet at their ends within the tolerance.".into())
}

pub fn edge_surface(curves: &[&Curve], segments: usize, tolerance: f64) -> Result<Mesh, String> {
    if !(2..=4).contains(&curves.len()) {
        return Err("Select two, three, or four surface edges.".into());
    }
    if !(2..=128).contains(&segments) {
        return Err("Edge surface segments must be from 2 to 128.".into());
    }
    if !tolerance.is_finite() || tolerance <= 0.0 {
        return Err("Provide a positive edge tolerance.".into());
    }
    for curve in curves {
        let start = curve.point_at(0.0);
        let end = curve.point_at(1.0);
        if curve.is_closed()
            || !start.is_finite()
            || !end.is_finite()
            || start.distance(end) <= tolerance
        {
            return Err("Surface edges must be finite open curves with distinct ends.".into());
        }
    }
    let edges = boundary(curves, tolerance)?;
    let mut corners = std::array::from_fn::<_, 4, _>(|i| match (edges[(i + 3) % 4], edges[i]) {
        (Some(previous), Some(next)) => previous.at(1.0).lerp(next.at(0.0), 0.5),
        (Some(previous), None) => previous.at(1.0),
        (None, Some(next)) => next.at(0.0),
        (None, None) => unreachable!("two missing edges cannot be consecutive"),
    });
    let mut singular = [false; 4];
    for i in 0..4 {
        let next = (i + 1) % 4;
        if edges[i].is_none() && corners[i].distance(corners[next]) <= tolerance {
            singular[i] = true;
            let point = corners[i].lerp(corners[next], 0.5);
            corners[i] = point;
            corners[next] = point;
        }
    }
    let n = segments;
    let sample = |i: usize| -> Vec<Vec3> {
        let (start, end) = (corners[i], corners[(i + 1) % 4]);
        (0..=n)
            .map(|j| {
                let t = j as f64 / n as f64;
                match (j, edges[i]) {
                    (0, _) => start,
                    (j, _) if j == n => end,
                    (_, Some(edge)) => edge.at(t),
                    (_, None) => start.lerp(end, t),
                }
            })
            .collect()
    };
    let [bottom, right, top, left] = [0, 1, 2, 3].map(sample);
    let mut mesh = Mesh::new();
    let mut grid = Vec::with_capacity((n + 1) * (n + 1));
    for (j, right_point) in right.into_iter().enumerate() {
        let v = j as f64 / n as f64;
        for (i, &bottom_point) in bottom.iter().enumerate() {
            let welded = if i > 0 && ((j == 0 && singular[0]) || (j == n && singular[2])) {
                Some(grid[j * (n + 1)])
            } else if j > 0 && ((i == n && singular[1]) || (i == 0 && singular[3])) {
                Some(grid[i])
            } else {
                None
            };
            if let Some(index) = welded {
                grid.push(index);
                continue;
            }
            let u = i as f64 / n as f64;
            let corner_blend = corners[0]
                .lerp(corners[1], u)
                .lerp(corners[3].lerp(corners[2], u), v);
            let point =
                bottom_point.lerp(top[n - i], v) + left[n - j].lerp(right_point, u) - corner_blend;
            if !point.is_finite() {
                return Err("Surface sampling produced non-finite coordinates.".into());
            }
            grid.push(mesh.positions.len() as u32);
            mesh.positions.push(point);
        }
    }
    for j in 0..n {
        for i in 0..n {
            let k = j * (n + 1) + i;
            let [a, b, c, d] = [k, k + 1, k + n + 2, k + n + 1].map(|index| grid[index]);
            for triangle in [[a, b, c], [a, c, d]] {
                let [a, b, c] = triangle.map(|index| mesh.positions[index as usize]);
                if (b - a).cross(c - a).length() > tolerance * tolerance {
                    mesh.indices.push(triangle);
                }
            }
        }
    }
    if mesh.indices.is_empty() {
        return Err("The selected edges enclose no surface area.".into());
    }
    mesh.recompute_normals();
    Ok(mesh)
}

/// Tessellate a planar polygon or a bilinear patch defined by ordered boundary corners.
pub fn corner_surface(corners: &[Vec3], segments: usize) -> Result<Mesh, String> {
    let tolerance = 1e-7;
    if !(3..=4).contains(&corners.len()) || corners.iter().any(|point| !point.is_finite()) {
        return Err("SrfPt requires three or four finite corner points.".into());
    }
    if !(2..=128).contains(&segments) {
        return Err("Corner surface segments must be from 2 to 128.".into());
    }
    for (index, point) in corners.iter().enumerate() {
        if corners[index + 1..]
            .iter()
            .any(|other| point.distance(*other) <= tolerance)
        {
            return Err("The surface corners must be distinct.".into());
        }
    }
    let polygon = Curve::Polyline {
        points: corners.to_vec(),
        closed: true,
    };
    let [a, b, c, d] = corners else {
        return planar_surface(&polygon, segments);
    };
    let edges = [
        Curve::Line { a: *a, b: *b },
        Curve::Line { a: *b, b: *c },
        Curve::Line { a: *c, b: *d },
        Curve::Line { a: *d, b: *a },
    ];
    for (first, second) in [(0, 2), (1, 3)] {
        if !curve_intersections(&edges[first], &edges[second], tolerance)?.is_empty() {
            return Err(
                "The surface corners must follow a boundary without crossing edges.".into(),
            );
        }
    }
    let normal = (*b - *a).cross(*c - *a);
    if normal.dot(*d - *a).abs() <= tolerance * normal.length() {
        planar_surface(&polygon, segments)
    } else {
        edge_surface(&edges.each_ref(), segments, tolerance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(a: Vec3, b: Vec3) -> Curve {
        Curve::Line { a, b }
    }

    #[test]
    fn surface_matches_shuffled_and_reversed_boundary_samples() {
        let upper_left = Vec3::Y;
        let upper_right = Vec3::X * 2.0 + Vec3::Y;
        let bottom = Curve::Polyline {
            points: vec![Vec3::ZERO, Vec3::X + Vec3::Z, Vec3::X * 2.0],
            closed: false,
        };
        let right = line(upper_right, Vec3::X * 2.0);
        let top = line(upper_left, upper_right);
        let left = line(upper_left, Vec3::ZERO);
        let mesh = edge_surface(&[&bottom, &left, &right, &top], 8, 1e-7).unwrap();
        assert_eq!(mesh.positions.len(), 81);
        assert_eq!(mesh.indices.len(), 128);
        for (i, point) in mesh.positions.iter().take(9).enumerate() {
            assert!(point.distance(bottom.point_at(i as f64 / 8.0)) < 1e-12);
        }
        assert!(mesh.positions[40].distance(Vec3::new(1.0, 0.5, 0.5)) < 1e-12);
    }

    #[test]
    fn triangular_boundary_welds_the_collapsed_side() {
        let bottom = line(Vec3::ZERO, Vec3::X * 2.0);
        let right = line(Vec3::X * 2.0, Vec3::Y * 3.0);
        let left = line(Vec3::Y * 3.0, Vec3::ZERO);
        let mesh = edge_surface(&[&bottom, &right, &left], 6, 1e-7).unwrap();
        assert_eq!(mesh.positions.len(), 43);
        assert_eq!(mesh.indices.len(), 66);
        assert!((mesh.area() - 3.0).abs() < 1e-12);
        assert_eq!(
            mesh.positions
                .iter()
                .filter(|point| point.distance(Vec3::Y * 3.0) < 1e-12)
                .count(),
            1
        );
    }

    #[test]
    fn corners_make_a_planar_triangle_or_bilinear_patch() {
        let base = [
            Vec3::ZERO,
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        ];
        let triangle = corner_surface(&base, 8).unwrap();
        assert_eq!(triangle.indices.len(), 1);
        assert!((triangle.area() - 4.0).abs() < 1e-12);

        let warped =
            corner_surface(&[base[0], base[1], Vec3::new(4.0, 2.0, 2.0), base[2]], 8).unwrap();
        assert!(warped.positions[40].distance(Vec3::new(2.0, 1.0, 0.5)) < 1e-12);
        let crossing = [base[0], Vec3::new(4.0, 2.0, 0.0), base[1], base[2]];
        assert!(corner_surface(&crossing, 8)
            .unwrap_err()
            .contains("crossing edges"));
    }

    #[test]
    fn missing_sides_connect_open_curves_and_disconnected_loops_error() {
        let bottom = line(Vec3::ZERO, Vec3::X * 2.0);
        let right = line(Vec3::X * 2.0, Vec3::X * 2.0 + Vec3::Y);
        let top = line(Vec3::Y, Vec3::X * 2.0 + Vec3::Y);
        let unrelated = line(Vec3::Z, Vec3::Z * 2.0);
        for edges in [vec![&bottom, &top], vec![&right, &top, &bottom]] {
            let mesh = edge_surface(&edges, 8, 1e-7).unwrap();
            assert!((mesh.area() - 2.0).abs() < 1e-12);
        }
        assert!(edge_surface(&[&bottom, &right, &top, &unrelated], 8, 1e-7).is_err());
    }
}
