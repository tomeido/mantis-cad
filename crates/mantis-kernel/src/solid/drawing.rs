//! Orthographic and perspective feature curves clipped against triangle faces.

mod projection;
pub use projection::DrawingPerspective;
use projection::Projection;

use super::{edges::feature_segments, tolerance_valid, welded_mesh, Weld, MAX_FRAGMENTS};
use crate::{BBox, Curve, Mesh, Plane, Vec3};
use std::collections::BTreeSet;

const MAX_TRIANGLES: usize = 12_000;
const MAX_EDGE_FACE_PAIRS: usize = 12_000_000;

fn flat(p: Vec3) -> Vec3 {
    Vec3::new(p.x, p.y, 0.0)
}

fn cross_xy(a: Vec3, b: Vec3) -> f64 {
    a.x * b.y - a.y * b.x
}

struct ProjectedFace {
    origin: Vec3,
    edge_u: Vec3,
    edge_v: Vec3,
    inverse_area: f64,
    bounds: BBox,
}

impl ProjectedFace {
    fn new(points: [Vec3; 3], tolerance: f64) -> Option<Self> {
        let [origin, b, c] = points;
        let edge_u = b - origin;
        let edge_v = c - origin;
        let area = cross_xy(edge_u, edge_v);
        let longest = [edge_u, edge_v, c - b]
            .into_iter()
            .map(|edge| flat(edge).length())
            .fold(0.0, f64::max);
        (area.abs() > tolerance * longest).then(|| Self {
            origin,
            edge_u,
            edge_v,
            inverse_area: area.recip(),
            bounds: BBox::from_points(&points),
        })
    }

    fn depth_constraints(&self, p: Vec3, tolerance: f64) -> [f64; 4] {
        let relative = p - self.origin;
        let u = cross_xy(relative, self.edge_v) * self.inverse_area;
        let v = cross_xy(self.edge_u, relative) * self.inverse_area;
        let separation = u * self.edge_u.z + v * self.edge_v.z - relative.z;
        [u, v, 1.0 - u - v, separation - tolerance]
    }

    fn hidden_interval(
        &self,
        segment: [Vec3; 2],
        bounds: BBox,
        tolerance: f64,
    ) -> Option<[f64; 2]> {
        if bounds.min.x > self.bounds.max.x
            || self.bounds.min.x > bounds.max.x
            || bounds.min.y > self.bounds.max.y
            || self.bounds.min.y > bounds.max.y
            || self.bounds.max.z <= bounds.min.z + tolerance
        {
            return None;
        }
        let [a, b] = segment.map(|p| self.depth_constraints(p, tolerance));
        if a[3] <= 0.0 && b[3] <= 0.0 {
            return None;
        }
        // All four constraints vary linearly along the segment. Clip to the
        // face footprint and keep the part that is farther from the viewer.
        let [mut start, mut end] = [0.0_f64, 1.0_f64];
        for (at_start, at_end) in a.into_iter().zip(b) {
            if at_start < 0.0 {
                if at_end <= 0.0 {
                    return None;
                }
                start = start.max(at_start / (at_start - at_end));
            } else if at_end < 0.0 {
                end = end.min(at_start / (at_start - at_end));
            }
        }
        (end > start).then_some([start, end])
    }
}

fn uncovered_intervals(covered: &[[f64; 2]], minimum: f64) -> impl Iterator<Item = [f64; 2]> + '_ {
    let mut covered_end = 0.0_f64;
    covered
        .iter()
        .copied()
        .chain([[1.0, 1.0]])
        .filter_map(move |[start, end]| {
            let gap = [covered_end, start];
            covered_end = covered_end.max(end);
            (gap[1] - gap[0] > minimum).then_some(gap)
        })
}

fn merge_intervals(ranges: &mut Vec<[f64; 2]>) {
    ranges.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
    let mut count = 0;
    for i in 0..ranges.len() {
        let [start, end] = ranges[i];
        if count > 0 && start <= ranges[count - 1][1] {
            ranges[count - 1][1] = end.max(ranges[count - 1][1]);
        } else {
            ranges[count] = [start, end];
            count += 1;
        }
    }
    ranges.truncate(count);
}

struct DrawingLines {
    points: Weld,
    edges: BTreeSet<(u32, u32)>,
}

impl DrawingLines {
    fn new(tolerance: f64) -> Self {
        Self {
            points: Weld::new(tolerance),
            edges: BTreeSet::new(),
        }
    }

    fn add(&mut self, [a, b]: [Vec3; 2]) -> Result<(), String> {
        let a = self.points.add(a)?;
        let b = self.points.add(b)?;
        if a != b {
            self.edges.insert((a.min(b), a.max(b)));
        }
        if self.edges.len() > MAX_FRAGMENTS {
            return Err("Make2D drawing has too many curve segments".into());
        }
        Ok(())
    }

    fn segments(&self) -> impl Iterator<Item = [Vec3; 2]> + '_ {
        self.edges
            .iter()
            .map(|&(a, b)| [a, b].map(|index| self.points.points[index as usize]))
    }

    fn curves(&self) -> Vec<Curve> {
        self.segments().map(|[a, b]| Curve::Line { a, b }).collect()
    }
}

fn coincident_interval([a, b]: [Vec3; 2], other: [Vec3; 2], tolerance: f64) -> Option<[f64; 2]> {
    let direction = b - a;
    let length = direction.length();
    let points = other.map(|point| point - a);
    if points
        .into_iter()
        .any(|point| cross_xy(direction, point).abs() > length * tolerance)
    {
        return None;
    }
    let [u, v] = points.map(|point| direction.dot(point) / (length * length));
    let start = u.min(v).max(0.0);
    let end = u.max(v).min(1.0);
    (end > start).then_some([start, end])
}

fn hidden_lines(
    hidden: &DrawingLines,
    visible: &DrawingLines,
    tolerance: f64,
) -> Result<Vec<Curve>, String> {
    if hidden.edges.len().saturating_mul(visible.edges.len()) > MAX_EDGE_FACE_PAIRS {
        return Err("Make2D exceeded the hidden-line work limit. Reduce mesh resolution.".into());
    }
    let mut result = DrawingLines::new(tolerance);
    let mut covered = Vec::new();
    for [a, b] in hidden.segments() {
        // A visible edge takes precedence wherever it lies on the same line.
        covered.extend(
            visible
                .segments()
                .filter_map(|other| coincident_interval([a, b], other, tolerance)),
        );
        merge_intervals(&mut covered);
        for span in uncovered_intervals(&covered, tolerance / a.distance(b)) {
            result.add(span.map(|t| a.lerp(b, t)))?;
        }
        covered.clear();
    }
    Ok(result.curves())
}

/// Project visible boundaries, creases, and silhouettes along the plane normal
/// to world XY. The returned lines keep scale and accept an XY drawing offset.
pub fn mesh_make_2d(
    meshes: &[&Mesh],
    plane: Plane,
    offset: Vec3,
    tolerance: f64,
) -> Result<Vec<Curve>, String> {
    mesh_drawing(
        meshes,
        Projection::Parallel(plane),
        offset,
        tolerance,
        false,
    )
}

/// Project occluded feature edges to world XY. Exclude spans drawn as visible
/// curves at the same position so the two drawings can be combined.
pub fn mesh_make_2d_hidden(
    meshes: &[&Mesh],
    plane: Plane,
    offset: Vec3,
    tolerance: f64,
) -> Result<Vec<Curve>, String> {
    mesh_drawing(meshes, Projection::Parallel(plane), offset, tolerance, true)
}

/// Project along sight lines from a perspective eye. Clip geometry at the near
/// plane and place the image on world XY at the supplied drawing offset.
pub fn mesh_make_2d_perspective(
    meshes: &[&Mesh],
    camera: DrawingPerspective,
    offset: Vec3,
    hidden: bool,
    tolerance: f64,
) -> Result<Vec<Curve>, String> {
    mesh_drawing(
        meshes,
        Projection::Perspective(camera),
        offset,
        tolerance,
        hidden,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawingLayout {
    FirstAngle,
    ThirdAngle,
}

/// Lay out front, top, side, and parallel isometric views in that order.
/// Align the principal views at model scale and leave a common drawing gap.
pub fn mesh_make_2d_layout(
    meshes: &[&Mesh],
    origin: Vec3,
    layout: DrawingLayout,
    hidden: bool,
    tolerance: f64,
) -> Result<[Vec<Curve>; 4], String> {
    let bounds = meshes
        .iter()
        .fold(BBox::EMPTY, |bounds, mesh| bounds.union(mesh.bbox()));
    if bounds.is_empty() {
        return Err("Make2D layout needs mesh geometry".into());
    }
    let Vec3 {
        x: width,
        y: depth,
        z: height,
    } = bounds.max - bounds.min;
    let gap = (0.1 * width.max(depth).max(height)).max(4.0 * tolerance);
    let third = layout == DrawingLayout::ThirdAngle;
    let frame = |x_axis, y_axis| Plane {
        origin: Vec3::ZERO,
        x_axis,
        y_axis,
    };
    let front = frame(Vec3::X, Vec3::Z);
    let top = Plane::world_xy();
    let side = frame(if third { Vec3::Y } else { -Vec3::Y }, Vec3::Z);
    let iso_x = Vec3::new(1.0, 1.0, 0.0).normalized();
    let iso_y = Vec3::new(-1.0, 1.0, 2.0).normalized();
    let iso = frame(iso_x, iso_y);
    // The extrema of a projection of a box occur at its corners.
    let mut iso_bounds = BBox::EMPTY;
    for x in [bounds.min.x, bounds.max.x] {
        for y in [bounds.min.y, bounds.max.y] {
            for z in [bounds.min.z, bounds.max.z] {
                let corner = Vec3::new(x, y, z);
                iso_bounds.include(Vec3::new(corner.dot(iso_x), corner.dot(iso_y), 0.0));
            }
        }
    }
    let side_x = width + gap;
    let upper_row = height + gap;
    let top_y = if third {
        upper_row - bounds.min.y
    } else {
        -depth - gap - bounds.min.y
    };
    let iso_row = if third {
        upper_row - iso_bounds.min.y
    } else {
        -gap - iso_bounds.max.y
    };
    let side_x_min = if third { bounds.min.y } else { -bounds.max.y };
    let placements = [
        (front, Vec3::new(-bounds.min.x, -bounds.min.z, 0.0)),
        (top, Vec3::new(-bounds.min.x, top_y, 0.0)),
        (side, Vec3::new(side_x - side_x_min, -bounds.min.z, 0.0)),
        (iso, Vec3::new(side_x - iso_bounds.min.x, iso_row, 0.0)),
    ];
    let mut result = std::array::from_fn(|_| Vec::new());
    for ((plane, offset), lines) in placements.into_iter().zip(&mut result) {
        *lines = mesh_drawing(
            meshes,
            Projection::Parallel(plane),
            origin + offset,
            tolerance,
            hidden,
        )?;
    }
    Ok(result)
}

fn mesh_drawing(
    meshes: &[&Mesh],
    projection: Projection,
    offset: Vec3,
    tolerance: f64,
    want_hidden: bool,
) -> Result<Vec<Curve>, String> {
    tolerance_valid(tolerance)?;
    if !projection.is_valid() {
        return Err(
            "Make2D perspective needs a positive near plane and a finite focus distance".into(),
        );
    }
    let plane = projection.frame();
    if !plane.origin.is_finite()
        || !plane.x_axis.is_finite()
        || !plane.y_axis.is_finite()
        || (plane.x_axis.length() - 1.0).abs() > 1e-8
        || (plane.y_axis.length() - 1.0).abs() > 1e-8
        || plane.x_axis.dot(plane.y_axis).abs() > 1e-8
        || !offset.is_finite()
        || offset.z != 0.0
    {
        return Err("Make2D needs an orthonormal drawing plane and a finite XY offset".into());
    }
    if meshes.is_empty()
        || meshes
            .iter()
            .map(|mesh| mesh.indices.len())
            .fold(0, usize::saturating_add)
            > MAX_TRIANGLES
    {
        return Err(format!(
            "Make2D needs meshes totaling up to {MAX_TRIANGLES} triangles"
        ));
    }
    let normal = plane.normal();
    let local = |point| projection.local(point, normal);
    let mut segments = Vec::new();
    let mut faces = Vec::new();
    for input in meshes {
        let mesh = welded_mesh(input, tolerance, false, MAX_TRIANGLES)?;
        let vertices: Vec<_> = mesh.positions.iter().copied().map(local).collect();
        if vertices.iter().any(|point| !point.is_finite()) {
            return Err("Make2D projection contains non-finite coordinates".into());
        }
        for segment in feature_segments(&mesh, false, Some(projection.observer(normal))) {
            if let Some([a, b]) = projection.segment(segment.map(local)) {
                if !a.is_finite() || !b.is_finite() {
                    return Err("Make2D projection contains non-finite coordinates".into());
                }
                if flat(b - a).length() > tolerance {
                    segments.push([a, b]);
                }
            }
        }
        for triangle in &mesh.indices {
            let (polygon, count) = projection.triangle(triangle.map(|id| vertices[id as usize]));
            if polygon[..count].iter().any(|point| !point.is_finite()) {
                return Err("Make2D projection contains non-finite coordinates".into());
            }
            for pair in polygon[1..count.max(1)].windows(2) {
                faces.extend(ProjectedFace::new(
                    [polygon[0], pair[0], pair[1]],
                    tolerance,
                ));
            }
        }
    }
    if segments.len().saturating_mul(faces.len()) > MAX_EDGE_FACE_PAIRS {
        return Err("Make2D exceeded the visibility work limit. Reduce mesh resolution.".into());
    }

    let mut visible = DrawingLines::new(tolerance);
    let mut hidden_segments = DrawingLines::new(tolerance);
    let mut covered = Vec::new();
    for [a, b] in segments {
        let bounds = BBox::from_points(&[a, b]);
        covered.extend(faces.iter().filter_map(|face| {
            let depth_tolerance = projection.depth_tolerance(face.bounds, bounds, tolerance);
            face.hidden_interval([a, b], bounds, depth_tolerance)
        }));
        merge_intervals(&mut covered);
        let minimum = tolerance / flat(b - a).length();
        let project_span = |span: [f64; 2]| span.map(|t| flat(a.lerp(b, t)) + offset);
        for span in uncovered_intervals(&covered, minimum) {
            visible.add(project_span(span))?;
        }
        if want_hidden {
            for &span in &covered {
                if span[1] - span[0] > minimum {
                    hidden_segments.add(project_span(span))?;
                }
            }
        }
        covered.clear();
    }
    if want_hidden {
        hidden_lines(&hidden_segments, &visible, tolerance)
    } else {
        Ok(visible.curves())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_keeps_four_outline_edges_and_skips_triangulation() {
        let mesh = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        let lines = mesh_make_2d(&[&mesh], Plane::world_xy(), Vec3::X * 10.0, 1e-7).unwrap();
        assert_eq!(lines.len(), 4);
        assert!((lines.iter().map(Curve::length).sum::<f64>() - 10.0).abs() < 1e-12);
        assert!(lines.iter().all(|line| {
            let bounds = line.bbox();
            bounds.min.z == 0.0 && bounds.max.z == 0.0 && bounds.min.x >= 10.0
        }));
    }

    #[test]
    fn overlapping_meshes_clip_a_rear_edge_at_both_sides_of_an_occluder() {
        let panel = |origin, width, height| Mesh {
            positions: [
                Vec3::ZERO,
                Vec3::X * width,
                Vec3::new(width, height, 0.0),
                Vec3::Y * height,
            ]
            .map(|point| origin + point)
            .to_vec(),
            indices: vec![[0, 1, 2], [0, 2, 3]],
            normals: vec![],
        };
        let rear = panel(Vec3::ZERO, 6.0, 2.0);
        let front = panel(Vec3::new(2.0, -1.0, 1.0), 2.0, 2.0);
        let lines = mesh_make_2d(&[&rear, &front], Plane::world_xy(), Vec3::ZERO, 1e-7).unwrap();
        let mut bottom = lines
            .iter()
            .filter_map(|line| {
                let bounds = line.bbox();
                (bounds.min.y == 0.0 && bounds.max.y == 0.0).then_some([bounds.min.x, bounds.max.x])
            })
            .collect::<Vec<_>>();
        bottom.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
        assert_eq!(bottom, [[0.0, 2.0], [4.0, 6.0]]);
    }

    #[test]
    fn hidden_lines_omit_coincident_outlines_and_keep_only_the_covered_span() {
        let rear = Mesh::box_mesh(&Plane::world_xy(), 6.0, 2.0, 1.0);
        let front = Mesh::box_mesh(
            &Plane::world_xy_at(Vec3::new(2.0, -1.0, 2.0)),
            2.0,
            2.0,
            1.0,
        );
        let project = |meshes: &[&Mesh]| {
            mesh_make_2d_hidden(meshes, Plane::world_xy(), Vec3::X * 10.0, 1e-7).unwrap()
        };
        assert!(project(&[&rear]).is_empty());
        let lines = project(&[&rear, &front]);
        let [line] = lines.as_slice() else {
            panic!("expected one hidden line, got {lines:?}");
        };
        assert_eq!(line.bbox().min, Vec3::new(12.0, 0.0, 0.0));
        assert_eq!(line.bbox().max, Vec3::new(14.0, 0.0, 0.0));
    }

    #[test]
    fn first_and_third_angle_layouts_align_principal_views_and_fit_an_isometric_view() {
        let cube_plane = Plane::world_xy_at(Vec3::new(4.0, 8.0, 16.0));
        let mesh = Mesh::box_mesh(&cube_plane, 2.0, 3.0, 5.0);
        let origin = Vec3::new(10.0, 20.0, 0.0);
        let sheet = |convention| {
            mesh_make_2d_layout(&[&mesh], origin, convention, false, 1e-7)
                .unwrap()
                .map(|view| {
                    view.iter()
                        .fold(BBox::EMPTY, |bounds, curve| bounds.union(curve.bbox()))
                })
        };
        let [front, top, side, iso] = sheet(DrawingLayout::ThirdAngle);
        assert_eq!(front.min, origin);
        assert_eq!(front.max, Vec3::new(12.0, 25.0, 0.0));
        assert_eq!(top.min, Vec3::new(10.0, 25.5, 0.0));
        assert_eq!(top.max, Vec3::new(12.0, 28.5, 0.0));
        assert_eq!(side.min, Vec3::new(12.5, 20.0, 0.0));
        assert_eq!(side.max, Vec3::new(15.5, 25.0, 0.0));
        assert!((iso.min.x - 12.5).abs() < 1e-10 && (iso.min.y - 25.5).abs() < 1e-10);

        let [first_front, lower_top, left, lower_iso] = sheet(DrawingLayout::FirstAngle);
        assert_eq!(first_front, front);
        assert_eq!(left, side);
        assert_eq!(lower_top.min, Vec3::new(10.0, 16.5, 0.0));
        assert_eq!(lower_top.max, Vec3::new(12.0, 19.5, 0.0));
        assert!((lower_iso.min.x - 12.5).abs() < 1e-10 && (lower_iso.max.y - 19.5).abs() < 1e-10);
    }

    #[test]
    fn perspective_projects_smaller_at_depth_and_conceals_with_reciprocal_depth() {
        let panel = |origin, width, height| Mesh {
            positions: [
                Vec3::ZERO,
                Vec3::X * width,
                Vec3::new(width, height, 0.0),
                Vec3::Y * height,
            ]
            .map(|point| point + origin)
            .to_vec(),
            indices: vec![[0, 1, 2], [0, 2, 3]],
            normals: vec![],
        };
        let camera = DrawingPerspective {
            frame: Plane::world_xy(),
            focus: 10.0,
            near: 0.05,
        };
        let farther = panel(Vec3::new(0.0, 0.0, -20.0), 6.0, 2.0);
        let farther_lines =
            mesh_make_2d_perspective(&[&farther], camera, Vec3::ZERO, false, 1e-7).unwrap();
        let far_bounds = farther_lines
            .iter()
            .fold(BBox::EMPTY, |bounds, edge| bounds.union(edge.bbox()));
        assert_eq!(far_bounds.max, Vec3::new(3.0, 1.0, 0.0));
        let rear = panel(Vec3::new(0.0, 0.0, -10.0), 6.0, 2.0);
        let front = panel(Vec3::new(1.0, -0.5, -5.0), 1.0, 1.0);
        let hidden =
            mesh_make_2d_perspective(&[&rear, &front], camera, Vec3::ZERO, true, 1e-7).unwrap();
        assert_eq!(hidden.len(), 1);
        assert_eq!(hidden[0].bbox().min, Vec3::new(2.0, 0.0, 0.0));
        assert_eq!(hidden[0].bbox().max, Vec3::new(4.0, 0.0, 0.0));
    }

    #[test]
    fn perspective_clips_crossing_edges_before_dividing_by_depth() {
        let camera = DrawingPerspective {
            frame: Plane::world_xy(),
            focus: 2.0,
            near: 1.0,
        };
        let panel = Mesh {
            positions: vec![
                Vec3::new(0.0, 1.0, 1.0),
                Vec3::new(1.0, 0.0, -2.0),
                Vec3::new(-1.0, 0.0, -2.0),
            ],
            indices: vec![[0, 1, 2]],
            normals: vec![],
        };
        let lines = mesh_make_2d_perspective(&[&panel], camera, Vec3::ZERO, false, 1e-7).unwrap();
        assert_eq!(lines.len(), 3);
        assert!(lines
            .iter()
            .all(|edge| edge.length() > 0.0 && edge.length().is_finite()));
        let bounds = lines
            .iter()
            .fold(BBox::EMPTY, |bounds, edge| bounds.union(edge.bbox()));
        assert!((bounds.max.x - 4.0 / 3.0).abs() < 1e-12);
        assert!((bounds.max.y - 2.0 / 3.0).abs() < 1e-12);
        assert_eq!(bounds.max.z, 0.0);
    }

    #[test]
    fn tilted_faces_use_interpolated_depth_for_occlusion() {
        let face = ProjectedFace::new(
            [
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 2.0),
                Vec3::new(0.0, 2.0, 0.0),
            ],
            1e-8,
        )
        .unwrap();
        let segment = [Vec3::new(0.0, 0.5, 1.0), Vec3::new(2.0, 0.5, 1.0)];
        let hidden = face
            .hidden_interval(segment, BBox::from_points(&segment), 1e-8)
            .unwrap();
        assert!((hidden[0] - 0.5).abs() < 1e-8);
        assert!((hidden[1] - 0.75).abs() < 1e-12);
    }
}
