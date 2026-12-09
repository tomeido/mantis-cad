use super::{SceneGeom, ViewportPanel};
use mantis_graph::NodeId;
use mantis_kernel::curve_quality::ContinuityTolerance;
use mantis_kernel::polycurve::DEFAULT_JOIN_TOLERANCE;
use mantis_kernel::{Curve, Vec3};
use std::collections::BTreeSet;

struct ChainOptions {
    forward: bool,
    backward: bool,
    gap: f64,
    tangent_dot: Option<f64>,
    all_branches: bool,
}

impl ChainOptions {
    fn parse(args: &[&str]) -> Result<Self, String> {
        let mut result = Self {
            forward: true,
            backward: true,
            gap: DEFAULT_JOIN_TOLERANCE,
            tangent_dot: None,
            all_branches: false,
        };
        let mut tangency = false;
        let mut angle = ContinuityTolerance::default().angle;
        let mut seen = BTreeSet::new();
        for arg in args {
            let (key, value) = arg.split_once('=').unwrap_or((arg, ""));
            let key = key.to_ascii_lowercase();
            if !seen.insert(key.clone()) {
                return Err(format!("SelChain option {key} was repeated."));
            }
            match (key.as_str(), value.to_ascii_lowercase().as_str()) {
                ("direction", "forward") => result.backward = false,
                ("direction", "backward") => result.forward = false,
                ("direction", "both") => {}
                ("chaincontinuity", "position") => {}
                ("chaincontinuity", "tangency") => tangency = true,
                ("gaptolerance", _) => {
                    result.gap = value
                        .parse::<f64>()
                        .ok()
                        .filter(|gap| gap.is_finite() && *gap >= 0.0)
                        .ok_or("GapTolerance must be finite and nonnegative in model units.")?;
                }
                ("angletolerance", _) => {
                    angle = value
                        .parse::<f64>()
                        .ok()
                        .filter(|angle| (0.0..=180.0).contains(angle))
                        .ok_or("AngleTolerance must be between 0 and 180 degrees.")?
                        .to_radians();
                }
                ("all", "") => result.all_branches = true,
                _ => return Err(format!("Unknown SelChain option: {arg}.")),
            }
        }
        result.tangent_dot = tangency.then(|| angle.cos());
        Ok(result)
    }
}

#[derive(Clone, Copy)]
struct CurveEnd {
    point: Vec3,
    into_curve: Vec3,
}

fn curve_ends(curve: &Curve, tangency: bool) -> Option<[CurveEnd; 2]> {
    if curve.is_closed() {
        return None;
    }
    let ends = [0.0, 1.0].map(|t| {
        let into_curve = if tangency {
            let tangent = curve.tangent_at(t);
            if t == 0.0 {
                tangent
            } else {
                -tangent
            }
        } else {
            Vec3::ZERO
        };
        CurveEnd {
            point: curve.point_at(t),
            into_curve,
        }
    });
    ends.iter().all(|end| end.point.is_finite()).then_some(ends)
}

fn connected(a: CurveEnd, b: CurveEnd, options: &ChainOptions) -> bool {
    let delta = a.point - b.point;
    delta.x.hypot(delta.y).hypot(delta.z) <= options.gap
        && options.tangent_dot.is_none_or(|cosine| {
            a.into_curve.is_finite()
                && b.into_curve.is_finite()
                && a.into_curve != Vec3::ZERO
                && b.into_curve != Vec3::ZERO
                && (-a.into_curve.dot(b.into_curve)).clamp(-1.0, 1.0) + f64::EPSILON >= cosine
        })
}

impl ViewportPanel {
    pub(super) fn select_curve_chain(
        &self,
        selection: &BTreeSet<NodeId>,
        args: &[&str],
    ) -> Result<BTreeSet<NodeId>, String> {
        let options = ChainOptions::parse(args)?;
        let curves: Vec<_> = self
            .scene
            .iter()
            .filter(|item| !item.locked)
            .filter_map(|item| match &item.geom {
                SceneGeom::Curve(curve) => Some((item.node, curve.as_ref())),
                _ => None,
            })
            .collect();
        let mut seeds = curves
            .iter()
            .enumerate()
            .filter(|(_, (node, _))| selection.contains(node));
        let Some((seed, &(seed_node, _))) = seeds
            .next()
            .filter(|_| selection.len() == 1 && seeds.next().is_none())
        else {
            return Err("Select one visible open curve to start SelChain.".into());
        };

        let ends: Vec<_> = curves
            .iter()
            .map(|(_, curve)| curve_ends(curve, options.tangent_dot.is_some()))
            .collect();
        let Some(seed_ends) = ends[seed] else {
            return Err("Select an open curve with finite endpoints to start SelChain.".into());
        };
        let mut sorted: Vec<_> = ends
            .iter()
            .enumerate()
            .flat_map(|(index, ends)| {
                ends.iter()
                    .flatten()
                    .enumerate()
                    .map(move |(end, value)| (index, end, *value))
            })
            .collect();
        sorted.sort_unstable_by(|a, b| a.2.point.x.total_cmp(&b.2.point.x));

        let mut result = BTreeSet::from([seed_node]);
        let mut visited = BTreeSet::from([(seed, 0), (seed, 1)]);
        let mut pending = Vec::new();
        if options.backward {
            pending.push((seed, seed_ends[0]));
        }
        if options.forward {
            pending.push((seed, seed_ends[1]));
        }
        let mut exits = Vec::new();
        while let Some((curve, endpoint)) = pending.pop() {
            let first =
                sorted.partition_point(|(_, _, end)| end.point.x < endpoint.point.x - options.gap);
            let candidates = sorted[first..]
                .iter()
                .take_while(|(_, _, end)| end.point.x <= endpoint.point.x + options.gap)
                .filter(|&&(next, entrance, end)| {
                    next != curve
                        && !visited.contains(&(next, entrance ^ 1))
                        && connected(endpoint, end, &options)
                })
                .map(|&(next, entrance, _)| (next, entrance ^ 1));
            exits.clear();
            if options.all_branches {
                exits.extend(candidates);
            } else {
                exits.extend(candidates.take(2));
                if exits.len() != 1 {
                    continue;
                }
            }
            for &(next, exit) in &exits {
                visited.insert((next, exit));
                if !options.all_branches {
                    visited.insert((next, exit ^ 1));
                }
                result.insert(curves[next].0);
                if let Some(curve_ends) = ends[next] {
                    pending.push((next, curve_ends[exit]));
                }
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::SceneItem;
    use std::sync::Arc;

    #[test]
    fn curve_chain_respects_direction_tangency_gaps_and_branches() {
        let point = |x, y| Vec3::new(x, y, 0.0);
        let mut viewport = ViewportPanel::new();
        viewport.scene = [
            (1, point(0.0, 0.0), point(2.0, 0.0), false),
            (2, point(-2.0, 0.0), point(0.0, 0.0), false),
            (3, point(4.0, 0.0), point(2.0005, 0.0), false),
            (4, point(2.0, 0.0), point(2.0, 2.0), false),
            (5, point(4.0, 0.0), point(6.0, 0.0), true),
        ]
        .into_iter()
        .map(|(node, a, b, locked)| SceneItem {
            node: NodeId(node),
            geom: SceneGeom::Curve(Arc::new(Curve::Line { a, b })),
            locked,
        })
        .collect();
        let seed = BTreeSet::from([NodeId(1)]);
        let selected = |args: &[&str]| {
            viewport
                .select_curve_chain(&seed, args)
                .unwrap()
                .into_iter()
                .map(|node| node.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(selected(&[]), [1, 2]);
        assert_eq!(selected(&["Direction=Backward", "All"]), [1, 2]);
        assert_eq!(
            selected(&["Direction=Forward", "ChainContinuity=Tangency"]),
            [1, 3]
        );
        assert_eq!(selected(&["Direction=Forward", "GapTolerance=0"]), [1, 4]);
        assert_eq!(selected(&["All"]), [1, 2, 3, 4]);
        assert!(viewport
            .select_curve_chain(&seed, &["GapTolerance=NaN"])
            .is_err());
        assert!(viewport
            .select_curve_chain(&seed, &["AngleTolerance=181"])
            .is_err());
    }
}
