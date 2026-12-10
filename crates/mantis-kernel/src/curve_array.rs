//! Placement along a path with arc-length spacing and relative frames.

use super::{length_parameter, Curve};
use crate::rotation_frame::Frame;
use crate::{Mat4, Plane, Vec3};

pub const MAX_CURVE_ARRAY_COUNT: usize = 4096;
const COMPOSITE_SAMPLE_BUDGET: usize = 131_072;
const FRAME_STEPS: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArrayCurveSpacing {
    Count(usize),
    Distance(f64),
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrayCurveOrientation {
    #[default]
    NoRotation,
    Freeform,
    Roadlike,
    Stairlike,
}

type LengthTable = Vec<(f64, Vec3, f64)>;

pub(crate) struct ArcLengthMap<'a> {
    path: &'a Curve,
    pieces: &'a [Curve],
    ends: Vec<f64>,
    tables: Vec<Option<LengthTable>>,
}

impl<'a> ArcLengthMap<'a> {
    pub fn new(path: &'a Curve) -> Self {
        let pieces = match path {
            Curve::PolyCurve(poly) => poly.segments(),
            _ => std::slice::from_ref(path),
        };
        let nurbs_count = pieces
            .iter()
            .filter(|c| matches!(c, Curve::Nurbs(_)))
            .count();
        let per_nurbs = (COMPOSITE_SAMPLE_BUDGET / nurbs_count.max(1)).clamp(33, 16_385);
        let mut ends = vec![0.0];
        let tables = pieces
            .iter()
            .map(|curve| {
                let table = match curve {
                    Curve::Nurbs(nurbs) => Some(nurbs.arc_length_table(per_nurbs)),
                    _ => None,
                };
                let length = table
                    .as_ref()
                    .and_then(|table| table.last())
                    .map_or_else(|| curve.length(), |s| s.2);
                ends.push(ends.last().unwrap() + length);
                table
            })
            .collect();
        Self {
            path,
            pieces,
            ends,
            tables,
        }
    }

    pub fn length(&self) -> f64 {
        *self.ends.last().unwrap()
    }

    pub fn station(&self, distance: f64) -> (f64, Vec3) {
        if distance <= 0.0 {
            return (0.0, self.path.point_at(0.0));
        }
        if distance >= self.length() {
            return (1.0, self.path.point_at(1.0));
        }
        let index = self.ends.partition_point(|&end| end <= distance) - 1;
        let local = distance - self.ends[index];
        let t = self.tables[index].as_ref().map_or_else(
            || local / (self.ends[index + 1] - self.ends[index]),
            |table| length_parameter(table, local),
        );
        (
            (index as f64 + t) / self.pieces.len() as f64,
            self.pieces[index].point_at(t),
        )
    }
}

fn station_distances(
    total: f64,
    closed: bool,
    spacing: ArrayCurveSpacing,
) -> Result<Vec<f64>, String> {
    match spacing {
        ArrayCurveSpacing::Count(count) if (1..=MAX_CURVE_ARRAY_COUNT).contains(&count) => {
            let divisions = if closed {
                count
            } else {
                count.saturating_sub(1).max(1)
            };
            Ok((0..count)
                .map(|i| total * (i as f64 / divisions as f64))
                .collect())
        }
        ArrayCurveSpacing::Count(_) => Err("ArrayCrv count must be 1 to 4096.".into()),
        ArrayCurveSpacing::Distance(step) if step.is_finite() && step > 0.0 => {
            let intervals = total / step;
            if !intervals.is_finite() || intervals > MAX_CURVE_ARRAY_COUNT as f64 + 1.0 {
                return Err("ArrayCrv spacing would produce more than 4096 copies.".into());
            }
            let tolerance = f64::EPSILON * total * 16.0;
            let stations: Vec<_> = (0..=MAX_CURVE_ARRAY_COUNT)
                .map(|i| i as f64 * step)
                .take_while(|&d| {
                    d == 0.0
                        || if closed {
                            d < total - tolerance
                        } else {
                            d <= total + tolerance
                        }
                })
                .map(|d| d.min(total))
                .collect();
            if stations.len() > MAX_CURVE_ARRAY_COUNT {
                return Err("ArrayCrv spacing would produce more than 4096 copies.".into());
            }
            Ok(stations)
        }
        ArrayCurveSpacing::Distance(_) => {
            Err("ArrayCrv spacing must be a positive distance.".into())
        }
    }
}

fn at(path: &Curve, t: f64) -> Result<Vec3, String> {
    let tangent = path.tangent_at(t);
    if !tangent.is_finite() || tangent == Vec3::ZERO {
        return Err("ArrayCrv path has an undefined tangent.".into());
    }
    Ok(tangent)
}

fn between(from: &Frame, to: &Frame, source: Vec3, target: Vec3) -> Mat4 {
    let mut transform = Mat4::identity();
    for (index, axis) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
        let column = to.world(from.local(axis));
        transform.0[index] = [column.x, column.y, column.z, 0.0];
    }
    let offset = target - transform.transform_vector(source);
    transform.0[3] = [offset.x, offset.y, offset.z, 1.0];
    transform
}

fn freeform(
    path: &Curve,
    stations: &[(f64, Vec3)],
    distances: &[f64],
    total: f64,
    base: Vec3,
) -> Result<Vec<Mat4>, String> {
    let tangent = at(path, 0.0)?;
    let start = Frame::new(tangent, tangent.any_perpendicular());
    let mut previous = Frame::new(start.tangent, start.normal);
    let mut next = 1;
    let mut frames = Vec::with_capacity(stations.len());
    let advance = |frame: &Frame, t| {
        frame.transported_to(at(path, t)?).ok_or_else(|| {
            "ArrayCrv freeform orientation cannot cross a reversing cusp.".to_owned()
        })
    };
    for &(t, _) in stations {
        while next as f64 / (FRAME_STEPS as f64) < t {
            previous = advance(&previous, next as f64 / FRAME_STEPS as f64)?;
            next += 1;
        }
        previous = advance(&previous, t)?;
        frames.push(Frame::new(previous.tangent, previous.normal));
    }
    if path.is_closed() && frames.len() > 1 {
        for i in next..FRAME_STEPS {
            previous = advance(&previous, i as f64 / FRAME_STEPS as f64)?;
        }
        let returned = advance(&previous, 0.0)?;
        let drift = returned
            .normal
            .dot(start.binormal)
            .atan2(returned.normal.dot(start.normal));
        for (frame, &distance) in frames.iter_mut().zip(distances) {
            let rotation =
                Mat4::rotation_axis(Vec3::ZERO, frame.tangent, -drift * distance / total);
            *frame = Frame::new(frame.tangent, rotation.transform_vector(frame.normal));
        }
    }
    Ok(frames
        .iter()
        .zip(stations)
        .map(|(frame, &(_, point))| between(&start, frame, base, point))
        .collect())
}

impl Curve {
    /// Move a source plane to a fraction of the curve's arc length.
    /// The source X axis is tangent by default. In perpendicular mode its
    /// normal is tangent. Additional rotation is about the curve tangent.
    pub fn orient_on_curve(
        &self,
        fraction: f64,
        source: &Plane,
        perpendicular: bool,
        flip: bool,
        rotation: f64,
    ) -> Result<Mat4, String> {
        if !(0.0..=1.0).contains(&fraction) || !rotation.is_finite() {
            return Err("OrientOnCrv needs a fraction from 0 to 1 and a finite rotation.".into());
        }
        let map = ArcLengthMap::new(self);
        let length = map.length();
        if !length.is_finite() || length <= crate::math::EPS {
            return Err("OrientOnCrv needs a curve with positive finite length.".into());
        }
        let (t, point) = map.station(fraction * length);
        let tangent = self.tangent_at(t) * if flip { -1.0 } else { 1.0 };
        let normal = source.normal();
        let horizontal = source.x_axis.normalized();
        if !tangent.is_finite()
            || tangent == Vec3::ZERO
            || horizontal == Vec3::ZERO
            || normal == Vec3::ZERO
            || !normal.is_finite()
            || !point.is_finite()
            || !source.origin.is_finite()
        {
            return Err("OrientOnCrv needs a valid base plane and target tangent.".into());
        }
        let (forward, lateral) = if perpendicular {
            (normal, horizontal)
        } else {
            (horizontal, normal)
        };
        let start = Frame::new(forward, lateral);
        let preferred = if tangent.cross(lateral).length() > crate::math::EPS {
            lateral
        } else {
            source.y_axis
        };
        let end = Frame::new(tangent, preferred);
        let rolled =
            Mat4::rotation_axis(Vec3::ZERO, tangent, rotation).transform_vector(end.normal);
        let end = Frame::new(tangent, rolled);
        let transform = between(&start, &end, source.origin, point);
        if transform
            .0
            .iter()
            .flatten()
            .any(|coefficient| !coefficient.is_finite())
        {
            return Err("OrientOnCrv placement exceeds the numeric range.".into());
        }
        Ok(transform)
    }

    /// Return rigid placements for evenly spaced copies along this path.
    /// With a base point, map it to each station. With the implicit path
    /// start as the base, the first placement preserves the original pose.
    pub fn array_transforms(
        &self,
        spacing: ArrayCurveSpacing,
        orientation: ArrayCurveOrientation,
        base: Option<Vec3>,
        plane: &Plane,
    ) -> Result<Vec<Mat4>, String> {
        let map = ArcLengthMap::new(self);
        let total = map.length();
        if !total.is_finite() || total <= 0.0 {
            return Err("ArrayCrv requires a path with finite nonzero length.".into());
        }
        let distances = station_distances(total, self.is_closed(), spacing)?;
        let stations: Vec<_> = distances
            .iter()
            .map(|&distance| map.station(distance))
            .collect();
        let base = base.unwrap_or(stations[0].1);
        if !base.is_finite() || stations.iter().any(|(_, point)| !point.is_finite()) {
            return Err("ArrayCrv requires finite coordinates.".into());
        }
        let transforms: Vec<_> = match orientation {
            ArrayCurveOrientation::NoRotation => stations
                .iter()
                .map(|(_, point)| Mat4::translation(*point - base))
                .collect(),
            ArrayCurveOrientation::Freeform => freeform(self, &stations, &distances, total, base)?,
            ArrayCurveOrientation::Roadlike | ArrayCurveOrientation::Stairlike => {
                let up = plane.normal();
                if !up.is_finite() || up == Vec3::ZERO {
                    return Err("ArrayCrv needs a valid construction plane.".into());
                }
                let mut heading = plane.x_axis.normalized();
                let mut frames = Vec::with_capacity(stations.len());
                for &(t, _) in &stations {
                    let tangent = at(self, t)?;
                    let projected = (tangent - up * tangent.dot(up)).normalized();
                    if projected != Vec3::ZERO {
                        heading = projected;
                    }
                    let forward = if orientation == ArrayCurveOrientation::Roadlike {
                        tangent
                    } else {
                        heading
                    };
                    frames.push(Frame::new(forward, up.cross(heading)));
                }
                frames
                    .iter()
                    .zip(stations)
                    .map(|(frame, (_, point))| between(&frames[0], frame, base, point))
                    .collect()
            }
        };
        if transforms.iter().any(|matrix| {
            matrix
                .0
                .iter()
                .flatten()
                .any(|coefficient| !coefficient.is_finite())
        }) {
            return Err("ArrayCrv placement exceeds the numeric range.".into());
        }
        Ok(transforms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::polycurve::PolyCurve;

    #[test]
    fn orient_on_curve_uses_arc_length_and_aligns_the_chosen_axis() {
        let path = Curve::PolyCurve(
            PolyCurve::new(
                vec![
                    Curve::Line {
                        a: Vec3::ZERO,
                        b: Vec3::X,
                    },
                    Curve::Line {
                        a: Vec3::X,
                        b: Vec3::new(1.0, 5.0, 0.0),
                    },
                ],
                false,
            )
            .unwrap(),
        );
        let base = Plane::world_xy_at(Vec3::new(7.0, 3.0, 1.0));
        let tangent = path.orient_on_curve(0.5, &base, false, false, 0.0).unwrap();
        let target = Vec3::new(1.0, 2.0, 0.0);
        assert!(tangent.transform_point(base.origin).distance(target) < 1e-9);
        assert!(tangent.transform_vector(Vec3::X).distance(Vec3::Y) < 1e-9);
        assert!(tangent.transform_vector(Vec3::Z).distance(Vec3::Z) < 1e-9);
        let perpendicular = path
            .orient_on_curve(0.5, &base, true, true, std::f64::consts::FRAC_PI_2)
            .unwrap();
        assert!(perpendicular.transform_vector(Vec3::Z).distance(-Vec3::Y) < 1e-9);
        assert!(perpendicular.transform_vector(Vec3::X).distance(Vec3::Z) < 1e-9);
        assert!((perpendicular.linear_determinant() - 1.0).abs() < 1e-9);
        assert!(path.orient_on_curve(1.5, &base, false, false, 0.0).is_err());
    }

    #[test]
    fn fixed_interval_across_parts_keeps_the_base_on_the_path() {
        let path = Curve::PolyCurve(
            PolyCurve::new(
                vec![
                    Curve::Line {
                        a: Vec3::ZERO,
                        b: Vec3::X,
                    },
                    Curve::Line {
                        a: Vec3::X,
                        b: Vec3::new(1.0, 4.0, 0.0),
                    },
                ],
                false,
            )
            .unwrap(),
        );
        let base = Vec3::new(10.0, 5.0, 2.0);
        let transforms = path
            .array_transforms(
                ArrayCurveSpacing::Distance(2.0),
                ArrayCurveOrientation::NoRotation,
                Some(base),
                &Plane::world_xy(),
            )
            .unwrap();
        let points: Vec<_> = transforms.iter().map(|m| m.transform_point(base)).collect();
        assert_eq!(
            points,
            [
                Vec3::ZERO,
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(1.0, 3.0, 0.0)
            ]
        );
    }

    #[test]
    fn circular_freeform_array_rotates_without_duplicate_seam() {
        let circle = Curve::Circle {
            plane: Plane::world_xy(),
            radius: 2.0,
        };
        let transforms = circle
            .array_transforms(
                ArrayCurveSpacing::Count(4),
                ArrayCurveOrientation::Freeform,
                None,
                &Plane::world_xy(),
            )
            .unwrap();
        assert_eq!(transforms.len(), 4);
        for (i, matrix) in transforms.iter().enumerate() {
            let t = i as f64 / 4.0;
            assert!(
                matrix
                    .transform_point(Vec3::X * 2.0)
                    .distance(circle.point_at(t))
                    < 1e-10
            );
            assert!(
                matrix
                    .transform_vector(Vec3::Y)
                    .distance(circle.tangent_at(t))
                    < 1e-10
            );
        }
        let rotations = circle
            .array_transforms(
                ArrayCurveSpacing::Distance(std::f64::consts::PI),
                ArrayCurveOrientation::NoRotation,
                None,
                &Plane::world_xy(),
            )
            .unwrap();
        assert_eq!(rotations.len(), 4);
    }

    #[test]
    fn roadlike_pitches_and_stairlike_only_yaws() {
        let path = Curve::Polyline {
            points: vec![
                Vec3::ZERO,
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(2.0, 2.0, 2.0),
            ],
            closed: false,
        };
        for orientation in [
            ArrayCurveOrientation::Roadlike,
            ArrayCurveOrientation::Stairlike,
        ] {
            let transforms = path
                .array_transforms(
                    ArrayCurveSpacing::Count(2),
                    orientation,
                    None,
                    &Plane::world_xy(),
                )
                .unwrap();
            let expected = if orientation == ArrayCurveOrientation::Roadlike {
                path.tangent_at(1.0)
            } else {
                Vec3::Y
            };
            assert!(transforms[1].transform_vector(Vec3::X).distance(expected) < 1e-10);
        }
        assert!(path
            .array_transforms(
                ArrayCurveSpacing::Distance(1e-8),
                ArrayCurveOrientation::NoRotation,
                None,
                &Plane::world_xy()
            )
            .is_err());
    }
}
