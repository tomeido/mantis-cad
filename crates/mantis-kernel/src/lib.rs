//! mantis-kernel — featherweight geometry kernel for MantisCAD.
//!
//! Pure, deterministic geometry: no I/O, no clock, no randomness, no threads.
//! Everything here must compile for wasm32-unknown-unknown.

mod area;
pub mod bend;
pub mod cage;
pub mod curve;
pub mod curve_corner;
mod curve_deform;
pub mod curve_extend;
pub mod curve_offset;
pub mod curve_projection;
pub mod curve_quality;
pub mod dxf;
pub mod edge_surface;
pub mod flow;
pub mod math;
pub mod mesh;
mod mesh_deform;
mod mesh_obj;
pub mod mesh_projection;
pub mod mesh_pull;
mod mesh_stl;
pub mod ops;
pub mod orient;
pub mod polycurve;
mod rotation_frame;
pub mod solid;
pub mod stretch;
pub mod sweep;
pub mod taper;
pub mod twist;

pub use curve::{
    ArrayCurveOrientation, ArrayCurveSpacing, Curve, KnotSpacing, NurbsCurve, MAX_CURVE_ARRAY_COUNT,
};
pub use curve_quality::{
    ContinuityReport, ContinuityTolerance, CurvatureSample, MatchContinuity, MatchEnd,
};
pub use math::{BBox, Mat4, Plane, Vec3};
pub use mesh::Mesh;
pub use mesh_obj::MAX_OBJ_BYTES;
pub use mesh_stl::MAX_STL_BYTES;
