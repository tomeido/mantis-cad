//! ASCII DXF model-space geometry.

use crate::{polycurve::PolyCurve, Curve, Plane, Vec3};
use std::f64::consts::TAU;

#[path = "dxf_export.rs"]
mod export;
pub use export::write_ascii;

pub const MAX_DXF_BYTES: usize = 32 * 1024 * 1024;
const MAX_GROUPS: usize = 1_000_000;
const MAX_ENTITIES: usize = 10_000;
const MAX_POLYLINE_VERTICES: usize = 10_000;

pub struct DxfDrawing {
    pub entities: Vec<DxfEntity>,
    pub skipped: usize,
}

pub struct DxfEntity {
    pub layer: String,
    pub geometry: DxfGeometry,
}

pub enum DxfGeometry {
    Point(Vec3),
    Curve(Curve),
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

/// Read editable model-space points, lines, circles, arcs and lightweight polylines.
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
    read_entities(entities.ok_or("DXF file has no ENTITIES section.")?, units)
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
        let value = lines
            .next()
            .ok_or("DXF group is missing its value.")?
            .trim();
        if code != 999 {
            groups.push(Group { code, value });
        }
    }
    Err("DXF file has too many group records.".into())
}

fn read_entities(mut groups: &[Group<'_>], scale: f64) -> Result<DxfDrawing, String> {
    let mut drawing = DxfDrawing {
        entities: Vec::new(),
        skipped: 0,
    };
    while let Some((entity, rest)) = groups.split_first() {
        if entity.code != 0 {
            return Err("Expected a DXF entity name.".into());
        }
        let end = rest
            .iter()
            .position(|group| group.code == 0)
            .unwrap_or(rest.len());
        let fields = Fields(&rest[..end]);
        if drawing.skipped + drawing.entities.len() == MAX_ENTITIES {
            return Err("DXF exceeds 10,000 drawing entities.".into());
        }
        let geometry = parse_entity(&entity.value.to_ascii_uppercase(), fields, scale)
            .map_err(|error| format!("DXF {}: {error}", entity.value))?;
        if let Some(geometry) = geometry {
            let layer = fields.get(8).unwrap_or("0").chars().take(64).collect();
            drawing.entities.push(DxfEntity { layer, geometry });
        } else {
            drawing.skipped += 1;
        }
        groups = &rest[end..];
    }
    if drawing.entities.is_empty() {
        return Err("DXF file contains no supported model-space geometry.".into());
    }
    Ok(drawing)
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

fn parse_entity(name: &str, fields: Fields<'_>, scale: f64) -> Result<Option<DxfGeometry>, String> {
    if fields.flags(67)? != 0 {
        return Ok(None);
    }
    let curve = match name {
        "POINT" => return Ok(Some(DxfGeometry::Point(fields.point(10, scale)?))),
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
        "LWPOLYLINE" => lightweight_polyline(fields, scale)?,
        _ => return Ok(None),
    };
    Ok(Some(DxfGeometry::Curve(curve)))
}

fn lightweight_polyline(fields: Fields<'_>, scale: f64) -> Result<Curve, String> {
    let plane = fields.ocs()?;
    let closed = fields.flags(70)? & 1 != 0;
    let z = fields.scaled(38, Some(0.0), scale)?;
    let mut points = Vec::new();
    let mut bulges = Vec::new();
    let mut remaining = fields.0;
    while let Some(start) = remaining.iter().position(|group| group.code == 10) {
        remaining = &remaining[start..];
        let end = remaining[1..]
            .iter()
            .position(|group| group.code == 10)
            .map_or(remaining.len(), |next| next + 1);
        let coords = Fields(&remaining[..end]);
        let x = coords.scaled(10, None, scale)?;
        let y = coords.scaled(20, None, scale)?;
        points.push(plane.point_at_3(x, y, z));
        bulges.push(coords.number(42, Some(0.0))?);
        if points.len() > MAX_POLYLINE_VERTICES {
            return Err("Lightweight polyline exceeds 10,000 vertices.".into());
        }
        remaining = &remaining[end..];
    }
    if points.len() < 2 || fields.get(90).is_some() && fields.flags(90)? as usize != points.len() {
        return Err("Lightweight polyline vertex count is invalid.".into());
    }
    let edge_count = if closed {
        points.len()
    } else {
        points.len() - 1
    };
    if bulges[..edge_count].iter().all(|bulge| *bulge == 0.0) {
        return Ok(Curve::Polyline { points, closed });
    }
    let normal = plane.normal();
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
}
