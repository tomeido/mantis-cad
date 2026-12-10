//! ASCII DXF model-space geometry.

use crate::{curve::IntersectingLines, polycurve::PolyCurve, Curve, Mesh, NurbsCurve, Plane, Vec3};
use std::collections::BTreeMap;
use std::f64::consts::TAU;

#[path = "dxf_export.rs"]
mod export;
#[path = "dxf_hatch_pattern.rs"]
mod hatch_pattern;
#[path = "dxf_layer.rs"]
mod layer;
#[path = "dxf_leader.rs"]
mod leader;
pub use export::{can_export_solid_hatch, write_ascii, write_ascii_with_layer_styles};
pub use hatch_pattern::DxfHatchMark;
pub use layer::DxfLayerStyle;

pub const MAX_DXF_BYTES: usize = 32 * 1024 * 1024;
const MAX_GROUPS: usize = 1_000_000;
const MAX_ENTITIES: usize = 10_000;
const MAX_POLYLINE_VERTICES: usize = 10_000;

pub struct DxfDrawing {
    pub entities: Vec<DxfEntity>,
    pub skipped: usize,
    /// Lookup by lowercase drawing layer name.
    pub layer_styles: BTreeMap<String, DxfLayerStyle>,
}

pub struct DxfEntity {
    pub layer: String,
    pub geometry: DxfGeometry,
}

pub enum DxfGeometry {
    Point(Vec3),
    Curve(Curve),
    SolidHatch(Vec<Mesh>),
    PatternHatch(Vec<DxfHatchMark>),
    MultilineText(DxfText),
    SingleLineText(DxfText),
    LinearDimension(DxfLinearDimension),
    RadialDimension(DxfRadialDimension),
    AngularDimension(DxfAngularDimension),
    OrdinateDimension(DxfOrdinateDimension),
    Leader(DxfLeader),
}

pub struct DxfLeader {
    pub points: Vec<Vec3>,
    pub text: String,
}

impl DxfLeader {
    pub(super) fn valid_annotation(&self) -> bool {
        (2..=MAX_POLYLINE_VERTICES).contains(&self.points.len())
            && self
                .points
                .windows(2)
                .all(|pair| pair[0].distance(pair[1]) > 1e-9)
            && valid_plain_text(&self.text)
            && !self.text.contains('\n')
    }
}

pub struct DxfOrdinateDimension {
    pub plane: Plane,
    pub feature: Vec3,
    pub placement: Vec3,
    pub vertical: bool,
    pub absolute_label: bool,
}

impl DxfOrdinateDimension {
    pub(super) fn axes(&self) -> (Vec3, Vec3) {
        if self.vertical {
            (self.plane.y_axis, self.plane.x_axis)
        } else {
            (self.plane.x_axis, self.plane.y_axis)
        }
    }

    pub(super) fn is_valid(&self) -> bool {
        let (axis, transverse) = self.axes();
        [self.plane.origin, self.feature, self.placement]
            .into_iter()
            .all(|point| {
                [point.x, point.y, point.z]
                    .into_iter()
                    .all(|coordinate| coordinate.abs() <= 1e12)
            })
            && (axis.length_sq() - 1.0).abs() <= 1e-8
            && (transverse.length_sq() - 1.0).abs() <= 1e-8
            && axis.dot(transverse).abs() <= 1e-8
            && self.feature.distance(self.placement) > 1e-9
    }
}

pub struct DxfAngularDimension {
    pub apex: Vec3,
    pub first: Vec3,
    pub second: Vec3,
    pub placement: Vec3,
    /// DXF measures counterclockwise from the first leg around this extrusion.
    pub normal: Vec3,
}

impl DxfAngularDimension {
    pub(super) fn arc(&self) -> Option<Curve> {
        let first = self.first - self.apex;
        let second = self.second - self.apex;
        if first.length().min(second.length()) <= 1e-9 {
            return None;
        }
        let x_axis = first.normalized();
        let end = second.normalized();
        let normal = self.normal.normalized();
        let y_axis = normal.cross(x_axis).normalized();
        if y_axis == Vec3::ZERO || x_axis.dot(normal).abs().max(end.dot(normal).abs()) > 1e-8 {
            return None;
        }
        let sine = end.dot(y_axis);
        let cosine = end.dot(x_axis);
        if sine.abs() <= 1e-10 && cosine > 0.0 {
            return None;
        }
        let relative = self.placement - self.apex;
        let radius = relative.dot(x_axis).hypot(relative.dot(y_axis));
        if radius <= 1e-9 {
            return None;
        }
        let arc = Curve::Arc {
            plane: Plane {
                origin: self.apex,
                x_axis,
                y_axis,
            },
            radius,
            start_angle: 0.0,
            end_angle: sine.atan2(cosine).rem_euclid(TAU),
        };
        arc.has_valid_structure().then_some(arc)
    }
}

pub struct DxfRadialDimension {
    pub center: Vec3,
    pub rim: Vec3,
    pub label: Vec3,
    pub diameter: bool,
}

pub struct DxfLinearDimension {
    pub start: Vec3,
    pub end: Vec3,
    pub placement: Vec3,
    /// The dimension direction for a rotated measurement. Aligned lengths
    /// follow the measured points in their own plane.
    pub plane: Option<Plane>,
}

pub struct DxfText {
    pub origin: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub text: String,
}

impl DxfText {
    fn valid_axes(&self) -> bool {
        let (width, height) = (self.right.length(), self.up.length());
        height > 1e-9
            && height <= 1e12
            && width > 1e-9
            && width <= 1e12
            && [self.origin.x, self.origin.y, self.origin.z]
                .into_iter()
                .all(|coordinate| coordinate.abs() <= 1e12)
            && self.right.normalized().dot(self.up.normalized()).abs() <= 1e-8
            && valid_plain_text(&self.text)
    }

    pub fn can_export_multiline(&self) -> bool {
        let height = self.up.length();
        self.valid_axes() && (self.right.length() - height).abs() <= height * 1e-8
    }

    pub fn can_export_single_line(&self) -> bool {
        let width_factor = self.right.length() / self.up.length();
        self.valid_axes() && (1e-6..=1e6).contains(&width_factor) && !self.text.contains('\n')
    }
}

fn valid_plain_text(text: &str) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= 160
        && text.chars().all(|ch| !ch.is_control() || ch == '\n')
}

#[derive(Clone, Copy)]
struct Group<'a> {
    code: i16,
    value: &'a str,
}

impl Group<'_> {
    fn is(self, code: i16, value: &str) -> bool {
        self.code == code && self.value.eq_ignore_ascii_case(value)
    }
}

/// Read editable model-space points, curves, and supported annotations.
/// Drawing units convert to millimeters when the header declares them.
pub fn read_ascii(bytes: &[u8]) -> Result<DxfDrawing, String> {
    if bytes.len() > MAX_DXF_BYTES {
        return Err("DXF file exceeds 32 MiB.".into());
    }
    if bytes.starts_with(b"AutoCAD Binary DXF") {
        return Err("Open an ASCII DXF file.".into());
    }
    let groups = read_groups(bytes)?;
    let mut header = &groups[..0];
    let mut tables = &groups[..0];
    let mut entities = None;
    let mut remaining = groups.as_slice();
    loop {
        let Some((start, rest)) = remaining.split_first() else {
            return Err("DXF file is missing EOF.".into());
        };
        if start.is(0, "EOF") {
            break;
        }
        if !start.is(0, "SECTION") || rest.first().is_none_or(|group| group.code != 2) {
            return Err("Expected a named DXF section.".into());
        }
        let end = rest
            .iter()
            .position(|group| group.is(0, "ENDSEC"))
            .ok_or("DXF section is missing ENDSEC.")?;
        match rest[0].value.to_ascii_uppercase().as_str() {
            "HEADER" => header = &rest[1..end],
            "TABLES" => tables = &rest[1..end],
            "ENTITIES" if entities.is_some() => {
                return Err("DXF file contains duplicate ENTITIES sections.".into());
            }
            "ENTITIES" => entities = Some(&rest[1..end]),
            _ => {}
        }
        remaining = &rest[end + 1..];
    }
    let units = header
        .windows(2)
        .find(|pair| pair[0].is(9, "$INSUNITS"))
        .map(|pair| {
            if pair[1].code != 70 {
                return Err("DXF $INSUNITS requires a unit code.".into());
            }
            let code = pair[1]
                .value
                .parse()
                .map_err(|_| "Invalid DXF unit code.")?;
            millimeters(code)
        })
        .transpose()?
        .unwrap_or(1.0);
    let mut drawing = read_entities(entities.ok_or("DXF file has no ENTITIES section.")?, units)?;
    drawing.layer_styles = layer::read_table(tables);
    Ok(drawing)
}

fn read_groups(bytes: &[u8]) -> Result<Vec<Group<'_>>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "ASCII DXF files must use UTF-8 text.")?;
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let mut groups = Vec::new();
    for i in 0..MAX_GROUPS {
        let Some(line) = lines.next() else {
            return Ok(groups);
        };
        if line.trim().is_empty() && lines.clone().all(|line| line.trim().is_empty()) {
            return Ok(groups);
        }
        let code = line
            .trim()
            .parse::<i16>()
            .map_err(|_| format!("Invalid DXF group code on line {}.", i * 2 + 1))?;
        let value = lines.next().ok_or("DXF group is missing its value.")?;
        let value = if matches!(code, 1 | 3) {
            value
        } else {
            value.trim()
        };
        if code != 999 {
            groups.push(Group { code, value });
        }
    }
    Err("DXF file has too many group records.".into())
}

fn read_entities<'a>(mut groups: &'a [Group<'a>], scale: f64) -> Result<DxfDrawing, String> {
    let mut drawing = DxfDrawing {
        entities: Vec::new(),
        skipped: 0,
        layer_styles: BTreeMap::new(),
    };
    let total_groups = groups.len();
    let mut leaders = leader::LeaderReferences::collect(groups, scale)?;
    let mut entity_count = 0;
    while let Some(EntityRecord {
        entity,
        fields,
        rest,
    }) = take_entity(groups)?
    {
        if entity_count == MAX_ENTITIES {
            return Err("DXF exceeds 10,000 drawing entities.".into());
        }
        entity_count += 1;
        let offset = total_groups - groups.len();
        if leaders.claimed_text.contains(&offset) {
            groups = rest;
            continue;
        }
        let (geometry, remaining) = if entity.is(0, "LEADER") {
            Ok((
                leaders.leaders.remove(&offset).map(DxfGeometry::Leader),
                rest,
            ))
        } else if entity.is(0, "POLYLINE") {
            read_legacy_polyline(fields, rest, scale)
        } else {
            parse_entity(&entity.value.to_ascii_uppercase(), fields, scale)
                .map(|geometry| (geometry, rest))
        }
        .map_err(|error| format!("DXF {}: {error}", entity.value))?;
        if let Some(geometry) = geometry {
            let layer = fields.get(8).unwrap_or("0").chars().take(64).collect();
            drawing.entities.push(DxfEntity { layer, geometry });
        } else {
            drawing.skipped += 1;
        }
        groups = remaining;
    }
    if drawing.entities.is_empty() {
        return Err("DXF file contains no supported model-space geometry.".into());
    }
    Ok(drawing)
}

struct EntityRecord<'a> {
    entity: Group<'a>,
    fields: Fields<'a>,
    rest: &'a [Group<'a>],
}

fn take_entity<'a>(groups: &'a [Group<'a>]) -> Result<Option<EntityRecord<'a>>, String> {
    let Some((entity, fields)) = groups.split_first() else {
        return Ok(None);
    };
    if entity.code != 0 {
        return Err("Expected a DXF entity name.".into());
    }
    let end = fields
        .iter()
        .position(|group| group.code == 0)
        .unwrap_or(fields.len());
    Ok(Some(EntityRecord {
        entity: *entity,
        fields: Fields(&fields[..end]),
        rest: &fields[end..],
    }))
}

#[derive(Clone, Copy)]
struct Fields<'a>(&'a [Group<'a>]);

impl<'a> Fields<'a> {
    fn get(self, code: i16) -> Option<&'a str> {
        self.0
            .iter()
            .find(|group| group.code == code)
            .map(|group| group.value)
    }

    fn number(self, code: i16, default: Option<f64>) -> Result<f64, String> {
        match self.get(code) {
            Some(value) => real(code, value),
            None => default.ok_or_else(|| format!("Missing group {code}.")),
        }
    }

    fn flags(self, code: i16) -> Result<u32, String> {
        self.get(code)
            .unwrap_or("0")
            .parse()
            .map_err(|_| format!("Invalid group {code} flags."))
    }

    fn scaled(self, code: i16, default: Option<f64>, scale: f64) -> Result<f64, String> {
        let value = self.number(code, default)? * scale;
        if value.abs() <= 1e12 {
            Ok(value)
        } else {
            Err(format!(
                "Group {code} exceeds the supported coordinate range."
            ))
        }
    }

    fn point(self, base: i16, scale: f64) -> Result<Vec3, String> {
        Ok(Vec3::new(
            self.scaled(base, None, scale)?,
            self.scaled(base + 10, None, scale)?,
            self.scaled(base + 20, Some(0.0), scale)?,
        ))
    }

    fn ocs(self) -> Result<Plane, String> {
        if [210, 220, 230]
            .into_iter()
            .all(|code| self.get(code).is_none())
        {
            return Ok(Plane::world_xy());
        }
        object_plane(Vec3::new(
            self.number(210, Some(0.0))?,
            self.number(220, Some(0.0))?,
            self.number(230, Some(0.0))?,
        ))
    }
}

fn object_plane(normal: Vec3) -> Result<Plane, String> {
    let z = normal.normalized();
    if z == Vec3::ZERO || !z.is_finite() {
        return Err("Invalid extrusion direction.".into());
    }
    // Autodesk's arbitrary axis algorithm defines the local X direction.
    let reference = if z.x.abs() < 1.0 / 64.0 && z.y.abs() < 1.0 / 64.0 {
        Vec3::Y
    } else {
        Vec3::Z
    };
    let x_axis = reference.cross(z).normalized();
    Ok(Plane {
        origin: Vec3::ZERO,
        x_axis,
        y_axis: z.cross(x_axis),
    })
}

fn real(code: i16, value: &str) -> Result<f64, String> {
    value
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| format!("Group {code} requires a finite number."))
}

fn parse_single_line_text(fields: Fields<'_>, scale: f64) -> Result<Option<DxfGeometry>, String> {
    if fields.flags(71)? != 0
        || fields.flags(72)? != 0
        || fields.flags(73)? != 0
        || fields.number(51, Some(0.0))? != 0.0
    {
        return Ok(None);
    }
    let encoded = fields.get(1).ok_or("Missing single-line text content.")?;
    if encoded.len() > 1600 {
        return Ok(None);
    }
    let Some(text) = decode_single_line_text(encoded) else {
        return Ok(None);
    };
    if !valid_plain_text(&text) {
        return Ok(None);
    }
    let height = fields.scaled(40, None, scale)?;
    if height <= 1e-9 {
        return Err("Single-line text height must be positive.".into());
    }
    let width_factor = fields.number(41, Some(1.0))?;
    if !(1e-6..=1e6).contains(&width_factor) {
        return Err("Single-line text width factor is out of range.".into());
    }
    let ocs = fields.ocs()?;
    let point = fields.point(10, scale)?;
    let origin = ocs.point_at_3(point.x, point.y, point.z);
    let (sin, cos) = fields.number(50, Some(0.0))?.to_radians().sin_cos();
    let right = ocs.x_axis * cos + ocs.y_axis * sin;
    let up = ocs.normal().cross(right);
    let annotation = DxfText {
        origin,
        right: right * height * width_factor,
        up: up * height,
        text,
    };
    if !annotation.can_export_single_line() {
        return Err("Single-line text exceeds the supported coordinate range.".into());
    }
    Ok(Some(DxfGeometry::SingleLineText(annotation)))
}

fn decode_single_line_text(encoded: &str) -> Option<String> {
    let mut text = String::new();
    let mut chars = encoded.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.as_str().starts_with("U+") {
            chars.next();
            text.push(decode_dxf_unicode(&mut chars)?);
        } else if ch == '%' && chars.as_str().starts_with('%') {
            let tail = chars.as_str().as_bytes().get(1).map(u8::to_ascii_lowercase);
            let symbol = match tail {
                Some(b'd') => Some('°'),
                Some(b'p') => Some('±'),
                Some(b'c') => Some('Ø'),
                Some(b'%') => Some('%'),
                Some(b'o' | b'u' | b'k') => return None,
                _ => None,
            };
            if let Some(symbol) = symbol {
                chars.next();
                chars.next();
                text.push(symbol);
            } else {
                text.push(ch);
            }
        } else {
            text.push(ch);
        }
    }
    Some(text)
}

fn decode_dxf_unicode(chars: &mut std::str::Chars<'_>) -> Option<char> {
    if chars.next()? != '+' {
        return None;
    }
    let code = (0..4).try_fold(0, |value, _| Some(value * 16 + chars.next()?.to_digit(16)?))?;
    char::from_u32(code)
}

fn parse_mtext(fields: Fields<'_>, scale: f64) -> Result<Option<DxfGeometry>, String> {
    if !matches!(fields.flags(71)?, 0 | 1) || !matches!(fields.flags(72)?, 0 | 1 | 5) {
        return Ok(None);
    }
    if fields.get(75).is_some_and(|kind| kind != "0") || fields.flags(90)? != 0 {
        return Ok(None);
    }
    if fields.get(1).is_none() {
        return Err("Missing the multiline text content.".into());
    }
    let Some(text) = plain_mtext(fields) else {
        return Ok(None);
    };
    let height = fields.scaled(40, None, scale)?;
    if height <= 1e-9 {
        return Err("Multiline text height must be positive.".into());
    }
    let width = fields.scaled(41, Some(0.0), scale)?;
    if width < 0.0 {
        return Err("Multiline text width must not be negative.".into());
    }
    if width > 0.0
        && text
            .lines()
            .any(|line| (line.chars().count() as f64) * height * 1.5 > width)
    {
        return Ok(None);
    }
    let ocs = fields.ocs()?;
    let normal = ocs.normal();
    let right = if fields.get(11).is_some() {
        let direction = fields.point(11, 1.0)?;
        (direction - normal * direction.dot(normal)).normalized()
    } else {
        // ASCII group 50 represents degrees as written by DXF readers and writers.
        let (sin, cos) = fields.number(50, Some(0.0))?.to_radians().sin_cos();
        ocs.x_axis * cos + ocs.y_axis * sin
    };
    if !right.is_finite() || right == Vec3::ZERO {
        return Err("Multiline text direction must lie in its drawing plane.".into());
    }
    Ok(Some(DxfGeometry::MultilineText(DxfText {
        origin: fields.point(10, scale)?,
        right: right * height,
        up: normal.cross(right) * height,
        text,
    })))
}

fn plain_mtext(fields: Fields<'_>) -> Option<String> {
    fields.get(1)?;
    let mut encoded = String::new();
    for group in fields.0.iter().filter(|group| matches!(group.code, 1 | 3)) {
        if encoded.len().saturating_add(group.value.len()) > 1280 {
            return None;
        }
        encoded.push_str(group.value);
    }
    let text = decode_mtext(&encoded)?;
    valid_plain_text(&text).then_some(text)
}

fn decode_mtext(encoded: &str) -> Option<String> {
    let mut text = String::new();
    let mut chars = encoded.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '{' | '}' => {}
            '\\' => match chars.next()? {
                'P' => text.push('\n'),
                '~' => text.push('\u{a0}'),
                literal @ ('\\' | '{' | '}') => text.push(literal),
                'U' => text.push(decode_dxf_unicode(&mut chars)?),
                _ => return None,
            },
            plain => text.push(plain),
        }
    }
    Some(text)
}

fn parse_dimension(fields: Fields<'_>, scale: f64) -> Result<Option<DxfGeometry>, String> {
    let flags = fields.flags(70)?;
    let kind = flags & 31;
    if flags & !(31 | 32 | 64 | 128) != 0
        || (flags & 64 != 0 && kind != 6)
        || fields.get(1).is_some_and(|text| !matches!(text, "" | "<>"))
    {
        return Ok(None);
    }
    match kind {
        0 | 1 if flags & 128 == 0 => parse_linear_dimension(fields, scale, kind == 0),
        3 | 4 => parse_radial_dimension(fields, scale, kind == 3),
        2 | 5 if flags & 128 == 0 => parse_angular_dimension(fields, scale, kind == 2),
        6 if flags & 128 == 0 => parse_ordinate_dimension(fields, scale, flags & 64 == 0),
        _ => Ok(None),
    }
}

fn parse_ordinate_dimension(
    fields: Fields<'_>,
    scale: f64,
    vertical: bool,
) -> Result<Option<DxfGeometry>, String> {
    if fields.number(53, Some(0.0))? != 0.0
        || [10, 13, 14]
            .into_iter()
            .any(|group| fields.get(group).is_none() || fields.get(group + 10).is_none())
    {
        return Ok(None);
    }
    let ocs = fields.ocs()?;
    let (sin, cos) = (-fields.number(51, Some(0.0))?.to_radians()).sin_cos();
    let x_axis = ocs.x_axis * cos + ocs.y_axis * sin;
    let plane = Plane {
        origin: fields.point(10, scale)?,
        x_axis,
        y_axis: ocs.normal().cross(x_axis),
    };
    let project = |point: Vec3| {
        let local = point - plane.origin;
        plane.point_at(local.dot(plane.x_axis), local.dot(plane.y_axis))
    };
    let dimension = DxfOrdinateDimension {
        plane,
        feature: project(fields.point(13, scale)?),
        placement: project(fields.point(14, scale)?),
        vertical,
        absolute_label: false,
    };
    Ok(dimension
        .is_valid()
        .then_some(DxfGeometry::OrdinateDimension(dimension)))
}

fn parse_angular_dimension(
    fields: Fields<'_>,
    scale: f64,
    two_lines: bool,
) -> Result<Option<DxfGeometry>, String> {
    if fields.number(53, Some(0.0))? != 0.0 {
        return Ok(None);
    }
    let mut dimension = if two_lines {
        let Some(dimension) = parse_two_line_angle(fields, scale)? else {
            return Ok(None);
        };
        dimension
    } else {
        DxfAngularDimension {
            apex: fields.point(15, scale)?,
            first: fields.point(13, scale)?,
            second: fields.point(14, scale)?,
            placement: fields.point(10, scale)?,
            normal: fields.ocs()?.normal(),
        }
    };
    let Some(arc) = dimension.arc() else {
        return Ok(None);
    };
    // Store a point on the arc in the resolved sector for editable import.
    dimension.placement = arc.point_at(0.5);
    if [
        dimension.apex,
        dimension.first,
        dimension.second,
        dimension.placement,
    ]
    .into_iter()
    .any(|point| {
        [point.x, point.y, point.z]
            .into_iter()
            .any(|coordinate| coordinate.abs() > 1e12)
    }) {
        return Ok(None);
    }
    Ok(Some(DxfGeometry::AngularDimension(dimension)))
}

fn parse_two_line_angle(
    fields: Fields<'_>,
    scale: f64,
) -> Result<Option<DxfAngularDimension>, String> {
    if [10, 13, 14, 15, 16]
        .into_iter()
        .any(|group| fields.get(group).is_none() || fields.get(group + 10).is_none())
    {
        return Ok(None);
    }
    let first_line = Curve::Line {
        a: fields.point(13, scale)?,
        b: fields.point(14, scale)?,
    };
    let second_line = Curve::Line {
        a: fields.point(15, scale)?,
        b: fields.point(10, scale)?,
    };
    let Ok(lines) = IntersectingLines::new(&first_line, &second_line) else {
        return Ok(None);
    };
    let plane = lines.plane();
    let normal = plane.normal();
    let ocs = fields.ocs()?;
    if normal.cross(ocs.normal()).length() > 1e-8 {
        return Ok(None);
    }
    let definition = fields.point(16, scale)?;
    let on_plane = |point: Vec3| {
        let relative = point - plane.origin;
        relative.dot(normal).abs() <= relative.length().max(1.0) * 1e-8
    };
    let mut placement = ocs.point_at_3(definition.x, definition.y, definition.z);
    if !on_plane(placement) {
        // Some writers emit group 16 in world coordinates for tilted dimensions.
        if !on_plane(definition) {
            return Ok(None);
        }
        placement = definition;
    }
    let Ok([first, second]) = lines.sector_rays(placement) else {
        return Ok(None);
    };
    let apex = plane.origin;
    Ok(Some(DxfAngularDimension {
        apex,
        first,
        second,
        placement,
        normal: (first - apex).cross(second - apex).normalized(),
    }))
}

fn parse_radial_dimension(
    fields: Fields<'_>,
    scale: f64,
    diameter: bool,
) -> Result<Option<DxfGeometry>, String> {
    let reference = fields.point(10, scale)?;
    let rim = fields.point(15, scale)?;
    let center = if diameter {
        reference.lerp(rim, 0.5)
    } else {
        reference
    };
    let text = fields.point(11, scale)?;
    let label = fields.ocs()?.point_at_3(text.x, text.y, text.z);
    if center.distance(rim) <= 1e-9 || [label.x, label.y, label.z].iter().any(|c| c.abs() > 1e12) {
        return Ok(None);
    }
    Ok(Some(DxfGeometry::RadialDimension(DxfRadialDimension {
        center,
        rim,
        label,
        diameter,
    })))
}

fn parse_linear_dimension(
    fields: Fields<'_>,
    scale: f64,
    rotated: bool,
) -> Result<Option<DxfGeometry>, String> {
    if fields.number(52, Some(0.0))? != 0.0 {
        return Ok(None);
    }
    let start = fields.point(13, scale)?;
    let end = fields.point(14, scale)?;
    let placement = fields.point(10, scale)?;
    let span = end - start;
    let relative = placement - start;
    let plane = if rotated {
        let ocs = fields.ocs()?;
        let radians = fields.number(50, Some(0.0))?.to_radians();
        let (sin, cos) = radians.sin_cos();
        let x_axis = ocs.x_axis * cos + ocs.y_axis * sin;
        let y_axis = ocs.y_axis * cos - ocs.x_axis * sin;
        let height = relative
            .dot(y_axis)
            .abs()
            .max((placement - end).dot(y_axis).abs());
        if span.dot(x_axis).abs() <= 1e-9 || height <= 1e-9 {
            return Ok(None);
        }
        Some(Plane {
            origin: placement,
            x_axis,
            y_axis,
        })
    } else {
        let direction = span.normalized();
        let height = (relative - direction * relative.dot(direction)).length();
        if span.length() <= 1e-9 || height <= 1e-9 {
            return Ok(None);
        }
        None
    };
    Ok(Some(DxfGeometry::LinearDimension(DxfLinearDimension {
        start,
        end,
        placement,
        plane,
    })))
}

fn parse_entity(name: &str, fields: Fields<'_>, scale: f64) -> Result<Option<DxfGeometry>, String> {
    if fields.flags(67)? != 0 {
        return Ok(None);
    }
    let curve = match name {
        "POINT" => return Ok(Some(DxfGeometry::Point(fields.point(10, scale)?))),
        "MTEXT" => return parse_mtext(fields, scale),
        "TEXT" => return parse_single_line_text(fields, scale),
        "DIMENSION" => return parse_dimension(fields, scale),
        "HATCH" => return parse_hatch(fields, scale),
        "LINE" => {
            let a = fields.point(10, scale)?;
            let b = fields.point(11, scale)?;
            if a == b {
                return Err("Line endpoints coincide.".into());
            }
            Curve::Line { a, b }
        }
        "CIRCLE" | "ARC" => {
            let mut plane = fields.ocs()?;
            let p = fields.point(10, scale)?;
            plane.origin = plane.point_at_3(p.x, p.y, p.z);
            let radius = fields.scaled(40, None, scale)?;
            if radius <= 0.0 {
                return Err("Radius must be positive.".into());
            }
            if name == "CIRCLE" {
                Curve::Circle { plane, radius }
            } else {
                let start_angle = fields.number(50, None)?.to_radians().rem_euclid(TAU);
                let end = fields.number(51, None)?.to_radians().rem_euclid(TAU);
                let sweep = (end - start_angle).rem_euclid(TAU);
                if sweep == 0.0 {
                    return Err("Arc angles coincide.".into());
                }
                Curve::Arc {
                    plane,
                    radius,
                    start_angle,
                    end_angle: start_angle + sweep,
                }
            }
        }
        "ELLIPSE" => ellipse(fields, scale)?,
        "LWPOLYLINE" => lightweight_polyline(fields, scale)?,
        "SPLINE" if fields.get(10).is_some() => spline(fields, scale)?,
        _ => return Ok(None),
    };
    Ok(Some(DxfGeometry::Curve(curve)))
}

fn ellipse(fields: Fields<'_>, scale: f64) -> Result<Curve, String> {
    let origin = fields.point(10, scale)?;
    let major = fields.point(11, scale)?;
    let major_radius = major.length();
    let ratio = fields.number(40, None)?;
    let normal = fields.ocs()?.normal();
    let deviation = major.dot(normal);
    if major_radius == 0.0
        || deviation.abs() > 1e-8 * major_radius
        || !(0.0 < ratio && ratio <= 1.0)
    {
        return Err(
            "ELLIPSE needs a nonzero in-plane major axis and a minor-to-major ratio in (0, 1]."
                .into(),
        );
    }
    let x_axis = (major - normal * deviation).normalized();
    if x_axis == Vec3::ZERO {
        return Err("ELLIPSE major axis is below model precision.".into());
    }
    let plane = Plane {
        origin,
        x_axis,
        y_axis: normal.cross(x_axis),
    };
    let first = fields.number(41, Some(0.0))?;
    let last = fields.number(42, Some(TAU))?;
    let delta = last - first;
    if delta.abs() <= 1e-12 || delta.abs() > TAU + 1e-9 {
        return Err("ELLIPSE needs a nonzero span of at most one turn.".into());
    }
    let start = first.rem_euclid(TAU);
    let span = if delta.abs() >= TAU - 1e-9 {
        TAU
    } else {
        delta.rem_euclid(TAU)
    };
    Ok(Curve::elliptic_arc(
        &plane,
        major_radius,
        major_radius * ratio,
        start,
        start + span,
    ))
}

const HATCH_LOOP_EXTERNAL: u32 = 1;
const HATCH_LOOP_POLYLINE: u32 = 2;
const HATCH_LOOP_OUTERMOST: u32 = 16;

fn parse_hatch(fields: Fields<'_>, scale: f64) -> Result<Option<DxfGeometry>, String> {
    let solid = match fields.flags(70)? {
        0 if fields.get(78).is_some() => false,
        1 => true,
        _ => return Ok(None),
    };
    if fields.flags(450)? != 0 {
        return Ok(None);
    }
    let included_flags = match fields.flags(75)? {
        0 => None,
        1 => Some(HATCH_LOOP_EXTERNAL | HATCH_LOOP_OUTERMOST),
        2 => Some(HATCH_LOOP_EXTERNAL),
        _ => return Ok(None),
    };
    let loops = fields.flags(91)? as usize;
    if !(1..=32).contains(&loops) {
        return Err("Hatch needs 1 to 32 boundary loops.".into());
    }
    let (header, body) = fields.0.split_at(
        fields
            .0
            .iter()
            .position(|group| group.code == 92)
            .ok_or("Hatch is missing its boundary loops.")?,
    );
    let mut plane = Fields(header).ocs()?;
    plane.origin = plane.normal() * Fields(header).scaled(30, Some(0.0), scale)?;
    let pattern = if solid {
        None
    } else {
        let Some(pattern) = hatch_pattern::HatchPattern::parse(fields, plane, scale)? else {
            return Ok(None);
        };
        Some(pattern)
    };
    let end = body
        .iter()
        .position(|group| matches!(group.code, 75 | 76 | 78 | 98 | 450))
        .unwrap_or(body.len());
    let mut remaining = &body[..end];
    let mut boundaries = Vec::with_capacity(loops);
    let mut vertices = 0;

    for _ in 0..loops {
        let (flags, following) = remaining
            .split_first()
            .filter(|(flag, _)| flag.code == 92)
            .ok_or("Hatch is missing a boundary path.")?;
        let flags = Fields(std::slice::from_ref(flags)).flags(92)?;
        let end = following
            .iter()
            .position(|group| group.code == 92)
            .unwrap_or(following.len());
        let (path, rest) = following.split_at(end);
        remaining = rest;
        if included_flags.is_some_and(|included| flags & included == 0) {
            continue;
        }
        let polyline = flags & HATCH_LOOP_POLYLINE != 0;
        let path = Fields(path);
        let count = path.flags(93)? as usize;
        let budget = 8192 - vertices;
        let (boundary, used) = if polyline {
            (hatch_polyline(path, count, budget, plane, scale)?, count)
        } else {
            let Some(points) = hatch_edge_path(path, count, budget, plane, scale)? else {
                return Ok(None);
            };
            let used = points.len();
            (
                Curve::Polyline {
                    points,
                    closed: true,
                },
                used,
            )
        };
        vertices += used;
        boundaries.push(boundary);
    }
    if !remaining.is_empty() {
        return Err("Hatch has more boundary paths than declared.".into());
    }
    if boundaries.is_empty() {
        return Ok(None);
    }
    match pattern {
        Some(pattern) => Ok(pattern.clip(&boundaries)?.map(DxfGeometry::PatternHatch)),
        None => Ok(Some(DxfGeometry::SolidHatch(
            crate::ops::planar_hatch_solid(&boundaries, 64)?,
        ))),
    }
}

fn hatch_polyline(
    path: Fields<'_>,
    count: usize,
    budget: usize,
    plane: Plane,
    scale: f64,
) -> Result<Curve, String> {
    if count < 2 || count > budget || path.flags(73)? != 1 {
        return Err(
            "Hatch boundary needs a closed path with 2 or more vertices and at most 8192 total."
                .into(),
        );
    }
    let mut points = Vec::with_capacity(count);
    let mut bulges = Vec::with_capacity(count);
    for coords in point_records(path) {
        if points.len() == count {
            return Err("Hatch boundary vertex count does not match its declaration.".into());
        }
        let x = coords.scaled(10, None, scale)?;
        let y = coords.scaled(20, None, scale)?;
        points.push(plane.point_at(x, y));
        bulges.push(coords.number(42, Some(0.0))?);
    }
    if points.len() != count {
        return Err("Hatch boundary vertex count does not match its declaration.".into());
    }
    polyline_curve(points, bulges, true, plane.normal())
}

fn hatch_edge_path(
    path: Fields<'_>,
    count: usize,
    budget: usize,
    plane: Plane,
    scale: f64,
) -> Result<Option<Vec<Vec3>>, String> {
    if count == 0 || count > budget {
        return Err("Hatch exceeds its boundary edge or vertex limit.".into());
    }
    let Some((_, mut remaining)) = path.0.split_first().filter(|(group, _)| group.code == 93)
    else {
        return Err("Hatch edge path is missing its edge count.".into());
    };
    let mut points = Vec::with_capacity(count);
    let mut previous: Option<Vec3> = None;
    let meets = |a: Vec3, b: Vec3| {
        let roundoff = 32.0 * f64::EPSILON * a.length().max(b.length());
        a.distance(b) <= 1e-7 * scale.max(1.0) + roundoff
    };
    for _ in 0..count {
        let (kind, following) = remaining
            .split_first()
            .filter(|(group, _)| group.code == 72)
            .ok_or("Hatch edge count does not match its declaration.")?;
        let end = following
            .iter()
            .position(|group| group.code == 72)
            .unwrap_or(following.len());
        let (record, rest) = following.split_at(end);
        remaining = rest;
        let fields = Fields(record);
        let point = |code| {
            Ok::<_, String>(plane.point_at(
                fields.scaled(code, None, scale)?,
                fields.scaled(code + 10, None, scale)?,
            ))
        };
        let kind = Fields(std::slice::from_ref(kind)).flags(72)?;
        let (edge, samples) = match kind {
            1 => (
                Curve::Line {
                    a: point(10)?,
                    b: point(11)?,
                },
                1,
            ),
            2 | 3 => {
                let mut edge_plane = Plane {
                    origin: point(10)?,
                    ..plane
                };
                let (radius, ratio) = if kind == 2 {
                    (fields.scaled(40, None, scale)?, 1.0)
                } else {
                    let major = plane.x_axis * fields.scaled(11, None, scale)?
                        + plane.y_axis * fields.scaled(21, None, scale)?;
                    let ratio = fields.number(40, None)?;
                    edge_plane.x_axis = major.normalized();
                    edge_plane.y_axis = plane.normal().cross(edge_plane.x_axis);
                    if edge_plane.x_axis == Vec3::ZERO || !(0.0 < ratio && ratio <= 1.0) {
                        return Err("Hatch ellipse needs a nonzero major axis and a minor-to-major ratio in (0, 1].".into());
                    }
                    (major.length(), ratio)
                };
                let (start, sweep) = hatch_arc_angles(fields, ratio)?;
                let edge = if ratio == 1.0 {
                    Curve::Arc {
                        plane: edge_plane,
                        radius,
                        start_angle: start,
                        end_angle: start + sweep,
                    }
                } else {
                    Curve::elliptic_arc(&edge_plane, radius, radius * ratio, start, start + sweep)
                };
                (edge, ((sweep.abs() * 64.0 / TAU).ceil() as usize).max(4))
            }
            4 => {
                let count = fields.flags(96)? as usize;
                if count == 0 {
                    return Ok(None);
                }
                let edge = hatch_spline(fields, plane, scale, count)?;
                (edge, (count * 8).clamp(8, 1024))
            }
            _ => return Ok(None),
        };
        if !edge.has_valid_structure() || points.len() + samples > budget {
            return Err("Hatch boundary has an invalid edge or too many sampled vertices.".into());
        }
        if previous.is_some_and(|end| !meets(end, edge.point_at(0.0))) {
            return Err("Hatch boundary edges must meet end to end.".into());
        }
        points.extend((0..samples).map(|i| edge.point_at(i as f64 / samples as f64)));
        previous = Some(edge.point_at(1.0));
    }
    if !remaining.is_empty() {
        return Err("Hatch edge count does not match its declaration.".into());
    }
    if points.len() < 3 || previous.is_none_or(|end| !meets(end, points[0])) {
        return Err("Hatch boundary edges must form a closed loop.".into());
    }
    Ok(Some(points))
}

fn hatch_spline(
    fields: Fields<'_>,
    plane: Plane,
    scale: f64,
    count: usize,
) -> Result<Curve, String> {
    let degree = fields.flags(94)? as usize;
    if count > MAX_POLYLINE_VERTICES || degree > crate::curve::MAX_DEGREE {
        return Err("Hatch spline exceeds the supported degree or control-point limit.".into());
    }
    let control_points = point_records(fields)
        .take(count + 1)
        .map(|point| {
            Ok(plane.point_at(
                point.scaled(10, None, scale)?,
                point.scaled(20, None, scale)?,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let knots = spline_values(fields, 40)?;
    if fields.flags(95)? as usize != knots.len() || control_points.len() != count {
        return Err("Hatch spline knot or control-point count is invalid.".into());
    }
    checked_spline(degree, control_points, knots, spline_values(fields, 42)?)
}

fn hatch_arc_angles(fields: Fields<'_>, ratio: f64) -> Result<(f64, f64), String> {
    let first = fields.number(50, None)?;
    let last = fields.number(51, None)?;
    let difference = last - first;
    let direction = match fields.number(73, None)? {
        0.0 => -1.0,
        1.0 => 1.0,
        _ => return Err("Hatch arc direction must be 0 or 1.".into()),
    };
    // Hatch ellipse edges store the direction of each endpoint ray. Convert
    // that angle to the parameter of its point on the ellipse.
    let parameter = |angle: f64| {
        let angle = angle.rem_euclid(360.0).to_radians();
        if ratio == 1.0 {
            angle
        } else {
            angle.sin().atan2(ratio * angle.cos())
        }
    };
    if difference == 0.0 {
        return Err("Hatch arc angles coincide.".into());
    }
    let start = parameter(first);
    let sweep = if difference.abs() >= 360.0 {
        TAU
    } else if ratio == 1.0 {
        difference.rem_euclid(360.0).to_radians()
    } else {
        (parameter(last) - start).rem_euclid(TAU)
    };
    Ok((direction * start, direction * sweep))
}

fn lightweight_polyline(fields: Fields<'_>, scale: f64) -> Result<Curve, String> {
    let plane = fields.ocs()?;
    let closed = fields.flags(70)? & 1 != 0;
    let z = fields.scaled(38, Some(0.0), scale)?;
    let mut points = Vec::new();
    let mut bulges = Vec::new();
    for coords in point_records(fields) {
        let x = coords.scaled(10, None, scale)?;
        let y = coords.scaled(20, None, scale)?;
        points.push(plane.point_at_3(x, y, z));
        bulges.push(coords.number(42, Some(0.0))?);
        if points.len() > MAX_POLYLINE_VERTICES {
            return Err("Lightweight polyline exceeds 10,000 vertices.".into());
        }
    }
    if points.len() < 2 || fields.get(90).is_some() && fields.flags(90)? as usize != points.len() {
        return Err("Lightweight polyline vertex count is invalid.".into());
    }
    polyline_curve(points, bulges, closed, plane.normal())
}

fn point_records(fields: Fields<'_>) -> impl Iterator<Item = Fields<'_>> {
    let mut remaining = fields.0;
    std::iter::from_fn(move || {
        let start = remaining.iter().position(|group| group.code == 10)?;
        remaining = &remaining[start..];
        let end = remaining[1..]
            .iter()
            .position(|group| group.code == 10)
            .map_or(remaining.len(), |next| next + 1);
        let (point, rest) = remaining.split_at(end);
        remaining = rest;
        Some(Fields(point))
    })
}

fn read_legacy_polyline<'a>(
    fields: Fields<'a>,
    mut remaining: &'a [Group<'a>],
    scale: f64,
) -> Result<(Option<DxfGeometry>, &'a [Group<'a>]), String> {
    let flags = fields.flags(70)?;
    let supported = fields.flags(67)? == 0 && flags & (2 | 4 | 16 | 64) == 0;
    let spatial = flags & 8 != 0;
    let mut points = Vec::new();
    let mut bulges = Vec::new();
    let plane = if supported && !spatial {
        fields.ocs()?
    } else {
        Plane::world_xy()
    };
    let elevation = if supported && !spatial {
        fields.scaled(30, Some(0.0), scale)?
    } else {
        0.0
    };
    while let Some(EntityRecord {
        entity,
        fields: vertex,
        rest,
    }) = take_entity(remaining)?
    {
        if entity.is(0, "SEQEND") {
            if !supported {
                return Ok((None, rest));
            }
            let curve = polyline_curve(points, bulges, flags & 1 != 0, plane.normal())?;
            return Ok((Some(DxfGeometry::Curve(curve)), rest));
        }
        if !entity.is(0, "VERTEX") {
            break;
        }
        if supported {
            if points.len() == MAX_POLYLINE_VERTICES {
                return Err("Polyline exceeds 10,000 vertices.".into());
            }
            let x = vertex.scaled(10, None, scale)?;
            let y = vertex.scaled(20, None, scale)?;
            let point = if spatial {
                Vec3::new(x, y, vertex.scaled(30, Some(0.0), scale)?)
            } else {
                plane.point_at_3(x, y, elevation)
            };
            points.push(point);
            bulges.push(if spatial {
                0.0
            } else {
                vertex.number(42, Some(0.0))?
            });
        }
        remaining = rest;
    }
    Err("Polyline is missing its terminating SEQEND record.".into())
}

fn spline(fields: Fields<'_>, scale: f64) -> Result<Curve, String> {
    let degree = fields.flags(71)? as usize;
    let control_points = point_records(fields)
        .take(MAX_POLYLINE_VERTICES + 1)
        .map(|point| point.point(10, scale))
        .collect::<Result<Vec<_>, _>>()?;
    if control_points.len() > MAX_POLYLINE_VERTICES || degree > crate::curve::MAX_DEGREE {
        return Err("Spline exceeds the supported degree or control-point limit.".into());
    }
    let knots = spline_values(fields, 40)?;
    if fields.flags(72)? as usize != knots.len()
        || fields.flags(73)? as usize != control_points.len()
    {
        return Err("Spline knot or control-point count is invalid.".into());
    }
    checked_spline(degree, control_points, knots, spline_values(fields, 41)?)
}

fn spline_values(fields: Fields<'_>, code: i16) -> Result<Vec<f64>, String> {
    fields
        .0
        .iter()
        .filter(|group| group.code == code)
        .take(MAX_POLYLINE_VERTICES + crate::curve::MAX_DEGREE + 2)
        .map(|group| real(code, group.value))
        .collect()
}

fn checked_spline(
    degree: usize,
    control_points: Vec<Vec3>,
    knots: Vec<f64>,
    mut weights: Vec<f64>,
) -> Result<Curve, String> {
    if weights.is_empty() {
        weights.resize(control_points.len(), 1.0);
    }
    let curve = NurbsCurve {
        degree,
        control_points,
        weights,
        knots,
    };
    if !curve.has_valid_data()
        || curve.knots[curve.degree] >= curve.knots[curve.control_points.len()]
    {
        return Err("Spline needs valid knots, weights and a nonzero parameter domain.".into());
    }
    Ok(Curve::Nurbs(curve))
}

fn polyline_curve(
    points: Vec<Vec3>,
    bulges: Vec<f64>,
    closed: bool,
    normal: Vec3,
) -> Result<Curve, String> {
    if points.len() < 2 {
        return Err("Polyline needs at least two vertices.".into());
    }
    let edge_count = if closed {
        points.len()
    } else {
        points.len() - 1
    };
    if bulges[..edge_count].iter().all(|bulge| *bulge == 0.0) {
        return Ok(Curve::Polyline { points, closed });
    }
    let segments = (0..edge_count)
        .map(|i| {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            bulge_segment(a, b, normal, bulges[i])
        })
        .collect::<Result<Vec<_>, _>>()?;
    if let [segment] = segments.as_slice() {
        return Ok(segment.clone());
    }
    PolyCurve::new(segments, closed).map(Curve::PolyCurve)
}

fn bulge_segment(a: Vec3, b: Vec3, normal: Vec3, bulge: f64) -> Result<Curve, String> {
    let delta = b - a;
    let chord = delta.length();
    if chord == 0.0 {
        return Err("Polyline edge endpoints coincide.".into());
    }
    if bulge == 0.0 {
        return Ok(Curve::Line { a, b });
    }
    let offset = chord * (bulge.recip() - bulge) / 4.0;
    let origin = a + delta * 0.5 + normal.cross(delta / chord) * offset;
    let radius = a.distance(origin);
    if !radius.is_finite() || radius == 0.0 {
        return Err("Invalid bulged polyline edge.".into());
    }
    let x_axis = (a - origin) / radius;
    Ok(Curve::Arc {
        plane: Plane {
            origin,
            x_axis,
            y_axis: normal.cross(x_axis),
        },
        radius,
        start_angle: 0.0,
        end_angle: 4.0 * bulge.atan(),
    })
}

fn millimeters(code: u8) -> Result<f64, String> {
    const SURVEY_FOOT: f64 = 1_200_000.0 / 3937.0;
    const SCALES: [f64; 25] = [
        1.0,
        25.4,
        304.8,
        1_609_344.0,
        1.0,
        10.0,
        1_000.0,
        1e6,
        0.0000254,
        0.0254,
        914.4,
        1e-7,
        1e-6,
        1e-3,
        100.0,
        10_000.0,
        100_000.0,
        1e12,
        1.495978707e14,
        9.4607304725808e18,
        3.085_677_581_491_367e19,
        SURVEY_FOOT,
        SURVEY_FOOT / 12.0,
        SURVEY_FOOT * 3.0,
        SURVEY_FOOT * 5_280.0,
    ];
    SCALES
        .get(code as usize)
        .copied()
        .ok_or_else(|| format!("Unsupported DXF unit code {code}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawing(units: u8, entities: &str) -> String {
        format!("0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n{units}\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n")
    }

    #[test]
    fn dxf_imports_exact_tilted_full_and_trimmed_ellipses() {
        let ellipse = |name, start: f64, end: f64| {
            format!("0\nELLIPSE\n8\n{name}\n10\n1\n20\n2\n30\n3\n11\n0\n21\n0\n31\n4\n210\n0\n220\n1\n230\n0\n40\n0.5\n41\n{start}\n42\n{end}\n")
        };
        let whole = ellipse("Profile", 0.0, TAU);
        let trimmed = ellipse("Segment", 3.0 * TAU / 4.0, TAU / 4.0);
        let input = drawing(1, &(whole + &trimmed));
        let result = read_ascii(input.as_bytes()).unwrap();
        assert_eq!(result.skipped, 0);
        let [full, partial] = result.entities.as_slice() else {
            panic!("expected both ELLIPSE entities");
        };
        assert_eq!(full.layer, "Profile");
        assert_eq!(partial.layer, "Segment");
        let (DxfGeometry::Curve(full), DxfGeometry::Curve(partial)) =
            (&full.geometry, &partial.geometry)
        else {
            panic!("expected editable curves");
        };
        assert!(full.is_closed());
        assert!(!partial.is_closed());
        assert!(
            (full.area_properties().unwrap().0 - std::f64::consts::PI * 101.6 * 50.8).abs() < 1e-8
        );
        assert!(partial.point_at(0.0).distance(Vec3::new(-25.4, 50.8, 76.2)) < 1e-9);
        assert!(partial.point_at(0.5).distance(Vec3::new(25.4, 50.8, 177.8)) < 1e-9);
        assert!(partial.point_at(1.0).distance(Vec3::new(76.2, 50.8, 76.2)) < 1e-9);
        let Curve::Nurbs(spline) = partial else {
            panic!("expected an exact rational conic segment");
        };
        assert_eq!(spline.degree, 2);
        assert!(spline.weights.iter().any(|weight| *weight < 1.0));
        let invalid_ratio = input.replacen("40\n0.5", "40\n1.2", 1);
        assert!(
            matches!(read_ascii(invalid_ratio.as_bytes()), Err(error) if error.contains("minor-to-major ratio"))
        );
    }

    #[test]
    fn solid_hatch_import_preserves_holes_elevation_and_drawing_units() {
        let input = concat!(
            "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n1\n0\nENDSEC\n",
            "0\nSECTION\n2\nENTITIES\n0\nHATCH\n8\nFloors\n",
            "10\n0\n20\n0\n30\n2\n210\n0\n220\n1\n230\n0\n2\nSOLID\n70\n1\n71\n0\n91\n2\n",
            "92\n3\n72\n0\n73\n1\n93\n4\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n8\n10\n0\n20\n8\n97\n0\n",
            "92\n2\n72\n0\n73\n1\n93\n4\n10\n3\n20\n2\n10\n7\n20\n2\n10\n7\n20\n6\n10\n3\n20\n6\n97\n0\n",
            "75\n0\n76\n1\n98\n0\n0\nENDSEC\n0\nEOF\n",
        );
        let parsed = read_ascii(input.as_bytes()).unwrap();
        assert_eq!(parsed.skipped, 0);
        let [entity] = parsed.entities.as_slice() else {
            panic!("expected one HATCH");
        };
        assert_eq!(entity.layer, "Floors");
        let DxfGeometry::SolidHatch(fills) = &entity.geometry else {
            panic!("expected a solid fill");
        };
        let [mesh] = fills.as_slice() else {
            panic!("expected a filled region with a hole");
        };
        assert!((mesh.area() - 64.0 * 25.4f64.powi(2)).abs() < 1e-8);
        assert!(mesh.positions.iter().all(|p| (p.y - 50.8).abs() < 1e-9));
        let malformed = input.replacen("93\n4", "93\n5", 1);
        assert!(read_ascii(malformed.as_bytes()).is_err());
    }

    #[test]
    fn solid_hatch_import_uses_bulged_paths_and_skips_missing_patterns() {
        let input = concat!(
            "0\nSECTION\n2\nENTITIES\n",
            "0\nHATCH\n8\nBent\n10\n0\n20\n0\n30\n0\n2\nSOLID\n70\n1\n91\n1\n",
            "92\n3\n72\n1\n73\n1\n93\n2\n10\n-3\n20\n0\n42\n1\n10\n3\n20\n0\n42\n1\n97\n0\n75\n0\n76\n1\n98\n0\n",
            "0\nPOINT\n10\n0\n20\n0\n0\nENDSEC\n0\nEOF\n",
        );
        let drawing = read_ascii(input.as_bytes()).unwrap();
        let DxfGeometry::SolidHatch(fills) = &drawing.entities[0].geometry else {
            panic!("expected a filled circle with a bulged boundary");
        };
        assert!((fills[0].area() - 9.0 * std::f64::consts::PI).abs() < 0.05);
        let patterned = input.replacen("2\nSOLID\n70\n1", "2\nANSI31\n70\n0", 1);
        let drawing = read_ascii(patterned.as_bytes()).unwrap();
        assert_eq!(drawing.skipped, 1);
        assert_eq!(drawing.entities.len(), 1);
        assert!(matches!(
            drawing.entities[0].geometry,
            DxfGeometry::Point(_)
        ));
    }

    #[test]
    fn patterned_hatch_import_clips_continuous_families_in_the_object_plane() {
        let input = drawing(
            1,
            concat!(
                "0\nHATCH\n8\nFloors\n10\n0\n20\n0\n30\n2\n210\n0\n220\n1\n230\n0\n2\nCustom\n70\n0\n91\n2\n",
                "92\n3\n72\n0\n73\n1\n93\n4\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n8\n10\n0\n20\n8\n97\n0\n",
                "92\n18\n72\n0\n73\n1\n93\n4\n10\n3\n20\n2\n10\n7\n20\n2\n10\n7\n20\n6\n10\n3\n20\n6\n97\n0\n",
                "75\n0\n76\n2\n52\n45\n41\n2\n77\n0\n78\n2\n",
                "53\n0\n43\n0\n44\n1\n45\n3\n46\n2\n79\n0\n",
                "53\n90\n43\n1\n44\n0\n45\n-4\n46\n2\n79\n0\n",
                "47\n0.01\n98\n0\n0\nPOINT\n10\n0\n20\n0\n",
            ),
        );
        let parsed = read_ascii(input.as_bytes()).unwrap();
        assert_eq!(parsed.skipped, 0);
        let entity = &parsed.entities[0];
        assert_eq!(entity.layer, "Floors");
        let DxfGeometry::PatternHatch(lines) = &entity.geometry else {
            panic!("expected one collection of hatch lines");
        };
        assert_eq!(lines.len(), 10);
        let mut length = 0.0;
        for (i, line) in lines.iter().enumerate() {
            let DxfHatchMark::Stroke(Curve::Line { a, b }) = line else {
                panic!("expected a hatch line");
            };
            for point in [a, b] {
                assert!((point.y - 50.8).abs() < 1e-9);
                if i < 6 {
                    assert!((point.z / 25.4).round() as i32 % 2 == 1);
                } else {
                    assert!((point.x / 25.4).round() as i32 % 4 == -1);
                }
            }
            let center = (*a + *b) * (0.5 / 25.4);
            assert!(!((-7.0..-3.0).contains(&center.x) && (2.0..6.0).contains(&center.z)));
            length += a.distance(*b);
        }
        assert!((length - 52.0 * 25.4).abs() < 1e-8);

        let exported = write_ascii(&parsed.entities[..1]).unwrap();
        let exported = read_ascii(exported.as_bytes()).unwrap();
        assert_eq!(exported.entities.len(), 10);
        assert!(exported.entities.iter().all(|entity| {
            entity.layer == "Floors"
                && matches!(entity.geometry, DxfGeometry::Curve(Curve::Line { .. }))
        }));

        let wrong_count = input.replacen("78\n2", "78\n1", 1);
        assert!(
            matches!(read_ascii(wrong_count.as_bytes()), Err(error) if error.contains("pattern line count"))
        );
    }

    #[test]
    fn patterned_hatch_import_preserves_dash_phase_dots_and_holes() {
        let input = drawing(
            4,
            concat!(
                "0\nHATCH\n8\nDashed\n10\n0\n20\n0\n30\n3\n2\nCustom\n70\n0\n91\n2\n",
                "92\n3\n72\n0\n73\n1\n93\n4\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n8\n10\n0\n20\n8\n97\n0\n",
                "92\n18\n72\n0\n73\n1\n93\n4\n10\n3\n20\n2\n10\n7\n20\n2\n10\n7\n20\n6\n10\n3\n20\n6\n97\n0\n",
                "75\n0\n76\n2\n78\n1\n53\n0\n43\n1\n44\n5\n45\n1\n46\n-2\n79\n4\n49\n2\n49\n-1\n49\n0\n49\n-1\n",
                "98\n0\n0\nPOINT\n10\n0\n20\n0\n",
            ),
        );
        let parsed = read_ascii(input.as_bytes()).unwrap();
        assert_eq!(parsed.skipped, 0);
        let DxfGeometry::PatternHatch(marks) = &parsed.entities[0].geometry else {
            panic!("expected a dash-and-dot hatch");
        };
        let row = |y: f64| {
            let coordinate = |x: f64| (x * 1e9).round() / 1e9;
            let mut positions: Vec<_> = marks
                .iter()
                .filter_map(|mark| match mark {
                    DxfHatchMark::Stroke(Curve::Line { a, b }) if coordinate(a.y) == y => {
                        assert_eq!((coordinate(a.z), coordinate(b.z)), (3.0, 3.0));
                        Some((coordinate(a.x), coordinate(b.x)))
                    }
                    DxfHatchMark::Dot(point) if coordinate(point.y) == y => {
                        assert_eq!(coordinate(point.z), 3.0);
                        Some((coordinate(point.x), coordinate(point.x)))
                    }
                    _ => None,
                })
                .collect();
            positions.sort_by(|a, b| a.0.total_cmp(&b.0));
            positions
        };
        assert_eq!(row(3.0), [(1.0, 1.0), (2.0, 3.0), (7.0, 8.0), (9.0, 9.0)]);
        assert_eq!(row(5.0), [(0.0, 0.0), (1.0, 3.0), (8.0, 8.0), (9.0, 10.0)]);
        assert_eq!(
            row(7.0),
            [(0.0, 2.0), (3.0, 3.0), (4.0, 6.0), (7.0, 7.0), (8.0, 10.0)]
        );

        let exported = write_ascii(&parsed.entities[..1]).unwrap();
        let exported = read_ascii(exported.as_bytes()).unwrap();
        assert_eq!(exported.entities.len(), marks.len());
        assert!(exported.entities.iter().any(|entity| {
            entity.layer == "Dashed" && matches!(entity.geometry, DxfGeometry::Point(_))
        }));

        let malformed = input.replacen("79\n4", "79\n3", 1);
        assert!(
            matches!(read_ascii(malformed.as_bytes()), Err(error) if error.contains("dash count"))
        );
        let dense = input.replacen(
            "49\n2\n49\n-1\n49\n0\n49\n-1",
            "49\n1e-6\n49\n-1e-6\n49\n0\n49\n-1e-6",
            1,
        );
        let parsed = read_ascii(dense.as_bytes()).unwrap();
        assert_eq!(parsed.skipped, 1);
        assert!(matches!(
            parsed.entities.as_slice(),
            [DxfEntity {
                geometry: DxfGeometry::Point(_),
                ..
            }]
        ));
    }

    #[test]
    fn solid_hatch_imports_normal_outer_and_ignore_island_styles() {
        let rectangle = |flags, lo, hi| {
            format!("92\n{flags}\n72\n0\n73\n1\n93\n4\n10\n{lo}\n20\n{lo}\n10\n{hi}\n20\n{lo}\n10\n{hi}\n20\n{hi}\n10\n{lo}\n20\n{hi}\n97\n0\n")
        };
        let exterior = rectangle(3, 0, 10);
        let hole = rectangle(18, 2, 8);
        let island = rectangle(2, 4, 6);
        for (style, area, regions) in [(0, 68.0, 2), (1, 64.0, 1), (2, 100.0, 1)] {
            let input = drawing(4, &format!(
                "0\nHATCH\n8\nFloors\n10\n0\n20\n0\n30\n3\n2\nSOLID\n70\n1\n91\n3\n{island}{exterior}{hole}75\n{style}\n76\n1\n98\n0\n"
            ));
            let drawing = read_ascii(input.as_bytes()).unwrap();
            assert_eq!(drawing.skipped, 0);
            let DxfGeometry::SolidHatch(fills) = &drawing.entities[0].geometry else {
                panic!("expected a solid hatch");
            };
            assert_eq!(fills.len(), regions);
            assert!((fills.iter().map(Mesh::area).sum::<f64>() - area).abs() < 1e-9);
            assert!(fills
                .iter()
                .flat_map(|mesh| &mesh.positions)
                .all(|point| point.z == 3.0));
        }

        let no_relevant_paths = drawing(4, &format!(
            "0\nHATCH\n8\nFloors\n10\n0\n20\n0\n30\n3\n2\nSOLID\n70\n1\n91\n1\n{island}75\n2\n76\n1\n98\n0\n0\nPOINT\n10\n0\n20\n0\n"
        ));
        let drawing = read_ascii(no_relevant_paths.as_bytes()).unwrap();
        assert_eq!(drawing.skipped, 1);
        assert!(matches!(
            drawing.entities.as_slice(),
            [DxfEntity {
                geometry: DxfGeometry::Point(_),
                ..
            }]
        ));
    }

    #[test]
    fn solid_hatch_imports_mixed_edges_and_a_clockwise_circular_hole() {
        // A clockwise semicircle 180° to 0° has on-disk angles 180° to 360°.
        let input = drawing(4, concat!(
            "0\nHATCH\n8\nArched\n10\n0\n20\n0\n30\n2\n210\n0\n220\n1\n230\n0\n2\nSOLID\n70\n1\n91\n2\n",
            "92\n1\n93\n2\n72\n2\n10\n0\n20\n0\n40\n6\n50\n180\n51\n360\n73\n0\n",
            "72\n1\n10\n6\n20\n0\n11\n-6\n21\n0\n97\n0\n",
            "92\n0\n93\n1\n72\n2\n10\n0\n20\n2\n40\n1\n50\n0\n51\n360\n73\n0\n97\n0\n",
            "75\n0\n76\n1\n98\n0\n0\nPOINT\n10\n0\n20\n0\n",
        ));
        let drawing = read_ascii(input.as_bytes()).unwrap();
        assert_eq!(drawing.skipped, 0);
        let entity = &drawing.entities[0];
        assert_eq!(entity.layer, "Arched");
        let DxfGeometry::SolidHatch(fills) = &entity.geometry else {
            panic!("expected an arched solid fill");
        };
        let [mesh] = fills.as_slice() else {
            panic!("expected a filled region with a circular hole");
        };
        let expected = 17.0 * std::f64::consts::PI;
        assert!((mesh.area() - expected).abs() < 0.1, "{}", mesh.area());
        assert!(mesh
            .positions
            .iter()
            .all(|point| (point.y - 2.0).abs() < 1e-9 && point.z >= -1e-9));

        let wrong_count = input.replacen("93\n2", "93\n1", 1);
        assert!(
            matches!(read_ascii(wrong_count.as_bytes()), Err(error) if error.contains("edge count"))
        );
        let open_loop = input.replacen("11\n-6", "11\n-5", 1);
        assert!(
            matches!(read_ascii(open_loop.as_bytes()), Err(error) if error.contains("closed loop"))
        );
        let unsupported = input.replacen("72\n2", "72\n5", 1);
        let drawing = read_ascii(unsupported.as_bytes()).unwrap();
        assert_eq!(drawing.skipped, 1);
        assert!(matches!(
            drawing.entities.as_slice(),
            [DxfEntity {
                geometry: DxfGeometry::Point(_),
                ..
            }]
        ));
    }

    #[test]
    fn solid_hatch_imports_elliptic_edge_ray_angles_in_both_directions() {
        let angle = 0.5_f64.atan().to_degrees();
        let x = 4.0 * std::f64::consts::FRAC_1_SQRT_2;
        let y = 2.0 * std::f64::consts::FRAC_1_SQRT_2;
        for (first, last, ccw, chord_x) in [
            (angle, 180.0 - angle, 1, -x),
            (180.0 + angle, 360.0 - angle, 0, x),
        ] {
            let input = drawing(4, &format!(concat!(
                "0\nHATCH\n8\nElliptic\n10\n0\n20\n0\n30\n3\n2\nSOLID\n70\n1\n91\n1\n",
                "92\n1\n93\n2\n72\n3\n10\n0\n20\n0\n11\n4\n21\n0\n40\n0.5\n50\n{}\n51\n{}\n73\n{}\n",
                "72\n1\n10\n{}\n20\n{}\n11\n{}\n21\n{}\n97\n0\n75\n0\n76\n1\n98\n0\n",
            ), first, last, ccw, chord_x, y, -chord_x, y));
            let drawing = read_ascii(input.as_bytes()).unwrap();
            assert_eq!(drawing.skipped, 0);
            let DxfGeometry::SolidHatch(fills) = &drawing.entities[0].geometry else {
                panic!("expected an elliptical filled segment");
            };
            let [mesh] = fills.as_slice() else {
                panic!("expected one filled segment");
            };
            let exact_area = 4.0 * (std::f64::consts::FRAC_PI_2 - 1.0);
            assert!((mesh.area() - exact_area).abs() < 0.02, "{}", mesh.area());
            assert!(mesh
                .positions
                .iter()
                .all(|p| p.z == 3.0 && p.y >= y - 1e-10));
        }
    }

    #[test]
    fn solid_hatch_imports_rational_spline_edges_with_ocs_placement() {
        let weight = std::f64::consts::FRAC_1_SQRT_2;
        let input = drawing(4, &format!(concat!(
            "0\nHATCH\n8\nCurved fill\n10\n0\n20\n0\n30\n3\n210\n0\n220\n1\n230\n0\n2\nSOLID\n70\n1\n91\n1\n",
            "92\n1\n93\n2\n72\n4\n94\n2\n73\n1\n74\n0\n95\n6\n96\n3\n40\n0\n40\n0\n40\n0\n40\n1\n40\n1\n40\n1\n",
            "10\n5\n20\n0\n42\n1\n10\n5\n20\n5\n42\n{}\n10\n0\n20\n5\n42\n1\n97\n0\n",
            "72\n1\n10\n0\n20\n5\n11\n5\n21\n0\n97\n0\n75\n0\n76\n1\n98\n0\n0\nPOINT\n10\n0\n20\n0\n",
        ), weight));
        let drawing = read_ascii(input.as_bytes()).unwrap();
        assert_eq!(drawing.skipped, 0);
        assert_eq!(drawing.entities[0].layer, "Curved fill");
        let DxfGeometry::SolidHatch(fills) = &drawing.entities[0].geometry else {
            panic!("expected a filled rational spline boundary");
        };
        let [mesh] = fills.as_slice() else {
            panic!("expected one filled segment");
        };
        let expected_area = 25.0 * (std::f64::consts::FRAC_PI_4 - 0.5);
        assert!(
            (mesh.area() - expected_area).abs() < 0.03,
            "{}",
            mesh.area()
        );
        assert!(mesh
            .positions
            .iter()
            .all(|point| (point.y - 3.0).abs() < 1e-10));
        let invalid_count = input.replacen("96\n3", "96\n4", 1);
        assert!(
            matches!(read_ascii(invalid_count.as_bytes()), Err(error) if error.contains("control-point count"))
        );
        let missing_control_points = input.replacen("96\n3", "96\n0", 1);
        let drawing = read_ascii(missing_control_points.as_bytes()).unwrap();
        assert_eq!(drawing.skipped, 1);
        assert_eq!(drawing.entities.len(), 1);
    }

    #[test]
    fn dxf_converts_inches_and_resolves_world_and_object_coordinates() {
        let entities = "0\nPOINT\n8\nPins\n10\n1\n20\n2\n30\n3\n\
            0\nLINE\n10\n0\n20\n0\n11\n2\n21\n0\n\
            0\nCIRCLE\n10\n1\n20\n2\n30\n3\n40\n4\n210\n0\n220\n1\n230\n0\n\
            0\nARC\n10\n0\n20\n0\n40\n2\n50\n350\n51\n10\n\
            0\nPOINT\n67\n1\n10\n1\n20\n2\n0\nHATCH\n";
        let dxf = read_ascii(drawing(1, entities).as_bytes()).unwrap();
        assert_eq!(dxf.entities.len(), 4);
        assert_eq!(dxf.skipped, 2);
        assert_eq!(dxf.entities[0].layer, "Pins");
        let DxfGeometry::Point(point) = dxf.entities[0].geometry else {
            panic!("expected point")
        };
        assert!(point.distance(Vec3::new(25.4, 50.8, 76.2)) < 1e-9);
        let DxfGeometry::Curve(Curve::Line { a, b }) = dxf.entities[1].geometry else {
            panic!("expected line")
        };
        assert!((a.distance(b) - 50.8).abs() < 1e-9);
        let DxfGeometry::Curve(Curve::Circle { plane, radius }) = dxf.entities[2].geometry else {
            panic!("expected circle")
        };
        assert!(plane.origin.distance(Vec3::new(-25.4, 76.2, 50.8)) < 1e-9);
        assert_eq!(plane.normal(), Vec3::Y);
        assert!((radius - 101.6).abs() < 1e-9);
        let DxfGeometry::Curve(Curve::Arc {
            start_angle,
            end_angle,
            ..
        }) = dxf.entities[3].geometry
        else {
            panic!("expected arc")
        };
        assert!((end_angle - start_angle - 20_f64.to_radians()).abs() < 1e-12);
    }

    #[test]
    fn dxf_preserves_bulged_polyline_segments_and_elevation() {
        let entities = "0\nLWPOLYLINE\n90\n2\n70\n1\n38\n5\n10\n0\n20\n0\n42\n1\n10\n2\n20\n0\n";
        let dxf = read_ascii(drawing(4, entities).as_bytes()).unwrap();
        let DxfGeometry::Curve(Curve::PolyCurve(curve)) = &dxf.entities[0].geometry else {
            panic!("expected polycurve")
        };
        assert!(curve.is_closed());
        assert_eq!(curve.segments().len(), 2);
        assert!(
            curve.segments()[0]
                .point_at(0.5)
                .distance(Vec3::new(1.0, -1.0, 5.0))
                < 1e-12
        );
        let open = drawing(4, &entities.replace("70\n1", "70\n0"));
        assert!(matches!(
            read_ascii(open.as_bytes()).unwrap().entities[0].geometry,
            DxfGeometry::Curve(Curve::Arc { .. })
        ));
    }

    #[test]
    fn dxf_rejects_truncated_files_and_malformed_supported_entities() {
        assert!(read_ascii(b"0\nSECTION\n2\nENTITIES\n").is_err());
        assert!(read_ascii(drawing(4, "0\nTEXT\n").as_bytes()).is_err());
        assert!(
            read_ascii(drawing(4, "0\nLINE\n10\nNaN\n20\n0\n11\n2\n21\n0\n").as_bytes()).is_err()
        );
        assert!(read_ascii(
            drawing(4, "0\nLWPOLYLINE\n90\n5\n10\n0\n20\n0\n10\n2\n20\n0\n").as_bytes()
        )
        .is_err());
    }

    #[test]
    fn dxf_imports_aligned_and_rotated_dimensions_at_declared_scale() {
        let entities = concat!(
            "0\nDIMENSION\n8\nMeasures\n70\n33\n10\n-4\n20\n3\n13\n0\n23\n0\n14\n3\n24\n4\n",
            "0\nDIMENSION\n8\nMeasures\n70\n32\n10\n2\n20\n-2\n30\n2\n13\n2\n23\n0\n14\n2\n24\n3\n34\n4\n",
            "210\n1\n220\n0\n230\n0\n50\n90\n1\n<>\n",
            "0\nDIMENSION\n70\n34\n",
            "0\nDIMENSION\n70\n32\n1\nCustom label\n",
            "0\nDIMENSION\n70\n32\n52\n30\n",
        );
        let drawing = read_ascii(drawing(1, entities).as_bytes()).unwrap();
        assert_eq!(drawing.skipped, 3);
        assert_eq!(drawing.entities.len(), 2);
        assert!(drawing
            .entities
            .iter()
            .all(|entity| entity.layer == "Measures"));
        let DxfGeometry::LinearDimension(aligned) = &drawing.entities[0].geometry else {
            panic!("expected an aligned dimension");
        };
        assert!(aligned.plane.is_none());
        assert!((aligned.start.distance(aligned.end) - 127.0).abs() < 1e-9);
        let DxfGeometry::LinearDimension(rotated) = &drawing.entities[1].geometry else {
            panic!("expected a rotated dimension");
        };
        let plane = rotated.plane.unwrap();
        assert!(plane.origin.distance(Vec3::new(50.8, -50.8, 50.8)) < 1e-9);
        assert!(plane.x_axis.distance(Vec3::Z) < 1e-9);
        assert!(plane.normal().distance(Vec3::X) < 1e-9);
        assert!(((rotated.end - rotated.start).dot(plane.x_axis) - 101.6).abs() < 1e-9);
    }

    #[test]
    fn dxf_imports_attached_leaders_in_either_record_order() {
        let file = "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n1\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n\
            0\nMTEXT\n5\nAB\n8\nInternal label\n71\n4\n1\n검토\n\
            0\nLEADER\n8\nReview\n73\n0\n340\nab\n10\n1\n20\n2\n30\n3\n10\n4\n20\n6\n30\n7\n10\n5\n20\n6\n30\n7\n\
            0\nLEADER\n8\nReview\n73\n0\n340\nC2\n10\n0\n20\n0\n10\n0\n20\n2\n\
            0\nMTEXT\n5\nC2\n71\n6\n1\n좌측\n\
            0\nMTEXT\n5\nCD\n8\nIndependent\n10\n0\n20\n0\n40\n1\n1\nStandalone label\n\
            0\nLEADER\n340\nD0\n10\n0\n20\n0\n10\n2\n20\n2\n\
            0\nMTEXT\n5\nD0\n67\n1\n71\n4\n1\nPaper-space label\n\
            0\nLEADER\n72\n1\n340\nCD\n10\n0\n20\n0\n10\n1\n20\n1\n\
            0\nENDSEC\n0\nEOF\n";
        let drawing = read_ascii(file.as_bytes()).unwrap();
        assert_eq!(drawing.skipped, 3);
        assert_eq!(drawing.entities.len(), 3);
        let DxfGeometry::Leader(first) = &drawing.entities[0].geometry else {
            panic!("expected first editable leader");
        };
        assert_eq!(drawing.entities[0].layer, "Review");
        assert_eq!(first.text, "검토");
        assert_eq!(first.points.len(), 3);
        assert!(first.points[0].distance(Vec3::new(25.4, 50.8, 76.2)) < 1e-9);
        assert!(first.points[2].distance(Vec3::new(127.0, 152.4, 177.8)) < 1e-9);
        let DxfGeometry::Leader(second) = &drawing.entities[1].geometry else {
            panic!("expected second editable leader");
        };
        assert_eq!(second.text, "좌측");
        assert_eq!(second.points, [Vec3::ZERO, Vec3::new(0.0, 50.8, 0.0)]);
        let DxfGeometry::MultilineText(standalone) = &drawing.entities[2].geometry else {
            panic!("expected independent text");
        };
        assert_eq!(drawing.entities[2].layer, "Independent");
        assert_eq!(standalone.text, "Standalone label");
    }

    #[test]
    fn dxf_imports_signed_ordinates_from_world_and_tilted_datums() {
        let file = "0\nSECTION\n2\nENTITIES\n\
            0\nDIMENSION\n8\nDatums\n70\n102\n10\n1\n20\n2\n13\n-3\n23\n4\n14\n-1\n24\n9\n\
            0\nDIMENSION\n8\nDatums\n70\n102\n10\n4\n20\n7\n30\n7\n13\n4\n23\n7.122142527110503\n33\n2.5295323283720013\n14\n4\n24\n12.734151821589151\n34\n1.2901278572970538\n51\n-115\n210\n-1\n220\n0\n230\n0\n\
            0\nDIMENSION\n8\nDatums\n70\n38\n10\n2\n20\n6\n13\n5\n23\n4\n14\n9\n24\n5\n\
            0\nDIMENSION\n70\n38\n\
            0\nENDSEC\n0\nEOF\n";
        let drawing = read_ascii(file.as_bytes()).unwrap();
        assert_eq!(drawing.skipped, 1);
        assert_eq!(drawing.entities.len(), 3);
        for (index, (vertical, coordinate, normal)) in [
            (false, -4.0, Vec3::Z),
            (false, -4.0, -Vec3::X),
            (true, -2.0, Vec3::Z),
        ]
        .into_iter()
        .enumerate()
        {
            let entity = &drawing.entities[index];
            assert_eq!(entity.layer, "Datums");
            let DxfGeometry::OrdinateDimension(dimension) = &entity.geometry else {
                panic!("expected native ordinate");
            };
            assert_eq!(dimension.vertical, vertical);
            assert!(dimension.plane.normal().distance(normal) < 1e-9);
            let value = (dimension.feature - dimension.plane.origin).dot(dimension.axes().0);
            assert!((value - coordinate).abs() < 1e-9);
        }
    }

    #[test]
    fn dxf_imports_two_line_sectors_and_tilted_arc_placement() {
        let file = "0\nSECTION\n2\nENTITIES\n\
            0\nDIMENSION\n8\nDraft\n70\n34\n13\n2\n23\n0\n14\n5\n24\n0\n15\n2\n25\n2\n10\n4\n20\n4\n16\n3\n26\n1\n\
            0\nDIMENSION\n8\nDraft\n70\n34\n13\n10\n23\n20\n33\n32\n14\n10\n24\n20\n34\n35\n15\n10\n25\n22\n35\n32\n10\n10\n20\n24\n30\n34\n16\n-21\n26\n27\n36\n-10\n210\n-1\n220\n0\n230\n0\n\
            0\nDIMENSION\n8\nDraft\n70\n34\n13\n10\n23\n20\n33\n32\n14\n10\n24\n20\n34\n35\n15\n10\n25\n22\n35\n32\n10\n10\n20\n24\n30\n34\n16\n10\n26\n21\n36\n27\n210\n-1\n220\n0\n230\n0\n\
            0\nDIMENSION\n70\n34\n13\n2\n23\n0\n14\n5\n24\n0\n15\n2\n25\n2\n10\n5\n20\n2\n16\n3\n26\n1\n\
            0\nENDSEC\n0\nEOF\n";
        let drawing = read_ascii(file.as_bytes()).unwrap();
        assert_eq!(drawing.skipped, 1);
        assert_eq!(drawing.entities.len(), 3);
        for (entity, angle, apex) in [
            (0, 45.0, Vec3::ZERO),
            (1, 135.0, Vec3::new(10.0, 20.0, 30.0)),
            (2, 135.0, Vec3::new(10.0, 20.0, 30.0)),
        ] {
            let entity = &drawing.entities[entity];
            assert_eq!(entity.layer, "Draft");
            let DxfGeometry::AngularDimension(dimension) = &entity.geometry else {
                panic!("expected selected dimension sector");
            };
            let Some(Curve::Arc {
                end_angle, radius, ..
            }) = dimension.arc()
            else {
                panic!("expected angle geometry");
            };
            assert!(dimension.apex.distance(apex) < 1e-9);
            assert!((end_angle.to_degrees() - angle).abs() < 1e-9);
            assert!((radius - 10.0_f64.sqrt()).abs() < 1e-9);
        }
    }

    #[test]
    fn dxf_imports_ordered_angular_legs_with_tilt_and_reflex_sweep() {
        let file = "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n1\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n\
            0\nDIMENSION\n8\nAngles\n70\n37\n10\n10\n20\n24\n30\n34\n13\n10\n23\n20\n33\n33\n14\n10\n24\n23\n34\n30\n15\n10\n25\n20\n35\n30\n210\n-1\n220\n0\n230\n0\n\
            0\nDIMENSION\n8\nAngles\n70\n37\n10\n2\n20\n2\n13\n0\n23\n3\n14\n3\n24\n0\n15\n0\n25\n0\n\
            0\nDIMENSION\n70\n165\n0\nENDSEC\n0\nEOF\n";
        let drawing = read_ascii(file.as_bytes()).unwrap();
        assert_eq!(drawing.skipped, 1);
        assert_eq!(drawing.entities.len(), 2);
        for (entity, degrees) in drawing.entities.iter().zip([90.0, 270.0]) {
            assert_eq!(entity.layer, "Angles");
            let DxfGeometry::AngularDimension(dimension) = &entity.geometry else {
                panic!("expected a three-point angle");
            };
            let Some(Curve::Arc {
                radius, end_angle, ..
            }) = dimension.arc()
            else {
                panic!("expected an angular dimension arc");
            };
            assert!((end_angle.to_degrees() - degrees).abs() < 1e-9);
            assert!((radius - dimension.apex.distance(dimension.placement)).abs() < 1e-9);
        }
        let DxfGeometry::AngularDimension(tilted) = &drawing.entities[0].geometry else {
            unreachable!();
        };
        assert_eq!(tilted.normal, -Vec3::X);
        assert!(tilted.apex.distance(Vec3::new(254.0, 508.0, 762.0)) < 1e-9);
        assert!(tilted.placement.distance(Vec3::new(254.0, 609.6, 863.6)) < 1e-9);
        let DxfGeometry::AngularDimension(reflex) = &drawing.entities[1].geometry else {
            unreachable!();
        };
        assert!(reflex.placement.distance(Vec3::new(-50.8, -50.8, 0.0)) < 1e-9);
    }

    #[test]
    fn dxf_imports_radial_and_diameter_dimensions_with_an_object_space_label() {
        let entities = concat!(
            "0\nDIMENSION\n8\nCircles\n70\n36\n10\n1\n20\n2\n30\n3\n15\n1\n25\n5\n35\n7\n",
            "210\n1\n220\n0\n230\n0\n11\n5\n21\n2\n31\n1\n",
            "0\nDIMENSION\n8\nCircles\n70\n163\n10\n1\n20\n-1\n30\n-1\n15\n1\n25\n5\n35\n7\n",
            "210\n1\n220\n0\n230\n0\n11\n6\n21\n4\n31\n1\n",
        );
        let drawing = read_ascii(drawing(1, entities).as_bytes()).unwrap();
        assert_eq!(drawing.skipped, 0);
        assert_eq!(drawing.entities.len(), 2);
        for (entity, diameter, label) in [
            (&drawing.entities[0], false, Vec3::new(25.4, 127.0, 50.8)),
            (&drawing.entities[1], true, Vec3::new(25.4, 152.4, 101.6)),
        ] {
            assert_eq!(entity.layer, "Circles");
            let DxfGeometry::RadialDimension(dimension) = &entity.geometry else {
                panic!("expected radial dimension");
            };
            assert_eq!(dimension.diameter, diameter);
            assert!(dimension.center.distance(Vec3::new(25.4, 50.8, 76.2)) < 1e-9);
            assert!((dimension.center.distance(dimension.rim) - 127.0).abs() < 1e-9);
            assert!(dimension.label.distance(label) < 1e-9);
        }
    }

    #[test]
    fn dxf_round_trips_single_line_text_in_object_coordinates() {
        let entities = concat!(
            "0\nTEXT\n8\nLabels\n10\n1\n20\n2\n30\n3\n40\n2\n41\n1.5\n50\n90\n",
            "210\n0\n220\n1\n230\n0\n1\n\\U+D55C\\U+AE00 %%d %%p %%c %%% \\path\n",
            "0\nTEXT\n72\n2\n1\nRight justified\n",
        );
        let read = read_ascii(drawing(4, entities).as_bytes()).unwrap();
        let DxfGeometry::SingleLineText(text) = &read.entities[0].geometry else {
            panic!("expected baseline text");
        };
        assert_eq!(read.skipped, 1);
        assert_eq!(text.origin, Vec3::new(-1.0, 3.0, 2.0));
        assert!(text.right.distance(Vec3::Z * 3.0) < 1e-10);
        assert!(text.up.distance(Vec3::X * 2.0) < 1e-10);
        assert_eq!(text.text, "한글 ° ± Ø % \\path");
        let written = write_ascii(&read.entities).unwrap();
        assert!(written.contains("0\nTEXT\n"));
        let exported = read_ascii(written.as_bytes()).unwrap();
        let DxfGeometry::SingleLineText(saved) = &exported.entities[0].geometry else {
            panic!("expected exported baseline text");
        };
        assert_eq!(saved.origin, text.origin);
        assert_eq!(saved.text, text.text);
        assert!(saved.right.distance(text.right) < 1e-10);
        assert!(saved.up.distance(text.up) < 1e-10);
    }

    #[test]
    fn dxf_round_trips_multiline_hangul_and_tilted_plane_axes() {
        let text = format!("{}\nA {{B}} \\P", "한글".repeat(60));
        let input = DxfEntity {
            layer: "Labels".into(),
            geometry: DxfGeometry::MultilineText(DxfText {
                origin: Vec3::new(2.0, 4.0, 6.0),
                right: Vec3::Y * 2.5,
                up: Vec3::Z * 2.5,
                text: text.clone(),
            }),
        };
        let written = write_ascii(&[input]).unwrap();
        assert!(written.contains("0\nMTEXT\n"));
        assert!(written.contains("3\n한글"));
        let read = read_ascii(written.as_bytes()).unwrap();
        assert_eq!(read.skipped, 0);
        assert_eq!(read.entities[0].layer, "Labels");
        let DxfGeometry::MultilineText(actual) = &read.entities[0].geometry else {
            panic!("expected DXF multiline text");
        };
        assert_eq!(actual.origin, Vec3::new(2.0, 4.0, 6.0));
        assert_eq!(actual.right, Vec3::Y * 2.5);
        assert_eq!(actual.up, Vec3::Z * 2.5);
        assert_eq!(actual.text, text);
    }

    #[test]
    fn dxf_imports_plain_text_and_counts_non_default_layouts() {
        let entities = concat!(
            "0\nMTEXT\n8\nNotes\n10\n1\n20\n2\n30\n0\n40\n2\n50\n90\n",
            "1\n\\U+D55C\\U+AE00\\PSecond\n",
            "0\nMTEXT\n71\n5\n1\nCentered\n",
            "0\nMTEXT\n71\n1\n1\n{\\fArial|b1;Styled}\n",
        );
        let read = read_ascii(drawing(1, entities).as_bytes()).unwrap();
        assert_eq!(read.skipped, 2);
        let DxfGeometry::MultilineText(annotation) = &read.entities[0].geometry else {
            panic!("expected plain MTEXT");
        };
        assert_eq!(annotation.text, "한글\nSecond");
        assert_eq!(annotation.origin, Vec3::new(25.4, 50.8, 0.0));
        assert!(annotation.right.distance(Vec3::Y * 50.8) < 1e-10);
        assert!(annotation.up.distance(-Vec3::X * 50.8) < 1e-10);
    }

    #[test]
    fn dxf_round_trips_a_rational_spline_and_spatial_polyline() {
        let spline = Curve::Nurbs(NurbsCurve {
            degree: 2,
            control_points: vec![Vec3::X, Vec3::new(1., 1., 0.), Vec3::Y],
            weights: vec![1.0, 0.75, 1.0],
            knots: vec![0., 0., 0., 1., 1., 1.],
        });
        let path = Curve::Polyline {
            points: vec![Vec3::ZERO, Vec3::X, Vec3::new(1., 2., 3.)],
            closed: true,
        };
        let text = write_ascii(&[
            DxfEntity {
                layer: "Profiles".into(),
                geometry: DxfGeometry::Curve(spline.clone()),
            },
            DxfEntity {
                layer: "Spatial".into(),
                geometry: DxfGeometry::Curve(path.clone()),
            },
        ])
        .unwrap();
        let imported = read_ascii(text.as_bytes()).unwrap();
        assert_eq!(imported.skipped, 0);
        assert_eq!(imported.entities.len(), 2);
        let DxfGeometry::Curve(actual_spline) = &imported.entities[0].geometry else {
            panic!("expected spline")
        };
        assert_eq!(actual_spline, &spline);
        let DxfGeometry::Curve(actual_path) = &imported.entities[1].geometry else {
            panic!("expected spatial polyline")
        };
        assert_eq!(actual_path, &path);
        assert_eq!(imported.entities[1].layer, "Spatial");
    }

    #[test]
    fn legacy_dxf_polyline_preserves_elevation_and_counts_a_mesh_once() {
        let text = drawing(
            4,
            "0\nPOLYLINE\n70\n1\n30\n10\n\
            0\nVERTEX\n10\n0\n20\n0\n42\n-1\n0\nVERTEX\n10\n2\n20\n0\n0\nSEQEND\n\
            0\nPOLYLINE\n70\n16\n0\nVERTEX\n0\nVERTEX\n0\nSEQEND\n0\nPOINT\n10\n1\n20\n2\n",
        );
        let imported = read_ascii(text.as_bytes()).unwrap();
        assert_eq!(imported.skipped, 1);
        assert_eq!(imported.entities.len(), 2);
        let DxfGeometry::Curve(Curve::PolyCurve(curve)) = &imported.entities[0].geometry else {
            panic!("expected polycurve")
        };
        assert!(curve.is_closed());
        assert!(
            curve.segments()[0]
                .point_at(0.5)
                .distance(Vec3::new(1., 1., 10.))
                < 1e-12
        );
        let incomplete = drawing(4, "0\nPOLYLINE\n70\n8\n0\nVERTEX\n10\n0\n20\n0\n");
        assert!(
            matches!(read_ascii(incomplete.as_bytes()), Err(error) if error.contains("SEQEND"))
        );
    }
}
