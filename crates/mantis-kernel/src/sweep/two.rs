use super::{append_sweep_faces, samples, MAX_SECTIONS, MAX_VERTICES, PARAM_EPS};
use crate::curve::{curve_intersections, CurveIntersection};
use crate::math::EPS;
use crate::{Curve, Mesh, Vec3};

struct Section<'a> {
    curve: &'a Curve,
    parameters: [f64; 2],
    reversed: bool,
}

impl Section<'_> {
    fn sample(&self, t: f64) -> Vec3 {
        self.curve.point_at(self.oriented(t))
    }

    fn oriented(&self, t: f64) -> f64 {
        if self.reversed {
            1.0 - t
        } else {
            t
        }
    }
}

fn endpoint_contact(rail: &Curve, section: &Curve, tolerance: f64) -> Result<(f64, bool), String> {
    if let [CurveIntersection::Point { a, b, .. }] =
        curve_intersections(rail, section, tolerance)?.as_slice()
    {
        let on_rail = rail.point_at(*a);
        let endpoint = if *b <= 0.5 { 0.0 } else { 1.0 };
        if section.point_at(endpoint).distance(on_rail) <= tolerance {
            let parameter = if *a <= PARAM_EPS {
                0.0
            } else if *a >= 1.0 - PARAM_EPS {
                1.0
            } else {
                *a
            };
            return Ok((parameter, endpoint == 1.0));
        }
    }
    Err("Each section must touch each rail at exactly one endpoint.".into())
}

struct Bridge {
    start: Vec3,
    end: Vec3,
    across: Vec3,
    along: Vec3,
    normal: Vec3,
    width: f64,
}

impl Bridge {
    fn at(rails: [&Curve; 2], t: [f64; 2]) -> Result<Self, String> {
        let start = rails[0].point_at(t[0]);
        let end = rails[1].point_at(t[1]);
        let width = start.distance(end);
        if !width.is_finite() || width <= EPS {
            return Err("Sweep2 rails coincide at a sampled position.".into());
        }
        let across = (end - start) / width;
        let tangent = rails[0].tangent_at(t[0]) + rails[1].tangent_at(t[1]);
        let normal = across.cross(tangent).normalized();
        if !normal.is_finite() || normal == Vec3::ZERO {
            return Err("Sweep2 cannot orient the section at a rail sample.".into());
        }
        let along = normal.cross(across);
        Ok(Self {
            start,
            end,
            across,
            along,
            normal,
            width,
        })
    }

    fn local(&self, point: Vec3) -> Vec3 {
        let vector = (point - self.start) / self.width;
        Vec3::new(
            vector.dot(self.across),
            vector.dot(self.along),
            vector.dot(self.normal),
        )
    }

    fn world(&self, local: Vec3) -> Vec3 {
        self.start
            + (self.across * local.x + self.along * local.y + self.normal * local.z) * self.width
    }
}

fn along_route(value: f64, stations: &[[f64; 2]], from: usize) -> f64 {
    let upper = stations.partition_point(|station| station[from] <= value);
    if upper == stations.len() {
        return 1.0;
    }
    let start = stations[upper - 1];
    let end = stations[upper];
    let blend = (value - start[from]) / (end[from] - start[from]);
    let to = 1 - from;
    start[to] + (end[to] - start[to]) * blend
}

/// Sweep open section curves between two open rails. The rails form the
/// longitudinal mesh boundaries and section endpoints define corresponding
/// stations. Cross sections scale to the rail separation as they move.
pub fn sweep_two(
    first: &Curve,
    second: &Curve,
    sections: &[Curve],
    rail_segments: usize,
    section_segments: usize,
    tolerance: f64,
) -> Result<Mesh, String> {
    if sections.is_empty() || sections.len() > MAX_SECTIONS {
        return Err(format!("Sweep2 requires 1 to {MAX_SECTIONS} sections."));
    }
    if first.is_closed() || second.is_closed() || sections.iter().any(Curve::is_closed) {
        return Err("Sweep2 requires open rails and sections.".into());
    }
    if !(3..=512).contains(&rail_segments) || !(3..=512).contains(&section_segments) {
        return Err("Sweep segment counts must be between 3 and 512.".into());
    }
    let mut profiles = sections
        .iter()
        .map(|curve| {
            let (t0, reversed) = endpoint_contact(first, curve, tolerance)?;
            let (t1, second_is_end) = endpoint_contact(second, curve, tolerance)?;
            if second_is_end == reversed {
                return Err("The two rails must touch opposite section endpoints.".into());
            }
            Ok(Section {
                curve,
                parameters: [t0, t1],
                reversed,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    profiles.sort_by(|a, b| a.parameters[0].total_cmp(&b.parameters[0]));
    let [first_a, first_b] = profiles[0].parameters;
    let reverse = if profiles.len() > 1 {
        first_b > profiles.last().unwrap().parameters[1]
    } else if [0.0, 1.0].contains(&first_a) && [0.0, 1.0].contains(&first_b) {
        first_a != first_b
    } else {
        let separation = |end0, end1| {
            first.point_at(0.0).distance(second.point_at(end0))
                + first.point_at(1.0).distance(second.point_at(end1))
        };
        separation(1.0, 0.0) < separation(0.0, 1.0)
    };
    let reversed_rail;
    let second = if reverse {
        reversed_rail = second.reversed()?;
        for profile in &mut profiles {
            profile.parameters[1] = 1.0 - profile.parameters[1];
        }
        &reversed_rail
    } else {
        second
    };
    let rails = [first, second];
    let mut stations = vec![[0.0, 0.0]];
    stations.extend(profiles.iter().map(|profile| profile.parameters));
    stations.push([1.0, 1.0]);
    stations.dedup();
    if stations
        .windows(2)
        .any(|pair| (0..2).any(|i| pair[1][i] - pair[0][i] <= PARAM_EPS))
    {
        return Err("Sweep2 section stations must advance in the same order on both rails.".into());
    }
    if profiles
        .windows(2)
        .any(|pair| pair[0].parameters == pair[1].parameters)
    {
        return Err("Sweep2 sections must meet the rails at distinct stations.".into());
    }
    let rail_marks: Vec<_> = stations.iter().map(|s| s[0]).collect();
    let mut rail_corners = first.corner_parameters();
    rail_corners.extend(
        second
            .corner_parameters()
            .into_iter()
            .map(|t| along_route(t, &stations, 1)),
    );
    let parameters = samples(rail_segments, false, &rail_marks, &rail_corners);
    let profile_corners: Vec<_> = profiles
        .iter()
        .flat_map(|profile| {
            profile
                .curve
                .corner_parameters()
                .into_iter()
                .map(|t| profile.oriented(t))
        })
        .collect();
    let columns = samples(section_segments, false, &[], &profile_corners);
    if parameters.len().saturating_mul(columns.len()) > MAX_VERTICES {
        return Err("Sweep exceeds the mesh vertex limit. Reduce the segment counts.".into());
    }
    let mut shapes = Vec::with_capacity(profiles.len());
    for profile in &profiles {
        let bridge = Bridge::at(rails, profile.parameters)?;
        let shape: Vec<_> = columns
            .iter()
            .map(|&u| bridge.local(profile.sample(u)))
            .collect();
        if shape.iter().any(|point| !point.is_finite()) {
            return Err("Sweep2 section has non-finite sampled geometry.".into());
        }
        shapes.push(shape);
    }
    let mut mesh = Mesh::new();
    for &t in &parameters {
        let upper = profiles.partition_point(|profile| profile.parameters[0] <= t);
        let lower = upper.saturating_sub(1);
        let upper = upper.min(profiles.len() - 1);
        let blend = if lower == upper {
            0.0
        } else {
            let start = profiles[lower].parameters[0];
            let end = profiles[upper].parameters[0];
            (t - start) / (end - start)
        };
        let bridge = Bridge::at(rails, [t, along_route(t, &stations, 0)])?;
        mesh.positions.push(bridge.start);
        let interior = 1..columns.len() - 1;
        for (&below, &above) in shapes[lower][interior.clone()]
            .iter()
            .zip(&shapes[upper][interior])
        {
            let point = bridge.world(below.lerp(above, blend));
            if !point.is_finite() {
                return Err(
                    "Sweep2 produced a position outside the supported numeric range.".into(),
                );
            }
            mesh.positions.push(point);
        }
        mesh.positions.push(bridge.end);
    }
    append_sweep_faces(&mut mesh, parameters.len(), columns.len(), false, false);
    Ok(mesh)
}
