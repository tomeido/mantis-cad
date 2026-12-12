use super::clipping::Clipping;
use super::{clip_segment_depth, screen_segment_hit, SceneGeom, SceneItem, ViewportProjection};
use mantis_graph::{
    AlignedDimension, AngularDimension, LeaderAnnotation, NodeId, PlanarText, RadialDimension,
};
use mantis_kernel::Vec3;
use std::collections::BTreeSet;
use std::sync::Arc;

const TEXT_COLOR: egui::Color32 = egui::Color32::from_rgb(236, 240, 245);
const PADDING: egui::Vec2 = egui::vec2(6.0, 4.0);

fn label(
    item: &SceneItem,
    projection: &ViewportProjection,
    painter: &egui::Painter,
) -> Option<(egui::Rect, Arc<egui::Galley>)> {
    let (anchor, text) = match &item.geom {
        SceneGeom::AnnotationDot(dot) => (projection.point(dot.anchor)?, dot.text.to_string()),
        SceneGeom::AlignedDimension(dimension) => {
            let [first, second] = dimension.extension_ends();
            let midpoint = projection.point(first + (second - first) * 0.5)?;
            let offset =
                project_segment(projection, [first, second]).map_or(egui::Vec2::ZERO, |[a, b]| {
                    let normal = (b - a).rot90().normalized();
                    if normal.y > 0.0 {
                        -normal
                    } else {
                        normal
                    }
                });
            (
                midpoint + offset * 16.0,
                format!("{:.3}", dimension.length()),
            )
        }
        SceneGeom::RadialDimension(dimension) => {
            let prefix = if dimension.diameter { "Ø" } else { "R" };
            (
                projection.point(dimension.label)?,
                format!("{prefix}{:.3}", dimension.length()),
            )
        }
        SceneGeom::OrdinateDimension(dimension) => (
            projection.point(dimension.placement)?,
            format!(
                "{} {:.3}",
                dimension.axis_name(),
                dimension.label_coordinate()
            ),
        ),
        SceneGeom::AngularDimension(dimension) => {
            let center = projection.point(dimension.apex)?;
            let anchor = projection.point(dimension.label())?;
            let offset = (anchor - center).normalized() * 16.0;
            (
                anchor + offset,
                format!("{:.3}°", dimension.radians().to_degrees()),
            )
        }
        SceneGeom::LeaderAnnotation(leader) => (
            projection.point(*leader.points().last()?)?,
            leader.text.to_string(),
        ),
        _ => return None,
    };
    if !projection.rect.contains(anchor) {
        return None;
    }
    let font_size = match &item.geom {
        SceneGeom::AnnotationDot(dot) => dot
            .style
            .as_ref()
            .map_or(14.0, |style| f32::from(style.font_height.clamp(8, 96))),
        _ => 14.0,
    };
    let wrap_width = (projection.rect.width() - PADDING.x * 2.0).clamp(1.0, 240.0);
    let text = painter.layout(
        text,
        egui::FontId::proportional(font_size),
        TEXT_COLOR,
        wrap_width,
    );
    let size = text.size() + PADDING * 2.0;
    let center = if let SceneGeom::LeaderAnnotation(leader) = &item.geom {
        let (_, previous) = leader.points().split_last()?;
        let direction = previous
            .last()
            .and_then(|point| projection.point(*point))
            .map_or(1.0, |point| if point.x <= anchor.x { 1.0 } else { -1.0 });
        anchor + egui::vec2(direction * (size.x * 0.5 + 4.0), 0.0)
    } else {
        anchor
    };
    let bounds = egui::Rect::from_center_size(center, size);
    Some((bounds, text))
}

fn project_segment(
    projection: &ViewportProjection,
    [start, end]: [Vec3; 2],
) -> Option<[egui::Pos2; 2]> {
    let [start, end] = clip_segment_depth(start, end, projection.eye, projection.forward)?;
    Some([projection.point(start)?, projection.point(end)?])
}

pub(super) fn paint_ordinate_dimension(
    dimension: mantis_graph::OrdinateDimension,
    projection: &ViewportProjection,
    painter: &egui::Painter,
    color: egui::Color32,
) {
    for segment in dimension.segments() {
        if let Some(points) = project_segment(projection, segment) {
            painter.line_segment(points, egui::Stroke::new(1.0, color));
        }
    }
}

pub(super) fn paint_dimension(
    dimension: AlignedDimension,
    projection: &ViewportProjection,
    painter: &egui::Painter,
    color: egui::Color32,
) {
    paint_strokes(dimension.segments(), projection, painter, color);
    let [first, second] = dimension.extension_ends();
    let (Some(a), Some(b)) = (projection.point(first), projection.point(second)) else {
        return;
    };
    paint_arrow(painter, a, b, color);
    paint_arrow(painter, b, a, color);
}

pub(super) fn paint_radial_dimension(
    dimension: RadialDimension,
    projection: &ViewportProjection,
    painter: &egui::Painter,
    color: egui::Color32,
) {
    let segments = dimension.segments();
    paint_strokes(segments, projection, painter, color);
    let [[start, rim], [_, label]] = segments;
    if let (Some(a), Some(b)) = (projection.point(start), projection.point(rim)) {
        let label = projection
            .point(label)
            .filter(|label| label.distance(b) >= 10.0);
        paint_arrow(painter, b, label.unwrap_or(a), color);
        if dimension.diameter {
            paint_arrow(painter, a, b, color);
        }
    }
}

pub(super) fn paint_angular_dimension(
    dimension: AngularDimension,
    projection: &ViewportProjection,
    painter: &egui::Painter,
    color: egui::Color32,
) {
    paint_strokes(dimension.segments(), projection, painter, color);
    let arc = dimension.arc();
    for [tip, direction] in [[0.0, 0.12], [1.0, 0.88]] {
        let (Some(tip), Some(direction)) = (
            projection.point(arc.point_at(tip)),
            projection.point(arc.point_at(direction)),
        ) else {
            continue;
        };
        paint_arrow(painter, tip, direction, color);
    }
}

const PLANAR_TEXT_FONT_SIZE: f32 = 42.0;

fn planar_text_point(
    text: &PlanarText,
    projection: &ViewportProjection,
    position: egui::Pos2,
    baseline: f32,
) -> Option<egui::Pos2> {
    let em = f64::from(PLANAR_TEXT_FONT_SIZE);
    let screen = projection.point(text.point(
        f64::from(position.x) / em,
        f64::from(position.y - baseline) / em,
    ))?;
    screen.is_finite().then_some(screen)
}

fn planar_text_layout(
    text: &PlanarText,
    projection: &ViewportProjection,
    painter: &egui::Painter,
) -> Option<(Arc<egui::Galley>, [egui::Pos2; 4], f32)> {
    let galley = painter.layout_no_wrap(
        text.text.to_string(),
        egui::FontId::proportional(PLANAR_TEXT_FONT_SIZE),
        TEXT_COLOR,
    );
    let baseline = if text.baseline {
        galley.rows.first()?.glyphs.first()?.pos.y
    } else {
        0.0
    };
    let bounds = galley.mesh_bounds;
    let [Some(a), Some(b), Some(c), Some(d)] = [
        bounds.left_top(),
        bounds.right_top(),
        bounds.right_bottom(),
        bounds.left_bottom(),
    ]
    .map(|local| planar_text_point(text, projection, local, baseline)) else {
        return None;
    };
    let edge = b - a;
    let rise = d - a;
    let area = (edge.x * rise.y - edge.y * rise.x).abs();
    (area > 2.0).then_some((galley, [a, b, c, d], baseline))
}

pub(super) fn paint_planar_text(
    text: &PlanarText,
    projection: &ViewportProjection,
    painter: &egui::Painter,
    color: egui::Color32,
) {
    let Some((galley, quad, baseline)) = planar_text_layout(text, projection, painter) else {
        return;
    };
    if !projection.rect.intersects(egui::Rect::from_points(&quad)) {
        return;
    }
    let [width, height] = painter.ctx().fonts(|fonts| fonts.font_image_size());
    let mut mesh = egui::Mesh::with_texture(egui::TextureId::Managed(0));
    for row in &galley.rows {
        let row_mesh = &row.visuals.mesh;
        let offset = mesh.vertices.len() as u32;
        for vertex in &row_mesh.vertices {
            let Some(pos) = planar_text_point(text, projection, vertex.pos, baseline) else {
                return;
            };
            mesh.vertices.push(egui::epaint::Vertex {
                pos,
                uv: egui::pos2(vertex.uv.x / width as f32, vertex.uv.y / height as f32),
                color,
            });
        }
        mesh.indices
            .extend(row_mesh.indices.iter().map(|&index| index + offset));
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn hit_planar_text(
    text: &PlanarText,
    projection: &ViewportProjection,
    painter: &egui::Painter,
    pointer: egui::Pos2,
) -> bool {
    let Some((_, quad, _)) = planar_text_layout(text, projection, painter) else {
        return false;
    };
    let sides = (0..quad.len()).map(|index| {
        let start = quad[index];
        let direction = (quad[(index + 1) % quad.len()] - start).normalized();
        let delta = pointer - start;
        direction.x * delta.y - direction.y * delta.x
    });
    sides.clone().all(|side| side >= -2.0) || sides.into_iter().all(|side| side <= 2.0)
}

fn paint_leader(
    leader: &LeaderAnnotation,
    projection: &ViewportProjection,
    painter: &egui::Painter,
    color: egui::Color32,
) {
    let points = leader.points();
    paint_strokes(leader.segments(), projection, painter, color);
    if let (Some(tip), Some(next)) = (projection.point(points[0]), projection.point(points[1])) {
        paint_arrow(painter, tip, next, color);
    }
}

fn paint_strokes(
    segments: impl IntoIterator<Item = [Vec3; 2]>,
    projection: &ViewportProjection,
    painter: &egui::Painter,
    color: egui::Color32,
) {
    let stroke = egui::Stroke::new(1.25, color);
    for line in segments {
        if let Some(screen) = project_segment(projection, line) {
            painter.line_segment(screen, stroke);
        }
    }
}

fn paint_arrow(painter: &egui::Painter, tip: egui::Pos2, other: egui::Pos2, color: egui::Color32) {
    let distance = tip.distance(other);
    if distance < 10.0 {
        return;
    }
    let direction = (other - tip) / distance;
    let size = (distance * 0.24).min(8.0);
    let base = tip + direction * size;
    let wing = direction.rot90() * (size * 0.38);
    painter.add(egui::Shape::convex_polygon(
        vec![tip, base + wing, base - wing],
        color,
        egui::Stroke::NONE,
    ));
}

fn annotation_on_visible_side(item: &SceneItem, clipping: &Clipping) -> bool {
    clipping.planes.is_empty()
        || match item.geom {
            SceneGeom::Mesh(_) | SceneGeom::Curve(_) | SceneGeom::Point(_) => false,
            _ => clipping.allows(item.geom.bounds().center()),
        }
}

pub(super) fn pick(
    items: &[SceneItem],
    projection: &ViewportProjection,
    painter: &egui::Painter,
    pointer: egui::Pos2,
    clipping: &Clipping,
) -> Option<NodeId> {
    if !projection.rect.contains(pointer) {
        return None;
    }
    items
        .iter()
        .rev()
        .filter(|item| !item.locked && annotation_on_visible_side(item, clipping))
        .find_map(|item| {
            if label(item, projection, painter).is_some_and(|(bounds, _)| bounds.contains(pointer))
            {
                return Some(item.node);
            }
            let hit =
                |[a, b]: [Vec3; 2]| screen_segment_hit(projection, pointer, a, b, 5.0).is_some();
            let picked = match item.geom {
                SceneGeom::AlignedDimension(dimension) => dimension.segments().into_iter().any(hit),
                SceneGeom::RadialDimension(dimension) => dimension.segments().into_iter().any(hit),
                SceneGeom::AngularDimension(dimension) => dimension.segments().any(hit),
                SceneGeom::OrdinateDimension(dimension) => dimension.segments().any(hit),
                SceneGeom::LeaderAnnotation(ref leader) => leader.segments().any(hit),
                SceneGeom::PlanarText(ref text) => {
                    hit_planar_text(text, projection, painter, pointer)
                }
                _ => false,
            };
            picked.then_some(item.node)
        })
}

pub(super) fn paint(
    items: &[SceneItem],
    projection: &ViewportProjection,
    painter: &egui::Painter,
    selection: &BTreeSet<NodeId>,
    clipping: &Clipping,
) {
    for item in items
        .iter()
        .filter(|item| annotation_on_visible_side(item, clipping))
    {
        let border = if !item.locked && selection.contains(&item.node) {
            egui::Color32::from_rgb(232, 150, 60)
        } else if matches!(
            item.geom,
            SceneGeom::AlignedDimension(_)
                | SceneGeom::RadialDimension(_)
                | SceneGeom::AngularDimension(_)
                | SceneGeom::OrdinateDimension(_)
        ) {
            egui::Color32::from_rgb(174, 205, 255)
        } else {
            egui::Color32::from_rgb(110, 124, 141)
        };
        match item.geom {
            SceneGeom::AlignedDimension(dimension) => {
                paint_dimension(dimension, projection, painter, border)
            }
            SceneGeom::RadialDimension(dimension) => {
                paint_radial_dimension(dimension, projection, painter, border)
            }
            SceneGeom::OrdinateDimension(dimension) => {
                paint_ordinate_dimension(dimension, projection, painter, border)
            }
            SceneGeom::AngularDimension(dimension) => {
                paint_angular_dimension(dimension, projection, painter, border)
            }
            SceneGeom::LeaderAnnotation(ref leader) => {
                paint_leader(leader, projection, painter, border)
            }
            SceneGeom::PlanarText(ref text) => {
                let color = if !item.locked && selection.contains(&item.node) {
                    border
                } else {
                    TEXT_COLOR
                };
                paint_planar_text(text, projection, painter, color);
            }
            _ => {}
        }
        let Some((bounds, text)) = label(item, projection, painter) else {
            continue;
        };
        painter.rect_filled(bounds, 5.0, egui::Color32::from_rgb(33, 41, 52));
        painter.rect_stroke(
            bounds,
            5.0,
            egui::Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );
        painter.galley(bounds.min + PADDING, text, TEXT_COLOR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::{Camera, CameraView};
    use mantis_graph::AnnotationDot;
    use mantis_kernel::Vec3;

    #[test]
    fn dot_pick_uses_the_visible_label_at_different_zoom_levels() {
        let mut item = SceneItem {
            node: NodeId(1),
            geom: SceneGeom::AnnotationDot(
                AnnotationDot::new(Vec3::ZERO, "Review the edge").unwrap(),
            ),
            locked: false,
        };
        let mut camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let context = egui::Context::default();
        let _ = context.run(egui::RawInput::default(), |context| {
            let painter = context.layer_painter(egui::LayerId::background());
            let initial = ViewportProjection::new(&camera, rect);
            let (bounds, _) = label(&item, &initial, &painter).unwrap();
            assert_eq!(bounds.center(), rect.center());
            let edge = egui::pos2(bounds.right() - 1.0, bounds.center().y);
            assert!(edge.distance(bounds.center()) > 7.0);
            assert_eq!(
                pick(
                    std::slice::from_ref(&item),
                    &initial,
                    &painter,
                    edge,
                    &Clipping::default()
                ),
                Some(item.node)
            );
            camera.dolly(300.0);
            let zoomed = ViewportProjection::new(&camera, rect);
            assert_eq!(
                label(&item, &zoomed, &painter).unwrap().0.size(),
                bounds.size()
            );
            item.locked = true;
            assert_eq!(
                pick(
                    std::slice::from_ref(&item),
                    &zoomed,
                    &painter,
                    edge,
                    &Clipping::default()
                ),
                None
            );
        });
    }

    #[test]
    fn baseline_text_places_the_font_baseline_on_the_model_anchor() {
        let text = PlanarText::new(Vec3::ZERO, Vec3::X * 3.0, Vec3::Y * 2.0, "Hgp")
            .unwrap()
            .with_baseline(true)
            .unwrap();
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let projection = ViewportProjection::new(&camera, rect);
        let context = egui::Context::default();
        let _ = context.run(egui::RawInput::default(), |context| {
            let painter = context.layer_painter(egui::LayerId::background());
            let (layout, quad, baseline) =
                planar_text_layout(&text, &projection, &painter).unwrap();
            let glyph = &layout.rows[0].glyphs[0];
            let anchor = projection.point(text.origin).unwrap();
            assert!(baseline > 0.0);
            assert_eq!(
                planar_text_point(&text, &projection, glyph.pos, baseline),
                Some(anchor)
            );
            assert!(quad[0].y < anchor.y && quad[2].y > anchor.y);
        });
    }

    #[test]
    fn planar_text_projects_its_glyphs_and_picks_the_rotated_label() {
        let text = PlanarText::new(Vec3::ZERO, Vec3::Y * 2.0, -Vec3::X * 2.0, "Review").unwrap();
        let mut camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let context = egui::Context::default();
        let output = context.run(egui::RawInput::default(), |context| {
            let painter = context.layer_painter(egui::LayerId::background());
            let projection = ViewportProjection::new(&camera, rect);
            let (_, quad, _) = planar_text_layout(&text, &projection, &painter).unwrap();
            assert!((quad[1].x - quad[0].x).abs() < 1e-4);
            assert!(quad[1].y < quad[0].y);
            assert!(hit_planar_text(
                &text,
                &projection,
                &painter,
                quad[0].lerp(quad[2], 0.5)
            ));
            assert!(!hit_planar_text(
                &text,
                &projection,
                &painter,
                quad[0] - egui::vec2(25.0, 0.0)
            ));
            camera.dolly(300.0);
            let zoomed = ViewportProjection::new(&camera, rect);
            let (_, zoomed_quad, _) = planar_text_layout(&text, &zoomed, &painter).unwrap();
            assert!(zoomed_quad[0].distance(zoomed_quad[1]) > quad[0].distance(quad[1]));
            paint_planar_text(&text, &projection, &painter, TEXT_COLOR);
        });
        let mut meshes = output.shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Mesh(mesh) => Some(mesh),
            _ => None,
        });
        let mesh = meshes.next().expect("projected textured glyphs");
        assert!(mesh.indices.len() >= 6);
        assert!(mesh.vertices.iter().all(|vertex| {
            (0.0..=1.0).contains(&vertex.uv.x) && (0.0..=1.0).contains(&vertex.uv.y)
        }));
    }

    #[test]
    fn aligned_dimension_picks_extension_and_dimension_lines() {
        let dimension = AlignedDimension::new(Vec3::ZERO, Vec3::X * 4.0, Vec3::Y * 2.0).unwrap();
        let item = SceneItem {
            node: NodeId(2),
            geom: SceneGeom::AlignedDimension(dimension),
            locked: false,
        };
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let projection = ViewportProjection::new(&camera, rect);
        let context = egui::Context::default();
        let _ = context.run(egui::RawInput::default(), |context| {
            let painter = context.layer_painter(egui::LayerId::background());
            for point in [Vec3::Y, Vec3::new(2.0, 2.0, 0.0)] {
                let screen = projection.point(point).unwrap();
                assert_eq!(
                    pick(
                        std::slice::from_ref(&item),
                        &projection,
                        &painter,
                        screen,
                        &Clipping::default()
                    ),
                    Some(item.node)
                );
            }
            let screen = projection.point(Vec3::new(2.0, 1.0, 0.0)).unwrap();
            assert_eq!(
                pick(
                    std::slice::from_ref(&item),
                    &projection,
                    &painter,
                    screen,
                    &Clipping::default()
                ),
                None
            );
        });
    }
}
