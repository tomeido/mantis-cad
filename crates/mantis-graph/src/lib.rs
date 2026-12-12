//! mantis-graph — Grasshopper-style dataflow engine for MantisCAD.
//!
//! Deterministic: no HashMap in eval/serialization paths, no unseeded
//! randomness, no clock. Must compile on wasm32.

mod annotations;
pub mod component;
pub mod components;
pub mod eval;
pub mod geometry;
pub mod graph;
pub mod parameters;
pub mod value;

pub use annotations::{
    area_annotation_label, curve_length_annotation_label, volume_annotation_label,
    AngularDimension, LeaderAnnotation, OrdinateDimension, PlanarText, RadialDimension,
    MAX_LEADER_POINTS,
};
pub use component::{Access, Component, PortSpec, Registry};
pub use eval::{EvalOutput, Evaluator};
pub use graph::{Edge, Graph, GraphError, GraphOp, Node, NodeId};
pub use parameters::{ParamKind, ParamSpec};
pub use value::{
    bounds_in_plane, AlignedDimension, AnnotationDot, AnnotationDotStyle, DimensionAxis,
    ParamValue, Value, ValueKind,
};
