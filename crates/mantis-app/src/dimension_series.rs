use mantis_graph::{AlignedDimension, DimensionAxis};
use mantis_kernel::{Plane, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DimensionSequence {
    Continue,
    Baseline,
}

impl DimensionSequence {
    pub(crate) fn option(self) -> &'static str {
        match self {
            Self::Continue => "Continue",
            Self::Baseline => "Baseline",
        }
    }

    pub(crate) fn parse(option: &str) -> Option<Self> {
        [Self::Continue, Self::Baseline]
            .into_iter()
            .find(|mode| mode.option().eq_ignore_ascii_case(option))
    }

    pub(crate) fn layout(
        self,
        [start, end, placement]: [Vec3; 3],
        plane: Plane,
        axis: DimensionAxis,
    ) -> DimensionSeries {
        let step = match self {
            Self::Continue => Vec3::ZERO,
            Self::Baseline => {
                let (along, across) = match axis {
                    DimensionAxis::Horizontal => (plane.x_axis, plane.y_axis),
                    DimensionAxis::Vertical => (plane.y_axis, plane.x_axis),
                };
                let half = (end - start) * 0.5;
                let offset = (placement - start - half).dot(across);
                let spacing = offset.abs().max(half.dot(along).abs() * 0.5);
                across * spacing.copysign(offset)
            }
        };
        DimensionSeries {
            sequence: self,
            start,
            placement,
            step,
            plane,
            axis,
        }
    }
}

pub(crate) struct DimensionSeries {
    sequence: DimensionSequence,
    start: Vec3,
    placement: Vec3,
    step: Vec3,
    plane: Plane,
    axis: DimensionAxis,
}

impl DimensionSeries {
    pub(crate) fn dimension(
        &self,
        previous: Vec3,
        end: Vec3,
        index: usize,
    ) -> Result<AlignedDimension, &'static str> {
        let start = match self.sequence {
            DimensionSequence::Continue => previous,
            DimensionSequence::Baseline => self.start,
        };
        let placement = self.placement + self.step * index as f64;
        AlignedDimension::in_plane(start, end, placement, self.plane, self.axis)
    }
}
