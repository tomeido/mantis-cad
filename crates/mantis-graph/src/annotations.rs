use mantis_kernel::{BBox, Curve, Vec3};
use std::f64::consts::TAU;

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

#[cfg(test)]
mod tests {
    use super::*;
    use mantis_kernel::Plane;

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
