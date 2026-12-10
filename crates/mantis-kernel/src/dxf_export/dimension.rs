use super::{object_plane, DxfText, Writer, MAX_DXF_BYTES};
use crate::{dxf::DxfLinearDimension, Curve, Plane, Vec3};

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

    fn label(&self) -> String {
        if self.length < 0.001 {
            format!("{:.3e}", self.length)
        } else {
            format!("{:.3}", self.length)
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        }
    }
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
        dimensions: &[&DxfLinearDimension],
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
            if let Some(dimension) = i.checked_sub(2).and_then(|index| dimensions.get(index)) {
                self.dimension_picture(dimension)?;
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
        let line = |writer: &mut Self, from, to| {
            if from == to {
                return Ok(());
            }
            writer.curve(
                "0",
                &Curve::Line {
                    a: local(from),
                    b: local(to),
                },
            )
        };
        line(self, dimension.start, first)?;
        line(self, dimension.end, second)?;
        line(self, first, second)?;
        for (tip, toward) in [(first, direction), (second, -direction)] {
            let base = tip + toward * arrow_size;
            for offset in [arrow_offset, -arrow_offset] {
                line(self, tip, base + offset)?;
            }
        }
        let label = graphic.label();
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
