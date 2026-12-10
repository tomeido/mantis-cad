use crate::{
    curve::ArcLengthMap,
    mesh_deform::{deform_mesh, validate_mesh},
    rotation_frame::Frame,
    Curve, Mat4, Mesh, Vec3,
};

const FRAME_DIVISIONS: usize = 128;
const MESH_DIVISIONS: f64 = 64.0;
const MESH_LIMIT: &str = "Flow exceeds the mesh size limit. Reduce the mesh size first.";

struct FlowPath<'a> {
    source: Vec3,
    source_frame: Frame,
    target: &'a Curve,
    length_map: ArcLengthMap<'a>,
    scale: f64,
    frames: Vec<Frame>,
    closed: bool,
    drift: f64,
}

impl<'a> FlowPath<'a> {
    fn new(base: &Curve, target: &'a Curve, stretch: bool) -> Result<Self, String> {
        let Curve::Line { a, b } = base else {
            return Err("Flow needs a straight base line.".into());
        };
        let length = a.distance(*b);
        if !a.is_finite() || !b.is_finite() || !length.is_finite() || length <= crate::math::EPS {
            return Err("Flow needs two distinct, finite base line endpoints.".into());
        }
        if matches!(target, Curve::Polyline { .. } | Curve::PolyCurve(_)) {
            return Err("Flow needs a line, arc, circle, or smooth spline target.".into());
        }
        let length_map = ArcLengthMap::new(target);
        let total = length_map.length();
        if !total.is_finite() || total <= crate::math::EPS {
            return Err("Flow needs a target with positive, finite length.".into());
        }
        let scale = if stretch { total / length } else { 1.0 };
        if !scale.is_finite() || scale <= 0.0 {
            return Err("Flow exceeds the supported stretch range.".into());
        }
        let direction = (*b - *a) / length;
        let source_frame = Frame::new(direction, direction.any_perpendicular());
        let tangent = Self::tangent(target, 0.0)?;
        let start = source_frame
            .transported_to(tangent)
            .unwrap_or_else(|| Frame::new(tangent, source_frame.normal));
        let mut frames = vec![start];
        let straight = matches!(target, Curve::Line { .. });
        if !straight {
            for index in 1..=FRAME_DIVISIONS {
                let t = index as f64 / FRAME_DIVISIONS as f64;
                frames.push(Self::advance(frames.last().unwrap(), target, t)?);
            }
        }
        let closed = !straight && target.is_closed();
        let drift = if closed {
            let first = &frames[0];
            let end = frames.last().unwrap();
            if first.tangent.dot(end.tangent) < 1.0 - 1e-5 {
                return Err("Flow needs matching tangents at a closed target's seam.".into());
            }
            let end = end.transported_to(first.tangent).unwrap();
            end.normal
                .dot(first.binormal)
                .atan2(end.normal.dot(first.normal))
        } else {
            0.0
        };
        Ok(Self {
            source: *a,
            source_frame,
            target,
            length_map,
            scale,
            frames,
            closed,
            drift,
        })
    }

    fn tangent(path: &Curve, t: f64) -> Result<Vec3, String> {
        let tangent = path.tangent_at(t);
        if tangent.is_finite() && tangent != Vec3::ZERO {
            return Ok(tangent);
        }
        Err("Flow target has an undefined tangent.".into())
    }

    fn advance(frame: &Frame, path: &Curve, t: f64) -> Result<Frame, String> {
        frame
            .transported_to(Self::tangent(path, t)?)
            .ok_or_else(|| "Flow target has a reversing cusp.".to_owned())
    }

    fn distance(&self, point: Vec3) -> Result<f64, String> {
        let distance = (point - self.source).dot(self.source_frame.tangent) * self.scale;
        if distance.is_finite() {
            return Ok(distance);
        }
        Err("Flow exceeds the supported coordinate range.".into())
    }

    fn section(&self, distance: f64) -> Result<(Vec3, Frame), String> {
        let length = self.length_map.length();
        let station = if self.closed {
            distance.rem_euclid(length)
        } else {
            distance.clamp(0.0, length)
        };
        let (t, point) = self.length_map.station(station);
        let index = (t * FRAME_DIVISIONS as f64) as usize;
        let frame = if self.frames.len() == 1 {
            Frame::new(self.frames[0].tangent, self.frames[0].normal)
        } else {
            let frame = Self::advance(&self.frames[index], self.target, t)?;
            if self.drift != 0.0 {
                let rotation =
                    Mat4::rotation_axis(Vec3::ZERO, frame.tangent, -self.drift * station / length);
                Frame::new(frame.tangent, rotation.transform_vector(frame.normal))
            } else {
                frame
            }
        };
        let point = point + frame.tangent * if self.closed { 0.0 } else { distance - station };
        Ok((point, frame))
    }

    fn mapped(&self, point: Vec3, station: f64) -> Result<Vec3, String> {
        let (center, frame) = self.section(station)?;
        let offset = self.source_frame.local(point - self.source);
        Ok(center + frame.world(Vec3::new(offset.x, offset.y, 0.0)))
    }

    fn needs_split(&self, from: f64, to: f64) -> bool {
        let length = self.length_map.length();
        self.frames.len() > 1
            && (self.closed || (from.min(to) < length && from.max(to) > 0.0))
            && (from - to).abs() > length / MESH_DIVISIONS
    }
}

/// Map a mesh from a straight line along a smooth path by arc length.
/// With stretch, the base line spans the full target. Rigid mode orients
/// the mesh at its bounding-box center and keeps its dimensions.
pub fn flow_mesh(
    mesh: &Mesh,
    base: &Curve,
    target: &Curve,
    stretch: bool,
    rigid: bool,
) -> Result<Mesh, String> {
    let flow = FlowPath::new(base, target, stretch)?;
    if rigid {
        validate_mesh(mesh, "Flow", MESH_LIMIT)?;
        let bbox = mesh.bbox();
        if bbox.is_empty() {
            return Err("Flow needs a mesh with vertices.".into());
        }
        let center = bbox.center();
        let distance = flow.distance(center)?;
        let (point, frame) = flow.section(distance)?;
        let offset = flow.source_frame.local(center - flow.source);
        let destination = point + frame.world(Vec3::new(offset.x, offset.y, 0.0));
        let mut matrix = Mat4::identity();
        for (index, axis) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
            let col = frame.world(flow.source_frame.local(axis));
            matrix.0[index] = [col.x, col.y, col.z, 0.0];
        }
        let translation = destination - matrix.transform_vector(center);
        matrix.0[3] = [translation.x, translation.y, translation.z, 1.0];
        let result = mesh.transformed(&matrix);
        validate_mesh(&result, "Flow", MESH_LIMIT)?;
        return Ok(result);
    }
    deform_mesh(
        mesh,
        "Flow",
        MESH_LIMIT,
        |point| flow.distance(point),
        |_, _, from, to| flow.needs_split(from, to),
        |point, distance| flow.mapped(point, distance),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{solid::check_mesh_topology, Plane};
    use std::f64::consts::FRAC_PI_2;

    fn source_line(length: f64) -> Curve {
        Curve::Line {
            a: Vec3::ZERO,
            b: Vec3::X * length,
        }
    }

    fn quarter_circle() -> Curve {
        Curve::Arc {
            plane: Plane::world_xy_at(Vec3::Y * 4.0),
            radius: 4.0,
            start_angle: -FRAC_PI_2,
            end_angle: 0.0,
        }
    }

    #[test]
    fn flow_uses_target_arc_length_and_refines_a_closed_mesh() {
        let mesh = Mesh::box_mesh(&Plane::world_xy(), 4.0, 1.0, 0.5);
        let arc = quarter_circle();
        let output = flow_mesh(&mesh, &source_line(4.0), &arc, true, false).unwrap();
        let middle = 2.0_f64.sqrt() * 2.0;
        for expected in [
            Vec3::ZERO,
            Vec3::new(middle, 4.0 - middle, 0.0),
            Vec3::new(3.0, 4.0, 0.5),
        ] {
            assert!(output
                .positions
                .iter()
                .any(|point| point.distance(expected) < 1e-9));
        }
        let topology = check_mesh_topology(&output, 1e-8).unwrap();
        assert!(output.indices.len() > mesh.indices.len());
        assert_eq!(topology.boundary_edges, 0);
        assert!(!topology.has_integrity_issues(), "{topology:?}");
        let unscaled = FlowPath::new(&source_line(4.0), &arc, false).unwrap();
        assert!(
            unscaled
                .mapped(Vec3::X * 4.0, 4.0)
                .unwrap()
                .distance(arc.point_at(4.0 / arc.length()))
                < 1e-9
        );
    }

    #[test]
    fn flow_wraps_a_closed_target_and_maps_a_straight_target_affinely() {
        let base = source_line(4.0);
        let circle = Curve::Circle {
            plane: Plane::world_xy(),
            radius: 4.0,
        };
        let closed = FlowPath::new(&base, &circle, false).unwrap();
        let offset = Vec3::new(0.0, 0.5, 1.0);
        for station in [-0.25, 0.0, 0.25] {
            assert!(
                closed
                    .mapped(offset, station)
                    .unwrap()
                    .distance(closed.mapped(offset, station + circle.length()).unwrap())
                    < 1e-9
            );
        }
        let mesh = Mesh::box_mesh(&Plane::world_xy(), 4.0, 1.0, 0.5);
        let line = Curve::Line {
            a: Vec3::Y,
            b: Vec3::Y * 9.0,
        };
        let straight = flow_mesh(&mesh, &base, &line, true, false).unwrap();
        assert_eq!(straight.indices, mesh.indices);
        for (source, actual) in mesh.positions.iter().zip(straight.positions) {
            let expected = Vec3::new(-source.y, 1.0 + 2.0 * source.x, source.z);
            assert!(expected.distance(actual) < 1e-9);
        }
    }

    #[test]
    fn flow_extends_open_tangents_and_preserves_rigid_mesh() {
        let mesh = Mesh::box_mesh(&Plane::world_xy(), 4.0, 1.0, 0.5);
        let base = source_line(4.0);
        let arc = quarter_circle();
        let path = FlowPath::new(&base, &arc, false).unwrap();
        assert!(path.mapped(-Vec3::X, -1.0).unwrap().distance(-Vec3::X) < 1e-9);
        assert!(
            path.mapped(Vec3::ZERO, arc.length() + 1.0)
                .unwrap()
                .distance(Vec3::new(4.0, 5.0, 0.0))
                < 1e-9
        );
        let rigid = flow_mesh(&mesh, &base, &arc, true, true).unwrap();
        assert_eq!(rigid.indices, mesh.indices);
        for (i, point) in mesh.positions.iter().enumerate() {
            assert!(
                (point.distance(mesh.positions[0])
                    - rigid.positions[i].distance(rigid.positions[0]))
                .abs()
                    < 1e-9
            );
        }
        assert!(flow_mesh(&mesh, &arc, &base, false, false).is_err());
    }
}
