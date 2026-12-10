//! Planar profiles, region triangulation, and hatch clipping.

use super::profile_points;
use crate::{Curve, Mesh, Plane, Vec3};

const MAX_BOUNDARIES: usize = 32;
const MAX_VERTICES: usize = 8192;
const MAX_HATCH_ROWS: usize = 2048;
const MAX_HATCH_STROKES: usize = 8192;

type Point = [f64; 2];

struct Ring {
    points: Vec<Vec3>,
    uv: Vec<Point>,
    bounds: [Point; 2],
    area: f64,
}

pub(super) fn profile_plane(points: &[Vec3]) -> Option<(Plane, f64)> {
    let origin = points[0];
    let x = points
        .iter()
        .map(|&point| point - origin)
        .max_by(|a, b| a.length_sq().total_cmp(&b.length_sq()))?;
    let scale = x.length();
    if !scale.is_finite() || scale <= 1e-12 {
        return None;
    }
    let x = x / scale;
    let normal = points
        .iter()
        .map(|&point| x.cross((point - origin) / scale))
        .max_by(|a, b| a.length_sq().total_cmp(&b.length_sq()))?
        .normalized();
    if normal == Vec3::ZERO || !normal.is_finite() {
        return None;
    }
    Some((
        Plane {
            origin,
            x_axis: x,
            y_axis: normal.cross(x),
        },
        scale,
    ))
}

pub(super) fn on_plane(points: &[Vec3], plane: &Plane, scale: f64) -> bool {
    let normal = plane.normal();
    points.iter().all(|&point| {
        let delta = point - plane.origin;
        delta.dot(normal).abs() <= (scale * 1e-8).max(1e-10) + delta.length() * f64::EPSILON * 32.0
    })
}

pub(super) fn edges(points: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    points
        .iter()
        .copied()
        .zip(points.iter().copied().cycle().skip(1))
}

pub(super) fn cross(a: Point, b: Point, p: Point) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

fn bounds(points: &[Point]) -> [Point; 2] {
    points.iter().fold([points[0]; 2], |[min, max], &p| {
        [
            [min[0].min(p[0]), min[1].min(p[1])],
            [max[0].max(p[0]), max[1].max(p[1])],
        ]
    })
}

impl Ring {
    fn new(points: &[Vec3], plane: &Plane, scale: f64, command: &str) -> Result<Self, String> {
        let mut uv: Vec<Point> = points
            .iter()
            .map(|&point| {
                let local = point - plane.origin;
                [local.dot(plane.x_axis), local.dot(plane.y_axis)]
            })
            .collect();
        uv.dedup();
        if uv.first() == uv.last() {
            uv.pop();
        }
        if uv.len() < 3 || uv.iter().flatten().any(|n| !n.is_finite()) {
            return Err(format!(
                "{command} needs at least three distinct finite vertices per boundary."
            ));
        }
        let base = uv[0];
        let normalized: Vec<_> = uv
            .iter()
            .map(|p| [(p[0] - base[0]) / scale, (p[1] - base[1]) / scale])
            .collect();
        if crate::area::boundary_crosses(&normalized) {
            return Err(format!(
                "{command} requires simple boundaries with no self intersections."
            ));
        }
        let area = edges(&uv).map(|(a, b)| cross(base, a, b)).sum::<f64>() * 0.5;
        if !area.is_finite() || area.abs() <= scale * scale * 1e-12 {
            return Err(format!("{command} found a boundary with zero area."));
        }
        let points = uv.iter().map(|&[x, y]| plane.point_at(x, y)).collect();
        Ok(Self {
            points,
            bounds: bounds(&uv),
            uv,
            area,
        })
    }

    fn contains_point(&self, [x, y]: Point) -> bool {
        edges(&self.uv).fold(false, |inside, (a, b)| {
            let crossing =
                (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0];
            inside ^ crossing
        })
    }
}

fn contact(a: &Ring, b: &Ring) -> bool {
    let overlaps = |[lo, hi]: [Point; 2], [b_lo, b_hi]: [Point; 2]| {
        (0..2).all(|axis| lo[axis] <= b_hi[axis] && b_lo[axis] <= hi[axis])
    };
    if !overlaps(a.bounds, b.bounds) {
        return false;
    }
    let separated = |p, q, c, d| {
        let sides = [cross(p, q, c), cross(p, q, d)];
        sides.iter().all(|&side| side < 0.0) || sides.iter().all(|&side| side > 0.0)
    };
    edges(&a.uv).any(|(p, q)| {
        let first = bounds(&[p, q]);
        edges(&b.uv).any(|(c, d)| {
            overlaps(first, bounds(&[c, d])) && !separated(p, q, c, d) && !separated(c, d, p, q)
        })
    })
}

fn mesh_region(outer: &Ring, holes: &[&Ring], command: &str) -> Result<Mesh, String> {
    let mut mesh = Mesh::new();
    let mut vertices = Vec::new();
    let mut hole_indices = Vec::new();
    let base = outer.uv[0];
    for (i, ring) in std::iter::once(outer)
        .chain(holes.iter().copied())
        .enumerate()
    {
        if i != 0 {
            hole_indices.push(mesh.positions.len());
        }
        mesh.positions.extend_from_slice(&ring.points);
        vertices.extend(
            ring.uv
                .iter()
                .flat_map(|p| [p[0] - base[0], p[1] - base[1]]),
        );
    }
    let triangles = earcutr::earcut(&vertices, &hole_indices, 2)
        .map_err(|_| format!("{command} could not triangulate the region."))?;
    let deviation = earcutr::deviation(&vertices, &hole_indices, 2, &triangles);
    if triangles.is_empty() || !deviation.is_finite() || deviation > 1e-8 {
        return Err(format!(
            "{command} triangulation did not cover the expected area."
        ));
    }
    let point = |i: usize| [vertices[2 * i], vertices[2 * i + 1]];
    for triangle in triangles.chunks_exact(3) {
        let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
        let orientation = cross(point(a), point(b), point(c));
        let [b, c] = if orientation.signum() == outer.area.signum() {
            [b, c]
        } else {
            [c, b]
        };
        mesh.indices.push([a as u32, b as u32, c as u32]);
    }
    mesh.recompute_normals();
    Ok(mesh)
}

fn boundary_contacts(rings: &[Ring]) -> Vec<Vec<bool>> {
    let count = rings.len();
    let mut contacts = vec![vec![false; count]; count];
    for i in 0..count {
        for j in 0..i {
            let crosses = contact(&rings[i], &rings[j]);
            contacts[i][j] = crosses;
            contacts[j][i] = crosses;
        }
    }
    contacts
}

fn group_regions(
    rings: &[Ring],
    contacts: &[Vec<bool>],
    command: &str,
) -> Result<Vec<Mesh>, String> {
    let count = rings.len();
    let parents: Vec<_> = rings
        .iter()
        .enumerate()
        .map(|(i, ring)| {
            (0..count)
                .filter(|&j| {
                    !contacts[i][j]
                        && rings[j].area.abs() > ring.area.abs()
                        && rings[j].contains_point(ring.uv[0])
                })
                .min_by(|&a, &b| rings[a].area.abs().total_cmp(&rings[b].area.abs()))
        })
        .collect();
    let mut output = Vec::new();
    for (i, outer) in rings.iter().enumerate() {
        let mut ancestor = parents[i];
        let mut is_hole = false;
        while let Some(j) = ancestor {
            ancestor = parents[j];
            is_hole = !is_hole;
        }
        if is_hole {
            continue;
        }
        let holes: Vec<_> = (0..count).filter(|&j| parents[j] == Some(i)).collect();
        for (index, &a) in holes.iter().enumerate() {
            if holes[..index].iter().any(|&b| contacts[a][b]) {
                return Err(format!(
                    "{command} found intersecting holes inside one region."
                ));
            }
        }
        let holes: Vec<_> = holes.iter().map(|&j| &rings[j]).collect();
        output.push(mesh_region(outer, &holes, command)?);
    }
    Ok(output)
}

fn boundary_groups(
    boundaries: &[Curve],
    segments: usize,
    command: &str,
) -> Result<Vec<(Plane, Vec<Ring>)>, String> {
    if !(1..=MAX_BOUNDARIES).contains(&boundaries.len()) || !(3..=2048).contains(&segments) {
        return Err(format!(
            "{command} needs 1 to 32 boundaries and 3 to 2048 segments."
        ));
    }
    let mut groups: Vec<(Plane, Vec<Ring>)> = Vec::new();
    let mut vertex_count = 0;
    for boundary in boundaries {
        let (points, closed) = profile_points(boundary, segments);
        vertex_count += points.len();
        if !closed
            || points.len() < 3
            || vertex_count > MAX_VERTICES
            || points.iter().any(|p| !p.is_finite())
        {
            return Err(format!("{command} needs closed finite boundaries with at least three points and at most 8192 sampled vertices total."));
        }
        let (plane, scale) = profile_plane(&points)
            .ok_or_else(|| format!("{command} requires nondegenerate planar boundaries."))?;
        if !on_plane(&points, &plane, scale) {
            return Err(format!("{command} requires planar boundaries."));
        }
        if let Some((plane, rings)) = groups
            .iter_mut()
            .find(|(plane, _)| on_plane(&points, plane, scale))
        {
            rings.push(Ring::new(&points, plane, scale, command)?);
        } else {
            groups.push((plane, vec![Ring::new(&points, &plane, scale, command)?]));
        }
    }
    Ok(groups)
}

/// Triangulate closed planar rings. A wholly contained ring cuts a hole and
/// a ring inside a hole produces an island. Separate planes remain separate.
pub fn planar_regions(boundaries: &[Curve], segments: usize) -> Result<Vec<Mesh>, String> {
    let mut output = Vec::new();
    for (_, rings) in boundary_groups(boundaries, segments, "PlanarSrf")? {
        output.extend(group_regions(
            &rings,
            &boundary_contacts(&rings),
            "PlanarSrf",
        )?);
    }
    Ok(output)
}

/// Fill closed planar hatch regions, preserving holes and nested islands.
pub fn planar_hatch_solid(boundaries: &[Curve], segments: usize) -> Result<Vec<Mesh>, String> {
    let mut output = Vec::new();
    for (_, rings) in boundary_groups(boundaries, segments, "Hatch")? {
        let contacts = boundary_contacts(&rings);
        if contacts.iter().flatten().any(|contact| *contact) {
            return Err("Hatch boundaries on one plane cannot cross or touch.".into());
        }
        output.extend(group_regions(&rings, &contacts, "Hatch")?);
    }
    Ok(output)
}

fn hatch_frame(plane: Plane, reference: Plane, angle: f64) -> Plane {
    let mut normal = plane.normal();
    for axis in [reference.normal(), reference.x_axis, reference.y_axis] {
        let alignment = normal.dot(axis);
        if alignment.abs() > 1e-8 {
            if alignment < 0.0 {
                normal = -normal;
            }
            break;
        }
    }
    let mut x_axis = reference.x_axis - normal * reference.x_axis.dot(normal);
    if x_axis.length() <= 1e-8 {
        x_axis = reference.y_axis - normal * reference.y_axis.dot(normal);
    }
    let x_axis = x_axis.normalized();
    let (sin, cos) = angle.sin_cos();
    let x_axis = x_axis * cos + normal.cross(x_axis) * sin;
    Plane {
        origin: plane.origin,
        x_axis,
        y_axis: normal.cross(x_axis),
    }
}

fn hatch_intersections(
    profiles: &[Vec<Point>],
    offset: f64,
    tolerance: f64,
    intersections: &mut Vec<f64>,
) {
    intersections.clear();
    for points in profiles {
        for (a, b) in edges(points) {
            // Use a half-open crossing rule, counting a vertex on the row as
            // below the ray so neighboring edges agree after projection.
            if (a[1] - offset > tolerance) != (b[1] - offset > tolerance) {
                let ratio = ((offset - a[1]) / (b[1] - a[1])).clamp(0.0, 1.0);
                intersections.push(a[0] + (b[0] - a[0]) * ratio);
            }
        }
    }
    intersections.sort_unstable_by(f64::total_cmp);
}

/// Clip regularly spaced planar strokes to closed regions with holes and islands.
pub fn planar_hatch_lines(
    boundaries: &[Curve],
    spacing: f64,
    angle: f64,
    reference: Plane,
    segments: usize,
) -> Result<Vec<Curve>, String> {
    let family = HatchFamily {
        spacing,
        angle,
        reference,
    };
    required_hatch_strokes(boundaries, &[family], segments)
}

/// Clip two perpendicular stroke families to the same planar boundaries.
pub fn planar_cross_hatch_lines(
    boundaries: &[Curve],
    spacing: f64,
    angle: f64,
    reference: Plane,
    segments: usize,
) -> Result<Vec<Curve>, String> {
    let angle = angle.rem_euclid(std::f64::consts::TAU);
    let family = HatchFamily {
        spacing,
        angle,
        reference,
    };
    required_hatch_strokes(
        boundaries,
        &[
            family,
            HatchFamily {
                angle: angle + std::f64::consts::FRAC_PI_2,
                ..family
            },
        ],
        segments,
    )
}

#[derive(Clone, Copy)]
pub(crate) struct HatchFamily {
    pub(crate) spacing: f64,
    pub(crate) angle: f64,
    pub(crate) reference: Plane,
}

fn required_hatch_strokes(
    boundaries: &[Curve],
    families: &[HatchFamily],
    segments: usize,
) -> Result<Vec<Curve>, String> {
    let output = planar_hatch_families(boundaries, families, segments)?;
    if output.is_empty() {
        return Err(
            "No hatch lines fit inside the selected boundaries at this spacing and angle.".into(),
        );
    }
    Ok(output.into_iter().map(|(_, curve)| curve).collect())
}

pub(crate) fn planar_hatch_families(
    boundaries: &[Curve],
    families: &[HatchFamily],
    segments: usize,
) -> Result<Vec<(usize, Curve)>, String> {
    for family in families {
        if !family.spacing.is_finite() || family.spacing <= 0.0 || !family.angle.is_finite() {
            return Err("Hatch needs a finite positive spacing and a finite angle.".into());
        }
        if !family.reference.origin.is_finite() || family.reference.normal() == Vec3::ZERO {
            return Err("Hatch needs a valid reference plane.".into());
        }
    }
    let mut output = Vec::new();
    let mut remaining_rows = MAX_HATCH_ROWS;
    for (plane, rings) in boundary_groups(boundaries, segments, "Hatch")? {
        for (index, ring) in rings.iter().enumerate() {
            if rings[..index].iter().any(|other| contact(ring, other)) {
                return Err("Hatch boundaries on one plane cannot cross or touch.".into());
            }
        }
        for (
            index,
            &HatchFamily {
                spacing,
                angle,
                reference,
            },
        ) in families.iter().enumerate()
        {
            clip_hatch_rows(
                &rings,
                hatch_frame(plane, reference, angle),
                reference.origin,
                spacing,
                &mut remaining_rows,
                |curve| {
                    if output.len() == MAX_HATCH_STROKES {
                        return Err(format!(
                            "Hatch exceeds {MAX_HATCH_STROKES} line segments. Increase the spacing."
                        ));
                    }
                    output.push((index, curve));
                    Ok(())
                },
            )?;
        }
    }
    Ok(output)
}

fn clip_hatch_rows(
    rings: &[Ring],
    frame: Plane,
    base: Vec3,
    spacing: f64,
    remaining_rows: &mut usize,
    mut emit: impl FnMut(Curve) -> Result<(), String>,
) -> Result<(), String> {
    if !frame.x_axis.is_finite() || frame.x_axis == Vec3::ZERO {
        return Err("Hatch needs a valid reference plane.".into());
    }
    let profiles: Vec<Vec<Point>> = rings
        .iter()
        .map(|ring| {
            ring.points
                .iter()
                .map(|point| {
                    let local = *point - frame.origin;
                    [local.dot(frame.x_axis), local.dot(frame.y_axis)]
                })
                .collect()
        })
        .collect();
    let (min, max) = profiles
        .iter()
        .flatten()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), point| {
            (min.min(point[1]), max.max(point[1]))
        });
    let phase = (base - frame.origin).dot(frame.y_axis).rem_euclid(spacing);
    let tolerance = ((max - min) * 1e-12).max(1e-12);
    let first = ((min + tolerance - phase) / spacing).floor() + 1.0;
    let last = ((max - tolerance - phase) / spacing).ceil() - 1.0;
    let rows = (last - first + 1.0).max(0.0);
    if !first.is_finite() || !last.is_finite() || rows > *remaining_rows as f64 {
        return Err(format!(
            "Hatch exceeds {MAX_HATCH_ROWS} pattern rows. Increase the spacing."
        ));
    }
    let rows = rows as usize;
    *remaining_rows -= rows;
    let mut intersections = Vec::new();
    for row in 0..rows {
        let offset = (first + row as f64) * spacing + phase;
        if offset <= min + tolerance || offset >= max - tolerance {
            continue;
        }
        hatch_intersections(&profiles, offset, tolerance, &mut intersections);
        for pair in intersections.chunks_exact(2) {
            if pair[1] - pair[0] <= tolerance {
                continue;
            }
            emit(Curve::Line {
                a: frame.point_at(pair[0], offset),
                b: frame.point_at(pair[1], offset),
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rectangle(plane: &Plane, x: f64, y: f64, width: f64, height: f64) -> Curve {
        Curve::Polyline {
            points: [
                (x, y),
                (x + width, y),
                (x + width, y + height),
                (x, y + height),
            ]
            .map(|(x, y)| plane.point_at(x, y))
            .to_vec(),
            closed: true,
        }
    }

    #[test]
    fn cross_hatch_clips_perpendicular_strokes_to_the_same_hole() {
        let plane = Plane::world_xy();
        let outer = rectangle(&plane, 0.0, 0.0, 10.0, 8.0);
        let hole = rectangle(&plane, 3.0, 2.0, 4.0, 4.0);
        let lines = planar_cross_hatch_lines(&[outer, hole], 1.0, 0.0, plane, 32).unwrap();
        let central: Vec<_> = lines
            .iter()
            .filter_map(|line| {
                let Curve::Line { a, b } = line else {
                    panic!("expected hatch strokes");
                };
                let horizontal = (a.y - 4.0).abs() < 1e-10 && (b.y - 4.0).abs() < 1e-10;
                let vertical = (a.x - 5.0).abs() < 1e-10 && (b.x - 5.0).abs() < 1e-10;
                (horizontal || vertical).then_some((horizontal, line.length()))
            })
            .collect();
        assert_eq!(central.len(), 4);
        assert!(central.iter().all(|(horizontal, length)| {
            (length - if *horizontal { 3.0 } else { 2.0 }).abs() < 1e-10
        }));
    }

    #[test]
    fn solid_hatch_fills_planar_regions_around_holes_and_islands() {
        let plane = Plane::from_normal(Vec3::new(40.0, 20.0, 8.0), Vec3::new(1.0, -2.0, 3.0));
        let outer = rectangle(&plane, 0.0, 0.0, 10.0, 8.0);
        let hole = rectangle(&plane, 3.0, 2.0, 4.0, 4.0);
        let island = rectangle(&plane, 4.0, 3.0, 2.0, 2.0);
        let fills = planar_hatch_solid(&[outer.clone(), hole, island], 32).unwrap();
        assert_eq!(fills.len(), 2);
        assert!((fills[0].area() - 64.0).abs() < 1e-9);
        assert!((fills[1].area() - 4.0).abs() < 1e-9);
        let touching = rectangle(&plane, 10.0, 0.0, 3.0, 3.0);
        assert!(planar_hatch_solid(&[outer, touching], 32).is_err());
    }

    #[test]
    fn hatch_clips_and_keeps_nested_islands() {
        let plane = Plane::world_xy();
        let outer = rectangle(&plane, 0.0, 0.0, 10.0, 8.0);
        let hole = rectangle(&plane, 3.0, 2.0, 4.0, 4.0).reversed().unwrap();
        let island = rectangle(&plane, 4.0, 3.0, 2.0, 2.0);
        let lines = planar_hatch_lines(&[hole.clone(), island, outer.clone()], 1.0, 0.0, plane, 32)
            .unwrap();
        let intervals: Vec<_> = lines
            .iter()
            .filter_map(|line| {
                let Curve::Line { a, b } = line else {
                    panic!("expected hatch lines")
                };
                assert!((a.y - b.y).abs() < 1e-12 && a.y > 0.0 && a.y < 8.0);
                ((a.y - 4.0).abs() < 1e-12).then_some((a.x, b.x))
            })
            .collect();
        assert_eq!(intervals.len(), 3);
        for ((x, y), (expected_x, expected_y)) in
            intervals
                .into_iter()
                .zip([(0.0, 3.0), (4.0, 6.0), (7.0, 10.0)])
        {
            assert!((x - expected_x).abs() < 1e-10 && (y - expected_y).abs() < 1e-10);
        }

        let crossing = rectangle(&plane, 8.0, 0.0, 3.0, 3.0);
        assert!(planar_hatch_lines(&[outer.clone(), crossing], 1.0, 0.0, plane, 32).is_err());
        assert!(planar_hatch_lines(&[outer], 1e-9, 0.0, plane, 32).is_err());
        let tilted = Plane::from_normal(Vec3::new(40.0, 20.0, 8.0), Vec3::new(1.0, -2.0, 3.0));
        let ring = rectangle(&tilted, 0.0, 0.0, 10.0, 8.0);
        let lines = planar_hatch_lines(&[ring], 1.0, 0.0, tilted, 32).unwrap();
        assert_eq!(lines.len(), 7);
        assert!(lines
            .iter()
            .all(|line| (line.length() - 10.0).abs() < 1e-10));
    }

    #[test]
    fn tilted_outer_hole_and_island_have_expected_area_and_orientation() {
        let plane = Plane::from_normal(Vec3::new(200.0, -70.0, 23.0), Vec3::new(1.0, 2.0, 3.0));
        let outer = rectangle(&plane, 0.0, 0.0, 10.0, 8.0);
        let hole = rectangle(&plane, 1.0, 1.0, 5.0, 4.0).reversed().unwrap();
        let island = rectangle(&plane, 2.0, 2.0, 2.0, 1.0);
        let meshes = planar_regions(&[hole, island, outer], 32).unwrap();
        assert_eq!(meshes.len(), 2);
        assert!((meshes[0].area() - 2.0).abs() < 1e-9);
        assert!((meshes[1].area() - 60.0).abs() < 1e-9);
        for mesh in meshes {
            assert!(mesh
                .normals
                .iter()
                .all(|normal| normal.dot(plane.normal()) > 0.999999));
        }
    }

    #[test]
    fn partially_overlapping_roots_and_different_planes_produce_separate_surfaces() {
        let plane = Plane::world_xy();
        let shifted = Plane {
            origin: Vec3::Z,
            ..plane
        };
        let meshes = planar_regions(
            &[
                rectangle(&plane, 0.0, 0.0, 4.0, 4.0),
                rectangle(&plane, 2.0, 2.0, 4.0, 4.0),
                rectangle(&shifted, 0.5, 0.5, 2.0, 2.0),
            ],
            32,
        )
        .unwrap();
        assert_eq!(meshes.len(), 3);
        for (mesh, expected) in meshes.iter().zip([16.0, 16.0, 4.0]) {
            assert!((mesh.area() - expected).abs() < 1e-9);
        }
    }

    #[test]
    fn invalid_boundaries_and_crossing_holes_fail_before_meshing() {
        let plane = Plane::world_xy();
        let outer = rectangle(&plane, 0.0, 0.0, 10.0, 10.0);
        let a = rectangle(&plane, 1.0, 1.0, 4.0, 4.0);
        let b = rectangle(&plane, 3.0, 3.0, 4.0, 4.0);
        assert!(planar_regions(&[outer, a, b], 32)
            .unwrap_err()
            .contains("intersecting holes"));
        let bow = Curve::Polyline {
            closed: true,
            points: [
                Vec3::ZERO,
                Vec3::new(2.0, 2.0, 0.0),
                Vec3::new(0.0, 2.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
            ]
            .to_vec(),
        };
        assert!(planar_regions(&[bow], 32).is_err());
    }
}
