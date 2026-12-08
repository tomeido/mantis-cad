//! Affine alignment from corresponding reference points.

use crate::{Mat4, Plane, Vec3};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OrientScale {
    None,
    AlongAxis,
    Uniform,
}

fn direction(start: Vec3, end: Vec3) -> Result<(Vec3, f64), String> {
    let delta = end - start;
    let length = delta.length();
    let unit = delta.normalized();
    if unit == Vec3::ZERO || !unit.is_finite() || !length.is_finite() {
        return Err("The first two orientation points must be different and finite.".into());
    }
    Ok((unit, length))
}

fn scaling(axis: Vec3, factor: f64, mode: OrientScale) -> Mat4 {
    match mode {
        OrientScale::None => Mat4::identity(),
        OrientScale::AlongAxis => Mat4::scaling_in_plane(
            &Plane::from_normal(Vec3::ZERO, axis),
            Vec3::new(1.0, 1.0, factor),
        ),
        OrientScale::Uniform => Mat4::scaling(Vec3::new(factor, factor, factor)),
    }
}

/// Align two directions by the smallest rotation and move the first point
/// to the target. Opposite directions use a deterministic perpendicular axis.
pub fn orient_two(from: [Vec3; 2], to: [Vec3; 2], mode: OrientScale) -> Result<Mat4, String> {
    let (source, source_length) = direction(from[0], from[1])?;
    let (target, target_length) = direction(to[0], to[1])?;
    let cross = source.cross(target);
    let dot = source.dot(target).clamp(-1.0, 1.0);
    let rotation = if cross.length() > 1e-9 {
        Mat4::rotation_axis(Vec3::ZERO, cross, cross.length().atan2(dot))
    } else if dot < 0.0 {
        Mat4::rotation_axis(Vec3::ZERO, source.any_perpendicular(), std::f64::consts::PI)
    } else {
        Mat4::identity()
    };
    let factor = target_length / source_length;
    Ok(Mat4::translation(to[0])
        * rotation
        * scaling(source, factor, mode)
        * Mat4::translation(-from[0]))
}

fn frame(origin: Vec3, x: Vec3, third: Vec3) -> Result<(Vec3, Vec3), String> {
    let (side, _) = direction(origin, third)?;
    let z = x.cross(side).normalized();
    if z == Vec3::ZERO {
        return Err("The third orientation point must be off the first two points' line.".into());
    }
    Ok((z.cross(x).normalized(), z))
}

/// Use the plane through each set of three points to define the rotation.
/// Optional scale comes from the first two points of each set.
pub fn orient_three(from: [Vec3; 3], to: [Vec3; 3], scale: bool) -> Result<Mat4, String> {
    let (from_x, from_length) = direction(from[0], from[1])?;
    let (to_x, to_length) = direction(to[0], to[1])?;
    let (from_y, from_z) = frame(from[0], from_x, from[2])?;
    let (to_y, to_z) = frame(to[0], to_x, to[2])?;
    let factor = if scale { to_length / from_length } else { 1.0 };
    let mut transform = Mat4::identity();
    for (i, axis) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
        let column =
            (to_x * axis.dot(from_x) + to_y * axis.dot(from_y) + to_z * axis.dot(from_z)) * factor;
        transform.0[i] = [column.x, column.y, column.z, 0.0];
    }
    let translation = to[0] - transform.transform_vector(from[0]);
    transform.0[3] = [translation.x, translation.y, translation.z, 1.0];
    Ok(transform)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: Vec3, expected: Vec3) {
        assert!(
            actual.distance(expected) < 1e-10,
            "{actual:?} != {expected:?}"
        );
    }

    #[test]
    fn two_point_modes_map_direction_and_choose_transverse_scale() {
        let origin = Vec3::new(5.0, 2.0, -1.0);
        for (mode, direction, transverse) in [
            (OrientScale::None, 1.0, 1.0),
            (OrientScale::AlongAxis, 3.0, 1.0),
            (OrientScale::Uniform, 3.0, 3.0),
        ] {
            let transform = orient_two(
                [Vec3::ZERO, Vec3::X],
                [origin, origin + Vec3::Y * 3.0],
                mode,
            )
            .unwrap();
            close(transform.transform_point(Vec3::ZERO), origin);
            close(
                transform.transform_point(Vec3::X),
                origin + Vec3::Y * direction,
            );
            close(
                transform.transform_point(Vec3::Z),
                origin + Vec3::Z * transverse,
            );
        }
    }

    #[test]
    fn opposite_direction_has_a_proper_rotation() {
        let transform = orient_two(
            [Vec3::ZERO, Vec3::X],
            [Vec3::ZERO, -Vec3::X],
            OrientScale::None,
        )
        .unwrap();
        close(transform.transform_vector(Vec3::X), -Vec3::X);
        assert!((transform.linear_determinant() - 1.0).abs() < 1e-10);
        assert!(orient_two([Vec3::ZERO; 2], [Vec3::ZERO, -Vec3::X], OrientScale::None).is_err());
    }

    #[test]
    fn three_points_map_the_frame_and_reject_collinearity() {
        let source_start = Vec3::new(3.0, 2.0, 1.0);
        let target_start = Vec3::new(-4.0, 2.0, 7.0);
        let source = [source_start, source_start + Vec3::X, source_start + Vec3::Y];
        let target = [
            target_start,
            target_start + Vec3::Y * 2.0,
            target_start + Vec3::Z * 4.0,
        ];
        let rigid = orient_three(source, target, false).unwrap();
        close(rigid.transform_point(source[0]), target_start);
        close(rigid.transform_point(source[1]), target_start + Vec3::Y);
        close(rigid.transform_point(source[2]), target_start + Vec3::Z);
        close(rigid.transform_vector(Vec3::Z), Vec3::X);
        let scaled = orient_three(source, target, true).unwrap();
        close(scaled.transform_point(source[1]), target[1]);
        close(
            scaled.transform_point(source[2]),
            target_start + Vec3::Z * 2.0,
        );
        assert!(orient_three(source, [Vec3::ZERO, Vec3::X, Vec3::X * 2.0], true).is_err());
    }
}
