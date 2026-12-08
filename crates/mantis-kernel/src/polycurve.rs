//! Piecewise curves and deterministic endpoint joining.

use crate::{Curve, MatchContinuity, MatchEnd, Vec3};
use serde::{Deserialize, Serialize};

pub const MAX_JOIN_CURVES: usize = 1024;
pub const MAX_POLYCURVE_SEGMENTS: usize = 4096;
pub const DEFAULT_JOIN_TOLERANCE: f64 = 0.001;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "PolyCurveData")]
pub struct PolyCurve {
    segments: Vec<Curve>,
    closed: bool,
}

#[derive(Deserialize)]
struct PolyCurveData {
    segments: Vec<Curve>,
    closed: bool,
}

impl TryFrom<PolyCurveData> for PolyCurve {
    type Error = String;

    fn try_from(data: PolyCurveData) -> Result<Self, Self::Error> {
        Self::new(data.segments, data.closed)
    }
}

fn gap(a: Vec3, b: Vec3) -> f64 {
    let d = a - b;
    d.x.hypot(d.y).hypot(d.z)
}

fn roundoff(a: Vec3, b: Vec3) -> f64 {
    32.0 * f64::EPSILON
        * [a.x, a.y, a.z, b.x, b.y, b.z]
            .into_iter()
            .map(f64::abs)
            .fold(1.0, f64::max)
}

impl PolyCurve {
    pub fn new(segments: Vec<Curve>, closed: bool) -> Result<Self, String> {
        if !(2..=MAX_POLYCURVE_SEGMENTS).contains(&segments.len()) {
            return Err(format!(
                "A polycurve needs 2 to {MAX_POLYCURVE_SEGMENTS} segments."
            ));
        }
        let endpoints = segments
            .iter()
            .map(|curve| {
                if matches!(curve, Curve::PolyCurve(_)) || curve.is_closed() {
                    return Err("Polycurve segments must be open primitive curves.".into());
                }
                endpoints(curve)
            })
            .collect::<Result<Vec<_>, String>>()?;
        let pairs = endpoints.iter().zip(endpoints.iter().cycle().skip(1));
        let joins = segments.len() - usize::from(!closed);
        if pairs
            .take(joins)
            .any(|(a, b)| gap(a[1], b[0]) > roundoff(a[1], b[0]))
        {
            return Err("Polycurve segments must meet at their endpoints.".into());
        }
        Ok(Self { segments, closed })
    }

    pub fn segments(&self) -> &[Curve] {
        &self.segments
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub(crate) fn segment_parameter(&self, t: f64) -> (usize, f64) {
        let offset = t * self.segments.len() as f64;
        let index = (offset as usize).min(self.segments.len() - 1);
        (index, offset - index as f64)
    }

    pub(crate) fn transformed(&self, matrix: &crate::Mat4) -> Self {
        Self {
            segments: self
                .segments
                .iter()
                .map(|c| c.transformed(matrix))
                .collect(),
            closed: self.closed,
        }
    }

    /// Tessellate each piece independently so its endpoints remain vertices.
    pub fn tessellate(&self, segments: usize) -> Vec<Vec3> {
        let per_piece = (segments / self.segments.len()).max(4);
        let mut result = Vec::new();
        for curve in &self.segments {
            let points = match curve {
                Curve::Line { a, b } => vec![*a, *b],
                Curve::Polyline { points, .. } => points.clone(),
                _ => curve.tessellate(per_piece),
            };
            for point in points {
                if result
                    .last()
                    .is_none_or(|&last| gap(last, point) > roundoff(last, point))
                {
                    result.push(point);
                }
            }
        }
        if self.closed && result.len() > 1 {
            result.pop();
        }
        result
    }
}

fn endpoints(curve: &Curve) -> Result<[Vec3; 2], String> {
    let points = [curve.point_at(0.0), curve.point_at(1.0)];
    if points.iter().all(|p| p.is_finite()) {
        Ok(points)
    } else {
        Err("Curve endpoints must be finite.".into())
    }
}

fn connect(segments: &mut Vec<Curve>, next: Vec3) {
    if let Some(last) = segments.last() {
        let end = last.point_at(1.0);
        if gap(end, next) > roundoff(end, next) {
            segments.push(Curve::Line { a: end, b: next });
        }
    }
}

/// Close a profile with a straight bridge, or adjust a nearby endpoint.
/// A zero tolerance requests endpoint adjustment for every gap.
pub fn close_curve(curve: &Curve, tolerance: f64) -> Result<Curve, String> {
    if !tolerance.is_finite() || tolerance < 0.0 {
        return Err("CloseCrv tolerance must be finite and nonnegative.".into());
    }
    if curve.is_closed() {
        return Ok(curve.clone());
    }
    if matches!(curve, Curve::Line { .. })
        || matches!(curve, Curve::Nurbs(curve) if curve.control_points.len() < 3)
    {
        return Err("CloseCrv needs a profile with more than two vertices.".into());
    }
    let [start, end] = endpoints(curve)?;
    let adjust_endpoint = tolerance == 0.0 || gap(start, end) <= tolerance;
    if let Curve::Polyline { points, .. } = curve {
        if points.len() < 3 {
            return Err("CloseCrv needs at least three polyline vertices.".into());
        }
        let mut points = points.clone();
        if adjust_endpoint && points.len() > 3 {
            points.pop();
        }
        return Ok(Curve::Polyline {
            points,
            closed: true,
        });
    }
    let adjusted;
    let curve = if adjust_endpoint {
        adjusted = curve
            .match_end_to(
                curve,
                MatchEnd::End,
                MatchEnd::Start,
                MatchContinuity::Position,
            )
            .map_err(|error| format!("CloseCrv could not adjust the endpoint. {error}"))?;
        &adjusted
    } else {
        curve
    };
    let mut segments = match curve {
        Curve::PolyCurve(polycurve) => polycurve.segments().to_vec(),
        curve => vec![curve.clone()],
    };
    connect(&mut segments, start);
    Ok(Curve::PolyCurve(PolyCurve::new(segments, true)?))
}

/// Combine open curves at mutually unambiguous endpoint matches. Return all
/// chains and unchanged disconnected/closed inputs, ordered by first source
/// index. A tolerance gap greater than roundoff is spanned by a short line,
/// preserving the original analytic geometry. Inputs may be reoriented.
pub fn join_curves(curves: &[Curve], tolerance: f64) -> Result<Vec<Curve>, String> {
    if curves.is_empty() || curves.len() > MAX_JOIN_CURVES {
        return Err(format!("Join needs 1 to {MAX_JOIN_CURVES} input curves."));
    }
    if !tolerance.is_finite() || tolerance < 0.0 {
        return Err("Join tolerance must be finite and nonnegative.".into());
    }
    let ends = curves
        .iter()
        .map(|c| (!c.is_closed()).then(|| endpoints(c)).transpose())
        .collect::<Result<Vec<_>, _>>()?;
    let mut candidates = vec![(0usize, 0usize); curves.len() * 2];
    for (i, points) in ends.iter().enumerate() {
        let Some(left) = points else { continue };
        for (j, other) in ends.iter().enumerate().skip(i + 1) {
            let Some(right) = other else { continue };
            for (a, &p) in left.iter().enumerate() {
                for (b, &q) in right.iter().enumerate() {
                    if gap(p, q) <= tolerance.max(roundoff(p, q)) {
                        let (u, v) = (2 * i + a, 2 * j + b);
                        candidates[u] = (candidates[u].0 + 1, v);
                        candidates[v] = (candidates[v].0 + 1, u);
                    }
                }
            }
        }
    }

    let neighbors: Vec<_> = candidates
        .iter()
        .map(|&(count, other)| (count == 1 && candidates[other].0 == 1).then_some(other))
        .collect();
    let mut visited = vec![false; curves.len()];
    let mut output = Vec::new();

    // Walk open chains from an unconnected endpoint before walking the cycles.
    let starts = (0..neighbors.len())
        .filter(|&i| neighbors[i].is_none())
        .chain(0..neighbors.len());
    for start in starts {
        if visited[start / 2] {
            continue;
        }
        if neighbors[start].is_none() && neighbors[start ^ 1].is_none() {
            visited[start / 2] = true;
            output.push((start / 2, curves[start / 2].clone()));
            continue;
        }

        let mut endpoint = start;
        let mut first_source = start / 2;
        let mut segments = Vec::new();
        let closed = loop {
            let index = endpoint / 2;
            visited[index] = true;
            first_source = first_source.min(index);
            let oriented = if endpoint.is_multiple_of(2) {
                curves[index].clone()
            } else {
                curves[index].reversed()?
            };
            connect(&mut segments, oriented.point_at(0.0));
            match oriented {
                Curve::PolyCurve(curve) => segments.extend(curve.segments),
                curve => segments.push(curve),
            }
            if segments.len() > MAX_POLYCURVE_SEGMENTS {
                return Err(format!(
                    "Joined curve exceeds {MAX_POLYCURVE_SEGMENTS} segments."
                ));
            }
            match neighbors[endpoint ^ 1] {
                Some(next) if next == start => {
                    let first = segments[0].point_at(0.0);
                    connect(&mut segments, first);
                    break true;
                }
                Some(next) => endpoint = next,
                None => break false,
            }
        };
        output.push((
            first_source,
            Curve::PolyCurve(PolyCurve::new(segments, closed)?),
        ));
    }
    output.sort_by_key(|(index, _)| *index);
    Ok(output.into_iter().map(|(_, curve)| curve).collect())
}
