use super::{real, Fields};
use crate::{
    ops::{planar_hatch_families, HatchFamily},
    Curve, Plane, Vec3,
};

// A source HATCH becomes one application geometry collection.
const MAX_MARKS: usize = 1024;
const COUNT_ERROR: &str = "Hatch pattern line count does not match its declaration.";

pub enum DxfHatchMark {
    Stroke(Curve),
    Dot(Vec3),
}

pub(super) struct HatchPattern(Vec<PatternFamily>);

struct PatternFamily {
    line: HatchFamily,
    dashes: Option<HatchDashes>,
}

struct HatchDashes {
    direction: Vec3,
    row_step: f64,
    period: f64,
    marks: Vec<(f64, f64)>,
}

impl HatchPattern {
    pub(super) fn parse(
        fields: Fields<'_>,
        plane: Plane,
        scale: f64,
    ) -> Result<Option<Self>, String> {
        let count = fields.flags(78)? as usize;
        if !(1..=32).contains(&count) {
            return Ok(None);
        }
        let start = fields
            .0
            .iter()
            .position(|group| group.code == 78)
            .ok_or("Hatch is missing its pattern line count.")?;
        let mut lines = &fields.0[start + 1..];
        let end = lines
            .iter()
            .position(|group| matches!(group.code, 47 | 98 | 450 | 1001))
            .unwrap_or(lines.len());
        lines = &lines[..end];
        let mut families = Vec::with_capacity(count);
        for _ in 0..count {
            let (first, remaining) = lines
                .split_first()
                .filter(|(group, _)| group.code == 53)
                .ok_or(COUNT_ERROR)?;
            let end = remaining
                .iter()
                .position(|group| group.code == 53)
                .map_or(lines.len(), |index| index + 1);
            let (line, rest) = lines.split_at(end);
            lines = rest;
            let angle = real(53, first.value)?.rem_euclid(360.0).to_radians();
            let Some(family) = PatternFamily::parse(Fields(line), plane, angle, scale)? else {
                return Ok(None);
            };
            families.push(family);
        }
        if !lines.is_empty() {
            return Err(COUNT_ERROR.into());
        }
        Ok(Some(Self(families)))
    }

    pub(super) fn clip(self, boundaries: &[Curve]) -> Result<Option<Vec<DxfHatchMark>>, String> {
        let families = self.0.iter().map(|family| family.line).collect::<Vec<_>>();
        let strokes = planar_hatch_families(boundaries, &families, 64)?;
        let mut output = Vec::new();
        for (index, stroke) in strokes {
            let family = &self.0[index];
            if let Some(dashes) = &family.dashes {
                let Curve::Line { a, b } = stroke else {
                    unreachable!("planar hatch clipping emits straight lines");
                };
                if !dashes.append(a, b, family.line, &mut output) {
                    return Ok(None);
                }
            } else {
                if output.len() == MAX_MARKS {
                    return Ok(None);
                }
                output.push(DxfHatchMark::Stroke(stroke));
            }
        }
        Ok((!output.is_empty()).then_some(output))
    }
}

impl PatternFamily {
    fn parse(
        line: Fields<'_>,
        plane: Plane,
        angle: f64,
        scale: f64,
    ) -> Result<Option<Self>, String> {
        let (sin, cos) = angle.sin_cos();
        let origin = plane.point_at(line.scaled(43, None, scale)?, line.scaled(44, None, scale)?);
        let offset_x = line.scaled(45, None, scale)?;
        let offset_y = line.scaled(46, None, scale)?;
        let transverse = offset_y * cos - offset_x * sin;
        let spacing = transverse.abs();
        if spacing <= offset_x.hypot(offset_y) * 1e-12 {
            return Ok(None);
        }
        let family = HatchFamily {
            spacing,
            angle,
            reference: Plane { origin, ..plane },
        };
        let count = line.flags(79)? as usize;
        if count > 32 {
            return Ok(None);
        }
        let mut lengths = line.0.iter().filter(|group| group.code == 49);
        let mut period = 0.0;
        let mut marks = Vec::with_capacity(count);
        for _ in 0..count {
            let group = lengths
                .next()
                .ok_or("Hatch dash count does not match its declaration.")?;
            let length = real(49, group.value)? * scale;
            if length.abs() > 1e12 {
                return Err("Hatch dash length exceeds the supported coordinate range.".into());
            }
            if length >= 0.0 {
                marks.push((period, length));
            }
            period += length.abs();
        }
        if lengths.next().is_some() {
            return Err("Hatch dash count does not match its declaration.".into());
        }
        if count != 0 && period == 0.0 {
            return Ok(None);
        }
        let dashes = (count != 0).then_some(HatchDashes {
            direction: plane.x_axis * cos + plane.y_axis * sin,
            row_step: (offset_x * cos + offset_y * sin) * transverse.signum(),
            period,
            marks,
        });
        Ok(Some(Self {
            line: family,
            dashes,
        }))
    }
}

impl HatchDashes {
    fn append(
        &self,
        a: Vec3,
        b: Vec3,
        family: HatchFamily,
        output: &mut Vec<DxfHatchMark>,
    ) -> bool {
        let relative = a - family.reference.origin;
        let across = family.reference.normal().cross(self.direction);
        let row = (relative.dot(across) / family.spacing).round();
        let start = relative.dot(self.direction);
        let width = (b - a).dot(self.direction);
        let tolerance = (width * 1e-12).max(1e-12);
        let phase = (row * self.row_step - start).rem_euclid(self.period);

        for &(offset, length) in &self.marks {
            // Start with the previous cycle so a dash crossing the clipped start is retained.
            let first = (phase + offset).rem_euclid(self.period) - self.period;
            let repeats = ((width + tolerance - first) / self.period).floor() + 1.0;
            if !repeats.is_finite() || repeats > (MAX_MARKS + 2) as f64 {
                return false;
            }
            for repeat in 0..repeats as usize {
                let from = first + repeat as f64 * self.period;
                let mark = if length == 0.0 && from >= -tolerance && from <= width + tolerance {
                    DxfHatchMark::Dot(a + self.direction * from.clamp(0.0, width))
                } else {
                    let to = (from + length).min(width);
                    let from = from.max(0.0);
                    if to - from <= tolerance {
                        continue;
                    }
                    DxfHatchMark::Stroke(Curve::Line {
                        a: a + self.direction * from,
                        b: a + self.direction * to,
                    })
                };
                if output.len() == MAX_MARKS {
                    return false;
                }
                output.push(mark);
            }
        }
        true
    }
}
