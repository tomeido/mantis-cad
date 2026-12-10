use super::super::edges::EdgeObserver;
use crate::{BBox, Plane, Vec3};

/// A perspective eye and its image-plane basis. The frame normal points
/// toward the viewer, and focus sets the model scale at that distance.
#[derive(Debug, Clone, Copy)]
pub struct DrawingPerspective {
    pub frame: Plane,
    pub focus: f64,
    pub near: f64,
}

#[derive(Clone, Copy)]
pub(super) enum Projection {
    Parallel(Plane),
    Perspective(DrawingPerspective),
}

impl Projection {
    pub(super) fn frame(self) -> Plane {
        match self {
            Self::Parallel(plane) => plane,
            Self::Perspective(camera) => camera.frame,
        }
    }

    pub(super) fn observer(self, normal: Vec3) -> EdgeObserver {
        match self {
            Self::Parallel(_) => EdgeObserver::Direction(normal),
            Self::Perspective(camera) => EdgeObserver::Eye(camera.frame.origin),
        }
    }

    pub(super) fn local(self, point: Vec3, normal: Vec3) -> Vec3 {
        let plane = self.frame();
        let relative = point - plane.origin;
        let depth = relative.dot(normal);
        let depth = match self {
            Self::Parallel(_) => depth,
            Self::Perspective(_) => -depth,
        };
        Vec3::new(
            relative.dot(plane.x_axis),
            relative.dot(plane.y_axis),
            depth,
        )
    }

    pub(super) fn is_valid(self) -> bool {
        match self {
            Self::Parallel(_) => true,
            Self::Perspective(camera) => {
                camera.focus.is_finite()
                    && camera.near.is_finite()
                    && camera.near > 0.0
                    && camera.focus >= camera.near
                    && (camera.focus / camera.near).is_finite()
            }
        }
    }

    pub(super) fn segment(self, [mut a, mut b]: [Vec3; 2]) -> Option<[Vec3; 2]> {
        if let Self::Perspective(camera) = self {
            let inside_a = a.z >= camera.near;
            let inside_b = b.z >= camera.near;
            if !inside_a && !inside_b {
                return None;
            }
            if let Some(cut) = near_crossing(a, b, camera.near) {
                if inside_a {
                    b = cut;
                } else {
                    a = cut;
                }
            }
        }
        Some([a, b].map(|point| self.to_screen(point)))
    }

    pub(super) fn triangle(self, points: [Vec3; 3]) -> ([Vec3; 4], usize) {
        let Self::Perspective(camera) = self else {
            return ([points[0], points[1], points[2], Vec3::ZERO], 3);
        };
        let mut clipped = [Vec3::ZERO; 4];
        let mut count = 0;
        let mut previous = points[2];
        for current in points {
            if let Some(cut) = near_crossing(previous, current, camera.near) {
                clipped[count] = self.to_screen(cut);
                count += 1;
            }
            if current.z >= camera.near {
                clipped[count] = self.to_screen(current);
                count += 1;
            }
            previous = current;
        }
        (clipped, count)
    }

    pub(super) fn depth_tolerance(self, face: BBox, segment: BBox, tolerance: f64) -> f64 {
        match self {
            Self::Parallel(_) => tolerance,
            Self::Perspective(_) => 32.0 * f64::EPSILON * face.max.z.max(segment.max.z),
        }
    }

    fn to_screen(self, local: Vec3) -> Vec3 {
        match self {
            Self::Parallel(_) => local,
            Self::Perspective(camera) => {
                // Reciprocal depth is affine on projected segments and faces.
                let scale = camera.focus / local.z;
                Vec3::new(local.x * scale, local.y * scale, scale)
            }
        }
    }
}

fn near_crossing(a: Vec3, b: Vec3, near: f64) -> Option<Vec3> {
    ((a.z >= near) != (b.z >= near)).then(|| {
        let t = (near - a.z) / (b.z - a.z);
        let point = a.lerp(b, t);
        Vec3::new(point.x, point.y, near)
    })
}
