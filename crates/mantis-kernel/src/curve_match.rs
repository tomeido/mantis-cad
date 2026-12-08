//! Local endpoint matching with a quintic transition to the retained curve.

use super::{norm, Prepared};
use crate::polycurve::PolyCurve;
use crate::{Curve, NurbsCurve, Vec3};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MatchEnd {
    #[default]
    Closest,
    Start,
    End,
}

impl MatchEnd {
    fn parameters(self) -> &'static [f64] {
        match self {
            Self::Closest => &[0.0, 1.0],
            Self::Start => &[0.0],
            Self::End => &[1.0],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MatchContinuity {
    #[default]
    Position,
    Tangency,
    Curvature,
}

fn closest_ends(
    source: &Curve,
    reference: &Curve,
    source_end: MatchEnd,
    reference_end: MatchEnd,
) -> Result<(f64, f64), String> {
    let mut nearest = None;
    for &a in source_end.parameters() {
        for &b in reference_end.parameters() {
            let distance = norm(source.point_at(a) - reference.point_at(b));
            if distance.is_finite() && nearest.is_none_or(|(_, _, gap)| distance < gap) {
                nearest = Some((a, b, distance));
            }
        }
    }
    nearest
        .map(|(a, b, _)| (a, b))
        .ok_or_else(|| "Match requires finite endpoints.".into())
}

fn handle_scale(length: f64, curvature: Vec3) -> f64 {
    let magnitude = norm(curvature);
    if magnitude > 0.0 {
        length.min(2.0 * (length / magnitude).sqrt())
    } else {
        length
    }
}

impl Curve {
    /// Modify one end of an open curve to meet an endpoint of another open
    /// curve. For curved matches, the local transition joins the remaining
    /// exact geometry with geometric curvature continuity.
    pub fn match_end_to(
        &self,
        reference: &Curve,
        source_end: MatchEnd,
        reference_end: MatchEnd,
        continuity: MatchContinuity,
    ) -> Result<Curve, String> {
        if self.is_closed() || reference.is_closed() {
            return Err("Match requires two open curves.".into());
        }
        let (source_t, target_t) = closest_ends(self, reference, source_end, reference_end)?;
        let target = reference.point_at(target_t);
        if continuity == MatchContinuity::Position {
            if let Curve::Line { a, b } = self {
                let (a, b) = if source_t == 0.0 {
                    (target, *b)
                } else {
                    (*a, target)
                };
                if norm(b - a) > 1e-12 {
                    return Ok(Curve::Line { a, b });
                }
                return Err("Match would collapse the source line.".into());
            }
            if self.point_at(source_t) == target {
                return Ok(self.clone());
            }
        }
        let reversed;
        let source = if source_t == 0.0 {
            self
        } else {
            reversed = self.reversed()?;
            &reversed
        };
        let prepared = Prepared::new(source)?;
        let (original, original_tangent) = prepared.sample(0.0)?;
        let (cut, anchor, anchor_tangent) = [0.25, 0.2, 0.3, 0.35, 0.4]
            .into_iter()
            .find_map(|t| {
                prepared
                    .sample(t)
                    .ok()
                    .filter(|(sample, _)| sample.valid)
                    .map(|(sample, tangent)| (t, sample, tangent))
            })
            .ok_or("Match could not resolve a smooth section of the source curve.")?;
        let (start_tangent, start_curvature) = match continuity {
            MatchContinuity::Position if original.valid => (original_tangent, original.curvature),
            MatchContinuity::Position => ((anchor.point - target).normalized(), Vec3::ZERO),
            MatchContinuity::Tangency | MatchContinuity::Curvature => {
                let (sample, tangent) = Prepared::new(reference)?.sample(target_t)?;
                if !sample.valid {
                    return Err(
                        "Match needs a well-defined tangent at the reference endpoint.".into(),
                    );
                }
                let tangent = if target_t == 0.0 { -tangent } else { tangent };
                let curvature = if continuity == MatchContinuity::Curvature {
                    sample.curvature
                } else {
                    original.curvature - tangent * original.curvature.dot(tangent)
                };
                (tangent, curvature)
            }
        };
        let length = norm(anchor.point - target).max(norm(anchor.point - original.point));
        if !length.is_finite() || length <= 1e-12 || start_tangent == Vec3::ZERO {
            return Err("Match could not create a nonzero endpoint transition.".into());
        }
        // Quintic Bézier endpoint derivatives are 5(P1-P0) and
        // 20(P2-2P1+P0). A curvature vector times speed squared gives the
        // corresponding normal acceleration at either end of the patch.
        let start_speed = handle_scale(length, start_curvature);
        let end_speed = handle_scale(length, anchor.curvature);
        let a = start_tangent * (start_speed / 5.0);
        let b = anchor_tangent * (end_speed / 5.0);
        let points = [
            target,
            target + a,
            target + a * 2.0 + start_curvature * ((start_speed / 20.0) * start_speed),
            anchor.point - b * 2.0 + anchor.curvature * ((end_speed / 20.0) * end_speed),
            anchor.point - b,
            anchor.point,
        ];
        if points.iter().any(|point| !point.is_finite())
            || points[0] == points[1]
            || points[4] == points[5]
        {
            return Err("Match exceeded the numeric range of the endpoint transition.".into());
        }
        let transition = Curve::Nurbs(NurbsCurve::from_points(&points, 5, false).unwrap());
        let mut pieces = vec![transition];
        match source.subcurve(cut, 1.0)? {
            Curve::PolyCurve(retained) => pieces.extend_from_slice(retained.segments()),
            retained => pieces.push(retained),
        }
        let matched = Curve::PolyCurve(PolyCurve::new(pieces, false)?);
        if source_t == 0.0 {
            Ok(matched)
        } else {
            matched.reversed()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ContinuityTolerance, Plane};

    #[test]
    fn curvature_match_preserves_the_other_end_and_reaches_reference_g2() {
        let source = Curve::Line {
            a: Vec3::new(-5.0, 2.0, 0.0),
            b: Vec3::new(-0.2, 1.0, 0.0),
        };
        let reference = Curve::Arc {
            plane: Plane::world_xy(),
            radius: 2.0,
            start_angle: std::f64::consts::FRAC_PI_2,
            end_angle: 0.0,
        };
        let matched = source
            .match_end_to(
                &reference,
                MatchEnd::End,
                MatchEnd::Start,
                MatchContinuity::Curvature,
            )
            .unwrap();
        assert_eq!(matched.point_at(0.0), source.point_at(0.0));
        let tolerance = ContinuityTolerance {
            distance: 1e-10,
            angle: 1e-9,
            curvature: 1e-8,
        };
        let report = matched.continuity_to(&reference, tolerance).unwrap();
        assert!(report.g2, "{report:?}");
    }

    #[test]
    fn closest_and_explicit_ends_keep_the_source_direction() {
        let source = Curve::Line {
            a: Vec3::ZERO,
            b: Vec3::new(6.0, 0.0, 0.0),
        };
        let reference = Curve::Line {
            a: Vec3::new(5.0, 1.0, 0.0),
            b: Vec3::new(3.0, 1.0, 0.0),
        };
        let auto = source
            .match_end_to(
                &reference,
                MatchEnd::Closest,
                MatchEnd::Closest,
                MatchContinuity::Position,
            )
            .unwrap();
        assert_eq!(auto.point_at(0.0), Vec3::ZERO);
        assert_eq!(auto.point_at(1.0), reference.point_at(0.0));
        let explicit = source
            .match_end_to(
                &reference,
                MatchEnd::Start,
                MatchEnd::End,
                MatchContinuity::Tangency,
            )
            .unwrap();
        assert_eq!(explicit.point_at(1.0), source.point_at(1.0));
        assert!(
            reference
                .continuity_to(&explicit, ContinuityTolerance::default())
                .unwrap()
                .g1
        );
    }
}
