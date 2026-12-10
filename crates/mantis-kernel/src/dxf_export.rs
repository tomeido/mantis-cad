//! ASCII DXF export for model-space geometry.

#[path = "dxf_export/dimension.rs"]
mod dimension;
use dimension::{BlockRecord, DimensionPicture};

use super::{
    object_plane, DxfEntity, DxfGeometry, DxfLayerStyle, DxfLeader, DxfText, HATCH_LOOP_EXTERNAL,
    HATCH_LOOP_OUTERMOST, HATCH_LOOP_POLYLINE, MAX_DXF_BYTES, MAX_ENTITIES,
};
use crate::{ops, solid, Curve, Mesh, Vec3};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;
use std::fmt::{Display, Write as _};

/// A planar mesh with a closed perimeter can be represented as a solid hatch.
pub fn can_export_solid_hatch(mesh: &Mesh) -> bool {
    solid_hatch_regions(mesh).is_ok()
}

struct SolidHatchRegion {
    normal: Vec3,
    elevation: f64,
    outer: usize,
    rings: Vec<Vec<[f64; 2]>>,
}

fn solid_hatch_regions(mesh: &Mesh) -> Result<Vec<SolidHatchRegion>, String> {
    if mesh.indices.is_empty() || !ops::points_are_planar(&mesh.positions) {
        return Err("DXF solid hatch export needs a planar mesh.".into());
    }
    let topology = solid::check_mesh_topology(mesh, 1e-7)?;
    if topology.boundary_edges == 0 || topology.has_integrity_issues() {
        return Err("DXF solid hatch export needs valid faces with a closed perimeter.".into());
    }
    let parts = solid::split_disjoint_mesh(mesh, 1e-7)?;
    if parts.is_empty() || parts.len() > MAX_ENTITIES {
        return Err("DXF solid hatch has an unsupported number of filled regions.".into());
    }
    parts.iter().map(solid_hatch_region).collect()
}

fn solid_hatch_region(part: &Mesh) -> Result<SolidHatchRegion, String> {
    let boundaries = solid::mesh_border(part, 1e-7)?;
    let filled_area: f64 = ops::planar_hatch_solid(&boundaries, 3)?
        .iter()
        .map(Mesh::area)
        .sum();
    let mesh_area = part.area();
    if !mesh_area.is_finite() || (filled_area - mesh_area).abs() > filled_area * 1e-8 {
        return Err("DXF hatch boundaries do not enclose the mesh's planar faces.".into());
    }
    let areas = boundaries
        .iter()
        .map(|curve| curve.area_properties().map(|(area, _)| area))
        .collect::<Result<Vec<_>, _>>()?;
    let outer = areas
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(index, _)| index)
        .ok_or("DXF solid hatch needs a closed boundary.")?;
    let triangle = part
        .indices
        .first()
        .ok_or("DXF hatch has no planar faces.")?;
    let [a, b, c] = triangle.map(|id| part.positions[id as usize]);
    let plane = object_plane((b - a).cross(c - a))?;
    let normal = plane.normal();
    let elevation = a.dot(normal);
    let rings = boundaries
        .into_iter()
        .map(|boundary| {
            let Curve::Polyline {
                points,
                closed: true,
            } = boundary
            else {
                return Err("DXF hatch export needs closed polygon boundaries.".into());
            };
            points
                .into_iter()
                .map(|point| {
                    let x = point.dot(plane.x_axis);
                    let y = point.dot(plane.y_axis);
                    if x.abs() <= 1e12 && y.abs() <= 1e12 {
                        Ok([x, y])
                    } else {
                        Err("DXF hatch boundary exceeds the supported coordinate range.".into())
                    }
                })
                .collect::<Result<Vec<[f64; 2]>, String>>()
        })
        .collect::<Result<Vec<_>, _>>()?;
    if elevation.abs() > 1e12 {
        return Err("DXF hatch elevation exceeds the supported coordinate range.".into());
    }
    Ok(SolidHatchRegion {
        normal,
        elevation,
        outer,
        rings,
    })
}

/// Write model-space drawing geometry and annotations in millimeters.
pub fn write_ascii(entities: &[DxfEntity]) -> Result<String, String> {
    write_ascii_with_layer_styles(entities, &BTreeMap::new())
}

/// Write DXF with layer styles keyed by lowercase source layer name.
pub fn write_ascii_with_layer_styles(
    entities: &[DxfEntity],
    layer_styles: &BTreeMap<String, DxfLayerStyle>,
) -> Result<String, String> {
    if entities.is_empty() || entities.len() > MAX_ENTITIES {
        return Err("DXF export needs between 1 and 10,000 drawing objects.".into());
    }
    let layers = layer_names(entities);
    let exported_styles: BTreeMap<_, _> = layers
        .iter()
        .filter_map(|(source, target)| {
            let key = if target == "0" {
                "0".into()
            } else {
                source.to_lowercase()
            };
            layer_styles.get(&key).map(|style| (target.as_str(), style))
        })
        .collect();
    let dimensions = entities
        .iter()
        .filter_map(|entity| match &entity.geometry {
            DxfGeometry::LinearDimension(dimension) => Some(DimensionPicture::Linear(dimension)),
            DxfGeometry::RadialDimension(dimension) => Some(DimensionPicture::Radial(dimension)),
            DxfGeometry::AngularDimension(dimension) => Some(DimensionPicture::Angular(dimension)),
            DxfGeometry::OrdinateDimension(dimension) => {
                Some(DimensionPicture::Ordinate(dimension))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let mut writer = Writer {
        text: String::new(),
        handle: 0x10000,
        owner: None,
    };
    writer.group(0, "SECTION");
    writer.group(2, "HEADER");
    writer.group(9, "$ACADVER");
    writer.group(1, "AC1021");
    writer.group(9, "$INSUNITS");
    writer.group(70, 4);
    writer.group(0, "ENDSEC");
    writer.group(0, "SECTION");
    writer.group(2, "TABLES");
    writer.group(0, "TABLE");
    writer.group(2, "LAYER");
    writer.group(5, "10");
    writer.group(100, "AcDbSymbolTable");
    let unique = layers
        .values()
        .map(String::as_str)
        .chain(["0"])
        .collect::<BTreeSet<_>>();
    writer.group(70, unique.len());
    for (i, layer) in unique.into_iter().enumerate() {
        let style = exported_styles.get(layer);
        writer.group(0, "LAYER");
        writer.group(5, format_args!("{:X}", 0x11 + i));
        writer.group(330, "10");
        writer.group(100, "AcDbSymbolTableRecord");
        writer.group(100, "AcDbLayerTableRecord");
        writer.group(2, layer);
        writer.group(70, 0);
        writer.group(
            62,
            if style.is_none_or(|style| style.visible) {
                7
            } else {
                -7
            },
        );
        if let Some([r, g, b]) = style.and_then(|style| style.color) {
            writer.group(420, u32::from_be_bytes([0, r, g, b]));
        }
        writer.group(6, "Continuous");
    }
    writer.group(0, "ENDTAB");
    let mut blocks = Vec::new();
    if !dimensions.is_empty() {
        blocks.push(BlockRecord::new(&mut writer, "*Model_Space"));
        blocks.push(BlockRecord::new(&mut writer, "*Paper_Space"));
        for i in 1..=dimensions.len() {
            blocks.push(BlockRecord::new(&mut writer, format!("*D{i}")));
        }
        writer.block_record_table(&blocks);
    }
    writer.group(0, "ENDSEC");
    if !blocks.is_empty() {
        writer.write_blocks(&blocks, &dimensions)?;
    }
    writer.group(0, "SECTION");
    writer.group(2, "ENTITIES");
    let mut dimension_block = 2;
    for entity in entities {
        let layer = &layers[&entity.layer];
        match &entity.geometry {
            DxfGeometry::Point(point) => {
                writer.entity("POINT", layer, "AcDbPoint");
                writer.point(10, *point)?;
            }
            DxfGeometry::Curve(curve) => writer.curve(layer, curve)?,
            DxfGeometry::PatternHatch(marks) => {
                for mark in marks {
                    match mark {
                        super::DxfHatchMark::Stroke(line) => writer.curve(layer, line)?,
                        super::DxfHatchMark::Dot(point) => {
                            writer.entity("POINT", layer, "AcDbPoint");
                            writer.point(10, *point)?;
                        }
                    }
                }
            }
            DxfGeometry::MultilineText(text) => writer.multiline_text(layer, text, 1)?,
            DxfGeometry::Leader(leader) => writer.leader(layer, leader)?,
            DxfGeometry::SolidHatch(meshes) => {
                for mesh in meshes {
                    writer.solid_hatch(layer, mesh)?;
                }
            }
            DxfGeometry::SingleLineText(text) => writer.single_line_text(layer, text)?,
            DxfGeometry::LinearDimension(dimension) => {
                writer.linear_dimension(layer, dimension, &blocks[dimension_block])?;
                dimension_block += 1;
            }
            DxfGeometry::RadialDimension(dimension) => {
                writer.radial_dimension(layer, dimension, &blocks[dimension_block])?;
                dimension_block += 1;
            }
            DxfGeometry::AngularDimension(dimension) => {
                writer.angular_dimension(layer, dimension, &blocks[dimension_block])?;
                dimension_block += 1;
            }
            DxfGeometry::OrdinateDimension(dimension) => {
                writer.ordinate_dimension(layer, dimension, &blocks[dimension_block])?;
                dimension_block += 1;
            }
        }
        if writer.text.len() > MAX_DXF_BYTES {
            return Err("DXF file exceeds 32 MiB.".into());
        }
    }
    writer.group(0, "ENDSEC");
    writer.group(0, "EOF");
    Ok(writer.text)
}

fn layer_names(entities: &[DxfEntity]) -> BTreeMap<String, String> {
    let mut used = BTreeSet::from(["0".to_string()]);
    let mut result = BTreeMap::new();
    for entity in entities {
        result.entry(entity.layer.clone()).or_insert_with(|| {
            let source = entity.layer.trim();
            if source.is_empty() || source == "0" {
                return "0".into();
            }
            let base: String = source
                .chars()
                .map(|ch| {
                    if ch.is_control() || "<>/\\\":;?*|=,`".contains(ch) {
                        '_'
                    } else {
                        ch
                    }
                })
                .take(70)
                .collect();
            let mut name = base.clone();
            let mut suffix = 2;
            while !used.insert(name.to_lowercase()) {
                name = format!("{base}_{suffix}");
                suffix += 1;
            }
            name
        });
    }
    result
}

struct Writer {
    text: String,
    handle: usize,
    owner: Option<usize>,
}

impl Writer {
    fn group(&mut self, code: u16, value: impl Display) {
        writeln!(self.text, "{code}\n{value}").unwrap();
    }

    fn point(&mut self, code: u16, point: Vec3) -> Result<(), String> {
        if ![point.x, point.y, point.z]
            .into_iter()
            .all(|value| value.abs() <= 1e12)
        {
            return Err("An exported DXF point exceeds the supported coordinate range.".into());
        }
        self.group(code, point.x);
        self.group(code + 10, point.y);
        self.group(code + 20, point.z);
        Ok(())
    }

    fn take_handle(&mut self) -> usize {
        let handle = self.handle;
        self.handle += 1;
        handle
    }

    fn entity(&mut self, kind: &str, layer: &str, subclass: &str) {
        self.group(0, kind);
        let handle = self.take_handle();
        self.group(5, format_args!("{handle:X}"));
        if let Some(owner) = self.owner {
            self.group(330, format_args!("{owner:X}"));
        }
        self.group(100, "AcDbEntity");
        self.group(8, layer);
        self.group(100, subclass);
    }

    fn solid_hatch(&mut self, layer: &str, mesh: &Mesh) -> Result<(), String> {
        for region in solid_hatch_regions(mesh)? {
            self.entity("HATCH", layer, "AcDbHatch");
            self.point(10, Vec3::new(0.0, 0.0, region.elevation))?;
            self.point(210, region.normal)?;
            self.group(2, "SOLID");
            self.group(70, 1);
            self.group(71, 0);
            self.group(91, region.rings.len());
            for (index, ring) in region.rings.iter().enumerate() {
                let flags = if index == region.outer {
                    HATCH_LOOP_EXTERNAL
                } else {
                    HATCH_LOOP_OUTERMOST
                };
                self.group(92, flags | HATCH_LOOP_POLYLINE);
                self.group(72, 0);
                self.group(73, 1);
                self.group(93, ring.len());
                for [x, y] in ring {
                    self.group(10, x);
                    self.group(20, y);
                }
                self.group(97, 0);
            }
            self.group(75, 0);
            self.group(76, 1);
            self.group(98, 0);
        }
        Ok(())
    }

    fn single_line_text(&mut self, layer: &str, annotation: &DxfText) -> Result<(), String> {
        if !annotation.can_export_single_line() {
            return Err(
                "DXF single-line text needs perpendicular axes and one line of content.".into(),
            );
        }
        let direction = annotation.right.normalized();
        let normal = direction.cross(annotation.up.normalized());
        let ocs = object_plane(normal)?;
        let origin = annotation.origin;
        let ocs_point = Vec3::new(
            origin.dot(ocs.x_axis),
            origin.dot(ocs.y_axis),
            origin.dot(normal),
        );
        let angle = direction
            .dot(ocs.y_axis)
            .atan2(direction.dot(ocs.x_axis))
            .to_degrees();
        let mut encoded = String::new();
        for ch in annotation.text.chars() {
            match ch {
                '%' => encoded.push_str("\\U+0025"),
                '\\' => encoded.push_str("\\U+005C"),
                plain => encoded.push(plain),
            }
        }
        self.entity("TEXT", layer, "AcDbText");
        self.point(10, ocs_point)?;
        self.group(40, annotation.up.length());
        self.group(41, annotation.right.length() / annotation.up.length());
        self.group(50, angle);
        self.group(1, encoded);
        self.point(210, normal)?;
        self.group(100, "AcDbText");
        self.group(73, 0);
        Ok(())
    }

    fn leader(&mut self, layer: &str, leader: &DxfLeader) -> Result<(), String> {
        if !leader.valid_annotation() {
            return Err("A DXF leader needs distinct vertices and one line of plain text.".into());
        }
        let last = leader.points[leader.points.len() - 1];
        let previous = leader.points[leader.points.len() - 2];
        let height = (last.distance(previous) * 0.15).clamp(1e-8, 5.0);
        let extends_right = last.x >= previous.x;
        let gap = Vec3::X * height * if extends_right { 0.3 } else { -0.3 };
        let text = DxfText {
            origin: last + gap,
            right: Vec3::X * height,
            up: Vec3::Y * height,
            text: leader.text.clone(),
        };
        self.entity("LEADER", layer, "AcDbLeader");
        let annotation_handle = self.handle;
        self.group(3, "Standard");
        self.group(71, 1);
        self.group(72, 0);
        self.group(73, 0);
        self.group(74, u8::from(extends_right));
        self.group(75, 0);
        self.group(40, height);
        self.group(41, height * text.text.chars().count() as f64 * 0.6);
        self.group(76, leader.points.len());
        for point in &leader.points {
            self.point(10, *point)?;
        }
        self.group(340, format_args!("{annotation_handle:X}"));
        self.point(210, Vec3::Z)?;
        self.point(211, Vec3::X)?;
        self.point(213, -gap)?;
        self.multiline_text(layer, &text, if extends_right { 4 } else { 6 })
    }

    fn multiline_text(
        &mut self,
        layer: &str,
        annotation: &DxfText,
        attachment: u8,
    ) -> Result<(), String> {
        if !annotation.can_export_multiline() {
            return Err(
                "DXF multiline text needs perpendicular axes at the same model scale.".into(),
            );
        }
        self.entity("MTEXT", layer, "AcDbMText");
        self.point(10, annotation.origin)?;
        self.group(40, annotation.up.length());
        self.group(41, 0);
        self.group(71, attachment);
        self.group(72, 1);
        let direction = annotation.right.normalized();
        let normal = direction.cross(annotation.up.normalized());
        self.point(210, normal)?;
        self.point(11, direction)?;
        let mut encoded = String::new();
        for ch in annotation.text.chars() {
            match ch {
                '\n' => encoded.push_str("\\P"),
                literal @ ('\\' | '{' | '}') => {
                    encoded.push('\\');
                    encoded.push(literal);
                }
                plain => encoded.push(plain),
            }
        }
        let mut remaining = encoded.as_str();
        while remaining.len() > 250 {
            let boundary = (1..=250)
                .rev()
                .find(|&offset| remaining.is_char_boundary(offset))
                .expect("a UTF-8 character needs at most four bytes");
            let (chunk, rest) = remaining.split_at(boundary);
            self.group(3, chunk);
            remaining = rest;
        }
        self.group(1, remaining);
        Ok(())
    }

    fn curve(&mut self, layer: &str, curve: &Curve) -> Result<(), String> {
        match curve {
            Curve::Line { a, b } => {
                if a == b {
                    return Err("An exported DXF line has zero length.".into());
                }
                self.entity("LINE", layer, "AcDbLine");
                self.point(10, *a)?;
                self.point(11, *b)?;
            }
            Curve::Circle { plane, radius } => {
                self.circular(layer, plane.origin, plane.normal(), *radius, None)?
            }
            Curve::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            } => {
                let sweep = end_angle - start_angle;
                if !sweep.is_finite() || sweep == 0.0 || sweep.abs() > TAU {
                    return Err("An exported DXF arc needs a sweep up to one revolution.".into());
                }
                let normal = plane.normal() * sweep.signum();
                let points =
                    (sweep.abs() < TAU).then(|| [curve.point_at(0.0), curve.point_at(1.0)]);
                self.circular(layer, plane.origin, normal, *radius, points)?;
            }
            Curve::Polyline { points, closed } => self.polyline(layer, points, *closed)?,
            Curve::PolyCurve(poly) => {
                for segment in poly.segments() {
                    self.curve(layer, segment)?;
                }
            }
            Curve::Nurbs(spline) => {
                if !spline.has_valid_data() {
                    return Err(
                        "Cannot export a DXF spline with invalid control points or knots.".into(),
                    );
                }
                if let Some((center, x, y)) = spline.exact_ellipse_axes() {
                    // Diagonalize the Gram matrix of the conjugate radii to
                    // recover orthogonal principal axes, including after shear.
                    let angle = 0.5 * (2.0 * x.dot(y)).atan2(x.length_sq() - y.length_sq());
                    let (sin, cos) = angle.sin_cos();
                    let major = x * cos + y * sin;
                    let minor = y * cos - x * sin;
                    let ratio = (minor.length() / major.length()).min(1.0);
                    if ratio >= 1e-6 {
                        self.entity("ELLIPSE", layer, "AcDbEllipse");
                        self.point(10, center)?;
                        self.point(11, major)?;
                        self.point(210, x.cross(y).normalized())?;
                        self.group(40, ratio);
                        self.group(41, 0.0);
                        self.group(42, TAU);
                        return Ok(());
                    }
                }
                let rational = spline.weights.iter().any(|weight| *weight != 1.0);
                self.entity("SPLINE", layer, "AcDbSpline");
                self.group(
                    70,
                    u8::from(curve.is_closed()) | if rational { 4 } else { 0 },
                );
                self.group(71, spline.degree);
                self.group(72, spline.knots.len());
                self.group(73, spline.control_points.len());
                self.group(74, 0);
                for knot in &spline.knots {
                    self.group(40, knot);
                }
                if rational {
                    for weight in &spline.weights {
                        self.group(41, weight);
                    }
                }
                for point in &spline.control_points {
                    self.point(10, *point)?;
                }
            }
        }
        Ok(())
    }

    fn circular(
        &mut self,
        layer: &str,
        center: Vec3,
        normal: Vec3,
        radius: f64,
        arc: Option<[Vec3; 2]>,
    ) -> Result<(), String> {
        if !(0.0 < radius && radius <= 1e12) {
            return Err("An exported DXF circle or arc has an invalid radius.".into());
        }
        let ocs = object_plane(normal)?;
        self.entity(
            if arc.is_some() { "ARC" } else { "CIRCLE" },
            layer,
            "AcDbCircle",
        );
        self.point(
            10,
            Vec3::new(
                center.dot(ocs.x_axis),
                center.dot(ocs.y_axis),
                center.dot(ocs.normal()),
            ),
        )?;
        self.group(40, radius);
        self.point(210, ocs.normal())?;
        if let Some([start, end]) = arc {
            self.group(100, "AcDbArc");
            let angle = |point: Vec3| {
                let offset = point - center;
                offset
                    .dot(ocs.y_axis)
                    .atan2(offset.dot(ocs.x_axis))
                    .to_degrees()
                    .rem_euclid(360.0)
            };
            self.group(50, angle(start));
            self.group(51, angle(end));
        }
        Ok(())
    }

    fn polyline(&mut self, layer: &str, points: &[Vec3], closed: bool) -> Result<(), String> {
        if !(2..=super::MAX_POLYLINE_VERTICES).contains(&points.len()) {
            return Err("DXF export needs between 2 and 10,000 vertices per polyline.".into());
        }
        if points.iter().all(|point| point.z == points[0].z) {
            self.entity("LWPOLYLINE", layer, "AcDbPolyline");
            self.group(90, points.len());
            self.group(70, u8::from(closed));
            self.group(38, points[0].z);
            for point in points {
                if !point.is_finite()
                    || [point.x, point.y, point.z]
                        .into_iter()
                        .any(|value| value.abs() > 1e12)
                {
                    return Err(
                        "An exported DXF point exceeds the supported coordinate range.".into(),
                    );
                }
                self.group(10, point.x);
                self.group(20, point.y);
            }
        } else {
            self.entity("POLYLINE", layer, "AcDb3dPolyline");
            self.group(66, 1);
            self.point(10, Vec3::ZERO)?;
            self.group(70, 8 | u8::from(closed));
            for point in points {
                self.entity("VERTEX", layer, "AcDbVertex");
                self.group(100, "AcDb3dPolylineVertex");
                self.point(10, *point)?;
                self.group(70, 32);
            }
            self.entity("SEQEND", layer, "AcDbSequenceEnd");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{dxf::read_ascii, NurbsCurve, Plane};

    #[test]
    fn dxf_export_round_trips_a_solid_hatch_with_a_tilted_hole() {
        let plane =
            crate::Plane::from_normal(Vec3::new(12.0, 5.0, 28.0), Vec3::new(1.0, -2.0, 3.0));
        let rectangle = |x: f64, y: f64, width: f64, height: f64| Curve::Polyline {
            points: [
                (x, y),
                (x + width, y),
                (x + width, y + height),
                (x, y + height),
            ]
            .into_iter()
            .map(|(u, v)| plane.point_at(u, v))
            .collect(),
            closed: true,
        };
        let meshes = ops::planar_hatch_solid(
            &[
                rectangle(0.0, 0.0, 10.0, 8.0),
                rectangle(3.0, 2.0, 4.0, 4.0),
            ],
            32,
        )
        .unwrap();
        assert_eq!(meshes.len(), 1);
        assert!(can_export_solid_hatch(&meshes[0]));
        let dxf = write_ascii(&[DxfEntity {
            layer: "Section Fill".into(),
            geometry: DxfGeometry::SolidHatch(meshes),
        }])
        .unwrap();
        assert!(dxf.contains("0\nHATCH\n") && dxf.contains("91\n2\n"));
        assert!(dxf.contains("92\n3\n") && dxf.contains("92\n18\n"));
        let drawing = super::super::read_ascii(dxf.as_bytes()).unwrap();
        let [entity] = drawing.entities.as_slice() else {
            panic!("expected one HATCH");
        };
        assert_eq!(entity.layer, "Section Fill");
        let DxfGeometry::SolidHatch(fills) = &entity.geometry else {
            panic!("expected a solid fill");
        };
        let [fill] = fills.as_slice() else {
            panic!("expected a filled region with one hole");
        };
        assert!((fill.area() - 64.0).abs() < 1e-8, "area {}", fill.area());
        assert!(fill
            .positions
            .iter()
            .all(|&p| (p - plane.origin).dot(plane.normal()).abs() < 1e-9));
        assert!(!can_export_solid_hatch(&Mesh::box_mesh(
            &plane, 2.0, 3.0, 4.0
        )));
    }

    #[test]
    fn dxf_export_rejects_fills_with_too_many_boundary_loops_during_selection() {
        let columns = 65_u32;
        let rows = 3_u32;
        let vertex = |x, y| y * (columns + 1) + x;
        let mut mesh = Mesh::new();
        for y in 0..=rows {
            for x in 0..=columns {
                mesh.positions
                    .push(Vec3::new(f64::from(x), f64::from(y), 0.0));
            }
        }
        for y in 0..rows {
            for x in 0..columns {
                if y == 1 && x % 2 == 1 {
                    continue;
                }
                let [a, b, c, d] = [
                    vertex(x, y),
                    vertex(x + 1, y),
                    vertex(x + 1, y + 1),
                    vertex(x, y + 1),
                ];
                mesh.indices.extend([[a, b, c], [a, c, d]]);
            }
        }
        mesh.recompute_normals();
        assert!(!solid::check_mesh_topology(&mesh, 1e-7)
            .unwrap()
            .has_integrity_issues());
        assert!(!can_export_solid_hatch(&mesh));
        assert!(
            matches!(solid_hatch_regions(&mesh), Err(error) if error.contains("1 to 32 boundaries"))
        );
    }

    #[test]
    fn dxf_export_round_trips_reversed_tilted_arc_and_layers() {
        let plane = Plane {
            origin: Vec3::new(1.0, 2.0, 3.0),
            x_axis: Vec3::X,
            y_axis: Vec3::Z,
        };
        let arc = Curve::Arc {
            plane,
            radius: 3.0,
            start_angle: 0.75,
            end_angle: -1.6,
        };
        let points = vec![
            Vec3::new(0., 0., 5.),
            Vec3::new(2., 0., 5.),
            Vec3::new(2., 3., 5.),
        ];
        let ring = Curve::Polyline {
            points,
            closed: true,
        };
        let drawing = write_ascii(&[
            DxfEntity {
                layer: "Cut|Fold".into(),
                geometry: DxfGeometry::Curve(arc.clone()),
            },
            DxfEntity {
                layer: "Cut:Fold".into(),
                geometry: DxfGeometry::Curve(ring.clone()),
            },
            DxfEntity {
                layer: String::new(),
                geometry: DxfGeometry::Point(Vec3::Z),
            },
        ])
        .unwrap();
        assert!(drawing.contains("9\n$INSUNITS\n70\n4\n"));
        let read = read_ascii(drawing.as_bytes()).unwrap();
        assert_eq!(read.entities[0].layer, "Cut_Fold");
        assert_eq!(read.entities[1].layer, "Cut_Fold_2");
        assert_eq!(read.entities[2].layer, "0");
        let DxfGeometry::Curve(imported_arc) = &read.entities[0].geometry else {
            panic!("expected arc")
        };
        for t in [0.0, 0.25, 0.5, 1.0] {
            assert!(arc.point_at(t).distance(imported_arc.point_at(t)) < 1e-12);
        }
        let DxfGeometry::Curve(imported_ring) = &read.entities[1].geometry else {
            panic!("expected polyline")
        };
        assert_eq!(imported_ring, &ring);
    }

    #[test]
    fn dxf_export_writes_editable_dimensions_with_anonymous_pictures() {
        use crate::{dxf::DxfLinearDimension, Plane};
        let dimension = DxfLinearDimension {
            start: Vec3::new(2.0, 0.0, 0.0),
            end: Vec3::new(2.0, 3.0, 4.0),
            placement: Vec3::new(2.0, -2.0, 2.0),
            plane: Some(Plane {
                origin: Vec3::new(2.0, -2.0, 2.0),
                x_axis: Vec3::Z,
                y_axis: -Vec3::Y,
            }),
        };
        let aligned = DxfLinearDimension {
            start: Vec3::ZERO,
            end: Vec3::new(3.0, 4.0, 0.0),
            placement: Vec3::new(-4.0, 3.0, 0.0),
            plane: None,
        };
        let output = write_ascii(&[
            DxfEntity {
                layer: "Draft".into(),
                geometry: DxfGeometry::LinearDimension(dimension),
            },
            DxfEntity {
                layer: "Draft".into(),
                geometry: DxfGeometry::LinearDimension(aligned),
            },
        ])
        .unwrap();
        assert!(output.contains(
            "0
BLOCK_RECORD
"
        ));
        assert!(output.contains(
            "2
BLOCKS
"
        ));
        assert_eq!(
            output
                .matches(
                    "0
ENDBLK
"
                )
                .count(),
            4
        );
        assert_eq!(
            output
                .matches(
                    "0
TEXT
"
                )
                .count(),
            2
        );
        assert_eq!(
            output
                .matches(
                    "0
DIMENSION
"
                )
                .count(),
            2
        );
        let drawing = crate::dxf::read_ascii(output.as_bytes()).unwrap();
        assert_eq!(drawing.entities.len(), 2);
        for entity in &drawing.entities {
            assert_eq!(entity.layer, "Draft");
        }
        let DxfGeometry::LinearDimension(rotated) = &drawing.entities[0].geometry else {
            panic!("missing rotated dimension");
        };
        assert_eq!(rotated.start, Vec3::new(2.0, 0.0, 0.0));
        let frame = rotated.plane.unwrap();
        assert!(frame.x_axis.distance(Vec3::Z) < 1e-12);
        assert!((frame.x_axis.dot(rotated.end - rotated.start) - 4.0).abs() < 1e-12);
        let DxfGeometry::LinearDimension(aligned) = &drawing.entities[1].geometry else {
            panic!("missing aligned dimension");
        };
        assert_eq!(aligned.start.distance(aligned.end), 5.0);
        assert!(aligned.plane.is_none());
    }

    #[test]
    fn dxf_exports_a_native_leader_and_its_linked_hangul_text() {
        let points = [
            Vec3::new(5.0, 1.0, 1.0),
            Vec3::new(4.0, 3.0, 2.0),
            Vec3::new(1.0, 3.0, 2.0),
        ];
        let output = write_ascii(&[DxfEntity {
            layer: "Review".into(),
            geometry: DxfGeometry::Leader(DxfLeader {
                points: points.to_vec(),
                text: "검토".into(),
            }),
        }])
        .unwrap();
        let entities = output.split("0\nENTITIES\n").last().unwrap();
        let leader = entities.split("0\nLEADER\n").nth(1).unwrap();
        let (leader, text) = leader.split_once("0\nMTEXT\n").unwrap();
        let text_handle = text.lines().nth(1).unwrap();
        assert!(leader.contains(&format!("340\n{text_handle}\n")));
        assert!(leader.contains("8\nReview\n100\nAcDbLeader\n"));
        assert!(leader.contains("71\n1\n72\n0\n73\n0\n"));
        assert!(leader
            .contains("76\n3\n10\n5\n20\n1\n30\n1\n10\n4\n20\n3\n30\n2\n10\n1\n20\n3\n30\n2\n"));
        assert!(text.contains("8\nReview\n100\nAcDbMText\n"));
        assert!(text.contains("71\n6\n"));
        assert!(text.contains("1\n검토\n"));
        let drawing = crate::dxf::read_ascii(output.as_bytes()).unwrap();
        assert_eq!(drawing.skipped, 0);
        assert_eq!(drawing.entities.len(), 1);
        let DxfGeometry::Leader(leader) = &drawing.entities[0].geometry else {
            panic!("expected the linked annotation to return as one leader");
        };
        assert_eq!(drawing.entities[0].layer, "Review");
        assert_eq!(leader.points, points);
        assert_eq!(leader.text, "검토");
    }

    #[test]
    fn dxf_export_round_trips_an_ordinate_in_a_tilted_rotated_frame() {
        use crate::dxf::DxfOrdinateDimension;
        let plane = Plane {
            origin: Vec3::new(10.0, 2.0, 3.0),
            x_axis: Vec3::Z,
            y_axis: -Vec3::Y,
        };
        let feature = plane.point_at(-3.0, 2.0);
        let placement = plane.point_at(-2.0, 6.0);
        let input = DxfEntity {
            layer: "Datums".into(),
            geometry: DxfGeometry::OrdinateDimension(DxfOrdinateDimension {
                plane,
                feature,
                placement,
                vertical: false,
                absolute_label: false,
            }),
        };
        let output = write_ascii(&[input]).unwrap();
        assert!(output.contains("100\nAcDbOrdinateDimension\n"));
        assert!(output.contains("70\n102\n"));
        assert!(output.contains("51\n-90\n"));
        assert!(output.contains("1\n-3\n"));
        let drawing = crate::dxf::read_ascii(output.as_bytes()).unwrap();
        assert_eq!(drawing.entities.len(), 1);
        assert_eq!(drawing.entities[0].layer, "Datums");
        let DxfGeometry::OrdinateDimension(output) = &drawing.entities[0].geometry else {
            panic!("expected editable ordinate");
        };
        assert_eq!(output.plane.origin, plane.origin);
        assert!(output.plane.x_axis.distance(plane.x_axis) < 1e-9);
        assert!(output.feature.distance(feature) < 1e-9);
        assert!(output.placement.distance(placement) < 1e-9);
        assert!(!output.vertical);
    }

    #[test]
    fn dxf_export_round_trips_tilted_reflex_dimensions_with_an_arc_picture() {
        use crate::dxf::DxfAngularDimension;

        let apex = Vec3::new(2.0, 3.0, 4.0);
        let first = apex + Vec3::Z * 4.0;
        let second = apex + Vec3::Y * 5.0;
        let placement = apex - Vec3::Y * 2.0 - Vec3::Z * 2.0;
        let output = write_ascii(&[DxfEntity {
            layer: "Angles".into(),
            geometry: DxfGeometry::AngularDimension(DxfAngularDimension {
                apex,
                first,
                second,
                placement,
                normal: Vec3::X,
            }),
        }])
        .unwrap();
        assert!(output.contains("100\nAcDb3PointAngularDimension\n"));
        assert!(output.contains("0\nARC\n"));
        assert!(output.contains("1\n270°\n"));

        let drawing = crate::dxf::read_ascii(output.as_bytes()).unwrap();
        assert_eq!(drawing.entities.len(), 1);
        assert_eq!(drawing.entities[0].layer, "Angles");
        let DxfGeometry::AngularDimension(dimension) = &drawing.entities[0].geometry else {
            panic!("expected an editable angular dimension");
        };
        assert_eq!(dimension.apex, apex);
        assert_eq!(dimension.first, first);
        assert_eq!(dimension.second, second);
        assert_eq!(dimension.normal, Vec3::X);
        assert!(dimension.placement.distance(placement) < 1e-9);
    }

    #[test]
    fn dxf_export_round_trips_diameter_and_radius_with_picture_blocks() {
        use crate::dxf::DxfRadialDimension;
        let center = Vec3::new(1.0, 2.0, 3.0);
        let rim = Vec3::new(1.0, 5.0, 7.0);
        let label = Vec3::new(1.0, 6.0, 4.0);
        let entities = [false, true].map(|diameter| DxfEntity {
            layer: "Circles".into(),
            geometry: DxfGeometry::RadialDimension(DxfRadialDimension {
                center,
                rim,
                label,
                diameter,
            }),
        });
        let output = write_ascii(&entities).unwrap();
        assert!(output.contains("100\nAcDbRadialDimension\n"));
        assert!(output.contains("100\nAcDbDiametricDimension\n"));
        assert!(output.contains("1\nR5\n") && output.contains("1\nØ10\n"));
        assert!(output.contains("70\n163\n") && output.contains("70\n164\n"));
        let read = crate::dxf::read_ascii(output.as_bytes()).unwrap();
        assert_eq!(read.entities.len(), 2);
        for (entity, diameter) in read.entities.iter().zip([false, true]) {
            assert_eq!(entity.layer, "Circles");
            let DxfGeometry::RadialDimension(dimension) = &entity.geometry else {
                panic!("expected radial or diameter dimension");
            };
            assert_eq!(dimension.diameter, diameter);
            assert_eq!(dimension.center, center);
            assert_eq!(dimension.rim, rim);
            assert!(dimension.label.distance(label) < 1e-9);
        }
    }

    #[test]
    fn dxf_export_writes_an_exact_ellipse_after_an_affine_transform() {
        let ellipse = Curve::ellipse(&Plane::world_xy(), 2.0, 7.0).transformed(&crate::Mat4([
            [1.0, 0.0, 1.0, 0.0],
            [0.5, 1.0, 0.2, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [9.0, -3.0, 5.0, 1.0],
        ]));
        let dxf = write_ascii(&[DxfEntity {
            layer: "Ellipse profile".into(),
            geometry: DxfGeometry::Curve(ellipse.clone()),
        }])
        .unwrap();
        assert!(dxf.contains("0\nELLIPSE\n") && dxf.contains("100\nAcDbEllipse\n"));
        assert!(!dxf.contains("0\nSPLINE\n"));
        let drawing = read_ascii(dxf.as_bytes()).unwrap();
        assert_eq!(drawing.entities[0].layer, "Ellipse profile");
        let DxfGeometry::Curve(Curve::Nurbs(round_trip)) = &drawing.entities[0].geometry else {
            panic!("expected an editable ellipse");
        };
        let (center, major, minor) = round_trip.exact_ellipse_axes().unwrap();
        assert!(center.distance(Vec3::new(9.0, -3.0, 5.0)) < 1e-12);
        assert!(major.length() > minor.length());
        assert!(major.dot(minor).abs() < 1e-11);
        let normal = major.cross(minor).normalized();
        for sample in 0..=32 {
            let point = ellipse.point_at(f64::from(sample) / 32.0) - center;
            let u = point.dot(major) / major.length_sq();
            let v = point.dot(minor) / minor.length_sq();
            assert!((u * u + v * v - 1.0).abs() < 1e-10);
            assert!(point.dot(normal).abs() < 1e-10);
        }
    }

    #[test]
    fn dxf_export_keeps_trimmed_and_very_thin_ellipses_as_exact_splines() {
        let plane = Plane::world_xy();
        let dxf = write_ascii(
            &[
                Curve::elliptic_arc(&plane, 7.0, 2.0, 0.0, 1.5),
                Curve::ellipse(&plane, 7.0, 1e-6),
            ]
            .map(|curve| DxfEntity {
                layer: "Profile".into(),
                geometry: DxfGeometry::Curve(curve),
            }),
        )
        .unwrap();
        assert_eq!(dxf.matches("0\nSPLINE\n").count(), 2);
    }

    #[test]
    fn dxf_export_writes_spline_weights_and_spatial_polyline_vertices() {
        let spline = Curve::Nurbs(NurbsCurve {
            degree: 2,
            control_points: vec![Vec3::X, Vec3::X + Vec3::Y, Vec3::Y],
            weights: vec![1.0, 0.75, 1.0],
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        });
        let path = Curve::Polyline {
            points: vec![Vec3::ZERO, Vec3::X, Vec3::Z],
            closed: false,
        };
        let dxf = write_ascii(&[
            DxfEntity {
                layer: "Guide".into(),
                geometry: DxfGeometry::Curve(spline),
            },
            DxfEntity {
                layer: "Path".into(),
                geometry: DxfGeometry::Curve(path),
            },
        ])
        .unwrap();
        assert!(dxf.contains("100\nAcDbSpline\n70\n4\n71\n2\n72\n6\n73\n3\n"));
        assert!(dxf.contains("41\n1\n41\n0.75\n41\n1\n"));
        assert!(dxf.contains("100\nAcDb3dPolyline\n66\n1\n10\n0\n20\n0\n30\n0\n70\n8\n"));
        assert_eq!(dxf.matches("0\nVERTEX\n").count(), 3);
    }
}
