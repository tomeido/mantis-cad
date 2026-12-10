use super::{object_plane, DxfText, Writer, MAX_DXF_BYTES};
use crate::{
    dxf::{DxfAngularDimension, DxfLinearDimension, DxfOrdinateDimension, DxfRadialDimension},
    Curve, Plane, Vec3,
};

#[derive(Clone, Copy)]
pub(super) enum DimensionPicture<'a> {
    Linear(&'a DxfLinearDimension),
    Radial(&'a DxfRadialDimension),
    Angular(&'a DxfAngularDimension),
    Ordinate(&'a DxfOrdinateDimension),
}

pub(super) struct BlockRecord {
    name: String,
    handle: usize,
}

impl BlockRecord {
    pub(super) fn new(writer: &mut Writer, name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            handle: writer.take_handle(),
        }
    }
}

struct DimensionGraphic {
    plane: Plane,
    ends: [Vec3; 2],
    center: Vec3,
    height: f64,
    length: f64,
}

impl DimensionGraphic {
    fn new(dimension: &DxfLinearDimension) -> Result<Self, String> {
        let plane = match dimension.plane {
            Some(plane) => plane,
            None => Plane::from_points(dimension.start, dimension.end, dimension.placement)
                .ok_or("An aligned DXF dimension needs distinct points and a line offset.")?,
        };
        if !plane.origin.is_finite()
            || !plane.x_axis.is_finite()
            || !plane.y_axis.is_finite()
            || (plane.x_axis.length() - 1.0).abs() > 1e-8
            || (plane.y_axis.length() - 1.0).abs() > 1e-8
            || plane.x_axis.dot(plane.y_axis).abs() > 1e-8
        {
            return Err("A DXF dimension needs orthonormal axes.".into());
        }
        let height = (dimension.placement - plane.origin).dot(plane.y_axis);
        let ends = [dimension.start, dimension.end]
            .map(|point| plane.point_at((point - plane.origin).dot(plane.x_axis), height));
        let length = ends[0].distance(ends[1]);
        if !length.is_finite() || length <= 1e-9 {
            return Err("A DXF dimension must have a nonzero measured length.".into());
        }
        let height = (length * 0.07).clamp(1e-8, 5.0);
        let center = ends[0].lerp(ends[1], 0.5) + plane.y_axis * height;
        Ok(Self {
            plane,
            ends,
            center,
            height,
            length,
        })
    }
}

fn measurement_label(length: f64) -> String {
    if length != 0.0 && length.abs() < 0.001 {
        format!("{length:.3e}")
    } else {
        format!("{length:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}

struct RadialGraphic {
    frame: Plane,
    radius: f64,
    measured: f64,
    opposite: Vec3,
}

impl RadialGraphic {
    fn new(dimension: &DxfRadialDimension) -> Result<Self, String> {
        let radius = dimension.center.distance(dimension.rim);
        if !radius.is_finite() || radius <= 1e-9 || !dimension.label.is_finite() {
            return Err(
                "A DXF radial dimension needs a positive radius and a finite label position."
                    .into(),
            );
        }
        let x_axis = (dimension.rim - dimension.center) / radius;
        let toward_label = dimension.label - dimension.center;
        let side = toward_label - x_axis * toward_label.dot(x_axis);
        let y_axis = if side.length() > 1e-9 {
            side.normalized()
        } else {
            Plane::from_normal(Vec3::ZERO, x_axis).x_axis
        };
        let frame = Plane {
            origin: dimension.center,
            x_axis,
            y_axis,
        };
        let measured = if dimension.diameter {
            radius * 2.0
        } else {
            radius
        };
        let opposite = if dimension.diameter {
            dimension.center + (dimension.center - dimension.rim)
        } else {
            dimension.center
        };
        Ok(Self {
            frame,
            radius,
            measured,
            opposite,
        })
    }
}

fn ordinate_ocs(dimension: &DxfOrdinateDimension) -> Result<Plane, String> {
    if !dimension.is_valid() {
        return Err(
            "A DXF ordinate dimension needs a valid plane and distinct leader points.".into(),
        );
    }
    object_plane(dimension.plane.normal())
}

fn angular_graphic(dimension: &DxfAngularDimension) -> Result<(Curve, Plane), String> {
    let arc = dimension.arc().ok_or(
        "A DXF angular dimension needs coplanar legs, a nonzero sweep, and a positive radius.",
    )?;
    Ok((arc, object_plane(dimension.normal)?))
}

fn from_world(plane: Plane, point: Vec3) -> Vec3 {
    Vec3::new(
        point.dot(plane.x_axis),
        point.dot(plane.y_axis),
        point.dot(plane.normal()),
    )
}

impl Writer {
    pub(super) fn block_record_table(&mut self, blocks: &[BlockRecord]) {
        self.group(0, "TABLE");
        self.group(2, "BLOCK_RECORD");
        let table_handle = self.take_handle();
        self.group(5, format_args!("{table_handle:X}"));
        self.group(100, "AcDbSymbolTable");
        self.group(70, blocks.len());
        for block in blocks {
            self.group(0, "BLOCK_RECORD");
            self.group(5, format_args!("{:X}", block.handle));
            self.group(330, format_args!("{table_handle:X}"));
            self.group(100, "AcDbSymbolTableRecord");
            self.group(100, "AcDbBlockTableRecord");
            self.group(2, &block.name);
            self.group(70, 0);
            self.group(280, 1);
            self.group(281, 0);
        }
        self.group(0, "ENDTAB");
        self.group(0, "TABLE");
        self.group(2, "DIMSTYLE");
        let style_table = self.take_handle();
        self.group(5, format_args!("{style_table:X}"));
        self.group(100, "AcDbSymbolTable");
        self.group(70, 1);
        self.group(0, "DIMSTYLE");
        let default_style = self.take_handle();
        self.group(105, format_args!("{default_style:X}"));
        self.group(330, format_args!("{style_table:X}"));
        self.group(100, "AcDbSymbolTableRecord");
        self.group(100, "AcDbDimStyleTableRecord");
        self.group(2, "Standard");
        self.group(70, 0);
        self.group(0, "ENDTAB");
    }

    pub(super) fn write_blocks(
        &mut self,
        blocks: &[BlockRecord],
        dimensions: &[DimensionPicture<'_>],
    ) -> Result<(), String> {
        self.group(0, "SECTION");
        self.group(2, "BLOCKS");
        for (i, block) in blocks.iter().enumerate() {
            self.owner = Some(block.handle);
            self.entity("BLOCK", "0", "AcDbBlockBegin");
            self.group(2, &block.name);
            self.group(70, usize::from(i >= 2));
            self.point(10, Vec3::ZERO)?;
            self.group(3, &block.name);
            self.group(1, "");
            if let Some(picture) = i.checked_sub(2).and_then(|index| dimensions.get(index)) {
                match picture {
                    DimensionPicture::Linear(dimension) => self.dimension_picture(dimension)?,
                    DimensionPicture::Radial(dimension) => self.radial_picture(dimension)?,
                    DimensionPicture::Angular(dimension) => self.angular_picture(dimension)?,
                    DimensionPicture::Ordinate(dimension) => self.ordinate_picture(dimension)?,
                }
            }
            self.entity("ENDBLK", "0", "AcDbBlockEnd");
            if self.text.len() > MAX_DXF_BYTES {
                return Err("DXF file exceeds 32 MiB.".into());
            }
        }
        self.group(0, "ENDSEC");
        self.owner = Some(blocks[0].handle);
        Ok(())
    }

    fn dimension_picture(&mut self, dimension: &DxfLinearDimension) -> Result<(), String> {
        let graphic = DimensionGraphic::new(dimension)?;
        let ocs = object_plane(graphic.plane.normal())?;
        let local = |point| from_world(ocs, point);
        let [first, second] = graphic.ends;
        let direction = (second - first) / graphic.length;
        let arrow_size = graphic.height.min(graphic.length * 0.2);
        let arrow_offset = graphic.plane.y_axis * (arrow_size * 0.3);
        self.picture_line(ocs, dimension.start, first)?;
        self.picture_line(ocs, dimension.end, second)?;
        self.picture_line(ocs, first, second)?;
        self.picture_arrow(ocs, first, direction * arrow_size, arrow_offset)?;
        self.picture_arrow(ocs, second, -direction * arrow_size, arrow_offset)?;
        let label = measurement_label(graphic.length);
        let baseline = graphic.center
            - graphic.plane.x_axis * (label.chars().count() as f64 * graphic.height * 0.3)
            - graphic.plane.y_axis * (graphic.height * 0.5);
        self.single_line_text(
            "0",
            &DxfText {
                origin: local(baseline),
                right: local(graphic.plane.x_axis) * graphic.height,
                up: local(graphic.plane.y_axis) * graphic.height,
                text: label,
            },
        )
    }

    fn picture_line(&mut self, frame: Plane, from: Vec3, to: Vec3) -> Result<(), String> {
        if from == to {
            return Ok(());
        }
        self.curve(
            "0",
            &Curve::Line {
                a: from_world(frame, from),
                b: from_world(frame, to),
            },
        )
    }

    fn picture_arrow(
        &mut self,
        frame: Plane,
        tip: Vec3,
        inward: Vec3,
        side: Vec3,
    ) -> Result<(), String> {
        let base = tip + inward;
        self.picture_line(frame, tip, base + side)?;
        self.picture_line(frame, tip, base - side)
    }

    fn radial_picture(&mut self, dimension: &DxfRadialDimension) -> Result<(), String> {
        let graphic = RadialGraphic::new(dimension)?;
        let frame = graphic.frame;
        let ocs = object_plane(frame.normal())?;
        let height = (graphic.measured * 0.07).clamp(1e-8, 5.0);
        let arrow_size = height.min(graphic.radius * 0.2);
        let arrow_offset = frame.y_axis * (arrow_size * 0.3);
        self.picture_line(ocs, graphic.opposite, dimension.rim)?;
        self.picture_line(ocs, dimension.rim, dimension.label)?;
        self.picture_arrow(ocs, dimension.rim, -frame.x_axis * arrow_size, arrow_offset)?;
        if dimension.diameter {
            self.picture_arrow(
                ocs,
                graphic.opposite,
                frame.x_axis * arrow_size,
                arrow_offset,
            )?;
        }
        let prefix = if dimension.diameter { "Ø" } else { "R" };
        let label = format!("{prefix}{}", measurement_label(graphic.measured));
        let baseline = dimension.label
            - frame.x_axis * (label.chars().count() as f64 * height * 0.3)
            - frame.y_axis * (height * 0.5);
        self.single_line_text(
            "0",
            &DxfText {
                origin: from_world(ocs, baseline),
                right: from_world(ocs, frame.x_axis) * height,
                up: from_world(ocs, frame.y_axis) * height,
                text: label,
            },
        )
    }

    fn ordinate_picture(&mut self, dimension: &DxfOrdinateDimension) -> Result<(), String> {
        let ocs = ordinate_ocs(dimension)?;
        let (axis, transverse) = dimension.axes();
        let offset = dimension.placement - dimension.feature;
        let bend = dimension.feature + transverse * offset.dot(transverse);
        self.picture_line(ocs, dimension.feature, bend)?;
        self.picture_line(ocs, bend, dimension.placement)?;

        let coordinate = (dimension.feature - dimension.plane.origin).dot(axis);
        let text = measurement_label(if dimension.absolute_label {
            coordinate.abs()
        } else {
            coordinate
        });
        let height = (offset.length() * 0.12).clamp(1e-8, 5.0);
        let right = dimension.plane.x_axis;
        let up = dimension.plane.y_axis;
        let baseline = dimension.placement - right * (text.chars().count() as f64 * height * 0.3)
            + up * (height * 0.2);
        self.single_line_text(
            "0",
            &DxfText {
                origin: from_world(ocs, baseline),
                right: from_world(ocs, right) * height,
                up: from_world(ocs, up) * height,
                text,
            },
        )
    }

    pub(super) fn ordinate_dimension(
        &mut self,
        layer: &str,
        dimension: &DxfOrdinateDimension,
        block: &BlockRecord,
    ) -> Result<(), String> {
        let ocs = ordinate_ocs(dimension)?;
        let x_axis = dimension.plane.x_axis;
        let horizontal = -x_axis
            .dot(ocs.y_axis)
            .atan2(x_axis.dot(ocs.x_axis))
            .to_degrees();
        self.entity("DIMENSION", layer, "AcDbDimension");
        self.group(2, &block.name);
        self.point(10, dimension.plane.origin)?;
        self.point(11, from_world(ocs, dimension.placement))?;
        self.group(70, if dimension.vertical { 38 } else { 102 });
        self.group(3, "Standard");
        self.group(51, horizontal);
        self.point(210, ocs.normal())?;
        self.group(100, "AcDbOrdinateDimension");
        self.point(13, dimension.feature)?;
        self.point(14, dimension.placement)?;
        Ok(())
    }

    fn angular_picture(&mut self, dimension: &DxfAngularDimension) -> Result<(), String> {
        let (arc, ocs) = angular_graphic(dimension)?;
        let Curve::Arc {
            radius, end_angle, ..
        } = arc
        else {
            unreachable!("angular graphics always contain an arc");
        };
        let normal = ocs.normal();
        let from = arc.point_at(0.0);
        let to = arc.point_at(1.0);
        self.picture_line(ocs, dimension.first, from)?;
        self.picture_line(ocs, dimension.second, to)?;
        let local_frame = Plane {
            origin: from_world(ocs, dimension.apex),
            x_axis: from_world(ocs, (from - dimension.apex).normalized()),
            y_axis: from_world(ocs, normal.cross((from - dimension.apex).normalized())),
        };
        self.curve(
            "0",
            &Curve::Arc {
                plane: local_frame,
                radius,
                start_angle: 0.0,
                end_angle,
            },
        )?;
        let height = (radius * 0.12).clamp(1e-8, 5.0);
        let arrow = height.min(radius * end_angle * 0.2);
        for (point, sign) in [(from, 1.0), (to, -1.0)] {
            let radial = (point - dimension.apex).normalized();
            let tangent = normal.cross(radial);
            self.picture_arrow(ocs, point, tangent * (sign * arrow), radial * (arrow * 0.3))?;
        }

        let label = format!("{}°", measurement_label(end_angle.to_degrees()));
        let center = arc.point_at(0.5);
        let up = (center - dimension.apex).normalized();
        let right = up.cross(normal);
        let origin =
            center - right * (label.chars().count() as f64 * height * 0.3) + up * (height * 0.2);
        self.single_line_text(
            "0",
            &DxfText {
                origin: from_world(ocs, origin),
                right: from_world(ocs, right) * height,
                up: from_world(ocs, up) * height,
                text: label,
            },
        )
    }

    pub(super) fn angular_dimension(
        &mut self,
        layer: &str,
        dimension: &DxfAngularDimension,
        block: &BlockRecord,
    ) -> Result<(), String> {
        let (arc, ocs) = angular_graphic(dimension)?;
        let center = arc.point_at(0.5);
        self.entity("DIMENSION", layer, "AcDbDimension");
        self.group(2, &block.name);
        self.point(10, center)?;
        self.point(11, from_world(ocs, center))?;
        self.group(70, 37);
        self.group(3, "Standard");
        self.point(210, ocs.normal())?;
        self.group(100, "AcDb3PointAngularDimension");
        self.point(13, dimension.first)?;
        self.point(14, dimension.second)?;
        self.point(15, dimension.apex)?;
        Ok(())
    }

    pub(super) fn radial_dimension(
        &mut self,
        layer: &str,
        dimension: &DxfRadialDimension,
        block: &BlockRecord,
    ) -> Result<(), String> {
        let graphic = RadialGraphic::new(dimension)?;
        let normal = graphic.frame.normal();
        let ocs = object_plane(normal)?;
        self.entity("DIMENSION", layer, "AcDbDimension");
        self.group(2, &block.name);
        self.point(10, graphic.opposite)?;
        self.point(11, from_world(ocs, dimension.label))?;
        // Bit 32 marks the anonymous picture; bit 128 preserves the explicit label position.
        let kind = if dimension.diameter { 3 } else { 4 };
        self.group(70, kind | 32 | 128);
        self.group(3, "Standard");
        self.group(42, graphic.measured);
        self.point(210, normal)?;
        self.group(
            100,
            if dimension.diameter {
                "AcDbDiametricDimension"
            } else {
                "AcDbRadialDimension"
            },
        );
        self.point(15, dimension.rim)?;
        self.group(40, (dimension.label - dimension.rim).length());
        Ok(())
    }

    pub(super) fn linear_dimension(
        &mut self,
        layer: &str,
        dimension: &DxfLinearDimension,
        block: &BlockRecord,
    ) -> Result<(), String> {
        let graphic = DimensionGraphic::new(dimension)?;
        let normal = graphic.plane.normal();
        let ocs = object_plane(normal)?;
        let rotated = dimension.plane.is_some();
        self.entity("DIMENSION", layer, "AcDbDimension");
        self.group(2, &block.name);
        self.point(10, graphic.ends[0])?;
        self.point(11, from_world(ocs, graphic.center))?;
        self.group(70, if rotated { 32 } else { 33 });
        self.group(3, "Standard");
        self.group(42, graphic.length);
        self.point(210, normal)?;
        self.group(100, "AcDbAlignedDimension");
        self.point(13, dimension.start)?;
        self.point(14, dimension.end)?;
        if rotated {
            let direction = graphic.plane.x_axis;
            let angle = direction
                .dot(ocs.y_axis)
                .atan2(direction.dot(ocs.x_axis))
                .to_degrees();
            self.group(50, angle);
            self.group(100, "AcDbRotatedDimension");
        }
        Ok(())
    }
}
