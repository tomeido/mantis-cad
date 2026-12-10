use crate::DimensionAxis;
use mantis_kernel::{curve::IntersectingLines, BBox, Curve, Mat4, Plane, Vec3};
use std::f64::consts::TAU;
use std::sync::Arc;

pub(crate) fn annotation_text(text: &str) -> Option<Arc<str>> {
    let trimmed = text.trim();
    (!trimmed.is_empty()
        && trimmed.chars().count() <= 160
        && trimmed.chars().all(|ch| !ch.is_control() || ch == '\n'))
    .then(|| Arc::from(trimmed))
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanarText {
    pub origin: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub text: Arc<str>,
    pub baseline: bool,
}

impl PlanarText {
    pub fn new(origin: Vec3, right: Vec3, up: Vec3, text: &str) -> Result<Self, &'static str> {
        let (width, height) = (right.length(), up.length());
        if !origin.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || width <= 1e-9
            || height <= 1e-9
            || (right / width).cross(up / height).length() <= 1e-9
        {
            return Err("Text needs a finite origin and two independent, nonzero plane axes.");
        }
        let text = Self::validate_text(text)?;
        Self {
            origin,
            right,
            up,
            text,
            baseline: false,
        }
        .with_baseline(false)
    }

    pub fn validate_text(text: &str) -> Result<Arc<str>, &'static str> {
        annotation_text(text).ok_or("Text annotations need between 1 and 160 characters.")
    }

    pub fn with_text(&self, text: &str) -> Result<Self, &'static str> {
        Self::new(self.origin, self.right, self.up, text)
            .and_then(|value| value.with_baseline(self.baseline))
    }

    pub fn transformed(&self, matrix: &Mat4) -> Result<Self, &'static str> {
        Self::new(
            matrix.transform_point(self.origin),
            matrix.transform_vector(self.right),
            matrix.transform_vector(self.up),
            &self.text,
        )
        .and_then(|value| value.with_baseline(self.baseline))
    }

    pub fn with_baseline(mut self, baseline: bool) -> Result<Self, &'static str> {
        self.baseline = baseline;
        if !self.layout_corners().into_iter().all(Vec3::is_finite) {
            return Err("Text exceeds the finite model coordinate range.");
        }
        Ok(self)
    }

    pub fn point(&self, column: f64, row: f64) -> Vec3 {
        self.origin + self.right * column - self.up * row
    }

    pub fn layout_corners(&self) -> [Vec3; 4] {
        // Reserve room in model space for fallback font advances and line spacing.
        let (columns, rows) = self.text.split('\n').fold((0, 0), |(width, rows), line| {
            (width.max(line.chars().count()), rows + 1)
        });
        let width = columns as f64 * 1.5;
        let (top, bottom) = if self.baseline {
            (-1.4, rows as f64 * 1.7 - 0.9)
        } else {
            (0.0, rows as f64 * 1.7)
        };
        [
            self.point(0.0, top),
            self.point(width, top),
            self.point(width, bottom),
            self.point(0.0, bottom),
        ]
    }

    pub fn bounds(&self) -> BBox {
        BBox::from_points(self.layout_corners().iter())
    }
}

pub fn area_annotation_label(area: f64) -> Result<String, &'static str> {
    if !area.is_finite() || area <= 0.0 {
        return Err("An area dimension needs geometry with a finite, positive area.");
    }
    Ok(format!("Area {}", annotation_measurement_number(area)))
}

pub fn curve_length_annotation_label(length: f64) -> Result<String, &'static str> {
    if !length.is_finite() || length <= 0.0 {
        return Err("A curve length dimension needs a finite, positive curve length.");
    }
    Ok(format!("Length {}", annotation_measurement_number(length)))
}

pub fn volume_annotation_label(volume: f64) -> Result<String, &'static str> {
    if !volume.is_finite() || volume <= 0.0 {
        return Err("A volume dimension needs a finite, positive enclosed volume.");
    }
    Ok(format!("Volume {}", annotation_measurement_number(volume)))
}

fn annotation_measurement_number(value: f64) -> String {
    if (0.001..1e9).contains(&value) {
        format!("{value:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    } else {
        format!("{value:.3e}")
    }
}

pub const MAX_LEADER_POINTS: usize = 32;

#[derive(Debug, Clone, PartialEq)]
pub struct LeaderAnnotation {
    points: Arc<[Vec3]>,
    pub text: Arc<str>,
}

impl LeaderAnnotation {
    pub fn new(points: Vec<Vec3>, text: &str) -> Result<Self, &'static str> {
        if !(2..=MAX_LEADER_POINTS).contains(&points.len()) {
            return Err("A leader needs between 2 and 32 points.");
        }
        if points.iter().any(|point| !point.is_finite()) {
            return Err("Leader coordinates must be finite.");
        }
        if points.windows(2).any(|pair| {
            let length = pair[0].distance(pair[1]);
            !length.is_finite() || length <= 1e-9
        }) {
            return Err("Consecutive leader points must be distinct.");
        }
        let text = Self::validate_text(text)?;
        Ok(Self {
            points: points.into(),
            text,
        })
    }

    pub fn points(&self) -> &[Vec3] {
        &self.points
    }

    pub fn with_text(&self, text: &str) -> Result<Self, &'static str> {
        let text = Self::validate_text(text)?;
        Ok(Self {
            points: Arc::clone(&self.points),
            text,
        })
    }

    pub fn validate_text(text: &str) -> Result<Arc<str>, &'static str> {
        annotation_text(text).ok_or("Leader text needs between 1 and 160 characters.")
    }

    pub fn segments(&self) -> impl Iterator<Item = [Vec3; 2]> + '_ {
        self.points.windows(2).map(|pair| [pair[0], pair[1]])
    }

    pub fn bounds(&self) -> BBox {
        BBox::from_points(self.points.iter())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AngularDimension {
    pub apex: Vec3,
    pub first: Vec3,
    pub second: Vec3,
    pub placement: Vec3,
    plane: Plane,
    radius: f64,
    sweep: f64,
}

impl AngularDimension {
    pub fn new(
        apex: Vec3,
        first: Vec3,
        second: Vec3,
        placement: Vec3,
    ) -> Result<Self, &'static str> {
        if ![apex, first, second, placement]
            .into_iter()
            .all(Vec3::is_finite)
        {
            return Err("Dimension points must be finite.");
        }
        let direction = |point: Vec3| {
            let delta = point - apex;
            let length = delta.length();
            if length.is_finite() && length > 1e-9 {
                Some(delta / length)
            } else {
                None
            }
        };
        let message = "Pick two ray points away from the apex.";
        let x_axis = direction(first).ok_or(message)?;
        let end = direction(second).ok_or(message)?;
        let cross = x_axis.cross(end);
        let sine = cross.length();
        let cosine = x_axis.dot(end);
        let toward_label = placement - apex;
        let normal = if sine > 1e-10 {
            cross / sine
        } else {
            if cosine > 0.0 {
                return Err("Pick two rays forming a nonzero angle.");
            }
            x_axis.cross(toward_label).normalized()
        };
        let y_axis = normal.cross(x_axis);
        let x = toward_label.dot(x_axis);
        let y = toward_label.dot(y_axis);
        let radius = x.hypot(y);
        if normal == Vec3::ZERO || !radius.is_finite() || radius <= 1e-9 {
            return Err(
                "Place the dimension arc away from the apex and the line of a straight angle.",
            );
        }
        let direct = sine.atan2(cosine);
        let position_angle = y.atan2(x).rem_euclid(TAU);
        let sweep = if position_angle > direct + 1e-9 && position_angle < TAU - 1e-9 {
            direct - TAU
        } else {
            direct
        };
        let dimension = Self {
            apex,
            first,
            second,
            placement,
            plane: Plane {
                origin: apex,
                x_axis,
                y_axis,
            },
            radius,
            sweep,
        };
        if !dimension.arc().has_valid_structure() || !dimension.label().is_finite() {
            return Err("The dimension arc exceeds the finite model coordinate range.");
        }
        Ok(dimension)
    }

    pub fn radians(&self) -> f64 {
        self.sweep.abs()
    }

    pub fn from_arc(curve: &Curve, placement: Vec3) -> Result<Self, &'static str> {
        let Curve::Arc {
            plane,
            start_angle,
            end_angle,
            ..
        } = *curve
        else {
            return Err("Select a circular arc to measure its sweep.");
        };
        if !curve.has_valid_structure() || curve.is_closed() || !placement.is_finite() {
            return Err("The dimension needs a valid arc and a finite location.");
        }
        let (sine, cosine) = start_angle.sin_cos();
        let x_axis = plane.x_axis * cosine + plane.y_axis * sine;
        let y_axis = plane.y_axis * cosine - plane.x_axis * sine;
        let relative = placement - plane.origin;
        let radius = relative.dot(x_axis).hypot(relative.dot(y_axis));
        if !radius.is_finite() || radius <= 1e-9 {
            return Err("Place the dimension arc away from its center.");
        }
        let dimension = Self {
            apex: plane.origin,
            first: curve.point_at(0.0),
            second: curve.point_at(1.0),
            placement,
            plane: Plane {
                origin: plane.origin,
                x_axis,
                y_axis,
            },
            radius,
            sweep: end_angle - start_angle,
        };
        if !dimension.arc().has_valid_structure() || !dimension.label().is_finite() {
            return Err("The dimension arc exceeds the finite model coordinate range.");
        }
        Ok(dimension)
    }

    pub fn line_plane(first: &Curve, second: &Curve) -> Result<Plane, &'static str> {
        Ok(IntersectingLines::new(first, second)?.plane())
    }

    pub fn from_lines(
        first: &Curve,
        second: &Curve,
        placement: Vec3,
    ) -> Result<Self, &'static str> {
        let lines = IntersectingLines::new(first, second)?;
        let [first, second] = lines.sector_rays(placement)?;
        Self::new(lines.plane().origin, first, second, placement)
    }

    pub fn arc(&self) -> Curve {
        Curve::Arc {
            plane: self.plane,
            radius: self.radius,
            start_angle: 0.0,
            end_angle: self.sweep,
        }
    }

    pub fn label(&self) -> Vec3 {
        let (sine, cosine) = (self.sweep * 0.5).sin_cos();
        self.plane
            .point_at(self.radius * cosine, self.radius * sine)
    }

    pub fn extensions(&self) -> [[Vec3; 2]; 2] {
        let arc = self.arc();
        [
            [self.first, arc.point_at(0.0)],
            [self.second, arc.point_at(1.0)],
        ]
    }

    pub fn segments(&self) -> impl Iterator<Item = [Vec3; 2]> {
        let steps = (self.radians() / TAU * 64.0).ceil().max(4.0) as usize;
        let arc = self.arc();
        self.extensions()
            .into_iter()
            .chain((0..steps).map(move |step| {
                let a = step as f64 / steps as f64;
                let b = (step + 1) as f64 / steps as f64;
                [arc.point_at(a), arc.point_at(b)]
            }))
    }

    pub fn bounds(&self) -> BBox {
        self.arc()
            .bbox()
            .union(BBox::from_points([&self.first, &self.second]))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadialDimension {
    pub center: Vec3,
    pub rim: Vec3,
    pub label: Vec3,
    pub diameter: bool,
}

impl RadialDimension {
    pub fn new(curve: &Curve, location: Vec3, diameter: bool) -> Result<Self, &'static str> {
        let (plane, radius, angles) = match *curve {
            Curve::Circle { plane, radius } => (plane, radius, None),
            Curve::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            } => (plane, radius, Some((start_angle, end_angle))),
            _ => return Err("Select a circular arc or circle to dimension."),
        };
        if !location.is_finite() || !curve.has_valid_structure() {
            return Err("The dimension needs a valid circle or arc and a finite location.");
        }
        let relative = location - plane.origin;
        let x = relative.dot(plane.x_axis);
        let y = relative.dot(plane.y_axis);
        if x.hypot(y) <= 1e-9 {
            return Err("Place the label away from the center of the circle or arc.");
        }
        let mut angle = y.atan2(x);
        if let Some((start, end)) = angles {
            let sweep = end - start;
            let from_start = ((angle - start) * sweep.signum()).rem_euclid(TAU);
            if from_start > sweep.abs() + 1e-12 {
                let distance = |endpoint: f64| 1.0 - (angle - endpoint).cos();
                angle = if distance(start) <= distance(end) {
                    start
                } else {
                    end
                };
            }
        }
        let dimension = Self {
            center: plane.origin,
            rim: plane.point_at(radius * angle.cos(), radius * angle.sin()),
            label: plane.point_at(x, y),
            diameter,
        };
        if !dimension.is_valid() {
            return Err("The radial dimension exceeds the model coordinate range.");
        }
        Ok(dimension)
    }

    pub fn length(&self) -> f64 {
        let radius = self.center.distance(self.rim);
        if self.diameter {
            2.0 * radius
        } else {
            radius
        }
    }

    pub fn is_valid(&self) -> bool {
        let length = self.length();
        length.is_finite()
            && length > 1e-9
            && self.segments().into_iter().flatten().all(Vec3::is_finite)
    }

    pub fn segments(&self) -> [[Vec3; 2]; 2] {
        let start = if self.diameter {
            self.center + (self.center - self.rim)
        } else {
            self.center
        };
        [[start, self.rim], [self.rim, self.label]]
    }

    pub fn bounds(&self) -> BBox {
        let [[start, rim], [_, label]] = self.segments();
        BBox::from_points([&start, &rim, &label])
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrdinateDimension {
    pub plane: Plane,
    pub axis: DimensionAxis,
    pub feature: Vec3,
    pub placement: Vec3,
    pub absolute_label: bool,
}

impl OrdinateDimension {
    pub fn new(
        plane: Plane,
        axis: DimensionAxis,
        feature: Vec3,
        placement: Vec3,
    ) -> Result<Self, &'static str> {
        if ![plane.origin, feature, placement]
            .into_iter()
            .all(Vec3::is_finite)
            || (plane.x_axis.length_sq() - 1.0).abs() > 1e-8
            || (plane.y_axis.length_sq() - 1.0).abs() > 1e-8
            || plane.x_axis.dot(plane.y_axis).abs() > 1e-8
            || ![plane.x_axis, plane.y_axis]
                .into_iter()
                .all(Vec3::is_finite)
        {
            return Err(
                "An ordinate dimension needs a valid construction plane and finite points.",
            );
        }
        let project = |point: Vec3| {
            let local = point - plane.origin;
            plane.point_at(local.dot(plane.x_axis), local.dot(plane.y_axis))
        };
        let dimension = Self {
            plane,
            axis,
            feature: project(feature),
            placement: project(placement),
            absolute_label: false,
        };
        if !dimension.is_valid() {
            return Err("Place the ordinate label away from its measured point.");
        }
        Ok(dimension)
    }

    pub fn axis_for_placement(plane: Plane, feature: Vec3, placement: Vec3) -> DimensionAxis {
        let offset = placement - feature;
        if offset.dot(plane.y_axis).abs() >= offset.dot(plane.x_axis).abs() {
            DimensionAxis::Horizontal
        } else {
            DimensionAxis::Vertical
        }
    }

    fn axes(&self) -> (Vec3, Vec3) {
        match self.axis {
            DimensionAxis::Horizontal => (self.plane.x_axis, self.plane.y_axis),
            DimensionAxis::Vertical => (self.plane.y_axis, self.plane.x_axis),
        }
    }

    pub fn axis_name(&self) -> &'static str {
        match self.axis {
            DimensionAxis::Horizontal => "X",
            DimensionAxis::Vertical => "Y",
        }
    }

    pub fn coordinate(&self) -> f64 {
        (self.feature - self.plane.origin).dot(self.axes().0)
    }

    pub fn with_absolute_label(mut self, absolute: bool) -> Self {
        self.absolute_label = absolute;
        self
    }

    pub fn label_coordinate(&self) -> f64 {
        let coordinate = self.coordinate();
        if self.absolute_label {
            coordinate.abs()
        } else {
            coordinate
        }
    }

    pub fn points(&self) -> [Vec3; 3] {
        let transverse = self.axes().1;
        let offset = self.placement - self.feature;
        [
            self.feature,
            self.feature + transverse * offset.dot(transverse),
            self.placement,
        ]
    }

    pub fn segments(&self) -> impl Iterator<Item = [Vec3; 2]> {
        let [first, bend, last] = self.points();
        [[first, bend], [bend, last]]
            .into_iter()
            .filter(|[start, end]| start != end)
    }

    pub fn is_valid(&self) -> bool {
        self.coordinate().is_finite()
            && self.points().into_iter().all(Vec3::is_finite)
            && self.feature.distance(self.placement) > 1e-9
    }

    pub fn bounds(&self) -> BBox {
        BBox::from_points(&self.points())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantis_kernel::Plane;

    #[test]
    fn ordinate_dimensions_measure_signed_cplane_coordinates() {
        let plane = Plane {
            origin: Vec3::new(10.0, 10.0, 10.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let feature = Vec3::new(18.0, 7.0, 12.0);
        let label = Vec3::new(22.0, 5.0, 17.0);
        let x = OrdinateDimension::new(plane, DimensionAxis::Horizontal, feature, label).unwrap();
        let y = OrdinateDimension::new(plane, DimensionAxis::Vertical, feature, label).unwrap();
        assert_eq!(x.coordinate(), -3.0);
        assert_eq!(y.coordinate(), 2.0);
        assert_eq!(
            x.points(),
            [
                Vec3::new(10.0, 7.0, 12.0),
                Vec3::new(10.0, 7.0, 17.0),
                Vec3::new(10.0, 5.0, 17.0),
            ]
        );
        assert_eq!(
            OrdinateDimension::axis_for_placement(plane, feature, label),
            DimensionAxis::Horizontal
        );
        assert!(
            OrdinateDimension::new(plane, DimensionAxis::Vertical, feature, feature + Vec3::X)
                .is_err()
        );
    }

    #[test]
    fn angular_dimensions_distinguish_minor_reflex_and_clockwise_arcs() {
        let minor =
            AngularDimension::new(Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::new(2.0, 2.0, 1.0)).unwrap();
        let reflex =
            AngularDimension::new(Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::new(-2.0, -2.0, 1.0))
                .unwrap();
        let straight = AngularDimension::new(Vec3::ZERO, Vec3::X, -Vec3::X, Vec3::Y).unwrap();
        assert!((minor.radians().to_degrees() - 90.0).abs() < 1e-10);
        assert!((reflex.radians().to_degrees() - 270.0).abs() < 1e-10);
        assert!((straight.radians().to_degrees() - 180.0).abs() < 1e-10);
        assert!(reflex.label().x < 0.0 && reflex.label().y < 0.0);
        let clockwise = Curve::Arc {
            plane: Plane::world_xy(),
            radius: 2.0,
            start_angle: 0.0,
            end_angle: -TAU * 0.75,
        };
        let original = AngularDimension::from_arc(&clockwise, Vec3::new(3.0, 1.0, 5.0)).unwrap();
        assert!((original.radians().to_degrees() - 270.0).abs() < 1e-10);
        assert!(original.arc().point_at(0.25).y < 0.0);
    }

    #[test]
    fn line_angles_use_extended_intersection_and_choose_the_placement_sector() {
        let first = Curve::Line {
            a: Vec3::new(2.0, 0.0, 0.0),
            b: Vec3::new(6.0, 0.0, 0.0),
        };
        let second = Curve::Line {
            a: Vec3::new(2.0, 2.0, 0.0),
            b: Vec3::new(5.0, 5.0, 0.0),
        };
        let acute =
            AngularDimension::from_lines(&first, &second, Vec3::new(4.0, 2.0, 0.0)).unwrap();
        let obtuse =
            AngularDimension::from_lines(&second, &first, Vec3::new(-1.0, 4.0, 0.0)).unwrap();
        assert_eq!(acute.apex, Vec3::ZERO);
        assert!(obtuse.apex.distance(Vec3::ZERO) < 1e-10);
        assert!((acute.radians().to_degrees() - 45.0).abs() < 1e-10);
        assert!((obtuse.radians().to_degrees() - 135.0).abs() < 1e-10);
        let skew = Curve::Line {
            a: Vec3::new(2.0, 2.0, 1.0),
            b: Vec3::new(5.0, 5.0, 1.0),
        };
        assert!(AngularDimension::line_plane(&first, &skew).is_err());
        let parallel = Curve::Line {
            a: Vec3::Y,
            b: Vec3::Y + Vec3::X,
        };
        assert!(AngularDimension::line_plane(&first, &parallel).is_err());
    }

    #[test]
    fn signed_arc_sweep_places_the_arrow_on_the_existing_arc() {
        let arc = Curve::Arc {
            plane: Plane::world_xy(),
            radius: 4.0,
            start_angle: 0.0,
            end_angle: -std::f64::consts::FRAC_PI_2,
        };
        let outside = RadialDimension::new(&arc, Vec3::new(2.0, 8.0, 7.0), false).unwrap();
        assert_eq!(outside.rim, Vec3::X * 4.0);
        assert_eq!(outside.label, Vec3::new(2.0, 8.0, 0.0));
        let inside = RadialDimension::new(&arc, Vec3::new(4.0, -4.0, 0.0), true).unwrap();
        assert!(inside.rim.y < 0.0 && inside.rim.x > 0.0);
        assert!((inside.length() - 8.0).abs() < 1e-12);
    }
}
