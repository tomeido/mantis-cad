use mantis_kernel::polycurve::PolyCurve;
use mantis_kernel::{Curve, NurbsCurve, Plane, Vec3};
use ttf_parser::{Face, OutlineBuilder};

pub(crate) const OUTLINE_FONT: &[u8] = include_bytes!("../assets/NanumGothic-Regular.ttf");
const MAX_CONTOURS: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum TextOutput {
    Annotation,
    Curves,
    Surface,
    Solid(f64),
}

impl TextOutput {
    pub(crate) fn command(self) -> &'static str {
        match self {
            Self::Annotation => "Text",
            Self::Curves => "TextObject",
            Self::Surface => "TextObject Surface",
            Self::Solid(_) => "TextObject Solid",
        }
    }
}

pub(crate) fn glyph_curves(
    text: &str,
    origin: Vec3,
    height: f64,
    mut plane: Plane,
) -> Result<Vec<Vec<Curve>>, String> {
    let text = mantis_graph::PlanarText::validate_text(text)?;
    let font = Face::parse(OUTLINE_FONT, 0).map_err(|error| error.to_string())?;
    let font_height = font
        .capital_height()
        .filter(|height| *height > 0)
        .map_or_else(|| f64::from(font.units_per_em()), f64::from);
    let character_scale = height / font_height;
    let row_height = f64::from(font.height()) + f64::from(font.line_gap().max(0));
    plane.origin = origin;
    let mut builder = GlyphOutlines {
        plane,
        scale: character_scale,
        position: [0.0; 2],
        start: Vec3::ZERO,
        current: Vec3::ZERO,
        segments: Vec::new(),
        curves: Vec::new(),
        error: None,
    };
    let mut previous = None;
    let mut glyphs = Vec::new();
    let mut contour_count = 0;
    for character in text.chars() {
        if character == '\n' {
            builder.position[0] = 0.0;
            builder.position[1] -= row_height;
            previous = None;
            continue;
        }
        let glyph = font
            .glyph_index(character)
            .ok_or_else(|| format!("The outline font has no glyph for '{character}'."))?;
        if let (Some(left), Some(kerning)) = (previous, font.tables().kern) {
            builder.position[0] += kerning
                .subtables
                .into_iter()
                .filter(|table| table.horizontal && !table.variable && !table.has_cross_stream)
                .filter_map(|table| table.glyphs_kerning(left, glyph))
                .map(f64::from)
                .sum::<f64>();
        }
        let outline = font.outline_glyph(glyph, &mut builder);
        if let Some(error) = builder.error.take() {
            return Err(error);
        }
        if outline.is_none() && !character.is_whitespace() {
            return Err(format!("The outline font has no curves for '{character}'."));
        }
        let advance = font
            .glyph_hor_advance(glyph)
            .ok_or_else(|| format!("The outline font has no advance for '{character}'."))?;
        builder.position[0] += f64::from(advance);
        previous = Some(glyph);
        if !builder.curves.is_empty() {
            contour_count += builder.curves.len();
            if contour_count > MAX_CONTOURS {
                return Err(format!("Text outline exceeds {MAX_CONTOURS} contours."));
            }
            glyphs.push(std::mem::take(&mut builder.curves));
        }
    }
    if glyphs.is_empty() {
        return Err("Enter text with at least one visible glyph.".into());
    }
    Ok(glyphs)
}

struct GlyphOutlines {
    plane: Plane,
    scale: f64,
    position: [f64; 2],
    start: Vec3,
    current: Vec3,
    segments: Vec<Curve>,
    curves: Vec<Curve>,
    error: Option<String>,
}

impl GlyphOutlines {
    fn point(&self, x: f32, y: f32) -> Vec3 {
        self.plane.point_at(
            (f64::from(x) + self.position[0]) * self.scale,
            (f64::from(y) + self.position[1]) * self.scale,
        )
    }

    fn line(&mut self, end: Vec3) {
        if self.current != end {
            self.segments.push(Curve::Line {
                a: self.current,
                b: end,
            });
        }
        self.current = end;
    }

    fn bezier(&mut self, controls: &[Vec3]) {
        if controls.iter().any(|point| *point != self.current) {
            let mut points = Vec::with_capacity(controls.len() + 1);
            points.push(self.current);
            points.extend_from_slice(controls);
            if let Some(curve) = NurbsCurve::from_points(&points, controls.len(), false) {
                self.segments.push(Curve::Nurbs(curve));
            }
        }
        if let Some(&end) = controls.last() {
            self.current = end;
        }
    }
}

impl OutlineBuilder for GlyphOutlines {
    fn move_to(&mut self, x: f32, y: f32) {
        if !self.segments.is_empty() {
            self.close();
        }
        self.start = self.point(x, y);
        self.current = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.line(self.point(x, y));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.bezier(&[self.point(x1, y1), self.point(x, y)]);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.bezier(&[self.point(x1, y1), self.point(x2, y2), self.point(x, y)]);
    }

    fn close(&mut self) {
        self.line(self.start);
        let mut segments = std::mem::take(&mut self.segments);
        if segments.is_empty() || self.error.is_some() {
            return;
        }
        if segments.len() == 1 && segments[0].is_closed() {
            self.curves.push(segments.remove(0));
        } else {
            match PolyCurve::new(segments, true) {
                Ok(curve) => self.curves.push(Curve::PolyCurve(curve)),
                Err(error) => self.error = Some(format!("A font contour is invalid: {error}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planar_glyph_regions_preserve_a_ring_hole_and_fill_hangul_separately() {
        let plane = Plane::world_xy();
        let glyphs = glyph_curves("O 한글", Vec3::ZERO, 2.0, plane).unwrap();
        let regions: Vec<_> = glyphs
            .iter()
            .map(|glyph| mantis_kernel::ops::planar_regions(glyph, 64).unwrap())
            .collect();
        assert_eq!(regions.len(), 3);
        assert_eq!(regions[0].len(), 1);
        let outer_area = glyphs[0]
            .iter()
            .map(|contour| {
                mantis_kernel::ops::planar_surface(contour, 64)
                    .unwrap()
                    .area()
            })
            .fold(0.0_f64, f64::max);
        let ring_area = regions[0][0].area();
        assert!(ring_area > 0.0 && ring_area < outer_area * 0.9);
        for glyph in regions {
            assert!(!glyph.is_empty());
            assert!(glyph.iter().all(|mesh| mesh.area() > 0.0));
        }
    }

    #[test]
    fn text_outlines_keep_closed_holes_and_exact_curve_segments_on_the_chosen_plane() {
        let plane = Plane {
            origin: Vec3::ZERO,
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let origin = Vec3::new(5.0, 2.0, 3.0);
        let ring = glyph_curves("O", origin, 2.0, plane).unwrap();
        assert_eq!(ring.len(), 1);
        assert_eq!(ring[0].len(), 2);
        let glyphs = glyph_curves("O 한글", origin, 2.0, plane).unwrap();
        assert_eq!(glyphs.len(), 3);
        let outline: Vec<_> = glyphs.into_iter().flatten().collect();
        assert!(outline.len() > ring[0].len());
        assert!(outline.iter().all(|curve| curve.is_closed()
            && curve.bbox().min.x == 5.0
            && curve.bbox().max.x == 5.0));
        assert!(outline.iter().any(|curve| {
            matches!(curve, Curve::PolyCurve(outline)
                if outline.segments().iter().any(|segment| matches!(segment, Curve::Nurbs(_))))
        }));
        assert!(glyph_curves("🛰", origin, 2.0, plane).is_err());
    }
}
