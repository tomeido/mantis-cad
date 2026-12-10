use super::{SceneGeom, ViewportPanel};
use crate::state::Document;
use mantis_graph::{GraphOp, NodeId};
use mantis_kernel::{Curve, Mesh, NurbsCurve, Plane, Vec3};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

type Fingerprint = [u8; 32];
type PointKey = [u64; 3];

fn float_key(value: f64) -> u64 {
    if value == 0.0 {
        0
    } else {
        value.to_bits()
    }
}

fn point_key(point: Vec3) -> Option<PointKey> {
    point
        .is_finite()
        .then(|| [point.x, point.y, point.z].map(float_key))
}

fn add_point(hash: &mut Sha256, point: PointKey) {
    for coordinate in point {
        hash.update(coordinate.to_le_bytes());
    }
}

fn edge_signature(a: Vec3, b: Vec3, pieces: &mut Vec<Fingerprint>) -> Option<()> {
    let mut points = [point_key(a)?, point_key(b)?];
    if points[0] != points[1] {
        points.sort_unstable();
        let mut hash = Sha256::new_with_prefix(b"edge");
        for point in points {
            add_point(&mut hash, point);
        }
        pieces.push(hash.finalize().into());
    }
    Some(())
}

fn add_circle(hash: &mut Sha256, plane: Plane, radius: f64) -> Option<()> {
    let normal = plane.normal();
    if !radius.is_finite() || radius <= 0.0 || normal == Vec3::ZERO {
        return None;
    }
    add_point(hash, point_key(plane.origin)?);
    add_point(hash, point_key(normal)?.min(point_key(-normal)?));
    hash.update(float_key(radius).to_le_bytes());
    Some(())
}

fn nurbs_signature(curve: &NurbsCurve) -> Option<Fingerprint> {
    let mut hash = Sha256::new_with_prefix(b"nurbs");
    hash.update((curve.degree as u64).to_le_bytes());
    hash.update((curve.control_points.len() as u64).to_le_bytes());
    for point in &curve.control_points {
        add_point(&mut hash, point_key(*point)?);
    }
    for values in [&curve.weights, &curve.knots] {
        hash.update((values.len() as u64).to_le_bytes());
        for &value in values {
            if !value.is_finite() {
                return None;
            }
            hash.update(float_key(value).to_le_bytes());
        }
    }
    Some(hash.finalize().into())
}

fn curve_pieces(curve: &Curve, pieces: &mut Vec<Fingerprint>, depth: usize) -> Option<()> {
    match curve {
        Curve::Line { a, b } => edge_signature(*a, *b, pieces)?,
        Curve::Polyline { points, closed } => {
            for pair in points.windows(2) {
                edge_signature(pair[0], pair[1], pieces)?;
            }
            if *closed {
                edge_signature(*points.last()?, *points.first()?, pieces)?;
            }
        }
        Curve::Circle { plane, radius } => {
            let mut hash = Sha256::new_with_prefix(b"circle");
            add_circle(&mut hash, *plane, *radius)?;
            pieces.push(hash.finalize().into());
        }
        Curve::Arc {
            plane,
            radius,
            start_angle,
            end_angle,
        } => {
            let mut hash = Sha256::new_with_prefix(b"arc");
            add_circle(&mut hash, *plane, *radius)?;
            let point =
                |angle: f64| point_key(plane.point_at(radius * angle.cos(), radius * angle.sin()));
            let mut ends = [point(*start_angle)?, point(*end_angle)?];
            ends.sort_unstable();
            for end in ends {
                add_point(&mut hash, end);
            }
            add_point(&mut hash, point((start_angle + end_angle) * 0.5)?);
            pieces.push(hash.finalize().into());
        }
        Curve::Nurbs(_) => {
            let reversed = curve.reversed().ok()?;
            let Curve::Nurbs(forward) = reversed.reversed().ok()? else {
                return None;
            };
            let Curve::Nurbs(backward) = reversed else {
                return None;
            };
            // Round-trip the forward knots through the same reflection used by Reverse.
            pieces.push(nurbs_signature(&forward)?.min(nurbs_signature(&backward)?));
        }
        Curve::PolyCurve(poly) => {
            if depth >= 8 {
                return None;
            }
            for segment in poly.segments() {
                curve_pieces(segment, pieces, depth + 1)?;
            }
        }
    }
    Some(())
}

fn mesh_signature(mesh: &Mesh) -> Option<Fingerprint> {
    if mesh.indices.is_empty() {
        return None;
    }
    let mut faces = Vec::with_capacity(mesh.indices.len());
    for &[a, b, c] in &mesh.indices {
        let point = |id| point_key(*mesh.positions.get(id as usize)?);
        let mut face = [point(a)?, point(b)?, point(c)?];
        face.sort_unstable();
        faces.push(face);
    }
    faces.sort_unstable();
    let mut hash = Sha256::new_with_prefix(b"mesh");
    for face in faces {
        for point in face {
            add_point(&mut hash, point);
        }
    }
    Some(hash.finalize().into())
}

fn geometry_signature(geom: &SceneGeom) -> Option<Fingerprint> {
    match geom {
        SceneGeom::Point(point) => {
            let mut hash = Sha256::new_with_prefix(b"point");
            add_point(&mut hash, point_key(*point)?);
            Some(hash.finalize().into())
        }
        SceneGeom::AnnotationDot(dot) => {
            let mut hash = Sha256::new_with_prefix(b"annotation dot");
            add_point(&mut hash, point_key(dot.anchor)?);
            if let Some(style) = &dot.style {
                hash.update(style.font_height.to_le_bytes());
                hash.update((style.font_face.len() as u64).to_le_bytes());
                hash.update(style.font_face.as_bytes());
                hash.update((style.secondary_text.len() as u64).to_le_bytes());
                hash.update(style.secondary_text.as_bytes());
            }
            hash.update(dot.text.as_bytes());
            Some(hash.finalize().into())
        }
        SceneGeom::AlignedDimension(dimension) => {
            let [first, second] = dimension.extension_ends();
            let mut ends = [
                [point_key(dimension.start)?, point_key(first)?],
                [point_key(dimension.end)?, point_key(second)?],
            ];
            ends.sort_unstable();
            let mut hash = Sha256::new_with_prefix(b"aligned dimension");
            for end in ends.into_iter().flatten() {
                add_point(&mut hash, end);
            }
            Some(hash.finalize().into())
        }
        SceneGeom::RadialDimension(dimension) => {
            let mut hash = Sha256::new_with_prefix(b"radial dimension");
            for point in [dimension.center, dimension.rim, dimension.label] {
                add_point(&mut hash, point_key(point)?);
            }
            hash.update([u8::from(dimension.diameter)]);
            Some(hash.finalize().into())
        }
        SceneGeom::OrdinateDimension(dimension) => {
            let mut hash = Sha256::new_with_prefix(b"ordinate dimension");
            hash.update(dimension.axis_name().as_bytes());
            for point in [
                dimension.plane.origin,
                dimension.plane.x_axis,
                dimension.plane.y_axis,
                dimension.feature,
                dimension.placement,
            ] {
                add_point(&mut hash, point_key(point)?);
            }
            Some(hash.finalize().into())
        }
        SceneGeom::AngularDimension(dimension) => {
            let mut hash = Sha256::new_with_prefix(b"angular dimension");
            let mut pieces = Vec::new();
            curve_pieces(&dimension.arc(), &mut pieces, 0)?;
            for [a, b] in dimension.extensions() {
                edge_signature(a, b, &mut pieces)?;
            }
            pieces.sort_unstable();
            for piece in pieces {
                hash.update(piece);
            }
            Some(hash.finalize().into())
        }
        SceneGeom::PlanarText(text) => {
            let mut hash = if text.baseline {
                Sha256::new_with_prefix(b"baseline text annotation")
            } else {
                Sha256::new_with_prefix(b"planar text annotation")
            };
            for vector in [text.origin, text.right, text.up] {
                add_point(&mut hash, point_key(vector)?);
            }
            hash.update(text.text.as_bytes());
            Some(hash.finalize().into())
        }
        SceneGeom::LeaderAnnotation(leader) => {
            let mut hash = Sha256::new_with_prefix(b"annotation leader");
            hash.update((leader.points().len() as u64).to_le_bytes());
            for &point in leader.points() {
                add_point(&mut hash, point_key(point)?);
            }
            hash.update(leader.text.as_bytes());
            Some(hash.finalize().into())
        }
        SceneGeom::Curve(curve) => {
            let mut pieces = Vec::new();
            curve_pieces(curve, &mut pieces, 0)?;
            if pieces.is_empty() {
                return None;
            }
            pieces.sort_unstable();
            let mut hash = Sha256::new_with_prefix(b"curve");
            for piece in pieces {
                hash.update(piece);
            }
            Some(hash.finalize().into())
        }
        SceneGeom::Mesh(mesh) => mesh_signature(mesh),
    }
}

impl ViewportPanel {
    pub(crate) fn select_duplicate_objects(
        &self,
        doc: &Document,
        include_original: bool,
    ) -> BTreeSet<NodeId> {
        let mut objects = BTreeMap::new();
        for item in &self.scene {
            let (_, signatures) = objects
                .entry(item.node)
                .or_insert_with(|| (item.locked, Some(Vec::new())));
            if let Some(pieces) = signatures {
                match geometry_signature(&item.geom) {
                    Some(signature) => pieces.push(signature),
                    None => *signatures = None,
                }
            }
        }

        // A node can preview several objects. Its entire visible output must match.
        let mut groups = BTreeMap::<Vec<Fingerprint>, Vec<(NodeId, bool)>>::new();
        for (node, (locked, signatures)) in objects {
            if let Some(mut signatures) = signatures {
                signatures.sort_unstable();
                groups.entry(signatures).or_default().push((node, locked));
            }
        }
        let mut groups = groups
            .into_values()
            .filter(|group| group.len() > 1)
            .peekable();
        if groups.peek().is_none() {
            return BTreeSet::new();
        }
        let creation_order = (!include_original).then(|| {
            doc.chain
                .blocks
                .iter()
                .take(doc.viewed_block() + 1)
                .flat_map(|block| &block.ops)
                .chain(doc.pending.iter().filter(|_| doc.editable()))
                .enumerate()
                .filter_map(|(order, op)| match op {
                    GraphOp::AddNode { id, .. } => Some((*id, order)),
                    _ => None,
                })
                .collect::<BTreeMap<_, _>>()
        });
        let mut duplicates = BTreeSet::new();
        for group in groups {
            let original = creation_order.as_ref().and_then(|order| {
                group
                    .iter()
                    .map(|&(node, _)| node)
                    .min_by_key(|node| (order.get(node).copied().unwrap_or(usize::MAX), *node))
            });
            duplicates.extend(
                group.into_iter().filter_map(|(node, locked)| {
                    (!locked && Some(node) != original).then_some(node)
                }),
            );
        }
        duplicates
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::SceneItem;
    use mantis_chain::Identity;
    use std::sync::Arc;

    #[test]
    fn curve_signatures_preserve_location_and_ignore_direction() {
        let geom = |curve| SceneGeom::Curve(Arc::new(curve));
        let forward = geom(Curve::Line {
            a: Vec3::ZERO,
            b: Vec3::X,
        });
        let reverse = geom(Curve::Line {
            a: Vec3::X,
            b: Vec3::new(0.0, -0.0, 0.0),
        });
        assert_eq!(geometry_signature(&forward), geometry_signature(&reverse));

        let points = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec3::Z,
            Vec3::new(2.0, 2.0, 2.0),
        ];
        let spline = Curve::Nurbs(NurbsCurve::from_points(&points, 2, false).unwrap());
        let spline_key = geometry_signature(&geom(spline.clone())).unwrap();
        assert_eq!(
            Some(spline_key),
            geometry_signature(&geom(spline.reversed().unwrap())),
        );
        assert_ne!(
            geometry_signature(&forward),
            geometry_signature(&geom(Curve::Line {
                a: Vec3::Y,
                b: Vec3::X + Vec3::Y
            }))
        );
    }

    #[test]
    fn mesh_signatures_use_world_triangles_instead_of_buffer_order() {
        let original = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        let mut reordered = original.clone();
        reordered.positions.reverse();
        let last = reordered.positions.len() as u32 - 1;
        for face in &mut reordered.indices {
            *face = face.map(|index| last - index);
            face.swap(0, 1);
        }
        reordered.indices.reverse();
        assert_eq!(mesh_signature(&original), mesh_signature(&reordered));
        reordered.positions[0].x += 0.01;
        assert_ne!(mesh_signature(&original), mesh_signature(&reordered));
    }

    #[test]
    fn duplicate_selection_keeps_the_first_object_and_requires_the_whole_node() {
        let mut doc = Document::new(Identity::generate("duplicate selection test"));
        let original = NodeId(90);
        let copy = NodeId(5);
        let mixed = NodeId(6);
        let locked = NodeId(7);
        for id in [original, copy, mixed, locked] {
            doc.apply_op(GraphOp::AddNode {
                id,
                type_name: "point_xyz".into(),
                pos: (0.0, 0.0),
            })
            .unwrap();
        }
        let mut viewport = ViewportPanel::new();
        viewport.scene = [
            (original, Vec3::ZERO, false),
            (copy, Vec3::ZERO, false),
            (mixed, Vec3::ZERO, false),
            (mixed, Vec3::Y, false),
            (locked, Vec3::ZERO, true),
        ]
        .into_iter()
        .map(|(node, point, locked)| SceneItem {
            node,
            geom: SceneGeom::Point(point),
            locked,
        })
        .collect();
        assert_eq!(
            viewport.select_duplicate_objects(&doc, false),
            BTreeSet::from([copy])
        );
        assert_eq!(
            viewport.select_duplicate_objects(&doc, true),
            BTreeSet::from([original, copy])
        );
    }
}
