//! Trim and split curves using normalized parameters from a 3-D intersection.

use super::{curve_intersections, intersection::same_branch, Curve, CurveIntersection};
use crate::polycurve::PolyCurve;
use std::f64::consts::TAU;

/// Split the source at cutter intersections. With `discard`, keep all parts
/// except the one containing that normalized source parameter. `None` as a
/// result means the cutters did not divide the source.
pub fn cut_curve(
    source: &Curve,
    cutters: &[&Curve],
    tolerance: f64,
    discard: Option<f64>,
) -> Result<Option<Vec<Curve>>, String> {
    if discard.is_some_and(|p| !(0.0..=1.0).contains(&p)) {
        return Err("Trim requires a source parameter from 0 to 1.".into());
    }
    let closed = source.is_closed();
    let mut cuts = Vec::new();
    for cutter in cutters {
        for hit in curve_intersections(source, cutter, tolerance)? {
            match hit {
                CurveIntersection::Point { a, .. } => cuts.push(a),
                CurveIntersection::Overlap { a, .. } => cuts.extend(a),
            }
        }
        if cuts.len() > 8192 {
            return Err("Cutters exceed the curve intersection limit.".into());
        }
    }
    let start = source.point_at(0.0);
    let end = source.point_at(1.0);
    let at_end = |p: f64| {
        end.distance(source.point_at(p)) <= tolerance && same_branch(source, p, 1.0, end, tolerance)
    };
    let at_start = |p: f64| {
        start.distance(source.point_at(p)) <= tolerance
            && same_branch(source, p, 0.0, start, tolerance)
    };
    if closed {
        for cut in &mut cuts {
            if at_start(*cut) || at_end(*cut) {
                *cut = 0.0;
            }
        }
    } else {
        cuts.retain(|&p| !at_start(p) && !at_end(p));
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|a, b| {
        let point = source.point_at(*b);
        source.point_at(*a).distance(point) <= tolerance
            && same_branch(source, *a, *b, point, tolerance)
    });
    if cuts.is_empty() || (closed && cuts.len() == 1 && discard.is_some()) {
        return Ok(None);
    }
    if let Some(probe) = discard {
        let point = source.point_at(probe);
        if cuts.iter().any(|&cut| {
            (source.point_at(cut).distance(point) <= tolerance
                && same_branch(source, cut, probe, point, tolerance))
                || (closed && cut == 0.0 && at_end(probe))
        }) {
            return Err("Trim point lies on a cut; choose a parameter inside one part.".into());
        }
    }

    if closed {
        cuts.push(cuts[0] + 1.0);
    } else {
        cuts.insert(0, 0.0);
        cuts.push(1.0);
    }
    let mut parts = Vec::new();
    for boundary in cuts.windows(2) {
        let (a, b) = (boundary[0], boundary[1]);
        if discard.is_some_and(|choice| {
            let choice = if closed && b > 1.0 && choice < a {
                choice + 1.0
            } else {
                choice
            };
            (a..=b).contains(&choice)
        }) {
            continue;
        }

        let part = if b > 1.0 || (closed && b - a == 1.0) {
            opened_interval(source, a, b)?
        } else {
            source.subcurve(a, b)?
        };
        parts.push(part);
    }
    Ok(Some(parts))
}

fn opened_interval(curve: &Curve, from: f64, to: f64) -> Result<Curve, String> {
    if let Curve::Circle { plane, radius } = curve {
        if to - from < 1.0 - 1e-12 {
            return Ok(Curve::Arc {
                plane: *plane,
                radius: *radius,
                start_angle: from * TAU,
                end_angle: to * TAU,
            });
        }
    }

    // A single cut on a closed curve opens it at the cut, even if that
    // cut was already at the seam. Use two open spans for the result.
    let intervals = if to > 1.0 {
        [(from, 1.0), (0.0, to - 1.0)]
    } else {
        [(0.0, 0.5), (0.5, 1.0)]
    };
    let mut segments = Vec::new();
    for (a, b) in intervals {
        match curve.subcurve(a, b)? {
            Curve::PolyCurve(curve) => segments.extend_from_slice(curve.segments()),
            curve => segments.push(curve),
        }
    }
    Ok(Curve::PolyCurve(PolyCurve::new(segments, false)?))
}
