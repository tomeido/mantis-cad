use super::snapping::{closest, point_key, SnapMatch, SnapTarget, SNAP_DISTANCE};
use super::{SceneGeom, SceneItem, ViewportProjection};
use mantis_kernel::curve::{curve_intersections, CurveIntersection};
use mantis_kernel::{BBox, Curve, Vec3};
use std::collections::HashSet;
use std::sync::Arc;

const INTERSECTION_TOLERANCE: f64 = 1e-6;
const PAIRS_PER_PICK: usize = 64;
const SOLVES_PER_PICK: usize = 4;

#[derive(Default)]
pub(super) struct IntersectionSnaps {
    curves: Vec<(Arc<Curve>, BBox)>,
    search: IntersectionSearch,
}

#[derive(Default)]
struct IntersectionSearch {
    candidates: Vec<usize>,
    pair: [usize; 2],
    points: Vec<SnapTarget>,
    seen: HashSet<[u64; 3]>,
}

impl IntersectionSearch {
    fn next_pair(&mut self) -> Option<[usize; 2]> {
        let [first, second] = self.pair;
        let second_curve = *self.candidates.get(second)?;
        self.pair = if second + 1 == self.candidates.len() {
            [first + 1, first + 2]
        } else {
            [first, second + 1]
        };
        Some([self.candidates[first], second_curve])
    }
}

impl IntersectionSnaps {
    pub fn refresh(&mut self, items: &[SceneItem]) {
        let scene_curves = || {
            items.iter().filter_map(|item| match &item.geom {
                SceneGeom::Curve(curve) => Some(curve),
                _ => None,
            })
        };
        let mut current = scene_curves();
        if self.curves.iter().all(|(previous, _)| {
            current
                .next()
                .is_some_and(|curve| Arc::ptr_eq(curve, previous))
        }) && current.next().is_none()
        {
            return;
        }
        self.curves = scene_curves()
            .map(|curve| (Arc::clone(curve), conservative_bounds(curve)))
            .collect();
        self.clear_search();
    }

    pub fn clear_search(&mut self) {
        self.search = IntersectionSearch::default();
    }

    pub fn pending(&self) -> bool {
        self.search.pair[1] < self.search.candidates.len()
    }

    #[cfg(test)]
    fn nearest(&mut self, project: &ViewportProjection, pointer: egui::Pos2) -> Option<Vec3> {
        self.closest(project, pointer, &[])
            .map(|candidate| candidate.point)
    }

    pub fn closest(
        &mut self,
        project: &ViewportProjection,
        pointer: egui::Pos2,
        clipping: &[(Vec3, Vec3)],
    ) -> Option<SnapMatch> {
        let candidates: Vec<_> = self
            .curves
            .iter()
            .enumerate()
            .filter_map(|(index, (_, bounds))| {
                near_projected_bounds(*bounds, project, pointer).then_some(index)
            })
            .collect();
        if candidates != self.search.candidates {
            self.search = IntersectionSearch {
                candidates,
                pair: [0, 1],
                ..IntersectionSearch::default()
            };
        }

        // Spread exact pair solves across viewport updates so large drawings
        // do not do all their intersection work in one pointer event.
        let mut solved = 0;
        for _ in 0..PAIRS_PER_PICK {
            let Some([a, b]) = self.search.next_pair() else {
                break;
            };
            let (a, a_bounds) = &self.curves[a];
            let (b, b_bounds) = &self.curves[b];
            let tolerance = pair_tolerance(*a_bounds, *b_bounds);
            if Arc::ptr_eq(a, b) || !bounds_overlap(*a_bounds, *b_bounds, tolerance) {
                continue;
            }
            if let Ok(events) = curve_intersections(a, b, tolerance) {
                for event in events {
                    if let CurveIntersection::Point { position, .. } = event {
                        if position.is_finite() && self.search.seen.insert(point_key(position)) {
                            self.search.points.push(SnapTarget::point(position));
                        }
                    }
                }
            }
            solved += 1;
            if solved == SOLVES_PER_PICK {
                break;
            }
        }
        closest(project, &self.search.points, pointer, None, clipping)
    }
}

fn conservative_bounds(curve: &Curve) -> BBox {
    match curve {
        Curve::Arc { plane, radius, .. } => Curve::Circle {
            plane: *plane,
            radius: *radius,
        }
        .bbox(),
        Curve::Nurbs(spline) => BBox::from_points(&spline.control_points),
        Curve::PolyCurve(polycurve) => polycurve
            .segments()
            .iter()
            .fold(BBox::EMPTY, |bounds, segment| {
                bounds.union(conservative_bounds(segment))
            }),
        _ => curve.bbox(),
    }
}

fn pair_tolerance(a: BBox, b: BBox) -> f64 {
    let scale = [a.min, a.max, b.min, b.max]
        .iter()
        .map(|point| point.x.abs().max(point.y.abs()).max(point.z.abs()))
        .fold(0.0_f64, f64::max);
    INTERSECTION_TOLERANCE.max(1024.0 * f64::EPSILON * scale)
}

fn bounds_overlap(a: BBox, b: BBox, tolerance: f64) -> bool {
    a.min.x <= b.max.x + tolerance
        && b.min.x <= a.max.x + tolerance
        && a.min.y <= b.max.y + tolerance
        && b.min.y <= a.max.y + tolerance
        && a.min.z <= b.max.z + tolerance
        && b.min.z <= a.max.z + tolerance
}

fn near_projected_bounds(bounds: BBox, project: &ViewportProjection, pointer: egui::Pos2) -> bool {
    if bounds.is_empty() || !bounds.min.is_finite() || !bounds.max.is_finite() {
        return false;
    }
    let mut screen = egui::Rect::NOTHING;
    let mut near = f64::INFINITY;
    let mut far = f64::NEG_INFINITY;
    let mut clipped = false;
    for x in [bounds.min.x, bounds.max.x] {
        for y in [bounds.min.y, bounds.max.y] {
            for z in [bounds.min.z, bounds.max.z] {
                let corner = Vec3::new(x, y, z);
                let depth = project.depth(corner);
                near = near.min(depth);
                far = far.max(depth);
                if let Some(point) = project.point(corner) {
                    screen.extend_with(point);
                } else {
                    clipped = true;
                }
            }
        }
    }
    // When the box crosses a clip plane, the visible silhouette can extend
    // beyond every projected corner. Keep it in the exact search.
    far >= project.near
        && near <= project.far
        && (clipped || screen.expand(SNAP_DISTANCE).contains(pointer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::{Camera, CameraView};
    use mantis_graph::NodeId;
    use mantis_kernel::Plane;

    fn curve(node: u128, curve: Curve) -> SceneItem {
        SceneItem {
            node: NodeId(node),
            locked: true,
            geom: SceneGeom::Curve(Arc::new(curve)),
        }
    }

    #[test]
    fn snaps_to_true_intersections_and_ignores_curves_that_only_cross_on_screen() {
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let items = [
            curve(
                1,
                Curve::Circle {
                    plane: Plane::world_xy_at(Vec3::Z * 2.0),
                    radius: 3.0,
                },
            ),
            curve(
                2,
                Curve::Line {
                    a: Vec3::new(-4.0, 0.0, 2.0),
                    b: Vec3::new(4.0, 0.0, 2.0),
                },
            ),
            curve(
                3,
                Curve::Line {
                    a: Vec3::new(-4.0, 3.0, 5.0),
                    b: Vec3::new(4.0, 3.0, 5.0),
                },
            ),
        ];
        let hit = Vec3::new(3.0, 0.0, 2.0);
        let pointer = project.point(hit).unwrap() + egui::vec2(3.0, 1.0);
        let mut intersections = IntersectionSnaps::default();
        intersections.refresh(&items);
        assert!(
            intersections
                .nearest(&project, pointer)
                .unwrap()
                .distance(hit)
                < 1e-12
        );
        let crossing = project.point(Vec3::new(0.0, 3.0, 2.0)).unwrap();
        assert_eq!(intersections.nearest(&project, crossing), None);
        intersections.refresh(&items[..1]);
        assert_eq!(intersections.nearest(&project, pointer), None);
    }

    #[test]
    fn an_unchanged_scene_continues_the_search_in_bounded_batches() {
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let pointer = project.point(Vec3::ZERO).unwrap();
        let items: Vec<_> = (1..=10)
            .map(|id| {
                let end = Vec3::new(2.0, id as f64 * 0.25, 0.0);
                curve(id, Curve::Line { a: -end, b: end })
            })
            .collect();
        let mut intersections = IntersectionSnaps::default();
        intersections.refresh(&items);
        assert!(intersections.nearest(&project, pointer).unwrap().length() < 1e-12);
        assert!(intersections.pending());
        for _ in 0..20 {
            intersections.refresh(&items);
            intersections.nearest(&project, pointer);
        }
        assert!(!intersections.pending());
    }
}
