//! Built-in component library.
//!
//! Full set (type_name in parens is FROZEN once shipped):
//! Params:    number_slider(min,max,step,value params) · bool_toggle(value) ·
//!            panel(shows input; param "text" when unwired) · point_xyz ·
//!            pi_const
//! Maths:     add · subtract · multiply · divide · power · modulo · negate ·
//!            sin · cos · sqrt · abs · min · max · remap
//!            (add/subtract/multiply polymorphic: Number±Number, Vector±Vector,
//!             Vector*Number ...)
//! Sets:      series(start,step,count) · range(a,b,steps) · list_item ·
//!            list_length · repeat · reverse_list · sort_list(list -> list,indices)
//!            shift_list(list,shift,wrap) · cull_pattern(list,pattern)
//!            dispatch(list,pattern -> a,b) · merge(a,b) · bounds(list -> min,max)
//!            random(a,b,count,seed)
//! Vector:    vector_xyz · deconstruct_vector · unit_x/y/z(factor) · distance ·
//!            dot · cross · amplitude · rotate_vector(axis,angle) ·
//!            xy_plane(origin) · plane_normal(origin,normal)
//! Curve:     line(a,b) · polyline(points,closed) · circle(plane,radius) ·
//!            arc(plane,radius,a0,a1) · nurbs_curve(points,degree,closed) ·
//!            interpolate_curve(points,degree,closed,knots) ·
//!            divide_curve(curve,n -> points) · eval_curve(curve,t -> point,
//!            tangent) · curve_length · rectangle(plane,x,y) ·
//!            end_points(curve -> start,end) · reverse_curve ·
//!            join_curves(curves,tolerance) · explode_curves(curves -> segments) ·
//!            subcurve(curve,start,end) · split_curve(curves,parameter -> segments) ·
//!            intersect_curves(curves,tolerance) · split_with_cutters · trim_with_cutters ·
//!            offset_curve(curves,distance,style,tolerance,normal) ·
//!            curve_comb(curve,samples,scale -> comb,curvature,valid) ·
//!            curve_continuity(a,b,gap_tol,angle_tol,
//!            curvature_tol -> gap,angle,curvature_delta,g0,g1,g2) ·
//!            blend_curve(a,b,tension -> curve) ·
//!            match_curve_ends(source,reference,continuity,source_end,reference_end)
//! Surface:   extrude(curve,dir) · revolve(curve,axis origin+dir,angle) ·
//!            loft(curves) · pipe(curve,radius) · planar_srf(curve) ·
//!            planar_srf_regions(boundaries,segments -> meshes) ·
//!            box_mesh(plane,x,y,z) · sphere(center,radius) ·
//!            cylinder(plane,radius,height) · cone · torus
//!            join_meshes(meshes) · split_disjoint_mesh(mesh,tolerance -> meshes) ·
//!            rebuild_mesh_normals(mesh) · unify_mesh_normals(mesh,tolerance) ·
//!            mesh_boolean_union/difference/intersection(a,b,tolerance) ·
//!            mesh_boolean_split(target,cutter,tolerance -> outside,inside) ·
//!            mesh_split_plane(mesh,plane,tolerance -> negative,positive) ·
//!            mesh_trim_plane(mesh,plane,keep_positive,tolerance)
//! Transform: move(geo,motion) · rotate(geo,plane,angle) ·
//!            scale(geo,center,factor) · mirror(geo,plane) ·
//!            flip_geometry(curve or mesh) ·
//!            array_linear(geo,motion,count) · array_polar(geo,plane,count,angle) ·
//!            array_curve(geometry,path,count,distance,orientation,base,plane,reverse)
//!            (geo: ValueKind::Any -> Vector/Plane/Curve/Mesh)
//! Analysis:  bbox · area · volume · mesh_info(v,f,bytes) · data_size
//!
//! Tessellation params where sensible are item_default inputs (segments
//! default 32, clamped to at most 2048 to keep worst-case memory bounded).
//! Arrays include the original, accept at most 4096 items, and reject an
//! estimated output above 64 MiB. Angles use radians. List operations operate
//! on flat lists; no Grasshopper data-tree paths or .gh serialization implied.

mod analysis;
mod curve_cutters;
mod curve_quality;
mod curves;
mod imported;
mod maths;
mod params;
mod sets;
mod solid;
mod surface;
mod transform;
mod util;
mod vectors;

use crate::component::{Component, PortSpec};
use crate::parameters::{common_parameters, ParamKind, ParamSpec};
use crate::value::{ParamValue, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

type EvalFn = fn(&[Value], &BTreeMap<String, ParamValue>) -> Result<Vec<Value>, String>;

/// A built-in component described by plain (capture-free) function pointers —
/// keeps the library table-driven without macros; trivially `Send + Sync`.
pub(crate) struct FnComponent {
    pub(crate) type_name: &'static str,
    pub(crate) label: &'static str,
    pub(crate) category: &'static str,
    pub(crate) inputs: fn() -> Vec<PortSpec>,
    pub(crate) outputs: fn() -> Vec<PortSpec>,
    pub(crate) eval: EvalFn,
}

impl Component for FnComponent {
    fn type_name(&self) -> &'static str {
        self.type_name
    }
    fn label(&self) -> &'static str {
        self.label
    }
    fn category(&self) -> &'static str {
        self.category
    }
    fn inputs(&self) -> Vec<PortSpec> {
        (self.inputs)()
    }
    fn outputs(&self) -> Vec<PortSpec> {
        (self.outputs)()
    }
    fn parameters(&self) -> Vec<ParamSpec> {
        let mut parameters = common_parameters();
        let own = match self.type_name {
            "number_slider" => vec![
                ParamSpec::new(
                    "min",
                    ParamKind::Number,
                    Some(ParamValue::Number(0.0)),
                    "Slider lower bound",
                ),
                ParamSpec::new(
                    "max",
                    ParamKind::Number,
                    Some(ParamValue::Number(10.0)),
                    "Slider upper bound",
                ),
                ParamSpec::new(
                    "step",
                    ParamKind::Number,
                    Some(ParamValue::Number(0.0)),
                    "Snap interval; zero means continuous",
                ),
                ParamSpec::new(
                    "value",
                    ParamKind::Number,
                    Some(ParamValue::Number(5.0)),
                    "Current slider value",
                ),
            ],
            "bool_toggle" => vec![ParamSpec::new(
                "value",
                ParamKind::Bool,
                Some(ParamValue::Bool(false)),
                "Current toggle value",
            )],
            "panel" => vec![
                ParamSpec::new(
                    "text",
                    ParamKind::Text,
                    Some(ParamValue::Text(String::new())),
                    "Text displayed while the panel input is unwired",
                ),
                ParamSpec::new(
                    "__cad_document",
                    ParamKind::Text,
                    None,
                    "Preserved source CAD document metadata as JSON",
                ),
                ParamSpec::new(
                    "__group_definition",
                    ParamKind::Bool,
                    Some(ParamValue::Bool(false)),
                    "Identify this panel as a model group definition",
                ),
            ],
            "clipping_plane" => vec![
                ParamSpec::new(
                    "__clipping_width",
                    ParamKind::Number,
                    Some(ParamValue::Number(10.0)),
                    "Width of the viewport guide",
                ),
                ParamSpec::new(
                    "__clipping_height",
                    ParamKind::Number,
                    Some(ParamValue::Number(10.0)),
                    "Height of the viewport guide",
                ),
                ParamSpec::new(
                    "__clipping_enabled",
                    ParamKind::Bool,
                    Some(ParamValue::Bool(true)),
                    "Clip geometry in the modeling viewport",
                ),
                ParamSpec::new(
                    "__clipping_flipped",
                    ParamKind::Bool,
                    Some(ParamValue::Bool(false)),
                    "Reverse the visible side of the clipping plane",
                ),
            ],
            "annotation_dot" | "annotation_dot_text" => vec![ParamSpec::new(
                "text",
                ParamKind::Text,
                Some(ParamValue::Text("Note".into())),
                "Text displayed at the annotation anchor",
            )],
            "annotation_leader" | "annotation_leader_text" => vec![ParamSpec::new(
                "text",
                ParamKind::Text,
                Some(ParamValue::Text("Note".into())),
                "Text displayed at the end of the leader",
            )],
            "annotation_planar_text" | "annotation_planar_text_edit" => vec![ParamSpec::new(
                "text",
                ParamKind::Text,
                Some(ParamValue::Text("Text".into())),
                "Text displayed in the annotation plane",
            )],
            "radial_dimension" => vec![ParamSpec::new(
                "diameter",
                ParamKind::Bool,
                Some(ParamValue::Bool(false)),
                "Measure the diameter instead of the radius",
            )],
            "linear_dimension" => vec![ParamSpec::new(
                "vertical",
                ParamKind::Bool,
                Some(ParamValue::Bool(false)),
                "Measure on the construction plane Y axis",
            )],
            "mesh_make_2d" | "mesh_make_2d_perspective" => vec![ParamSpec::new(
                "hidden",
                ParamKind::Bool,
                Some(ParamValue::Bool(false)),
                "Draw occluded model edges",
            )],
            "mesh_make_2d_layout" => vec![
                ParamSpec::new(
                    "hidden",
                    ParamKind::Bool,
                    Some(ParamValue::Bool(false)),
                    "Draw occluded model edges",
                ),
                ParamSpec::new(
                    "first_angle",
                    ParamKind::Bool,
                    Some(ParamValue::Bool(false)),
                    "Use first-angle orthographic placement",
                ),
            ],
            "ordinate_dimension" => vec![
                ParamSpec::new(
                    "vertical",
                    ParamKind::Bool,
                    Some(ParamValue::Bool(false)),
                    "Measure on the construction plane Y axis",
                ),
                ParamSpec::new(
                    "absolute",
                    ParamKind::Bool,
                    Some(ParamValue::Bool(false)),
                    "Display the distance from the datum without its coordinate sign",
                ),
            ],
            "imported_geometry" => vec![
                ParamSpec::new(
                    "data",
                    ParamKind::Text,
                    None,
                    "Validated GeometryRecord encoded as JSON",
                ),
                ParamSpec::new(
                    "preserve_normals",
                    ParamKind::Bool,
                    Some(ParamValue::Bool(false)),
                    "Keep vertex normals when storing evaluated model geometry",
                ),
                ParamSpec::new(
                    "__cad_document_node",
                    ParamKind::Text,
                    None,
                    "Node id of the panel preserving shared source CAD document metadata",
                ),
                ParamSpec::new(
                    "__cad_source_layer",
                    ParamKind::Text,
                    None,
                    "Original CAD layer assignment for lossless export",
                ),
            ],
            "model_layer" => vec![
                ParamSpec::new(
                    "__layer_hidden",
                    ParamKind::Bool,
                    Some(ParamValue::Bool(false)),
                    "Hide model objects assigned to this layer",
                ),
                ParamSpec::new("__layer_color", ParamKind::Text, None, "Model layer color"),
            ],
            "block_instance" => vec![ParamSpec::new(
                "__block_exploded",
                ParamKind::Bool,
                Some(ParamValue::Bool(false)),
                "Keep the evaluated input while excluding the exploded placement from instance counts",
            )],
            "constant_list" => vec![ParamSpec::new(
                "values",
                ParamKind::Text,
                Some(ParamValue::Text("[]".into())),
                "JSON array of numbers, booleans and text imported from Grasshopper",
            )],
            _ => Vec::new(),
        };
        parameters.extend(own);
        parameters
    }
    fn eval(
        &self,
        inputs: &[Value],
        params: &BTreeMap<String, ParamValue>,
    ) -> Result<Vec<Value>, String> {
        (self.eval)(inputs, params)
    }
}

/// All built-ins, for `Registry::standard()`.
pub fn all() -> Vec<Arc<dyn Component>> {
    let mut v: Vec<Arc<dyn Component>> = Vec::new();
    v.extend(params::all());
    v.extend(imported::all());
    v.extend(maths::all());
    v.extend(sets::all());
    v.extend(vectors::all());
    v.extend(curves::all());
    v.extend(curve_cutters::all());
    v.extend(curve_quality::all());
    v.extend(surface::all());
    v.extend(solid::all());
    v.extend(transform::all());
    v.extend(analysis::all());
    v
}

#[cfg(test)]
mod tests;
