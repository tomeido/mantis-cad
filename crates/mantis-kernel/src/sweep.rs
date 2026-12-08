//! Tessellated one-rail sweeps through section curves.

use crate::curve::{curve_intersections, CurveIntersection};
use crate::math::EPS;
use crate::{Curve, Mat4, Mesh, Vec3};

mod two;
pub use two::sweep_two;

const MAX_SECTIONS: usize = 32;
const MAX_VERTICES: usize = 513 * 513;
const PARAM_EPS: f64 = 1e-9;

#[derive(Clone, Copy)]
enum Contact {
    Start,
    End,
    Interior(f64),
    Seam(f64),
}

impl Contact {
    fn new(closed: bool, parameter: f64) -> Self {
        if closed {
            Self::Seam(parameter.rem_euclid(1.0))
        } else if parameter <= PARAM_EPS {
            Self::Start
        } else if parameter >= 1.0 - PARAM_EPS {
            Self::End
        } else {
            Self::Interior(parameter)
        }
    }

    fn column(self) -> f64 {
        match self {
            Self::Interior(_) => 0.5,
            _ => 0.0,
        }
    }

    fn to_curve(self, u: f64) -> f64 {
        match self {
            Self::Start => u,
            Self::End => 1.0 - u,
            Self::Interior(p) if u < 0.5 => 2.0 * u * p,
            Self::Interior(p) => p + (2.0 * u - 1.0) * (1.0 - p),
            Self::Seam(p) => (p + u).rem_euclid(1.0),
        }
    }

    fn to_column(self, t: f64) -> f64 {
        match self {
            Self::Start => t,
            Self::End => 1.0 - t,
            Self::Interior(p) if t < p => 0.5 * t / p,
            Self::Interior(p) => 0.5 + 0.5 * (t - p) / (1.0 - p),
            Self::Seam(p) => (t - p).rem_euclid(1.0),
        }
    }
}

struct Frame {
    tangent: Vec3,
    normal: Vec3,
    binormal: Vec3,
}

impl Frame {
    fn new(tangent: Vec3, normal: Vec3) -> Self {
        let binormal = tangent.cross(normal).normalized();
        let normal = binormal.cross(tangent).normalized();
        Self {
            tangent,
            normal,
            binormal,
        }
    }

    fn local(&self, v: Vec3) -> Vec3 {
        Vec3::new(
            v.dot(self.normal),
            v.dot(self.binormal),
            v.dot(self.tangent),
        )
    }

    fn world(&self, v: Vec3) -> Vec3 {
        self.normal * v.x + self.binormal * v.y + self.tangent * v.z
    }

    fn transported_to(&self, tangent: Vec3) -> Result<Self, String> {
        let axis = self.tangent.cross(tangent);
        let sine = axis.length();
        let cosine = self.tangent.dot(tangent);
        if sine <= EPS && cosine < 0.0 {
            return Err("Sweep rail reverses direction at a cusp.".into());
        }
        let normal = if sine > EPS {
            Mat4::rotation_axis(Vec3::ZERO, axis, sine.atan2(cosine)).transform_vector(self.normal)
        } else {
            self.normal
        };
        Ok(Self::new(tangent, normal))
    }
}

fn rail_contact(rail: &Curve, section: &Curve, tolerance: f64) -> Result<(f64, Contact), String> {
    let intersections = curve_intersections(rail, section, tolerance)?;
    if let [CurveIntersection::Point { a, b, .. }] = intersections.as_slice() {
        let parameter = if *a <= PARAM_EPS || (rail.is_closed() && *a >= 1.0 - PARAM_EPS) {
            0.0
        } else if *a >= 1.0 - PARAM_EPS {
            1.0
        } else {
            *a
        };
        return Ok((parameter, Contact::new(section.is_closed(), *b)));
    }
    Err("Each sweep section must meet the rail at exactly one point.".into())
}

fn samples(segments: usize, closed: bool, mandatory: &[f64], extra: &[f64]) -> Vec<f64> {
    let mut values = mandatory.to_vec();
    values.extend(extra.iter().copied());
    values.extend((0..=segments).map(|i| i as f64 / segments as f64));
    values.sort_by(f64::total_cmp);
    values.dedup_by(|a, b| (*a - *b).abs() <= PARAM_EPS);
    let end = if closed { 1.0 - PARAM_EPS } else { 1.0 };
    values.retain(|&v| v <= end);
    for &parameter in mandatory {
        if let Some(near) = values
            .iter_mut()
            .find(|v| (**v - parameter).abs() <= PARAM_EPS)
        {
            *near = parameter;
        }
    }
    values
}

/// Sweep one or more section curves along a rail using rotation-minimizing
/// frames. Section positions come from their intersection with the rail,
/// then their shapes are blended along the rail in local frame coordinates.
/// Closed rails and closed sections share their seams by index.
pub fn sweep_one(
    rail: &Curve,
    sections: &[Curve],
    rail_segments: usize,
    section_segments: usize,
    tolerance: f64,
) -> Result<Mesh, String> {
    if sections.is_empty() || sections.len() > MAX_SECTIONS {
        return Err(format!("Sweep1 requires 1 to {MAX_SECTIONS} sections."));
    }
    if !(3..=512).contains(&rail_segments) || !(3..=512).contains(&section_segments) {
        return Err("Sweep segment counts must be between 3 and 512.".into());
    }
    let closed_rail = rail.is_closed();
    let closed_section = sections[0].is_closed();
    if sections.iter().any(|c| c.is_closed() != closed_section) {
        return Err("Sweep sections must all be open or all be closed.".into());
    }
    let mut stations = sections
        .iter()
        .map(|section| {
            let (parameter, contact) = rail_contact(rail, section, tolerance)?;
            Ok((parameter, contact, section))
        })
        .collect::<Result<Vec<_>, String>>()?;
    stations.sort_by(|a, b| a.0.total_cmp(&b.0));
    if stations.windows(2).any(|p| p[1].0 - p[0].0 <= PARAM_EPS) {
        return Err("Sweep sections must meet the rail at distinct positions.".into());
    }
    let anchor = stations[0].1.column();
    if stations
        .iter()
        .any(|(_, contact, _)| contact.column() != anchor)
    {
        return Err(
            "Open sections must all meet the rail at endpoints or all at interior points.".into(),
        );
    }
    let rail_corners = rail.corner_parameters();
    let rail_marks: Vec<f64> = stations.iter().map(|s| s.0).collect();
    let parameters = samples(rail_segments, closed_rail, &rail_marks, &rail_corners);
    let section_corners: Vec<_> = stations
        .iter()
        .flat_map(|(_, contact, curve)| {
            let mut corners = curve.corner_parameters();
            if closed_section && matches!(curve, Curve::Polyline { .. } | Curve::PolyCurve(_)) {
                corners.push(0.0);
            }
            corners.into_iter().map(|t| contact.to_column(t))
        })
        .collect();
    let columns = samples(
        section_segments,
        closed_section,
        &[anchor],
        &section_corners,
    );
    let (rows, cols) = (parameters.len(), columns.len());
    if rows.saturating_mul(cols) > MAX_VERTICES {
        return Err("Sweep exceeds the mesh vertex limit. Reduce the segment counts.".into());
    }
    let points: Vec<_> = parameters.iter().map(|&t| rail.point_at(t)).collect();
    let mut distances = vec![0.0];
    for pair in points.windows(2) {
        let length = pair[0].distance(pair[1]);
        if !length.is_finite() || length <= EPS {
            return Err("Sweep rail has a degenerate span at a sample.".into());
        }
        distances.push(distances.last().unwrap() + length);
    }
    let total = distances[rows - 1]
        + if closed_rail {
            points[rows - 1].distance(points[0])
        } else {
            0.0
        };
    if !total.is_finite() {
        return Err("Sweep rail length is outside the supported numeric range.".into());
    }
    let mut frames = Vec::<Frame>::with_capacity(rows);
    for (i, &t) in parameters.iter().enumerate() {
        let mut tangent = rail.tangent_at(t);
        let corner = rail_corners.iter().any(|&v| (v - t).abs() <= PARAM_EPS);
        let seam =
            i == 0 && closed_rail && matches!(rail, Curve::Polyline { .. } | Curve::PolyCurve(_));
        if corner || seam {
            let before = (points[i] - points[(i + rows - 1) % rows]).normalized();
            let after = (points[(i + 1) % rows] - points[i]).normalized();
            tangent = (before + after).normalized();
        }
        if !tangent.is_finite() || tangent == Vec3::ZERO {
            return Err("Sweep rail has an undefined tangent.".into());
        }
        let frame = match frames.last() {
            Some(previous) => previous.transported_to(tangent)?,
            None => Frame::new(tangent, tangent.any_perpendicular()),
        };
        frames.push(frame);
    }
    if closed_rail {
        let first = &frames[0];
        let returned = frames[rows - 1].transported_to(first.tangent)?;
        let correction = -returned
            .normal
            .dot(first.binormal)
            .atan2(returned.normal.dot(first.normal));
        for (frame, &distance) in frames.iter_mut().zip(&distances) {
            let rotation =
                Mat4::rotation_axis(Vec3::ZERO, frame.tangent, correction * distance / total);
            *frame = Frame::new(frame.tangent, rotation.transform_vector(frame.normal));
        }
    }
    let mut shapes = Vec::with_capacity(stations.len());
    let mut station_distances = Vec::with_capacity(stations.len());
    for (t, contact, curve) in stations {
        let i = parameters
            .binary_search_by(|p| p.total_cmp(&t))
            .map_err(|_| "A sweep section falls too close to the closed rail seam.")?;
        let origin = curve.point_at(contact.to_curve(anchor));
        let shape: Vec<_> = columns
            .iter()
            .map(|&u| frames[i].local(curve.point_at(contact.to_curve(u)) - origin))
            .collect();
        if shape.iter().any(|p| !p.is_finite()) || shape.iter().all(|p| p.length() <= EPS) {
            return Err("Sweep section has invalid or degenerate sampled geometry.".into());
        }
        shapes.push(shape);
        station_distances.push(distances[i]);
    }
    let mut mesh = Mesh::new();
    let count = shapes.len();
    for i in 0..rows {
        let d = distances[i];
        let upper = station_distances.partition_point(|&station| station <= d);
        let (a, b, blend) = if upper > 0 && upper < count {
            let low = station_distances[upper - 1];
            let high = station_distances[upper];
            (upper - 1, upper, (d - low) / (high - low))
        } else if closed_rail && count > 1 {
            let low = station_distances[count - 1];
            let high = total + station_distances[0];
            let d = if upper == 0 { d + total } else { d };
            (count - 1, 0, (d - low) / (high - low))
        } else {
            let section = if upper == 0 { 0 } else { count - 1 };
            (section, section, 0.0)
        };
        for (&a, &b) in shapes[a].iter().zip(&shapes[b]) {
            let position = points[i] + frames[i].world(a.lerp(b, blend));
            if !position.is_finite() {
                return Err(
                    "Sweep produced a position outside the supported numeric range.".into(),
                );
            }
            mesh.positions.push(position);
        }
    }
    append_sweep_faces(&mut mesh, rows, cols, closed_rail, closed_section);
    Ok(mesh)
}

fn append_sweep_faces(
    mesh: &mut Mesh,
    rows: usize,
    cols: usize,
    closed_rail: bool,
    closed_section: bool,
) {
    for i in 0..rows - usize::from(!closed_rail) {
        for j in 0..cols - usize::from(!closed_section) {
            let next_row = (i + 1) % rows;
            let next_col = (j + 1) % cols;
            let a = (i * cols + j) as u32;
            let b = (i * cols + next_col) as u32;
            let c = (next_row * cols + next_col) as u32;
            let d = (next_row * cols + j) as u32;
            mesh.indices.extend([[a, b, c], [a, c, d]]);
        }
    }
    mesh.recompute_normals();
}
