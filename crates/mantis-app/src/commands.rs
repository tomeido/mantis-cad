//! Rhino-style command recipes, compiled into ordinary editable graph nodes.
//! A recipe is evaluated before committing and is one undoable document action.

mod align;
mod block_manager;
mod clipping;
mod create_unique_block;
mod explode_block;
mod replace_block;

use crate::dimension_series::DimensionSequence;
use crate::state::Document;
use crate::text_outline::TextOutput;
use crate::util::new_node_id;
use mantis_graph::{Evaluator, GraphOp, NodeId, ParamValue, Value};
use mantis_kernel::{Plane, Vec3};
use std::collections::{BTreeMap, BTreeSet};

struct CommandSpec {
    name: &'static str,
    component: &'static str,
    example: &'static str,
    help: &'static str,
}

const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        name: "MeshBooleanUnion", component: "mesh_boolean_union", example: "MeshBooleanUnion",
        help: "two selected closed meshes; union, tolerance 1e-7",
    },
    CommandSpec {
        name: "MeshBooleanDifference", component: "mesh_boolean_difference", example: "MeshBooleanDifference",
        help: "two selected closed meshes; subtract bottom/right node from top/left node",
    },
    CommandSpec {
        name: "MeshBooleanIntersection", component: "mesh_boolean_intersection", example: "MeshBooleanIntersection",
        help: "two selected closed meshes; shared solid volume",
    },
    CommandSpec {
        name: "MeshBooleanSplit", component: "mesh_boolean_split", example: "MeshBooleanSplit",
        help: "Split a closed target mesh into its volumes outside and inside a closed cutter. Optional tolerance.",
    },
    CommandSpec {
        name: "MeshTrimPlane", component: "mesh_trim_plane", example: "MeshTrimPlane 0 0 5 0 0 1",
        help: "selected closed meshes: plane origin x y z, normal x y z, optional keep-positive 0/1; capped result",
    },
    CommandSpec {
        name: "MeshSplitPlane", component: "mesh_split_plane", example: "MeshSplitPlane 0 0 5 0 0 1",
        help: "selected closed meshes: plane origin x y z, normal x y z; negative and positive capped outputs",
    },
    CommandSpec {
        name: "Point",
        component: "point_xyz",
        example: "Point 0 0 0",
        help: "x y z",
    },
    CommandSpec {
        name: "Dot",
        component: "annotation_dot",
        example: "Dot 0 0 0 Review here",
        help: "Place screen-facing annotation text at an XYZ anchor.",
    },
    CommandSpec {
        name: "SetDotText",
        component: "",
        example: "SetDotText Review this edge",
        help: "Change the text of the selected annotation dot.",
    },
    CommandSpec {
        name: "Text",
        component: "annotation_planar_text",
        example: "Text 2 0 0 0 | Section A",
        help: "Place model-space text aligned to the current construction plane. Supply a height and | followed by the text. Pick the origin or enter XYZ after the height.",
    },
    CommandSpec {
        name: "TextObject",
        component: "imported_geometry",
        example: "TextObject 2 0 0 0 | 한글 A",
        help: "Create text outlines, use Surface for planar fills, or use Solid with a height and thickness. Finish with optional XYZ, | and the text.",
    },
    CommandSpec {
        name: "SetText",
        component: "",
        example: "SetText Section B",
        help: "Change the content of the selected planar text annotation.",
    },
    CommandSpec {
        name: "Leader",
        component: "annotation_leader",
        example: "Leader 0 0 0 2 2 0 | Review here",
        help: "Place an arrowed text note. Enter text and pick points, or enter two or more XYZ points followed by | and the text.",
    },
    CommandSpec {
        name: "SetLeaderText",
        component: "",
        example: "SetLeaderText Review this edge",
        help: "Change the text of the selected annotation leader.",
    },
    CommandSpec {
        name: "DimArea",
        component: "annotation_area_dimension",
        example: "DimArea Text 1 0 0 0",
        help: "Label the area of a selected mesh or closed planar curve. Use Text for a planar label or Leader for an arrow with multiple vertices.",
    },
    CommandSpec {
        name: "DimCurveLength",
        component: "annotation_curve_length_dimension",
        example: "DimCurveLength Text 1 0 0 0",
        help: "Label the length of a selected curve. Use Text for a planar label or Leader for an arrow with multiple vertices.",
    },
    CommandSpec {
        name: "DimVolume",
        component: "annotation_volume_dimension",
        example: "DimVolume Text 1 0 0 0",
        help: "Label the enclosed volume of a selected closed mesh. Use Text for a planar label or Leader for an arrow with multiple vertices.",
    },
    CommandSpec {
        name: "DimAligned",
        component: "aligned_dimension",
        example: "DimAligned 0 0 0 3 4 0 0 4 0",
        help: "Measure between two points. Use three XYZ points or pick the points and the line position.",
    },
    CommandSpec {
        name: "Dim",
        component: "linear_dimension",
        example: "Dim Horizontal 0 0 0 3 4 0 0 6 0",
        help: "Place a horizontal or vertical CPlane dimension. Pick three points or enter XYZ coordinates. Continue adds chained dimensions. Baseline measures several points from one datum.",
    },
    CommandSpec {
        name: "DimRotated",
        component: "linear_dimension",
        example: "DimRotated 30 0 0 0 4 2 0 -1 5 0",
        help: "Place a linear dimension at an angle from the CPlane X axis. Enter degrees or pick two points for the direction.",
    },
    CommandSpec {
        name: "DimOrdinate",
        component: "ordinate_dimension",
        example: "DimOrdinate X -4 3 0 -3 7 0",
        help: "Measure an X or Y distance from the CPlane origin. Use Signed to show the coordinate sign. Pick two points or enter XYZ coordinates.",
    },
    CommandSpec {
        name: "DimRadius",
        component: "radial_dimension",
        example: "DimRadius 5 3 0",
        help: "Select a circle or circular arc. Enter or pick the radius label position.",
    },
    CommandSpec {
        name: "DimAngle",
        component: "angular_dimension",
        example: "DimAngle Points 0 0 0 3 0 0 0 3 0 4 4 0",
        help: "Measure a selected arc or two straight segments, or place an angle from an apex and two ray points.",
    },
    CommandSpec {
        name: "DimDiameter",
        component: "radial_dimension",
        example: "DimDiameter 5 3 0",
        help: "Select a circle or circular arc. Enter or pick the diameter label position.",
    },
    CommandSpec {
        name: "Line",
        component: "line",
        example: "Line 0 0 0 10 0 0",
        help: "start x y z, end x y z",
    },
    CommandSpec {
        name: "Polyline",
        component: "polyline",
        example: "Polyline 0 0 0 10 0 0 10 10 0",
        help: "XYZ triples for 2 to 100 points. Add closed before the coordinates to close the polyline.",
    },
    CommandSpec {
        name: "Curve",
        component: "nurbs_curve",
        example: "Curve 0 0 0 5 5 0 10 0 0",
        help: "two or more control points (x y z); NURBS control polygon",
    },
    CommandSpec {
        name: "InterpCrv",
        component: "interpolate_curve",
        example: "InterpCrv 0 0 0 2 4 0 5 1 1 8 3 0",
        help: "Curve through XYZ points. Optional prefixes: close, degree 1–11, or knots uniform/chord/sqrtchrd.",
    },
    CommandSpec {
        name: "Join",
        component: "join_curves",
        example: "Join",
        help: "Join selected meshes or connect selected curve endpoints. An optional tolerance applies to curves.",
    },
    CommandSpec {
        name: "Block",
        component: "block_definition",
        example: "Block 0 0 0 Bracket",
        help: "Define a named block from selected geometry and an XYZ base point.",
    },
    CommandSpec {
        name: "Insert",
        component: "block_instance",
        example: "Insert 20 0 0 Bracket Rotation=90 Scale=2",
        help: "Place a linked block at XYZ. Rotation around world Z and uniform Scale are optional.",
    },
    CommandSpec {
        name: "ExplodeBlock",
        component: "",
        example: "ExplodeBlock",
        help: "Separate selected block instances into editable objects. Optional AllBlocks and GroupOutput=Yes.",
    },
    CommandSpec {
        name: "ReplaceBlock",
        component: "",
        example: "ReplaceBlock Alternate",
        help: "Switch selected instances to a named definition and retain their placements. Use All=Yes to include matching instances.",
    },
    CommandSpec {
        name: "CreateUniqueBlock",
        component: "",
        example: "CreateUniqueBlock",
        help: "Give selected instances of one block a separate definition. Optionally supply a name.",
    },
    CommandSpec {
        name: "ReducePolyline",
        component: "reduce_polyline",
        example: "ReducePolyline 0.1",
        help: "Simplify linear curves within a model-unit tolerance. Add Copy to show the original curves.",
    },
    CommandSpec {
        name: "InsertKnot",
        component: "insert_curve_knot",
        example: "InsertKnot 0.35",
        help: "Add a curve control point at a normalized parameter between 0 and 1 while preserving its shape. Add Copy to show the original.",
    },
    CommandSpec {
        name: "RemoveKnot",
        component: "remove_curve_knot",
        example: "RemoveKnot 0.5",
        help: "Remove an interior curve knot at a normalized parameter. Set a model-unit tolerance and add Copy to show the original.",
    },
    CommandSpec {
        name: "RemoveMultiKnot",
        component: "remove_multiple_curve_knots",
        example: "RemoveMultiKnot",
        help: "Remove repeated interior knots within a total tolerance. Add Full to include fully multiple knots and Copy to show the original.",
    },
    CommandSpec {
        name: "SetControlPoint",
        component: "edit_curve_control_point",
        example: "SetControlPoint 2 4 1 0",
        help: "Move a selected curve's control point to XYZ using a one-based index. Add Copy to retain the visible original.",
    },
    CommandSpec {
        name: "CloseCrv",
        component: "close_curve",
        example: "CloseCrv",
        help: "Close selected open curves with an endpoint adjustment or a straight segment. Optionally set the gap tolerance.",
    },
    CommandSpec {
        name: "CurveBoolean",
        component: "curve_boolean",
        example: "CurveBoolean Union",
        help: "Combine closed coplanar curves with Union, Intersection, Difference, or Pick x y z. Add an optional segment count for curved boundaries.",
    },
    CommandSpec {
        name: "JoinCopy",
        component: "join_curves",
        example: "JoinCopy",
        help: "Join selected meshes or curves and keep their original previews visible.",
    },
    CommandSpec {
        name: "SplitDisjointMesh",
        component: "split_disjoint_mesh",
        example: "SplitDisjointMesh",
        help: "Separate a mesh into edge-connected pieces. Optionally supply an edge tolerance.",
    },
    CommandSpec {
        name: "CullDegenerateMeshFaces",
        component: "cull_degenerate_mesh_faces",
        example: "CullDegenerateMeshFaces",
        help: "Remove zero-area faces and unused result vertices from selected meshes.",
    },
    CommandSpec {
        name: "ExtractDuplicateMeshFaces",
        component: "extract_duplicate_mesh_faces",
        example: "ExtractDuplicateMeshFaces",
        help: "Separate coincident duplicate faces from one mesh. Optionally supply a vertex tolerance.",
    },
    CommandSpec {
        name: "ExtractNonManifoldMeshEdges",
        component: "extract_nonmanifold_mesh_faces",
        example: "ExtractNonManifoldMeshEdges",
        help: "Separate faces touching non-manifold edges. Options: MinimumFaceCount and ExtractHangingFacesOnly.",
    },
    CommandSpec {
        name: "Weld",
        component: "weld_mesh",
        example: "Weld 90",
        help: "Merge vertices on shared mesh edges at or below the specified angle in degrees. Optionally supply a vertex tolerance.",
    },
    CommandSpec {
        name: "Unweld",
        component: "unweld_mesh",
        example: "Unweld 45",
        help: "Split vertices along creases at or above the specified angle. ModifyNormals=No preserves smooth shading.",
    },
    CommandSpec {
        name: "Smooth",
        component: "smooth_mesh",
        example: "Smooth 0.3 3 Axes=Z",
        help: "Average neighboring mesh vertices by factor and step count. Choose Axes and FixBoundaries=Yes or No.",
    },
    CommandSpec {
        name: "ReduceMesh",
        component: "reduce_mesh",
        example: "ReduceMesh 50%",
        help: "Reduce triangles by a target count or percentage. PlanarOnly=Yes limits changes to coplanar faces.",
    },
    CommandSpec {
        name: "RebuildMeshNormals",
        component: "rebuild_mesh_normals",
        example: "RebuildMeshNormals",
        help: "Recalculate vertex normals from the current face directions of selected meshes.",
    },
    CommandSpec {
        name: "UnifyMeshNormals",
        component: "unify_mesh_normals",
        example: "UnifyMeshNormals",
        help: "Orient adjacent mesh faces consistently and rebuild normals. Optionally supply an edge tolerance.",
    },
    CommandSpec {
        name: "Explode",
        component: "explode_curves",
        example: "Explode",
        help: "selected polylines or joined curves; make their parts separately selectable",
    },
    CommandSpec {
        name: "Rebuild",
        component: "rebuild_curve",
        example: "Rebuild 12 3",
        help: "Rebuild selected curves with a point count and degree. Add 1 to preserve end tangents on open curves.",
    },
    CommandSpec {
        name: "FitCrv",
        component: "refit_curve",
        example: "FitCrv 0.01 3",
        help: "Refit selected curves using a sampled tolerance and optional degree. Add copy to keep the originals visible.",
    },
    CommandSpec {
        name: "SubCrv",
        component: "subcurve",
        example: "SubCrv 0.2 0.8",
        help: "selected curves; keep the interval between two normalized parameters",
    },
    CommandSpec {
        name: "SplitCurve",
        component: "split_curve",
        example: "SplitCurve 0.5",
        help: "selected curves; split between 0 and 1 and select both pieces",
    },
    CommandSpec {
        name: "Intersect",
        component: "intersect_curves",
        example: "Intersect",
        help: "selected curves; create points at crossings and curves along overlaps",
    },
    CommandSpec {
        name: "Split",
        component: "split_with_cutters",
        example: "Split",
        help: "divide the target at its intersections with the other selected curves",
    },
    CommandSpec {
        name: "Trim",
        component: "trim_with_cutters",
        example: "Trim 0.25",
        help: "remove the target part containing this 0–1 parameter; the other selected curves are cutters",
    },
    CommandSpec {
        name: "Extend",
        component: "extend_curve",
        example: "Extend 2 end",
        help: "Lengthen selected open curves. Supply a distance and optionally choose end, start, or both.",
    },
    CommandSpec {
        name: "Offset",
        component: "offset_curve",
        example: "Offset -1 round",
        help: "selected planar curves; signed distance, optional sharp/round/chamfer/smooth/open and tolerance",
    },
    CommandSpec {
        name: "Circle",
        component: "circle",
        example: "Circle 5",
        help: "Radius, optional XYZ center, and optional plane normal.",
    },
    CommandSpec {
        name: "Fillet",
        component: "fillet_lines",
        example: "Fillet 1",
        help: "Join two coplanar lines or open circular arcs with a tangent arc. Supply a radius and optional tolerance.",
    },
    CommandSpec {
        name: "FilletCorners",
        component: "fillet_corners",
        example: "FilletCorners 0.5",
        help: "Round polyline corners with a single radius. Joined straight segments are supported.",
    },
    CommandSpec {
        name: "Chamfer",
        component: "chamfer_lines",
        example: "Chamfer 1 1",
        help: "Bevel a corner between two line curves. Supply one or two distances and optional tolerance.",
    },
    CommandSpec {
        name: "Circle3Pt",
        component: "circle_three_points",
        example: "Circle3Pt 1 0 0 0 1 0 -1 0 0",
        help: "Create a circle through three XYZ points.",
    },
    CommandSpec {
        name: "Arc3Pt",
        component: "arc_three_points",
        example: "Arc3Pt 1 0 0 0 1 0 -1 0 0",
        help: "Create an arc from the first XYZ point through the second to the third.",
    },
    CommandSpec {
        name: "Ellipse",
        component: "ellipse",
        example: "Ellipse 5 3",
        help: "X and Y radii in world XY. Optionally add the XYZ center.",
    },
    CommandSpec {
        name: "Polygon",
        component: "regular_polygon",
        example: "Polygon 6 5",
        help: "Sides and radius in world XY. Optionally add inscribed or circumscribed, and XYZ center.",
    },
    CommandSpec {
        name: "Arc",
        component: "arc",
        example: "Arc 5 0 180",
        help: "radius, start and end angles in degrees; XY",
    },
    CommandSpec {
        name: "Rectangle",
        component: "rectangle",
        example: "Rectangle 10 20",
        help: "width height; world XY at origin",
    },
    CommandSpec {
        name: "Box",
        component: "box_mesh",
        example: "Box 10 20 30",
        help: "x y z dimensions; world XY at origin",
    },
    CommandSpec {
        name: "Sphere",
        component: "sphere",
        example: "Sphere 5",
        help: "radius; center at origin",
    },
    CommandSpec {
        name: "Cylinder",
        component: "cylinder",
        example: "Cylinder 5 10",
        help: "radius height; world Z axis",
    },
    CommandSpec {
        name: "Cone",
        component: "cone",
        example: "Cone 5 10",
        help: "radius height; world Z axis",
    },
    CommandSpec {
        name: "Torus",
        component: "torus",
        example: "Torus 5 1",
        help: "major radius, tube radius; world XY",
    },
    CommandSpec {
        name: "ExtrudeCrv",
        component: "extrude",
        example: "ExtrudeCrv 10",
        help: "selected curve(s): height along Z, or dx dy dz; closed planar profiles are capped",
    },
    CommandSpec {
        name: "Revolve",
        component: "revolve",
        example: "Revolve 360",
        help: "selected curve(s): degrees about world Z; default 360",
    },
    CommandSpec {
        name: "Loft",
        component: "loft",
        example: "Loft",
        help: "selected curves, ordered by node position top to bottom, then left to right",
    },
    CommandSpec {
        name: "SrfPt",
        component: "surface_from_corners",
        example: "SrfPt 0 0 0 4 0 0 4 2 2 0 2 0",
        help: "Create a surface from three or four corners in boundary order. Enter XYZ coordinates or select point nodes in graph order.",
    },
    CommandSpec {
        name: "SrfControlPtGrid",
        component: "surface_control_grid",
        example: "SrfControlPtGrid 3 2 2 1",
        help: "Enter U and V point counts, then U and V degrees. Select the control points in graph rows or append their XYZ coordinates.",
    },
    CommandSpec {
        name: "SrfPtGrid",
        component: "surface_point_grid",
        example: "SrfPtGrid 4 3 3 2",
        help: "Create a surface through each point. Enter U and V point counts and degrees. Select points in graph rows or append their XYZ coordinates.",
    },
    CommandSpec {
        name: "EdgeSrf",
        component: "edge_surface",
        example: "EdgeSrf 32",
        help: "Create a surface through two, three, or four open edges. Optional segments and tolerance.",
    },
    CommandSpec {
        name: "Sweep1",
        component: "sweep_one",
        example: "Sweep1 32",
        help: "Choose a rail from the selection. Other selected curves are sections. Segments and tolerance are optional.",
    },
    CommandSpec {
        name: "Sweep2",
        component: "sweep_two",
        example: "Sweep2 32",
        help: "Choose two rails from the selection. Section endpoints must meet the two rails.",
    },
    CommandSpec {
        name: "Pipe",
        component: "pipe",
        example: "Pipe 0.5",
        help: "selected curve(s): tube radius; open rails get flat end caps",
    },
    CommandSpec {
        name: "DupBorder",
        component: "mesh_border",
        example: "DupBorder",
        help: "Duplicate the open boundaries of selected meshes as curves.",
    },
    CommandSpec {
        name: "ExtractWireframe",
        component: "mesh_wireframe",
        example: "ExtractWireframe",
        help: "Create curves from mesh borders and creases. Add all to include triangulation edges.",
    },
    CommandSpec {
        name: "Make2D",
        component: "mesh_make_2d",
        example: "Make2D 10 0 World",
        help: "Draw selected meshes on world XY. Use View for the active viewport, World or CPlane for a plan view, or FirstAngle or ThirdAngle for a four-view layout. Hidden draws occluded edges; X Y places the drawing.",
    },
    CommandSpec {
        name: "Section",
        component: "mesh_section",
        example: "Section 1 z",
        help: "Intersect selected meshes at a coordinate along x, y, or z. Default axis is z.",
    },
    CommandSpec {
        name: "Contour",
        component: "mesh_contours",
        example: "Contour 1 z",
        help: "Slice selected meshes at regular intervals along x, y, or z. Default axis is z.",
    },
    CommandSpec {
        name: "OffsetMesh",
        component: "offset_mesh",
        example: "OffsetMesh 1 1",
        help: "Offset selected meshes along vertex normals. Enter signed distance, optional solid flag (0/1), and tolerance.",
    },
    CommandSpec {
        name: "FillMeshHole",
        component: "fill_mesh_hole",
        example: "FillMeshHole 3 0 5",
        help: "Fill one mesh hole. Supply coordinates near the intended boundary when several openings exist.",
    },
    CommandSpec {
        name: "FillMeshHoles",
        component: "fill_mesh_holes",
        example: "FillMeshHoles",
        help: "Close simple mesh boundary loops with triangular faces, including nonplanar loops.",
    },
    CommandSpec {
        name: "Cap",
        component: "cap_planar_holes",
        example: "Cap",
        help: "Close simple planar openings in selected meshes. Optionally supply a tolerance.",
    },
    CommandSpec {
        name: "RevCloud",
        component: "curve_revision_cloud",
        example: "RevCloud Curve Divide 12 Angle 120",
        help: "Pick revision cloud points or use Curve with a selected planar curve. Set the arc angle, use Flip to reverse the bulge, or Close to close a picked cloud.",
    },
    CommandSpec {
        name: "Hatch",
        component: "planar_hatch_lines",
        example: "Hatch Lines 1 45",
        help: "Fill selected closed planar boundaries. Use Solid for a fill, Lines for parallel strokes, or Cross for perpendicular strokes. Set line spacing and angle relative to the construction plane.",
    },
    CommandSpec {
        name: "PlanarSrf",
        component: "planar_srf",
        example: "PlanarSrf",
        help: "Fill selected closed planar boundaries. Inner loops become holes. Optional curve segments, 3 to 2048.",
    },
    CommandSpec {
        name: "Move",
        component: "move",
        example: "Move 10 0 0",
        help: "selected geometry: dx dy dz; source preview hidden",
    },
    CommandSpec {
        name: "Copy",
        component: "move",
        example: "Copy 10 0 0",
        help: "selected geometry: dx dy dz; source preview retained",
    },
    CommandSpec {
        name: "Rotate",
        component: "rotate",
        example: "Rotate 45",
        help: "selected geometry: degrees about world Z at origin",
    },
    CommandSpec {
        name: "Rotate3D",
        component: "rotate",
        example: "Rotate3D 0 0 0 0 1 0 90",
        help: "Rotate selected geometry around two XYZ axis points. Enter degrees last, with optional copy.",
    },
    CommandSpec {
        name: "Twist",
        component: "twist_geometry",
        example: "Twist 0 0 0 0 0 10 90",
        help: "Twist selected curves or meshes around two XYZ axis points. Enter the angle in degrees and add Copy to retain the originals.",
    },
    CommandSpec {
        name: "Taper",
        component: "taper_geometry",
        example: "Taper 0 0 0 0 0 10 2 1",
        help: "Taper selected curves or meshes around two XYZ axis points. Enter positive start and end distances. Add Copy to retain the originals.",
    },
    CommandSpec {
        name: "Bend",
        component: "bend_geometry",
        example: "Bend 0 0 0 0 0 10 1 0 0 45",
        help: "Bend selected meshes or curves along a circular spine. Enter the start, end and side points as XYZ triples, then the angle in degrees. Add Copy to retain the originals.",
    },
    CommandSpec {
        name: "Scale",
        component: "scale",
        example: "Scale 2",
        help: "Scale selected geometry uniformly. Optionally enter center XYZ and Copy to retain the originals.",
    },
    CommandSpec {
        name: "Scale1D",
        component: "scale_axes",
        example: "Scale1D 2 x",
        help: "Scale selected geometry along x, y, or z. Add center coordinates or end with CPlane to use construction-plane axes.",
    },
    CommandSpec {
        name: "Scale2D",
        component: "scale_axes",
        example: "Scale2D 2 xy",
        help: "Scale selected geometry in xy, xz, or yz. Add center coordinates or end with CPlane to use construction-plane axes.",
    },
    CommandSpec {
        name: "ScaleNU",
        component: "scale_axes",
        example: "ScaleNU 2 3 1",
        help: "Scale selected geometry by separate x, y, z factors. Optionally add center coordinates.",
    },
    CommandSpec {
        name: "SetPt",
        component: "scale_axes",
        example: "SetPt z 5",
        help: "Set one or more coordinates of selected geometry. Use x, y, z, xy, xz, yz, or xyz, then values in axis order. Add CPlane for local coordinates or Copy to keep the originals.",
    },
    CommandSpec {
        name: "Align",
        component: "move",
        example: "Align Left",
        help: "Move objects by their bounds using Left, Right, Bottom, Top, HorizCenter, VertCenter, or Concentric. Add an optional world XYZ reference point and CPlane or World.",
    },
    CommandSpec {
        name: "Distribute",
        component: "move",
        example: "Distribute XAxis Gap",
        help: "Space at least three objects along XAxis, YAxis, or ZAxis. Use Gap or Center and an optional distance. Add World to use world axes.",
    },
    CommandSpec {
        name: "Orient",
        component: "orient_two",
        example: "Orient 0 0 0 1 0 0 5 0 0 5 2 0",
        help: "Two reference then two target XYZ points. Optional none, 1d, or 3d scale, and copy.",
    },
    CommandSpec {
        name: "Orient3Pt",
        component: "orient_three",
        example: "Orient3Pt 0 0 0 1 0 0 0 1 0 5 0 0 5 1 0 5 0 1",
        help: "Three reference then three target XYZ points. Optional 3d scale and copy.",
    },
    CommandSpec {
        name: "Pull",
        component: "pull_onto_mesh",
        example: "Pull 64",
        help: "Move selected points or curve samples to the closest positions on a chosen mesh.",
    },
    CommandSpec {
        name: "Project",
        component: "project_onto_mesh",
        example: "Project 0 0 -1",
        help: "Project selected points or curves onto a chosen mesh. Direction defaults to negative Z.",
    },
    CommandSpec {
        name: "ProjectToCPlane",
        component: "project_to_cplane",
        example: "ProjectToCPlane xy",
        help: "Project selected geometry onto the active construction plane or specify world xy, xz, or yz.",
    },
    CommandSpec {
        name: "ExtractOriginalCaptives",
        component: "",
        example: "ExtractOriginalCaptives",
        help: "Copy the undeformed input geometry linked to selected CageEdit results or cage control points.",
    },
    CommandSpec {
        name: "ReleaseFromCage",
        component: "",
        example: "ReleaseFromCage",
        help: "Detach selected CageEdit results from their cage while keeping their current shape and their downstream connections.",
    },
    CommandSpec {
        name: "Cage",
        component: "cage_control",
        example: "Cage 0 0 0 2 2 2",
        help: "Create an independent eight-point cage from two opposite XYZ corners or the bounds of selected geometry.",
    },
    CommandSpec {
        name: "CageEdit",
        component: "cage_edit_geometry",
        example: "CageEdit 8 0 0 1",
        help: "Create an eight-point box cage, use Reuse to share an existing cage, or use Point with a corner number and XYZ position. Add Local for falloff, Rigid to preserve shape, or Copy to keep originals.",
    },
    CommandSpec {
        name: "Stretch",
        component: "stretch_geometry",
        example: "Stretch 0 0 1 0 0 3 2",
        help: "Stretch a region of selected curves or meshes between two XYZ axis points by a factor. Add Length to enter the new interval length, Rigid to move objects without resizing, or Copy to keep the originals.",
    },
    CommandSpec {
        name: "Shear",
        component: "shear_geometry",
        example: "Shear 0 0 0 1 0 0 30",
        help: "Skew selected geometry. Enter origin and reference XYZ points, then degrees. Uses the active working plane. Add World for world XY, Rigid to move objects without changing their shape, or Copy to keep the originals.",
    },
    CommandSpec {
        name: "Flow",
        component: "flow_geometry",
        example: "Flow Stretch",
        help: "Map selected curves and meshes from a straight base line to a target curve. Select both guides and the objects. Add Stretch, Rigid, or Copy as needed.",
    },
    CommandSpec {
        name: "Mirror",
        component: "mirror",
        example: "Mirror yz",
        help: "Mirror across world xy, xz, or yz, the active construction plane’s XAxis, YAxis, or ZAxis, or three XYZ points. Add Copy to keep the originals.",
    },
    CommandSpec {
        name: "ArrayLinear",
        component: "array_linear",
        example: "ArrayLinear 5 10 0 0",
        help: "selected geometry: count, step dx dy dz; count includes original",
    },
    CommandSpec {
        name: "ArrayPolar",
        component: "array_polar",
        example: "ArrayPolar 6 360",
        help: "selected geometry: count, optional sweep degrees about world Z",
    },
    CommandSpec {
        name: "OrientOnSrf",
        component: "orient_on_surface",
        example: "OrientOnSrf 0 0 0 3 1 1",
        help: "Orient selected objects on the nearest face of a target mesh. Enter base and target world XYZ points. Add Smooth, Flip, Rotate degrees, Scale factor, or Copy.",
    },
    CommandSpec {
        name: "OrientOnCrv",
        component: "orient_on_curve",
        example: "OrientOnCrv 0 0 0 0.5",
        help: "Orient selected objects at a fraction of the guide curve's length. Enter the base XYZ and a fraction from 0 to 1. Add Perpendicular, Flip, Rotate degrees, or Copy.",
    },
    CommandSpec {
        name: "ArrayCrv",
        component: "array_curve",
        example: "ArrayCrv 5 freeform",
        help: "Copy selected objects along a chosen path. Use a count or distance, orientation, reverse, and optional basepoint x y z.",
    },
    CommandSpec {
        name: "Divide",
        component: "divide_curve",
        example: "Divide 10",
        help: "selected curve(s): segment count",
    },
    CommandSpec {
        name: "EvaluateCurve",
        component: "eval_curve",
        example: "EvaluateCurve 0.5",
        help: "selected curve(s): normalized parameter 0..1",
    },
    CommandSpec {
        name: "EndPoints",
        component: "end_points",
        example: "EndPoints",
        help: "selected curve(s): start and end points",
    },
    CommandSpec {
        name: "ExtractPt",
        component: "extract_points",
        example: "ExtractPt",
        help: "Extract curve control points or mesh vertices as points. Coincident positions from each object are emitted once.",
    },
    CommandSpec {
        name: "ExtractControlPolygon",
        component: "extract_control_polygon",
        example: "ExtractControlPolygon",
        help: "Connect the control points of selected curves with open or closed polylines.",
    },
    CommandSpec {
        name: "CurvatureComb",
        component: "curve_comb",
        example: "CurvatureComb 32 1",
        help: "selected curve(s): optional sample count (2..2048) and comb scale; inspect curvature and valid outputs",
    },
    CommandSpec {
        name: "CurveContinuity",
        component: "curve_continuity",
        example: "CurveContinuity 0.001 0.5 0.001",
        help: "two curves, first end to second start: optional gap, angle (degrees), curvature tolerances; ordered top to bottom, then left to right",
    },
    CommandSpec {
        name: "Match",
        component: "match_curve_ends",
        example: "Match tangent",
        help: "Match one open curve end to the other curve. Options: position/tangent/curvature and optional source and reference closest/start/end.",
    },
    CommandSpec {
        name: "BlendCurve",
        component: "blend_curve",
        example: "BlendCurve 1",
        help: "two curves, first end to second start: optional tangent tension (0..10, excluding 0); ordered top to bottom, then left to right",
    },
    CommandSpec {
        name: "Reverse",
        component: "reverse_curve",
        example: "Reverse",
        help: "selected curve(s): reverse direction",
    },
    CommandSpec {
        name: "Flip",
        component: "flip_geometry",
        example: "Flip",
        help: "Reverse selected curve directions or mesh face and vertex normals.",
    },
    CommandSpec {
        name: "Distance",
        component: "distance",
        example: "Distance 0 0 0 3 4 0",
        help: "Measure the distance between two XYZ points, or two selected point nodes.",
    },
    CommandSpec {
        name: "Angle",
        component: "angle_between_lines",
        example: "Angle 0 0 0 1 0 0 0 0 0 0 1 0",
        help: "Measure degrees between two directed lines using four XYZ endpoints.",
    },
    CommandSpec {
        name: "Radius",
        component: "curve_radius",
        example: "Radius 0.5",
        help: "Measure curvature radius on selected curves at a parameter from 0 to 1.",
    },
    CommandSpec {
        name: "Length",
        component: "curve_length",
        example: "Length",
        help: "selected curve(s): length",
    },
    CommandSpec {
        name: "Area",
        component: "area",
        example: "Area",
        help: "Measure the area of selected meshes or closed planar curves.",
    },
    CommandSpec {
        name: "AreaCentroid",
        component: "area_centroid",
        example: "AreaCentroid",
        help: "Place a point at the area centroid of each selected mesh or closed planar curve.",
    },
    CommandSpec {
        name: "Volume",
        component: "volume",
        example: "Volume",
        help: "selected mesh(es): signed volume; meaningful for closed meshes",
    },
    CommandSpec {
        name: "VolumeCentroid",
        component: "volume_centroid",
        example: "VolumeCentroid",
        help: "Place a live enclosed-volume centroid point. Use Cumulative for the combined center of selected closed meshes.",
    },
    CommandSpec {
        name: "BoundingBox",
        component: "bbox",
        example: "BoundingBox",
        help: "Show minimum and maximum coordinates. Use Box or Output=Curves for enclosing geometry, or Output=None for a dimension report. Supports World, CPlane, and Cumulative=No.",
    },
    CommandSpec {
        name: "Series",
        component: "series",
        example: "Series 0 1 10",
        help: "start step count; number list",
    },
    CommandSpec {
        name: "Range",
        component: "range",
        example: "Range 0 1 10",
        help: "start end steps; steps + 1 numbers",
    },
    CommandSpec {
        name: "Random",
        component: "random",
        example: "Random 0 10 10 1",
        help: "min max count seed; deterministic number list",
    },
];

const VIEW_COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        name: "PointsOn",
        component: "",
        example: "PointsOn",
        help: "Show the control points of one selected curve. Drag a control point to edit the curve in the current view.",
    },
    CommandSpec {
        name: "CagePointsOn",
        component: "",
        example: "CagePointsOn",
        help: "Show the eight controls of one selected cage or CageEdit result. Drag a corner in the current view to update linked objects.",
    },
    CommandSpec {
        name: "PointsOff",
        component: "",
        example: "PointsOff",
        help: "Hide the curve or cage control points.",
    },
    CommandSpec {
        name: "BlockManager",
        component: "",
        example: "BlockManager",
        help: "List named blocks, select their visible instances, and rename definitions.",
    },
    CommandSpec {
        name: "Gumball", component: "", example: "Gumball on",
        help: "Show or hide the viewport handles for moving, rotating, and scaling selected geometry.",
    },
    CommandSpec {
        name: "ClippingPlane", component: "clipping_plane", example: "ClippingPlane -5 -5 5 5",
        help: "Create a viewport clipping plane from two CPlane corners. Options include Offset n and Flip.",
    },
    CommandSpec {
        name: "EnableClippingPlane", component: "", example: "EnableClippingPlane",
        help: "Enable selected clipping planes in the modeling viewport.",
    },
    CommandSpec {
        name: "DisableClippingPlane", component: "", example: "DisableClippingPlane",
        help: "Disable selected clipping planes in the modeling viewport.",
    },
    CommandSpec {
        name: "SetDisplayMode", component: "", example: "SetDisplayMode Wireframe",
        help: "Switch the viewport between Shaded, Wireframe, and Zebra.",
    },
    CommandSpec {
        name: "MaxViewport", component: "", example: "MaxViewport",
        help: "Maximize the 3D viewport or restore the workspace panels. Use on or off to set it explicitly.",
    },
    CommandSpec {
        name: "Group", component: "", example: "Group Assembly",
        help: "Group the selected objects or groups. The name is optional.",
    },
    CommandSpec {
        name: "SelGroup", component: "", example: "SelGroup Assembly",
        help: "Select the visible objects in a named group. Omit the name to list groups.",
    },
    CommandSpec {
        name: "SetGroupName", component: "", example: "SetGroupName Assembly",
        help: "Rename the selected group.",
    },
    CommandSpec {
        name: "Ungroup", component: "", example: "Ungroup",
        help: "Release the selected groups and keep any groups nested inside them.",
    },
    CommandSpec {
        name: "UngroupAll", component: "", example: "UngroupAll",
        help: "Release the selected groups and all their nested groups.",
    },
    CommandSpec {
        name: "Layer", component: "", example: "Layer add Fixtures",
        help: "Create, activate, show, hide, select, color, rename, or delete layers. Use Layer list to see them.",
    },
    CommandSpec {
        name: "ChangeLayer", component: "", example: "ChangeLayer Fixtures",
        help: "Assign the selected geometry to a named layer or the current layer.",
    },
    CommandSpec {
        name: "ZoomNaked", component: "", example: "ZoomNaked All",
        help: "Frame naked mesh edges. Use All, Current, Next, or Previous.",
    },
    CommandSpec {
        name: "ZoomNonManifold", component: "", example: "ZoomNonManifold",
        help: "Frame edges shared by more than two faces. Use All, Current, Next, or Previous.",
    },
    CommandSpec {
        name: "ShowEdges", component: "", example: "ShowEdges Naked",
        help: "Highlight Naked, NonManifold, or All edges of selected visible meshes. Optional edge tolerance.",
    },
    CommandSpec {
        name: "ShowEdgesOff", component: "", example: "ShowEdgesOff",
        help: "Clear the highlighted mesh edges.",
    },
    CommandSpec {
        name: "CurvatureGraph", component: "", example: "CurvatureGraph 32 4",
        help: "Show curvature on selected visible curves. Optional sample count and scale.",
    },
    CommandSpec {
        name: "CurvatureGraphOff", component: "", example: "CurvatureGraphOff",
        help: "Hide the viewport curvature graph.",
    },
    CommandSpec {
        name: "ShowEnds", component: "", example: "ShowEnds",
        help: "Mark selected curves' Starts, Ends, Seams, or Joints. Use ShowEnds Zoom with All, Current, Next, or Previous.",
    },
    CommandSpec {
        name: "ShowEndsOff", component: "", example: "ShowEndsOff",
        help: "Hide the curve endpoint markers.",
    },
    CommandSpec {
        name: "DraftAngleAnalysis", component: "", example: "DraftAngleAnalysis -3 3",
        help: "Color selected surfaces by signed draft. Set lower and upper angles, then optionally WorldZ, CPlaneZ, View, or a pull vector.",
    },
    CommandSpec {
        name: "DraftAngleAnalysisOff", component: "", example: "DraftAngleAnalysisOff",
        help: "Hide the draft angle colors.",
    },
    CommandSpec {
        name: "Check", component: "", example: "Check",
        help: "Inspect selected meshes for invalid faces, open or non-manifold edges, and inconsistent winding.",
    },
    CommandSpec {
        name: "Zoom", component: "", example: "Zoom Selected",
        help: "Frame selected or visible geometry. Use Zoom Window to frame a dragged rectangle, or Zoom Factor n or Zoom Target x y z to adjust the view.",
    },
    CommandSpec {
        name: "Plan", component: "", example: "Plan",
        help: "Look straight down on the active construction plane in parallel projection.",
    },
    CommandSpec {
        name: "SetView", component: "", example: "SetView World Top",
        help: "Look from Top, Bottom, Front, Back, Right, or Left. SetView World uses world axes and supports Perspective. SetView CPlane uses the working plane axes and keeps the current projection.",
    },
    CommandSpec {
        name: "NamedView", component: "", example: "NamedView save Detail",
        help: "Save, update, restore, or delete a named camera view with its construction plane.",
    },
    CommandSpec {
        name: "NamedCPlane", component: "", example: "NamedCPlane save Fixture side",
        help: "Save, update, restore, list, or delete named construction planes.",
    },
    CommandSpec {
        name: "CopyCPlaneToAll", component: "", example: "CopyCPlaneToAll",
        help: "Copy the active construction plane's origin and orientation to all views.",
    },
    CommandSpec {
        name: "NamedSelections", component: "", example: "NamedSelections save Detail curves",
        help: "Save, add to, replace, select, or delete a named set of visible objects.",
    },
    CommandSpec { name: "SelAll", component: "", example: "SelAll", help: "Select all visible geometry." },
    CommandSpec { name: "SelNone", component: "", example: "SelNone", help: "Clear the selection." },
    CommandSpec { name: "SelPrev", component: "", example: "SelPrev", help: "Restore the previous selection. Use DeselectOthersBeforeSelect=No to add it to the current selection." },
    CommandSpec { name: "SelLast", component: "", example: "SelLast", help: "Select the last geometry changed in this workspace session. Use DeselectOthersBeforeSelect=No to add it to the current selection." },
    CommandSpec { name: "SelBadObjects", component: "", example: "SelBadObjects", help: "Select visible geometry with invalid defining data, collapsed curves, or mesh integrity problems." },
    CommandSpec { name: "SelControls", component: "", example: "SelControls", help: "Select active cage control points in the graph. Select a cage result first to limit the selection to its control points." },
    CommandSpec { name: "SelCaptives", component: "", example: "SelCaptives", help: "Select the visible objects linked to selected cage points, or all active cage results when nothing is selected." },
    CommandSpec { name: "SelParents", component: "", example: "SelParents", help: "Select the nearest visible source objects of the selection. Use All without a selection to find every source." },
    CommandSpec { name: "SelChildren", component: "", example: "SelChildren", help: "Select the nearest visible dependent objects of the selection. Use All without a selection to find every dependent." },
    CommandSpec { name: "SelObjectsWithHistory", component: "", example: "SelObjectsWithHistory", help: "Select visible objects driven by other geometry in the model." },
    CommandSpec { name: "SelBoundary", component: "", example: "SelBoundary Crossing", help: "Select by a closed curve in the active view. Use Window, Crossing, InvertWindow, or InvertCrossing." },
    CommandSpec { name: "SelChain", component: "", example: "SelChain ChainContinuity=Tangency", help: "Select curves joined end to end from one open curve. Options: Direction, ChainContinuity, GapTolerance, AngleTolerance, All." },
    CommandSpec { name: "SelDup", component: "", example: "SelDup", help: "Select coincident copies while retaining the first-created object in each match." },
    CommandSpec { name: "SelDupAll", component: "", example: "SelDupAll", help: "Select all visible objects with matching geometry at the same location." },
    CommandSpec { name: "SelLayer", component: "", example: "SelLayer Fixtures", help: "Select visible objects by layer name. Use SelLayer Pick to click an object on the layer." },
    CommandSpec { name: "SelLayerNumber", component: "", example: "SelLayerNumber 0", help: "Select visible objects by the layer order shown by Layer list. The default layer is 0." },
    CommandSpec { name: "Invert", component: "", example: "Invert", help: "Select visible geometry outside the current selection." },
    CommandSpec { name: "SelCrv", component: "", example: "SelCrv", help: "Select all visible curves." },
    CommandSpec { name: "SelPlanarCrv", component: "", example: "SelPlanarCrv", help: "Select visible curves that lie in a plane." },
    CommandSpec { name: "SelLine", component: "", example: "SelLine", help: "Select visible lines and straight single-span curves." },
    CommandSpec { name: "SelPolyline", component: "", example: "SelPolyline", help: "Select visible polylines." },
    CommandSpec { name: "SelShortCrv", component: "", example: "SelShortCrv 2", help: "Select visible curves shorter than the given length in model units." },
    CommandSpec { name: "SelSmall", component: "", example: "SelSmall 2", help: "Select visible objects whose bounding-box diagonal is smaller than the given size." },
    CommandSpec { name: "SelOpenCrv", component: "", example: "SelOpenCrv", help: "Select visible open curves." },
    CommandSpec { name: "SelClosedCrv", component: "", example: "SelClosedCrv", help: "Select visible closed curves." },
    CommandSpec { name: "SelMesh", component: "", example: "SelMesh", help: "Select visible meshes." },
    CommandSpec { name: "SelOpenMesh", component: "", example: "SelOpenMesh", help: "Select visible meshes with open boundary edges." },
    CommandSpec { name: "SelClosedMesh", component: "", example: "SelClosedMesh", help: "Select visible meshes with no open boundary edges." },
    CommandSpec { name: "SelNonManifold", component: "", example: "SelNonManifold", help: "Select visible meshes with edges shared by more than two faces." },
    CommandSpec { name: "SelPt", component: "", example: "SelPt", help: "Select visible points." },
    CommandSpec { name: "SelDot", component: "", example: "SelDot", help: "Select visible annotation dots." },
    CommandSpec { name: "SelText", component: "", example: "SelText", help: "Select visible planar text annotations." },
    CommandSpec {
        name: "Hide", component: "", example: "Hide",
        help: "Hide the selected visible objects in this workspace.",
    },
    CommandSpec {
        name: "Show", component: "", example: "Show",
        help: "Restore objects hidden with Hide.",
    },
    CommandSpec {
        name: "Isolate", component: "", example: "Isolate",
        help: "Keep the selected visible objects on screen while you work.",
    },
    CommandSpec {
        name: "Unisolate", component: "", example: "Unisolate",
        help: "End isolation and restore the previous object visibility.",
    },
    CommandSpec {
        name: "Lock", component: "", example: "Lock",
        help: "Lock the selected visible objects for viewport editing. They stay visible and available for snapping.",
    },
    CommandSpec {
        name: "Unlock", component: "", example: "Unlock",
        help: "Unlock all locked objects in the model.",
    },
    CommandSpec {
        name: "CPlane",
        component: "viewport_construction_plane",
        example: "CPlane 3Point 0 0 1 1 0 1 0 1 2",
        help: "Set the working plane with 3Point, XAxis, ZAxis, Vertical, Curve, Object, Origin, View, World, Elevation, Through, Rotate, or Reset. Use Object Face to pick a face of the selected mesh. Undo and Redo restore earlier choices in this view.",
    },
    CommandSpec {
        name: "Ortho",
        component: "set_ortho",
        example: "Ortho on",
        help: "Restrict new line and polyline segments to the Ortho angle. Enter on, off, or toggle.",
    },
    CommandSpec {
        name: "ProjectOsnap", component: "", example: "ProjectOsnap Enable",
        help: "Project object snaps to the active construction plane, or the previous point's elevation in Planar mode. Use Enable, Disable, or Toggle.",
    },
    CommandSpec {
        name: "Osnap", component: "", example: "Osnap Once End",
        help: "Use one object snap for the next viewport pick. Use Osnap Once Off to cancel it.",
    },
    CommandSpec {
        name: "DisableOsnap", component: "", example: "DisableOsnap On",
        help: "Suspend object snaps while keeping the chosen mode. Use On, Off, or Toggle. Hold Alt to reverse temporarily.",
    },
    CommandSpec {
        name: "SnapToLocked", component: "", example: "SnapToLocked Off",
        help: "Allow or suspend object snaps on locked geometry. Use On, Off, or Toggle.",
    },
    CommandSpec {
        name: "Planar", component: "set_planar", example: "Planar On",
        help: "Keep successive free picks at the previous point's construction-plane elevation. Use On, Off, or Toggle.",
    },
    CommandSpec {
        name: "Grid",
        component: "viewport_grid",
        example: "Grid 0.5",
        help: "Set both drawing and snap spacing. Use Grid lines, Grid snap, Grid hide, Grid show, or Grid reset for separate settings.",
    },
    CommandSpec {
        name: "OrthoAngle",
        component: "viewport_ortho_angle",
        example: "OrthoAngle 30",
        help: "Set the angle increment in degrees used by Ortho.",
    },
];

#[derive(Default)]
pub struct CommandPalette {
    pub open: bool,
    input: String,
    error: String,
    focus: bool,
    primary_curve: Option<NodeId>,
    second_rail: Option<NodeId>,
    mesh_report: Option<String>,
    block_manager: block_manager::BlockManager,
}

impl CommandPalette {
    pub fn show(&mut self) {
        self.open = true;
        self.focus = true;
        self.error.clear();
        self.primary_curve = None;
        self.second_rail = None;
    }

    pub fn shortcut(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| {
            i.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND,
                egui::Key::K,
            ))
        }) {
            self.show();
        }
    }

    fn examples(&mut self, ui: &mut egui::Ui) {
        let q = normalize(self.input.split_whitespace().next().unwrap_or(""));
        let mut matches = 0;
        for spec in COMMANDS.iter().chain(VIEW_COMMANDS).filter(|s| {
            q.is_empty() || normalize(s.name).contains(&q) || normalize(s.component).contains(&q)
        }) {
            matches += 1;
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(false, egui::RichText::new(spec.example).monospace())
                    .clicked()
                {
                    self.input = spec.example.into();
                    self.focus = true;
                    self.error.clear();
                }
            });
            ui.weak(spec.help);
            ui.add_space(5.0);
        }
        if matches == 0 {
            ui.weak("No command found. Clear the field to browse commands.");
        }
    }

    /// Return the completed command's output and new selected nodes.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        doc: &mut Document,
        selection: &BTreeSet<NodeId>,
        previous_selection: &BTreeSet<NodeId>,
        viewport: &mut crate::viewport::ViewportPanel,
    ) -> Option<CommandResult> {
        if let Some(result) = self.block_manager.ui(ctx, doc, selection, viewport) {
            return Some(result);
        }
        if let Some(report) = &self.mesh_report {
            let mut report_open = true;
            egui::Window::new("Mesh Check")
                .id(egui::Id::new("mantis_mesh_check"))
                .open(&mut report_open)
                .default_width(440.0)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(310.0)
                        .show(ui, |ui| {
                            ui.label(report);
                        });
                    ui.separator();
                    if ui.button("Copy report").clicked() {
                        ctx.copy_text(report.clone());
                    }
                });
            if !report_open {
                self.mesh_report = None;
            }
        }
        if !self.open {
            return None;
        }
        let selection =
            &*crate::viewport::object_locks::unlocked_selection(doc.display_graph(), selection);
        let mut open = self.open;
        let mut run = false;
        let screen = ctx.screen_rect().size();
        let compact = crate::app::compact_layout(screen);
        let window = if compact {
            // Leave room for the frame, title bar and a small screen inset.
            let size = (screen - egui::vec2(36.0, 72.0))
                .clamp(egui::vec2(160.0, 60.0), egui::vec2(560.0, 460.0));
            egui::Window::new("Commands")
                .id(egui::Id::new("mantis_commands_compact"))
                .anchor(egui::Align2::CENTER_TOP, [0.0, 8.0])
                .fixed_size(size)
                .collapsible(false)
        } else {
            egui::Window::new("Commands · Ctrl / Cmd + K")
                .id(egui::Id::new("mantis_commands"))
                .default_width(560.0)
                .resizable(true)
        };
        window.open(&mut open).show(ctx, |ui| {
            if compact {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                ui.spacing_mut().interact_size.y = 32.0;
            } else {
                ui.label("Type a command and numbers, then Enter. Click an example to edit it.");
                ui.weak("Coordinates use world axes. Angles are degrees. Numbers accept commas or spaces.");
            }
            let mut reset_scroll = self.focus;
            ui.horizontal(|ui| {
                let entry = egui::TextEdit::singleline(&mut self.input).hint_text("Circle 5");
                let mut button = egui::Button::new("Run");
                let response = if compact {
                    let button_size = egui::vec2(60.0, 36.0);
                    let width = ui.available_width() - ui.spacing().item_spacing.x - button_size.x;
                    button = button.min_size(button_size);
                    ui.add_sized([width, button_size.y], entry.vertical_align(egui::Align::Center))
                } else {
                    ui.add(entry.desired_width(410.0))
                };
                if std::mem::take(&mut self.focus) { response.request_focus(); }
                reset_scroll |= response.changed();
                run |= (response.has_focus() || response.lost_focus())
                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let view_command = parse(&self.input).is_ok_and(|(spec, _)| VIEW_COMMANDS.iter().any(|view| view.name == spec.name));
                run |= ui.add_enabled(doc.editable() || view_command, button).clicked();
            });
            let mut body = |ui: &mut egui::Ui| {
                if !doc.editable() { ui.colored_label(egui::Color32::LIGHT_RED, "History is read-only. Return to the latest block to edit the model."); }
                if compact {
                    ui.weak(format!("{} selected · Choose an example to edit it.", selection.len()));
                } else {
                    ui.weak(format!("{} selected node(s). Operations connect to their first output; Shift-click nodes for multiple selection.", selection.len()));
                }
                let primary_label = parse(&self.input).ok().and_then(|(spec, options)| match spec.name {
                    "Split" | "Trim" => Some((false, "Target curve. The other selected curves are cutters.")),
                    "CurveBoolean" if options.first().is_some_and(|mode| mode.eq_ignore_ascii_case("difference")) =>
                        Some((false, "Keep the target curve region outside the other selected curves.")),
                    "MeshBooleanSplit" => Some((false, "Target mesh. The other selected mesh is the cutter.")),
                    "Sweep1" => Some((false, "Rail curve. The other selected curves are sections.")),
                    "Sweep2" => Some((true, "Choose the first and second rail. The other selected curves are sections.")),
                    "Flow" => Some((true, "Choose the straight base line first and the target curve second. The other selected nodes are curves or meshes.")),
                    "Project" | "Pull" => Some((false, "Target mesh. The other selected nodes are points or curves.")),
                    "Match" => Some((false, "Curve to edit. The other curve provides the reference endpoint.")),
                    "ArrayCrv" => Some((false, "Path curve. The other selected nodes are copied along it.")),
                    "OrientOnCrv" => Some((false, "Guide curve. The other selected objects are oriented along it.")),
                    "OrientOnSrf" => Some((false, "Target surface mesh. The other selected objects are placed on it.")),
                    _ => None,
                });
                if let Some((two_rails, primary_label)) = primary_label.filter(|(two, _)| selection.len() >= 2 + usize::from(*two)) {
                    let ordered = ordered_selection(doc, selection);
                    if !self.primary_curve.is_some_and(|target| ordered.contains(&target)) {
                        self.primary_curve = ordered.first().copied();
                    }
                    let label = |i: usize, id: NodeId| {
                        let node = &doc.graph.nodes[&id];
                        let name = node.params.get("label").and_then(ParamValue::as_text)
                            .filter(|label| !label.trim().is_empty())
                            .or_else(|| doc.registry.get(&node.type_name).map(|component| component.label()))
                            .unwrap_or(&node.type_name);
                        format!("{} · {}", i + 1, name)
                    };
                    if let Some(index) = ordered.iter().position(|id| Some(*id) == self.primary_curve) {
                        egui::ComboBox::from_id_salt("primary_curve")
                            .selected_text(label(index, ordered[index]))
                            .show_ui(ui, |ui| {
                                for (i, &id) in ordered.iter().enumerate() {
                                    ui.selectable_value(&mut self.primary_curve, Some(id), label(i, id));
                                }
                            });
                    }
                    if two_rails {
                        let available: Vec<_> = ordered.iter().copied().filter(|id| Some(*id) != self.primary_curve).collect();
                        if !self.second_rail.is_some_and(|rail| available.contains(&rail)) {
                            self.second_rail = available.first().copied();
                        }
                        if let Some(index) = ordered.iter().position(|id| Some(*id) == self.second_rail) {
                            egui::ComboBox::from_id_salt("second_rail")
                                .selected_text(label(index, ordered[index]))
                                .show_ui(ui, |ui| {
                                    for (i, &id) in ordered.iter().enumerate() {
                                        if Some(id) != self.primary_curve {
                                            ui.selectable_value(&mut self.second_rail, Some(id), label(i, id));
                                        }
                                    }
                                });
                        }
                    }
                    ui.weak(primary_label);
                }
                if !self.error.is_empty() { ui.colored_label(egui::Color32::LIGHT_RED, &self.error); }
                ui.separator();
                if compact {
                    self.examples(ui);
                } else {
                    egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| self.examples(ui));
                    ui.separator();
                    ui.weak("Modeling commands build an editable graph and take one Undo step. Select a node to inspect inputs and outputs. Right-click the graph for all components.");
                }
            };
            if compact {
                // Keep entry and Run in reach even with long errors or multiple rail selectors.
                let mut scroll = egui::ScrollArea::vertical().min_scrolled_height(0.0);
                if reset_scroll {
                    scroll = scroll.vertical_scroll_offset(0.0);
                }
                scroll.show(ui, body);
            } else {
                body(ui);
            }
        });
        self.open = open;
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.open = false;
        }
        if run && self.open {
            let result = match parse(&self.input) {
                Ok((spec, _)) if matches!(spec.name, "Text" | "TextObject") => parse_planar_text(
                    &self.input,
                    spec.name,
                )
                .and_then(|(output, height, origin, text)| {
                    if !doc.editable() {
                        return Err(
                            "History is read-only; return to the latest block first.".into()
                        );
                    }
                    if let Some(origin) = origin {
                        let layer = viewport.active_layer(&doc.graph);
                        place_text(
                            doc,
                            height,
                            origin,
                            text,
                            viewport.construction_plane(),
                            layer,
                            output,
                        )
                    } else {
                        viewport
                            .start_planar_text(height, text, output)
                            .map(|message| CommandResult {
                                selection: selection.clone(),
                                message,
                            })
                    }
                }),
                Ok((spec, options)) if spec.name == "ClippingPlane" && options.is_empty() => {
                    viewport
                        .start_clipping_plane(doc.editable())
                        .map(|message| CommandResult {
                            selection: selection.clone(),
                            message,
                        })
                }
                Ok((spec, options))
                    if spec.name == "RevCloud"
                        && (revision_cloud_points_arguments(&options).is_some()
                            || (options.is_empty() && selection.is_empty())) =>
                {
                    let options = revision_cloud_points_arguments(&options).unwrap_or_default();
                    parse_revision_cloud_points(options).and_then(|(style, points)| {
                        if points.is_empty() {
                            viewport
                                .start_revision_cloud(doc.editable(), style)
                                .map(|message| CommandResult {
                                    selection: selection.clone(),
                                    message,
                                })
                        } else {
                            let layer = viewport.active_layer(&doc.graph);
                            place_revision_cloud_points(
                                doc,
                                &points,
                                style,
                                viewport.construction_plane(),
                                layer,
                            )
                        }
                    })
                }
                Ok((spec, _)) if spec.name == "Leader" && !leader_uses_coordinates(&self.input) => {
                    let text = annotation_arguments(&self.input).unwrap_or("Note");
                    let text = text.trim_start().strip_prefix('|').unwrap_or(text);
                    viewport
                        .start_leader(doc.editable(), text)
                        .map(|message| CommandResult {
                            selection: selection.clone(),
                            message,
                        })
                }
                Ok((spec, options)) if MeasurementDimension::for_command(spec.name).is_some() => {
                    let measurement = MeasurementDimension::for_command(spec.name)
                        .expect("a measurement command matched");
                    execute_viewport_measurement(doc, selection, &options, measurement, viewport)
                }
                Ok((spec, options))
                    if spec.name == "DimAngle" && strip_angle_points(&options).1.is_empty() =>
                {
                    let (points, _) = strip_angle_points(&options);
                    let source = if points {
                        Ok(None)
                    } else if selection.len() == 2 {
                        angular_source(doc, selection).map(Some)
                    } else {
                        Ok(angular_source(doc, selection).ok())
                    };
                    source
                        .and_then(|source| viewport.start_angular_dimension(doc.editable(), source))
                        .map(|message| CommandResult {
                            selection: selection.clone(),
                            message,
                        })
                }
                Ok((spec, options))
                    if spec.name == "Dim" && linear_dimension_options(&options).2.is_empty() =>
                {
                    let (axis, sequence, _) = linear_dimension_options(&options);
                    viewport
                        .start_linear_dimension(doc.editable(), axis, sequence)
                        .map(|message| CommandResult {
                            selection: selection.clone(),
                            message,
                        })
                }
                Ok((spec, options)) if spec.name == "DimRotated" && options.len() <= 1 => options
                    .first()
                    .map(|angle| rotated_dimension_angle(angle))
                    .transpose()
                    .and_then(|angle| viewport.start_rotated_dimension(doc.editable(), angle))
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options))
                    if spec.name == "DimOrdinate" && ordinate_options(&options).2.is_empty() =>
                {
                    let (axis, absolute, _) = ordinate_options(&options);
                    viewport
                        .start_ordinate_dimension(doc.editable(), axis, absolute)
                        .map(|message| CommandResult {
                            selection: selection.clone(),
                            message,
                        })
                }
                Ok((spec, options)) if spec.name == "DimAligned" && options.is_empty() => viewport
                    .start_aligned_dimension(doc.editable())
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options))
                    if matches!(spec.name, "DimRadius" | "DimDiameter") && options.is_empty() =>
                {
                    radial_source(doc, selection).map(|(source, curve)| {
                        viewport.start_radial_dimension(source, curve, spec.name == "DimDiameter");
                        CommandResult {
                            selection: selection.clone(),
                            message: "Pick the dimension label location.".into(),
                        }
                    })
                }
                Ok((spec, options)) if spec.name == "Layer" => viewport
                    .layer_command(doc, selection, &options)
                    .map(|(selection, message)| CommandResult { selection, message }),
                Ok((spec, options)) if matches!(spec.name, "SelLayer" | "SelLayerNumber") => {
                    viewport
                        .select_layer_command(doc, selection, spec.name, &options)
                        .map(|(selection, message)| CommandResult { selection, message })
                }
                Ok((spec, options)) if spec.name == "ChangeLayer" => viewport
                    .change_layer(doc, selection, &options.join(" "))
                    .map(|(selection, message)| CommandResult { selection, message }),
                Ok((spec, options)) if matches!(spec.name, "Lock" | "Unlock") => viewport
                    .object_lock_command(doc, selection, spec.name, &options)
                    .map(|(selection, message)| CommandResult { selection, message }),
                Ok((spec, options))
                    if matches!(
                        spec.name,
                        "Group" | "SelGroup" | "SetGroupName" | "Ungroup" | "UngroupAll"
                    ) =>
                {
                    viewport
                        .group_command(doc, selection, spec.name, &options)
                        .map(|(selection, message)| CommandResult { selection, message })
                }
                Ok((spec, options)) if spec.name == "CPlane" => {
                    let message = match options.as_slice() {
                        [mode, face]
                            if mode.eq_ignore_ascii_case("object")
                                && face.eq_ignore_ascii_case("face") =>
                        {
                            viewport.pick_construction_plane_face(selection)
                        }
                        _ => viewport
                            .construction_plane_command(&options, selection)
                            .map(|()| "Construction plane updated.".into()),
                    };
                    message.map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    })
                }
                Ok((spec, options)) if spec.name == "CopyCPlaneToAll" => viewport
                    .copy_cplane_command(&options)
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options)) if spec.name == "Gumball" => viewport
                    .set_transform_handles(&options)
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options)) if spec.name == "SetDisplayMode" => viewport
                    .display_command(doc.display_graph(), selection, &options)
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options))
                    if matches!(spec.name, "PointsOn" | "CagePointsOn" | "PointsOff") =>
                {
                    viewport
                        .control_points_command(doc, spec.name, &options, selection)
                        .map(|message| CommandResult {
                            selection: selection.clone(),
                            message,
                        })
                }
                Ok((spec, options)) if spec.name == "MaxViewport" => viewport
                    .maximize_command(&options)
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options)) if spec.name == "ProjectOsnap" => viewport
                    .set_snap_projection(&options)
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options)) if spec.name == "Osnap" => viewport
                    .one_shot_snap_command(&options)
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options)) if spec.name == "DisableOsnap" => viewport
                    .set_object_snap_suspension(&options)
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options)) if spec.name == "SnapToLocked" => viewport
                    .set_snap_to_locked(&options)
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options)) if spec.name == "Planar" => {
                    viewport.set_planar(&options).map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    })
                }
                Ok((spec, options)) if spec.name == "Ortho" => {
                    viewport.set_ortho(&options).map(|()| CommandResult {
                        selection: selection.clone(),
                        message: if viewport.ortho {
                            "Ortho on"
                        } else {
                            "Ortho off"
                        }
                        .into(),
                    })
                }
                Ok((spec, options)) if spec.name == "Grid" || spec.name == "OrthoAngle" => {
                    let message = if spec.name == "Grid" {
                        viewport.set_grid(&options)
                    } else {
                        viewport.set_ortho_angle(&options)
                    };
                    message.map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    })
                }
                Ok((spec, options))
                    if matches!(spec.name, "Hide" | "Show" | "Isolate" | "Unisolate") =>
                {
                    viewport
                        .change_object_visibility(doc, selection, spec.name, &options)
                        .map(|(selection, message)| CommandResult { selection, message })
                }
                Ok((spec, options)) if matches!(spec.name, "SelControls" | "SelCaptives") => {
                    let controls = spec.name == "SelControls";
                    select_cage_links(doc.display_graph(), selection, controls, &options).map(
                        |mut result| {
                            if !controls {
                                result.selection = viewport.visible_selection(&result.selection);
                                result.message =
                                    format!("Selected {} cage result(s).", result.selection.len());
                            }
                            result
                        },
                    )
                }
                Ok((spec, options)) if spec.name == "SelPrev" => {
                    restore_selection(viewport, selection, previous_selection, spec.name, &options)
                }
                Ok((spec, options)) if spec.name == "SelLast" => {
                    let last_edit = doc.last_model_edit();
                    restore_selection(viewport, selection, &last_edit, spec.name, &options)
                }
                Ok((spec, options))
                    if matches!(
                        spec.name,
                        "SelParents" | "SelChildren" | "SelObjectsWithHistory"
                    ) =>
                {
                    select_history_geometry(doc, viewport, selection, spec.name, &options)
                }
                Ok((spec, options))
                    if matches!(
                        spec.name,
                        "SelAll"
                            | "SelNone"
                            | "Invert"
                            | "SelBoundary"
                            | "SelChain"
                            | "SelBadObjects"
                            | "SelCrv"
                            | "SelPlanarCrv"
                            | "SelLine"
                            | "SelPolyline"
                            | "SelShortCrv"
                            | "SelSmall"
                            | "SelOpenCrv"
                            | "SelClosedCrv"
                            | "SelMesh"
                            | "SelOpenMesh"
                            | "SelClosedMesh"
                            | "SelNonManifold"
                            | "SelPt"
                            | "SelDot"
                            | "SelText"
                    ) =>
                {
                    viewport
                        .select_objects(selection, spec.name, &options)
                        .map(|selection| {
                            let message = format!("Selected {} object(s).", selection.len());
                            CommandResult { selection, message }
                        })
                }
                Ok((spec, options)) if spec.name == "NamedView" => viewport
                    .named_view_command(&options)
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options)) if spec.name == "NamedCPlane" => viewport
                    .named_cplane_command(&options)
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options)) if spec.name == "Zoom" => viewport
                    .zoom_command(selection, &options)
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options)) if matches!(spec.name, "SetView" | "Plan") => viewport
                    .view_command(spec.name, &options)
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options)) if spec.name == "ShowEdges" => viewport
                    .show_edges(selection, &options)
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options))
                    if matches!(spec.name, "CurvatureGraph" | "CurvatureGraphOff") =>
                {
                    viewport
                        .curvature_graph_command(spec.name, &options, selection)
                        .map(|message| CommandResult {
                            selection: selection.clone(),
                            message,
                        })
                }
                Ok((spec, options)) if matches!(spec.name, "ShowEnds" | "ShowEndsOff") => viewport
                    .curve_ends_command(spec.name, &options, selection)
                    .map(|message| CommandResult {
                        selection: selection.clone(),
                        message,
                    }),
                Ok((spec, options))
                    if matches!(spec.name, "DraftAngleAnalysis" | "DraftAngleAnalysisOff") =>
                {
                    viewport
                        .draft_angle_command(doc.display_graph(), spec.name, &options, selection)
                        .map(|message| CommandResult {
                            selection: selection.clone(),
                            message,
                        })
                }
                Ok((spec, options)) if matches!(spec.name, "ZoomNaked" | "ZoomNonManifold") => {
                    use mantis_kernel::solid::MeshEdgeKind;
                    let kind = if spec.name == "ZoomNaked" {
                        MeshEdgeKind::Naked
                    } else {
                        MeshEdgeKind::NonManifold
                    };
                    viewport
                        .zoom_mesh_edges(selection, kind, &options)
                        .map(|message| CommandResult {
                            selection: selection.clone(),
                            message,
                        })
                }
                Ok((spec, options)) if spec.name == "ShowEdgesOff" => {
                    if options.is_empty() {
                        viewport.clear_edge_overlay();
                        Ok(CommandResult {
                            selection: selection.clone(),
                            message: "Mesh edges cleared.".into(),
                        })
                    } else {
                        Err("ShowEdgesOff takes no arguments.".into())
                    }
                }
                Ok((spec, options)) if spec.name == "NamedSelections" => viewport
                    .named_selection_command(selection, &options)
                    .map(|(selection, message)| CommandResult { selection, message }),
                Ok((spec, options)) if spec.name == "ExplodeBlock" => {
                    explode_block::execute(doc, selection, &options, Some(viewport))
                }
                Ok((spec, options)) if spec.name == "BlockManager" => {
                    if !options.is_empty() {
                        Err("BlockManager takes no arguments.".into())
                    } else {
                        self.block_manager.open = true;
                        self.open = false;
                        ctx.request_repaint();
                        return None;
                    }
                }
                Ok((spec, options)) if spec.name == "Check" => {
                    check_mesh_selection(doc, selection, &options).map(|(count, report)| {
                        self.mesh_report = Some(report);
                        CommandResult {
                            selection: selection.clone(),
                            message: format!("Checked {count} mesh object(s)."),
                        }
                    })
                }
                Ok((spec, options)) if matches!(spec.name, "SelDup" | "SelDupAll") => {
                    if options.is_empty() {
                        let selection =
                            viewport.select_duplicate_objects(doc, spec.name == "SelDupAll");
                        let message = format!("Selected {} object(s).", selection.len());
                        Ok(CommandResult { selection, message })
                    } else {
                        Err(format!("{} takes no arguments.", spec.name))
                    }
                }
                Ok(_) => {
                    let layer = viewport.active_layer(&doc.graph);
                    execute_with_context(
                        doc,
                        selection,
                        &self.input,
                        self.primary_curve,
                        self.second_rail,
                        CommandPlanes {
                            construction: Some(viewport.construction_plane()),
                            view: Some(viewport.camera.drawing_view()),
                        },
                        layer,
                    )
                }
                Err(error) => Err(error),
            };
            match result {
                Ok(result) => {
                    self.open = false;
                    return Some(result);
                }
                Err(error) => {
                    self.error = error;
                    self.focus = true;
                }
            }
        }
        None
    }
}

pub struct CommandResult {
    pub selection: BTreeSet<NodeId>,
    pub message: String,
}

fn check_mesh_selection(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
) -> Result<(usize, String), String> {
    const MAX_MESHES: usize = 16;
    let tolerance = match args {
        [] => 1e-7,
        [value] => value
            .parse::<f64>()
            .ok()
            .filter(|value| (1e-9..=1.0).contains(value))
            .ok_or("Use a tolerance from 1e-9 to 1 model unit.")?,
        _ => return Err("Use Check with an optional tolerance.".into()),
    };
    doc.evaluate();
    let graph = doc.display_graph();
    let mut blocks = Vec::new();
    for &node in selection {
        let Some(outputs) = doc.last_eval.outputs.get(&node) else {
            continue;
        };
        let label = graph
            .nodes
            .get(&node)
            .and_then(|node| doc.registry.get(&node.type_name))
            .map_or("Mesh", |component| component.label());
        let mut remaining: Vec<_> = outputs.iter().rev().collect();
        let mut index = 0;
        while let Some(value) = remaining.pop() {
            let mesh = match value {
                Value::Mesh(mesh) => mesh,
                Value::List(values) => {
                    remaining.extend(values.iter().rev());
                    continue;
                }
                _ => continue,
            };
            if blocks.len() == MAX_MESHES {
                return Err(format!("Select up to {MAX_MESHES} meshes for one check."));
            }
            index += 1;
            let heading = format!("{label} · {node} · Mesh {index}");
            let details = match mantis_kernel::solid::check_mesh(mesh, tolerance) {
                Ok(report) => {
                    let mut lines = vec![format!(
                        "{} vertices · {} triangles",
                        report.vertices, report.triangles
                    )];
                    if report.triangles == 0 {
                        lines.push("No faces".into());
                    }
                    let findings = [
                        (report.invalid_vertices, "invalid vertices"),
                        (report.invalid_triangles, "faces with invalid vertices"),
                        (report.degenerate_triangles, "degenerate faces"),
                        (report.duplicate_triangles, "duplicate faces"),
                        (report.boundary_edges, "open boundary edges"),
                        (report.non_manifold_edges, "non-manifold edges"),
                        (report.inconsistent_edges, "edges with inconsistent winding"),
                        (report.invalid_normals, "invalid vertex normals"),
                    ];
                    for (count, label) in findings {
                        if count > 0 {
                            lines.push(format!("{count} {label}"));
                        }
                    }
                    if report.missing_normals {
                        lines.push("Vertex normals are missing or incomplete".into());
                    }
                    if lines.len() == 1 {
                        lines.push("No face or edge problems found".into());
                    }
                    lines.join("\n")
                }
                Err(error) => error,
            };
            blocks.push(format!("{heading}\n{details}"));
        }
    }
    if blocks.is_empty() {
        return Err("Select one or more meshes in the viewport or graph.".into());
    }
    let count = blocks.len();
    Ok((
        count,
        format!("Edge tolerance {tolerance:e}\n\n{}", blocks.join("\n\n")),
    ))
}

/// Collect the same preview-enabled meshes shown by the viewport, rebasing
/// triangle indices when multiple objects are appended.
fn visible_mesh(
    doc: &mut Document,
    visibility: &crate::viewport::ObjectVisibility,
) -> Result<mantis_kernel::Mesh, String> {
    doc.evaluate();
    let mut merged = mantis_kernel::Mesh::new();
    for item in crate::viewport::collect_scene(doc.display_graph(), &doc.last_eval, visibility) {
        if let crate::viewport::SceneGeom::Mesh(mesh) = item.geom {
            merged.append(&mesh);
        }
    }
    if merged.triangle_count() == 0 {
        return Err(
            "No visible meshes to export. Create a solid or surface, and enable its preview."
                .into(),
        );
    }
    Ok(merged)
}

pub fn visible_mesh_obj(
    doc: &mut Document,
    visibility: &crate::viewport::ObjectVisibility,
) -> Result<String, String> {
    let mesh = visible_mesh(doc, visibility)?;
    Ok(format!("# MantisCAD visible meshes\n{}", mesh.to_obj()))
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum StlEncoding {
    #[default]
    Binary,
    Ascii,
}

pub fn visible_mesh_stl(
    doc: &mut Document,
    visibility: &crate::viewport::ObjectVisibility,
    encoding: StlEncoding,
) -> Result<Vec<u8>, String> {
    let mesh = visible_mesh(doc, visibility)?;
    match encoding {
        StlEncoding::Binary => mesh.to_binary_stl(),
        StlEncoding::Ascii => mesh.to_ascii_stl().map(String::into_bytes),
    }
}

fn dxf_linear_dimension(
    dimension: mantis_graph::AlignedDimension,
) -> Option<mantis_kernel::dxf::DxfLinearDimension> {
    let plane = if dimension.axis().is_some() {
        let [first, second] = dimension.extension_ends();
        let x_axis = (second - first).normalized();
        let first_extension = first - dimension.start;
        let second_extension = second - dimension.end;
        let extension = if first_extension.length() >= second_extension.length() {
            first_extension
        } else {
            second_extension
        };
        let y_axis = extension.normalized();
        if y_axis == mantis_kernel::Vec3::ZERO || x_axis.dot(y_axis).abs() > 1e-8 {
            return None;
        }
        Some(Plane {
            origin: dimension.placement,
            x_axis,
            y_axis,
        })
    } else {
        None
    };
    Some(mantis_kernel::dxf::DxfLinearDimension {
        start: dimension.start,
        end: dimension.end,
        placement: dimension.placement,
        plane,
    })
}

pub fn visible_dxf(
    doc: &mut Document,
    visibility: &crate::viewport::ObjectVisibility,
) -> Result<(String, usize), String> {
    use crate::viewport::{layers, SceneGeom};
    use mantis_kernel::dxf::{self, DxfEntity, DxfGeometry, DxfLayerStyle, DxfText};

    doc.evaluate();
    let graph = doc.display_graph();
    let mut entities = Vec::new();
    let mut layer_styles = BTreeMap::new();
    let mut omitted = 0;
    for item in crate::viewport::collect_scene(graph, &doc.last_eval, visibility) {
        if graph.nodes[&item.node].type_name == "cage_control" {
            continue;
        }
        let geometry = match item.geom {
            SceneGeom::Curve(curve) => DxfGeometry::Curve((*curve).clone()),
            SceneGeom::Point(point) => DxfGeometry::Point(point),
            SceneGeom::PlanarText(text) => {
                let annotation = DxfText {
                    origin: text.origin,
                    right: text.right,
                    up: text.up,
                    text: text.text.to_string(),
                };
                if text.baseline && annotation.can_export_single_line() {
                    DxfGeometry::SingleLineText(annotation)
                } else if !text.baseline && annotation.can_export_multiline() {
                    DxfGeometry::MultilineText(annotation)
                } else {
                    omitted += 1;
                    continue;
                }
            }
            SceneGeom::AlignedDimension(dimension) => {
                let Some(annotation) = dxf_linear_dimension(dimension) else {
                    omitted += 1;
                    continue;
                };
                DxfGeometry::LinearDimension(annotation)
            }
            SceneGeom::OrdinateDimension(dimension) => {
                DxfGeometry::OrdinateDimension(dxf::DxfOrdinateDimension {
                    plane: dimension.plane,
                    feature: dimension.feature,
                    placement: dimension.placement,
                    vertical: dimension.axis == mantis_graph::DimensionAxis::Vertical,
                    absolute_label: dimension.absolute_label,
                })
            }
            SceneGeom::AngularDimension(dimension) => {
                let mantis_kernel::Curve::Arc {
                    plane, end_angle, ..
                } = dimension.arc()
                else {
                    unreachable!("angular dimension always returns an arc");
                };
                DxfGeometry::AngularDimension(dxf::DxfAngularDimension {
                    apex: dimension.apex,
                    first: dimension.first,
                    second: dimension.second,
                    placement: dimension.label(),
                    normal: plane.normal() * end_angle.signum(),
                })
            }
            SceneGeom::RadialDimension(dimension) => {
                DxfGeometry::RadialDimension(dxf::DxfRadialDimension {
                    center: dimension.center,
                    rim: dimension.rim,
                    label: dimension.label,
                    diameter: dimension.diameter,
                })
            }
            SceneGeom::LeaderAnnotation(leader) => DxfGeometry::Leader(dxf::DxfLeader {
                points: leader.points().to_vec(),
                text: leader.text.to_string(),
            }),
            SceneGeom::Mesh(mesh) if dxf::can_export_solid_hatch(&mesh) => {
                DxfGeometry::SolidHatch(vec![(*mesh).clone()])
            }
            SceneGeom::Mesh(_) | SceneGeom::AnnotationDot(_) => {
                omitted += 1;
                continue;
            }
        };
        let layer_id = graph
            .nodes
            .get(&item.node)
            .and_then(|node| layers::membership(graph, node));
        let layer = layer_id
            .and_then(|layer| graph.nodes.get(&layer))
            .map_or_else(String::new, layers::name);
        if let Some(color) = layer_id.and_then(|layer| layers::color(graph, layer)) {
            layer_styles
                .entry(layer.to_lowercase())
                .or_insert(DxfLayerStyle {
                    color: Some(color),
                    visible: true,
                });
        }
        entities.push(DxfEntity { layer, geometry });
    }
    if entities.is_empty() {
        return Err(
            "DXF export needs a visible point, curve, planar fill, or supported drawing annotation.".into(),
        );
    }
    Ok((
        dxf::write_ascii_with_layer_styles(&entities, &layer_styles)?,
        omitted,
    ))
}

#[derive(Clone, Copy)]
pub enum GeometryImportFormat {
    Stl,
    Obj,
    Dxf,
}

impl GeometryImportFormat {
    pub const ALL: [Self; 3] = [Self::Stl, Self::Obj, Self::Dxf];

    pub fn from_extension(extension: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|format| format.extension() == extension)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Stl => "STL",
            Self::Obj => "OBJ",
            Self::Dxf => "DXF",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Stl => "stl",
            Self::Obj => "obj",
            Self::Dxf => "dxf",
        }
    }

    pub fn size_limit(self) -> usize {
        match self {
            Self::Stl => mantis_kernel::MAX_STL_BYTES,
            Self::Obj => mantis_kernel::MAX_OBJ_BYTES,
            Self::Dxf => mantis_kernel::dxf::MAX_DXF_BYTES,
        }
    }

    pub fn file_label(self) -> &'static str {
        match self {
            Self::Stl => "STL mesh",
            Self::Obj => "OBJ mesh",
            Self::Dxf => "DXF drawing",
        }
    }
}

pub fn import_geometry_file(
    doc: &mut Document,
    format: GeometryImportFormat,
    filename: &str,
    bytes: &[u8],
) -> Result<CommandResult, String> {
    use mantis_graph::geometry::{GeometryData, GeometryRecord};

    if !doc.editable() {
        return Err(format!(
            "{} import requires an editable workspace.",
            format.label()
        ));
    }
    let name: String = std::path::Path::new(filename)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|character| !character.is_control())
        .take(80)
        .collect();
    let name = if name.is_empty() {
        format.file_label().to_string()
    } else {
        name
    };
    let mesh = match format {
        GeometryImportFormat::Stl => Some(mantis_kernel::Mesh::from_stl(bytes)?),
        GeometryImportFormat::Obj => Some(mantis_kernel::Mesh::from_obj(bytes)?),
        GeometryImportFormat::Dxf => None,
    };
    let (records, message, layer_styles) = if let Some(mut mesh) = mesh {
        let triangles = mesh.triangle_count();
        mesh.normals.clear(); // Imported geometry recomputes normals on evaluation.
        let message = format!("Imported {name} with {triangles} triangles.");
        (
            vec![GeometryRecord {
                name,
                layer: String::new(),
                geometry: GeometryData::Mesh { mesh },
                source: None,
            }],
            message,
            BTreeMap::new(),
        )
    } else {
        use mantis_kernel::dxf::{self, DxfGeometry};
        let drawing = dxf::read_ascii(bytes)?;
        let mut message = format!("Imported {} objects from {name}.", drawing.entities.len());
        if drawing.skipped > 0 {
            message.push_str(&format!(
                " Skipped {} paper-space or unsupported objects.",
                drawing.skipped
            ));
        }
        let records = drawing
            .entities
            .into_iter()
            .enumerate()
            .map(|(index, entity)| {
                let geometry = match entity.geometry {
                    DxfGeometry::Point(point) => GeometryData::Point { point },
                    DxfGeometry::Curve(curve) => GeometryData::Curve { curve },
                    DxfGeometry::PatternHatch(marks) => GeometryData::Collection {
                        items: marks
                            .into_iter()
                            .map(|mark| match mark {
                                dxf::DxfHatchMark::Stroke(curve) => GeometryData::Curve { curve },
                                dxf::DxfHatchMark::Dot(point) => GeometryData::Point { point },
                            })
                            .collect(),
                    },
                    DxfGeometry::SolidHatch(mut fills) => {
                        if fills.len() == 1 {
                            GeometryData::Mesh {
                                mesh: fills.pop().expect("one hatch fill"),
                            }
                        } else {
                            GeometryData::Collection {
                                items: fills
                                    .into_iter()
                                    .map(|mesh| GeometryData::Mesh { mesh })
                                    .collect(),
                            }
                        }
                    }
                    DxfGeometry::LinearDimension(dimension) => GeometryData::LinearDimension {
                        start: dimension.start,
                        end: dimension.end,
                        placement: dimension.placement,
                        plane: dimension.plane,
                    },
                    DxfGeometry::Leader(leader) => GeometryData::LeaderAnnotation {
                        points: leader.points,
                        text: leader.text,
                    },
                    DxfGeometry::OrdinateDimension(dimension) => GeometryData::OrdinateDimension {
                        plane: dimension.plane,
                        feature: dimension.feature,
                        placement: dimension.placement,
                        vertical: dimension.vertical,
                    },
                    DxfGeometry::AngularDimension(dimension) => GeometryData::AngularDimension {
                        apex: dimension.apex,
                        first: dimension.first,
                        second: dimension.second,
                        placement: dimension.placement,
                    },
                    DxfGeometry::RadialDimension(dimension) => GeometryData::RadialDimension {
                        center: dimension.center,
                        rim: dimension.rim,
                        label: dimension.label,
                        diameter: dimension.diameter,
                    },
                    DxfGeometry::SingleLineText(text) => GeometryData::PlanarText {
                        origin: text.origin,
                        right: text.right,
                        up: text.up,
                        text: text.text,
                        baseline: true,
                    },
                    DxfGeometry::MultilineText(text) => GeometryData::PlanarText {
                        origin: text.origin,
                        right: text.right,
                        up: text.up,
                        text: text.text,
                        baseline: false,
                    },
                };
                GeometryRecord {
                    name: format!("{name} {}", index + 1),
                    layer: entity.layer,
                    geometry,
                    source: None,
                }
            })
            .collect();
        (records, message, drawing.layer_styles)
    };
    let selection = append_geometry_records(doc, records, &layer_styles)?;
    Ok(CommandResult { selection, message })
}

fn append_geometry_records(
    doc: &mut Document,
    records: Vec<mantis_graph::geometry::GeometryRecord>,
    layer_styles: &BTreeMap<String, mantis_kernel::dxf::DxfLayerStyle>,
) -> Result<BTreeSet<NodeId>, String> {
    use crate::viewport::layers;

    let x = doc
        .graph
        .nodes
        .values()
        .map(|node| node.pos.0 + 260.)
        .fold(0., f32::max);
    let mut layer_ids: BTreeMap<_, _> = layers::entries(&doc.graph)
        .into_iter()
        .map(|(id, name)| (name.to_lowercase(), id))
        .collect();
    let mut added_layers = 0;
    let mut ops = Vec::new();
    let mut selection = BTreeSet::new();
    let mut bytes = 0;
    for (index, record) in records.into_iter().enumerate() {
        let data = record.to_json()?;
        bytes += data.len();
        if bytes > 64 * 1024 * 1024 {
            return Err("Import exceeds 64 MiB of geometry.".into());
        }
        let id = new_node_id();
        selection.insert(id);
        ops.extend([
            GraphOp::AddNode {
                id,
                type_name: "imported_geometry".into(),
                pos: (x + (index / 20) as f32 * 260., (index % 20) as f32 * 130.),
            },
            GraphOp::SetParam {
                id,
                key: "data".into(),
                value: ParamValue::Text(data),
            },
            GraphOp::SetParam {
                id,
                key: "label".into(),
                value: ParamValue::Text(record.name),
            },
        ]);
        let label: String = record
            .layer
            .chars()
            .map(|ch| {
                if ch.is_control() || ch == '|' {
                    '_'
                } else {
                    ch
                }
            })
            .collect();
        let label = label.trim().trim_end_matches(':').trim_end();
        let style = layer_styles.get(&record.layer.to_lowercase());
        let styled = style.is_some_and(|style| style.color.is_some() || !style.visible);
        if !label.is_empty()
            && (label != "0" || styled)
            && !label.eq_ignore_ascii_case(layers::DEFAULT_LAYER)
        {
            let layer = layer_ids.entry(label.to_lowercase()).or_insert_with(|| {
                let layer = new_node_id();
                ops.extend(layers::definition_ops(
                    layer,
                    label.to_string(),
                    (x + added_layers as f32 * 260., -150.),
                ));
                if let Some(style) = style {
                    if let Some(color) = style.color {
                        ops.push(layers::color_op(layer, color));
                    }
                    if !style.visible {
                        ops.push(layers::visibility_op(layer, false));
                    }
                }
                added_layers += 1;
                layer
            });
            ops.push(GraphOp::SetParam {
                id,
                key: layers::LAYER_MEMBERSHIP.into(),
                value: ParamValue::Text(layer.to_hex()),
            });
        }
    }
    doc.apply_ops(ops)?;
    Ok(selection)
}

#[cfg(target_arch = "wasm32")]
pub fn download_obj(payload: &str) -> Result<(), String> {
    download_text(payload, "mantis-model.obj")
}

#[cfg(target_arch = "wasm32")]
pub fn download_text(payload: &str, filename: &str) -> Result<(), String> {
    let parts = js_sys::Array::new();
    parts.push(&wasm_bindgen::JsValue::from_str(payload));
    let blob =
        web_sys::Blob::new_with_str_sequence(&parts).map_err(|_| "Cannot create download")?;
    download_blob(&blob, filename)
}

#[cfg(target_arch = "wasm32")]
pub fn download_bytes(payload: &[u8], filename: &str) -> Result<(), String> {
    let parts = js_sys::Array::new();
    parts.push(&js_sys::Uint8Array::from(payload));
    let blob =
        web_sys::Blob::new_with_u8_array_sequence(&parts).map_err(|_| "Cannot create download")?;
    download_blob(&blob, filename)
}

#[cfg(target_arch = "wasm32")]
fn download_blob(blob: &web_sys::Blob, filename: &str) -> Result<(), String> {
    use wasm_bindgen::{closure::Closure, JsCast as _, JsValue};
    let window = web_sys::window().ok_or("Browser window unavailable")?;
    let document = window.document().ok_or("Browser document unavailable")?;
    let body = document.body().ok_or("Browser document body unavailable")?;
    let anchor = document
        .create_element("a")
        .map_err(|_| "Cannot create download")?
        .dyn_into::<web_sys::HtmlAnchorElement>()
        .map_err(|_| "Download unavailable")?;
    anchor.set_download(filename);
    let url = web_sys::Url::create_object_url_with_blob(blob)
        .map_err(|_| "Cannot create download URL")?;
    anchor.set_href(&url);
    if body.append_child(&anchor).is_err() {
        let _ = web_sys::Url::revoke_object_url(&url);
        return Err("Cannot attach download link".into());
    }
    // Give the browser time to consume the Blob, then release its backing
    // memory. once_into_js also releases the captured URL after invocation.
    let revoke = Closure::once_into_js(move || {
        let _ = web_sys::Url::revoke_object_url(&url);
    });
    if window
        .set_timeout_with_callback_and_timeout_and_arguments_0(revoke.unchecked_ref(), 30_000)
        .is_err()
    {
        let _ = revoke
            .unchecked_ref::<js_sys::Function>()
            .call0(&JsValue::NULL);
        anchor.remove();
        return Err("Cannot schedule download cleanup".into());
    }
    anchor.click();
    anchor.remove();
    Ok(())
}

fn restore_selection(
    viewport: &crate::viewport::ViewportPanel,
    current: &BTreeSet<NodeId>,
    candidates: &BTreeSet<NodeId>,
    command: &str,
    options: &[&str],
) -> Result<CommandResult, String> {
    let keep_current = keep_current_selection(command, options)?;
    let mut selection = viewport.visible_selection(candidates);
    if selection.is_empty() {
        return Err(if command == "SelPrev" {
            "No visible, unlocked objects from the previous selection.".into()
        } else {
            "No visible, unlocked objects from the most recent model edit.".into()
        });
    }
    if keep_current {
        selection.extend(current);
    }
    let message = format!("Selected {} object(s).", selection.len());
    Ok(CommandResult { selection, message })
}

fn select_cage_links(
    graph: &mantis_graph::Graph,
    current: &BTreeSet<NodeId>,
    select_controls: bool,
    options: &[&str],
) -> Result<CommandResult, String> {
    let command = if select_controls {
        "SelControls"
    } else {
        "SelCaptives"
    };
    if !options.is_empty() {
        return Err(format!("{command} takes no arguments."));
    }
    let edges = graph
        .edges
        .iter()
        .filter(|edge| cage_corner_input(graph, edge.to));
    let cages: BTreeSet<_> = edges
        .clone()
        .filter(|edge| {
            current.is_empty() || current.contains(&edge.to.0) || current.contains(&edge.from.0)
        })
        .map(|edge| edge.to.0)
        .collect();
    let controls: BTreeSet<_> = edges
        .clone()
        .filter(|edge| cages.contains(&edge.to.0))
        .map(|edge| edge.from.0)
        .collect();
    let selection = if select_controls {
        controls
    } else {
        edges
            .filter(|edge| {
                controls.contains(&edge.from.0)
                    && graph.nodes.get(&edge.to.0).is_some_and(is_cage_result)
            })
            .map(|edge| edge.to.0)
            .collect()
    };
    let selection =
        crate::viewport::object_locks::unlocked_selection(graph, &selection).into_owned();
    let kind = if select_controls {
        "cage control point(s)"
    } else {
        "cage result(s)"
    };
    Ok(CommandResult {
        message: format!("Selected {} {kind}.", selection.len()),
        selection,
    })
}

fn keep_current_selection(command: &str, options: &[&str]) -> Result<bool, String> {
    match options {
        [] => Ok(false),
        [value] if value.eq_ignore_ascii_case("DeselectOthersBeforeSelect=Yes") => Ok(false),
        [value] if value.eq_ignore_ascii_case("DeselectOthersBeforeSelect=No") => Ok(true),
        _ => Err(format!(
            "Use {command} or {command} DeselectOthersBeforeSelect=Yes or =No."
        )),
    }
}

fn select_history_geometry(
    doc: &mut Document,
    viewport: &crate::viewport::ViewportPanel,
    current: &BTreeSet<NodeId>,
    command: &str,
    options: &[&str],
) -> Result<CommandResult, String> {
    let (all, append) = if command == "SelObjectsWithHistory" {
        if !options.is_empty() {
            return Err("SelObjectsWithHistory takes no arguments.".into());
        }
        (true, false)
    } else if matches!(options, [option] if option.eq_ignore_ascii_case("All")) {
        if !current.is_empty() {
            return Err(format!("Clear the selection before running {command} All."));
        }
        (true, false)
    } else {
        let append = keep_current_selection(command, options)?;
        if current.is_empty() {
            return Err(format!("Select objects or run {command} All."));
        }
        (false, append)
    };
    doc.evaluate();
    let mut selection =
        viewport.select_history_geometry(doc, current, command == "SelParents", all);
    if append {
        selection.extend(current);
    }
    let message = format!("Selected {} object(s).", selection.len());
    Ok(CommandResult { selection, message })
}

fn normalize(text: &str) -> String {
    text.chars()
        .filter(|c| *c != '_' && *c != '-')
        .flat_map(char::to_lowercase)
        .collect()
}

fn parse(input: &str) -> Result<(&'static CommandSpec, Vec<&str>), String> {
    let mut words = input
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty());
    let name = normalize(
        words
            .next()
            .ok_or("Enter a command, for example Circle 5")?,
    );
    let spec = COMMANDS
        .iter()
        .chain(VIEW_COMMANDS)
        .find(|s| normalize(s.name) == name || normalize(s.component) == name)
        .ok_or_else(|| {
            "Unknown command. Clear the field to browse; try Circle 5 or Box 10 20 30.".to_string()
        })?;
    Ok((spec, words.collect()))
}

#[derive(Default)]
pub(super) struct Recipe {
    pub(super) ops: Vec<GraphOp>,
    added: Vec<NodeId>,
}

impl Recipe {
    pub(super) fn add(&mut self, component: &str) -> NodeId {
        let id = new_node_id();
        self.added.push(id);
        self.ops.push(GraphOp::AddNode {
            id,
            type_name: component.into(),
            pos: (0.0, 0.0),
        });
        id
    }
    pub(super) fn param(&mut self, id: NodeId, key: &str, value: ParamValue) {
        self.ops.push(GraphOp::SetParam {
            id,
            key: key.into(),
            value,
        });
    }
    pub(super) fn wire(&mut self, from: NodeId, to: NodeId, port: u16) {
        self.ops.push(GraphOp::Connect {
            from: (from, 0),
            to: (to, port),
        });
    }
    fn number(&mut self, to: NodeId, port: u16, value: f64, label: &str) {
        let id = self.add("number_slider");
        let bound = (value.abs() * 2.0).max(10.0);
        self.param(id, "value", ParamValue::Number(value));
        self.param(id, "min", ParamValue::Number(-bound));
        self.param(id, "max", ParamValue::Number(bound));
        self.param(id, "label", ParamValue::Text(label.into()));
        self.wire(id, to, port);
    }
    fn vector(&mut self, to: NodeId, port: u16, v: &[f64], label: &str) {
        let id = self.vector_node(v, label);
        self.wire(id, to, port);
    }
    fn vector_node(&mut self, v: &[f64], label: &str) -> NodeId {
        let id = self.add("point_xyz");
        self.param(id, "__preview", ParamValue::Bool(false));
        self.param(id, "label", ParamValue::Text(label.into()));
        for (i, value) in v.iter().enumerate() {
            if *value != 0.0 {
                self.number(id, i as u16, *value, ["x", "y", "z"][i]);
            }
        }
        id
    }
    fn cage_corner(&mut self, index: usize, coordinates: [f64; 3]) -> NodeId {
        let point = self.add("point_xyz");
        let label = format!("Cage corner {}", mantis_kernel::cage::CAGE_CORNERS[index]);
        self.param(point, "label", ParamValue::Text(label));
        self.param(point, "__preview", ParamValue::Bool(false));
        for (port, (value, label)) in coordinates
            .into_iter()
            .zip(["cage X", "cage Y", "cage Z"])
            .enumerate()
        {
            self.number(point, port as u16, value, label);
        }
        point
    }
    fn cage_controls(
        &mut self,
        bounds: mantis_kernel::BBox,
        offset: Option<(usize, mantis_kernel::Vec3)>,
    ) -> Vec<(NodeId, u16)> {
        let mut corners = mantis_kernel::cage::cage_corners(bounds);
        if let Some((index, offset)) = offset {
            corners[index] = corners[index] + offset;
        }
        let minimum = self.vector_node(
            &[bounds.min.x, bounds.min.y, bounds.min.z],
            "cage rest minimum",
        );
        let maximum = self.vector_node(
            &[bounds.max.x, bounds.max.y, bounds.max.z],
            "cage rest maximum",
        );
        let handles = corners
            .into_iter()
            .enumerate()
            .map(|(index, point)| self.cage_corner(index, [point.x, point.y, point.z]));
        [minimum, maximum]
            .into_iter()
            .chain(handles)
            .map(|id| (id, 0))
            .collect()
    }
    fn frame(&mut self, plane: Plane, labels: [&str; 3]) -> NodeId {
        let frame = self.add("plane_axes");
        for (port, (point, label)) in [plane.origin, plane.x_axis, plane.y_axis]
            .into_iter()
            .zip(labels)
            .enumerate()
        {
            self.vector(frame, port as u16, &[point.x, point.y, point.z], label);
        }
        self.param(frame, "__preview", ParamValue::Bool(false));
        frame
    }
    fn evaluate(
        &self,
        doc: &Document,
        command: &str,
    ) -> Result<(mantis_graph::Graph, mantis_graph::EvalOutput), String> {
        let mut trial = doc.graph.clone();
        trial
            .apply_all(&self.ops)
            .map_err(|(index, error)| format!("{command} operation {index}: {error}"))?;
        let evaluated = Evaluator::new().evaluate(&trial, &doc.registry);
        for id in &self.added {
            if let Some(error) = evaluated.errors.get(id) {
                return Err(format!("{command}: {error}"));
            }
        }
        Ok((trial, evaluated))
    }
    fn coordinate_points(&mut self, coordinates: &[f64]) -> NodeId {
        let points: Vec<_> = coordinates
            .chunks_exact(3)
            .map(|coordinates| {
                let point = self.add("point_xyz");
                self.param(point, "__preview", ParamValue::Bool(false));
                for (i, (&value, axis)) in coordinates.iter().zip(["x", "y", "z"]).enumerate() {
                    self.number(point, i as u16, value, axis);
                }
                point
            })
            .collect();
        self.merge(&points)
    }
    fn merge(&mut self, ids: &[NodeId]) -> NodeId {
        let mut source = ids[0];
        for id in &ids[1..] {
            let merge = self.add("merge");
            self.wire(source, merge, 0);
            self.wire(*id, merge, 1);
            self.param(merge, "__preview", ParamValue::Bool(false));
            source = merge;
        }
        source
    }
    pub(super) fn layout(&mut self, doc: &Document) {
        let added: BTreeSet<_> = self.added.iter().copied().collect();
        let mut depths: BTreeMap<NodeId, usize> = self.added.iter().map(|id| (*id, 0)).collect();
        for _ in 0..self.added.len() {
            let mut changed = false;
            for op in &self.ops {
                if let GraphOp::Connect { from, to } = op {
                    if added.contains(&from.0) && added.contains(&to.0) {
                        let next = depths[&from.0] + 1;
                        if next > depths[&to.0] {
                            depths.insert(to.0, next);
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let left = doc
            .graph
            .nodes
            .values()
            .map(|n| n.pos.0 + 240.0)
            .fold(0.0_f32, f32::max);
        let mut rows: BTreeMap<usize, usize> = BTreeMap::new();
        for op in &mut self.ops {
            if let GraphOp::AddNode { id, pos, .. } = op {
                let depth = depths[id];
                let row = rows.entry(depth).or_default();
                *pos = (left + depth as f32 * 240.0, *row as f32 * 155.0);
                *row += 1;
            }
        }
    }
}

fn ordered_selection(doc: &Document, selection: &BTreeSet<NodeId>) -> Vec<NodeId> {
    let mut selected: Vec<_> = selection
        .iter()
        .copied()
        .filter(|id| doc.graph.nodes.contains_key(id))
        .collect();
    selected.sort_by(|a, b| {
        let a = &doc.graph.nodes[a];
        let b = &doc.graph.nodes[b];
        a.pos
            .1
            .total_cmp(&b.pos.1)
            .then(a.pos.0.total_cmp(&b.pos.0))
            .then(a.id.cmp(&b.id))
    });
    selected
}

#[cfg(test)]
pub(crate) fn execute(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    input: &str,
) -> Result<CommandResult, String> {
    execute_in_layer(doc, selection, input, None)
}

#[cfg(test)]
fn execute_in_layer(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    input: &str,
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    execute_with_context(
        doc,
        selection,
        input,
        None,
        None,
        CommandPlanes::default(),
        layer,
    )
}

pub(crate) fn execute_viewport_command(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    input: &str,
    plane: mantis_kernel::Plane,
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    execute_with_context(
        doc,
        selection,
        input,
        None,
        None,
        CommandPlanes {
            construction: Some(plane),
            ..CommandPlanes::default()
        },
        layer,
    )
}

#[derive(Default)]
struct CurveArrayOptions {
    count: Option<u16>,
    distance: Option<f64>,
    orientation: Option<f64>,
    base: Option<[f64; 3]>,
    reverse: bool,
}

fn parse_curve_array(args: &[&str]) -> Result<CurveArrayOptions, String> {
    let mut options = CurveArrayOptions::default();
    let number = |value: &str| {
        value
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && n.abs() <= 1e9)
            .ok_or_else(|| format!("'{value}' is not a finite number within ±1,000,000,000."))
    };
    let Some((mode, rest)) = args.split_first() else {
        return Ok(options);
    };
    let mut remaining = if mode.eq_ignore_ascii_case("distance") {
        let (value, rest) = rest
            .split_first()
            .ok_or("Supply an ArrayCrv spacing distance.")?;
        let distance = number(value)?;
        if distance <= 0.0 {
            return Err("ArrayCrv spacing must be positive.".into());
        }
        options.distance = Some(distance);
        rest
    } else {
        let (value, rest) = if mode.eq_ignore_ascii_case("items") {
            rest.split_first().ok_or("Supply an ArrayCrv count.")?
        } else {
            (mode, rest)
        };
        options.count = Some(
            value
                .parse::<u16>()
                .ok()
                .filter(|&n| n > 0 && usize::from(n) <= mantis_kernel::MAX_CURVE_ARRAY_COUNT)
                .ok_or("ArrayCrv count must be a whole number from 1 to 4096.")?,
        );
        rest
    };
    while let Some((option, rest)) = remaining.split_first() {
        remaining = match option.to_ascii_lowercase().as_str() {
            "reverse" if !options.reverse => {
                options.reverse = true;
                rest
            }
            "basepoint" if options.base.is_none() => {
                let [x, y, z, rest @ ..] = rest else {
                    return Err("Supply three basepoint coordinates.".into());
                };
                options.base = Some([number(x)?, number(y)?, number(z)?]);
                rest
            }
            "norotation" | "freeform" | "roadlike" | "stairlike"
                if options.orientation.is_none() =>
            {
                options.orientation = Some(
                    ["norotation", "freeform", "roadlike", "stairlike"]
                        .iter()
                        .position(|mode| option.eq_ignore_ascii_case(mode))
                        .unwrap() as f64,
                );
                rest
            }
            _ => {
                return Err(format!(
                    "Unrecognized or duplicate ArrayCrv option '{option}'."
                ))
            }
        };
    }
    Ok(options)
}

#[cfg(test)]
fn execute_with_target(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    input: &str,
    target: Option<NodeId>,
    second_rail: Option<NodeId>,
    construction_plane: Option<mantis_kernel::Plane>,
) -> Result<CommandResult, String> {
    execute_with_context(
        doc,
        selection,
        input,
        target,
        second_rail,
        CommandPlanes {
            construction: construction_plane,
            ..CommandPlanes::default()
        },
        None,
    )
}

fn layout_frame<'a>(args: &'a [&'a str]) -> (&'a [&'a str], bool) {
    match args.split_last() {
        Some((frame, rest)) if frame.eq_ignore_ascii_case("world") => (rest, false),
        Some((frame, rest)) if frame.eq_ignore_ascii_case("cplane") => (rest, true),
        _ => (args, true),
    }
}

fn nonmanifold_face_options(args: &[&str]) -> Result<(Option<u32>, Option<bool>), String> {
    let mut minimum = None;
    let mut hanging = None;
    for &argument in args {
        let Some((key, value)) = argument.split_once('=') else {
            return Err(format!("Use option=value for {argument}."));
        };
        if key.eq_ignore_ascii_case("MinimumFaceCount") && minimum.is_none() {
            minimum = Some(
                value
                    .parse::<u32>()
                    .ok()
                    .filter(|count| *count >= 3)
                    .ok_or("MinimumFaceCount must be a whole number of at least 3.")?,
            );
        } else if key.eq_ignore_ascii_case("ExtractHangingFacesOnly") && hanging.is_none() {
            hanging = Some(match value.to_ascii_lowercase().as_str() {
                "yes" => true,
                "no" => false,
                _ => return Err("Use ExtractHangingFacesOnly=Yes or =No.".into()),
            });
        } else {
            return Err(format!("Unknown or repeated option {key}."));
        }
    }
    Ok((minimum, hanging))
}

fn validate_block_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.chars().count() > 100
        || name
            .chars()
            .any(|c| c.is_control() || matches!(c, ',' | '='))
    {
        Err("Use 1 to 100 characters for a block name, without commas or equal signs.".into())
    } else {
        Ok(())
    }
}

fn named_block(graph: &mantis_graph::Graph, name: &str) -> Result<Option<NodeId>, String> {
    let folded = name.to_lowercase();
    let mut definitions = graph.nodes.values().filter(|node| {
        node.type_name == "block_definition"
            && matches!(node.params.get("label"), Some(ParamValue::Text(label)) if label.to_lowercase() == folded)
    });
    let existing = definitions.next().map(|node| node.id);
    if definitions.next().is_some() {
        return Err(format!("Multiple block definitions are named '{name}'."));
    }
    Ok(existing)
}

fn block_instance_links(
    graph: &mantis_graph::Graph,
) -> impl Iterator<Item = (NodeId, NodeId)> + '_ {
    graph.edges.iter().filter_map(move |edge| {
        let source = graph.nodes.get(&edge.from.0)?;
        let instance = graph.nodes.get(&edge.to.0)?;
        (edge.from.1 == 0
            && edge.to.1 == 0
            && source.type_name == "block_definition"
            && instance.type_name == "block_instance"
            && !explode_block::was_exploded(instance))
        .then_some((instance.id, source.id))
    })
}

fn execute_named_block(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    command: &str,
    args: &[&str],
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    let creating = command == "Block";
    let [x, y, z, rest @ ..] = args else {
        return Err(format!(
            "{command} needs XYZ coordinates followed by a block name."
        ));
    };
    let finite = |token: &str| {
        token
            .parse::<f64>()
            .ok()
            .filter(|number| number.is_finite() && number.abs() <= 1e9)
            .ok_or_else(|| format!("'{token}' is not a finite number within ±1e9."))
    };
    let position = [finite(x)?, finite(y)?, finite(z)?];
    let mut angle = None;
    let mut scale = None;
    let mut words = Vec::new();
    for token in rest {
        if let Some((key, value)) = token.split_once('=') {
            if !creating && key.eq_ignore_ascii_case("Rotation") && angle.is_none() {
                angle = Some(finite(value)?.to_radians());
            } else if !creating && key.eq_ignore_ascii_case("Scale") && scale.is_none() {
                scale = Some(finite(value)?);
            } else {
                return Err(format!("Unknown or repeated {command} option '{key}'."));
            }
        } else {
            words.push(*token);
        }
    }
    let name = words.join(" ");
    validate_block_name(&name)?;
    let existing = named_block(&doc.graph, &name)?;

    let mut recipe = Recipe::default();
    let definition = if creating {
        if existing.is_some() {
            return Err(format!("A block named '{name}' already exists."));
        }
        let selected = ordered_selection(doc, selection);
        if !(1..=128).contains(&selected.len()) {
            return Err("Select 1 to 128 geometry objects to define a block.".into());
        }
        let definition = recipe.add("block_definition");
        recipe.param(definition, "label", ParamValue::Text(name.clone()));
        recipe.param(definition, "__preview", ParamValue::Bool(false));
        let members = recipe.merge(&selected);
        recipe.wire(members, definition, 0);
        recipe.vector(definition, 1, &position, "base point");
        for source in selected {
            recipe.param(source, "__preview", ParamValue::Bool(false));
        }
        definition
    } else {
        existing.ok_or_else(|| format!("No block named '{name}' exists in this model."))?
    };

    let instance = recipe.add("block_instance");
    recipe.param(instance, "label", ParamValue::Text(name.clone()));
    if let Some(layer) = layer {
        recipe.param(
            instance,
            crate::viewport::layers::LAYER_MEMBERSHIP,
            ParamValue::Text(layer.to_hex()),
        );
    }
    recipe.wire(definition, instance, 0);
    recipe.vector(instance, 1, &position, "insertion point");
    if let Some(angle) = angle {
        recipe.number(instance, 2, angle, "rotation");
    }
    if let Some(scale) = scale {
        recipe.number(instance, 3, scale, "scale");
    }

    recipe.evaluate(doc, command)?;
    recipe.layout(doc);
    doc.end_gesture();
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: BTreeSet::from([instance]),
        message: if creating {
            format!("Defined block '{name}'.")
        } else {
            format!("Inserted block '{name}'.")
        },
    })
}

fn annotation_arguments(input: &str) -> Option<&str> {
    input
        .trim()
        .split_once(|ch: char| ch.is_whitespace() || ch == ',')
        .map(|(_, arguments)| arguments)
}

fn leader_uses_coordinates(input: &str) -> bool {
    annotation_arguments(input).is_some_and(|arguments| {
        arguments
            .split(|ch: char| ch.is_whitespace() || ch == ',')
            .find(|token| !token.is_empty())
            .is_some_and(|first| first.parse::<f64>().is_ok())
    })
}

enum AnnotationTextKind {
    Dot,
    Leader,
    Planar,
}

fn execute_annotation_text(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    input: &str,
    kind: AnnotationTextKind,
) -> Result<CommandResult, String> {
    let (type_name, edit_type, error) = match kind {
        AnnotationTextKind::Leader => (
            "annotation_leader",
            "annotation_leader_text",
            "Select one annotation leader to edit its text.",
        ),
        AnnotationTextKind::Dot => (
            "annotation_dot",
            "annotation_dot_text",
            "Select one annotation dot to edit its text.",
        ),
        AnnotationTextKind::Planar => (
            "annotation_planar_text",
            "annotation_planar_text_edit",
            "Select one planar text annotation to edit.",
        ),
    };
    let mut selected = selection.iter().copied();
    let Some(id) = selected.next().filter(|_| selected.next().is_none()) else {
        return Err(error.into());
    };
    let node = doc.graph.nodes.get(&id).ok_or(error)?;
    let text = annotation_arguments(input).ok_or("Enter the annotation text.")?;
    let text = match kind {
        AnnotationTextKind::Leader => mantis_graph::LeaderAnnotation::validate_text(text)?,
        AnnotationTextKind::Dot => {
            mantis_graph::AnnotationDot::new(mantis_kernel::Vec3::ZERO, text)?.text
        }
        AnnotationTextKind::Planar => mantis_graph::PlanarText::validate_text(text)?,
    };
    let mut recipe = Recipe::default();
    let result = if node.type_name == type_name || node.type_name == edit_type {
        id
    } else {
        let membership = crate::viewport::layers::membership(&doc.graph, node);
        doc.evaluate();
        let outputs = doc.last_eval.outputs.get(&id).map(Vec::as_slice);
        let editable = matches!(
            (kind, outputs),
            (
                AnnotationTextKind::Leader,
                Some([Value::LeaderAnnotation(_)])
            ) | (AnnotationTextKind::Dot, Some([Value::AnnotationDot(_)]))
                | (AnnotationTextKind::Planar, Some([Value::PlanarText(_)]))
        );
        if !editable {
            return Err(error.into());
        }
        let edited = recipe.add(edit_type);
        recipe.wire(id, edited, 0);
        recipe.param(id, "__preview", ParamValue::Bool(false));
        if let Some(membership) = membership {
            recipe.param(
                edited,
                crate::viewport::layers::LAYER_MEMBERSHIP,
                ParamValue::Text(membership.to_hex()),
            );
        }
        edited
    };
    recipe.param(result, "text", ParamValue::Text(text.to_string()));
    recipe.layout(doc);
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: BTreeSet::from([result]),
        message: "Updated annotation text.".into(),
    })
}

fn parse_leader_coordinates<'a>(fields: impl Iterator<Item = &'a str>) -> Result<Vec<f64>, String> {
    let coordinates = fields
        .map(|token| {
            token
                .parse::<f64>()
                .ok()
                .filter(|value| value.abs() <= 1e9)
                .ok_or("Leader coordinates must be finite and within ±1,000,000,000.")
        })
        .collect::<Result<Vec<_>, _>>()?;
    if coordinates.len() % 3 != 0 {
        return Err("Every leader point needs X, Y and Z coordinates.".into());
    }
    Ok(coordinates)
}

fn leader_points(coordinates: &[f64]) -> Vec<Vec3> {
    coordinates
        .chunks_exact(3)
        .map(|point| Vec3::new(point[0], point[1], point[2]))
        .collect()
}

fn execute_leader(
    doc: &mut Document,
    input: &str,
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    let (coordinates, text) = annotation_arguments(input)
        .and_then(|arguments| arguments.split_once('|'))
        .ok_or("Use Leader, the XYZ points, then | and the text.")?;
    let coordinates = parse_leader_coordinates(
        coordinates
            .split(|ch: char| ch.is_whitespace() || ch == ',')
            .filter(|token| !token.is_empty()),
    )?;
    let leader = mantis_graph::LeaderAnnotation::new(leader_points(&coordinates), text)?;
    let mut recipe = Recipe::default();
    let id = recipe.add("annotation_leader");
    recipe.param(id, "text", ParamValue::Text(leader.text.to_string()));
    let points = recipe.coordinate_points(&coordinates);
    recipe.wire(points, id, 0);
    if let Some(layer) = layer {
        recipe.param(
            id,
            crate::viewport::layers::LAYER_MEMBERSHIP,
            ParamValue::Text(layer.to_hex()),
        );
    }
    recipe.layout(doc);
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: BTreeSet::from([id]),
        message: "Placed annotation leader.".into(),
    })
}

fn parse_planar_text<'a>(
    input: &'a str,
    command: &str,
) -> Result<(TextOutput, f64, Option<mantis_kernel::Vec3>, &'a str), String> {
    let (position, text) = annotation_arguments(input)
        .and_then(|arguments| arguments.split_once('|'))
        .ok_or_else(|| format!("Use {command} height [X Y Z] | your text."))?;
    let mut fields = position
        .split(|ch: char| ch.is_whitespace() || ch == ',')
        .filter(|token| !token.is_empty())
        .peekable();
    let output = if command == "Text" {
        Some(TextOutput::Annotation)
    } else if fields
        .next_if(|field| field.eq_ignore_ascii_case("solid"))
        .is_some()
    {
        None
    } else if fields
        .next_if(|field| field.eq_ignore_ascii_case("surface"))
        .is_some()
    {
        Some(TextOutput::Surface)
    } else {
        fields.next_if(|field| field.eq_ignore_ascii_case("curves"));
        Some(TextOutput::Curves)
    };
    let values = fields
        .map(|token| {
            token
                .parse::<f64>()
                .ok()
                .filter(|value| value.abs() <= 1e9)
                .ok_or("Text height, thickness and coordinates must be finite and within ±1,000,000,000.")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let usage = || {
        if output.is_none() {
            "Use TextObject Solid height thickness [X Y Z] | your text.".to_string()
        } else {
            format!("Use {command} height [X Y Z] | your text.")
        }
    };
    let (&height, remaining) = values.split_first().ok_or_else(usage)?;
    let (output, coordinates) = if let Some(output) = output {
        (output, remaining)
    } else {
        let (&thickness, coordinates) = remaining.split_first().ok_or_else(usage)?;
        if thickness.abs() <= 1e-9 {
            return Err("Text solid thickness must be nonzero.".into());
        }
        (TextOutput::Solid(thickness), coordinates)
    };
    let origin = match *coordinates {
        [] => None,
        [x, y, z] => Some(mantis_kernel::Vec3::new(x, y, z)),
        _ => return Err(usage()),
    };
    if height <= 1e-9 {
        return Err("Text height must be greater than 1e-9 model units.".into());
    }
    Ok((output, height, origin, text))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeasurementDimension {
    Area,
    CurveLength,
    Volume,
}

impl MeasurementDimension {
    fn for_command(command: &str) -> Option<Self> {
        match command {
            "DimArea" => Some(Self::Area),
            "DimCurveLength" => Some(Self::CurveLength),
            "DimVolume" => Some(Self::Volume),
            _ => None,
        }
    }

    pub(crate) fn command(self) -> &'static str {
        match self {
            Self::Area => "DimArea",
            Self::CurveLength => "DimCurveLength",
            Self::Volume => "DimVolume",
        }
    }

    pub(crate) fn leader_command(self) -> &'static str {
        match self {
            Self::Area => "DimArea Leader",
            Self::CurveLength => "DimCurveLength Leader",
            Self::Volume => "DimVolume Leader",
        }
    }

    pub(crate) fn noun(self) -> &'static str {
        match self {
            Self::Area => "area",
            Self::CurveLength => "curve length",
            Self::Volume => "volume",
        }
    }

    fn analyzer(self) -> &'static str {
        match self {
            Self::Area => "area",
            Self::CurveLength => "curve_length",
            Self::Volume => "closed_mesh_volume",
        }
    }

    fn text_component(self) -> &'static str {
        match self {
            Self::Area => "annotation_area_dimension",
            Self::CurveLength => "annotation_curve_length_dimension",
            Self::Volume => "annotation_volume_dimension",
        }
    }

    fn leader_component(self) -> &'static str {
        match self {
            Self::Area => "annotation_area_leader",
            Self::CurveLength => "annotation_curve_length_leader",
            Self::Volume => "annotation_volume_leader",
        }
    }

    fn accepts(self, value: &Value) -> bool {
        match self {
            Self::Area => matches!(value, Value::Curve(_) | Value::Mesh(_)),
            Self::CurveLength => matches!(value, Value::Curve(_)),
            Self::Volume => matches!(value, Value::Mesh(_)),
        }
    }

    fn label(self, value: f64) -> Result<String, &'static str> {
        match self {
            Self::Area => mantis_graph::area_annotation_label(value),
            Self::CurveLength => mantis_graph::curve_length_annotation_label(value),
            Self::Volume => mantis_graph::volume_annotation_label(value),
        }
    }
}

fn execute_viewport_measurement(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    options: &[&str],
    measurement: MeasurementDimension,
    viewport: &mut crate::viewport::ViewportPanel,
) -> Result<CommandResult, String> {
    let layer = viewport.active_layer(&doc.graph);
    let message = if let Some(points) = measurement_leader_arguments(options) {
        let (source, label) = measurement_source(doc, selection, measurement)?;
        if !points.is_empty() {
            return place_measurement_leader(doc, source, &label, points, layer, measurement);
        }
        viewport.start_measurement_leader(source.0, &label, measurement)?
    } else {
        let (height, origin) = parse_measurement_dimension(options, measurement)?;
        let (source, label) = measurement_source(doc, selection, measurement)?;
        if let Some(origin) = origin {
            return place_measurement_dimension(
                doc,
                source,
                height,
                origin,
                viewport.construction_plane(),
                layer,
                measurement,
            );
        }
        viewport.start_measurement_dimension(source.0, height, &label, measurement)?
    };
    Ok(CommandResult {
        selection: selection.clone(),
        message,
    })
}

fn parse_measurement_dimension(
    args: &[&str],
    measurement: MeasurementDimension,
) -> Result<(f64, Option<Vec3>), String> {
    let args = match args {
        [mode, rest @ ..] if mode.eq_ignore_ascii_case("text") => rest,
        _ => args,
    };
    let values =
        args.iter()
            .map(|field| {
                field.parse::<f64>().ok()
            .filter(|number| number.abs() <= 1e9)
            .ok_or("Annotation coordinates and height must be finite and within ±1,000,000,000.")
            })
            .collect::<Result<Vec<_>, _>>()?;
    let (height, origin) = match values.as_slice() {
        [] => (1.0, None),
        [height] => (*height, None),
        [height, x, y, z] => (*height, Some(Vec3::new(*x, *y, *z))),
        _ => {
            return Err(format!(
                "Use {} [Text] [height [X Y Z]].",
                measurement.command()
            ))
        }
    };
    if height <= 1e-9 {
        return Err("Annotation height must be greater than 1e-9 model units.".into());
    }
    Ok((height, origin))
}

fn measurement_source(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    measurement: MeasurementDimension,
) -> Result<((NodeId, u16), String), String> {
    if !doc.editable() {
        return Err("History is read-only; return to the latest block first.".into());
    }
    let message = match measurement {
        MeasurementDimension::Area => {
            "Select one visible mesh or closed planar curve to dimension."
        }
        MeasurementDimension::CurveLength => "Select one visible curve to dimension.",
        MeasurementDimension::Volume => "Select one visible closed mesh to dimension.",
    };
    let selected = crate::viewport::object_locks::unlocked_selection(&doc.graph, selection);
    let source = selected
        .first()
        .copied()
        .filter(|_| selected.len() == 1)
        .filter(|id| doc.graph.nodes.get(id).is_some_and(|node| node.preview()))
        .ok_or(message)?;
    doc.evaluate();
    let values = doc.last_eval.outputs.get(&source).ok_or(message)?;
    let mut geometry = values
        .iter()
        .enumerate()
        .filter(|(_, value)| measurement.accepts(value));
    let (port, value) = geometry.next().ok_or(message)?;
    if geometry.next().is_some() {
        return Err(message.into());
    }
    let port = u16::try_from(port).map_err(|_| message)?;
    let analyzer = doc
        .registry
        .get(measurement.analyzer())
        .ok_or_else(|| format!("The {} component is unavailable.", measurement.noun()))?;
    let measured = analyzer.eval(std::slice::from_ref(value), &BTreeMap::new())?;
    let [Value::Number(value)] = measured.as_slice() else {
        return Err(format!(
            "The selected object has no measurable {}.",
            measurement.noun()
        ));
    };
    Ok(((source, port), measurement.label(*value)?))
}

fn measurement_leader_arguments<'a>(args: &'a [&'a str]) -> Option<&'a [&'a str]> {
    let (mode, points) = args.split_first()?;
    mode.eq_ignore_ascii_case("leader").then_some(points)
}

fn add_measurement(
    recipe: &mut Recipe,
    source: (NodeId, u16),
    measurement: MeasurementDimension,
) -> NodeId {
    let analyzer = recipe.add(measurement.analyzer());
    recipe.ops.push(GraphOp::Connect {
        from: source,
        to: (analyzer, 0),
    });
    analyzer
}

fn place_measurement_leader(
    doc: &mut Document,
    source: (NodeId, u16),
    label: &str,
    args: &[&str],
    layer: Option<NodeId>,
    measurement: MeasurementDimension,
) -> Result<CommandResult, String> {
    let coordinates = parse_leader_coordinates(args.iter().copied())?;
    mantis_graph::LeaderAnnotation::new(leader_points(&coordinates), label)?;
    let mut recipe = Recipe::default();
    let dimension = recipe.add(measurement.leader_component());
    let analyzer = add_measurement(&mut recipe, source, measurement);
    let points = recipe.coordinate_points(&coordinates);
    recipe.wire(analyzer, dimension, 0);
    recipe.wire(points, dimension, 1);
    complete_measurement(doc, recipe, dimension, layer, measurement)
}

fn place_measurement_dimension(
    doc: &mut Document,
    source: (NodeId, u16),
    height: f64,
    origin: Vec3,
    plane: Plane,
    layer: Option<NodeId>,
    measurement: MeasurementDimension,
) -> Result<CommandResult, String> {
    let mut recipe = Recipe::default();
    let analyzer = add_measurement(&mut recipe, source, measurement);
    let dimension = recipe.add(measurement.text_component());
    recipe.wire(analyzer, dimension, 0);
    for (index, (name, vector)) in ["Origin", "Width axis", "Height axis"]
        .into_iter()
        .zip([origin, plane.x_axis * height, plane.y_axis * height])
        .enumerate()
    {
        recipe.vector(
            dimension,
            index as u16 + 1,
            &[vector.x, vector.y, vector.z],
            name,
        );
    }
    complete_measurement(doc, recipe, dimension, layer, measurement)
}

fn complete_measurement(
    doc: &mut Document,
    mut recipe: Recipe,
    dimension: NodeId,
    layer: Option<NodeId>,
    measurement: MeasurementDimension,
) -> Result<CommandResult, String> {
    if let Some(layer) = layer {
        recipe.param(
            dimension,
            crate::viewport::layers::LAYER_MEMBERSHIP,
            ParamValue::Text(layer.to_hex()),
        );
    }
    recipe.evaluate(doc, measurement.command())?;
    recipe.layout(doc);
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: BTreeSet::from([dimension]),
        message: format!("Placed a linked {} dimension.", measurement.noun()),
    })
}

fn place_text(
    doc: &mut Document,
    height: f64,
    origin: mantis_kernel::Vec3,
    text: &str,
    plane: mantis_kernel::Plane,
    layer: Option<NodeId>,
    output: TextOutput,
) -> Result<CommandResult, String> {
    if output != TextOutput::Annotation {
        return place_text_objects(doc, origin, height, text, plane, layer, output);
    }
    let right = plane.x_axis * height;
    let up = plane.y_axis * height;
    let text = mantis_graph::PlanarText::new(origin, right, up, text)?;
    let mut recipe = Recipe::default();
    let id = recipe.add("annotation_planar_text");
    recipe.param(id, "text", ParamValue::Text(text.text.to_string()));
    for (port, (label, vector)) in ["Origin", "Width axis", "Height axis"]
        .into_iter()
        .zip([origin, right, up])
        .enumerate()
    {
        recipe.vector(id, port as u16, &[vector.x, vector.y, vector.z], label);
    }
    if let Some(layer) = layer {
        recipe.param(
            id,
            crate::viewport::layers::LAYER_MEMBERSHIP,
            ParamValue::Text(layer.to_hex()),
        );
    }
    recipe.layout(doc);
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: BTreeSet::from([id]),
        message: "Placed planar annotation text.".into(),
    })
}

fn place_text_objects(
    doc: &mut Document,
    origin: mantis_kernel::Vec3,
    height: f64,
    text: &str,
    plane: mantis_kernel::Plane,
    layer: Option<NodeId>,
    output: TextOutput,
) -> Result<CommandResult, String> {
    use mantis_graph::geometry::{GeometryData, GeometryRecord};

    const SURFACE_SEGMENTS: usize = 64;
    let fill = output != TextOutput::Curves;
    let extrusion = match output {
        TextOutput::Solid(thickness) => Some(plane.normal() * thickness),
        _ => None,
    };
    let glyphs = crate::text_outline::glyph_curves(text, origin, height, plane)?;
    if fill {
        for curves in &glyphs {
            let faces = mantis_kernel::ops::planar_regions(curves, SURFACE_SEGMENTS)
                .map_err(|error| format!("{}: {error}", output.command()))?;
            if let Some(direction) = extrusion {
                for face in &faces {
                    mantis_kernel::solid::extrude_planar_mesh(face, direction)
                        .map_err(|error| format!("TextObject Solid: {error}"))?;
                }
            }
        }
    }
    let mut recipe = Recipe::default();
    let mut selection = BTreeSet::new();
    let mut index = 1;
    for glyph in glyphs {
        let mut outlines = Vec::with_capacity(glyph.len());
        for curve in glyph {
            let record = GeometryRecord {
                name: format!("Text outline {index}"),
                layer: String::new(),
                geometry: GeometryData::Curve { curve },
                source: None,
            };
            let id = recipe.add("imported_geometry");
            recipe.param(id, "data", ParamValue::Text(record.to_json()?));
            if let Some(layer) = layer {
                recipe.param(
                    id,
                    crate::viewport::layers::LAYER_MEMBERSHIP,
                    ParamValue::Text(layer.to_hex()),
                );
            }
            if fill {
                recipe.param(id, "__preview", ParamValue::Bool(false));
            }
            outlines.push(id);
            index += 1;
        }
        if fill {
            let boundaries = recipe.merge(&outlines);
            let surface = recipe.add("planar_srf_regions");
            recipe.wire(boundaries, surface, 0);
            recipe.number(surface, 1, SURFACE_SEGMENTS as f64, "Text outline samples");
            let id = if let Some(direction) = extrusion {
                recipe.param(surface, "__preview", ParamValue::Bool(false));
                let solid = recipe.add("extrude_planar_mesh");
                recipe.wire(surface, solid, 0);
                recipe.vector(
                    solid,
                    1,
                    &[direction.x, direction.y, direction.z],
                    "Text thickness",
                );
                solid
            } else {
                surface
            };
            if let Some(layer) = layer {
                recipe.param(
                    id,
                    crate::viewport::layers::LAYER_MEMBERSHIP,
                    ParamValue::Text(layer.to_hex()),
                );
            }
            selection.insert(id);
        } else {
            selection.extend(outlines);
        }
    }
    recipe.layout(doc);
    doc.apply_ops(recipe.ops)?;
    let message = match output {
        TextOutput::Surface => format!("Filled {} text glyphs.", selection.len()),
        TextOutput::Solid(_) => format!("Extruded {} text glyphs.", selection.len()),
        _ => format!("Created {} closed text outline curves.", selection.len()),
    };
    Ok(CommandResult { message, selection })
}

fn execute_annotation_dot(
    doc: &mut Document,
    input: &str,
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    let separator = |ch: char| ch.is_whitespace() || ch == ',';
    let mut text = annotation_arguments(input).ok_or("Enter the annotation text.")?;
    let mut coordinates = [0.0; 3];
    for coordinate in &mut coordinates {
        let (number, rest) = text
            .trim_start_matches(separator)
            .split_once(separator)
            .ok_or("Use Dot X Y Z followed by annotation text.")?;
        *coordinate = number
            .parse::<f64>()
            .ok()
            .filter(|value| value.abs() <= 1e9)
            .ok_or("Dot coordinates must be finite and within ±1,000,000,000.")?;
        text = rest;
    }
    let [x, y, z] = coordinates;
    let dot = mantis_graph::AnnotationDot::new(mantis_kernel::Vec3::new(x, y, z), text)?;
    let mut recipe = Recipe::default();
    let id = recipe.add("annotation_dot");
    recipe.param(id, "text", ParamValue::Text(dot.text.to_string()));
    recipe.vector(id, 0, &coordinates, "Anchor");
    if let Some(layer) = layer {
        recipe.param(
            id,
            crate::viewport::layers::LAYER_MEMBERSHIP,
            ParamValue::Text(layer.to_hex()),
        );
    }
    recipe.layout(doc);
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: BTreeSet::from([id]),
        message: "Placed annotation dot.".into(),
    })
}

fn radial_source(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
) -> Result<(NodeId, std::sync::Arc<mantis_kernel::Curve>), String> {
    if !doc.editable() {
        return Err("History is read-only; return to the latest block first.".into());
    }
    let selected = crate::viewport::object_locks::unlocked_selection(&doc.graph, selection);
    let message = "Select one visible circle or circular arc to dimension.";
    let source = selected
        .first()
        .copied()
        .filter(|_| selected.len() == 1)
        .filter(|id| doc.graph.nodes.get(id).is_some_and(|node| node.preview()))
        .ok_or(message)?;
    doc.evaluate();
    let Some([Value::Curve(curve)]) = doc.last_eval.outputs.get(&source).map(Vec::as_slice) else {
        return Err(message.into());
    };
    if !matches!(
        curve.as_ref(),
        mantis_kernel::Curve::Circle { .. } | mantis_kernel::Curve::Arc { .. }
    ) {
        return Err(message.into());
    }
    Ok((source, std::sync::Arc::clone(curve)))
}

fn execute_radial_dimension(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
    diameter: bool,
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    let (source, curve) = radial_source(doc, selection)?;
    let [x, y, z] = args else {
        return Err("Enter the X, Y and Z coordinates of the dimension label.".into());
    };
    let parse = |coordinate: &str| {
        coordinate
            .parse::<f64>()
            .ok()
            .filter(|value| value.abs() <= 1e9)
            .ok_or("Dimension coordinates must be finite and within ±1,000,000,000.")
    };
    let point = mantis_kernel::Vec3::new(parse(x)?, parse(y)?, parse(z)?);
    mantis_graph::RadialDimension::new(&curve, point, diameter)?;
    let mut recipe = Recipe::default();
    let id = recipe.add("radial_dimension");
    recipe.param(id, "diameter", ParamValue::Bool(diameter));
    recipe.wire(source, id, 0);
    recipe.vector(id, 1, &[point.x, point.y, point.z], "Label location");
    if let Some(layer) = layer {
        recipe.param(
            id,
            crate::viewport::layers::LAYER_MEMBERSHIP,
            ParamValue::Text(layer.to_hex()),
        );
    }
    recipe.layout(doc);
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: BTreeSet::from([id]),
        message: "Placed radial dimension.".into(),
    })
}

fn strip_angle_points<'a>(args: &'a [&'a str]) -> (bool, &'a [&'a str]) {
    match args {
        [option, tail @ ..] if option.eq_ignore_ascii_case("points") => (true, tail),
        _ => (false, args),
    }
}

fn angular_source(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
) -> Result<crate::viewport::AngleSource, String> {
    use crate::viewport::AngleSource;
    const USAGE: &str = "Select one circular arc or two straight lines, or use DimAngle Points.";
    if selection.len() != 2 {
        let (source, curve) = radial_source(doc, selection).map_err(|_| USAGE)?;
        if !matches!(curve.as_ref(), mantis_kernel::Curve::Arc { .. }) {
            return Err(USAGE.into());
        }
        return Ok(AngleSource::Arc(source, curve));
    }
    let selected = crate::viewport::object_locks::unlocked_selection(&doc.graph, selection);
    if selected.len() != 2 {
        return Err(USAGE.into());
    }
    doc.evaluate();
    let mut selected = selected.iter().copied();
    let source = |node| {
        if !doc
            .graph
            .nodes
            .get(&node)
            .is_some_and(|node| node.preview())
        {
            return Err(USAGE);
        }
        match doc.last_eval.outputs.get(&node).map(Vec::as_slice) {
            Some([Value::Curve(curve)]) if curve.is_straight_segment() => {
                Ok((node, std::sync::Arc::clone(curve)))
            }
            _ => Err(USAGE),
        }
    };
    let first = source(selected.next().ok_or(USAGE)?)?;
    let second = source(selected.next().ok_or(USAGE)?)?;
    mantis_graph::AngularDimension::line_plane(&first.1, &second.1)?;
    Ok(AngleSource::Lines([first, second]))
}

fn execute_angular_dimension(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    use mantis_graph::AngularDimension;
    use mantis_kernel::Vec3;
    let (points, args) = strip_angle_points(args);
    let coordinates = args
        .iter()
        .map(|coordinate| {
            coordinate
                .parse::<f64>()
                .ok()
                .filter(|value| value.abs() <= 1e9)
                .ok_or("Dimension coordinates must be finite and within ±1,000,000,000.")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut recipe = Recipe::default();
    let id = match coordinates.as_slice() {
        [x, y, z] if !points => {
            use crate::viewport::AngleSource;
            let source = angular_source(doc, selection)?;
            source.dimension(Vec3::new(*x, *y, *z))?;
            match source {
                AngleSource::Arc(source, _) => {
                    let id = recipe.add("angular_dimension_arc");
                    recipe.wire(source, id, 0);
                    recipe.vector(id, 1, &coordinates, "Dimension arc");
                    id
                }
                AngleSource::Lines([(first, _), (second, _)]) => {
                    let id = recipe.add("angular_dimension_lines");
                    recipe.wire(first, id, 0);
                    recipe.wire(second, id, 1);
                    recipe.vector(id, 2, &coordinates, "Dimension arc");
                    id
                }
            }
        }
        [ax, ay, az, bx, by, bz, cx, cy, cz, px, py, pz] => {
            AngularDimension::new(Vec3::new(*ax, *ay, *az), Vec3::new(*bx, *by, *bz), Vec3::new(*cx, *cy, *cz), Vec3::new(*px, *py, *pz))?;
            let id = recipe.add("angular_dimension");
            for (port, (point, label)) in coordinates.chunks_exact(3).zip(["Apex", "First ray", "Second ray", "Dimension arc"]).enumerate() {
                recipe.vector(id, port as u16, point, label);
            }
            id
        }
        _ => return Err("Use DimAngle with a selected arc or two straight lines and label XYZ, or DimAngle Points with apex, two ray points, and placement XYZ.".into()),
    };
    if let Some(layer) = layer {
        recipe.param(
            id,
            crate::viewport::layers::LAYER_MEMBERSHIP,
            ParamValue::Text(layer.to_hex()),
        );
    }
    recipe.layout(doc);
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: BTreeSet::from([id]),
        message: "Placed angular dimension.".into(),
    })
}

fn dimension_axis<'a>(args: &'a [&'a str]) -> (Option<mantis_graph::DimensionAxis>, &'a [&'a str]) {
    use mantis_graph::DimensionAxis;
    match args {
        [axis, args @ ..] if axis.eq_ignore_ascii_case("horizontal") => {
            (Some(DimensionAxis::Horizontal), args)
        }
        [axis, args @ ..] if axis.eq_ignore_ascii_case("vertical") => {
            (Some(DimensionAxis::Vertical), args)
        }
        _ => (None, args),
    }
}

fn linear_dimension_options<'a>(
    args: &'a [&'a str],
) -> (
    Option<mantis_graph::DimensionAxis>,
    Option<DimensionSequence>,
    &'a [&'a str],
) {
    let (axis, remaining) = dimension_axis(args);
    let sequence = remaining
        .split_first()
        .and_then(|(option, rest)| DimensionSequence::parse(option).map(|mode| (mode, rest)));
    let Some((sequence, rest)) = sequence else {
        return (axis, None, remaining);
    };
    let (axis, rest) = if axis.is_some() {
        (axis, rest)
    } else {
        dimension_axis(rest)
    };
    (axis, Some(sequence), rest)
}

fn ordinate_options<'a>(
    mut args: &'a [&'a str],
) -> (Option<mantis_graph::DimensionAxis>, bool, &'a [&'a str]) {
    use mantis_graph::DimensionAxis;
    let mut axis = None;
    let mut absolute = None;
    while let Some((option, rest)) = args.split_first() {
        match option.to_ascii_lowercase().as_str() {
            "x" | "xdatum" if axis.is_none() => axis = Some(DimensionAxis::Horizontal),
            "y" | "ydatum" if axis.is_none() => axis = Some(DimensionAxis::Vertical),
            "absolute" if absolute.is_none() => absolute = Some(true),
            "signed" if absolute.is_none() => absolute = Some(false),
            _ => break,
        }
        args = rest;
    }
    (axis, absolute.unwrap_or(true), args)
}

fn execute_ordinate_dimension(
    doc: &mut Document,
    args: &[&str],
    plane: Option<mantis_kernel::Plane>,
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    use mantis_graph::{DimensionAxis, OrdinateDimension};
    use mantis_kernel::{Plane, Vec3};

    let (axis, absolute, arguments) = ordinate_options(args);
    let coordinates = arguments
        .iter()
        .map(|coordinate| {
            coordinate
                .parse::<f64>()
                .ok()
                .filter(|value| value.abs() <= 1e9)
                .ok_or("Dimension coordinates must be finite and within ±1,000,000,000.")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let [x, y, z, lx, ly, lz] = coordinates.as_slice() else {
        return Err("Enter two XYZ points for the measured point and label position.".into());
    };
    let feature = Vec3::new(*x, *y, *z);
    let placement = Vec3::new(*lx, *ly, *lz);
    let plane = plane.unwrap_or_else(Plane::world_xy);
    let axis =
        axis.unwrap_or_else(|| OrdinateDimension::axis_for_placement(plane, feature, placement));
    OrdinateDimension::new(plane, axis, feature, placement)?;

    let mut recipe = Recipe::default();
    let id = recipe.add("ordinate_dimension");
    recipe.param(
        id,
        "vertical",
        ParamValue::Bool(axis == DimensionAxis::Vertical),
    );
    recipe.param(id, "absolute", ParamValue::Bool(absolute));
    recipe.vector(id, 0, &coordinates[..3], "Measured point");
    recipe.vector(id, 1, &coordinates[3..], "Label position");
    if plane != Plane::world_xy() {
        let frame = recipe.frame(
            plane,
            ["CPlane origin", "CPlane X direction", "CPlane Y direction"],
        );
        recipe.wire(frame, id, 2);
    }
    if let Some(layer) = layer {
        recipe.param(
            id,
            crate::viewport::layers::LAYER_MEMBERSHIP,
            ParamValue::Text(layer.to_hex()),
        );
    }
    recipe.layout(doc);
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: BTreeSet::from([id]),
        message: "Placed ordinate dimension.".into(),
    })
}

fn rotated_dimension_angle(value: &str) -> Result<f64, String> {
    value
        .parse::<f64>()
        .ok()
        .filter(|angle| angle.is_finite())
        .map(|angle| angle.rem_euclid(360.0))
        .ok_or_else(|| "Enter a finite rotation angle in degrees.".into())
}

fn execute_linear_dimension(
    doc: &mut Document,
    command: &str,
    args: &[&str],
    plane: Option<mantis_kernel::Plane>,
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    use mantis_graph::{AlignedDimension, DimensionAxis};
    use mantis_kernel::{Plane, Vec3};
    let mut plane = plane.unwrap_or_else(Plane::world_xy);
    let (axis, sequence, args) = match command {
        "Dim" => linear_dimension_options(args),
        "DimRotated" => {
            let (angle, coordinates) = args.split_first().ok_or(
                "Enter rotation degrees followed by the two measured points and line position.",
            )?;
            let degrees = rotated_dimension_angle(angle)?;
            plane = plane.rotated_about(plane.origin, plane.normal(), degrees.to_radians());
            (Some(DimensionAxis::Horizontal), None, coordinates)
        }
        _ => (None, None, args),
    };
    let coordinates = args
        .iter()
        .map(|coordinate| {
            coordinate
                .parse::<f64>()
                .ok()
                .filter(|value| value.abs() <= 1e9)
                .ok_or("Dimension coordinates must be finite and within ±1,000,000,000.")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let ([ax, ay, az, bx, by, bz, px, py, pz], additional) = coordinates
        .split_first_chunk::<9>()
        .filter(|(_, rest)| (sequence.is_some() || rest.is_empty()) && rest.len().is_multiple_of(3))
        .ok_or("Enter the XYZ coordinates of two points and the dimension line position.")?;
    let [start, end, placement] = [
        Vec3::new(*ax, *ay, *az),
        Vec3::new(*bx, *by, *bz),
        Vec3::new(*px, *py, *pz),
    ];
    if let Some(sequence) = sequence {
        let axis =
            axis.unwrap_or_else(|| DimensionAxis::for_placement(start, end, placement, plane));
        return execute_dimension_series(
            doc,
            [start, end, placement],
            additional,
            plane,
            axis,
            layer,
            sequence,
        );
    }

    let mut recipe = Recipe::default();
    let id = if matches!(command, "Dim" | "DimRotated") {
        let axis =
            axis.unwrap_or_else(|| DimensionAxis::for_placement(start, end, placement, plane));
        AlignedDimension::in_plane(start, end, placement, plane, axis)?;
        let dimension = recipe.add("linear_dimension");
        recipe.param(
            dimension,
            "vertical",
            ParamValue::Bool(axis == DimensionAxis::Vertical),
        );
        if plane != Plane::world_xy() {
            let frame = recipe.frame(
                plane,
                ["CPlane origin", "CPlane X direction", "CPlane Y direction"],
            );
            recipe.wire(frame, dimension, 3);
        }
        dimension
    } else {
        AlignedDimension::new(start, end, placement)?;
        recipe.add("aligned_dimension")
    };
    for (port, (point, label)) in coordinates
        .chunks_exact(3)
        .zip(["Start", "End", "Dimension line"])
        .enumerate()
    {
        recipe.vector(id, port as u16, point, label);
    }
    if let Some(layer) = layer {
        recipe.param(
            id,
            crate::viewport::layers::LAYER_MEMBERSHIP,
            ParamValue::Text(layer.to_hex()),
        );
    }
    recipe.layout(doc);
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: BTreeSet::from([id]),
        message: "Placed dimension.".into(),
    })
}

fn execute_dimension_series(
    doc: &mut Document,
    [start, end, placement]: [Vec3; 3],
    additional: &[f64],
    plane: Plane,
    axis: mantis_graph::DimensionAxis,
    layer: Option<NodeId>,
    sequence: DimensionSequence,
) -> Result<CommandResult, String> {
    use mantis_graph::DimensionAxis;

    let mut recipe = Recipe::default();
    let mut selection = BTreeSet::new();
    let baseline = sequence == DimensionSequence::Baseline;
    let label = if baseline { "Datum" } else { "Chain start" };
    let mut start_node = recipe.vector_node(&[start.x, start.y, start.z], label);
    let first_line = recipe.vector_node(&[placement.x, placement.y, placement.z], "Dimension line");
    let series = sequence.layout([start, end, placement], plane, axis);
    let frame = (plane != Plane::world_xy()).then(|| {
        recipe.frame(
            plane,
            ["CPlane origin", "CPlane X direction", "CPlane Y direction"],
        )
    });
    let ends = std::iter::once(end).chain(
        additional
            .chunks_exact(3)
            .map(|point| Vec3::new(point[0], point[1], point[2])),
    );
    let mut previous = start;
    for (index, next) in ends.enumerate() {
        let measured = series.dimension(previous, next, index)?;
        let label = if baseline {
            "Measured point"
        } else {
            "Chain point"
        };
        let end_node = recipe.vector_node(&[next.x, next.y, next.z], label);
        let placement_node = if baseline && index != 0 {
            let Vec3 { x, y, z } = measured.placement;
            recipe.vector_node(&[x, y, z], "Dimension line")
        } else {
            first_line
        };
        let dimension = recipe.add("linear_dimension");
        recipe.param(
            dimension,
            "vertical",
            ParamValue::Bool(axis == DimensionAxis::Vertical),
        );
        for (port, node) in [start_node, end_node, placement_node]
            .into_iter()
            .enumerate()
        {
            recipe.wire(node, dimension, port as u16);
        }
        if let Some(frame) = frame {
            recipe.wire(frame, dimension, 3);
        }
        if let Some(layer) = layer {
            recipe.param(
                dimension,
                crate::viewport::layers::LAYER_MEMBERSHIP,
                ParamValue::Text(layer.to_hex()),
            );
        }
        selection.insert(dimension);
        if !baseline {
            start_node = end_node;
            previous = next;
        }
    }
    recipe.layout(doc);
    doc.apply_ops(recipe.ops)?;
    let kind = if baseline { "baseline" } else { "chained" };
    Ok(CommandResult {
        message: format!("Placed {} {kind} dimensions.", selection.len()),
        selection,
    })
}

#[derive(Default)]
struct CommandPlanes {
    construction: Option<Plane>,
    view: Option<crate::viewport::DrawingView>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RevisionCloudPointOptions {
    pub angle: f64,
    pub closed: bool,
    pub flipped: bool,
}

impl Default for RevisionCloudPointOptions {
    fn default() -> Self {
        Self {
            angle: 120.0,
            closed: false,
            flipped: false,
        }
    }
}

fn revision_cloud_points_arguments<'a>(args: &'a [&'a str]) -> Option<&'a [&'a str]> {
    let (mode, rest) = args.split_first()?;
    mode.eq_ignore_ascii_case("points").then_some(rest)
}

fn parse_revision_cloud_points(
    mut args: &[&str],
) -> Result<(RevisionCloudPointOptions, Vec<f64>), String> {
    let usage = "Use RevCloud Points [Angle degrees] [Flip] [Close] [X Y Z ...].";
    let mut options = RevisionCloudPointOptions::default();
    let mut angle_set = false;
    while let Some((option, rest)) = args.split_first() {
        if option.eq_ignore_ascii_case("close") && !options.closed {
            options.closed = true;
            args = rest;
        } else if option.eq_ignore_ascii_case("flip") && !options.flipped {
            options.flipped = true;
            args = rest;
        } else if option.eq_ignore_ascii_case("angle") && !angle_set {
            let (angle, rest) = rest.split_first().ok_or(usage)?;
            options.angle = angle.parse::<f64>().map_err(|_| usage)?;
            if !(90.0..=180.0).contains(&options.angle) {
                return Err("RevCloud angle must be from 90 to 180 degrees.".into());
            }
            angle_set = true;
            args = rest;
        } else {
            break;
        }
    }
    let points = args
        .iter()
        .map(|value| {
            value
                .parse::<f64>()
                .ok()
                .filter(|number| number.abs() <= 1e9)
                .ok_or(usage)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((options, points))
}

fn place_revision_cloud_points(
    doc: &mut Document,
    coordinates: &[f64],
    options: RevisionCloudPointOptions,
    plane: Plane,
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    if !doc.editable() {
        return Err("History is read-only; return to the latest block first.".into());
    }
    let count = coordinates.len() / 3;
    let minimum = if options.closed { 3 } else { 2 };
    if !coordinates.len().is_multiple_of(3) || !(minimum..=100).contains(&count) {
        return Err(format!("Provide {minimum} to 100 XYZ points for RevCloud."));
    }
    let mut recipe = Recipe::default();
    let cloud = recipe.add("revision_cloud_points");
    let points = recipe.coordinate_points(coordinates);
    recipe.wire(points, cloud, 0);
    recipe.number(cloud, 1, options.angle, "Cloud arc angle");
    for (port, value) in [(2, options.closed), (3, options.flipped)] {
        let input = recipe.add("bool_toggle");
        recipe.param(input, "value", ParamValue::Bool(value));
        recipe.wire(input, cloud, port);
    }
    if plane != Plane::world_xy() {
        let frame = recipe.frame(plane, ["Cloud origin", "Cloud X axis", "Cloud Y axis"]);
        recipe.wire(frame, cloud, 4);
    }
    if let Some(layer) = layer {
        recipe.param(
            cloud,
            crate::viewport::layers::LAYER_MEMBERSHIP,
            ParamValue::Text(layer.to_hex()),
        );
    }
    recipe.evaluate(doc, "RevCloud")?;
    recipe.layout(doc);
    doc.apply_ops(recipe.ops)?;
    let arcs = count - usize::from(!options.closed);
    Ok(CommandResult {
        selection: BTreeSet::from([cloud]),
        message: format!("Drew a revision cloud with {arcs} arcs."),
    })
}

enum RevisionCloudSpacing {
    Divisions(usize),
    ChordLength(f64),
}

fn execute_revision_cloud(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
    construction_plane: Option<Plane>,
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    let mut args = match args {
        [mode, rest @ ..] if mode.eq_ignore_ascii_case("curve") => rest,
        _ => args,
    };
    let usage = "Use RevCloud Curve [Divide count | Length chord] [Angle degrees] [Flip].";
    let mut spacing = None;
    let mut angle = None;
    let mut flipped = false;
    while let Some((option, rest)) = args.split_first() {
        args = rest;
        if option.eq_ignore_ascii_case("flip") && !flipped {
            flipped = true;
        } else if option.eq_ignore_ascii_case("divide") && spacing.is_none() {
            let (value, rest) = args.split_first().ok_or(usage)?;
            let count = value.parse::<usize>().map_err(|_| usage)?;
            if !(2..=mantis_kernel::ops::MAX_REVISION_CLOUD_SEGMENTS).contains(&count) {
                return Err(format!(
                    "RevCloud needs 2 to {} divisions.",
                    mantis_kernel::ops::MAX_REVISION_CLOUD_SEGMENTS
                ));
            }
            spacing = Some(RevisionCloudSpacing::Divisions(count));
            args = rest;
        } else if option.eq_ignore_ascii_case("length") && spacing.is_none() {
            let (value, rest) = args.split_first().ok_or(usage)?;
            let chord = value.parse::<f64>().map_err(|_| usage)?;
            if !chord.is_finite() || chord <= 0.0 || chord > 1e9 {
                return Err(
                    "RevCloud needs a positive chord length no greater than 1,000,000,000.".into(),
                );
            }
            spacing = Some(RevisionCloudSpacing::ChordLength(chord));
            args = rest;
        } else if option.eq_ignore_ascii_case("angle") && angle.is_none() {
            let (value, rest) = args.split_first().ok_or(usage)?;
            angle = Some(value.parse::<f64>().map_err(|_| usage)?);
            args = rest;
        } else {
            return Err(usage.into());
        }
    }

    let source = selection
        .first()
        .copied()
        .filter(|source| {
            selection.len() == 1
                && doc
                    .graph
                    .nodes
                    .get(source)
                    .is_some_and(|node| node.preview())
        })
        .ok_or("Select one visible planar curve for RevCloud.")?;
    let angle = angle.unwrap_or(120.0);
    if !(90.0..=180.0).contains(&angle) {
        return Err("RevCloud angle must be from 90 to 180 degrees.".into());
    }
    let mut recipe = Recipe::default();
    let cloud = recipe.add("curve_revision_cloud");
    recipe.wire(source, cloud, 0);
    match spacing.unwrap_or(RevisionCloudSpacing::Divisions(12)) {
        RevisionCloudSpacing::Divisions(count) => {
            recipe.number(cloud, 1, count as f64, "Cloud divisions");
        }
        RevisionCloudSpacing::ChordLength(chord) => {
            recipe.number(cloud, 5, chord, "Cloud chord length");
        }
    }
    recipe.number(cloud, 2, angle, "Cloud arc angle");
    let flip = recipe.add("bool_toggle");
    recipe.param(flip, "value", ParamValue::Bool(flipped));
    recipe.wire(flip, cloud, 3);
    if let Some(plane) = construction_plane.filter(|plane| *plane != Plane::world_xy()) {
        let frame = recipe.frame(plane, ["Cloud origin", "Cloud X axis", "Cloud Y axis"]);
        recipe.wire(frame, cloud, 4);
    }
    if let Some(layer) = layer {
        recipe.param(
            cloud,
            crate::viewport::layers::LAYER_MEMBERSHIP,
            ParamValue::Text(layer.to_hex()),
        );
    }
    let (_, evaluated) = recipe.evaluate(doc, "RevCloud")?;
    let Some([Value::Curve(curve)]) = evaluated.outputs.get(&cloud).map(Vec::as_slice) else {
        return Err("RevCloud did not return a curve.".into());
    };
    let mantis_kernel::Curve::PolyCurve(polycurve) = curve.as_ref() else {
        return Err("RevCloud did not return a polycurve.".into());
    };
    let count = polycurve.segments().len();
    recipe.layout(doc);
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: BTreeSet::from([cloud]),
        message: format!("Drew a revision cloud with {count} arcs."),
    })
}

fn parse_line_hatch(args: &[&str]) -> Result<(f64, f64), String> {
    let usage = "Use Hatch Lines or Hatch Cross with optional spacing and angle, or Hatch Solid.";
    let values = args
        .iter()
        .map(|value| value.parse::<f64>().map_err(|_| usage))
        .collect::<Result<Vec<_>, _>>()?;
    let (spacing, angle) = match values.as_slice() {
        [] => (1.0, 45.0),
        [spacing] => (*spacing, 45.0),
        [spacing, angle] => (*spacing, *angle),
        _ => return Err(usage.into()),
    };
    if !spacing.is_finite() || spacing <= 0.0 || spacing > 1e9 || !angle.is_finite() {
        return Err("Hatch spacing must be greater than zero and at most 1,000,000,000. Use a finite angle.".into());
    }
    Ok((spacing, angle))
}

fn execute_hatch(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
    construction_plane: Option<Plane>,
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    let (component, line_pattern) = match args {
        [mode, values @ ..] if mode.eq_ignore_ascii_case("solid") => {
            if !values.is_empty() {
                return Err("Use Hatch Solid without spacing or angle.".into());
            }
            ("planar_hatch_solid", None)
        }
        [mode, values @ ..] if mode.eq_ignore_ascii_case("cross") => {
            ("planar_hatch_cross", Some(parse_line_hatch(values)?))
        }
        [mode, values @ ..] if mode.eq_ignore_ascii_case("lines") => {
            ("planar_hatch_lines", Some(parse_line_hatch(values)?))
        }
        _ => ("planar_hatch_lines", Some(parse_line_hatch(args)?)),
    };
    let sources = ordered_selection(doc, selection);
    if !(1..=32).contains(&sources.len()) {
        return Err("Select 1 to 32 closed planar boundaries for Hatch.".into());
    }
    let mut recipe = Recipe::default();
    let hatch = recipe.add(component);
    let boundaries = recipe.merge(&sources);
    recipe.wire(boundaries, hatch, 0);
    if let Some((spacing, angle)) = line_pattern {
        recipe.number(hatch, 1, spacing, "Hatch spacing");
        recipe.number(hatch, 2, angle.rem_euclid(360.0), "Hatch angle");
        if let Some(plane) = construction_plane.filter(|plane| *plane != Plane::world_xy()) {
            let frame = recipe.frame(
                plane,
                ["Hatch pattern origin", "Hatch X axis", "Hatch Y axis"],
            );
            recipe.wire(frame, hatch, 3);
        }
    }
    if let Some(layer) = layer {
        recipe.param(
            hatch,
            crate::viewport::layers::LAYER_MEMBERSHIP,
            ParamValue::Text(layer.to_hex()),
        );
    }
    let (_, evaluated) = recipe.evaluate(doc, "Hatch")?;
    let Some([Value::List(items)]) = evaluated.outputs.get(&hatch).map(Vec::as_slice) else {
        return Err("Hatch did not return drawing geometry.".into());
    };
    let message = if line_pattern.is_some() {
        format!("Drew {} hatch lines.", items.len())
    } else {
        format!("Filled {} hatch regions.", items.len())
    };
    recipe.layout(doc);
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: BTreeSet::from([hatch]),
        message,
    })
}

fn execute_make_2d(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
    planes: CommandPlanes,
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    use crate::viewport::DrawingView;
    use mantis_kernel::solid::DrawingLayout;
    let mut layout = None;
    let mut perspective = None;
    let (args, plane) = match args.split_last() {
        Some((mode, rest)) if mode.eq_ignore_ascii_case("firstangle") => {
            layout = Some(DrawingLayout::FirstAngle);
            (rest, Plane::world_xy())
        }
        Some((mode, rest)) if mode.eq_ignore_ascii_case("thirdangle") => {
            layout = Some(DrawingLayout::ThirdAngle);
            (rest, Plane::world_xy())
        }
        Some((view, rest)) if view.eq_ignore_ascii_case("view") => {
            let plane = match planes.view.ok_or("Make2D View needs an active viewport.")? {
                DrawingView::Parallel(plane) => plane,
                DrawingView::Perspective(camera) => {
                    perspective = Some(camera);
                    camera.frame
                }
            };
            (rest, plane)
        }
        _ => {
            let (args, local) = layout_frame(args);
            (
                args,
                planes
                    .construction
                    .filter(|_| local)
                    .unwrap_or_else(Plane::world_xy),
            )
        }
    };
    let hidden = args
        .first()
        .is_some_and(|arg| arg.eq_ignore_ascii_case("hidden"));
    let offset = match &args[usize::from(hidden)..] {
        [] => None,
        [x, y] => {
            let parse_xy = |coordinate: &str| {
                coordinate
                    .parse::<f64>()
                    .ok()
                    .filter(|value| value.is_finite())
                    .ok_or("Make2D drawing offset must use finite X and Y coordinates.")
            };
            Some([parse_xy(x)?, parse_xy(y)?, 0.0])
        }
        _ => {
            return Err(
                "Make2D accepts Hidden, an optional XY offset, and World, CPlane, View, FirstAngle, or ThirdAngle.".into(),
            )
        }
    };
    let selected = ordered_selection(doc, selection);
    if !(1..=32).contains(&selected.len()) {
        return Err("Select one to 32 mesh objects for Make2D.".into());
    }
    let mut recipe = Recipe::default();
    let source = recipe.merge(&selected);
    let id = recipe.add(if layout.is_some() {
        "mesh_make_2d_layout"
    } else if perspective.is_some() {
        "mesh_make_2d_perspective"
    } else {
        "mesh_make_2d"
    });
    if layout == Some(DrawingLayout::FirstAngle) {
        recipe.param(id, "first_angle", ParamValue::Bool(true));
    }
    if hidden {
        recipe.param(id, "hidden", ParamValue::Bool(true));
    }
    recipe.wire(source, id, 0);
    if plane != Plane::world_xy() {
        let frame = recipe.frame(
            plane,
            [
                "Projection origin",
                "Projection X direction",
                "Projection Y direction",
            ],
        );
        recipe.wire(frame, id, 1);
    }
    if let Some(camera) = perspective {
        recipe.number(id, 3, camera.focus, "focus distance");
        recipe.number(id, 4, camera.near, "near plane");
    }
    if let Some(offset) = offset {
        let port = if layout.is_some() { 1 } else { 2 };
        recipe.vector(id, port, &offset, "drawing offset");
    }
    if let Some(layer) = layer {
        recipe.param(
            id,
            crate::viewport::layers::LAYER_MEMBERSHIP,
            ParamValue::Text(layer.to_hex()),
        );
    }
    let (_, evaluated) = recipe.evaluate(doc, "Make2D")?;
    let count = evaluated
        .outputs
        .get(&id)
        .and_then(|ports| {
            ports
                .iter()
                .map(|value| match value {
                    Value::List(curves) => Some(curves.len()),
                    _ => None,
                })
                .sum::<Option<usize>>()
        })
        .ok_or("Make2D did not return a drawing.")?;
    let visibility = if hidden { "hidden" } else { "visible" };
    if count == 0 {
        return Err(format!("No {visibility} mesh edges in this view."));
    }
    let message = format!("Drew {count} {visibility} Make2D curves.");
    recipe.layout(doc);
    doc.end_gesture();
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: BTreeSet::from([id]),
        message,
    })
}

fn is_cage_result(node: &mantis_graph::Node) -> bool {
    matches!(
        node.type_name.as_str(),
        "cage_edit_geometry" | "cage_edit_mesh"
    )
}

fn cage_input_offset(node: &mantis_graph::Node) -> Option<u16> {
    if is_cage_result(node) {
        Some(1)
    } else if node.type_name == "cage_control" {
        Some(0)
    } else {
        None
    }
}

fn cage_corner_input(graph: &mantis_graph::Graph, (id, port): (NodeId, u16)) -> bool {
    graph
        .nodes
        .get(&id)
        .and_then(cage_input_offset)
        .is_some_and(|offset| (offset + 2..=offset + 9).contains(&port))
}

pub(crate) fn cage_corner_sources(
    graph: &mantis_graph::Graph,
    cage: NodeId,
) -> Option<Vec<(NodeId, u16)>> {
    let offset = graph.nodes.get(&cage).and_then(cage_input_offset)? + 2;
    let mut corners = [None; 8];
    for edge in &graph.edges {
        if edge.to.0 == cage && (offset..offset + 8).contains(&edge.to.1) {
            corners[usize::from(edge.to.1 - offset)] = Some(edge.from);
        }
    }
    corners.into_iter().collect()
}

fn move_cage_point(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
) -> Result<CommandResult, String> {
    let [_, corner, x, y, z] = args else {
        return Err(
            "Select a cage or CageEdit result and use CageEdit Point <corner 1 to 8> <x> <y> <z>."
                .into(),
        );
    };
    if selection.len() != 1 {
        return Err("Select one cage or CageEdit result to move a cage point.".into());
    }
    let cage = *selection.first().unwrap();
    let index = corner
        .parse::<usize>()
        .ok()
        .filter(|index| (1..=8).contains(index))
        .ok_or("CageEdit Point needs a corner from 1 to 8.")?
        - 1;
    let coordinates = [x, y, z].map(|value| value.parse::<f64>().ok().filter(|v| v.is_finite()));
    let [Some(x), Some(y), Some(z)] = coordinates else {
        return Err("CageEdit Point needs three finite coordinates.".into());
    };
    let coordinates = [x, y, z];
    let corners = cage_corner_sources(&doc.graph, cage)
        .ok_or("Select one active eight-point cage or CageEdit result.")?;
    let source = corners[index];
    let links = doc
        .graph
        .edges
        .iter()
        .filter(|edge| edge.from == source && cage_corner_input(&doc.graph, edge.to))
        .map(|edge| edge.to)
        .collect::<Vec<_>>();
    let mut recipe = Recipe::default();
    let source_node = &doc.graph.nodes[&source.0];
    let sliders = (source.1 == 0 && source_node.type_name == "point_xyz")
        .then(|| {
            (0..3)
                .map(|axis| {
                    let edge = doc
                        .graph
                        .edges
                        .iter()
                        .find(|edge| edge.to == (source.0, axis))?;
                    let node = doc.graph.nodes.get(&edge.from.0)?;
                    let private = doc
                        .graph
                        .edges
                        .iter()
                        .filter(|wire| wire.from.0 == node.id)
                        .count()
                        == 1;
                    (edge.from.1 == 0 && node.type_name == "number_slider" && private)
                        .then_some(node)
                })
                .collect::<Option<Vec<_>>>()
        })
        .flatten();
    if let Some(sliders) = sliders {
        for (slider, value) in sliders.into_iter().zip(coordinates) {
            let min = slider
                .params
                .get("min")
                .and_then(ParamValue::as_number)
                .unwrap_or(0.0);
            let max = slider
                .params
                .get("max")
                .and_then(ParamValue::as_number)
                .unwrap_or(10.0);
            if value < min {
                recipe.param(slider.id, "min", ParamValue::Number(value));
            }
            if value > max {
                recipe.param(slider.id, "max", ParamValue::Number(value));
            }
            recipe.param(slider.id, "value", ParamValue::Number(value));
        }
    } else {
        let point = recipe.cage_corner(index, coordinates);
        recipe.ops.extend(links.iter().map(|&to| GraphOp::Connect {
            from: (point, 0),
            to,
        }));
        recipe.layout(doc);
    }
    let (_, evaluated) = recipe.evaluate(doc, "CageEdit Point")?;
    for (id, _) in links {
        if let Some(error) = evaluated.errors.get(&id) {
            return Err(format!("CageEdit Point: {error}"));
        }
    }
    doc.end_gesture();
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        message: format!("Moved cage corner {}.", index + 1),
        selection: selection.clone(),
    })
}

fn create_cage(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
) -> Result<CommandResult, String> {
    use mantis_kernel::{cage::cage_bounds, BBox, Vec3};

    let bounds = if args.is_empty() && !selection.is_empty() {
        doc.evaluate();
        selection.iter().try_fold(BBox::EMPTY, |bounds, id| {
            let value = doc
                .last_eval
                .outputs
                .get(id)
                .and_then(|values| values.first())
                .ok_or("The selected cage boundary geometry must evaluate first.")?;
            value
                .geometry_bounds(None)
                .map(|object| bounds.union(object))
        })?
    } else {
        let coordinates = args
            .iter()
            .map(|value| value.parse::<f64>().ok().filter(|v| v.is_finite()))
            .collect::<Option<Vec<_>>>();
        let Some([x1, y1, z1, x2, y2, z2]) = coordinates.as_deref() else {
            return Err(
                "Select geometry and use Cage, or enter Cage followed by two opposite XYZ corners."
                    .into(),
            );
        };
        let points = [Vec3::new(*x1, *y1, *z1), Vec3::new(*x2, *y2, *z2)];
        BBox::from_points(&points)
    };
    let mut recipe = Recipe::default();
    let controls = recipe.cage_controls(cage_bounds(bounds)?, None);
    let cage = recipe.add("cage_control");
    recipe.ops.extend(
        controls
            .into_iter()
            .enumerate()
            .map(|(port, from)| GraphOp::Connect {
                from,
                to: (cage, port as u16),
            }),
    );
    recipe.layout(doc);
    recipe.evaluate(doc, "Cage")?;
    doc.end_gesture();
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: BTreeSet::from([cage]),
        message: "Created an eight-point box cage.".into(),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BoundingBoxOutput {
    Mesh,
    Curves,
    Report,
}

fn execute_volume_centroid(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    let cumulative = match args {
        [] => false,
        [option]
            if option.eq_ignore_ascii_case("cumulative")
                || option.eq_ignore_ascii_case("cumulative=yes") =>
        {
            true
        }
        [option] if option.eq_ignore_ascii_case("cumulative=no") => false,
        _ => {
            return Err("Use VolumeCentroid with optional Cumulative=Yes or Cumulative=No.".into())
        }
    };
    let selected = ordered_selection(doc, selection);
    if selected.is_empty() {
        return Err("Select closed meshes to measure with VolumeCentroid.".into());
    }
    if selected.len() > 256 {
        return Err("Select at most 256 nodes for one command.".into());
    }
    let mut recipe = Recipe::default();
    let (sources, component) = if cumulative {
        (vec![recipe.merge(&selected)], "combined_volume_centroid")
    } else {
        (selected, "volume_centroid")
    };
    let mut result = Vec::new();
    for source in sources {
        let id = recipe.add(component);
        recipe.wire(source, id, 0);
        if let Some(layer) = layer {
            recipe.param(
                id,
                crate::viewport::layers::LAYER_MEMBERSHIP,
                ParamValue::Text(layer.to_hex()),
            );
        }
        result.push(id);
    }
    recipe.layout(doc);
    let (_, evaluated) = recipe.evaluate(doc, "VolumeCentroid")?;
    let mut coordinates = Vec::new();
    for id in &result {
        append_centroid_coordinates(&evaluated.outputs[id][0], &mut coordinates);
    }
    if coordinates.is_empty() {
        return Err("VolumeCentroid found no closed meshes to measure.".into());
    }
    doc.end_gesture();
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        message: coordinates.join("\n"),
        selection: result.into_iter().collect(),
    })
}

fn append_centroid_coordinates(value: &Value, coordinates: &mut Vec<String>) {
    match value {
        Value::Vector(point) => coordinates.push(format!(
            "Volume centroid · ({}, {}, {})",
            point.x, point.y, point.z
        )),
        Value::List(items) => {
            for item in items {
                append_centroid_coordinates(item, coordinates);
            }
        }
        _ => {}
    }
}

fn bounding_box_report(
    doc: &mut Document,
    selected: &[NodeId],
    selection: &BTreeSet<NodeId>,
    plane: Option<Plane>,
    individual: bool,
) -> Result<CommandResult, String> {
    doc.evaluate();
    let values = selected
        .iter()
        .map(|id| {
            doc.last_eval
                .outputs
                .get(id)
                .and_then(|outputs| outputs.first())
                .ok_or("Selected geometry must evaluate before reporting bounds.")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let frame_name = if plane.is_some() { "CPlane" } else { "World" };
    let plane = plane.unwrap_or_else(Plane::world_xy);
    let measurements = if individual {
        values
            .into_iter()
            .map(|value| mantis_graph::bounds_in_plane([value], plane).map(|(bounds, _)| bounds))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        vec![mantis_graph::bounds_in_plane(values, plane)?.0]
    };
    let format_bounds = |bounds: mantis_kernel::BBox| {
        let size = bounds.max - bounds.min;
        let [x, y, z, min_x, min_y, min_z, max_x, max_y, max_z] = [
            size.x,
            size.y,
            size.z,
            bounds.min.x,
            bounds.min.y,
            bounds.min.z,
            bounds.max.x,
            bounds.max.y,
            bounds.max.z,
        ]
        .map(|value| if value == 0.0 { 0.0 } else { value });
        format!(
            "{x} × {y} × {z} · Min ({min_x}, {min_y}, {min_z}) · Max ({max_x}, {max_y}, {max_z})",
        )
    };
    let message =
        if individual && measurements.len() > 1 {
            let mut rows = vec![format!("{frame_name} bounding boxes")];
            rows.extend(measurements.into_iter().enumerate().map(|(index, bounds)| {
                format!("Object {} · {}", index + 1, format_bounds(bounds))
            }));
            rows.join("\n")
        } else {
            format!(
                "{frame_name} bounding box · {}",
                format_bounds(measurements[0])
            )
        };
    Ok(CommandResult {
        selection: selection.clone(),
        message,
    })
}

fn execute_bounding_box(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
    construction_plane: Option<Plane>,
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    let mut individual = false;
    let mut plane = None;
    let mut output = BoundingBoxOutput::Mesh;
    for option in args {
        match option.to_ascii_lowercase().as_str() {
            "box" | "meshes" | "output=meshes" => output = BoundingBoxOutput::Mesh,
            "curves" | "output=curves" => output = BoundingBoxOutput::Curves,
            "none" | "output=none" => output = BoundingBoxOutput::Report,
            "world" | "coordinatesystem=world" => plane = None,
            "cplane" | "coordinatesystem=cplane" => plane = Some(construction_plane.unwrap_or_else(Plane::world_xy)),
            "cumulative=yes" => individual = false,
            "cumulative=no" | "individual" => individual = true,
            _ => {
                return Err(
                    "Use BoundingBox Box, Output=Curves, or Output=None with optional World, CPlane, or Cumulative=No.".into(),
                )
            }
        }
    }
    let selected = ordered_selection(doc, selection);
    if selected.is_empty() {
        return Err("Select geometry to enclose with BoundingBox.".into());
    }
    if selected.len() > 256 {
        return Err("Select at most 256 nodes for one command.".into());
    }
    if output == BoundingBoxOutput::Report {
        return bounding_box_report(doc, &selected, selection, plane, individual);
    }
    let mut recipe = Recipe::default();
    let sources = if individual {
        selected
    } else {
        vec![recipe.merge(&selected)]
    };
    let frame = plane
        .filter(|plane| *plane != Plane::world_xy())
        .map(|plane| {
            recipe.frame(
                plane,
                [
                    "bounding plane origin",
                    "bounding plane X",
                    "bounding plane Y",
                ],
            )
        });
    let curve_output = (output == BoundingBoxOutput::Curves).then(|| {
        let toggle = recipe.add("bool_toggle");
        recipe.param(toggle, "value", ParamValue::Bool(true));
        recipe.param(
            toggle,
            "label",
            ParamValue::Text("Bounding face curves".into()),
        );
        toggle
    });
    let mut result = BTreeSet::new();
    for source in sources {
        let id = recipe.add("bounding_box_geometry");
        recipe.wire(source, id, 0);
        if let Some(frame) = frame {
            recipe.wire(frame, id, 1);
        }
        if let Some(toggle) = curve_output {
            recipe.wire(toggle, id, 2);
        }
        if let Some(layer) = layer {
            recipe.param(
                id,
                crate::viewport::layers::LAYER_MEMBERSHIP,
                ParamValue::Text(layer.to_hex()),
            );
        }
        result.insert(id);
    }
    recipe.layout(doc);
    recipe.evaluate(doc, "BoundingBox")?;
    doc.end_gesture();
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        message: format!("Created {} bounding object(s).", result.len()),
        selection: result,
    })
}

fn geometry_snapshot(value: &Value) -> Option<mantis_graph::geometry::GeometryData> {
    use mantis_graph::geometry::{GeometryData, GeometryRecord};

    if let Value::List(values) = value {
        let items = values
            .iter()
            .map(geometry_snapshot)
            .collect::<Option<Vec<_>>>()?;
        return Some(GeometryData::Collection { items });
    }
    GeometryRecord::from_value(value, String::new()).map(|record| record.geometry)
}

fn extract_original_captives(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
) -> Result<CommandResult, String> {
    use crate::viewport::layers::{membership, LAYER_MEMBERSHIP};
    use mantis_graph::geometry::GeometryRecord;

    if !args.is_empty() || selection.is_empty() {
        return Err(
            "Select CageEdit results or control points and enter ExtractOriginalCaptives.".into(),
        );
    }
    let cages = select_cage_links(&doc.graph, selection, false, &[])?.selection;
    let (linked_cages, sources): (BTreeSet<_>, BTreeSet<_>) = doc
        .graph
        .edges
        .iter()
        .filter(|edge| edge.to.1 == 0 && cages.contains(&edge.to.0))
        .map(|edge| (edge.to.0, edge.from))
        .unzip();
    if cages.is_empty() || linked_cages != cages {
        return Err("Each selected cage must have linked input geometry.".into());
    }

    doc.evaluate();
    let mut recipe = Recipe::default();
    for (source, port) in sources {
        let node = &doc.graph.nodes[&source];
        let geometry = doc
            .last_eval
            .outputs
            .get(&source)
            .and_then(|values| values.get(usize::from(port)))
            .and_then(geometry_snapshot)
            .ok_or("The original cage input did not produce extractable geometry.")?;
        let name = node.params.get("label").and_then(ParamValue::as_text);
        let record = GeometryRecord {
            name: name.unwrap_or("Original cage geometry").to_owned(),
            layer: String::new(),
            geometry,
            source: None,
        };
        let id = recipe.add("imported_geometry");
        recipe.param(id, "label", ParamValue::Text(record.name.clone()));
        recipe.param(id, "data", ParamValue::Text(record.to_json()?));
        recipe.param(id, "preserve_normals", ParamValue::Bool(true));
        if let Some(layer) = membership(&doc.graph, node) {
            recipe.param(id, LAYER_MEMBERSHIP, ParamValue::Text(layer.to_hex()));
        }
    }
    recipe.layout(doc);
    recipe.evaluate(doc, "ExtractOriginalCaptives")?;
    doc.end_gesture();
    doc.apply_ops(recipe.ops)?;
    let selection: BTreeSet<_> = recipe.added.into_iter().collect();
    Ok(CommandResult {
        message: format!("Extracted {} original cage input(s).", selection.len()),
        selection,
    })
}

fn release_from_cage(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    args: &[&str],
) -> Result<CommandResult, String> {
    use mantis_graph::geometry::GeometryRecord;

    if !args.is_empty() || selection.is_empty() {
        return Err("Select CageEdit results and enter ReleaseFromCage.".into());
    }
    for id in selection {
        if !doc.graph.nodes.get(id).is_some_and(is_cage_result) {
            return Err("ReleaseFromCage needs CageEdit results.".into());
        }
    }
    doc.evaluate();
    let mut recipe = Recipe::default();
    recipe
        .ops
        .extend(selection.iter().map(|&id| GraphOp::RemoveNode { id }));
    for &id in selection {
        let node = &doc.graph.nodes[&id];
        let value = doc
            .last_eval
            .outputs
            .get(&id)
            .and_then(|values| values.first())
            .ok_or("CageEdit must evaluate before it can be released.")?;
        let geometry =
            geometry_snapshot(value).ok_or("CageEdit did not produce releasable geometry.")?;
        let record = GeometryRecord {
            name: node
                .params
                .get("label")
                .and_then(ParamValue::as_text)
                .unwrap_or("Released cage geometry")
                .to_owned(),
            layer: String::new(),
            geometry,
            source: None,
        };
        recipe.ops.push(GraphOp::AddNode {
            id,
            type_name: "imported_geometry".into(),
            pos: node.pos,
        });
        recipe.added.push(id);
        for (key, value) in &node.params {
            if key != "data" && key != "preserve_normals" {
                recipe.param(id, key, value.clone());
            }
        }
        recipe.param(id, "data", ParamValue::Text(record.to_json()?));
        recipe.param(id, "preserve_normals", ParamValue::Bool(true));
    }
    recipe.ops.extend(
        doc.graph
            .edges
            .iter()
            .filter(|edge| selection.contains(&edge.from.0) && !selection.contains(&edge.to.0))
            .map(|edge| GraphOp::Connect {
                from: edge.from,
                to: edge.to,
            }),
    );
    recipe.evaluate(doc, "ReleaseFromCage")?;
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: selection.clone(),
        message: format!("Released {} cage result(s).", selection.len()),
    })
}

fn execute_with_context(
    doc: &mut Document,
    selection: &BTreeSet<NodeId>,
    input: &str,
    target: Option<NodeId>,
    second_rail: Option<NodeId>,
    planes: CommandPlanes,
    layer: Option<NodeId>,
) -> Result<CommandResult, String> {
    let construction_plane = planes.construction;
    if !doc.editable() {
        return Err("History is read-only; return to the latest block first.".into());
    }
    let selection = &*crate::viewport::object_locks::unlocked_selection(&doc.graph, selection);
    let (spec, mut args) = parse(input)?;
    if spec.name == "Dot" {
        return execute_annotation_dot(doc, input, layer);
    }
    if spec.name == "Leader" {
        return execute_leader(doc, input, layer);
    }
    if matches!(spec.name, "Text" | "TextObject") {
        let (output, height, origin, text) = parse_planar_text(input, spec.name)?;
        let origin = origin.ok_or("Enter the text origin or place it in the viewport.")?;
        return place_text(
            doc,
            height,
            origin,
            text,
            construction_plane.unwrap_or_else(mantis_kernel::Plane::world_xy),
            layer,
            output,
        );
    }
    let annotation_kind = match spec.name {
        "SetDotText" => Some(AnnotationTextKind::Dot),
        "SetLeaderText" => Some(AnnotationTextKind::Leader),
        "SetText" => Some(AnnotationTextKind::Planar),
        _ => None,
    };
    if let Some(kind) = annotation_kind {
        return execute_annotation_text(doc, selection, input, kind);
    }
    if let Some(measurement) = MeasurementDimension::for_command(spec.name) {
        if let Some(points) = measurement_leader_arguments(&args) {
            let (source, label) = measurement_source(doc, selection, measurement)?;
            return place_measurement_leader(doc, source, &label, points, layer, measurement);
        }
        let (height, origin) = parse_measurement_dimension(&args, measurement)?;
        let origin = origin.ok_or_else(|| {
            format!(
                "Enter the X, Y and Z coordinates of the {} label.",
                measurement.noun()
            )
        })?;
        let (source, _) = measurement_source(doc, selection, measurement)?;
        let plane = construction_plane.unwrap_or_else(Plane::world_xy);
        return place_measurement_dimension(doc, source, height, origin, plane, layer, measurement);
    }
    if matches!(spec.name, "DimRadius" | "DimDiameter") {
        return execute_radial_dimension(doc, selection, &args, spec.name == "DimDiameter", layer);
    }
    if matches!(spec.name, "Dim" | "DimAligned" | "DimRotated") {
        return execute_linear_dimension(doc, spec.name, &args, construction_plane, layer);
    }
    if spec.name == "DimOrdinate" {
        return execute_ordinate_dimension(doc, &args, construction_plane, layer);
    }
    if spec.name == "DimAngle" {
        return execute_angular_dimension(doc, selection, &args, layer);
    }
    if spec.name == "RevCloud" {
        if let Some(args) = revision_cloud_points_arguments(&args) {
            let (style, points) = parse_revision_cloud_points(args)?;
            return place_revision_cloud_points(
                doc,
                &points,
                style,
                construction_plane.unwrap_or_else(Plane::world_xy),
                layer,
            );
        }
        return execute_revision_cloud(doc, selection, &args, construction_plane, layer);
    }
    if spec.name == "Hatch" {
        return execute_hatch(doc, selection, &args, construction_plane, layer);
    }
    if spec.name == "Make2D" {
        return execute_make_2d(doc, selection, &args, planes, layer);
    }
    if matches!(spec.name, "Block" | "Insert") {
        return execute_named_block(doc, selection, spec.name, &args, layer);
    }
    if spec.name == "ReleaseFromCage" {
        return release_from_cage(doc, selection, &args);
    }
    if spec.name == "ExtractOriginalCaptives" {
        return extract_original_captives(doc, selection, &args);
    }
    if spec.name == "ClippingPlane" {
        return clipping::create(doc, &args, construction_plane, layer);
    }
    if matches!(spec.name, "EnableClippingPlane" | "DisableClippingPlane") {
        return clipping::set_enabled(doc, selection, &args, spec.name == "EnableClippingPlane");
    }
    if spec.name == "Cage" {
        return create_cage(doc, selection, &args);
    }
    if spec.name == "VolumeCentroid" {
        return execute_volume_centroid(doc, selection, &args, layer);
    }
    if spec.name == "BoundingBox" && !args.is_empty() {
        return execute_bounding_box(doc, selection, &args, construction_plane, layer);
    }
    if spec.name == "CageEdit"
        && args
            .first()
            .is_some_and(|arg| arg.eq_ignore_ascii_case("point"))
    {
        return move_cage_point(doc, selection, &args);
    }
    if spec.name == "ReplaceBlock" {
        return replace_block::execute(doc, selection, &args);
    }
    if spec.name == "CreateUniqueBlock" {
        return create_unique_block::execute(doc, selection, &args);
    }
    if spec.name == "ExplodeBlock"
        || (spec.name == "Explode"
            && args.is_empty()
            && !selection.is_empty()
            && selection.iter().all(|id| {
                doc.graph
                    .nodes
                    .get(id)
                    .is_some_and(|node| node.type_name == "block_instance")
            }))
    {
        return explode_block::execute(doc, selection, &args, None);
    }
    let unweld_normals = if spec.name == "Unweld" && args.len() == 2 {
        let option = args.pop().unwrap().to_ascii_lowercase();
        Some(match option.as_str() {
            "modifynormals=yes" => true,
            "modifynormals=no" => false,
            _ => {
                return Err(
                    "Use Unweld with an angle and optional ModifyNormals=Yes or =No.".into(),
                )
            }
        })
    } else {
        None
    };
    let mut smooth_axes = None;
    let mut smooth_boundary = None;
    if spec.name == "Smooth" {
        let mut numeric = Vec::with_capacity(2);
        for argument in args {
            match argument.split_once('=') {
                Some((key, value)) if key.eq_ignore_ascii_case("Axes") && smooth_axes.is_none() => {
                    let lower = value.to_ascii_lowercase();
                    if lower.is_empty()
                        || !lower.bytes().all(|axis| matches!(axis, b'x' | b'y' | b'z'))
                    {
                        return Err("Smooth Axes must contain one or more of X, Y, and Z.".into());
                    }
                    smooth_axes =
                        Some(['x', 'y', 'z'].map(
                            |axis| {
                                if lower.contains(axis) {
                                    1.0
                                } else {
                                    0.0
                                }
                            },
                        ));
                }
                Some((key, value))
                    if key.eq_ignore_ascii_case("FixBoundaries") && smooth_boundary.is_none() =>
                {
                    smooth_boundary = Some(match value.to_ascii_lowercase().as_str() {
                        "yes" => true,
                        "no" => false,
                        _ => return Err("Use FixBoundaries=Yes or FixBoundaries=No.".into()),
                    });
                }
                Some((key, _)) => return Err(format!("Unknown or repeated option {key}.")),
                None => numeric.push(argument),
            }
        }
        args = numeric;
    }
    let mut reduce_percent = false;
    let mut reduce_planar = false;
    if spec.name == "ReduceMesh" {
        if args.len() == 2 {
            let setting = args.pop().unwrap();
            if setting.eq_ignore_ascii_case("PlanarOnly=Yes") {
                reduce_planar = true;
            } else if !setting.eq_ignore_ascii_case("PlanarOnly=No") {
                return Err("Use PlanarOnly=Yes or PlanarOnly=No.".into());
            }
        }
        if let Some(amount) = args.first().and_then(|value| value.strip_suffix('%')) {
            args[0] = amount;
            reduce_percent = true;
        }
    }
    let extracting_nonmanifold = spec.name == "ExtractNonManifoldMeshEdges";
    let (minimum_faces, hanging_only) = if extracting_nonmanifold {
        let options = nonmanifold_face_options(&args)?;
        args.clear();
        options
    } else {
        (None, None)
    };
    let curve_boolean = spec.name == "CurveBoolean";
    let mut curve_boolean_mode = 0;
    let keep_input_visible = matches!(
        spec.name,
        "Rotate3D"
            | "Twist"
            | "Taper"
            | "Bend"
            | "Flow"
            | "Shear"
            | "Stretch"
            | "CageEdit"
            | "OrientOnCrv"
            | "OrientOnSrf"
            | "Mirror"
            | "Scale"
            | "SetPt"
            | "SetControlPoint"
            | "ReducePolyline"
            | "InsertKnot"
            | "RemoveKnot"
            | "RemoveMultiKnot"
            | "FitCrv"
    ) && args
        .last()
        .is_some_and(|value| value.eq_ignore_ascii_case("copy"));
    if keep_input_visible {
        args.pop();
    }
    let cage_rigid = spec.name == "CageEdit"
        && args
            .last()
            .is_some_and(|value| value.eq_ignore_ascii_case("rigid"));
    if cage_rigid {
        args.pop();
    }
    let cage_falloff = match args.as_slice() {
        [.., option, distance]
            if spec.name == "CageEdit" && option.eq_ignore_ascii_case("local") =>
        {
            let distance = distance
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite() && *value > 0.0)
                .ok_or("CageEdit Local needs a finite, positive falloff distance.")?;
            args.truncate(args.len() - 2);
            Some(distance)
        }
        _ => None,
    };
    let reuse_cage = spec.name == "CageEdit"
        && matches!(args.as_slice(), [option] if option.eq_ignore_ascii_case("reuse"));
    if reuse_cage {
        args.clear();
    }
    let directional_scale = matches!(spec.name, "Scale1D" | "Scale2D");
    let scale_in_plane = directional_scale
        && args
            .last()
            .is_some_and(|argument| argument.eq_ignore_ascii_case("cplane"));
    if scale_in_plane {
        args.pop();
    }
    let mirror_by_points = spec.name == "Mirror"
        && args
            .first()
            .is_some_and(|value| value.eq_ignore_ascii_case("3point"));
    let mut remove_fully_multiple = false;
    if spec.name == "RemoveMultiKnot" {
        match args.last().map(|arg| arg.to_ascii_lowercase()).as_deref() {
            Some("full" | "removefullymultipleknots=yes") => {
                remove_fully_multiple = true;
                args.pop();
            }
            Some("removefullymultipleknots=no") => {
                args.pop();
            }
            _ => {}
        }
    }
    let arity = |allowed: &[usize]| -> Result<(), String> {
        if allowed.contains(&args.len()) {
            Ok(())
        } else {
            Err(format!("Usage: {} — {}", spec.example, spec.help))
        }
    };
    let curve_option = match spec.name {
        "Offset" => {
            arity(&[1, 2, 3])?;
            let text = args.get(1).copied().unwrap_or("sharp");
            ["sharp", "round", "chamfer", "smooth", "open"]
                .iter()
                .position(|style| style.eq_ignore_ascii_case(text))
                .ok_or("Offset corner must be sharp, round, chamfer, smooth, or open.")?
        }
        "Extend" => {
            arity(&[1, 2])?;
            let text = args.get(1).copied().unwrap_or("end");
            ["end", "start", "both"]
                .iter()
                .position(|side| side.eq_ignore_ascii_case(text))
                .ok_or("Extend side must be end, start, or both.")?
        }
        _ => 0,
    };
    let mut section_normal = [0.0, 0.0, 1.0];
    if matches!(spec.name, "Section" | "Contour") {
        arity(&[1, 2])?;
        section_normal = match args.get(1).unwrap_or(&"z").to_ascii_lowercase().as_str() {
            "x" => [1.0, 0.0, 0.0],
            "y" => [0.0, 1.0, 0.0],
            "z" => [0.0, 0.0, 1.0],
            _ => return Err("Section and Contour axis must be x, y, or z.".into()),
        };
    }
    let mut scale_axes = [true, false, false];
    if directional_scale {
        arity(&[1, 2, 4, 5])?;
        let axis = [2, 5]
            .contains(&args.len())
            .then(|| args[1].to_ascii_lowercase());
        scale_axes = match (spec.name, axis.as_deref()) {
            ("Scale1D", None | Some("x")) => [true, false, false],
            ("Scale1D", Some("y")) => [false, true, false],
            ("Scale1D", Some("z")) => [false, false, true],
            ("Scale2D", None | Some("xy")) => [true, true, false],
            ("Scale2D", Some("xz")) => [true, false, true],
            ("Scale2D", Some("yz")) => [false, true, true],
            _ => return Err(format!("Usage: {} — {}", spec.example, spec.help)),
        };
    }
    let mut set_point_options = None;
    let mut orient_mode = None;
    let mut orient_copy = false;
    let closed_polyline = spec.name == "Polyline"
        && args
            .first()
            .is_some_and(|argument| argument.eq_ignore_ascii_case("closed"));
    let match_options =
        if spec.name == "Match" {
            arity(&[0, 1, 2, 3])?;
            args.iter()
                .enumerate()
                .map(|(i, option)| {
                    let option = option.to_ascii_lowercase();
                    if i == 0 {
                        match option.as_str() {
                            "position" | "g0" => Ok(0.0),
                            "tangent" | "tangency" | "g1" => Ok(1.0),
                            "curvature" | "g2" => Ok(2.0),
                            _ => Err("Match continuity must be position, tangent, or curvature."
                                .to_owned()),
                        }
                    } else {
                        match option.as_str() {
                            "closest" | "auto" => Ok(0.0),
                            "start" => Ok(1.0),
                            "end" => Ok(2.0),
                            _ => Err("Match endpoints must be closest, start, or end.".to_owned()),
                        }
                    }
                })
                .collect::<Result<Vec<_>, _>>()?
        } else {
            Vec::new()
        };
    let curve_array_options = if spec.name == "ArrayCrv" {
        Some(parse_curve_array(&args)?)
    } else {
        None
    };
    let mut guide_perpendicular = false;
    let mut guide_flip = false;
    let mut guide_rotation = None;
    let mut surface_scale = None;
    let mut surface_smooth = false;
    let mut stretch_rigid = false;
    let mut stretch_length = false;
    let mut shear_rigid = false;
    let mut shear_world = false;
    let mut flow_stretch = false;
    let mut flow_rigid = false;
    let mut interpolation_degree = None;
    let mut interpolation_spacing = None;
    let mut interpolation_closed = false;
    let mut alignment_options = None;
    let mut distribution_options = None;
    let numeric_args = match spec.name {
        "Match" | "ArrayCrv" => &[],
        "OrientOnCrv" | "OrientOnSrf" => {
            let curve_guide = spec.name == "OrientOnCrv";
            let coordinate_count = if curve_guide { 4 } else { 6 };
            if args.len() < coordinate_count {
                return Err(format!("Use {}. {}", spec.example, spec.help));
            }
            let mut options = &args[coordinate_count..];
            while let Some((option, rest)) = options.split_first() {
                options = match option.to_ascii_lowercase().as_str() {
                    "perpendicular" if curve_guide && !guide_perpendicular => {
                        guide_perpendicular = true;
                        rest
                    }
                    "flip" if !guide_flip => {
                        guide_flip = true;
                        rest
                    }
                    "rotate" if guide_rotation.is_none() => {
                        let (degrees, rest) = rest.split_first().ok_or("Rotate needs degrees.")?;
                        let degrees = degrees
                            .parse::<f64>()
                            .ok()
                            .filter(|value| value.is_finite())
                            .ok_or("Rotation must be finite.")?;
                        guide_rotation = Some(degrees.to_radians());
                        rest
                    }
                    "smooth" if !curve_guide && !surface_smooth => {
                        surface_smooth = true;
                        rest
                    }
                    "scale" if !curve_guide && surface_scale.is_none() => {
                        let (factor, rest) = rest.split_first().ok_or("Scale needs a factor.")?;
                        let factor = factor
                            .parse::<f64>()
                            .ok()
                            .filter(|value| value.is_finite() && *value > 0.0)
                            .ok_or("Scale must be finite and positive.")?;
                        surface_scale = Some(factor);
                        rest
                    }
                    _ => return Err(format!("Use {}. {}", spec.example, spec.help)),
                };
            }
            &args[..coordinate_count]
        }
        "Stretch" => {
            arity(&[7, 8, 9])?;
            for option in &args[7..] {
                match option.to_ascii_lowercase().as_str() {
                    "rigid" if !stretch_rigid => stretch_rigid = true,
                    "length" if !stretch_length => stretch_length = true,
                    _ => {
                        return Err(
                            "Use Stretch with optional Length, Rigid, and a final Copy.".into()
                        )
                    }
                }
            }
            &args[..7]
        }
        "Shear" => {
            arity(&[7, 8, 9])?;
            for option in &args[7..] {
                match option.to_ascii_lowercase().as_str() {
                    "rigid" if !shear_rigid => shear_rigid = true,
                    "world" if !shear_world => shear_world = true,
                    _ => {
                        return Err("Use Shear with optional Rigid, World, and a final Copy.".into())
                    }
                }
            }
            &args[..7]
        }
        "Flow" => {
            for option in &args {
                match option.to_ascii_lowercase().as_str() {
                    "stretch" if !flow_stretch => flow_stretch = true,
                    "rigid" if !flow_rigid => flow_rigid = true,
                    _ => {
                        return Err(
                            "Use Flow with optional Stretch, Rigid, and a final Copy.".into()
                        )
                    }
                }
            }
            &[]
        }
        "Align" => {
            let (mode, reference) = args
                .split_first()
                .ok_or("Supply an alignment mode, such as Align Left.")?;
            let mode = align::Alignment::parse(mode)?;
            let (reference, local) = layout_frame(reference);
            if !matches!(reference.len(), 0 | 3) {
                return Err("Supply either no reference or a world XYZ point for Align.".into());
            }
            alignment_options = Some((mode, local));
            reference
        }
        "Distribute" => {
            let (axis, spacing) = args
                .split_first()
                .ok_or("Supply a distribution axis, such as Distribute XAxis Gap.")?;
            let (spacing, local) = layout_frame(spacing);
            let (mode, distance) = match spacing.split_first() {
                Some((mode, rest))
                    if mode.eq_ignore_ascii_case("gap") || mode.eq_ignore_ascii_case("center") =>
                {
                    (Some(*mode), rest)
                }
                _ => (None, spacing),
            };
            let distance =
                match distance {
                    [value] if value.eq_ignore_ascii_case("automatic") => &[],
                    [] | [_] => distance,
                    _ => return Err(
                        "Use Distribute with an axis, Gap or Center, and one optional distance."
                            .into(),
                    ),
                };
            distribution_options = Some((align::Distribution::parse(axis, mode)?, local));
            distance
        }
        "InterpCrv" => {
            let mut remaining = args.as_slice();
            while let Some((option, rest)) = remaining.split_first() {
                remaining = match option.to_ascii_lowercase().as_str() {
                    "closed" | "close" if !interpolation_closed => {
                        interpolation_closed = true;
                        rest
                    }
                    "degree" if interpolation_degree.is_none() => {
                        let (value, rest) =
                            rest.split_first().ok_or("Supply an InterpCrv degree.")?;
                        interpolation_degree = Some(
                            value
                                .parse::<u8>()
                                .ok()
                                .filter(|degree| (1..=11).contains(degree))
                                .ok_or("InterpCrv degree must be a whole number from 1 to 11.")?,
                        );
                        rest
                    }
                    "knots" if interpolation_spacing.is_none() => {
                        let (value, rest) = rest
                            .split_first()
                            .ok_or("Supply an InterpCrv knot spacing.")?;
                        interpolation_spacing =
                            Some(match value.to_ascii_lowercase().as_str() {
                                "uniform" => 0.0,
                                "chord" => 1.0,
                                "sqrtchrd" => 2.0,
                                _ => return Err(
                                    "InterpCrv knot spacing must be uniform, chord, or sqrtchrd."
                                        .into(),
                                ),
                            });
                        rest
                    }
                    _ => break,
                };
            }
            remaining
        }

        "Orient" | "Orient3Pt" => {
            let coordinate_count = if spec.name == "Orient" { 12 } else { 18 };
            arity(&[coordinate_count, coordinate_count + 1, coordinate_count + 2])?;
            for option in &args[coordinate_count..] {
                match option.to_ascii_lowercase().as_str() {
                    "copy" if !orient_copy => orient_copy = true,
                    "none" if orient_mode.is_none() => orient_mode = Some(0.0),
                    "1d" if spec.name == "Orient" && orient_mode.is_none() => {
                        orient_mode = Some(1.0)
                    }
                    "3d" if orient_mode.is_none() => orient_mode = Some(3.0),
                    _ => return Err(format!("Usage: {} — {}", spec.example, spec.help)),
                }
            }
            &args[..coordinate_count]
        }
        "ExtractWireframe" => {
            arity(&[0, 1])?;
            if args
                .first()
                .is_some_and(|arg| !arg.eq_ignore_ascii_case("all"))
            {
                return Err(format!("Usage: {} — {}", spec.example, spec.help));
            }
            &[]
        }
        "CurveBoolean" => {
            if let Some((mode, rest)) = args.split_first() {
                curve_boolean_mode = match mode.to_ascii_lowercase().as_str() {
                    "union" => 0,
                    "intersection" => 1,
                    "difference" => 2,
                    "pick" => 3,
                    _ => {
                        return Err(
                            "Use CurveBoolean Union, Intersection, Difference, or Pick x y z."
                                .into(),
                        )
                    }
                };
                let coordinates = if curve_boolean_mode == 3 { 3 } else { 0 };
                if !(coordinates..=coordinates + 1).contains(&rest.len()) {
                    return Err("Supply XYZ for Pick and an optional final segment count.".into());
                }
                rest
            } else {
                &[]
            }
        }
        "SetPt" => {
            let Some((axis, coordinates)) = args.split_first() else {
                return Err("Use SetPt with axes followed by their coordinates.".into());
            };
            let mask = crate::viewport::CoordinateAxes::parse(axis)
                .ok_or("SetPt axes must be x, y, z, xy, xz, yz, or xyz.")?
                .mask();
            let (coordinates, local) = match coordinates.split_last() {
                Some((mode, rest)) if mode.eq_ignore_ascii_case("cplane") => (rest, true),
                Some((mode, rest)) if mode.eq_ignore_ascii_case("world") => (rest, false),
                _ => (coordinates, false),
            };
            if coordinates.len() != mask.iter().filter(|&&set| set).count() {
                return Err("SetPt needs one coordinate for each specified axis.".into());
            }
            set_point_options = Some((mask, local));
            coordinates
        }
        "Mirror" if mirror_by_points => {
            arity(&[10])?;
            &args[1..]
        }
        "Polyline" if closed_polyline => &args[1..],
        _ => args.as_slice(),
    };
    let polygon_mode = if spec.name == "Polygon" {
        arity(&[2, 3, 5, 6])?;
        if [3, 6].contains(&args.len()) {
            let text = args[2];
            if text.eq_ignore_ascii_case("inscribed") {
                Some(false)
            } else if text.eq_ignore_ascii_case("circumscribed") {
                Some(true)
            } else {
                return Err("Polygon mode must be inscribed or circumscribed.".into());
            }
        } else {
            None
        }
    } else {
        None
    };
    let nums = if matches!(spec.name, "Mirror" | "ProjectToCPlane") && !mirror_by_points {
        arity(&[0, 1])?;
        if args.first().is_some_and(|v| {
            let v = v.to_ascii_lowercase();
            !(["xy", "xz", "yz"].contains(&v.as_str())
                || spec.name == "ProjectToCPlane" && v == "active"
                || spec.name == "Mirror" && ["xaxis", "yaxis", "zaxis"].contains(&v.as_str()))
        }) {
            if spec.name == "ProjectToCPlane" {
                return Err("Use ProjectToCPlane with active, xy, xz, or yz.".into());
            }
            return Err("Use Mirror with xy, xz, yz, XAxis, YAxis, ZAxis, or 3Point.".into());
        }
        Vec::new()
    } else {
        numeric_args
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                !matches!(spec.name, "Offset" | "Extend" | "Section" | "Contour") || *index != 1
            })
            .filter(|(index, _)| !directional_scale || ![2, 5].contains(&args.len()) || *index != 1)
            .filter(|(index, _)| polygon_mode.is_none() || *index != 2)
            .map(|(_, v)| {
                v.parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite() && n.abs() <= 1.0e9)
                    .ok_or_else(|| format!("'{v}' is not a finite number within ±1,000,000,000."))
            })
            .collect::<Result<Vec<_>, _>>()?
    };
    let point_grid = matches!(spec.name, "SrfControlPtGrid" | "SrfPtGrid");
    if point_grid {
        let [nu, nv, du, dv, coordinates @ ..] = nums.as_slice() else {
            return Err("Enter U and V point counts, followed by U and V degrees.".into());
        };
        if [nu, nv]
            .into_iter()
            .any(|n| !(2.0..=100.0).contains(n) || n.fract() != 0.0)
            || [du, dv]
                .into_iter()
                .zip([nu, nv])
                .any(|(d, n)| !(1.0..=11.0).contains(d) || d.fract() != 0.0 || d >= n)
        {
            return Err("Use whole point counts from 2 to 100 and degrees from 1 to 11 below their point counts.".into());
        }
        let point_count = (*nu * *nv) as usize;
        if !coordinates.is_empty() && (coordinates.len() != 3 * point_count || point_count > 256) {
            return Err(
                "Enter exactly one XYZ triple per grid point, with at most 256 typed points."
                    .into(),
            );
        }
    }
    match spec.name {
        "Point" | "Box" | "Arc" | "Move" | "Copy" | "Series" | "Range" => arity(&[3])?,
        "SetControlPoint" => arity(&[4])?,
        "Line" => arity(&[6])?,
        "Circle3Pt" | "Arc3Pt" => arity(&[9])?,
        "Distance" => arity(&[0, 6])?,
        "Angle" => arity(&[12])?,
        "Radius" => arity(&[0, 1])?,
        "Offset" | "Extend" | "Section" | "Contour" | "Scale1D" | "Scale2D" | "SetPt" => {}
        "ScaleNU" => arity(&[3, 6])?,
        "Rotate3D" | "Twist" => arity(&[7])?,
        "Shear" | "Stretch" | "OrientOnCrv" | "OrientOnSrf" => {}
        "CageEdit" => {
            arity(&[0, 4])?;
            if nums
                .first()
                .is_some_and(|corner| !(1.0..=8.0).contains(corner) || corner.fract() != 0.0)
            {
                return Err("CageEdit corner must be a whole number from 1 to 8.".into());
            }
        }
        "Taper" => arity(&[8])?,
        "Bend" => arity(&[10])?,
        "SubCrv" => arity(&[2])?,
        "Rebuild" => arity(&[2, 3])?,
        "FitCrv" => arity(&[1, 2])?,
        "MeshTrimPlane" => arity(&[6, 7])?,
        "MeshSplitPlane" => arity(&[6])?,
        "MeshBooleanSplit" => arity(&[0, 1])?,
        "Circle" => arity(&[1, 4, 7])?,
        "Ellipse" => arity(&[2, 5])?,
        "Polygon" => {}
        "Sphere" | "Pipe" | "Rotate" | "Divide" | "EvaluateCurve" => arity(&[1])?,
        "Scale" => arity(&[1, 4])?,
        "Rectangle" | "Cylinder" | "Cone" | "Torus" => arity(&[2])?,
        "ExtrudeCrv" => arity(&[1, 3])?,
        "Revolve"
        | "BlendCurve"
        | "Join"
        | "JoinCopy"
        | "CloseCrv"
        | "SplitDisjointMesh"
        | "SplitCurve"
        | "Split"
        | "Intersect"
        | "ExtractDuplicateMeshFaces" => arity(&[0, 1])?,
        "Trim" => arity(&[1, 2])?,
        "Sweep1" | "Sweep2" | "EdgeSrf" => arity(&[0, 1, 2])?,
        "SrfPt" => arity(&[0, 9, 12])?,
        "SrfControlPtGrid" | "SrfPtGrid" => {}
        "Project" => arity(&[0, 3, 4])?,
        "Pull" => arity(&[0, 1])?,
        "UnifyMeshNormals" => arity(&[0, 1])?,
        "Weld" => arity(&[1, 2])?,
        "Unweld" | "ReduceMesh" => arity(&[1])?,
        "Smooth" => arity(&[0, 1, 2])?,
        "ReducePolyline" | "InsertKnot" => arity(&[1])?,
        "RemoveKnot" => arity(&[1, 2])?,
        "RemoveMultiKnot" => arity(&[0, 1])?,
        "OffsetMesh" => arity(&[1, 2, 3])?,
        "PlanarSrf" => arity(&[0, 1])?,
        "Cap" | "FillMeshHoles" => arity(&[0, 1])?,
        "FillMeshHole" => arity(&[0, 3, 4])?,
        "Fillet" => arity(&[1, 2])?,
        "FilletCorners" => arity(&[1])?,
        "Chamfer" => arity(&[1, 2, 3])?,
        "CurvatureComb" => arity(&[0, 1, 2])?,
        "CurveContinuity" => arity(&[0, 3])?,
        "ArrayLinear" | "Random" => arity(&[4])?,
        "ArrayPolar" => arity(&[1, 2])?,
        "Polyline" | "Curve" | "InterpCrv"
            if nums.len() >= 6 && nums.len() % 3 == 0 && nums.len() <= 300 => {}
        "Polyline" | "Curve" | "InterpCrv" => {
            return Err("Supply 2 to 100 points as x y z triples.".into())
        }
        "Mirror" | "ProjectToCPlane" | "Orient" | "Orient3Pt" | "ExtractWireframe" | "Match"
        | "CurveBoolean" | "ArrayCrv" | "Align" | "Distribute" | "Flow" => {}
        _ => arity(&[0])?,
    }
    if closed_polyline && nums.len() < 9 {
        return Err("A closed polyline needs at least three points.".into());
    }
    let spatial_plane = if spec.name == "Rotate3D" || mirror_by_points {
        use mantis_kernel::{Plane, Vec3};
        let origin = Vec3::new(nums[0], nums[1], nums[2]);
        let second = Vec3::new(nums[3], nums[4], nums[5]);
        if mirror_by_points {
            let third = Vec3::new(nums[6], nums[7], nums[8]);
            Some(
                Plane::from_points(origin, second, third)
                    .ok_or("Mirror 3Point needs three noncollinear points.")?,
            )
        } else {
            let axis = (second - origin).normalized();
            if axis == Vec3::ZERO {
                return Err("Rotate3D needs two distinct rotation axis points.".into());
            }
            Some(Plane::from_normal(origin, axis))
        }
    } else {
        None
    };
    if spec.name == "Circle" {
        if nums[0] <= 0.0 {
            return Err("Circle radius must be greater than zero.".into());
        }
        if nums.len() == 7 && nums[4..].iter().map(|value| value * value).sum::<f64>() < 1e-18 {
            return Err("Circle normal must be nonzero.".into());
        }
    }
    let count = match spec.name {
        "Divide" | "ArrayLinear" | "ArrayPolar" => Some(nums[0]),
        "Series" | "Range" | "Random" => Some(nums[2]),
        _ => None,
    };
    if let Some(n) = count {
        let maximum = if ["ArrayLinear", "ArrayPolar"].contains(&spec.name) {
            4096.0
        } else {
            10000.0
        };
        if !(1.0..=maximum).contains(&n) || n.fract() != 0.0 {
            return Err(format!("Count must be a whole number from 1 to {maximum}."));
        }
    }
    if spec.name == "Random" && nums[3].fract() != 0.0 {
        return Err("Seed must be a whole number.".into());
    }
    if spec.name == "EvaluateCurve" && !(0.0..=1.0).contains(&nums[0]) {
        return Err("Curve parameter must be from 0 to 1.".into());
    }
    if spec.name == "CurvatureComb" {
        if nums
            .first()
            .is_some_and(|n| !(2.0..=2048.0).contains(n) || n.fract() != 0.0)
        {
            return Err("Comb samples must be a whole number from 2 to 2048.".into());
        }
        if nums.get(1).is_some_and(|n| *n < 0.0) {
            return Err("Comb scale must be nonnegative.".into());
        }
    }
    if spec.name == "CurveContinuity"
        && (nums.iter().any(|n| *n < 0.0) || nums.get(1).is_some_and(|n| *n > 180.0))
    {
        return Err(
            "Continuity tolerances must be nonnegative; angle must be at most 180 degrees.".into(),
        );
    }
    if spec.name == "BlendCurve" && nums.first().is_some_and(|n| *n <= 0.0 || *n > 10.0) {
        return Err("Blend tension must be greater than 0 and at most 10.".into());
    }
    if [
        "Rectangle",
        "Box",
        "Cylinder",
        "Cone",
        "Torus",
        "Sphere",
        "Pipe",
    ]
    .contains(&spec.name)
        && nums.iter().any(|v| *v <= 0.0)
    {
        return Err("Dimensions and radii must be greater than zero.".into());
    }
    if spec.name == "Scale" && nums[0] == 0.0 {
        return Err("Scale factor must be nonzero.".into());
    }
    if spec.name == "OffsetMesh" && nums.get(1).is_some_and(|flag| *flag != 0.0 && *flag != 1.0) {
        return Err("OffsetMesh solid flag must be 0 or 1.".into());
    }
    if spec.name == "Rebuild" && nums.get(2).is_some_and(|flag| *flag != 0.0 && *flag != 1.0) {
        return Err("Rebuild end tangents flag must be 0 or 1.".into());
    }
    if spec.name == "Revolve"
        && nums
            .first()
            .is_some_and(|angle| angle.to_radians().abs() < 1.0e-9)
    {
        return Err("Revolve sweep must be nonzero.".into());
    }
    let creation = [
        "Point",
        "Line",
        "Angle",
        "Polyline",
        "Curve",
        "InterpCrv",
        "Circle",
        "Ellipse",
        "Polygon",
        "Arc",
        "Arc3Pt",
        "Circle3Pt",
        "Rectangle",
        "Box",
        "Sphere",
        "Cylinder",
        "Cone",
        "Torus",
        "Series",
        "Range",
        "Random",
    ]
    .contains(&spec.name)
        || (matches!(spec.name, "Distance" | "SrfPt") && !nums.is_empty())
        || (point_grid && nums.len() > 4);
    let mut selected = ordered_selection(doc, selection);
    if !creation {
        if selected.is_empty() {
            return Err(format!(
                "Select geometry nodes in the graph before {}.",
                spec.name
            ));
        }
        if selection.len() != selected.len() {
            return Err("Selection contains a removed node; select geometry again.".into());
        }
        if selected.len() > 256 {
            return Err("Select at most 256 nodes for one command.".into());
        }
    }
    let cage_reference = if reuse_cage {
        let (references, captives): (Vec<_>, Vec<_>) = selected
            .into_iter()
            .partition(|id| cage_input_offset(&doc.graph.nodes[id]).is_some());
        match references.as_slice() {
                [reference] if !captives.is_empty() => {
                    selected = captives;
                    Some(*reference)
                }
                _ => return Err(
                    "Select one cage or CageEdit result and at least one new object for CageEdit Reuse."
                        .into(),
                ),
            }
    } else {
        None
    };
    if spec.name == "CloseCrv" {
        doc.evaluate();
        selected.retain(|id| {
            !matches!(
                doc.last_eval.outputs.get(id).and_then(|ports| ports.first()),
                Some(Value::Curve(curve)) if curve.is_closed()
            )
        });
        if selected.is_empty() {
            return Err("Select at least one open curve for CloseCrv.".into());
        }
    }
    let layout_plane = |local| {
        let world = mantis_kernel::Plane::world_xy();
        if local {
            construction_plane.unwrap_or(world)
        } else {
            world
        }
    };
    let layout_motions = if let Some((mode, local)) = alignment_options {
        let reference = if let [x, y, z] = nums.as_slice() {
            Some(mantis_kernel::Vec3::new(*x, *y, *z))
        } else {
            None
        };
        mode.motions(doc, &selected, layout_plane(local), reference)?
    } else if let Some((mode, local)) = distribution_options {
        mode.motions(doc, &selected, layout_plane(local), nums.first().copied())?
    } else {
        BTreeMap::new()
    };
    let curve_boolean_segments = if curve_boolean {
        if !(2..=32).contains(&selected.len()) {
            return Err("Select two to 32 closed coplanar curve nodes.".into());
        }
        if curve_boolean_mode == 2 {
            let index = selected
                .iter()
                .position(|&node| Some(node) == target)
                .unwrap_or(0);
            let subject = selected.remove(index);
            doc.evaluate();
            if !matches!(
                doc.last_eval
                    .outputs
                    .get(&subject)
                    .and_then(|ports| ports.first()),
                Some(Value::Curve(_))
            ) {
                return Err("Choose one closed curve as the Difference target.".into());
            }
            selected.insert(0, subject);
        }
        let segments = nums
            .get(if curve_boolean_mode == 3 { 3 } else { 0 })
            .copied();
        if segments.is_some_and(|count| count.fract() != 0.0 || !(3.0..=2048.0).contains(&count)) {
            return Err("CurveBoolean segments must be a whole number from 3 to 2048.".into());
        }
        segments
    } else {
        None
    };
    let mut recipe = Recipe::default();
    let corner = matches!(spec.name, "Fillet" | "Chamfer");
    let matching = spec.name == "Match";
    let boolean_split = spec.name == "MeshBooleanSplit";
    let curve_pair = corner || matches!(spec.name, "CurveContinuity" | "BlendCurve");
    let binary = spec.name.starts_with("MeshBoolean")
        || curve_pair
        || matching
        || (spec.name == "Distance" && !creation);
    if binary && selected.len() != 2 {
        if spec.name == "Distance" {
            return Err("Select two point nodes or supply two XYZ coordinates.".into());
        }
        if spec.name == "Fillet" {
            return Err("Select exactly two line or circular arc nodes for Fillet.".into());
        }
        if spec.name == "Chamfer" {
            return Err("Select exactly two line nodes for Chamfer.".into());
        }
        if matching {
            return Err("Select two open curves and choose the curve to edit.".into());
        }
        if curve_pair {
            return Err("Select exactly two curve nodes; first end connects to second start (node order: top to bottom, then left to right).".into());
        }
        return Err("Select exactly two closed mesh nodes for a mesh Boolean operation.".into());
    }
    if matches!(spec.name, "MeshTrimPlane" | "MeshSplitPlane") {
        if nums[3..6].iter().all(|v| *v == 0.) {
            return Err("Plane normal must be nonzero.".into());
        }
        if nums.get(6).is_some_and(|v| *v != 0. && *v != 1.) {
            return Err("Keep-positive must be 0 or 1.".into());
        }
    }
    let by_cutter = matches!(spec.name, "Trim" | "Split");
    let intersect = spec.name == "Intersect";
    let sweep = matches!(spec.name, "Sweep1" | "Sweep2");
    let two_rails = spec.name == "Sweep2";
    let flow = spec.name == "Flow";
    if flow && !(3..=34).contains(&selected.len()) {
        return Err(
            "Select a straight base line, target curve, and 1 to 32 curves or meshes for Flow."
                .into(),
        );
    }
    let mesh_projection = matches!(spec.name, "Project" | "Pull");
    if (by_cutter || intersect) && selected.len() < 2 {
        return Err("Select at least two curve nodes. For Split or Trim, choose the target in the command window.".into());
    }
    if sweep {
        let rails = 1 + usize::from(two_rails);
        if !(rails + 1..=rails + 32).contains(&selected.len()) {
            return Err(format!(
                "Select {rails} rail curve(s) and one to 32 section curves."
            ));
        }
        if nums
            .first()
            .is_some_and(|n| !(3.0..=512.0).contains(n) || n.fract() != 0.0)
        {
            return Err("Sweep segments must be a whole number from 3 to 512.".into());
        }
        if nums.get(1).is_some_and(|n| *n <= 0.0) {
            return Err("Sweep tolerance must be positive.".into());
        }
    }
    if mesh_projection {
        if !(2..=33).contains(&selected.len()) {
            return Err("Select a target mesh and 1 to 32 points or curves.".into());
        }
        let sample_parameter = if spec.name == "Pull" {
            nums.first()
        } else {
            nums.get(3)
        };
        if sample_parameter.is_some_and(|n| !(3.0..=2048.0).contains(n) || n.fract() != 0.0) {
            return Err("Samples must be a whole number from 3 to 2048.".into());
        }
    }
    let orient_on_guide = matches!(spec.name, "OrientOnCrv" | "OrientOnSrf");
    if orient_on_guide && !(2..=33).contains(&selected.len()) {
        return Err(format!(
            "Select a guide and 1 to 32 objects for {}.",
            spec.name
        ));
    }
    let curve_array = curve_array_options.is_some();
    if curve_array && !(2..=33).contains(&selected.len()) {
        return Err("Select the path and 1 to 32 objects to array.".into());
    }
    let target = if by_cutter
        || sweep
        || mesh_projection
        || matching
        || curve_array
        || boolean_split
        || flow
        || orient_on_guide
    {
        Some(
            target
                .filter(|node| selected.contains(node))
                .unwrap_or(selected[0]),
        )
    } else {
        None
    };
    let second_rail = if two_rails || flow {
        let valid = |id: &NodeId| Some(*id) != target;
        second_rail
            .filter(|id| valid(id) && selected.contains(id))
            .or_else(|| selected.iter().copied().find(valid))
    } else {
        None
    };
    let joining = matches!(spec.name, "Join" | "JoinCopy");
    let mesh_split = spec.name == "SplitDisjointMesh";
    let duplicate_faces = spec.name == "ExtractDuplicateMeshFaces";
    let mesh_face_extraction = duplicate_faces || extracting_nonmanifold;
    let mesh_parts = mesh_split || boolean_split || mesh_face_extraction;
    let cage_edit = spec.name == "CageEdit";
    if joining || mesh_parts || cage_edit {
        doc.evaluate();
    }
    let first_output = |node| {
        doc.last_eval
            .outputs
            .get(&node)
            .and_then(|ports| ports.first())
    };
    let cage_inputs = if let Some(reference) = cage_reference {
        let mut inputs = [None; 10];
        let offset = cage_input_offset(&doc.graph.nodes[&reference]).unwrap();
        for edge in &doc.graph.edges {
            if edge.to.0 == reference && (offset..offset + 10).contains(&edge.to.1) {
                inputs[usize::from(edge.to.1 - offset)] = Some(edge.from);
            }
        }
        inputs
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or("CageEdit Reuse needs a linked rest box and all eight cage control points.")?
    } else if cage_edit {
        use mantis_kernel::{cage::cage_bounds, BBox, Vec3};
        let bounds = selected.iter().try_fold(BBox::EMPTY, |bounds, &node| {
            let geometry = first_output(node).ok_or("Select curves or meshes for CageEdit.")?;
            geometry
                .geometry_bounds(None)
                .map(|object| bounds.union(object))
        })?;
        let bounds = cage_bounds(bounds)?;
        let offset = match nums.as_slice() {
            [corner, x, y, z] => Some((*corner as usize - 1, Vec3::new(*x, *y, *z))),
            _ => None,
        };
        recipe.cage_controls(bounds, offset)
    } else {
        Vec::new()
    };
    let cage_rigid_toggle = cage_rigid.then(|| {
        let id = recipe.add("bool_toggle");
        recipe.param(id, "value", ParamValue::Bool(true));
        recipe.param(id, "label", ParamValue::Text("Rigid cage motion".into()));
        id
    });
    let cage_falloff_slider = cage_falloff.map(|distance| {
        let id = recipe.add("number_slider");
        recipe.param(id, "value", ParamValue::Number(distance));
        recipe.param(id, "min", ParamValue::Number(0.0));
        recipe.param(
            id,
            "max",
            ParamValue::Number((distance * 2.0).clamp(10.0, f64::MAX)),
        );
        recipe.param(
            id,
            "label",
            ParamValue::Text("Cage falloff distance".into()),
        );
        id
    });
    let mesh_join = joining
        && selected.iter().all(|&node| match first_output(node) {
            Some(Value::Mesh(_)) => true,
            Some(Value::List(items)) => {
                !items.is_empty() && items.iter().all(|item| matches!(item, Value::Mesh(_)))
            }
            _ => false,
        });
    if mesh_join && !nums.is_empty() {
        return Err("Use Join or JoinCopy without a tolerance to combine meshes.".into());
    }
    if (mesh_split || mesh_face_extraction)
        && (selected.len() != 1 || !matches!(first_output(selected[0]), Some(Value::Mesh(_))))
    {
        return Err(format!("Select one mesh for {}.", spec.name));
    }
    if boolean_split
        && selected
            .iter()
            .any(|&node| !matches!(first_output(node), Some(Value::Mesh(_))))
    {
        return Err("Select two individual closed meshes for MeshBooleanSplit.".into());
    }
    let curve_join = joining && !mesh_join;
    let curve_edit = curve_join
        || matches!(spec.name, "Explode" | "SplitCurve" | "Offset")
        || curve_boolean
        || by_cutter
        || intersect;
    let planar_regions = spec.name == "PlanarSrf" && selected.len() > 1;
    if spec.name == "PlanarSrf" {
        if selected.len() > 32 {
            return Err("Select up to 32 closed planar boundaries.".into());
        }
        if nums
            .first()
            .is_some_and(|n| n.fract() != 0.0 || !(3.0..=2048.0).contains(n))
        {
            return Err("PlanarSrf segments must be a whole number from 3 to 2048.".into());
        }
    }
    let sources: Vec<Option<NodeId>> = if creation {
        vec![None]
    } else if flow {
        selected
            .iter()
            .copied()
            .filter(|&id| Some(id) != target && Some(id) != second_rail)
            .map(Some)
            .collect()
    } else if orient_on_guide {
        selected
            .iter()
            .copied()
            .filter(|&id| Some(id) != target)
            .map(Some)
            .collect()
    } else if let Some(target) = target {
        vec![Some(target)]
    } else if binary {
        vec![Some(selected[0])]
    } else if matches!(spec.name, "Loft" | "EdgeSrf" | "SrfPt")
        || point_grid
        || curve_edit
        || planar_regions
        || mesh_join
    {
        vec![Some(recipe.merge(&selected))]
    } else {
        selected.iter().copied().map(Some).collect()
    };
    use crate::viewport::layers::{contains_geometry, membership, LAYER_MEMBERSHIP};
    let set_point_frame = set_point_options.map(|(mask, local)| {
        use mantis_kernel::Plane;
        let basis = if local {
            construction_plane.unwrap_or_else(Plane::world_xy)
        } else {
            Plane::world_xy()
        };
        let mut values = nums.iter().copied();
        let [x, y, z] = mask.map(|set| if set { values.next().unwrap() } else { 0.0 });
        (
            mask,
            Plane {
                origin: basis.point_at_3(x, y, z),
                ..basis
            },
        )
    });
    let mut results = BTreeSet::new();
    let mut result_layers = BTreeMap::new();
    let preserve_source_layer = matches!(
        spec.name,
        "Move"
            | "Copy"
            | "Rotate"
            | "Rotate3D"
            | "Twist"
            | "Taper"
            | "Bend"
            | "Flow"
            | "Shear"
            | "Stretch"
            | "CageEdit"
            | "OrientOnCrv"
            | "OrientOnSrf"
            | "Scale"
            | "Scale1D"
            | "Scale2D"
            | "ScaleNU"
            | "SetPt"
            | "SetControlPoint"
            | "Align"
            | "Distribute"
            | "CloseCrv"
            | "ReducePolyline"
            | "InsertKnot"
            | "RemoveKnot"
            | "RemoveMultiKnot"
            | "FitCrv"
            | "Mirror"
            | "Flip"
            | "CullDegenerateMeshFaces"
            | "ExtractDuplicateMeshFaces"
            | "ExtractNonManifoldMeshEdges"
            | "Weld"
            | "Unweld"
            | "ReduceMesh"
            | "Smooth"
            | "FillMeshHoles"
            | "FillMeshHole"
    );
    for source in sources {
        let component = if mesh_join {
            "join_meshes"
        } else if planar_regions {
            "planar_srf_regions"
        } else {
            spec.component
        };
        let id = recipe.add(component);
        results.insert(id);
        let layer = if preserve_source_layer {
            source
                .and_then(|id| doc.graph.nodes.get(&id))
                .and_then(|node| membership(&doc.graph, node))
        } else {
            layer
        };
        if let Some(layer) = layer {
            result_layers.insert(id, layer);
        }
        if preserve_source_layer && spec.name != "Copy" && !keep_input_visible {
            use crate::viewport::groups;
            if let Some(group) = source.and_then(|node| groups::parent(&doc.graph, node)) {
                recipe.ops.push(groups::set_membership(id, Some(group)));
            }
        }
        if let Some(source) = source.filter(|_| !curve_array) {
            recipe.wire(source, id, 0);
        }
        if binary {
            let reference = if (matching || boolean_split) && source == Some(selected[1]) {
                selected[0]
            } else {
                selected[1]
            };
            recipe.wire(reference, id, 1);
        }
        match spec.name {
            "Project" | "Pull" => {
                let inputs: Vec<_> = selected
                    .iter()
                    .copied()
                    .filter(|node| Some(*node) != target)
                    .collect();
                let inputs = recipe.merge(&inputs);
                recipe.wire(inputs, id, 1);
                if spec.name == "Project" && nums.len() >= 3 {
                    recipe.vector(id, 2, &nums[..3], "projection direction");
                }
                let (input, port) = if spec.name == "Pull" {
                    (nums.first(), 2)
                } else {
                    (nums.get(3), 3)
                };
                if let Some(&samples) = input {
                    recipe.number(id, port, samples, "projection samples");
                }
            }
            "PlanarSrf" => {
                if let Some(&segments) = nums.first() {
                    recipe.number(id, 1, segments, "segments");
                }
            }
            "CurveBoolean" => {
                if curve_boolean_mode != 0 {
                    let label = match curve_boolean_mode {
                        1 => "Intersection",
                        2 => "Difference",
                        _ => "Pick",
                    };
                    recipe.number(id, 1, f64::from(curve_boolean_mode), label);
                }
                if let Some(segments) = curve_boolean_segments {
                    recipe.number(id, 2, segments, "segments");
                }
                if curve_boolean_mode == 3 {
                    recipe.vector(id, 3, &nums[..3], "region point");
                }
            }
            "EdgeSrf" => {
                if let Some(&segments) = nums.first() {
                    recipe.number(id, 1, segments, "segments");
                }
                if let Some(&tolerance) = nums.get(1) {
                    recipe.number(id, 2, tolerance, "edge tolerance");
                }
            }
            "SrfControlPtGrid" | "SrfPtGrid" => {
                let labels = ["U point count", "V point count", "U degree", "V degree"];
                for (i, (&value, label)) in nums[..4].iter().zip(labels).enumerate() {
                    recipe.number(id, i as u16 + 1, value, label);
                }
                if creation {
                    let controls = recipe.coordinate_points(&nums[4..]);
                    recipe.wire(controls, id, 0);
                }
            }
            "ExtractWireframe" if !args.is_empty() => {
                let toggle = recipe.add("bool_toggle");
                recipe.param(toggle, "value", ParamValue::Bool(true));
                recipe.wire(toggle, id, 1);
            }
            "Section" | "Contour" => {
                let normal = section_normal;
                let plane = recipe.add("plane_normal");
                recipe.param(plane, "__preview", ParamValue::Bool(false));
                if spec.name == "Section" {
                    recipe.vector(plane, 0, &normal.map(|axis| axis * nums[0]), "plane origin");
                } else {
                    recipe.number(id, 2, nums[0], "spacing");
                }
                recipe.vector(plane, 1, &normal, "plane normal");
                recipe.wire(plane, id, 1);
            }
            "Cap" | "FillMeshHoles" => {
                if let Some(&tolerance) = nums.first() {
                    recipe.number(id, 1, tolerance, "cap tolerance");
                }
                recipe.param(source.unwrap(), "__preview", ParamValue::Bool(false));
            }
            "FillMeshHole" => {
                if !nums.is_empty() {
                    recipe.vector(id, 1, &nums[..3], "point near the hole");
                }
                if let Some(&tolerance) = nums.get(3) {
                    recipe.number(id, 2, tolerance, "boundary tolerance");
                }
                recipe.param(source.unwrap(), "__preview", ParamValue::Bool(false));
            }
            "OffsetMesh" => {
                recipe.number(id, 1, nums[0], "offset distance");
                if nums.get(1) == Some(&1.0) {
                    let toggle = recipe.add("bool_toggle");
                    recipe.param(toggle, "value", ParamValue::Bool(true));
                    recipe.wire(toggle, id, 2);
                    recipe.param(source.unwrap(), "__preview", ParamValue::Bool(false));
                }
                if let Some(&tolerance) = nums.get(2) {
                    recipe.number(id, 3, tolerance, "offset tolerance");
                }
            }
            "Extend" => {
                recipe.number(id, 1, nums[0], "extension length");
                if curve_option != 0 {
                    recipe.number(id, 2, curve_option as f64, "extension side");
                }
                recipe.param(source.unwrap(), "__preview", ParamValue::Bool(false));
            }
            "FilletCorners" => {
                recipe.number(id, 1, nums[0], "corner radius");
                recipe.param(source.unwrap(), "__preview", ParamValue::Bool(false));
            }
            "Fillet" | "Chamfer" => {
                let chamfer = spec.name == "Chamfer";
                let first_label = if chamfer {
                    "first distance"
                } else {
                    "fillet radius"
                };
                recipe.number(id, 2, nums[0], first_label);
                if chamfer {
                    recipe.number(
                        id,
                        3,
                        nums.get(1).copied().unwrap_or(nums[0]),
                        "second distance",
                    );
                }
                if let Some(&tolerance) = nums.get(1 + usize::from(chamfer)) {
                    recipe.number(id, 3 + u16::from(chamfer), tolerance, "corner tolerance");
                }
                for &node in &selected {
                    recipe.param(node, "__preview", ParamValue::Bool(false));
                }
            }
            "Sweep1" | "Sweep2" => {
                if let Some(second) = second_rail {
                    recipe.wire(second, id, 1);
                }
                let sections: Vec<_> = selected
                    .iter()
                    .copied()
                    .filter(|node| Some(*node) != target && Some(*node) != second_rail)
                    .collect();
                let sections = recipe.merge(&sections);
                let section_port = 1 + u16::from(two_rails);
                recipe.wire(sections, id, section_port);
                if let Some(&segments) = nums.first() {
                    let slider = recipe.add("number_slider");
                    for (key, value) in [("value", segments), ("min", 3.0), ("max", 512.0)] {
                        recipe.param(slider, key, ParamValue::Number(value));
                    }
                    recipe.param(slider, "label", ParamValue::Text("sweep segments".into()));
                    recipe.wire(slider, id, section_port + 1);
                    recipe.wire(slider, id, section_port + 2);
                }
                if let Some(&tolerance) = nums.get(1) {
                    recipe.number(id, section_port + 3, tolerance, "sweep tolerance");
                }
            }
            "Offset" => {
                recipe.number(id, 1, nums[0], "signed offset distance");
                if curve_option != 0 {
                    recipe.number(id, 2, curve_option as f64, "corner style");
                }
                if let Some(tolerance) = nums.get(1) {
                    recipe.number(id, 3, *tolerance, "offset tolerance");
                }
            }
            "Intersect" => {
                if let Some(tolerance) = nums.first() {
                    recipe.number(id, 1, *tolerance, "intersection tolerance");
                }
            }
            "Trim" | "Split" => {
                let target = target.unwrap();
                let cutters: Vec<_> = selected
                    .iter()
                    .copied()
                    .filter(|&id| id != target)
                    .collect();
                let cutters = recipe.merge(&cutters);
                recipe.wire(cutters, id, 1);
                let trim = spec.name == "Trim";
                if let Some(tolerance) = nums.get(usize::from(trim)) {
                    recipe.number(id, 2, *tolerance, "intersection tolerance");
                }
                if trim {
                    recipe.number(id, 3, nums[0], "discard parameter");
                }
                recipe.param(target, "__preview", ParamValue::Bool(false));
            }
            "MeshTrimPlane" | "MeshSplitPlane" => {
                let plane = recipe.add("plane_normal");
                recipe.param(plane, "__preview", ParamValue::Bool(false));
                recipe.vector(plane, 0, &nums[..3], "plane origin");
                recipe.vector(plane, 1, &nums[3..6], "plane normal");
                recipe.wire(plane, id, 1);
                if spec.name == "MeshTrimPlane" {
                    let toggle = recipe.add("bool_toggle");
                    recipe.param(toggle, "value", ParamValue::Bool(nums.get(6) == Some(&1.)));
                    recipe.wire(toggle, id, 2);
                }
            }
            "Point" | "Box" | "Series" | "Range" | "Random" => {
                let offset = u16::from(spec.name == "Box");
                let ports = doc
                    .registry
                    .get(spec.component)
                    .ok_or("Component is unavailable")?
                    .inputs();
                for (i, n) in nums.iter().enumerate() {
                    recipe.number(id, i as u16 + offset, *n, ports[i + offset as usize].name);
                }
            }
            "Distance" if creation => {
                recipe.vector(id, 0, &nums[..3], "first point");
                recipe.vector(id, 1, &nums[3..], "second point");
            }
            "Angle" => {
                let labels = ["first start", "first end", "second start", "second end"];
                for (i, (point, label)) in nums.chunks_exact(3).zip(labels).enumerate() {
                    recipe.vector(id, i as u16, point, label);
                }
            }
            "Radius" => {
                if let Some(&parameter) = nums.first() {
                    recipe.number(id, 1, parameter, "curve parameter");
                }
            }
            "Line" => {
                recipe.vector(id, 0, &nums[..3], "start");
                recipe.vector(id, 1, &nums[3..], "end");
            }
            "Polyline" | "Curve" | "InterpCrv" | "SrfPt" if creation => {
                let merged = recipe.coordinate_points(&nums);
                recipe.wire(merged, id, 0);
                if closed_polyline || interpolation_closed {
                    let closed = recipe.add("bool_toggle");
                    recipe.param(closed, "value", ParamValue::Bool(true));
                    recipe.wire(closed, id, if interpolation_closed { 2 } else { 1 });
                }
                if let Some(degree) = interpolation_degree {
                    recipe.number(id, 1, f64::from(degree), "interpolation degree");
                }
                if let Some(spacing) = interpolation_spacing {
                    recipe.number(id, 3, spacing, "interpolation knot spacing");
                }
            }
            "Circle" => {
                recipe.number(id, 1, nums[0], "radius");
                if nums.len() > 1 {
                    let plane = recipe.add(if nums.len() == 7 {
                        "plane_normal"
                    } else {
                        "xy_plane"
                    });
                    recipe.param(plane, "__preview", ParamValue::Bool(false));
                    recipe.vector(plane, 0, &nums[1..4], "circle center");
                    if nums.len() == 7 {
                        recipe.vector(plane, 1, &nums[4..], "circle normal");
                    }
                    recipe.wire(plane, id, 0);
                }
            }
            "Ellipse" | "Polygon" => {
                let labels = if spec.name == "Ellipse" {
                    ["x radius", "y radius"]
                } else {
                    ["sides", "radius"]
                };
                recipe.number(id, 1, nums[0], labels[0]);
                recipe.number(id, 2, nums[1], labels[1]);
                if nums.len() == 5 {
                    let plane = recipe.add("xy_plane");
                    recipe.param(plane, "__preview", ParamValue::Bool(false));
                    recipe.vector(plane, 0, &nums[2..], "profile center");
                    recipe.wire(plane, id, 0);
                }
                if polygon_mode == Some(true) {
                    let toggle = recipe.add("bool_toggle");
                    recipe.param(toggle, "value", ParamValue::Bool(true));
                    recipe.wire(toggle, id, 3);
                }
            }
            "Sphere" | "Pipe" => recipe.number(id, 1, nums[0], "radius"),
            "Rectangle" | "Cylinder" | "Cone" | "Torus" => {
                let ports = doc
                    .registry
                    .get(spec.component)
                    .ok_or("Component is unavailable")?
                    .inputs();
                recipe.number(id, 1, nums[0], ports[1].name);
                recipe.number(id, 2, nums[1], ports[2].name);
            }
            "Arc3Pt" | "Circle3Pt" => {
                for (i, (point, label)) in nums
                    .chunks_exact(3)
                    .zip(["start", "through", "end"])
                    .enumerate()
                {
                    recipe.vector(id, i as u16, point, label);
                }
            }
            "Arc" => {
                recipe.number(id, 1, nums[0], "radius");
                recipe.number(id, 2, nums[1].to_radians(), "start radians");
                recipe.number(id, 3, nums[2].to_radians(), "end radians");
            }
            "ExtrudeCrv" => {
                let v = if nums.len() == 1 {
                    vec![0.0, 0.0, nums[0]]
                } else {
                    nums.clone()
                };
                if v.iter().all(|n| *n == 0.0) {
                    return Err("Extrusion direction must be nonzero.".into());
                }
                recipe.vector(id, 1, &v, "direction");
            }
            "Join" | "JoinCopy" | "SplitDisjointMesh" => {
                if let Some(tolerance) = nums.first() {
                    recipe.number(
                        id,
                        1,
                        *tolerance,
                        if mesh_split {
                            "edge tolerance"
                        } else {
                            "join tolerance"
                        },
                    );
                }
            }
            "ExtractDuplicateMeshFaces" => {
                if let Some(&tolerance) = nums.first() {
                    recipe.number(id, 1, tolerance, "vertex tolerance");
                }
            }
            "ExtractNonManifoldMeshEdges" => {
                if let Some(minimum) = minimum_faces {
                    recipe.number(id, 1, f64::from(minimum), "minimum face count");
                }
                if let Some(hanging) = hanging_only {
                    let toggle = recipe.add("bool_toggle");
                    recipe.param(toggle, "value", ParamValue::Bool(hanging));
                    recipe.wire(toggle, id, 2);
                }
            }
            "ReducePolyline" => {
                recipe.number(id, 1, nums[0], "reduction tolerance");
            }
            "InsertKnot" | "RemoveKnot" => {
                recipe.number(id, 1, nums[0], "knot parameter");
                if let Some(&tolerance) = nums.get(1) {
                    recipe.number(id, 2, tolerance, "removal tolerance");
                }
            }
            "RemoveMultiKnot" => {
                if let Some(&tolerance) = nums.first() {
                    recipe.number(id, 1, tolerance, "removal tolerance");
                }
                if remove_fully_multiple {
                    let toggle = recipe.add("bool_toggle");
                    recipe.param(toggle, "value", ParamValue::Bool(true));
                    recipe.param(
                        toggle,
                        "label",
                        ParamValue::Text("Remove fully multiple knots".into()),
                    );
                    recipe.wire(toggle, id, 2);
                }
            }
            "SetControlPoint" => {
                recipe.number(id, 1, nums[0], "control point index");
                recipe.vector(id, 2, &nums[1..4], "control point position");
            }
            "FitCrv" => {
                recipe.number(id, 1, nums[0], "fit tolerance");
                if let Some(&degree) = nums.get(1) {
                    recipe.number(id, 2, degree, "degree");
                }
            }
            "CloseCrv" => {
                if let Some(&tolerance) = nums.first() {
                    recipe.number(id, 1, tolerance, "closing tolerance");
                }
            }
            "UnifyMeshNormals" => {
                if let Some(tolerance) = nums.first() {
                    recipe.number(id, 1, *tolerance, "edge tolerance");
                }
            }
            "Weld" => {
                recipe.number(id, 1, nums[0].to_radians(), "weld angle");
                if let Some(&tolerance) = nums.get(1) {
                    recipe.number(id, 2, tolerance, "vertex tolerance");
                }
            }
            "Unweld" => {
                recipe.number(id, 1, nums[0].to_radians(), "crease angle");
                if let Some(modify_normals) = unweld_normals {
                    let toggle = recipe.add("bool_toggle");
                    recipe.param(toggle, "value", ParamValue::Bool(modify_normals));
                    recipe.wire(toggle, id, 2);
                }
            }
            "Smooth" => {
                if let Some(&factor) = nums.first() {
                    recipe.number(id, 1, factor, "smooth factor");
                }
                if let Some(&steps) = nums.get(1) {
                    recipe.number(id, 2, steps, "smooth steps");
                }
                if let Some(axes) = smooth_axes {
                    recipe.vector(id, 3, &axes, "world axes");
                }
                if let Some(boundary) = smooth_boundary {
                    let toggle = recipe.add("bool_toggle");
                    recipe.param(toggle, "value", ParamValue::Bool(boundary));
                    recipe.wire(toggle, id, 4);
                }
            }
            "ReduceMesh" => {
                recipe.number(id, 1, nums[0], "reduction amount");
                for (port, enabled) in [(2, reduce_percent), (3, reduce_planar)] {
                    if enabled {
                        let option = recipe.add("bool_toggle");
                        recipe.param(option, "value", ParamValue::Bool(true));
                        recipe.wire(option, id, port);
                    }
                }
            }
            "SubCrv" => {
                recipe.number(id, 1, nums[0], "start parameter");
                recipe.number(id, 2, nums[1], "end parameter");
            }
            "Rebuild" => {
                recipe.number(id, 1, nums[0], "control points");
                recipe.number(id, 2, nums[1], "degree");
                if nums.get(2) == Some(&1.0) {
                    let toggle = recipe.add("bool_toggle");
                    recipe.param(toggle, "value", ParamValue::Bool(true));
                    recipe.wire(toggle, id, 3);
                }
            }
            "SplitCurve" => {
                if let Some(parameter) = nums.first() {
                    recipe.number(id, 1, *parameter, "split parameter");
                }
            }
            "Revolve" => {
                if let Some(n) = nums.first() {
                    recipe.number(id, 3, n.to_radians(), "angle radians");
                }
            }
            "Move" | "Copy" => recipe.vector(id, 1, &nums, "motion"),
            "Align" | "Distribute" => {
                let mantis_kernel::Vec3 { x, y, z } = layout_motions[&source.unwrap()];
                recipe.vector(id, 1, &[x, y, z], "motion");
            }
            "Rotate" => recipe.number(id, 2, nums[0].to_radians(), "angle radians"),
            "Scale" => {
                if nums.len() == 4 {
                    recipe.vector(id, 1, &nums[1..], "scale center");
                }
                recipe.number(id, 2, nums[0], "factor");
            }
            "Scale1D" | "Scale2D" | "ScaleNU" => {
                let (factors, center) = if directional_scale {
                    (
                        scale_axes.map(|active| if active { nums[0] } else { 1.0 }),
                        &nums[1..],
                    )
                } else {
                    ([nums[0], nums[1], nums[2]], &nums[3..])
                };
                if !center.is_empty() || scale_in_plane {
                    use mantis_kernel::{Plane, Vec3};
                    let frame = if scale_in_plane {
                        construction_plane.unwrap_or_else(Plane::world_xy)
                    } else {
                        Plane::world_xy()
                    };
                    let world_aligned = frame.x_axis == Vec3::X && frame.y_axis == Vec3::Y;
                    let plane_node = recipe.add(if world_aligned {
                        "xy_plane"
                    } else {
                        "plane_axes"
                    });
                    recipe.param(plane_node, "__preview", ParamValue::Bool(false));
                    let Vec3 { x, y, z } = frame.origin;
                    let local_origin = [x, y, z];
                    recipe.vector(
                        plane_node,
                        0,
                        if center.is_empty() {
                            &local_origin
                        } else {
                            center
                        },
                        "scale center",
                    );
                    if !world_aligned {
                        let Vec3 { x, y, z } = frame.x_axis;
                        recipe.vector(plane_node, 1, &[x, y, z], "x axis");
                        let Vec3 { x, y, z } = frame.y_axis;
                        recipe.vector(plane_node, 2, &[x, y, z], "y direction");
                    }
                    recipe.wire(plane_node, id, 1);
                }
                for (i, factor) in factors.into_iter().enumerate() {
                    if factor != 1.0 {
                        recipe.number(
                            id,
                            (i + 2) as u16,
                            factor,
                            ["x factor", "y factor", "z factor"][i],
                        );
                    }
                }
            }
            "SetPt" => {
                use mantis_kernel::Vec3;
                let (mask, plane) = set_point_frame.unwrap();
                let world_axes = plane.x_axis == Vec3::X && plane.y_axis == Vec3::Y;
                if !world_axes || plane.origin != Vec3::ZERO {
                    let frame = recipe.add(if world_axes { "xy_plane" } else { "plane_axes" });
                    recipe.param(frame, "__preview", ParamValue::Bool(false));
                    if plane.origin != Vec3::ZERO {
                        let Vec3 { x, y, z } = plane.origin;
                        recipe.vector(frame, 0, &[x, y, z], "coordinate origin");
                    }
                    if !world_axes {
                        let Vec3 { x, y, z } = plane.x_axis;
                        recipe.vector(frame, 1, &[x, y, z], "x axis");
                        let Vec3 { x, y, z } = plane.y_axis;
                        recipe.vector(frame, 2, &[x, y, z], "y direction");
                    }
                    recipe.wire(frame, id, 1);
                }
                for (index, set) in mask.into_iter().enumerate() {
                    if set {
                        recipe.number(
                            id,
                            index as u16 + 2,
                            0.0,
                            ["set x", "set y", "set z"][index],
                        );
                    }
                }
            }
            "Orient" | "Orient3Pt" => {
                let labels: &[&str] = if spec.name == "Orient" {
                    &[
                        "reference origin",
                        "reference direction point",
                        "target origin",
                        "target direction point",
                    ]
                } else {
                    &[
                        "reference origin",
                        "reference direction point",
                        "reference plane point",
                        "target origin",
                        "target direction point",
                        "target plane point",
                    ]
                };
                for (i, (point, label)) in nums.chunks_exact(3).zip(labels).enumerate() {
                    recipe.vector(id, (i + 1) as u16, point, label);
                }
                if let Some(mode) = orient_mode {
                    recipe.number(id, (labels.len() + 1) as u16, mode, "scale mode");
                }
                if let Some(source) = source.filter(|_| !orient_copy) {
                    recipe.param(source, "__preview", ParamValue::Bool(false));
                }
            }
            "Twist" | "Taper" => {
                recipe.vector(id, 1, &nums[..3], "axis start");
                recipe.vector(id, 2, &nums[3..6], "axis end");
                if spec.name == "Twist" {
                    recipe.number(id, 3, nums[6].to_radians(), "angle radians");
                } else {
                    recipe.number(id, 3, nums[6], "start distance");
                    recipe.number(id, 4, nums[7], "end distance");
                }
            }
            "Bend" => {
                recipe.vector(id, 1, &nums[..3], "spine start");
                recipe.vector(id, 2, &nums[3..6], "spine end");
                recipe.vector(id, 3, &nums[6..9], "bend side");
                recipe.number(id, 4, nums[9].to_radians(), "angle radians");
            }
            "CageEdit" => {
                for (index, &from) in cage_inputs.iter().enumerate() {
                    recipe.ops.push(GraphOp::Connect {
                        from,
                        to: (id, index as u16 + 1),
                    });
                }
                if let Some(toggle) = cage_rigid_toggle {
                    recipe.wire(toggle, id, 11);
                }
                if let Some(slider) = cage_falloff_slider {
                    recipe.wire(slider, id, 12);
                }
            }
            "Stretch" => {
                recipe.vector(id, 1, &nums[..3], "stretch start");
                recipe.vector(id, 2, &nums[3..6], "stretch end");
                recipe.number(
                    id,
                    3,
                    nums[6],
                    if stretch_length {
                        "new length"
                    } else {
                        "stretch factor"
                    },
                );
                for (port, active) in [(4, stretch_length), (5, stretch_rigid)] {
                    if active {
                        let toggle = recipe.add("bool_toggle");
                        recipe.param(toggle, "value", ParamValue::Bool(true));
                        recipe.wire(toggle, id, port);
                    }
                }
            }
            "Shear" => {
                recipe.vector(id, 1, &nums[..3], "shear origin");
                recipe.vector(id, 2, &nums[3..6], "shear reference point");
                if let Some(plane) = construction_plane.filter(|_| !shear_world) {
                    let normal = plane.normal();
                    recipe.vector(
                        id,
                        3,
                        &[normal.x, normal.y, normal.z],
                        "working plane normal",
                    );
                }
                recipe.number(id, 4, nums[6].to_radians(), "shear angle");
                if shear_rigid {
                    let rigid = recipe.add("bool_toggle");
                    recipe.param(rigid, "value", ParamValue::Bool(true));
                    recipe.wire(rigid, id, 5);
                }
            }
            "Flow" => {
                recipe.wire(target.unwrap(), id, 1);
                recipe.wire(second_rail.unwrap(), id, 2);
                for (port, active) in [(3, flow_stretch), (4, flow_rigid)] {
                    if active {
                        let toggle = recipe.add("bool_toggle");
                        recipe.param(toggle, "value", ParamValue::Bool(true));
                        recipe.wire(toggle, id, port);
                    }
                }
                if !keep_input_visible {
                    recipe.param(source.unwrap(), "__preview", ParamValue::Bool(false));
                }
            }
            "Mirror" | "ProjectToCPlane" | "Rotate3D" => {
                let mirror = spec.name == "Mirror";
                let target = args
                    .first()
                    .map(|v| v.to_ascii_lowercase())
                    .unwrap_or_else(|| if mirror { "yz" } else { "active" }.into());
                let frame = spatial_plane.unwrap_or_else(|| {
                    use mantis_kernel::{Plane, Vec3};
                    let active = construction_plane.unwrap_or_else(Plane::world_xy);
                    match target.as_str() {
                        "active" | "zaxis" => active,
                        "xaxis" => Plane::from_normal(active.origin, active.y_axis),
                        "yaxis" => Plane::from_normal(active.origin, active.x_axis),
                        "xy" => Plane::world_xy(),
                        "xz" => Plane::from_normal(Vec3::ZERO, Vec3::Y),
                        _ => Plane::from_normal(Vec3::ZERO, Vec3::X),
                    }
                });
                let direction = frame.normal();
                let normal = [direction.x, direction.y, direction.z];
                let plane = recipe.add("plane_normal");
                recipe.param(plane, "__preview", ParamValue::Bool(false));
                let (origin_label, normal_label) = match spec.name {
                    "Mirror" => ("mirror origin", "mirror normal"),
                    "Rotate3D" => ("rotation origin", "rotation axis"),
                    _ => ("projection origin", "projection normal"),
                };
                if frame.origin != mantis_kernel::Vec3::ZERO {
                    recipe.vector(
                        plane,
                        0,
                        &[frame.origin.x, frame.origin.y, frame.origin.z],
                        origin_label,
                    );
                }
                recipe.vector(plane, 1, &normal, normal_label);
                recipe.wire(plane, id, 1);
                if spec.name == "Rotate3D" {
                    recipe.number(id, 2, nums[6].to_radians(), "angle radians");
                }
            }
            "ArrayLinear" => {
                recipe.number(id, 2, nums[0], "count");
                recipe.vector(id, 1, &nums[1..], "step");
            }
            "OrientOnCrv" | "OrientOnSrf" => {
                recipe.wire(target.unwrap(), id, 1);
                if spec.name == "OrientOnCrv" {
                    recipe.number(id, 2, nums[3], "arc-length fraction");
                } else {
                    recipe.vector(id, 2, &nums[3..6], "surface target");
                    if let Some(scale) = surface_scale {
                        recipe.number(id, 4, scale, "uniform scale");
                    }
                }
                let plane = mantis_kernel::Plane {
                    origin: Vec3::new(nums[0], nums[1], nums[2]),
                    ..construction_plane.unwrap_or_else(mantis_kernel::Plane::world_xy)
                };
                let frame = recipe.frame(
                    plane,
                    ["base point", "base X direction", "base Y direction"],
                );
                recipe.wire(frame, id, 3);
                for (port, active) in [
                    (4, guide_perpendicular),
                    (5, guide_flip),
                    (7, surface_smooth),
                ] {
                    if active {
                        let toggle = recipe.add("bool_toggle");
                        recipe.param(toggle, "value", ParamValue::Bool(true));
                        recipe.wire(toggle, id, port);
                    }
                }
                if let Some(rotation) = guide_rotation {
                    recipe.number(id, 6, rotation, "rotation radians");
                }
                if !keep_input_visible {
                    recipe.param(source.unwrap(), "__preview", ParamValue::Bool(false));
                }
            }
            "ArrayCrv" => {
                let path = target.unwrap();
                let objects: Vec<_> = selected
                    .iter()
                    .copied()
                    .filter(|&node| node != path)
                    .collect();
                let geometry = recipe.merge(&objects);
                recipe.wire(geometry, id, 0);
                recipe.wire(path, id, 1);
                let options = curve_array_options.as_ref().unwrap();
                if let Some(count) = options.count {
                    recipe.number(id, 2, f64::from(count), "copy count");
                }
                if let Some(distance) = options.distance {
                    recipe.number(id, 3, distance, "spacing distance");
                }
                if let Some(orientation) = options.orientation {
                    recipe.number(id, 4, orientation, "array orientation");
                    if let Some(plane) = construction_plane.filter(|_| orientation >= 2.0) {
                        let normal = plane.normal();
                        let up = recipe.add("plane_normal");
                        recipe.param(up, "__preview", ParamValue::Bool(false));
                        recipe.vector(up, 1, &[normal.x, normal.y, normal.z], "array up direction");
                        recipe.wire(up, id, 6);
                    }
                }
                if let Some(base) = options.base {
                    recipe.vector(id, 5, &base, "array base point");
                }
                if options.reverse {
                    let toggle = recipe.add("bool_toggle");
                    recipe.param(toggle, "value", ParamValue::Bool(true));
                    recipe.wire(toggle, id, 7);
                }
                for object in objects {
                    recipe.param(object, "__preview", ParamValue::Bool(false));
                }
            }
            "ArrayPolar" => {
                recipe.number(id, 2, nums[0], "count");
                if nums.len() == 2 {
                    recipe.number(id, 3, nums[1].to_radians(), "angle radians");
                }
            }
            "Divide" => recipe.number(id, 1, nums[0], "segments"),
            "EvaluateCurve" => recipe.number(id, 1, nums[0], "parameter"),
            "CurvatureComb" => {
                if let Some(n) = nums.first() {
                    recipe.number(id, 1, *n, "samples");
                }
                if let Some(n) = nums.get(1) {
                    recipe.number(id, 2, *n, "comb scale");
                }
            }
            "CurveContinuity" => {
                if !nums.is_empty() {
                    recipe.number(id, 2, nums[0], "gap tolerance");
                    recipe.number(id, 3, nums[1].to_radians(), "angle tolerance radians");
                    recipe.number(id, 4, nums[2], "curvature tolerance");
                }
            }
            "Match" => {
                let labels = ["match continuity", "source end", "reference end"];
                for (i, (&option, label)) in match_options.iter().zip(labels).enumerate() {
                    recipe.number(id, i as u16 + 2, option, label);
                }
                recipe.param(target.unwrap(), "__preview", ParamValue::Bool(false));
            }
            "MeshBooleanSplit" => {
                if let Some(tolerance) = nums.first() {
                    recipe.number(id, 2, *tolerance, "Boolean tolerance");
                }
                recipe.param(target.unwrap(), "__preview", ParamValue::Bool(false));
            }
            "BlendCurve" => {
                if let Some(n) = nums.first() {
                    recipe.number(id, 2, *n, "tangent tension");
                }
            }
            _ => {}
        }
    }
    if [
        "Move",
        "Rotate",
        "Rotate3D",
        "Twist",
        "Taper",
        "Bend",
        "Shear",
        "Stretch",
        "CageEdit",
        "Scale",
        "Scale1D",
        "Scale2D",
        "ScaleNU",
        "SetPt",
        "SetControlPoint",
        "Align",
        "Distribute",
        "CloseCrv",
        "ReducePolyline",
        "InsertKnot",
        "RemoveKnot",
        "RemoveMultiKnot",
        "FitCrv",
        "Mirror",
        "ProjectToCPlane",
        "Reverse",
        "Flip",
        "Join",
        "SplitDisjointMesh",
        "CullDegenerateMeshFaces",
        "ExtractDuplicateMeshFaces",
        "ExtractNonManifoldMeshEdges",
        "Weld",
        "Unweld",
        "ReduceMesh",
        "Smooth",
        "UnifyMeshNormals",
        "RebuildMeshNormals",
        "Explode",
        "Rebuild",
        "SubCrv",
        "SplitCurve",
        "ArrayLinear",
        "ArrayPolar",
        "MeshBooleanUnion",
        "MeshBooleanDifference",
        "MeshBooleanIntersection",
        "MeshTrimPlane",
        "MeshSplitPlane",
    ]
    .contains(&spec.name)
        && !keep_input_visible
    {
        for source in &selected {
            recipe.param(*source, "__preview", ParamValue::Bool(false));
        }
    }
    let (trial, evaluated) = recipe.evaluate(doc, spec.name)?;
    for (&id, &layer) in &result_layers {
        if evaluated
            .outputs
            .get(&id)
            .is_some_and(|values| values.iter().any(|value| contains_geometry(value, 0)))
        {
            recipe.param(id, LAYER_MEMBERSHIP, ParamValue::Text(layer.to_hex()));
        }
    }
    let listed_result_count = if curve_edit || planar_regions || mesh_parts {
        let result = *results.first().unwrap();
        let input_count = trial
            .edges
            .iter()
            .find(|wire| wire.to == (result, 0))
            .and_then(|wire| {
                evaluated
                    .outputs
                    .get(&wire.from.0)?
                    .get(wire.from.1 as usize)
            })
            .map_or(0, |value| match value {
                Value::List(items) => items.len(),
                _ => 1,
            });
        let Some(Value::List(output)) = evaluated
            .outputs
            .get(&result)
            .and_then(|ports| ports.first())
        else {
            return Err("The operation did not return a list.".into());
        };
        let count = output.len();
        if count == 0 && intersect {
            return Err("The selected curves do not intersect in 3-D.".into());
        }
        if count == 0 && curve_boolean {
            return Err("The selected curves leave no boundary for this operation.".into());
        }
        if curve_join && count >= input_count {
            return Err(
                "No curve endpoints could be joined at this tolerance. Check for gaps or branches."
                    .into(),
            );
        }
        if spec.name == "Explode" && count <= input_count {
            return Err("Select a polyline or a joined curve with multiple segments.".into());
        }
        if mesh_split && count < 2 {
            return Err("The selected mesh has no disjoint pieces.".into());
        }
        if duplicate_faces && count < 2 {
            return Err("The selected mesh has no duplicate faces at the given tolerance.".into());
        }
        if extracting_nonmanifold && count == 0 {
            return Err("No mesh faces match the non-manifold edge options.".into());
        }
        if count > 256 {
            return Err("The command can select at most 256 results. Use the graph component for larger lists.".into());
        }
        if count > 1 || planar_regions || extracting_nonmanifold {
            recipe.param(result, "__preview", ParamValue::Bool(false));
            results.clear();
            let result_group = if mesh_face_extraction {
                crate::viewport::groups::parent(&trial, result)
            } else {
                None
            };
            for index in 0..count {
                let item = recipe.add("list_item");
                recipe.wire(result, item, 0);
                if let Some(layer) = result_layers.get(&result) {
                    recipe.param(item, LAYER_MEMBERSHIP, ParamValue::Text(layer.to_hex()));
                }
                if boolean_split || mesh_face_extraction {
                    let label = match (duplicate_faces, extracting_nonmanifold, index) {
                        (_, true, i) if i + 1 == count => "Non-manifold faces",
                        (_, true, _) | (true, _, 0) => "Remaining faces",
                        (true, _, _) => "Duplicate faces",
                        (_, _, 0) => "Outside cutter",
                        (_, _, _) => "Inside cutter",
                    };
                    recipe.param(item, "label", ParamValue::Text(label.into()));
                }
                if let Some(group) = result_group {
                    recipe
                        .ops
                        .push(crate::viewport::groups::set_membership(item, Some(group)));
                }
                if index > 0 {
                    recipe.number(
                        item,
                        1,
                        index as f64,
                        if planar_regions || curve_boolean {
                            "region index"
                        } else if mesh_parts {
                            "piece index"
                        } else {
                            "segment index"
                        },
                    );
                }
                results.insert(item);
            }
        }
        Some(count)
    } else {
        None
    };
    let descriptions: Vec<_> = results
        .iter()
        .take(3)
        .filter_map(|id| evaluated.outputs.get(id))
        .flat_map(|values| values.iter().map(Value::describe))
        .collect();
    let message = if let Some(count) = listed_result_count {
        let label = if planar_regions {
            "planar surface(s)"
        } else if intersect {
            "intersection object(s)"
        } else if mesh_parts {
            "mesh part(s)"
        } else {
            "result curve(s)"
        };
        format!("{}: {count} {label}", spec.name)
    } else {
        format!("{}: {}", spec.name, descriptions.join(" · "))
    };
    recipe.layout(doc);
    doc.end_gesture();
    doc.apply_ops(recipe.ops)?;
    Ok(CommandResult {
        selection: results,
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantis_chain::Identity;
    use mantis_kernel::Vec3;

    fn doc() -> Document {
        Document::new(Identity::from_secret_hex("command test", &"19".repeat(32)).unwrap())
    }

    #[test]
    fn compact_palette_keeps_the_entry_and_run_button_on_screen() {
        use egui::{Event, Modifiers, PointerButton};

        for size in [egui::vec2(320.0, 540.0), egui::vec2(844.0, 390.0)] {
            let ctx = egui::Context::default();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let mut document = doc();
            let mut viewport = crate::viewport::ViewportPanel::new();
            let empty = BTreeSet::new();
            let mut palette = CommandPalette::default();
            palette.show();
            let mut frame = |events| {
                let mut command = None;
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                };
                let output = ctx.run(input, |ctx| {
                    command = palette.ui(ctx, &mut document, &empty, &empty, &mut viewport);
                });
                (output, command)
            };

            // The first pass measures the unfiltered list, the second centers
            // the window, and the next records widgets at that final position.
            for _ in 0..3 {
                frame(vec![]);
            }
            let window = ctx
                .memory(|m| m.area_rect(egui::Id::new("mantis_commands_compact")))
                .unwrap();
            assert!(screen.contains_rect(window), "{window:?} in {screen:?}");
            let focus = ctx.memory(|m| m.focused()).expect("focused command entry");
            let entry = ctx.read_response(focus).unwrap().rect;
            assert!(
                window.contains_rect(entry),
                "{entry:?} in {window:?} on {screen:?}"
            );
            assert!(entry.width() > 150.0);

            let (output, _) = frame(vec![Event::Text("Circle 5".into())]);
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == "Run" => {
                        let bounds = text.visual_bounding_rect();
                        assert!(shape.clip_rect.contains_rect(bounds));
                        Some(bounds.center())
                    }
                    _ => None,
                })
                .expect("visible Run button");
            let click = |pressed| Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            };
            frame(vec![Event::PointerMoved(pos), click(true)]);
            let (_, result) = frame(vec![click(false)]);
            assert!(!result
                .expect("Run should create a circle")
                .selection
                .is_empty());
        }
    }

    #[test]
    fn command_created_parameters_follow_the_shared_agent_schema() {
        let mut d = doc();
        for command in ["Circle 5", "Line 0 0 0 1 2 3"] {
            execute(&mut d, &BTreeSet::new(), command).unwrap();
        }
        let registry = mantis_graph::Registry::standard();
        for node in d.graph.nodes.values() {
            registry
                .validate_parameters(&node.type_name, &node.params)
                .unwrap();
        }
    }
    fn run(doc: &mut Document, selection: &BTreeSet<NodeId>, input: &str) -> BTreeSet<NodeId> {
        execute(doc, selection, input).unwrap().selection
    }
    fn first(doc: &mut Document, ids: &BTreeSet<NodeId>) -> Value {
        doc.evaluate();
        doc.last_eval.outputs[ids.first().unwrap()][0].clone()
    }

    #[test]
    fn annotation_dots_keep_their_text_and_anchor_across_edits_and_undo() {
        use mantis_graph::AnnotationDot;

        let mut document = doc();
        let empty = BTreeSet::new();
        assert!(execute(&mut document, &empty, "Dot inf 0 0 Bad").is_err());
        assert!(execute(&mut document, &empty, "Dot 0 0 0").is_err());
        assert!(document.graph.nodes.is_empty());
        let label = run(&mut document, &empty, "_Dot 1,2,3 검토, 필요");
        let expected =
            |anchor, text| Value::AnnotationDot(AnnotationDot::new(anchor, text).unwrap());
        let anchor = Vec3::new(1.0, 2.0, 3.0);
        assert_eq!(first(&mut document, &label), expected(anchor, "검토, 필요"));
        let same = run(&mut document, &label, "SetDotText ,check here");
        assert_eq!(same, label);
        assert_eq!(
            first(&mut document, &label),
            expected(anchor, ",check here")
        );
        let moved = run(&mut document, &label, "Copy -2 0 5");
        let moved_anchor = Vec3::new(-1.0, 2.0, 8.0);
        assert_eq!(
            first(&mut document, &moved),
            expected(moved_anchor, ",check here")
        );
        let edited = run(&mut document, &moved, "SetDotText Only the copy");
        assert_eq!(
            first(&mut document, &edited),
            expected(moved_anchor, "Only the copy")
        );
        assert_eq!(
            first(&mut document, &label),
            expected(anchor, ",check here")
        );
        document.undo_pending().unwrap();
        assert_eq!(
            first(&mut document, &moved),
            expected(moved_anchor, ",check here")
        );
        document.redo_pending().unwrap();
        assert_eq!(
            first(&mut document, &edited),
            expected(moved_anchor, "Only the copy")
        );
    }

    #[test]
    fn text_object_solid_keeps_the_hole_and_extrudes_along_the_construction_plane() {
        let mut document = doc();
        let empty = BTreeSet::new();
        let plane = mantis_kernel::Plane {
            origin: Vec3::ZERO,
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let result = execute_viewport_command(
            &mut document,
            &empty,
            "TextObject Solid 2 -0.5 4 0 0 | O",
            plane,
            None,
        )
        .unwrap()
        .selection;
        let Value::List(items) = first(&mut document, &result) else {
            panic!("expected one list of extruded glyph regions");
        };
        let [Value::Mesh(mesh)] = items.as_slice() else {
            panic!("expected a single solid with a hole");
        };
        let topology = mantis_kernel::solid::check_mesh_topology(mesh, 1e-7).unwrap();
        assert_eq!(topology.boundary_edges, 0);
        assert!(!topology.has_integrity_issues());
        assert!(mesh.volume() > 0.0);
        assert!((mesh.bbox().min.x - 3.5).abs() < 1e-9);
        assert!((mesh.bbox().max.x - 4.0).abs() < 1e-9);
        document.undo_pending().unwrap();
        assert!(document.graph.nodes.is_empty());
    }

    #[test]
    fn text_object_surface_keeps_the_hole_and_its_editable_boundaries() {
        let mut document = doc();
        let empty = BTreeSet::new();
        let original = document.graph.clone();
        let result = run(&mut document, &empty, "TextObject Surface 2 0 0 0 | O");
        assert_eq!(result.len(), 1);
        let node = &document.graph.nodes[result.first().unwrap()];
        assert_eq!(node.type_name, "planar_srf_regions");
        let Value::List(parts) = first(&mut document, &result) else {
            panic!("expected a filled planar glyph");
        };
        let [Value::Mesh(fill)] = parts.as_slice() else {
            panic!("expected one ring mesh");
        };
        let glyph = crate::text_outline::glyph_curves(
            "O",
            Vec3::ZERO,
            2.0,
            mantis_kernel::Plane::world_xy(),
        )
        .unwrap();
        let outer_area = glyph[0]
            .iter()
            .map(|curve| {
                mantis_kernel::ops::planar_surface(curve, 64)
                    .unwrap()
                    .area()
            })
            .fold(0.0_f64, f64::max);
        assert!(fill.area() > 0.0 && fill.area() < outer_area * 0.9);
        assert_eq!(
            document
                .graph
                .nodes
                .values()
                .filter(|node| { node.type_name == "imported_geometry" && !node.preview() })
                .count(),
            2
        );
        document.undo_pending().unwrap();
        assert_eq!(document.graph, original);
    }

    #[test]
    fn text_object_records_editable_closed_curves_in_one_undo_step() {
        let mut document = doc();
        let empty = BTreeSet::new();
        let original = document.graph.clone();
        assert!(execute(&mut document, &empty, "TextObject 2 0 0 0 | 🛰").is_err());
        assert_eq!(document.graph, original);
        let created = run(&mut document, &empty, "TextObject 2 1 2 3 | O");
        assert_eq!(created.len(), 2);
        for &node in &created {
            let Value::Curve(curve) = first(&mut document, &BTreeSet::from([node])) else {
                panic!("expected a curve for each contour");
            };
            assert!(curve.is_closed());
            assert!((curve.bbox().min.z - 3.0).abs() < 1e-9);
        }
        let saved = document.graph.clone();
        document.undo_pending().unwrap();
        assert_eq!(document.graph, original);
        document.redo_pending().unwrap();
        assert_eq!(document.graph, saved);
    }

    #[test]
    fn planar_text_follows_the_construction_plane_and_edits_copies_independently() {
        let mut document = doc();
        let empty = BTreeSet::new();
        assert!(execute(&mut document, &empty, "Text 0 1 2 3 | Invalid").is_err());
        assert!(document.graph.nodes.is_empty());
        let plane = mantis_kernel::Plane {
            origin: Vec3::new(3.0, 4.0, 5.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let original = execute_viewport_command(
            &mut document,
            &empty,
            "Text 2 1 2 3 | 검토 | A",
            plane,
            None,
        )
        .unwrap()
        .selection;
        let Value::PlanarText(text) = first(&mut document, &original) else {
            panic!("expected planar text");
        };
        assert_eq!(text.origin, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(text.right, Vec3::Y * 2.0);
        assert_eq!(text.up, Vec3::Z * 2.0);
        assert_eq!(&*text.text, "검토 | A");
        let copy = run(&mut document, &original, "Copy 4 0 0");
        let edit = run(&mut document, &copy, "SetText 검사 완료");
        let Value::PlanarText(changed) = first(&mut document, &edit) else {
            panic!("expected edited planar text");
        };
        assert_eq!(changed.origin, text.origin + Vec3::X * 4.0);
        assert_eq!(changed.up, text.up);
        assert_eq!(&*changed.text, "검사 완료");
        assert_eq!(
            first(&mut document, &original),
            Value::PlanarText(text.clone())
        );
        document.undo_pending().unwrap();
        let Value::PlanarText(copied) = first(&mut document, &copy) else {
            panic!("expected original copy");
        };
        assert_eq!(copied.text, text.text);
    }

    #[test]
    fn leaders_preserve_point_order_and_edit_only_the_selected_copy() {
        let mut document = doc();
        let empty = BTreeSet::new();
        assert!(execute(&mut document, &empty, "Leader 0 0 0 0 0 0 | Invalid").is_err());
        assert!(document.graph.nodes.is_empty());
        let original = run(
            &mut document,
            &empty,
            "Leader 0 0 0 1 2 0 3 2 0 | 검토, 필요 | Edge 1",
        );
        let Value::LeaderAnnotation(leader) = first(&mut document, &original) else {
            panic!("expected leader annotation");
        };
        assert_eq!(
            leader.points(),
            &[
                Vec3::ZERO,
                Vec3::new(1.0, 2.0, 0.0),
                Vec3::new(3.0, 2.0, 0.0)
            ]
        );
        assert_eq!(&*leader.text, "검토, 필요 | Edge 1");
        let copied = run(&mut document, &original, "Copy 0 0 4");
        let edited = run(&mut document, &copied, "SetLeaderText Review copy");
        let Value::LeaderAnnotation(copy) = first(&mut document, &edited) else {
            panic!("expected copied leader annotation");
        };
        assert_eq!(copy.points()[0], Vec3::Z * 4.0);
        assert_eq!(&*copy.text, "Review copy");
        assert_eq!(
            first(&mut document, &original),
            Value::LeaderAnnotation(leader)
        );
        document.undo_pending().unwrap();
        let Value::LeaderAnnotation(copy) = first(&mut document, &copied) else {
            panic!("expected undo to restore the copy");
        };
        assert_eq!(&*copy.text, "검토, 필요 | Edge 1");
    }

    #[test]
    fn aligned_dimensions_measure_in_3d_and_update_after_scaling() {
        let mut document = doc();
        let empty = BTreeSet::new();
        for input in [
            "DimAligned 0 0 0 0 0 0 0 0 1",
            "DimAligned 0 0 0 0 0 1 0 0 2",
        ] {
            assert!(execute(&mut document, &empty, input).is_err());
        }
        assert!(document.graph.nodes.is_empty());
        let original = run(&mut document, &empty, "DimAligned 1 2 3 4 6 3 1 2 5");
        let Value::AlignedDimension(dimension) = first(&mut document, &original) else {
            panic!("expected aligned dimension");
        };
        assert_eq!(dimension.length(), 5.0);
        assert_eq!(
            dimension.extension_ends(),
            [Vec3::new(1.0, 2.0, 5.0), Vec3::new(4.0, 6.0, 5.0)]
        );
        let scaled = run(&mut document, &original, "Scale 2");
        let Value::AlignedDimension(scaled_dimension) = first(&mut document, &scaled) else {
            panic!("expected scaled dimension");
        };
        assert_eq!(scaled_dimension.length(), 10.0);
        document.undo_pending().unwrap();
        assert_eq!(
            first(&mut document, &original),
            Value::AlignedDimension(dimension)
        );
    }

    #[test]
    fn linear_dimensions_project_to_the_chosen_construction_plane_axis() {
        use mantis_graph::DimensionAxis;

        let mut document = doc();
        let empty = BTreeSet::new();
        let horizontal = run(&mut document, &empty, "Dim 0 0 1 3 4 2 1 7 9");
        let Value::AlignedDimension(dimension) = first(&mut document, &horizontal) else {
            panic!("expected linear dimension");
        };
        assert_eq!(dimension.axis(), Some(DimensionAxis::Horizontal));
        assert_eq!(dimension.length(), 3.0);
        assert_eq!(
            dimension.extension_ends(),
            [Vec3::new(0.0, 7.0, 0.0), Vec3::new(3.0, 7.0, 0.0)]
        );
        let plane = mantis_kernel::Plane {
            origin: Vec3::new(10.0, 10.0, 10.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let vertical = execute_viewport_command(
            &mut document,
            &empty,
            "Dim Vertical 18 10 10 20 13 14 19 16 13",
            plane,
            None,
        )
        .unwrap()
        .selection;
        let Value::AlignedDimension(dimension) = first(&mut document, &vertical) else {
            panic!("expected CPlane dimension");
        };
        assert_eq!(dimension.axis(), Some(DimensionAxis::Vertical));
        assert_eq!(dimension.length(), 4.0);
        assert_eq!(
            dimension.extension_ends(),
            [Vec3::new(10.0, 16.0, 10.0), Vec3::new(10.0, 16.0, 14.0)]
        );
        let rotated = run(&mut document, &vertical, "Rotate 90");
        let Value::AlignedDimension(rotated) = first(&mut document, &rotated) else {
            panic!("expected rotated dimension");
        };
        assert!((rotated.length() - 4.0).abs() < 1e-10);
        assert_eq!(rotated.axis(), Some(DimensionAxis::Vertical));
    }

    #[test]
    fn continued_dimensions_share_endpoints_and_commit_as_one_edit() {
        use mantis_graph::DimensionAxis;

        let mut document = doc();
        let empty = BTreeSet::new();
        let original = document.graph.clone();
        let invalid = "Dim Horizontal Continue 0 0 0 3 0 0 0 2 0 3 1 0";
        assert!(execute(&mut document, &empty, invalid).is_err());
        assert_eq!(document.graph, original);

        let plane = Plane {
            origin: Vec3::new(10.0, 20.0, 30.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let selected = execute_viewport_command(
            &mut document,
            &empty,
            "Dim Continue Vertical 10 20 30 10 22 33 10 26 32 10 24 38",
            plane,
            None,
        )
        .unwrap()
        .selection;
        assert_eq!(selected.len(), 2);
        let mut dimensions = Vec::new();
        for id in selected {
            let Value::AlignedDimension(dimension) = first(&mut document, &BTreeSet::from([id]))
            else {
                panic!("expected an editable linear dimension");
            };
            dimensions.push(dimension);
        }
        dimensions.sort_by(|a, b| a.start.z.total_cmp(&b.start.z));
        let [first, second]: [mantis_graph::AlignedDimension; 2] = dimensions.try_into().unwrap();
        assert_eq!(first.axis(), Some(DimensionAxis::Vertical));
        assert_eq!(second.axis(), first.axis());
        assert_eq!([first.length(), second.length()], [3.0, 5.0]);
        assert_eq!(first.end, second.start);
        assert_eq!(first.extension_ends()[1], second.extension_ends()[0]);
        assert_eq!(second.extension_ends()[1], Vec3::new(10.0, 26.0, 38.0));
        let finished = document.graph.clone();
        document.undo_pending().unwrap();
        assert_eq!(document.graph, original);
        document.redo_pending().unwrap();
        assert_eq!(document.graph, finished);
    }

    #[test]
    fn baseline_dimensions_use_one_editable_datum_and_step_away_from_the_model() {
        let mut document = doc();
        let plane = Plane {
            origin: Vec3::new(10.0, 20.0, 30.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let selection = execute_viewport_command(
            &mut document,
            &BTreeSet::new(),
            "Dim Baseline Horizontal 10 20 30 10 23 30 10 20 28 10 28 31",
            plane,
            None,
        )
        .unwrap()
        .selection;
        assert_eq!(selection.len(), 2);
        let input_links = |port| {
            document
                .graph
                .edges
                .iter()
                .filter(|edge| selection.contains(&edge.to.0) && edge.to.1 == port)
                .map(|edge| edge.from)
                .collect::<BTreeSet<_>>()
        };
        assert_eq!(input_links(0).len(), 1);
        assert_eq!(input_links(2).len(), 2);
        let mut dimensions = selection
            .into_iter()
            .map(|id| {
                let Value::AlignedDimension(dimension) =
                    first(&mut document, &BTreeSet::from([id]))
                else {
                    panic!("expected baseline dimension")
                };
                dimension
            })
            .collect::<Vec<_>>();
        dimensions.sort_by(|a, b| a.length().total_cmp(&b.length()));
        assert_eq!(dimensions[0].length(), 3.0);
        assert_eq!(dimensions[1].length(), 8.0);
        assert_eq!(dimensions[0].start, plane.origin);
        assert_eq!(dimensions[1].start, plane.origin);
        assert_eq!(
            dimensions[0].extension_ends()[0],
            Vec3::new(10.0, 20.0, 28.0)
        );
        assert_eq!(
            dimensions[1].extension_ends()[0],
            Vec3::new(10.0, 20.0, 26.0)
        );
        document.undo_pending().unwrap();
        assert!(document.graph.nodes.is_empty());
    }

    #[test]
    fn rotated_dimension_measures_along_a_turned_construction_plane_axis() {
        let mut document = doc();
        let empty = BTreeSet::new();
        let plane = Plane {
            origin: Vec3::new(1.0, 2.0, 3.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let selection = execute_viewport_command(
            &mut document,
            &empty,
            "DimRotated 90 10 2 3 11 5 7 12 0 4",
            plane,
            None,
        )
        .unwrap()
        .selection;
        let Value::AlignedDimension(result) = first(&mut document, &selection) else {
            panic!("expected a rotated editable dimension");
        };
        assert!((result.length() - 4.0).abs() < 1e-9);
        let [start, end] = result.extension_ends();
        assert!(start.distance(Vec3::new(1.0, 0.0, 3.0)) < 1e-9);
        assert!(end.distance(Vec3::new(1.0, 0.0, 7.0)) < 1e-9);
        let before = document.graph.clone();
        assert!(execute(&mut document, &empty, "DimRotated NaN 0 0 0 3 4 0 0 2 0").is_err());
        assert_eq!(document.graph, before);
    }

    #[test]
    fn ordinate_labels_offer_distances_and_signed_coordinates() {
        let mut document = doc();
        let empty = BTreeSet::new();
        let distance = run(&mut document, &empty, "DimOrdinate X -4 3 0 -3 7 0");
        let signed = run(&mut document, &empty, "DimOrdinate Signed Y 4 -3 0 8 -2 0");
        let moved = run(&mut document, &distance, "Move 2 0 1");
        for (selection, coordinate, label) in [
            (distance, -4.0, 4.0),
            (signed, -3.0, -3.0),
            (moved, -4.0, 4.0),
        ] {
            let Value::OrdinateDimension(dimension) = first(&mut document, &selection) else {
                panic!("expected an ordinate dimension");
            };
            assert_eq!(dimension.coordinate(), coordinate);
            assert_eq!(dimension.label_coordinate(), label);
        }
        let visibility = crate::viewport::ObjectVisibility::default();
        let (dxf, omitted) = visible_dxf(&mut document, &visibility).unwrap();
        assert_eq!(omitted, 0);
        assert!(dxf.contains("1\n4\n") && dxf.contains("1\n-3\n"), "{dxf}");
        let drawing = mantis_kernel::dxf::read_ascii(dxf.as_bytes()).unwrap();
        assert_eq!(
            drawing
                .entities
                .iter()
                .filter(|entity| matches!(
                    entity.geometry,
                    mantis_kernel::dxf::DxfGeometry::OrdinateDimension(_)
                ))
                .count(),
            2
        );
    }

    #[test]
    fn ordinate_dimension_commands_keep_their_datum_when_moved() {
        let mut document = doc();
        let plane = Plane {
            origin: Vec3::new(10.0, 10.0, 10.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let selected = execute_viewport_command(
            &mut document,
            &BTreeSet::new(),
            "DimOrdinate YDatum 18 7 12 22 5 17",
            plane,
            None,
        )
        .unwrap()
        .selection;
        let Value::OrdinateDimension(original) = first(&mut document, &selected) else {
            panic!("expected an ordinate dimension");
        };
        assert_eq!(original.axis_name(), "Y");
        assert_eq!(original.coordinate(), 2.0);
        assert_eq!(original.feature, mantis_kernel::Vec3::new(10.0, 7.0, 12.0));
        let moved = run(&mut document, &selected, "Move 2 0 4");
        let Value::OrdinateDimension(moved) = first(&mut document, &moved) else {
            panic!("expected a moved ordinate dimension");
        };
        assert_eq!(moved.coordinate(), original.coordinate());
        assert_eq!(
            moved.plane.origin,
            mantis_kernel::Vec3::new(12.0, 10.0, 14.0)
        );
    }

    #[test]
    fn radial_dimensions_follow_their_source_radius_and_undo_independently() {
        let mut document = doc();
        let circle = run(&mut document, &BTreeSet::new(), "Circle 3");
        assert!(execute(&mut document, &circle, "DimRadius 0 0 2").is_err());
        let radius = run(&mut document, &circle, "DimRadius 5 0 2");
        let diameter = run(&mut document, &circle, "DimDiameter 0 6 0");
        let length = |value| {
            let Value::RadialDimension(dimension) = value else {
                panic!("expected radial dimension")
            };
            dimension.length()
        };
        assert_eq!(length(first(&mut document, &radius)), 3.0);
        assert_eq!(length(first(&mut document, &diameter)), 6.0);
        let node = *circle.first().unwrap();
        let slider = document
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (node, 1))
            .unwrap()
            .from
            .0;
        document
            .apply_ops(vec![GraphOp::SetParam {
                id: slider,
                key: "value".into(),
                value: ParamValue::Number(5.0),
            }])
            .unwrap();
        assert_eq!(length(first(&mut document, &radius)), 5.0);
        assert_eq!(length(first(&mut document, &diameter)), 10.0);
        document.undo_pending().unwrap();
        assert_eq!(length(first(&mut document, &diameter)), 6.0);
        assert!(document.graph.nodes[&node].preview());
    }

    #[test]
    fn angular_dimension_creates_one_edit_and_accepts_points_or_arc() {
        let mut document = doc();
        let empty = BTreeSet::new();
        assert!(execute(
            &mut document,
            &empty,
            "DimAngle Points 0 0 0 1 0 0 2 0 0 0 3 0"
        )
        .is_err());
        assert!(document.graph.nodes.is_empty());
        let points = run(
            &mut document,
            &empty,
            "DimAngle Points 0 0 0 3 0 0 0 3 0 -4 -4 0",
        );
        let Value::AngularDimension(dimension) = first(&mut document, &points) else {
            panic!("expected points dimension");
        };
        assert!((dimension.radians().to_degrees() - 270.0).abs() < 1e-10);
        document.undo_pending().unwrap();
        assert!(document.graph.nodes.is_empty());
        let arc = run(&mut document, &empty, "Arc 5 0 120");
        let id = run(&mut document, &arc, "DimAngle 8 2 0");
        let Value::AngularDimension(dimension) = first(&mut document, &id) else {
            panic!("expected associative angle dimension");
        };
        assert!((dimension.radians().to_degrees() - 120.0).abs() < 1e-10);
        assert!(document.graph.nodes[arc.first().unwrap()].preview());
    }

    #[test]
    fn line_angle_dimension_keeps_both_source_connections() {
        let mut document = doc();
        let empty = BTreeSet::new();
        let mut sources = run(&mut document, &empty, "Line 2 0 0 6 0 0");
        sources.extend(run(&mut document, &empty, "Line 2 2 0 5 5 0"));
        let result = run(&mut document, &sources, "DimAngle -1 4 0");
        let Value::AngularDimension(dimension) = first(&mut document, &result) else {
            panic!("expected a line angle dimension");
        };
        assert!((dimension.radians().to_degrees() - 135.0).abs() < 1e-10);
        let id = *result.first().unwrap();
        let inputs = document
            .graph
            .edges
            .iter()
            .filter(|edge| edge.to.0 == id && edge.to.1 < 2)
            .map(|edge| edge.from.0)
            .collect::<BTreeSet<_>>();
        assert_eq!(inputs, sources);
        document.undo_pending().unwrap();
        assert!(!document.graph.nodes.contains_key(&id));
        assert!(sources
            .iter()
            .all(|source| document.graph.nodes[source].preview()));
    }

    #[test]
    fn block_instances_share_live_geometry_and_apply_placement_about_the_base() {
        let mut d = doc();
        let line = run(&mut d, &BTreeSet::new(), "Line 1 2 0 3 2 0");
        let solid = run(&mut d, &BTreeSet::new(), "Box 1 2 3");
        let members: BTreeSet<_> = line.union(&solid).copied().collect();
        let initial = run(&mut d, &members, "Block 1 2 0 Test Bracket");
        let placed = run(
            &mut d,
            &BTreeSet::new(),
            "Insert 11 2 0 test bracket Rotation=90 Scale=2",
        );
        let definition = d
            .graph
            .nodes
            .values()
            .find(|node| node.type_name == "block_definition")
            .unwrap()
            .id;
        for id in initial.union(&placed) {
            assert!(d
                .graph
                .edges
                .iter()
                .any(|edge| edge.from == (definition, 0) && edge.to == (*id, 0)));
        }
        assert!(members.iter().all(|id| !d.graph.nodes[id].preview()));
        assert!(!d.graph.nodes[&definition].preview());

        fn line_ends(doc: &mut Document, instance: &BTreeSet<NodeId>) -> [Vec3; 2] {
            let Value::List(items) = first(doc, instance) else {
                panic!("expected one block instance as a geometry list")
            };
            assert_eq!(items.len(), 2);
            let curve = items
                .iter()
                .find_map(|value| match value {
                    Value::Curve(curve) => Some(curve),
                    _ => None,
                })
                .unwrap();
            [curve.point_at(0.0), curve.point_at(1.0)]
        }

        assert_eq!(
            line_ends(&mut d, &initial),
            [Vec3::new(1.0, 2.0, 0.0), Vec3::new(3.0, 2.0, 0.0)]
        );
        let [start, end] = line_ends(&mut d, &placed);
        assert!(start.distance(Vec3::new(11.0, 2.0, 0.0)) < 1e-9);
        assert!(end.distance(Vec3::new(11.0, 6.0, 0.0)) < 1e-9);
        let end_point = d
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (*line.first().unwrap(), 1))
            .unwrap()
            .from
            .0;
        let x_coordinate = d
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (end_point, 0))
            .unwrap()
            .from
            .0;
        d.apply_ops(vec![GraphOp::SetParam {
            id: x_coordinate,
            key: "value".into(),
            value: ParamValue::Number(4.0),
        }])
        .unwrap();
        assert_eq!(line_ends(&mut d, &initial)[1], Vec3::new(4.0, 2.0, 0.0));
        assert!(line_ends(&mut d, &placed)[1].distance(Vec3::new(11.0, 8.0, 0.0)) < 1e-9);

        let graph = d.graph.clone();
        assert!(execute(&mut d, &placed, "Block 0 0 0 test bracket").is_err());
        assert_eq!(d.graph, graph);
    }

    #[test]
    fn fill_mesh_hole_can_close_the_last_boundary_without_a_guide() {
        let mut d = doc();
        let profile = run(&mut d, &BTreeSet::new(), "Line 3 0 0 3 0 5");
        let cylinder = run(&mut d, &profile, "Revolve 360");
        let original = d.graph.clone();
        let error = execute(&mut d, &cylinder, "FillMeshHole")
            .err()
            .expect("two open boundaries require a guide point");
        assert!(error.contains("multiple holes"));
        assert_eq!(d.graph, original);

        let partial = run(&mut d, &cylinder, "FillMeshHole 3 0 5");
        let Value::Mesh(open) = first(&mut d, &partial) else {
            panic!("expected a partially filled mesh")
        };
        assert!(
            mantis_kernel::solid::check_mesh(&open, 1e-7)
                .unwrap()
                .boundary_edges
                > 0
        );
        let closed = run(&mut d, &partial, "FillMeshHole");
        let Value::Mesh(closed) = first(&mut d, &closed) else {
            panic!("expected a closed mesh")
        };
        mantis_kernel::solid::validate_closed(&closed, 1e-7).unwrap();
    }

    #[test]
    fn extract_points_keeps_the_source_and_undoes_as_one_edit() {
        let mut d = doc();
        let mesh = run(&mut d, &BTreeSet::new(), "Box 2 3 4");
        let original = d.graph.clone();
        let results = run(&mut d, &mesh, "ExtractPt");
        let Value::List(points) = first(&mut d, &results) else {
            panic!("expected extracted mesh points");
        };
        assert_eq!(points.len(), 8);
        assert!(d.graph.nodes[mesh.first().unwrap()].preview());
        assert!(d.graph.nodes[results.first().unwrap()].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);
    }

    #[test]
    fn corner_surface_uses_coordinates_or_selected_points_in_one_edit() {
        let mut d = doc();
        let empty = BTreeSet::new();
        let output = run(&mut d, &empty, "SrfPt 0 0 0 4 0 0 4 2 2 0 2 0");
        let value = first(&mut d, &output);
        let mesh = value.as_mesh().unwrap();
        assert!(mesh
            .positions
            .iter()
            .any(|point| point.distance(mantis_kernel::Vec3::new(2.0, 1.0, 0.5)) < 1e-12));
        d.undo_pending().unwrap();
        let points = ["Point 0 0 0", "Point 4 0 0", "Point 0 2 0"]
            .into_iter()
            .flat_map(|text| run(&mut d, &empty, text))
            .collect();
        let before = d.graph.clone();
        let output = run(&mut d, &points, "SrfPt");
        assert!((first(&mut d, &output).as_mesh().unwrap().area() - 4.0).abs() < 1e-12);
        assert!(points.iter().all(|point| d.graph.nodes[point].preview()));
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
        assert!(execute(&mut d, &empty, "SrfPt 0 0 0 4 2 0 4 0 0 0 2 0").is_err());
        assert_eq!(d.graph, before);
    }

    #[test]
    fn control_grid_command_accepts_coordinates_and_an_ordered_point_selection() {
        let mut d = doc();
        let empty = BTreeSet::new();
        let original = d.graph.clone();
        let linear = run(
            &mut d,
            &empty,
            "SrfControlPtGrid 3 2 1 1 0 0 0 2 0 2 4 0 0 0 2 0 2 2 4 4 2 0",
        );
        assert_eq!(
            first(&mut d, &linear).as_mesh().unwrap().positions[144].z,
            3.0
        );
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);
        let output = run(
            &mut d,
            &empty,
            "SrfControlPtGrid 3 2 2 1 0 0 0 2 0 2 4 0 0 0 2 0 2 2 4 4 2 0",
        );
        assert_eq!(
            first(&mut d, &output).as_mesh().unwrap().positions[144].z,
            1.5
        );
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);

        let points = ["Point 0 0 0", "Point 4 0 0", "Point 0 2 0", "Point 4 2 0"]
            .into_iter()
            .flat_map(|text| run(&mut d, &empty, text))
            .collect();
        let before = d.graph.clone();
        let selected = run(&mut d, &points, "SrfControlPtGrid 2 2 1 1");
        assert!((first(&mut d, &selected).as_mesh().unwrap().area() - 8.0).abs() < 1e-10);
        assert!(points.iter().all(|point| d.graph.nodes[point].preview()));
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
        assert!(execute(&mut d, &points, "SrfControlPtGrid 3 2 2 1").is_err());
        assert!(execute(&mut d, &empty, "SrfControlPtGrid 2 2 1 1 0 0 0").is_err());
        assert_eq!(d.graph, before);
    }

    #[test]
    fn point_grid_command_interpolates_the_coordinates_in_one_edit() {
        let mut d = doc();
        let empty = BTreeSet::new();
        let original = d.graph.clone();
        let output = run(
            &mut d,
            &empty,
            "SrfPtGrid 3 2 2 1 0 0 0 2 0 2 4 0 0 0 2 0 2 2 4 4 2 0",
        );
        let value = first(&mut d, &output);
        let mesh = value.as_mesh().unwrap();
        assert!((mesh.positions[144].z - 3.0).abs() < 1e-12);
        assert!(mesh.positions[280].distance(Vec3::new(2.0, 2.0, 4.0)) < 1e-12);
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);
    }

    #[test]
    fn remove_knot_relinks_the_curve_as_one_undoable_operation() {
        let mut d = doc();
        let base = run(&mut d, &BTreeSet::new(), "Line 0 0 0 4 0 0");
        let refined = run(&mut d, &base, "InsertKnot 0.25");
        let before = d.graph.clone();
        let id = *refined.first().unwrap();
        assert!(execute(&mut d, &refined, "RemoveKnot 0.9").is_err());
        assert_eq!(d.graph, before);
        let restored = run(&mut d, &refined, "RemoveKnot 0.25");
        let output = first(&mut d, &restored).as_curve().unwrap();
        assert_eq!(output.control_vertices().unwrap().len(), 2);
        assert_eq!(output.point_at(0.25), Vec3::X);
        assert!(!d.graph.nodes[&id].preview());
        assert!(d
            .graph
            .edges
            .iter()
            .any(|edge| { edge.from == (id, 0) && edge.to == (*restored.first().unwrap(), 0) }));
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
        d.redo_pending().unwrap();
        assert_eq!(first(&mut d, &restored).as_curve().unwrap(), output);
    }

    #[test]
    fn insert_knot_preserves_curve_shape_and_models_as_one_undoable_edit() {
        let mut d = doc();
        let input = run(&mut d, &BTreeSet::new(), "Curve 0 0 0 1 3 0 4 2 0 5 0 0");
        let source = *input.first().unwrap();
        let original = d.graph.clone();
        let original_curve = first(&mut d, &input).as_curve().unwrap();
        let output = run(&mut d, &input, "InsertKnot 0.4");
        let result = first(&mut d, &output);
        let curve = result.as_curve().unwrap();
        let mantis_kernel::Curve::Nurbs(refined) = curve.as_ref() else {
            panic!("Expected an editable NURBS curve");
        };
        assert_eq!(refined.control_points.len(), 5);
        assert!(original_curve.point_at(0.23).distance(curve.point_at(0.23)) < 1e-12);
        assert!(!d.graph.nodes[&source].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);
        run(&mut d, &input, "InsertKnot 0.4 Copy");
        assert!(d.graph.nodes[&source].preview());
        let copied = d.graph.clone();
        assert!(execute(&mut d, &input, "InsertKnot 1").is_err());
        assert_eq!(d.graph, copied);
    }

    #[test]
    fn set_control_point_moves_the_chosen_vertex_and_undoes_atomically() {
        let mut d = doc();
        let input = run(&mut d, &BTreeSet::new(), "Line 0 0 0 3 0 0");
        let source = *input.first().unwrap();
        let before = d.graph.clone();
        assert!(execute(&mut d, &input, "SetControlPoint 3 4 1 0").is_err());
        assert_eq!(d.graph, before);
        let edited = run(&mut d, &input, "SetControlPoint 2 4 1 0");
        assert!(!d.graph.nodes[&source].preview());
        let curve = first(&mut d, &edited).as_curve().unwrap();
        assert_eq!(curve.point_at(0.0), Vec3::ZERO);
        assert_eq!(curve.point_at(1.0), Vec3::new(4., 1., 0.));
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
        run(&mut d, &input, "SetControlPoint 2 4 1 0 Copy");
        assert!(d.graph.nodes[&source].preview());
    }

    #[test]
    fn fit_curve_command_preserves_closed_shape_and_copy_visibility() {
        let mut d = doc();
        let input = run(&mut d, &BTreeSet::new(), "Circle 5");
        let source = *input.first().unwrap();
        let before = d.graph.clone();
        let output = run(&mut d, &input, "FitCrv 0.02 3");
        let fitted = first(&mut d, &output).as_curve().unwrap();
        let mantis_kernel::Curve::Nurbs(spline) = fitted.as_ref() else {
            panic!("expected fitted NURBS");
        };
        assert!(fitted.is_closed());
        assert_eq!(spline.degree, 3);
        assert!(!d.graph.nodes[&source].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);

        run(&mut d, &input, "FitCrv 0.02 3 copy");
        assert!(d.graph.nodes[&source].preview());
        let copied = d.graph.clone();
        assert!(execute(&mut d, &input, "FitCrv 0 3").is_err());
        assert_eq!(d.graph, copied);
    }

    #[test]
    fn extract_control_polygon_keeps_the_source_and_creates_a_closed_polyline() {
        let mut d = doc();
        let circle = run(&mut d, &BTreeSet::new(), "Circle 2");
        let original = d.graph.clone();
        let results = run(&mut d, &circle, "ExtractControlPolygon");
        let polygon = first(&mut d, &results).as_curve().unwrap();
        let mantis_kernel::Curve::Polyline { points, closed } = polygon.as_ref() else {
            panic!("expected a control polygon");
        };
        assert!(*closed);
        assert_eq!(points.len(), 8);
        assert!(d.graph.nodes[circle.first().unwrap()].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);
    }

    #[test]
    fn ellipse_and_polygon_keep_their_radii_and_center() {
        let mut d = doc();
        let ellipse = run(&mut d, &BTreeSet::new(), "Ellipse 5 3 -2 1 4");
        let curve = first(&mut d, &ellipse).as_curve().unwrap();
        assert!(matches!(curve.as_ref(), mantis_kernel::Curve::Nurbs(_)));
        assert!(curve.is_closed());
        let bounds = curve.bbox();
        assert!(bounds.min.distance(Vec3::new(-7., -2., 4.)) < 1e-9);
        assert!(bounds.max.distance(Vec3::new(3., 4., 4.)) < 1e-9);

        let polygon = run(&mut d, &BTreeSet::new(), "Polygon 6 5 circumscribed -2 1 4");
        let curve = first(&mut d, &polygon).as_curve().unwrap();
        let mantis_kernel::Curve::Polyline { points, closed } = curve.as_ref() else {
            panic!("expected a regular polygon");
        };
        assert!(*closed);
        assert_eq!(points.len(), 6);
        let midpoint = points[0].lerp(points[5], 0.5);
        assert!(midpoint.distance(Vec3::new(3., 1., 4.)) < 1e-9);
        assert!(execute(&mut d, &BTreeSet::new(), "Polygon 2 5").is_err());
    }

    #[test]
    fn profile_commands_can_close_polylines_and_place_circles_in_world_planes() {
        let mut d = doc();
        let result = run(
            &mut d,
            &BTreeSet::new(),
            "Polyline closed 0 0 0 2 0 0 2 3 0",
        );
        let curve = first(&mut d, &result).as_curve().unwrap();
        assert!(curve.is_closed());
        assert!((curve.length() - (5.0 + 13.0_f64.sqrt())).abs() < 1e-10);
        assert!(execute(&mut d, &BTreeSet::new(), "Polyline closed 0 0 0 1 1 0").is_err());
        let result = run(&mut d, &BTreeSet::new(), "Circle 2 -2 5 1 0 1 0");
        let curve = first(&mut d, &result).as_curve().unwrap();
        let mantis_kernel::Curve::Circle { plane, radius } = curve.as_ref() else {
            panic!("expected a circle");
        };
        assert_eq!(plane.origin, Vec3::new(-2.0, 5.0, 1.0));
        assert!(plane.normal().distance(Vec3::Y) < 1e-12);
        assert_eq!(*radius, 2.0);
        assert!(execute(&mut d, &BTreeSet::new(), "Circle 2 0 0 0 0 0 0").is_err());
    }

    #[test]
    fn interpolating_recipe_resolves_open_and_closed_fit_points() {
        let mut d = doc();
        let result = run(
            &mut d,
            &BTreeSet::new(),
            "InterpCrv degree 5 knots uniform 0 0 0 2 4 1 6 0 2",
        );
        let curve = first(&mut d, &result).as_curve().unwrap();
        assert!(
            matches!(curve.as_ref(), mantis_kernel::Curve::Nurbs(spline) if spline.degree == 5)
        );
        assert!(curve.point_at(0.5).distance(Vec3::new(2.0, 4.0, 1.0)) < 1e-9);
        let result = run(
            &mut d,
            &BTreeSet::new(),
            "InterpCrv close knots uniform 0 0 0 4 0 0 3 3 0 0 2 0",
        );
        let curve = first(&mut d, &result).as_curve().unwrap();
        assert!(curve.is_closed());
        assert!(curve.point_at(0.75).distance(Vec3::new(0.0, 2.0, 0.0)) < 1e-9);
        let original = d.graph.clone();
        assert!(execute(&mut d, &BTreeSet::new(), "InterpCrv 1 1 1 1 1 1").is_err());
        assert_eq!(d.graph, original);
    }

    #[test]
    fn typed_revision_cloud_uses_existing_point_and_history_recipes() {
        let mut document = doc();
        let empty = BTreeSet::new();
        let before = document.graph.clone();
        assert!(execute(&mut document, &empty, "RevCloud Points Close 0 0 0 4 0 0").is_err());
        assert_eq!(document.graph, before);
        let cloud = run(
            &mut document,
            &empty,
            "RevCloud Points Close Angle 120 0 0 0 4 0 0 4 3 0",
        );
        let Value::Curve(value) = first(&mut document, &cloud) else {
            panic!("expected a cloud");
        };
        let mantis_kernel::Curve::PolyCurve(poly) = value.as_ref() else {
            panic!("expected a closed cloud with multiple arcs");
        };
        assert!(poly.is_closed());
        assert_eq!(poly.segments().len(), 3);
        assert!(poly.segments()[1].point_at(0.0).distance(Vec3::X * 4.0) < 1e-10);
        document.undo_pending().unwrap();
        assert_eq!(document.graph, before);
    }

    #[test]
    fn revision_cloud_target_chord_recalculates_the_arc_count() {
        let mut document = doc();
        let source = run(&mut document, &BTreeSet::new(), "Circle 5");
        let before = document.graph.clone();
        assert!(execute(&mut document, &source, "RevCloud Curve Divide 8 Length 2").is_err());
        assert!(execute(&mut document, &source, "RevCloud Curve Length 0").is_err());
        assert_eq!(document.graph, before);
        let selected = run(&mut document, &source, "RevCloud Curve Length 2 Angle 120");
        let count = |doc: &mut Document| {
            let Value::Curve(value) = first(doc, &selected) else {
                panic!("expected a cloud");
            };
            let mantis_kernel::Curve::PolyCurve(poly) = value.as_ref() else {
                panic!("expected a polycurve");
            };
            poly.segments().len()
        };
        assert_eq!(count(&mut document), 16);
        let cloud = *selected.first().unwrap();
        let target = document
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (cloud, 5))
            .unwrap()
            .from
            .0;
        document
            .apply_ops(vec![GraphOp::SetParam {
                id: target,
                key: "value".into(),
                value: ParamValue::Number(4.0),
            }])
            .unwrap();
        assert_eq!(count(&mut document), 8);
        document.undo_pending().unwrap();
        assert_eq!(count(&mut document), 16);
    }

    #[test]
    fn revision_cloud_tracks_the_original_curve_and_supports_flip() {
        let mut document = doc();
        let circle = run(&mut document, &BTreeSet::new(), "Circle 5");
        let before = document.graph.clone();
        assert!(execute(&mut document, &circle, "RevCloud Curve Divide 2").is_err());
        assert!(execute(&mut document, &circle, "RevCloud Curve Angle 45").is_err());
        assert_eq!(document.graph, before);
        let cloud = run(&mut document, &circle, "RevCloud Curve Divide 8 Angle 120");
        let shape = |doc: &mut Document| {
            let Value::Curve(value) = first(doc, &cloud) else {
                panic!("expected a revision cloud");
            };
            let mantis_kernel::Curve::PolyCurve(poly) = value.as_ref() else {
                panic!("expected a polycurve made of arcs");
            };
            assert!(poly.is_closed());
            assert_eq!(poly.segments().len(), 8);
            (poly.segments()[0].point_at(0.5).length(), value.length())
        };
        let initial = shape(&mut document);
        assert!(initial.0 > 5.0);
        assert!(document.graph.nodes[circle.first().unwrap()].preview());

        let cloud_node = *cloud.first().unwrap();
        let flip = document
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (cloud_node, 3))
            .unwrap()
            .from
            .0;
        document
            .apply_ops(vec![GraphOp::SetParam {
                id: flip,
                key: "value".into(),
                value: ParamValue::Bool(true),
            }])
            .unwrap();
        assert!(shape(&mut document).0 < 5.0);
        document.undo_pending().unwrap();
        assert_eq!(shape(&mut document), initial);

        let circle_node = *circle.first().unwrap();
        let radius = document
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (circle_node, 1))
            .unwrap()
            .from
            .0;
        document
            .apply_ops(vec![GraphOp::SetParam {
                id: radius,
                key: "value".into(),
                value: ParamValue::Number(10.0),
            }])
            .unwrap();
        let updated = shape(&mut document);
        assert!((updated.0 - initial.0 * 2.0).abs() < 1e-10);
        assert!((updated.1 - initial.1 * 2.0).abs() < 1e-10);
    }

    #[test]
    fn crosshatch_creates_both_stroke_directions_in_one_action() {
        let mut document = doc();
        let boundary = run(&mut document, &BTreeSet::new(), "Rectangle 10 8");
        let before = document.graph.clone();
        let hatch = run(&mut document, &boundary, "Hatch Cross 2 0");
        let Value::List(lines) = first(&mut document, &hatch) else {
            panic!("expected lines");
        };
        let mut horizontal = 0;
        let mut vertical = 0;
        for value in lines {
            let Value::Curve(line) = value else {
                panic!("expected a line curve");
            };
            let mantis_kernel::Curve::Line { a, b } = *line else {
                panic!("expected straight hatch strokes");
            };
            let delta = b - a;
            if delta.y.abs() < 1e-9 {
                assert!((delta.length() - 10.0).abs() < 1e-9);
                horizontal += 1;
            } else {
                assert!(delta.x.abs() < 1e-9 && (delta.length() - 8.0).abs() < 1e-9);
                vertical += 1;
            }
        }
        assert_eq!((horizontal, vertical), (3, 4));
        document.undo_pending().unwrap();
        assert_eq!(document.graph, before);
    }

    #[test]
    fn solid_hatch_keeps_its_hole_and_follows_edited_boundaries() {
        let mut document = doc();
        let empty = BTreeSet::new();
        let outer = run(&mut document, &empty, "Rectangle 10 8");
        let inner = run(&mut document, &empty, "Rectangle 4 4");
        let inner = run(&mut document, &inner, "Move 3 2 0");
        let boundaries = outer.union(&inner).copied().collect();
        let original = document.graph.clone();
        assert!(execute(&mut document, &boundaries, "Hatch Solid 1").is_err());
        assert_eq!(document.graph, original);
        let hatch = run(&mut document, &boundaries, "Hatch Solid");
        assert!(boundaries
            .iter()
            .all(|node| document.graph.nodes[node].preview()));
        let area = |doc: &mut Document| {
            let Value::List(fills) = first(doc, &hatch) else {
                panic!("expected solid fill");
            };
            let [Value::Mesh(fill)] = fills.as_slice() else {
                panic!("expected one region with a hole");
            };
            fill.area()
        };
        assert!((area(&mut document) - 64.0).abs() < 1e-9);
        let outer_node = *outer.first().unwrap();
        let width = document
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (outer_node, 1))
            .unwrap()
            .from
            .0;
        document
            .apply_ops(vec![GraphOp::SetParam {
                id: width,
                key: "value".into(),
                value: ParamValue::Number(12.0),
            }])
            .unwrap();
        assert!((area(&mut document) - 80.0).abs() < 1e-9);
        document.undo_pending().unwrap();
        assert!((area(&mut document) - 64.0).abs() < 1e-9);
    }

    #[test]
    fn hatch_lines_keep_boundaries_and_recalculate_when_spacing_changes() {
        let mut document = doc();
        let empty = BTreeSet::new();
        let outer = run(&mut document, &empty, "Rectangle 10 8");
        let inner = run(&mut document, &empty, "Rectangle 4 4");
        let inner = run(&mut document, &inner, "Move 3 2 0");
        let boundaries = outer.union(&inner).copied().collect();
        let original = document.graph.clone();
        assert!(execute(&mut document, &boundaries, "Hatch Lines 0.0001 0").is_err());
        assert_eq!(document.graph, original);
        let hatch = run(&mut document, &boundaries, "Hatch Lines 1 0");
        assert!(boundaries
            .iter()
            .all(|node| document.graph.nodes[node].preview()));
        let initial = first(&mut document, &hatch);
        let Value::List(lines) = &initial else {
            panic!("expected hatch lines");
        };
        assert_eq!(lines.len(), 11);
        let hatch_node = *hatch.first().unwrap();
        let spacing = document
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (hatch_node, 1))
            .unwrap()
            .from
            .0;
        document
            .apply_ops(vec![GraphOp::SetParam {
                id: spacing,
                key: "value".into(),
                value: ParamValue::Number(2.0),
            }])
            .unwrap();
        let Value::List(updated) = first(&mut document, &hatch) else {
            panic!("expected updated lines");
        };
        assert!(updated.len() < lines.len());
        document.undo_pending().unwrap();
        assert_eq!(first(&mut document, &hatch), initial);
    }

    #[test]
    fn planar_surface_uses_nested_selected_boundaries_as_holes() {
        let mut d = doc();
        let outer = run(&mut d, &BTreeSet::new(), "Rectangle 10 8");
        let inner = run(
            &mut d,
            &BTreeSet::new(),
            "Polyline closed 2 2 0 5 2 0 5 6 0 2 6 0",
        );
        let selected = outer.union(&inner).copied().collect();
        let result = run(&mut d, &selected, "PlanarSrf 64");
        assert_eq!(result.len(), 1);
        let mesh = first(&mut d, &result).as_mesh().unwrap();
        assert!((mesh.area() - 68.0).abs() < 1e-9);
        assert!(d
            .graph
            .nodes
            .values()
            .any(|node| node.type_name == "planar_srf_regions"));
        assert!(!d.graph.nodes[outer.first().unwrap()]
            .params
            .contains_key("__preview"));
    }

    #[test]
    fn match_command_uses_the_explicit_source_and_keeps_reference_visible() {
        let mut d = doc();
        let reference = run(&mut d, &BTreeSet::new(), "Line 3 1 0 7 1 0");
        let source = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 0 0");
        let reference_id = *reference.first().unwrap();
        let source_id = *source.first().unwrap();
        let selection = reference.union(&source).copied().collect();
        let result = execute_with_target(
            &mut d,
            &selection,
            "Match tangent end start",
            Some(source_id),
            None,
            None,
        )
        .unwrap();
        let curve = first(&mut d, &result.selection).as_curve().unwrap();
        let reference = first(&mut d, &reference).as_curve().unwrap();
        assert_eq!(curve.point_at(0.0), Vec3::ZERO);
        assert!(
            curve
                .continuity_to(&reference, mantis_kernel::ContinuityTolerance::default())
                .unwrap()
                .g1
        );
        assert!(!d.graph.nodes[&source_id].preview());
        assert!(d.graph.nodes[&reference_id].preview());
        let installed = d.graph.clone();
        assert!(execute(&mut d, &selection, "Match tangent middle").is_err());
        assert_eq!(d.graph, installed);
    }

    #[test]
    fn curve_array_copies_at_fixed_distances_and_keeps_path_visible() {
        let mut d = doc();
        let path = run(&mut d, &BTreeSet::new(), "Line 0 0 0 5 0 0");
        let object = run(&mut d, &BTreeSet::new(), "Point 2 3 0");
        let selected = path.union(&object).copied().collect();
        let path_id = *path.first().unwrap();
        let result = execute_with_target(
            &mut d,
            &selected,
            "ArrayCrv distance 2 reverse basepoint 2 3 0",
            Some(path_id),
            None,
            None,
        )
        .unwrap();
        let Value::List(copies) = first(&mut d, &result.selection) else {
            panic!("array copy list")
        };
        let points: Vec<_> = copies
            .iter()
            .map(|item| item.as_vector().unwrap())
            .collect();
        assert_eq!(
            points,
            [Vec3::new(5.0, 0.0, 0.0), Vec3::new(3.0, 0.0, 0.0), Vec3::X]
        );
        assert!(d.graph.nodes[&path_id].preview());
        assert!(!d.graph.nodes[object.first().unwrap()].preview());
        let installed = d.graph.clone();
        assert!(execute(&mut d, &selected, "ArrayCrv distance 0").is_err());
        assert_eq!(d.graph, installed);
    }

    #[test]
    fn viewport_visibility_preserves_graph_preview_and_filters_mesh_exports() {
        let mut d = doc();
        let box_node = run(&mut d, &BTreeSet::new(), "Box 1 1 1");
        let sphere = run(&mut d, &BTreeSet::new(), "Sphere 2");
        let point = run(&mut d, &BTreeSet::new(), "Point 4 4 0");
        let before = d.graph.clone();
        d.evaluate();
        let mut viewport = crate::viewport::ViewportPanel::new();
        let (selection, _) = viewport
            .change_object_visibility(&d, &sphere, "Hide", &[])
            .unwrap();
        assert!(selection.is_empty());
        viewport
            .change_object_visibility(&d, &box_node, "Isolate", &[])
            .unwrap();
        assert_eq!(d.graph, before);
        let visible_nodes = |doc: &Document, viewport: &crate::viewport::ViewportPanel| {
            crate::viewport::collect_scene(
                doc.display_graph(),
                &doc.last_eval,
                &viewport.object_visibility,
            )
            .into_iter()
            .map(|item| item.node)
            .collect::<BTreeSet<_>>()
        };
        assert_eq!(visible_nodes(&d, &viewport), box_node);
        let obj = visible_mesh_obj(&mut d, &viewport.object_visibility).unwrap();
        assert_eq!(
            obj.lines().filter(|line| line.starts_with("f ")).count(),
            12
        );
        let stl =
            visible_mesh_stl(&mut d, &viewport.object_visibility, StlEncoding::Binary).unwrap();
        assert_eq!(u32::from_le_bytes(stl[80..84].try_into().unwrap()), 12);
        assert_eq!(stl.len(), 84 + 12 * 50);
        let ascii =
            visible_mesh_stl(&mut d, &viewport.object_visibility, StlEncoding::Ascii).unwrap();
        assert_eq!(
            mantis_kernel::Mesh::from_stl(&ascii)
                .unwrap()
                .triangle_count(),
            12
        );
        assert_eq!(d.graph, before);
        let serialized = serde_json::to_string(&viewport.object_visibility).unwrap();
        viewport.object_visibility = serde_json::from_str(&serialized).unwrap();
        let new = run(&mut d, &BTreeSet::new(), "Point 8 0 0");
        d.evaluate();
        assert_eq!(
            visible_nodes(&d, &viewport),
            box_node.union(&new).copied().collect()
        );
        viewport
            .change_object_visibility(&d, &box_node, "Unisolate", &[])
            .unwrap();
        assert!(visible_nodes(&d, &viewport).contains(point.first().unwrap()));
        assert!(!visible_nodes(&d, &viewport).contains(sphere.first().unwrap()));
        viewport
            .change_object_visibility(&d, &box_node, "Show", &[])
            .unwrap();
        assert!(visible_nodes(&d, &viewport).contains(sphere.first().unwrap()));
        assert!(viewport.object_visibility.is_empty());
    }

    #[test]
    fn stl_import_inserts_one_undoable_mesh_and_rejects_truncated_input() {
        let mut d = doc();
        run(&mut d, &BTreeSet::new(), "Point 1 2 3");
        let original = d.graph.clone();
        let mesh = mantis_kernel::Mesh::box_mesh(&mantis_kernel::Plane::world_xy(), 2., 3., 4.);
        let bytes = mesh.to_binary_stl().unwrap();
        assert!(import_geometry_file(
            &mut d,
            GeometryImportFormat::Stl,
            "Box.stl",
            &bytes[..bytes.len() - 1]
        )
        .is_err());
        assert_eq!(d.graph, original);

        let result =
            import_geometry_file(&mut d, GeometryImportFormat::Stl, "Box.stl", &bytes).unwrap();
        let output = first(&mut d, &result.selection);
        let imported = output.as_mesh().unwrap();
        assert_eq!(imported.triangle_count(), 12);
        assert_eq!(imported.vertex_count(), 8);
        assert!((imported.volume() - 24.).abs() < 1e-12);
        let edited = d.graph.clone();
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);
        d.redo_pending().unwrap();
        assert_eq!(d.graph, edited);
    }

    #[test]
    fn obj_import_uses_the_mesh_record_and_preserves_workspace_on_error() {
        let mut d = doc();
        let bytes = b"v 0 0 0\nv 2 0 0\nv 2 3 0\nv 0 3 0\nf 1 2 3 4\n";
        let result =
            import_geometry_file(&mut d, GeometryImportFormat::Obj, "Panel.OBJ", bytes).unwrap();
        let output = first(&mut d, &result.selection);
        let mesh = output.as_mesh().unwrap();
        assert_eq!(mesh.triangle_count(), 2);
        assert!((mesh.area() - 6.0).abs() < 1e-12);
        let before = d.graph.clone();
        assert!(
            import_geometry_file(&mut d, GeometryImportFormat::Obj, "Invalid.obj", b"f 1 2 3")
                .is_err()
        );
        assert_eq!(d.graph, before);
        d.undo_pending().unwrap();
        assert!(d.graph.nodes.is_empty());
    }

    #[test]
    fn dxf_solid_hatch_import_preserves_the_layer_and_undo() {
        let mut document = doc();
        let input = concat!(
            "0\nSECTION\n2\nENTITIES\n0\nHATCH\n8\nCut Fill\n",
            "10\n0\n20\n0\n30\n3\n2\nSOLID\n70\n1\n91\n1\n",
            "92\n3\n72\n0\n73\n1\n93\n4\n",
            "10\n0\n20\n0\n10\n4\n20\n0\n10\n4\n20\n3\n10\n0\n20\n3\n",
            "97\n0\n75\n0\n76\n1\n98\n0\n0\nENDSEC\n0\nEOF\n",
        );
        let imported = import_geometry_file(
            &mut document,
            GeometryImportFormat::Dxf,
            "Fill.dxf",
            input.as_bytes(),
        )
        .unwrap();
        let mesh = first(&mut document, &imported.selection).as_mesh().unwrap();
        assert!((mesh.area() - 12.0).abs() < 1e-9);
        assert!(mesh
            .positions
            .iter()
            .all(|point| (point.z - 3.0).abs() < 1e-9));
        let id = *imported.selection.first().unwrap();
        let layer =
            crate::viewport::layers::membership(&document.graph, &document.graph.nodes[&id])
                .unwrap();
        assert!(crate::viewport::layers::entries(&document.graph)
            .iter()
            .any(|(id, name)| *id == layer && name == "Cut Fill"));
        document.undo_pending().unwrap();
        assert!(document.graph.nodes.is_empty());
    }

    #[test]
    fn dxf_import_adds_geometry_and_its_shared_layer_in_one_edit() {
        let mut d = doc();
        let bytes = b"0\nSECTION\n2\nENTITIES\n0\nLINE\n8\nCut\n10\n0\n20\n0\n11\n2\n21\n0\n0\nPOINT\n8\ncut\n10\n1\n20\n1\n0\nENDSEC\n0\nEOF\n";
        let result =
            import_geometry_file(&mut d, GeometryImportFormat::Dxf, "Pattern.dxf", bytes).unwrap();
        assert_eq!(result.selection.len(), 2);
        let layers = crate::viewport::layers::entries(&d.graph);
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].1, "Cut");
        for id in result.selection {
            let node = &d.graph.nodes[&id];
            assert_eq!(
                crate::viewport::layers::membership(&d.graph, node),
                Some(layers[0].0)
            );
        }
        d.undo_pending().unwrap();
        assert!(d.graph.nodes.is_empty());
    }

    #[test]
    fn dxf_round_trip_uses_new_layer_styles_and_respects_existing_layers() {
        use crate::viewport::{layers, ObjectVisibility};
        let mut d = doc();
        let existing = new_node_id();
        let mut previous = layers::definition_ops(existing, "Current".into(), (0.0, 0.0)).to_vec();
        previous.push(layers::color_op(existing, [12, 34, 56]));
        d.apply_ops(previous).unwrap();
        let bytes = concat!(
            "0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n70\n3\n",
            "0\nLAYER\n2\nCurrent\n70\n0\n62\n-3\n",
            "0\nLAYER\n2\nFinish\n70\n0\n62\n7\n420\n2113728\n",
            "0\nLAYER\n2\nHidden\n70\n1\n62\n30\n0\nENDTAB\n0\nENDSEC\n",
            "0\nSECTION\n2\nENTITIES\n0\nPOINT\n8\ncurrent\n10\n1\n20\n2\n",
            "0\nPOINT\n8\nFinish\n10\n3\n20\n4\n",
            "0\nPOINT\n8\nHidden\n10\n5\n20\n6\n0\nENDSEC\n0\nEOF\n",
        );
        let imported = import_geometry_file(
            &mut d,
            GeometryImportFormat::Dxf,
            "Layers.dxf",
            bytes.as_bytes(),
        )
        .unwrap();
        assert_eq!(imported.selection.len(), 3);
        assert!(layers::visible(&d.graph, existing));
        assert_eq!(layers::color(&d.graph, existing), Some([12, 34, 56]));
        let hidden = layers::entries(&d.graph)
            .into_iter()
            .find(|(_, name)| name == "Hidden")
            .unwrap()
            .0;
        assert!(!layers::visible(&d.graph, hidden));
        assert_eq!(layers::color(&d.graph, hidden), Some([255, 127, 0]));
        let output = visible_dxf(&mut d, &ObjectVisibility::default()).unwrap().0;
        let output = mantis_kernel::dxf::read_ascii(output.as_bytes()).unwrap();
        assert_eq!(output.entities.len(), 2);
        assert_eq!(output.layer_styles["finish"].color, Some([32, 64, 192]));
        assert_eq!(output.layer_styles["current"].color, Some([12, 34, 56]));
        assert!(!output.layer_styles.contains_key("hidden"));
        d.undo_pending().unwrap();
        assert_eq!(layers::entries(&d.graph), [(existing, "Current".into())]);
    }

    #[test]
    fn dxf_dimensions_keep_their_measurements_and_layer_when_moved() {
        let mut d = doc();
        let input = concat!(
            "0\nSECTION\n2\nENTITIES\n",
            "0\nDIMENSION\n8\nMeasures\n70\n33\n10\n-4\n20\n3\n13\n0\n23\n0\n14\n3\n24\n4\n",
            "0\nDIMENSION\n8\nMeasures\n70\n32\n10\n0\n20\n-2\n13\n0\n23\n0\n14\n3\n24\n4\n",
            "0\nENDSEC\n0\nEOF\n",
        );
        let imported = import_geometry_file(
            &mut d,
            GeometryImportFormat::Dxf,
            "Drawing.dxf",
            input.as_bytes(),
        )
        .unwrap()
        .selection;
        let original = d.graph.clone();
        let moved = run(&mut d, &imported, "Move 10 0 0");
        d.evaluate();
        let layers = crate::viewport::layers::entries(&d.graph);
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].1, "Measures");
        let mut lengths = Vec::new();
        for id in moved {
            let Value::AlignedDimension(dimension) = &d.last_eval.outputs[&id][0] else {
                panic!("expected an editable dimension");
            };
            assert_eq!(dimension.start.x, 10.0);
            assert_eq!(
                crate::viewport::layers::membership(&d.graph, &d.graph.nodes[&id]),
                Some(layers[0].0)
            );
            lengths.push(dimension.length());
        }
        lengths.sort_unstable_by(f64::total_cmp);
        assert_eq!(lengths, [3.0, 5.0]);
        let viewport = crate::viewport::ViewportPanel::new();
        let (exported, omitted) = visible_dxf(&mut d, &viewport.object_visibility).unwrap();
        assert_eq!(omitted, 0);
        assert!(exported.contains(
            "0
BLOCK_RECORD
"
        ));
        let drawing = mantis_kernel::dxf::read_ascii(exported.as_bytes()).unwrap();
        assert_eq!(drawing.entities.len(), 2);
        for entity in drawing.entities {
            assert_eq!(entity.layer, "Measures");
            let mantis_kernel::dxf::DxfGeometry::LinearDimension(annotation) = entity.geometry
            else {
                panic!("expected a DXF dimension entity");
            };
            assert_eq!(annotation.start.x, 10.0);
        }
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);
        d.undo_pending().unwrap();
        assert!(d.graph.nodes.is_empty());
    }

    #[test]
    fn radial_dxf_measurements_remain_editable_when_reexported_after_moving() {
        let mut d = doc();
        let source = b"0\nSECTION\n2\nENTITIES\n0\nDIMENSION\n8\nCircles\n70\n36\n10\n1\n20\n2\n15\n4\n25\n6\n11\n7\n21\n7\n0\nENDSEC\n0\nEOF\n";
        let radius = import_geometry_file(&mut d, GeometryImportFormat::Dxf, "Rings.dxf", source)
            .unwrap()
            .selection;
        let moved = run(&mut d, &radius, "Move 10 0 0");
        let Value::RadialDimension(dimension) = first(&mut d, &moved) else {
            panic!("expected an editable radius");
        };
        assert_eq!(dimension.length(), 5.0);
        assert_eq!(dimension.center, Vec3::new(11.0, 2.0, 0.0));
        let viewport = crate::viewport::ViewportPanel::new();
        let (dxf, omitted) = visible_dxf(&mut d, &viewport.object_visibility).unwrap();
        assert_eq!(omitted, 0);
        let drawing = mantis_kernel::dxf::read_ascii(dxf.as_bytes()).unwrap();
        assert_eq!(drawing.entities[0].layer, "Circles");
        let mantis_kernel::dxf::DxfGeometry::RadialDimension(exported) =
            &drawing.entities[0].geometry
        else {
            panic!("expected an exported radius");
        };
        assert_eq!(exported.center, dimension.center);
        assert!(exported.label.distance(dimension.label) < 1e-9);
    }

    #[test]
    fn dxf_angular_dimensions_remain_editable_and_keep_reflex_measurements() {
        let mut document = doc();
        let sample = "0\nSECTION\n2\nENTITIES\n0\nDIMENSION\n8\nAngles\n70\n37\n10\n1\n20\n1\n13\n0\n23\n4\n14\n3\n24\n0\n15\n0\n25\n0\n0\nENDSEC\n0\nEOF\n";
        let imported = import_geometry_file(
            &mut document,
            GeometryImportFormat::Dxf,
            "Angles.dxf",
            sample.as_bytes(),
        )
        .unwrap();
        let moved = run(&mut document, &imported.selection, "Move 10 0 0");
        let Value::AngularDimension(dimension) = first(&mut document, &moved) else {
            panic!("expected an editable angle");
        };
        assert_eq!(dimension.apex.x, 10.0);
        assert!((dimension.radians().to_degrees() - 270.0).abs() < 1e-9);
        let visibility = crate::viewport::ObjectVisibility::default();
        let (dxf, omitted) = visible_dxf(&mut document, &visibility).unwrap();
        assert_eq!(omitted, 0);
        let drawing = mantis_kernel::dxf::read_ascii(dxf.as_bytes()).unwrap();
        assert_eq!(drawing.entities[0].layer, "Angles");
        let mantis_kernel::dxf::DxfGeometry::AngularDimension(exported) =
            &drawing.entities[0].geometry
        else {
            panic!("expected an editable DXF angle");
        };
        assert_eq!(exported.apex, dimension.apex);
        assert!(exported.placement.distance(dimension.label()) < 1e-9);
    }

    #[test]
    fn dxf_multiline_text_is_editable_and_preserves_orientation_and_layer() {
        let mut document = doc();
        let input = "0\nSECTION\n2\nENTITIES\n0\nMTEXT\n8\nReview\n10\n1\n20\n2\n30\n3\n40\n2\n11\n0\n21\n1\n31\n0\n210\n1\n220\n0\n230\n0\n1\n한글\\PAgain\n0\nENDSEC\n0\nEOF\n";
        let original = import_geometry_file(
            &mut document,
            GeometryImportFormat::Dxf,
            "Notes.dxf",
            input.as_bytes(),
        )
        .unwrap()
        .selection;
        let Value::PlanarText(text) = first(&mut document, &original) else {
            panic!("expected imported planar text");
        };
        assert_eq!(&*text.text, "한글\nAgain");
        assert_eq!(text.origin, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!((text.right, text.up), (Vec3::Y * 2.0, Vec3::Z * 2.0));
        let edited = run(&mut document, &original, "SetText 검토 완료");
        let before_export = document.graph.clone();
        let viewport = crate::viewport::ViewportPanel::new();
        let (output, omitted) = visible_dxf(&mut document, &viewport.object_visibility).unwrap();
        assert_eq!(omitted, 0);
        let read = mantis_kernel::dxf::read_ascii(output.as_bytes()).unwrap();
        assert_eq!(read.entities[0].layer, "Review");
        let mantis_kernel::dxf::DxfGeometry::MultilineText(saved) = &read.entities[0].geometry
        else {
            panic!("expected exported planar text");
        };
        assert_eq!(saved.text, "검토 완료");
        assert_eq!(
            (saved.origin, saved.right, saved.up),
            (text.origin, text.right, text.up)
        );
        assert_eq!(document.graph, before_export);
        assert!(document.graph.nodes.contains_key(edited.first().unwrap()));
        document.undo_pending().unwrap();
        assert_eq!(first(&mut document, &original), Value::PlanarText(text));
    }

    #[test]
    fn dxf_export_includes_planar_hatches_without_editing_the_model() {
        let mut document = doc();
        let empty = BTreeSet::new();
        let outer = run(&mut document, &empty, "Rectangle 10 8");
        let inner = run(&mut document, &empty, "Rectangle 4 4");
        let inner = run(&mut document, &inner, "Move 3 2 0");
        let boundaries = outer.union(&inner).copied().collect();
        run(&mut document, &boundaries, "Hatch Solid");
        let before = document.graph.clone();
        let visibility = crate::viewport::ObjectVisibility::default();
        let (dxf, omitted) = visible_dxf(&mut document, &visibility).unwrap();
        assert_eq!(omitted, 0);
        assert_eq!(document.graph, before);
        let drawing = mantis_kernel::dxf::read_ascii(dxf.as_bytes()).unwrap();
        let fills: Vec<_> = drawing
            .entities
            .iter()
            .filter_map(|entity| {
                if let mantis_kernel::dxf::DxfGeometry::SolidHatch(fills) = &entity.geometry {
                    Some(fills)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(fills.len(), 1);
        assert_eq!(fills[0].len(), 1);
        assert!((fills[0][0].area() - 64.0).abs() < 1e-9);
    }

    #[test]
    fn dxf_export_respects_visibility_without_editing_the_model() {
        let mut d = doc();
        let point = run(&mut d, &BTreeSet::new(), "Point 1 2 3");
        run(&mut d, &BTreeSet::new(), "Box 1 1 1");
        run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 0 0");
        d.evaluate();
        let graph = d.graph.clone();
        let mut viewport = crate::viewport::ViewportPanel::new();
        viewport
            .change_object_visibility(&d, &point, "Hide", &[])
            .unwrap();
        let (payload, omitted) = visible_dxf(&mut d, &viewport.object_visibility).unwrap();
        assert_eq!(omitted, 1);
        let drawing = mantis_kernel::dxf::read_ascii(payload.as_bytes()).unwrap();
        assert_eq!(drawing.entities.len(), 1);
        let mantis_kernel::dxf::DxfGeometry::Curve(curve) = &drawing.entities[0].geometry else {
            panic!("expected a visible DXF curve");
        };
        assert!((curve.length() - 2.).abs() < 1e-12);
        assert_eq!(d.graph, graph);
    }

    #[test]
    fn object_lock_keeps_geometry_visible_and_excludes_it_from_edit_selection() {
        let mut d = doc();
        let guide = run(&mut d, &BTreeSet::new(), "Point 1 1 0");
        let other = run(&mut d, &BTreeSet::new(), "Point 4 4 0");
        let all: BTreeSet<_> = guide.union(&other).copied().collect();
        let mut viewport = crate::viewport::ViewportPanel::new();
        d.evaluate();
        viewport.rebuild_scene(&d, &all);
        viewport
            .named_selection_command(&all, &["save", "work"])
            .unwrap();

        let before = d.undo_depth();
        let (selection, _) = viewport
            .object_lock_command(&mut d, &guide, "Lock", &[])
            .unwrap();
        assert_eq!(d.undo_depth(), before + 1);
        assert!(selection.is_empty());
        d.evaluate();
        viewport.rebuild_scene(&d, &guide);
        assert_eq!(viewport.stats.vertices, 2);
        assert_eq!(viewport.select_objects(&all, "SelPt", &[]).unwrap(), other);
        assert_eq!(
            viewport
                .named_selection_command(&all, &["select", "work"])
                .unwrap()
                .0,
            other
        );
        assert!(execute(&mut d, &guide, "Move 1 0 0").is_err());

        d.undo_pending().unwrap();
        d.evaluate();
        viewport.rebuild_scene(&d, &all);
        assert_eq!(viewport.select_objects(&all, "SelAll", &[]).unwrap(), all);
        d.redo_pending().unwrap();
        viewport
            .change_object_visibility(&d, &other, "Isolate", &[])
            .unwrap();
        viewport
            .object_lock_command(&mut d, &other, "Unlock", &[])
            .unwrap();
        viewport
            .change_object_visibility(&d, &other, "Unisolate", &[])
            .unwrap();
        assert_eq!(viewport.select_objects(&all, "SelAll", &[]).unwrap(), all);
    }

    #[test]
    fn previous_selection_skips_hidden_locked_and_missing_objects() {
        let mut d = doc();
        let visible = run(&mut d, &BTreeSet::new(), "Point 1 0 0");
        let hidden = run(&mut d, &BTreeSet::new(), "Point 2 0 0");
        let locked = run(&mut d, &BTreeSet::new(), "Point 3 0 0");
        let current = run(&mut d, &BTreeSet::new(), "Point 4 0 0");
        let mut viewport = crate::viewport::ViewportPanel::new();
        d.evaluate();
        viewport
            .change_object_visibility(&d, &hidden, "Hide", &[])
            .unwrap();
        viewport
            .object_lock_command(&mut d, &locked, "Lock", &[])
            .unwrap();
        d.evaluate();
        viewport.rebuild_scene(&d, &current);
        let previous = BTreeSet::from_iter(
            visible
                .iter()
                .chain(&hidden)
                .chain(&locked)
                .copied()
                .chain([NodeId(0)]),
        );
        assert_eq!(
            restore_selection(&viewport, &current, &previous, "SelPrev", &[])
                .unwrap()
                .selection,
            visible
        );
        let (_, options) = parse("-SelPrev DeselectOthersBeforeSelect=No").unwrap();
        assert_eq!(
            restore_selection(&viewport, &current, &previous, "SelPrev", &options)
                .unwrap()
                .selection,
            visible.union(&current).copied().collect()
        );
        assert!(restore_selection(&viewport, &current, &hidden, "SelPrev", &[]).is_err());
        assert!(
            restore_selection(&viewport, &current, &previous, "SelPrev", &["invalid"]).is_err()
        );
    }

    #[test]
    fn history_selection_walks_one_visible_step_and_can_find_all_dependents() {
        let mut d = doc();
        let original = run(&mut d, &BTreeSet::new(), "Circle 3");
        let first = run(&mut d, &original, "Copy 10 0 0");
        let second = run(&mut d, &first, "Copy 10 0 0");
        let unrelated = run(&mut d, &BTreeSet::new(), "Box 1 2 3");
        let empty = BTreeSet::new();
        let mut viewport = crate::viewport::ViewportPanel::new();
        d.evaluate();
        viewport.rebuild_scene(&d, &empty);
        let select = |d: &mut Document,
                      viewport: &crate::viewport::ViewportPanel,
                      current: &BTreeSet<NodeId>,
                      command: &str,
                      options: &[&str]| {
            select_history_geometry(d, viewport, current, command, options)
                .unwrap()
                .selection
        };
        assert_eq!(
            select(&mut d, &viewport, &original, "SelChildren", &[]),
            first
        );
        assert_eq!(select(&mut d, &viewport, &second, "SelParents", &[]), first);
        let both_copies: BTreeSet<_> = first.union(&second).copied().collect();
        assert_eq!(
            select(&mut d, &viewport, &unrelated, "SelObjectsWithHistory", &[]),
            both_copies
        );
        assert_eq!(
            select(&mut d, &viewport, &empty, "SelChildren", &["All"]),
            both_copies
        );
        assert_eq!(
            select(&mut d, &viewport, &empty, "SelParents", &["All"]),
            original.union(&first).copied().collect()
        );
        assert_eq!(
            select(
                &mut d,
                &viewport,
                &second,
                "SelParents",
                &["DeselectOthersBeforeSelect=No"],
            ),
            both_copies
        );
        viewport
            .change_object_visibility(&d, &first, "Hide", &[])
            .unwrap();
        assert_eq!(
            select(&mut d, &viewport, &original, "SelChildren", &[]),
            second
        );
    }

    #[test]
    fn selection_commands_filter_visible_geometry_and_distinguish_curve_closure() {
        let mut d = doc();
        let line = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 0 0");
        let circle = run(&mut d, &BTreeSet::new(), "Circle 4");
        let point = run(&mut d, &BTreeSet::new(), "Point 0 3 0");
        let mesh = run(&mut d, &BTreeSet::new(), "Box 1 1 1");
        let before = d.graph.clone();
        d.evaluate();
        let mut viewport = crate::viewport::ViewportPanel::new();
        viewport.rebuild_scene(&d, &BTreeSet::new());
        assert_eq!(
            viewport.select_objects(&mesh, "SelAll", &[]).unwrap().len(),
            4
        );
        assert_eq!(
            viewport.select_objects(&mesh, "SelClosedCrv", &[]).unwrap(),
            circle
        );
        assert_eq!(
            viewport.select_objects(&mesh, "SelOpenCrv", &[]).unwrap(),
            line
        );
        viewport
            .change_object_visibility(&d, &circle, "Hide", &[])
            .unwrap();
        assert_eq!(
            viewport.select_objects(&line, "Invert", &[]).unwrap(),
            mesh.union(&point).copied().collect()
        );
        assert_eq!(viewport.select_objects(&mesh, "SelCrv", &[]).unwrap(), line);
        assert_eq!(viewport.select_objects(&mesh, "SelPt", &[]).unwrap(), point);
        assert_eq!(
            viewport.select_objects(&point, "SelMesh", &[]).unwrap(),
            mesh
        );
        assert!(viewport
            .select_objects(&point, "SelNone", &[])
            .unwrap()
            .is_empty());
        assert_eq!(d.graph, before);
    }

    #[test]
    fn named_selections_round_trip_and_restore_only_visible_members() {
        use crate::viewport::ViewportPanel;
        use crate::workspace::ViewMetadataV1;

        let mut d = doc();
        let line = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 0 0");
        let point = run(&mut d, &BTreeSet::new(), "Point 0 3 0");
        let both = line.union(&point).copied().collect();
        let before = d.graph.clone();
        d.evaluate();
        let mut viewport = ViewportPanel::new();
        viewport.rebuild_scene(&d, &line);
        let saved = ["save", "Fixture", "layout"];
        viewport.named_selection_command(&line, &saved).unwrap();
        assert!(viewport.named_selection_command(&point, &saved).is_err());
        viewport
            .named_selection_command(&point, &["add", "fixture", "Layout"])
            .unwrap();

        let view = ViewMetadataV1 {
            named_selections: viewport.named_selections,
            ..Default::default()
        };
        let json = serde_json::to_string(&view).unwrap();
        let view: ViewMetadataV1 = serde_json::from_str(&json).unwrap();
        view.named_selections.validate().unwrap();
        viewport.named_selections = view.named_selections;
        let select = ["select", "FIXTURE", "LAYOUT"];
        assert_eq!(
            viewport.named_selection_command(&line, &select).unwrap().0,
            both
        );
        assert!(viewport
            .named_selection_command(&line, &["list"])
            .unwrap()
            .1
            .contains("Fixture layout"));

        viewport
            .change_object_visibility(&d, &point, "Hide", &[])
            .unwrap();
        assert_eq!(
            viewport.named_selection_command(&both, &select).unwrap().0,
            line
        );
        assert!(viewport
            .named_selection_command(&point, &["replace", "Fixture", "layout"])
            .is_err());
        viewport
            .change_object_visibility(&d, &line, "Show", &[])
            .unwrap();
        assert_eq!(
            viewport.named_selection_command(&line, &select).unwrap().0,
            both
        );
        viewport
            .named_selection_command(&point, &["replace", "Fixture", "layout"])
            .unwrap();
        assert_eq!(
            viewport.named_selection_command(&line, &select).unwrap().0,
            point
        );
        viewport
            .named_selection_command(&line, &["delete", "Fixture", "layout"])
            .unwrap();
        assert!(viewport.named_selection_command(&line, &select).is_err());
        assert_eq!(d.graph, before);
    }

    #[test]
    fn zoom_frames_selected_geometry_and_moves_the_view_target() {
        let mut d = doc();
        let line = run(&mut d, &BTreeSet::new(), "Line 10 5 0 14 5 0");
        let _ = run(&mut d, &BTreeSet::new(), "Sphere 2");
        d.evaluate();
        let mut viewport = crate::viewport::ViewportPanel::new();
        viewport.rebuild_scene(&d, &line);
        viewport.zoom_command(&line, &["Selected"]).unwrap();
        assert_eq!(viewport.camera.target, Vec3::new(12.0, 5.0, 0.0));
        let distance = viewport.camera.distance;
        viewport.zoom_command(&line, &["Factor", "2"]).unwrap();
        assert!((viewport.camera.distance - distance / 2.0).abs() < 1e-9);
        assert!(viewport
            .zoom_command(&line, &["Target", "8", "9", "0", "-1"])
            .is_err());
        assert_eq!(viewport.camera.target, Vec3::new(12.0, 5.0, 0.0));
        viewport
            .zoom_command(&line, &["Target", "8", "9", "0"])
            .unwrap();
        assert_eq!(viewport.camera.target, Vec3::new(8.0, 9.0, 0.0));
        viewport.zoom_command(&line, &["Extents"]).unwrap();
        assert_ne!(viewport.camera.target, Vec3::new(12.0, 5.0, 0.0));
    }

    #[test]
    fn area_leaders_preserve_vertices_and_update_with_the_source() {
        let mut document = doc();
        let source = run(&mut document, &BTreeSet::new(), "Circle 2");
        let before = document.graph.clone();
        assert!(execute(&mut document, &source, "DimArea Leader 1 0 0 1 0 0").is_err());
        assert_eq!(document.graph, before);
        let selected = run(&mut document, &source, "DimArea Leader 1 0 0 3 2 0 6 2 0");
        let Value::LeaderAnnotation(leader) = first(&mut document, &selected) else {
            panic!("expected an area leader");
        };
        assert_eq!(&*leader.text, "Area 12.566");
        assert_eq!(
            leader.points(),
            &[Vec3::X, Vec3::new(3.0, 2.0, 0.0), Vec3::new(6.0, 2.0, 0.0)]
        );
        let circle = *source.first().unwrap();
        let radius = document
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (circle, 1))
            .unwrap()
            .from
            .0;
        document
            .apply_ops(vec![GraphOp::SetParam {
                id: radius,
                key: "value".into(),
                value: ParamValue::Number(3.0),
            }])
            .unwrap();
        let Value::LeaderAnnotation(updated) = first(&mut document, &selected) else {
            panic!("expected an updated area leader");
        };
        assert_eq!(&*updated.text, "Area 28.274");
        assert_eq!(updated.points(), leader.points());
        document.undo_pending().unwrap();
        assert_eq!(
            first(&mut document, &selected),
            Value::LeaderAnnotation(leader)
        );
    }

    #[test]
    fn area_dimensions_update_when_their_original_curve_changes() {
        let mut document = doc();
        let empty = BTreeSet::new();
        let line = run(&mut document, &empty, "Line 0 0 0 2 0 0");
        let original = document.graph.clone();
        assert!(execute(&mut document, &line, "DimArea Text 1 0 0 0").is_err());
        assert_eq!(document.graph, original);
        let source = run(&mut document, &empty, "Circle 2");
        let circle = *source.first().unwrap();
        let dimension = run(&mut document, &source, "DimArea Text 1 0 3 0");
        let Value::PlanarText(label) = first(&mut document, &dimension) else {
            panic!("expected linked area text");
        };
        assert_eq!(&*label.text, "Area 12.566");
        assert_eq!(label.origin, Vec3::new(0.0, 3.0, 0.0));
        let radius = document
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (circle, 1))
            .unwrap()
            .from
            .0;
        document
            .apply_ops(vec![GraphOp::SetParam {
                id: radius,
                key: "value".into(),
                value: ParamValue::Number(3.0),
            }])
            .unwrap();
        let Value::PlanarText(updated) = first(&mut document, &dimension) else {
            panic!("expected updated area text");
        };
        assert_eq!(&*updated.text, "Area 28.274");
        assert_eq!(updated.origin, label.origin);
        document.undo_pending().unwrap();
        assert_eq!(first(&mut document, &dimension), Value::PlanarText(label));
    }

    #[test]
    fn curve_length_dimensions_follow_open_and_closed_curves() {
        let mut document = doc();
        let empty = BTreeSet::new();
        let line = run(&mut document, &empty, "Line 0 0 0 3 4 0");
        let selected = run(&mut document, &line, "DimCurveLength Text 1 0 3 0");
        let Value::PlanarText(line_label) = first(&mut document, &selected) else {
            panic!("expected a length label for an open curve");
        };
        assert_eq!(&*line_label.text, "Length 5");
        let box_mesh = run(&mut document, &empty, "Box 2 2 2");
        let before = document.graph.clone();
        assert!(execute(&mut document, &box_mesh, "DimCurveLength Text 1 0 3 0").is_err());
        assert_eq!(document.graph, before);

        let circle = run(&mut document, &empty, "Circle 2");
        let label = run(&mut document, &circle, "DimCurveLength Text 1 0 3 0");
        let leader = run(
            &mut document,
            &circle,
            "DimCurveLength Leader 1 0 0 3 2 0 6 2 0",
        );
        let Value::PlanarText(original_label) = first(&mut document, &label) else {
            panic!("expected linked curve length text");
        };
        let Value::LeaderAnnotation(original_leader) = first(&mut document, &leader) else {
            panic!("expected a linked curve length leader");
        };
        assert_eq!(&*original_label.text, "Length 12.566");
        assert_eq!(original_leader.text, original_label.text);

        let circle = *circle.first().unwrap();
        let radius = document
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (circle, 1))
            .unwrap()
            .from
            .0;
        document
            .apply_ops(vec![GraphOp::SetParam {
                id: radius,
                key: "value".into(),
                value: ParamValue::Number(3.0),
            }])
            .unwrap();
        let Value::PlanarText(updated_label) = first(&mut document, &label) else {
            panic!("expected updated curve length text");
        };
        let Value::LeaderAnnotation(updated_leader) = first(&mut document, &leader) else {
            panic!("expected an updated curve length leader");
        };
        assert_eq!(&*updated_label.text, "Length 18.85");
        assert_eq!(updated_leader.text, updated_label.text);
        assert_eq!(updated_label.origin, original_label.origin);
        assert_eq!(updated_leader.points(), original_leader.points());
        document.undo_pending().unwrap();
        assert_eq!(
            first(&mut document, &label),
            Value::PlanarText(original_label)
        );
        assert_eq!(
            first(&mut document, &leader),
            Value::LeaderAnnotation(original_leader)
        );
    }

    #[test]
    fn volume_dimensions_track_closed_meshes_and_reject_open_faces() {
        let mut document = doc();
        let empty = BTreeSet::new();
        let rectangle = run(&mut document, &empty, "Rectangle 2 3");
        let face = run(&mut document, &rectangle, "PlanarSrf");
        let face = run(&mut document, &face, "Move 0 0 5");
        let before = document.graph.clone();
        assert!(execute(&mut document, &face, "DimVolume Text 1 0 0 0").is_err());
        assert_eq!(document.graph, before);

        let original = run(&mut document, &empty, "Box 2 3 4");
        let reversed = run(&mut document, &original, "Flip");
        let source = run(
            &mut document,
            &reversed,
            "Move 500000000 500000000 500000000",
        );
        let text = run(&mut document, &source, "DimVolume Text 1 0 3 0");
        let leader = run(&mut document, &source, "DimVolume Leader 1 0 0 3 2 0 6 2 0");
        let Value::PlanarText(initial_text) = first(&mut document, &text) else {
            panic!("expected linked volume text");
        };
        let Value::LeaderAnnotation(initial_leader) = first(&mut document, &leader) else {
            panic!("expected a linked volume leader");
        };
        assert_eq!(&*initial_text.text, "Volume 24");
        assert_eq!(initial_leader.text, initial_text.text);

        let box_node = original.first().copied().unwrap();
        let width = document
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (box_node, 1))
            .unwrap()
            .from
            .0;
        document
            .apply_ops(vec![GraphOp::SetParam {
                id: width,
                key: "value".into(),
                value: ParamValue::Number(5.0),
            }])
            .unwrap();
        let Value::PlanarText(updated_text) = first(&mut document, &text) else {
            panic!("expected updated volume text");
        };
        let Value::LeaderAnnotation(updated_leader) = first(&mut document, &leader) else {
            panic!("expected an updated volume leader");
        };
        assert_eq!(&*updated_text.text, "Volume 60");
        assert_eq!(updated_leader.text, updated_text.text);
        assert_eq!(updated_text.origin, initial_text.origin);
        assert_eq!(updated_leader.points(), initial_leader.points());
        document.undo_pending().unwrap();
        assert_eq!(first(&mut document, &text), Value::PlanarText(initial_text));
        assert_eq!(
            first(&mut document, &leader),
            Value::LeaderAnnotation(initial_leader)
        );
    }

    #[test]
    fn measurements_report_editable_results_and_reject_undefined_geometry() {
        let mut d = doc();
        let left = run(&mut d, &BTreeSet::new(), "Point 0 0 0");
        let right = run(&mut d, &BTreeSet::new(), "Point 3 4 0");
        let selected = left.union(&right).copied().collect();
        let distance = run(&mut d, &selected, "Distance");
        assert_eq!(first(&mut d, &distance).as_number(), Some(5.0));
        let angle = run(&mut d, &BTreeSet::new(), "Angle 0 0 0 1 0 0 0 0 0 -1 0 0");
        assert_eq!(first(&mut d, &angle).as_number(), Some(180.0));
        let circle = run(&mut d, &BTreeSet::new(), "Circle 4");
        let radius = run(&mut d, &circle, "Radius 0");
        assert!((first(&mut d, &radius).as_number().unwrap() - 4.0).abs() < 1e-10);
        let line = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 0 0");
        let before = d.graph.clone();
        assert!(execute(&mut d, &line, "Radius")
            .err()
            .is_some_and(|error| error.contains("infinite")));
        assert_eq!(d.graph, before);
    }

    #[test]
    fn mirror_axes_follow_the_active_construction_plane_and_its_origin() {
        let mut d = doc();
        let source = run(&mut d, &BTreeSet::new(), "Point 7 6 9");
        let plane = mantis_kernel::Plane {
            origin: Vec3::new(3.0, 4.0, 5.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        for (command, expected) in [
            ("Mirror XAxis copy", Vec3::new(7.0, 6.0, 1.0)),
            ("Mirror YAxis copy", Vec3::new(7.0, 2.0, 9.0)),
            ("Mirror ZAxis copy", Vec3::new(-1.0, 6.0, 9.0)),
        ] {
            let reflected = execute_with_target(&mut d, &source, command, None, None, Some(plane))
                .unwrap()
                .selection;
            assert_eq!(first(&mut d, &reflected).as_vector().unwrap(), expected);
            assert!(d.graph.nodes[source.first().unwrap()].preview());
        }
    }

    #[test]
    fn uniform_scale_accepts_a_pivot_and_can_keep_source_geometry_visible() {
        let mut d = doc();
        let source = run(&mut d, &BTreeSet::new(), "Point 5 4 5");
        let original = d.graph.clone();
        let scaled = run(&mut d, &source, "Scale 2 3 4 5 copy");
        assert_eq!(
            first(&mut d, &scaled).as_vector().unwrap(),
            Vec3::new(7.0, 4.0, 5.0)
        );
        assert!(d.graph.nodes[source.first().unwrap()].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);
    }

    #[test]
    fn orient_commands_apply_scaling_and_copy_options() {
        let mut d = doc();
        let source = run(&mut d, &BTreeSet::new(), "Point 1 1 0");
        let before = d.graph.clone();
        assert!(execute(&mut d, &source, "Orient 0 0 0 0 0 0 5 0 0 5 2 0").is_err());
        assert_eq!(d.graph, before);
        let oriented = run(&mut d, &source, "Orient 0 0 0 1 0 0 5 0 0 5 2 0 1d copy");
        assert!(
            first(&mut d, &oriented)
                .as_vector()
                .unwrap()
                .distance(Vec3::new(4., 2., 0.))
                < 1e-10
        );
        assert!(d.graph.nodes[source.first().unwrap()].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
        let oriented = run(
            &mut d,
            &source,
            "Orient3Pt 0 0 0 1 0 0 0 1 0 5 0 0 5 2 0 5 0 3 3d",
        );
        assert!(
            first(&mut d, &oriented)
                .as_vector()
                .unwrap()
                .distance(Vec3::new(5., 2., 2.))
                < 1e-10
        );
        assert!(!d.graph.nodes[source.first().unwrap()].preview());
    }

    #[test]
    fn directional_scale_keeps_pivot_and_preserves_nonuniform_curve_geometry() {
        let mut d = doc();
        let selected = run(&mut d, &BTreeSet::new(), "Point 2 3 9");
        let before = d.graph.clone();
        assert!(execute(&mut d, &selected, "Scale1D 2 xy").is_err());
        assert_eq!(d.graph, before);
        let scaled = run(&mut d, &selected, "Scale2D 0.5 yz 0 1 3");
        assert_eq!(
            first(&mut d, &scaled).as_vector(),
            Some(Vec3::new(2., 2., 6.))
        );
        assert!(!d.graph.nodes[selected.first().unwrap()].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
        let flattened = run(&mut d, &selected, "Scale1D 0 1 0 0");
        assert_eq!(
            first(&mut d, &flattened).as_vector(),
            Some(Vec3::new(1., 3., 9.))
        );
        let circle = run(&mut d, &BTreeSet::new(), "Circle 2");
        let ellipse = run(&mut d, &circle, "ScaleNU -2 3 1");
        let curve = first(&mut d, &ellipse).as_curve().unwrap();
        assert!(matches!(curve.as_ref(), mantis_kernel::Curve::Nurbs(_)));
        let bounds = curve.bbox();
        assert!(bounds.min.distance(Vec3::new(-4., -6., 0.)) < 1e-10);
        assert!(bounds.max.distance(Vec3::new(4., 6., 0.)) < 1e-10);
    }

    #[test]
    fn directional_scale_in_a_construction_plane_leaves_other_local_coordinates_fixed() {
        let mut d = doc();
        let line = run(&mut d, &BTreeSet::new(), "Line 0 1 2 0 3 6");
        let frame = mantis_kernel::Plane {
            origin: Vec3::new(0.0, 2.0, 4.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let before = d.graph.clone();
        let result =
            execute_viewport_command(&mut d, &line, "Scale1D 2 x CPlane", frame, None).unwrap();
        let curve = first(&mut d, &result.selection).as_curve().unwrap();
        assert_eq!(curve.point_at(0.0), Vec3::new(0.0, 0.0, 2.0));
        assert_eq!(curve.point_at(1.0), Vec3::new(0.0, 4.0, 6.0));
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
    }

    #[test]
    fn section_and_contour_respect_axis_and_preserve_source() {
        let mut d = doc();
        let selected = run(&mut d, &BTreeSet::new(), "Box 2 3 4");
        let before = d.graph.clone();
        assert!(execute(&mut d, &selected, "Contour 0").is_err());
        assert!(execute(&mut d, &selected, "Section 1 w").is_err());
        assert_eq!(d.graph, before);
        let cut = run(&mut d, &selected, "Section 1 X");
        let Value::List(curves) = first(&mut d, &cut) else {
            panic!("expected section curves");
        };
        assert_eq!(curves.len(), 1);
        let curve = curves[0].as_curve().unwrap();
        assert!((curve.point_at(0.).x - 1.).abs() < 1e-12);
        assert!((curve.length() - 14.).abs() < 1e-12);
        assert!(d.graph.nodes[selected.first().unwrap()].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
        let contours = run(&mut d, &selected, "Contour 2");
        let Value::List(curves) = first(&mut d, &contours) else {
            panic!("expected contour curves");
        };
        assert_eq!(curves.len(), 3);
        for (value, elevation) in curves.iter().zip([0., 2., 4.]) {
            assert!((value.as_curve().unwrap().point_at(0.).z - elevation).abs() < 1e-12);
        }
    }

    #[test]
    fn mesh_boolean_split_honors_the_target_and_is_atomic_for_a_disjoint_cutter() {
        let mut d = doc();
        let cutter = run(&mut d, &BTreeSet::new(), "Box 2 2 2");
        let cutter = run(&mut d, &cutter, "Move 1 0 0");
        let target = run(&mut d, &BTreeSet::new(), "Box 2 2 2");
        let selection = cutter.union(&target).copied().collect();
        let target = *target.first().unwrap();
        let cutter = *cutter.first().unwrap();
        let before = d.graph.clone();
        let split = execute_with_target(
            &mut d,
            &selection,
            "MeshBooleanSplit 0.000001",
            Some(target),
            None,
            None,
        )
        .unwrap()
        .selection;
        assert_eq!(split.len(), 2);
        assert!(d.graph.nodes[&cutter].preview());
        assert!(!d.graph.nodes[&target].preview());
        d.evaluate();
        for &piece in &split {
            let shape = d.last_eval.outputs[&piece][0].as_mesh().unwrap();
            assert!((shape.volume() - 4.).abs() < 1e-8);
            let label = d.graph.nodes[&piece].params["label"].as_text();
            let minimum_x = if label == Some("Inside cutter") {
                1.0
            } else {
                0.0
            };
            assert!((shape.bbox().min.x - minimum_x).abs() < 1e-8);
        }
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
        let distant = run(&mut d, &BTreeSet::from([cutter]), "Copy 10 0 0");
        let before = d.graph.clone();
        let invalid = distant.union(&BTreeSet::from([target])).copied().collect();
        assert!(execute_with_target(
            &mut d,
            &invalid,
            "MeshBooleanSplit",
            Some(target),
            None,
            None
        )
        .is_err());
        assert_eq!(d.graph, before);
    }

    #[test]
    fn make_2d_uses_the_construction_plane_and_keeps_sources_linked() {
        use mantis_kernel::{Plane, Vec3};
        let mut d = doc();
        let source = run(&mut d, &BTreeSet::new(), "Box 2 3 5");
        let original = d.graph.clone();
        let side = Plane::from_points(Vec3::ZERO, Vec3::Y, Vec3::Z).unwrap();
        let result = execute_with_target(
            &mut d,
            &source,
            "Make2D 10 0 CPlane",
            None,
            None,
            Some(side),
        )
        .unwrap();
        let Value::List(lines) = first(&mut d, &result.selection) else {
            panic!("expected a list of Make2D curves");
        };
        assert_eq!(lines.len(), 4);
        let mut lengths = Vec::new();
        for line in lines {
            let line = line.as_curve().unwrap();
            assert_eq!(line.bbox().min.z, 0.0);
            assert_eq!(line.bbox().max.z, 0.0);
            lengths.push(line.length());
        }
        lengths.sort_unstable_by(f64::total_cmp);
        assert_eq!(lengths, [3.0, 3.0, 5.0, 5.0]);
        assert!(d.graph.nodes[source.first().unwrap()].preview());
        assert!(d
            .graph
            .edges
            .iter()
            .any(|edge| source.contains(&edge.from.0) && result.selection.contains(&edge.to.0)));
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);
        assert!(execute(&mut d, &source, "Make2D NaN 0").is_err());
        assert_eq!(d.graph, original);
    }

    #[test]
    fn make_2d_view_uses_camera_axes_independently_of_the_construction_plane() {
        use crate::viewport::{Camera, CameraView};
        use mantis_kernel::Vec3;
        let mut d = doc();
        let source = run(&mut d, &BTreeSet::new(), "Box 2 3 5");
        let original = d.graph.clone();
        let camera = Camera {
            view: CameraView::Right,
            target: Vec3::new(20.0, 30.0, 40.0),
            ..Camera::default()
        };
        let planes = CommandPlanes {
            construction: Some(Plane::world_xy()),
            view: Some(camera.drawing_view()),
        };
        let result = execute_with_context(
            &mut d,
            &source,
            "Make2D 10 0 View",
            None,
            None,
            planes,
            None,
        )
        .unwrap();
        let Value::List(lines) = first(&mut d, &result.selection) else {
            panic!("expected drawing curves");
        };
        let actual = lines
            .iter()
            .map(|line| line.as_curve().unwrap().bbox())
            .reduce(mantis_kernel::BBox::union)
            .unwrap();
        assert_eq!(actual.min, Vec3::new(10.0, 0.0, 0.0));
        assert_eq!(actual.max, Vec3::new(13.0, 5.0, 0.0));
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);
        assert!(execute(&mut d, &source, "Make2D View").is_err());
        assert_eq!(d.graph, original);
    }

    #[test]
    fn make_2d_view_retains_the_perspective_eye_in_the_editable_recipe() {
        use crate::viewport::{Camera, CameraView};
        let mut d = doc();
        let source = run(&mut d, &BTreeSet::new(), "Box 2 3 5");
        let camera = Camera {
            view: CameraView::Perspective,
            yaw: 0.0,
            pitch: 0.0,
            distance: 10.0,
            ..Camera::default()
        };
        let planes = CommandPlanes {
            construction: Some(Plane::world_xy()),
            view: Some(camera.drawing_view()),
        };
        let drawing = execute_with_context(
            &mut d,
            &source,
            "Make2D 10 0 View",
            None,
            None,
            planes,
            None,
        )
        .unwrap()
        .selection;
        assert_eq!(
            d.graph.nodes[drawing.first().unwrap()].type_name,
            "mesh_make_2d_perspective"
        );
        let Value::List(lines) = first(&mut d, &drawing) else {
            panic!("expected perspective curves");
        };
        assert!(lines.len() >= 4);
    }

    #[test]
    fn hidden_make_2d_returns_only_the_occluded_span_and_leaves_the_sources_visible() {
        use mantis_kernel::Vec3;
        let mut d = doc();
        let rear = run(&mut d, &BTreeSet::new(), "Box 6 2 1");
        let before = d.graph.clone();
        assert!(execute(&mut d, &rear, "Make2D Hidden").is_err());
        assert_eq!(d.graph, before);

        let front = run(&mut d, &BTreeSet::new(), "Box 2 2 1");
        let moved = run(&mut d, &front, "Move 2 -1 2");
        let sources = rear.union(&moved).copied().collect();
        let before = d.graph.clone();
        let drawing = run(&mut d, &sources, "Make2D Hidden 10 0 World");
        let Value::List(lines) = first(&mut d, &drawing) else {
            panic!("expected a list of Make2D curves");
        };
        assert_eq!(lines.len(), 1);
        let bounds = lines[0].as_curve().unwrap().bbox();
        assert_eq!(bounds.min, Vec3::new(12.0, 0.0, 0.0));
        assert_eq!(bounds.max, Vec3::new(14.0, 0.0, 0.0));
        assert!(sources.iter().all(|id| d.graph.nodes[id].preview()));
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
    }

    #[test]
    fn make_2d_layout_creates_four_sourced_views_in_one_graph_edit() {
        let mut d = doc();
        let source = run(&mut d, &BTreeSet::new(), "Box 2 3 5");
        let original = d.graph.clone();
        let drawing = run(&mut d, &source, "Make2D 10 20 ThirdAngle");
        let Some(id) = drawing.first() else {
            panic!("expected layout node");
        };
        assert_eq!(d.graph.nodes[id].type_name, "mesh_make_2d_layout");
        assert!(d
            .graph
            .edges
            .iter()
            .any(|edge| source.contains(&edge.from.0) && edge.to.0 == *id));
        d.evaluate();
        let ports = &d.last_eval.outputs[id];
        assert_eq!(ports.len(), 4);
        assert!(ports
            .iter()
            .all(|value| matches!(value, Value::List(curves) if !curves.is_empty())));
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);
    }

    #[test]
    fn mesh_boolean_and_plane_commands_are_editable_and_undoable() {
        let mut d = doc();
        let body = run(&mut d, &BTreeSet::new(), "Box 2 2 2");
        let cutter = run(&mut d, &BTreeSet::new(), "Box 1 1 1");
        let cutter = run(&mut d, &cutter, "Move 0.5 0.5 0.5");
        let both = body.union(&cutter).copied().collect();
        let before = d.graph.clone();
        let result = run(&mut d, &both, "MeshBooleanDifference");
        assert!((first(&mut d, &result).as_mesh().unwrap().volume() - 7.).abs() < 1e-8);
        assert!(!d.graph.nodes[body.first().unwrap()].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
        let split = run(&mut d, &body, "MeshSplitPlane 0 0 1 0 0 1");
        d.evaluate();
        let outputs = &d.last_eval.outputs[split.first().unwrap()];
        assert_eq!(outputs.len(), 2);
        for value in outputs {
            assert!((value.as_mesh().unwrap().volume() - 4.).abs() < 1e-8);
        }
        d.undo_pending().unwrap();
        let trim = run(&mut d, &body, "MeshTrimPlane 0 0 1 0 0 1 1");
        let mesh = first(&mut d, &trim).as_mesh().unwrap();
        assert!((mesh.volume() - 4.).abs() < 1e-8);
        assert!((mesh.bbox().min.z - 1.).abs() < 1e-8);
        let before = d.graph.clone();
        assert!(execute(&mut d, &body, "MeshBooleanUnion").is_err());
        assert!(execute(&mut d, &body, "MeshTrimPlane 0 0 1 0 0 0").is_err());
        assert_eq!(d.graph, before);
    }
    #[test]
    fn zoom_mesh_edges_frames_all_and_cycles_the_existing_edge_set() {
        use mantis_kernel::solid::MeshEdgeKind;

        let mut d = doc();
        let profile = run(&mut d, &BTreeSet::new(), "Rectangle 3 4");
        let surface = run(&mut d, &profile, "PlanarSrf");
        d.evaluate();
        let mut viewport = crate::viewport::ViewportPanel::new();
        viewport.rebuild_scene(&d, &surface);
        let before = d.graph.clone();
        let kind = MeshEdgeKind::Naked;
        assert_eq!(
            viewport.zoom_mesh_edges(&surface, kind, &["all"]).unwrap(),
            "Framed 4 naked edges."
        );
        let all = viewport.camera.target;
        let empty = BTreeSet::new();
        assert_eq!(
            viewport.zoom_mesh_edges(&empty, kind, &[]).unwrap(),
            "Framed edge 1 of 4."
        );
        let first = viewport.camera.target;
        assert_ne!(first, all);
        assert_eq!(
            viewport.zoom_mesh_edges(&empty, kind, &["next"]).unwrap(),
            "Framed edge 2 of 4."
        );
        assert_ne!(viewport.camera.target, first);
        assert_eq!(
            viewport
                .zoom_mesh_edges(&empty, kind, &["previous"])
                .unwrap(),
            "Framed edge 1 of 4."
        );
        assert_eq!(viewport.camera.target, first);
        assert!(viewport
            .zoom_mesh_edges(&empty, MeshEdgeKind::NonManifold, &[])
            .is_err());
        assert_eq!(viewport.camera.target, first);
        assert_eq!(d.graph, before);
    }

    #[test]
    fn show_edges_checks_visible_geometry_without_editing_it() {
        let mut d = doc();
        let solid = run(&mut d, &BTreeSet::new(), "Box 2 2 2");
        let profile = run(&mut d, &BTreeSet::new(), "Rectangle 3 4");
        let surface = run(&mut d, &profile, "PlanarSrf");
        let both = solid.union(&surface).copied().collect();
        let before = d.graph.clone();
        d.evaluate();
        let mut viewport = crate::viewport::ViewportPanel::new();
        viewport.rebuild_scene(&d, &both);
        assert_eq!(
            viewport.show_edges(&both, &["Naked"]).unwrap(),
            "Showing 4 naked edges."
        );
        viewport
            .change_object_visibility(&d, &surface, "Hide", &[])
            .unwrap();
        assert_eq!(
            viewport.show_edges(&both, &[]).unwrap(),
            "Showing 0 naked edges."
        );
        assert!(viewport.show_edges(&surface, &["Naked"]).is_err());
        viewport
            .change_object_visibility(&d, &solid, "Show", &[])
            .unwrap();
        assert_eq!(
            viewport.show_edges(&solid, &["All"]).unwrap(),
            "Showing 18 mesh edges."
        );
        assert!(viewport.show_edges(&solid, &["Naked", "0"]).is_err());
        viewport.clear_edge_overlay();
        assert_eq!(d.graph, before);
    }

    #[test]
    fn mesh_check_reports_closed_and_open_meshes_without_editing_the_graph() {
        let mut d = doc();
        let solid = run(&mut d, &BTreeSet::new(), "Box 2 2 2");
        let profile = run(&mut d, &BTreeSet::new(), "Rectangle 3 4");
        let surface = run(&mut d, &profile, "PlanarSrf");
        let both = solid.union(&surface).copied().collect();
        let before = d.graph.clone();
        let pending = d.pending.clone();
        let (count, report) = check_mesh_selection(&mut d, &both, &[]).unwrap();
        assert_eq!(count, 2);
        assert!(report.contains("12 triangles"));
        assert!(report.contains("No face or edge problems found"));
        assert!(report.contains("4 open boundary edges"));
        assert!(check_mesh_selection(&mut d, &profile, &[]).is_err());
        assert!(check_mesh_selection(&mut d, &both, &["NaN"]).is_err());
        assert_eq!(d.pending, pending);
        assert_eq!(d.graph, before);
    }

    #[test]
    fn unweld_command_splits_vertices_and_keeps_smooth_normals_when_requested() {
        let mut d = doc();
        let box_nodes = run(&mut d, &BTreeSet::new(), "Box 2 3 4");
        let source = run(&mut d, &box_nodes, "Weld 90");
        let smooth = first(&mut d, &source).as_mesh().unwrap();
        assert_eq!(smooth.vertex_count(), 8);
        let repaired = run(&mut d, &source, "Unweld 45 ModifyNormals=No");
        let unwelded = first(&mut d, &repaired).as_mesh().unwrap();
        assert_eq!(unwelded.vertex_count(), 24);
        assert_eq!(unwelded.triangle_count(), smooth.triangle_count());
        for (position, normal) in unwelded.positions.iter().zip(&unwelded.normals) {
            let original = smooth
                .positions
                .iter()
                .position(|point| point == position)
                .unwrap();
            assert_eq!(*normal, smooth.normals[original]);
        }
        assert!(!d.graph.nodes[source.first().unwrap()].preview());
        d.undo_pending().unwrap();
        assert!(d.graph.nodes[source.first().unwrap()].preview());
    }

    #[test]
    fn weld_command_respects_degrees_and_keeps_an_undoable_source() {
        let mut d = doc();
        let source = run(&mut d, &BTreeSet::new(), "Box 2 3 4");
        let source_id = *source.first().unwrap();
        let initial = d.pending.clone();
        assert!(execute(&mut d, &source, "Weld 181").is_err());
        assert_eq!(d.pending, initial);
        let sharp = run(&mut d, &source, "Weld 45");
        assert_eq!(first(&mut d, &sharp).as_mesh().unwrap().vertex_count(), 24);
        d.undo_pending().unwrap();
        let joined = run(&mut d, &source, "Weld 90");
        let mesh = first(&mut d, &joined).as_mesh().unwrap();
        assert_eq!(mesh.vertex_count(), 8);
        assert_eq!(mesh.triangle_count(), 12);
        assert!(!d.graph.nodes[&source_id].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.pending, initial);
        assert!(d.graph.nodes[&source_id].preview());
    }

    #[test]
    fn cull_degenerate_mesh_faces_repairs_a_projection_and_is_undoable() {
        use crate::viewport::{layers, ViewportPanel};
        let mut d = doc();
        let mut viewport = ViewportPanel::new();
        let box_nodes = run(&mut d, &BTreeSet::new(), "Box 2 3 4");
        let flattened = run(&mut d, &box_nodes, "ProjectToCPlane xy");
        viewport
            .layer_command(&mut d, &BTreeSet::new(), &["add", "Repairs"])
            .unwrap();
        viewport
            .change_layer(&mut d, &flattened, "Repairs")
            .unwrap();
        let source_layer =
            layers::membership(&d.graph, &d.graph.nodes[flattened.first().unwrap()]).unwrap();
        let source = first(&mut d, &flattened).as_mesh().unwrap();
        let before = mantis_kernel::solid::check_mesh(&source, 1e-7).unwrap();
        assert_eq!(before.triangles, 12);
        assert_eq!(before.degenerate_triangles, 8);
        let before_ops = d.pending.clone();
        let repaired = run(&mut d, &flattened, "CullDegenerateMeshFaces");
        let mesh = first(&mut d, &repaired).as_mesh().unwrap();
        let after = mantis_kernel::solid::check_mesh(&mesh, 1e-7).unwrap();
        assert_eq!(after.triangles, 4);
        assert_eq!(after.degenerate_triangles, 0);
        assert_eq!(after.duplicate_triangles, before.duplicate_triangles);
        assert_eq!(mesh.bbox(), source.bbox());
        assert_eq!(
            layers::membership(&d.graph, &d.graph.nodes[repaired.first().unwrap()]),
            Some(source_layer)
        );
        assert!(!d.graph.nodes[flattened.first().unwrap()].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.pending, before_ops);
        assert!(d.graph.nodes[flattened.first().unwrap()].preview());
    }

    #[test]
    fn nonmanifold_face_extraction_keeps_the_source_when_no_faces_match() {
        let mut d = doc();
        let source = nonmanifold_mesh_fixture(&mut d);
        let source_id = *source.first().unwrap();
        let before = d.pending.clone();
        assert!(execute(
            &mut d,
            &source,
            "ExtractNonManifoldMeshEdges MinimumFaceCount=4",
        )
        .is_err());
        assert_eq!(d.pending, before);
        assert!(d.graph.nodes[&source_id].preview());
        let extracted = run(
            &mut d,
            &source,
            "ExtractNonManifoldMeshEdges MinimumFaceCount=3 ExtractHangingFacesOnly=Yes",
        );
        assert_eq!(extracted.len(), 1);
        let extracted_id = *extracted.first().unwrap();
        assert_eq!(
            d.graph.nodes[&extracted_id].params["label"].as_text(),
            Some("Non-manifold faces")
        );
        let output = first(&mut d, &extracted).as_mesh().unwrap();
        assert_eq!(output.triangle_count(), 3);
        assert!(!d.graph.nodes[&source_id].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.pending, before);
        assert!(d.graph.nodes[&source_id].preview());
    }

    fn nonmanifold_mesh_fixture(d: &mut Document) -> BTreeSet<NodeId> {
        let source = [
            "0 0 0 2 0 0 0 2 0",
            "0 0 0 2 0 0 0 -2 0",
            "0 0 0 2 0 0 0 0 2",
        ]
        .into_iter()
        .flat_map(|points| {
            let boundary = run(d, &BTreeSet::new(), &format!("Polyline closed {points}"));
            run(d, &boundary, "PlanarSrf")
        })
        .collect();
        run(d, &source, "Join")
    }

    #[test]
    fn duplicate_mesh_faces_become_independent_linked_results() {
        let mut d = doc();
        let first_box = run(&mut d, &BTreeSet::new(), "Box 1 2 3");
        let before = d.pending.clone();
        assert!(execute(&mut d, &first_box, "ExtractDuplicateMeshFaces").is_err());
        assert_eq!(d.pending, before);
        let second_box = run(&mut d, &BTreeSet::new(), "Box 1 2 3");
        let boxes = first_box.union(&second_box).copied().collect();
        let joined = run(&mut d, &boxes, "Join");
        let joined_id = *joined.first().unwrap();
        let joined_ops = d.pending.clone();
        let results = run(&mut d, &joined, "ExtractDuplicateMeshFaces");
        assert_eq!(results.len(), 2);
        assert!(!d.graph.nodes[&joined_id].preview());
        d.evaluate();
        let mut labels = BTreeSet::new();
        for id in results {
            let node = &d.graph.nodes[&id];
            let label = node.params["label"].as_text().unwrap();
            labels.insert(label);
            let mesh = d.last_eval.outputs[&id][0].as_mesh().unwrap();
            assert_eq!(mesh.triangle_count(), 12);
            assert_eq!(
                mantis_kernel::solid::check_mesh(&mesh, 1e-7)
                    .unwrap()
                    .duplicate_triangles,
                0
            );
        }
        assert_eq!(
            labels,
            BTreeSet::from(["Duplicate faces", "Remaining faces"])
        );
        d.undo_pending().unwrap();
        assert_eq!(d.pending, joined_ops);
        assert!(d.graph.nodes[&joined_id].preview());
    }

    #[test]
    fn mesh_join_copy_and_split_preserve_sources_and_select_independent_results() {
        let mut d = doc();
        let a = run(&mut d, &BTreeSet::new(), "Box 1 1 1");
        let b = run(&mut d, &BTreeSet::new(), "Box 2 2 2");
        let b = run(&mut d, &b, "Move 5 0 0");
        let selected: BTreeSet<_> = a.union(&b).copied().collect();
        let initial = d.graph.clone();
        assert!(execute(&mut d, &a, "SplitDisjointMesh").is_err());
        assert!(execute(&mut d, &a, "Join").is_err());
        assert_eq!(d.graph, initial);

        let copy = run(&mut d, &selected, "JoinCopy");
        assert!(selected.iter().all(|id| d.graph.nodes[id].preview()));
        let mesh = first(&mut d, &copy).as_mesh().unwrap();
        assert_eq!(mesh.triangle_count(), 24);
        assert!((mesh.volume() - 9.).abs() < 1e-9);
        d.undo_pending().unwrap();
        assert_eq!(d.graph, initial);

        let joined = run(&mut d, &selected, "Join");
        assert!(selected.iter().all(|id| !d.graph.nodes[id].preview()));
        let before_split = d.graph.clone();
        let split = run(&mut d, &joined, "SplitDisjointMesh");
        assert_eq!(split.len(), 2);
        d.evaluate();
        let volume: f64 = split
            .iter()
            .map(|id| d.last_eval.outputs[id][0].as_mesh().unwrap().volume())
            .sum();
        assert!((volume - 9.).abs() < 1e-9);
        assert!(!d.graph.nodes[joined.first().unwrap()].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before_split);
    }

    #[test]
    fn primitives_use_arguments_and_are_single_undo_steps() {
        let mut d = doc();
        let selected = run(&mut d, &BTreeSet::new(), "_Box 10,20,30");
        let mesh = first(&mut d, &selected).as_mesh().unwrap();
        assert!((mesh.volume().abs() - 6000.0).abs() < 1e-8);
        d.undo_pending().unwrap();
        assert!(d.graph.nodes.is_empty());
        d.redo_pending().unwrap();
        assert!(first(&mut d, &selected).as_mesh().is_some());
    }
    #[test]
    fn flip_reverses_mixed_mesh_and_curve_selection_in_one_undo_step() {
        let mut d = doc();
        let line = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 0 0");
        let mesh = run(&mut d, &BTreeSet::new(), "Box 2 2 2");
        let selected: BTreeSet<_> = line.union(&mesh).copied().collect();
        let before = d.graph.clone();
        let flipped = run(&mut d, &selected, "Flip");
        d.evaluate();
        assert_eq!(flipped.len(), 2);
        assert!(selected.iter().all(|id| !d.graph.nodes[id].preview()));
        assert!(flipped.iter().any(|id| d.last_eval.outputs[id][0]
            .as_mesh()
            .is_some_and(|mesh| (mesh.volume() + 8.0).abs() < 1e-9)));
        assert!(flipped.iter().any(|id| d.last_eval.outputs[id][0]
            .as_curve()
            .is_some_and(|curve| curve.point_at(0.0) == Vec3::new(2.0, 0.0, 0.0))));
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
    }

    #[test]
    fn operations_preserve_dependency_and_undo_source_preview() {
        let mut d = doc();
        let circle = run(&mut d, &BTreeSet::new(), "Circle 5");
        let before = d.graph.clone();
        let moved = run(&mut d, &circle, "Move 10 0 0");
        assert!(!d.graph.nodes[circle.first().unwrap()].preview());
        let curve = first(&mut d, &moved).as_curve().unwrap();
        assert!((curve.point_at(0.0) - Vec3::new(15.0, 0.0, 0.0)).length() < 1e-8);
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
        let length = run(&mut d, &circle, "Length");
        assert!(
            (first(&mut d, &length).as_number().unwrap() - 10.0 * std::f64::consts::PI).abs()
                < 1e-8
        );
    }
    #[test]
    fn rejects_wrong_selection_extra_arguments_and_nonfinite_without_mutation() {
        let mut d = doc();
        for input in [
            "Circle 2 3",
            "Line",
            "Scale 2",
            "Box 1 -2 3",
            "Circle NaN",
            "Circle inf",
            "Circle 1e308",
            "Unknown 3",
            "Series 0 1 2.5",
        ] {
            assert!(execute(&mut d, &BTreeSet::new(), input).is_err(), "{input}");
            assert!(d.graph.nodes.is_empty());
            assert!(d.pending.is_empty());
        }
        let box_ids = run(&mut d, &BTreeSet::new(), "Box 1 2 3");
        let before = d.graph.clone();
        let pending = d.pending.clone();
        assert!(execute(&mut d, &box_ids, "Length").is_err());
        assert_eq!(d.graph, before);
        assert_eq!(d.pending, pending);
    }
    #[test]
    fn explode_and_join_round_trip_an_extrudable_profile_with_undo() {
        let mut d = doc();
        let rectangle = run(&mut d, &BTreeSet::new(), "Rectangle 4 3");
        let original = d.graph.clone();
        assert!(execute(&mut d, &rectangle, "Join").is_err());
        assert_eq!(d.graph, original);

        let segments = run(&mut d, &rectangle, "Explode");
        assert_eq!(segments.len(), 4);
        d.evaluate();
        assert!(segments
            .iter()
            .all(|id| d.last_eval.outputs[id][0].as_curve().is_some()));
        assert!(!d.graph.nodes[rectangle.first().unwrap()].preview());

        let before_join = d.graph.clone();
        let joined = run(&mut d, &segments, "Join");
        assert_eq!(joined.len(), 1);
        let before_extrude = d.graph.clone();
        let extruded = run(&mut d, &joined, "ExtrudeCrv 2");
        let Value::List(outputs) = first(&mut d, &extruded) else {
            panic!("extrusion should map over the joined curve list");
        };
        assert!((outputs[0].as_mesh().unwrap().volume() - 24.0).abs() < 1e-9);
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before_extrude);
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before_join);
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);
    }

    #[test]
    fn split_line_selects_both_pieces_and_trims_as_one_edit_per_command() {
        let mut d = doc();
        let line = run(&mut d, &BTreeSet::new(), "Line 0 0 0 8 0 0");
        let original = d.graph.clone();
        assert!(execute(&mut d, &line, "SplitCurve 1").is_err());
        assert_eq!(d.graph, original);
        let split = run(&mut d, &line, "SplitCurve 0.25");
        assert_eq!(split.len(), 2);
        d.evaluate();
        let mut lengths: Vec<_> = split
            .iter()
            .map(|id| d.last_eval.outputs[id][0].as_curve().unwrap().length())
            .collect();
        lengths.sort_by(f64::total_cmp);
        assert_eq!(lengths, [2.0, 6.0]);
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);
        let trimmed = run(&mut d, &line, "SubCrv 0.25 0.75");
        let curve = first(&mut d, &trimmed).as_curve().unwrap();
        assert_eq!(curve.point_at(0.0), Vec3::X * 2.0);
        assert_eq!(curve.point_at(1.0), Vec3::X * 6.0);
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);
    }

    #[test]
    fn loft_merges_selected_curves_and_keeps_atomic_history() {
        let mut d = doc();
        let circle = run(&mut d, &BTreeSet::new(), "Circle 2");
        let elevated = run(&mut d, &circle, "Copy 0 0 5");
        let selection = circle.union(&elevated).copied().collect();
        let before = d.graph.clone();
        let loft = run(&mut d, &selection, "Loft");
        assert!(first(&mut d, &loft).as_mesh().unwrap().triangle_count() > 0);
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
    }
    #[test]
    fn cutter_commands_preserve_unselected_cutter_geometry_and_support_undo() {
        let mut d = doc();
        let cutter = run(&mut d, &BTreeSet::new(), "Line 2 -2 0 2 2 0");
        let target = run(&mut d, &BTreeSet::new(), "Line 0 0 0 5 0 0");
        let target_id = *target.first().unwrap();
        let cutter_id = *cutter.first().unwrap();
        let selection = target.union(&cutter).copied().collect();
        let before = d.graph.clone();

        let intersection = run(&mut d, &selection, "Intersect");
        d.evaluate();
        let Value::List(points) = first(&mut d, &intersection) else {
            panic!()
        };
        assert!(matches!(points.as_slice(), [Value::Vector(p)] if *p == Vec3::X * 2.0));
        assert!(d.graph.nodes[&target_id].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);

        assert!(
            execute_with_target(&mut d, &selection, "Trim 0.4", Some(target_id), None, None)
                .is_err()
        );
        assert_eq!(d.graph, before);
        let trimmed =
            execute_with_target(&mut d, &selection, "Trim 0.2", Some(target_id), None, None)
                .unwrap();
        let Value::List(parts) = first(&mut d, &trimmed.selection) else {
            panic!()
        };
        assert_eq!(parts.len(), 1);
        assert!((parts[0].as_curve().unwrap().length() - 3.0).abs() < 1e-12);
        assert!(d.graph.nodes[&cutter_id].preview());
        assert!(!d.graph.nodes[&target_id].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);

        let split =
            execute_with_target(&mut d, &selection, "Split", Some(target_id), None, None).unwrap();
        assert_eq!(split.selection.len(), 2);
        d.evaluate();
        assert!(split
            .selection
            .iter()
            .all(|id| d.last_eval.outputs[id][0].as_curve().is_some()));
    }

    #[test]
    fn offset_keeps_original_and_records_corner_and_distance() {
        let mut d = doc();
        let original = run(&mut d, &BTreeSet::new(), "Rectangle 4 3");
        let before = d.graph.clone();
        assert!(execute(&mut d, &original, "Offset 0 round").is_err());
        assert_eq!(d.graph, before);

        let selection = run(&mut d, &original, "Offset -1 round 0.001");
        let Value::List(offsets) = first(&mut d, &selection) else {
            panic!()
        };
        assert!(matches!(offsets.as_slice(), [Value::Curve(c)] if c.is_closed()));
        let bounds = offsets[0].as_curve().unwrap().bbox();
        assert!(bounds.min.distance(Vec3::new(-1.0, -1.0, 0.0)) < 1e-12);
        assert!(d.graph.nodes[original.first().unwrap()].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
    }

    #[test]
    fn sweep_uses_the_rail_selected_in_the_command_window() {
        let mut d = doc();
        let section = run(&mut d, &BTreeSet::new(), "Line 0 0 0 3 0 0");
        let rail = run(&mut d, &BTreeSet::new(), "Line 0 0 0 0 0 5");
        let selection = section.union(&rail).copied().collect();
        let before = d.graph.clone();
        let result = execute_with_target(
            &mut d,
            &selection,
            "Sweep1 8",
            rail.first().copied(),
            None,
            None,
        )
        .unwrap();
        let value = first(&mut d, &result.selection);
        let mesh = value.as_mesh().unwrap();
        assert_eq!(mesh.triangle_count(), 8 * 8 * 2);
        assert!(mesh.positions.contains(&Vec3::new(3.0, 0.0, 5.0)));
        assert!(selection.iter().all(|node| d.graph.nodes[node].preview()));
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
    }

    #[test]
    fn sweep_two_keeps_the_chosen_rails_separate_from_the_sections() {
        let mut d = doc();
        let section = run(&mut d, &BTreeSet::new(), "Line 0 0 0 3 0 0");
        let first_rail = run(&mut d, &BTreeSet::new(), "Line 0 0 0 0 5 0");
        let second_rail = run(&mut d, &BTreeSet::new(), "Line 3 0 0 4 5 0");
        let selection = section
            .iter()
            .chain(&first_rail)
            .chain(&second_rail)
            .copied()
            .collect();
        let result = execute_with_target(
            &mut d,
            &selection,
            "Sweep2 8",
            first_rail.first().copied(),
            second_rail.first().copied(),
            None,
        )
        .unwrap();
        let mesh = first(&mut d, &result.selection);
        let mesh = mesh.as_mesh().unwrap();
        assert_eq!(mesh.triangle_count(), 8 * 8 * 2);
        assert!(mesh.positions.contains(&Vec3::new(4.0, 5.0, 0.0)));
    }

    #[test]
    fn corner_commands_replace_both_previews_and_undo_as_one_change() {
        let mut d = doc();
        let a = run(&mut d, &BTreeSet::new(), "Line 5 0 0 0 0 0");
        let b = run(&mut d, &BTreeSet::new(), "Line 0 5 0 0 0 0");
        let selection: BTreeSet<_> = a.union(&b).copied().collect();
        let before = d.graph.clone();
        assert!(execute(&mut d, &selection, "Fillet 9").is_err());
        assert_eq!(d.graph, before);
        for command in ["Fillet 1", "Chamfer 1 2"] {
            let result = run(&mut d, &selection, command);
            assert_eq!(
                first(&mut d, &result).as_curve().unwrap().exploded().len(),
                3
            );
            assert!(selection.iter().all(|id| !d.graph.nodes[id].preview()));
            d.undo_pending().unwrap();
            assert_eq!(d.graph, before);
        }
    }

    #[test]
    fn projects_a_point_to_the_requested_world_plane_and_undoes_preview() {
        let mut d = doc();
        let source = run(&mut d, &BTreeSet::new(), "Point 2 3 4");
        let before = d.graph.clone();
        let result = run(&mut d, &source, "ProjectToCPlane xz");
        assert!(
            matches!(first(&mut d, &result), Value::Vector(point) if point == Vec3::new(2., 0., 4.))
        );
        assert!(!d.graph.nodes[source.first().unwrap()].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
    }

    #[test]
    fn projects_a_curve_to_the_mesh_chosen_in_the_command_window() {
        let mut d = doc();
        let source = run(&mut d, &BTreeSet::new(), "Line -1 2 2 5 2 2");
        let profile = run(&mut d, &BTreeSet::new(), "Rectangle 4 4");
        let target = run(&mut d, &profile, "PlanarSrf");
        let selection = source.union(&target).copied().collect();
        let result = execute_with_target(
            &mut d,
            &selection,
            "Project",
            target.first().copied(),
            None,
            None,
        )
        .unwrap();
        let Value::List(projected) = first(&mut d, &result.selection) else {
            panic!("expected projected curve output");
        };
        assert_eq!(projected.len(), 1);
        let curve = projected[0].as_curve().unwrap();
        assert!((curve.length() - 4.0).abs() < 1e-9);
        assert!(curve.point_at(0.).z.abs() < 1e-12);
        assert!(curve.point_at(1.).z.abs() < 1e-12);
    }

    #[test]
    fn projects_to_a_construction_plane_with_a_translated_origin() {
        let mut d = doc();
        let source = run(&mut d, &BTreeSet::new(), "Point 1 2 4");
        let plane = mantis_kernel::Plane::world_xy_at(mantis_kernel::Vec3::new(0.0, 0.0, 2.0));
        let result =
            execute_with_target(&mut d, &source, "ProjectToCPlane", None, None, Some(plane))
                .unwrap();
        assert_eq!(
            first(&mut d, &result.selection).as_vector(),
            Some(mantis_kernel::Vec3::new(1.0, 2.0, 2.0))
        );
    }

    #[test]
    fn spatial_rotation_uses_two_axis_points_and_can_keep_the_source() {
        let mut d = doc();
        let source = run(&mut d, &BTreeSet::new(), "Point 3 2 3");
        let result = run(&mut d, &source, "Rotate3D 1 2 3 1 3 3 90 copy");
        let point = first(&mut d, &result).as_vector().unwrap();
        assert!(point.distance(mantis_kernel::Vec3::new(1.0, 2.0, 1.0)) < 1e-12);
        assert!(d.graph.nodes[source.first().unwrap()].preview());
        assert!(execute(&mut d, &source, "Rotate3D 1 2 3 1 2 3 90").is_err());
    }

    #[test]
    fn mirror_three_points_uses_a_translated_plane() {
        let mut d = doc();
        let source = run(&mut d, &BTreeSet::new(), "Point 3 1 4");
        let result = run(&mut d, &source, "Mirror 3Point 2 0 0 2 1 0 2 0 1");
        let point = first(&mut d, &result).as_vector().unwrap();
        assert!(point.distance(mantis_kernel::Vec3::new(1.0, 1.0, 4.0)) < 1e-12);
        assert!(!d.graph.nodes[source.first().unwrap()].preview());
        assert!(execute(&mut d, &source, "Mirror 3Point 1 0 0 2 0 0 3 0 0").is_err());
    }

    #[test]
    fn closed_profiles_report_area_and_create_a_centroid_point() {
        let mut d = doc();
        let ellipse = run(&mut d, &BTreeSet::new(), "Ellipse 5 3 1 2 4");
        let area = run(&mut d, &ellipse, "Area");
        let centroid = run(&mut d, &ellipse, "AreaCentroid");
        assert!(
            (first(&mut d, &area).as_number().unwrap() - 15.0 * std::f64::consts::PI).abs() < 1e-12
        );
        assert!(
            first(&mut d, &centroid)
                .as_vector()
                .unwrap()
                .distance(mantis_kernel::Vec3::new(1.0, 2.0, 4.0))
                < 1e-12
        );
    }

    #[test]
    fn close_curve_bridges_an_arc_and_adjusts_a_nearly_closed_polyline() {
        let mut d = doc();
        let empty = BTreeSet::new();
        let arc = run(&mut d, &empty, "Arc 2 0 180");
        let original = d.graph.clone();
        let closed = run(&mut d, &arc, "CloseCrv");
        let curve = first(&mut d, &closed).as_curve().unwrap();
        let mantis_kernel::Curve::PolyCurve(profile) = curve.as_ref() else {
            panic!("expected the original arc and a closing segment");
        };
        assert!(profile.is_closed());
        assert!(matches!(
            profile.segments(),
            [
                mantis_kernel::Curve::Arc { .. },
                mantis_kernel::Curve::Line { .. }
            ]
        ));
        assert!(!d.graph.nodes[arc.first().unwrap()].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);

        let near_arc = run(&mut d, &empty, "Arc 2 0 359.99");
        let closed = run(&mut d, &near_arc, "CloseCrv");
        let adjusted = first(&mut d, &closed).as_curve().unwrap();
        assert!(adjusted.is_closed());
        assert!(adjusted.point_at(0.0).distance(adjusted.point_at(1.0)) < 1e-10);

        let line = run(
            &mut d,
            &empty,
            "Polyline 0 0 0 4 0 0 4 3 0 0 3 0 0.0001 0 0",
        );
        let closed = run(&mut d, &line, "CloseCrv 0.001");
        let curve = first(&mut d, &closed).as_curve().unwrap();
        assert_eq!(
            *curve,
            mantis_kernel::Curve::Polyline {
                points: vec![
                    Vec3::ZERO,
                    Vec3::new(4.0, 0.0, 0.0),
                    Vec3::new(4.0, 3.0, 0.0),
                    Vec3::new(0.0, 3.0, 0.0)
                ],
                closed: true,
            }
        );
        let mesh = run(&mut d, &closed, "PlanarSrf");
        assert!((first(&mut d, &mesh).as_mesh().unwrap().area() - 12.0).abs() < 1e-10);
        assert!(execute(&mut d, &closed, "CloseCrv").is_err());
    }

    #[test]
    fn set_point_aligns_requested_coordinates_and_preserves_the_free_axes() {
        let mut d = doc();
        let line = run(&mut d, &BTreeSet::new(), "Line -1 5 2 7 8 6");
        let original = d.graph.clone();
        let flat = run(&mut d, &line, "SetPt xy 3 4");
        let curve = first(&mut d, &flat).as_curve().unwrap();
        assert_eq!(curve.point_at(0.0), Vec3::new(3.0, 4.0, 2.0));
        assert_eq!(curve.point_at(1.0), Vec3::new(3.0, 4.0, 6.0));
        assert!(!d.graph.nodes[line.first().unwrap()].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);

        let point = run(&mut d, &BTreeSet::new(), "Point 9 11 13");
        let plane = mantis_kernel::Plane {
            origin: Vec3::new(7.0, 8.0, 9.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let copy = execute_with_target(
            &mut d,
            &point,
            "SetPt xz 5 6 cplane copy",
            None,
            None,
            Some(plane),
        )
        .unwrap();
        assert_eq!(
            first(&mut d, &copy.selection).as_vector(),
            Some(Vec3::new(13.0, 13.0, 13.0))
        );
        assert!(d.graph.nodes[point.first().unwrap()].preview());
        assert!(execute(&mut d, &point, "SetPt xz 5").is_err());
        assert!(execute(&mut d, &point, "SetPt xxx 5 6 7").is_err());
    }

    #[test]
    fn align_moves_bounds_in_the_construction_plane_and_undoes_as_one_edit() {
        let mut d = doc();
        let empty = BTreeSet::new();
        let line = run(&mut d, &empty, "Line 4 5 9 9 8 12");
        let circle = run(&mut d, &empty, "Circle 2 0 13 2");
        let objects: BTreeSet<_> = line.union(&circle).copied().collect();
        let original = d.graph.clone();
        let plane = mantis_kernel::Plane {
            origin: Vec3::new(7.0, 8.0, 9.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let aligned =
            execute_with_target(&mut d, &objects, "Align Left", None, None, Some(plane)).unwrap();
        d.evaluate();
        assert_eq!(aligned.selection.len(), 2);
        for id in &aligned.selection {
            let curve = d.last_eval.outputs[id][0].as_curve().unwrap();
            assert!((curve.bbox().min.y - 5.0).abs() < 1e-12);
        }
        assert!(objects.iter().all(|id| !d.graph.nodes[id].preview()));
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);

        let aligned = execute_with_target(
            &mut d,
            &objects,
            "Align Concentric 40 21 30 CPlane",
            None,
            None,
            Some(plane),
        )
        .unwrap();
        d.evaluate();
        for id in &aligned.selection {
            let curve = d.last_eval.outputs[id][0].as_curve().unwrap();
            let center = curve.bbox().center();
            assert!((center.y - 21.0).abs() < 1e-12);
            assert!((center.z - 30.0).abs() < 1e-12);
            assert!(center.x < 10.0);
        }
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);

        let measure = run(&mut d, &circle, "Length");
        let invalid = objects.union(&measure).copied().collect();
        let before_invalid = d.graph.clone();
        assert!(execute(&mut d, &invalid, "Align Right World").is_err());
        assert_eq!(d.graph, before_invalid);
    }

    #[test]
    fn distribute_spaces_mixed_width_objects_by_their_gaps_or_centers() {
        let mut d = doc();
        let objects: BTreeSet<_> = [
            "Line 4 0 9 4 2 9",
            "Line 5 7 10 5 11 10",
            "Line 6 20 11 6 26 11",
        ]
        .into_iter()
        .flat_map(|command| run(&mut d, &BTreeSet::new(), command))
        .collect();
        let original = d.graph.clone();
        let plane = mantis_kernel::Plane {
            origin: Vec3::new(7.0, 8.0, 9.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let arranged = execute_with_target(
            &mut d,
            &objects,
            "Distribute XAxis Gap Automatic CPlane",
            None,
            None,
            Some(plane),
        )
        .unwrap();
        d.evaluate();
        let ranges = |doc: &Document, ids: &BTreeSet<NodeId>| {
            let mut ranges: Vec<_> = ids
                .iter()
                .map(|id| doc.last_eval.outputs[id][0].as_curve().unwrap().bbox())
                .collect();
            ranges.sort_by(|left, right| left.min.x.total_cmp(&right.min.x));
            ranges
        };
        let automatic = ranges(&d, &arranged.selection);
        for (bounds, (min, max)) in automatic
            .iter()
            .zip([(0.0, 2.0), (9.0, 13.0), (20.0, 26.0)])
        {
            assert_eq!((bounds.min.y, bounds.max.y), (min, max));
        }
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);

        let manual = run(&mut d, &objects, "Distribute YAxis Center 4 World");
        d.evaluate();
        for (bounds, center) in ranges(&d, &manual).iter().zip([1.0, 5.0, 9.0]) {
            assert_eq!(bounds.center().y, center);
        }
        d.undo_pending().unwrap();
        assert_eq!(d.graph, original);
        assert!(execute(&mut d, &objects, "Distribute XAxis Gap -1").is_err());
        assert_eq!(d.graph, original);
    }

    #[test]
    fn shared_layers_group_geometry_and_restore_visibility_with_undo() {
        use crate::viewport::{layers, ViewportPanel};
        let mut d = doc();
        let mut viewport = ViewportPanel::new();
        let empty = BTreeSet::new();
        viewport
            .layer_command(&mut d, &empty, &["add", "Fixture"])
            .unwrap();
        viewport
            .layer_command(&mut d, &empty, &["current", "fixture"])
            .unwrap();
        let layer = viewport.active_layer(&d.graph).unwrap();
        let part = execute_in_layer(&mut d, &empty, "Box 4 4 4", Some(layer))
            .unwrap()
            .selection;
        let original = *part.first().unwrap();
        assert_eq!(
            layers::membership(&d.graph, &d.graph.nodes[&original]),
            Some(layer)
        );
        viewport
            .layer_command(&mut d, &part, &["current", "Default"])
            .unwrap();
        let copied = execute_in_layer(&mut d, &part, "Copy 5 0 0", None)
            .unwrap()
            .selection;
        let copy = *copied.first().unwrap();
        assert_eq!(
            layers::membership(&d.graph, &d.graph.nodes[&copy]),
            Some(layer)
        );
        viewport
            .layer_command(&mut d, &empty, &["rename", "Fixture", "|", "Fixtures"])
            .unwrap();
        let both = BTreeSet::from([original, copy]);
        assert_eq!(
            viewport
                .layer_command(&mut d, &empty, &["select", "Fixtures"])
                .unwrap()
                .0,
            both
        );
        let before_selection = d.graph.clone();
        for (command, args) in [
            ("SelLayer", &["fixtures"][..]),
            ("SelLayerNumber", &["1"][..]),
        ] {
            assert_eq!(
                viewport
                    .select_layer_command(&mut d, &empty, command, args)
                    .unwrap()
                    .0,
                both
            );
        }
        assert!(viewport
            .select_layer_command(&mut d, &empty, "SelLayerNumber", &["0"])
            .unwrap()
            .0
            .is_empty());
        assert!(viewport
            .select_layer_command(&mut d, &empty, "SelLayerNumber", &["2"])
            .is_err());
        d.evaluate();
        viewport.rebuild_scene(&d, &empty);
        assert!(viewport
            .select_layer_command(&mut d, &empty, "SelLayer", &["Pick"])
            .unwrap()
            .0
            .is_empty());
        assert_eq!(
            viewport.select_picked_layer(d.display_graph(), original),
            Some(both.clone())
        );
        assert_eq!(d.graph, before_selection);
        assert!(viewport
            .layer_command(&mut d, &both, &["delete", "Fixtures"])
            .is_err());
        let before = d.graph.clone();
        assert!(viewport
            .layer_command(&mut d, &both, &["hide", "Fixtures"])
            .unwrap()
            .0
            .is_empty());
        assert!(!visible_mesh_obj(&mut d, &viewport.object_visibility)
            .is_ok_and(|obj| obj.contains("\nv ")));
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
        assert!(visible_mesh_obj(&mut d, &viewport.object_visibility)
            .unwrap()
            .contains("\nv "));
        viewport.change_layer(&mut d, &both, "Default").unwrap();
        viewport
            .layer_command(&mut d, &empty, &["delete", "Fixtures"])
            .unwrap();
        assert!(both.iter().all(|id| d.graph.nodes.contains_key(id)));
    }

    #[test]
    fn nested_object_groups_are_selected_and_released_at_the_requested_level() {
        use crate::viewport::ViewportPanel;
        let mut d = doc();
        let mut viewport = ViewportPanel::new();
        let empty = BTreeSet::new();
        let first = run(&mut d, &empty, "Point 1 2 3");
        let second = run(&mut d, &empty, "Point 4 5 6");
        let third = run(&mut d, &empty, "Point 7 8 9");
        let pair: BTreeSet<_> = first.union(&second).copied().collect();
        let all: BTreeSet<_> = pair.union(&third).copied().collect();
        viewport
            .group_command(&mut d, &pair, "Group", &["Pair"])
            .unwrap();
        viewport
            .group_command(&mut d, &all, "Group", &["Assembly"])
            .unwrap();
        d.evaluate();
        viewport.rebuild_scene(&d, &empty);
        assert_eq!(
            viewport.picked_group(&d.graph, *first.first().unwrap()),
            all
        );
        assert_eq!(
            viewport
                .group_command(&mut d, &empty, "SelGroup", &["Pair"])
                .unwrap()
                .0,
            pair
        );
        let grouped = d.graph.clone();
        let moved = run(&mut d, &all, "Move 0 2 0");
        assert_eq!(
            viewport
                .group_command(&mut d, &empty, "SelGroup", &["Assembly"])
                .unwrap()
                .0,
            moved
        );
        d.undo_pending().unwrap();
        assert_eq!(d.graph, grouped);
        viewport
            .group_command(&mut d, &first, "Ungroup", &[])
            .unwrap();
        assert_eq!(
            viewport
                .group_command(&mut d, &empty, "SelGroup", &["Pair"])
                .unwrap()
                .0,
            pair
        );
        assert!(viewport
            .group_command(&mut d, &empty, "SelGroup", &["Assembly"])
            .is_err());
        d.undo_pending().unwrap();
        viewport
            .group_command(&mut d, &first, "UngroupAll", &[])
            .unwrap();
        assert!(viewport
            .group_command(&mut d, &empty, "SelGroup", &["Pair"])
            .is_err());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, grouped);
    }

    #[test]
    fn curve_boolean_uses_the_chosen_target_and_outputs_individual_boundaries() {
        let mut d = doc();
        let inner = run(&mut d, &BTreeSet::new(), "Circle 1 2 2 0");
        let outer = run(&mut d, &BTreeSet::new(), "Rectangle 4 4");
        let input = inner.union(&outer).copied().collect();
        let initial = d.graph.clone();
        let result = execute_with_target(
            &mut d,
            &input,
            "CurveBoolean Difference 64",
            outer.first().copied(),
            None,
            None,
        )
        .unwrap();
        assert_eq!(result.selection.len(), 2);
        assert!(input.iter().all(|id| d.graph.nodes[id].preview()));
        let mesh = run(&mut d, &result.selection, "PlanarSrf");
        assert!(
            (first(&mut d, &mesh).as_mesh().unwrap().area() - (16.0 - std::f64::consts::PI)).abs()
                < 0.01
        );
        d.undo_pending().unwrap();
        d.undo_pending().unwrap();
        assert_eq!(d.graph, initial);
        assert!(execute(&mut d, &input, "CurveBoolean Pick 4 4 0").is_err());
        assert_eq!(d.graph, initial);
    }

    #[test]
    fn cage_selection_finds_shared_controls_and_all_their_captives() {
        let mut d = doc();
        let first = run(&mut d, &BTreeSet::new(), "Box 2 2 2");
        let second = run(&mut d, &first, "Copy 4 0 0");
        let original = first.union(&second).copied().collect();
        let caged = run(&mut d, &original, "CageEdit");
        assert_eq!(caged.len(), 2);
        let before = d.graph.clone();
        let one = BTreeSet::from([*caged.first().unwrap()]);
        let selected = select_cage_links(&d.graph, &one, true, &[])
            .unwrap()
            .selection;
        assert_eq!(selected.len(), 8);
        let one_control = BTreeSet::from([*selected.first().unwrap()]);
        assert_eq!(
            select_cage_links(&d.graph, &one_control, false, &[])
                .unwrap()
                .selection,
            caged
        );
        assert_eq!(d.graph, before);
    }

    #[test]
    fn cage_edit_rigid_keeps_line_length_and_copy_keeps_its_source_visible() {
        let mut d = doc();
        let input = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 2 2");
        let caged = run(&mut d, &input, "CageEdit 8 0 0 1 Rigid Copy");
        let original = *input.first().unwrap();
        let result = *caged.first().unwrap();
        assert_ne!(
            d.graph.nodes[&original].params.get("__preview"),
            Some(&ParamValue::Bool(false))
        );
        d.evaluate();
        let Value::Curve(curve) = &d.last_eval.outputs[&result][0] else {
            panic!("Expected a rigidly moved line");
        };
        let mantis_kernel::Curve::Line { a, b } = **curve else {
            panic!("Rigid CageEdit must preserve the line type");
        };
        assert!((a.distance(b) - 12.0_f64.sqrt()).abs() < 1e-9);
        assert!(
            a.lerp(b, 0.5)
                .distance(mantis_kernel::Vec3::new(1.0, 1.0, 1.125))
                < 1e-9
        );
    }

    #[test]
    fn cage_edit_reuses_live_controls_for_new_geometry() {
        let mut d = doc();
        let line = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 2 2");
        let caged = run(&mut d, &line, "CageEdit 8 0 0 1");
        let first = *caged.first().unwrap();
        let other = run(&mut d, &BTreeSet::new(), "Line 0 2 0 2 2 2");
        let before = d.graph.clone();
        assert!(execute(&mut d, &other, "CageEdit Reuse").is_err());
        assert_eq!(d.graph, before);

        let selected = caged.union(&other).copied().collect();
        let added = run(&mut d, &selected, "CageEdit Reuse");
        let second = *added.first().unwrap();
        let cage_inputs = |id| {
            d.graph
                .edges
                .iter()
                .filter(|edge| edge.to.0 == id && (1..=10).contains(&edge.to.1))
                .map(|edge| (edge.to.1, edge.from))
                .collect::<BTreeMap<_, _>>()
        };
        let first_inputs = cage_inputs(first);
        assert_eq!(first_inputs.len(), 10);
        assert_eq!(cage_inputs(second), first_inputs);
        assert!(d.graph.nodes[&first].preview());
        assert!(!d.graph.nodes[other.first().unwrap()].preview());
        d.evaluate();
        for id in [first, second] {
            let bounds = d.last_eval.outputs[&id][0].geometry_bounds(None).unwrap();
            assert!((bounds.max.z - 3.0).abs() < 1e-9);
        }
        let last_corner = first_inputs[&10].0;
        let slider = d
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (last_corner, 2))
            .unwrap()
            .from
            .0;
        d.apply_ops(vec![GraphOp::SetParam {
            id: slider,
            key: "value".into(),
            value: ParamValue::Number(3.5),
        }])
        .unwrap();
        d.evaluate();
        for id in [first, second] {
            let bounds = d.last_eval.outputs[&id][0].geometry_bounds(None).unwrap();
            assert!((bounds.max.z - 3.5).abs() < 1e-9);
        }
        d.undo_pending().unwrap();
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
    }

    #[test]
    fn cage_edit_local_fades_reused_control_motion_beyond_the_rest_box() {
        let mut d = doc();
        let source = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 2 2");
        let caged = run(&mut d, &source, "CageEdit 8 0 0 1");
        let other = run(&mut d, &BTreeSet::new(), "Line -2 1 1 4 1 1");
        let selected = caged.union(&other).copied().collect();
        let before = d.graph.clone();
        assert!(execute(&mut d, &selected, "CageEdit Reuse Local -1").is_err());
        assert_eq!(d.graph, before);

        let added = run(&mut d, &selected, "CageEdit Reuse Local 1");
        let result = *added.first().unwrap();
        d.evaluate();
        let Value::Curve(curve) = &d.last_eval.outputs[&result][0] else {
            panic!("Expected an evaluated local cage deformation");
        };
        let mantis_kernel::Curve::Polyline { points, .. } = &**curve else {
            panic!("Expected a curve across the falloff region to become a polyline");
        };
        for (x, z) in [(-2.0, 1.0), (2.0, 1.25), (2.5, 1.15625), (4.0, 1.0)] {
            let expected = mantis_kernel::Vec3::new(x, 1.0, z);
            assert!(points.iter().any(|point| point.distance(expected) < 1e-9));
        }
    }

    #[test]
    fn cage_points_command_shows_corners_and_moves_shared_cage_geometry_in_one_edit() {
        use crate::viewport::ViewportPanel;

        let mut d = doc();
        let line = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 2 2");
        let first = run(&mut d, &line, "CageEdit 8 0 0 1");
        let other = run(&mut d, &BTreeSet::new(), "Line 0 2 0 2 2 2");
        let selected = first.union(&other).copied().collect();
        let second = run(&mut d, &selected, "CageEdit Reuse");
        d.evaluate();
        let mut viewport = ViewportPanel::new();
        viewport.rebuild_scene(&d, &first);
        assert_eq!(
            viewport
                .control_points_command(&d, "CagePointsOn", &[], &first)
                .unwrap(),
            "Showing 8 cage control points."
        );

        let before = d.graph.clone();
        assert_eq!(run(&mut d, &first, "CageEdit Point 8 2 2 3.5"), first);
        assert_eq!(d.graph.edges, before.edges);
        assert_eq!(d.graph.nodes.len(), before.nodes.len());
        d.evaluate();
        for id in first.union(&second) {
            let bounds = d.last_eval.outputs[id][0].geometry_bounds(None).unwrap();
            assert!((bounds.max.z - 3.5).abs() < 1e-9);
        }
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
    }

    #[test]
    fn moving_a_cage_point_preserves_an_independent_use_of_its_coordinate() {
        let mut d = doc();
        let line = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 2 2");
        let caged = run(&mut d, &line, "CageEdit 8 0 0 1");
        let cage = *caged.first().unwrap();
        let original = cage_corner_sources(&d.graph, cage).unwrap()[7];
        let z = d
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (original.0, 2))
            .unwrap()
            .from;
        let independent = new_node_id();
        d.apply_ops(vec![
            GraphOp::AddNode {
                id: independent,
                type_name: "point_xyz".into(),
                pos: (0.0, 0.0),
            },
            GraphOp::Connect {
                from: z,
                to: (independent, 2),
            },
        ])
        .unwrap();
        d.evaluate();
        let before = d.last_eval.outputs[&independent][0].clone();

        run(&mut d, &caged, "CageEdit Point 8 0 2 3.5");
        let replaced = cage_corner_sources(&d.graph, cage).unwrap()[7];
        assert_ne!(replaced, original);
        d.evaluate();
        assert_eq!(d.last_eval.outputs[&independent][0], before);
        assert_eq!(
            d.last_eval.outputs[&replaced.0][0],
            Value::Vector(mantis_kernel::Vec3::new(0.0, 2.0, 3.5))
        );

        run(&mut d, &caged, "CageEdit Point 8 1 2 3.5");
        assert_eq!(cage_corner_sources(&d.graph, cage).unwrap()[7], replaced);
    }

    #[test]
    fn standalone_cage_attaches_new_geometry_and_keeps_its_guides_out_of_dxf() {
        use crate::viewport::{ObjectVisibility, ViewportPanel};
        use mantis_kernel::dxf::{self, DxfGeometry};

        let mut d = doc();
        let cage = run(&mut d, &BTreeSet::new(), "Cage 0 0 0 2 2 2");
        let cage_id = *cage.first().unwrap();
        d.evaluate();
        assert!(
            matches!(&d.last_eval.outputs[&cage_id][0], Value::List(edges) if edges.len() == 12)
        );
        let mut viewport = ViewportPanel::new();
        viewport.rebuild_scene(&d, &cage);
        assert_eq!(
            viewport
                .control_points_command(&d, "CagePointsOn", &[], &cage)
                .unwrap(),
            "Showing 8 cage control points."
        );
        let visibility = ObjectVisibility::default();
        assert!(visible_dxf(&mut d, &visibility).is_err());
        run(&mut d, &cage, "CageEdit Point 8 2 2 3");

        let line = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 2 2");
        let selected = cage.union(&line).copied().collect();
        let result = run(&mut d, &selected, "CageEdit Reuse");
        let result_id = *result.first().unwrap();
        assert_eq!(
            cage_corner_sources(&d.graph, cage_id),
            cage_corner_sources(&d.graph, result_id)
        );
        assert_eq!(
            select_cage_links(&d.graph, &cage, false, &[])
                .unwrap()
                .selection,
            result
        );
        let (drawing, _) = visible_dxf(&mut d, &visibility).unwrap();
        let drawing = dxf::read_ascii(drawing.as_bytes()).unwrap();
        let [entity] = drawing.entities.as_slice() else {
            panic!("Only the captive curve should be exported");
        };
        let DxfGeometry::Curve(mantis_kernel::Curve::Nurbs(curve)) = &entity.geometry else {
            panic!("Expected the exact deformed spline");
        };
        assert!((curve.point_at(1.0).z - 3.0).abs() < 1e-9);
    }

    #[test]
    fn bounding_box_creates_cumulative_and_individual_world_boxes() {
        let mut d = doc();
        let first = run(&mut d, &BTreeSet::new(), "Box 2 2 2");
        let second = run(&mut d, &first, "Copy 5 0 0");
        let selection = first.union(&second).copied().collect();
        let cumulative = run(&mut d, &selection, "BoundingBox Box");
        let individual = run(&mut d, &selection, "BoundingBox World Cumulative=No");
        d.evaluate();
        assert_eq!(cumulative.len(), 1);
        assert_eq!(individual.len(), 2);
        let combined = d.last_eval.outputs[cumulative.first().unwrap()][0]
            .as_mesh()
            .unwrap();
        assert_eq!(combined.positions.len(), 24);
        assert_eq!(combined.bbox().max, mantis_kernel::Vec3::new(7.0, 2.0, 2.0));
        assert!((combined.volume() - 28.0).abs() < 1e-9);
        for id in individual {
            let mesh = d.last_eval.outputs[&id][0].as_mesh().unwrap();
            assert!((mesh.volume() - 8.0).abs() < 1e-9);
        }
    }

    #[test]
    fn bounding_box_on_an_inclined_construction_plane_is_a_closed_rectangle() {
        use mantis_kernel::Vec3;

        let mut d = doc();
        let profile = run(&mut d, &BTreeSet::new(), "Rectangle 2 4");
        let tilted = run(&mut d, &profile, "Rotate3D 0 0 0 1 0 0 45");
        let plane =
            Plane::world_xy().rotated_about(Vec3::ZERO, Vec3::X, std::f64::consts::FRAC_PI_4);
        let result = execute_viewport_command(&mut d, &tilted, "BoundingBox CPlane", plane, None)
            .unwrap()
            .selection;
        d.evaluate();
        let outline = d.last_eval.outputs[result.first().unwrap()][0]
            .as_curve()
            .unwrap();
        let mantis_kernel::Curve::Polyline { points, closed } = &*outline else {
            panic!("Expected planar bounds as a closed rectangle");
        };
        assert!(*closed);
        assert_eq!(points.len(), 4);
        assert!((outline.length() - 12.0).abs() < 1e-9);
        assert!(points
            .iter()
            .all(|point| point.dot(plane.normal()).abs() < 1e-9));
    }

    #[test]
    fn bounding_box_curve_output_exports_six_closed_rectangles_for_a_solid() {
        use crate::viewport::ObjectVisibility;
        use mantis_kernel::dxf::{self, DxfGeometry};

        let mut d = doc();
        let object = run(&mut d, &BTreeSet::new(), "Box 2 3 4");
        let bounds = run(&mut d, &object, "BoundingBox Output=Curves");
        assert_eq!(bounds.len(), 1);
        let (file, omitted) = visible_dxf(&mut d, &ObjectVisibility::default()).unwrap();
        assert_eq!(omitted, 1);
        let drawing = dxf::read_ascii(file.as_bytes()).unwrap();
        let mut perimeters = Vec::new();
        for entity in &drawing.entities {
            let DxfGeometry::Curve(curve) = &entity.geometry else {
                panic!("Expected a bounding face curve");
            };
            assert!(curve.is_closed());
            perimeters.push(curve.length());
        }
        perimeters.sort_by(f64::total_cmp);
        assert_eq!(perimeters, [10.0, 10.0, 12.0, 12.0, 14.0, 14.0]);
    }

    #[test]
    fn bounding_box_report_measures_in_the_requested_frame_without_editing_the_model() {
        use mantis_kernel::Vec3;

        let mut d = doc();
        let first = run(&mut d, &BTreeSet::new(), "Box 2 3 4");
        let second = run(&mut d, &first, "Copy 5 0 0");
        let selected = first.union(&second).copied().collect();
        let before = d.graph.clone();
        let group = execute(&mut d, &selected, "BoundingBox Output=None").unwrap();
        assert_eq!(group.selection, selected);
        assert_eq!(
            group.message,
            "World bounding box · 7 × 3 × 4 · Min (0, 0, 0) · Max (7, 3, 4)"
        );
        let individual =
            execute(&mut d, &selected, "BoundingBox Output=None Cumulative=No").unwrap();
        assert!(individual
            .message
            .contains("Object 1 · 2 × 3 × 4 · Min (0, 0, 0) · Max (2, 3, 4)"));
        assert!(individual
            .message
            .contains("Object 2 · 2 × 3 × 4 · Min (5, 0, 0) · Max (7, 3, 4)"));
        let plane = Plane {
            origin: Vec3::new(10.0, 20.0, 0.0),
            x_axis: Vec3::Y,
            y_axis: -Vec3::X,
        };
        let report = execute_viewport_command(
            &mut d,
            &first,
            "BoundingBox CPlane Output=None",
            plane,
            None,
        )
        .unwrap();
        assert_eq!(
            report.message,
            "CPlane bounding box · 3 × 2 × 4 · Min (-20, 8, 0) · Max (-17, 10, 4)"
        );
        assert_eq!(d.graph, before);
    }

    #[test]
    fn clipping_plane_tracks_its_construction_frame_and_undoes_changes() {
        use crate::viewport::clipping;
        use mantis_kernel::Vec3;

        let mut d = doc();
        let solids = run(&mut d, &BTreeSet::new(), "Box 6 4 4");
        let mesh = first(&mut d, &solids);
        let plane = Plane {
            origin: Vec3::new(10.0, 20.0, 30.0),
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let clip = execute_viewport_command(
            &mut d,
            &solids,
            "ClippingPlane 3 4 -2 -5 Offset 2 Flip",
            plane,
            None,
        )
        .unwrap()
        .selection;
        let id = *clip.first().unwrap();
        let frame = first(&mut d, &clip).as_plane().unwrap();
        assert_eq!(frame.origin, Vec3::new(12.0, 18.0, 25.0));
        assert_eq!(frame.normal(), Vec3::X);
        let node = &d.graph.nodes[&id];
        assert_eq!(node.params[clipping::WIDTH], ParamValue::Number(5.0));
        assert_eq!(node.params[clipping::HEIGHT], ParamValue::Number(9.0));
        assert_eq!(node.params[clipping::FLIPPED], ParamValue::Bool(true));
        assert!(clipping::enabled(node));
        run(&mut d, &clip, "DisableClippingPlane");
        assert!(!clipping::enabled(&d.graph.nodes[&id]));
        d.undo_pending().unwrap();
        assert!(clipping::enabled(&d.graph.nodes[&id]));
        d.redo_pending().unwrap();
        run(&mut d, &clip, "EnableClippingPlane");
        assert!(clipping::enabled(&d.graph.nodes[&id]));
        assert_eq!(first(&mut d, &solids), mesh);
    }

    #[test]
    fn volume_centroid_places_a_live_point_when_a_closed_mesh_changes() {
        use mantis_kernel::Vec3;

        let mut d = doc();
        let sources = run(&mut d, &BTreeSet::new(), "Box 2 3 4");
        let source = *sources.first().unwrap();
        let points = run(&mut d, &sources, "VolumeCentroid");
        let point = *points.first().unwrap();
        d.evaluate();
        assert_eq!(
            d.last_eval.outputs[&point][0],
            Value::Vector(Vec3::new(1.0, 1.5, 2.0))
        );
        assert!(d.graph.nodes[&source].preview());
        let slider = d
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (source, 1))
            .unwrap()
            .from
            .0;
        d.apply_ops(vec![GraphOp::SetParam {
            id: slider,
            key: "value".into(),
            value: ParamValue::Number(4.0),
        }])
        .unwrap();
        d.evaluate();
        assert_eq!(
            d.last_eval.outputs[&point][0],
            Value::Vector(Vec3::new(2.0, 1.5, 2.0))
        );
    }

    #[test]
    fn cumulative_volume_centroid_reports_one_point_and_tracks_both_meshes() {
        use mantis_kernel::Vec3;

        let mut d = doc();
        let a = run(&mut d, &BTreeSet::new(), "Box 1 1 1");
        let large = run(&mut d, &BTreeSet::new(), "Box 2 1 1");
        let b = run(&mut d, &large, "Move 3 0 0");
        let sources = a.union(&b).copied().collect();
        let result = execute(&mut d, &sources, "VolumeCentroid Cumulative=Yes").unwrap();
        let points = result.selection;
        assert_eq!(points.len(), 1);
        assert!(result.message.starts_with("Volume centroid · (2.8333"));
        let expected = Vec3::new(17.0 / 6.0, 0.5, 0.5);
        assert!(
            first(&mut d, &points)
                .as_vector()
                .unwrap()
                .distance(expected)
                < 1e-12
        );
        let source = *large.first().unwrap();
        let slider = d
            .graph
            .edges
            .iter()
            .find(|edge| edge.to == (source, 1))
            .unwrap()
            .from
            .0;
        d.apply_ops(vec![GraphOp::SetParam {
            id: slider,
            key: "value".into(),
            value: ParamValue::Number(1.0),
        }])
        .unwrap();
        assert_eq!(
            first(&mut d, &points),
            Value::Vector(Vec3::new(2.0, 0.5, 0.5))
        );
        let individual = execute(&mut d, &sources, "VolumeCentroid Cumulative=No").unwrap();
        assert_eq!(individual.selection.len(), 2);
        assert_eq!(individual.message.lines().count(), 2);
    }

    #[test]
    fn release_from_cage_detaches_inputs_and_keeps_dependents_and_history() {
        let mut d = doc();
        let line = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 2 2");
        let caged = run(&mut d, &line, "CageEdit 8 0 0 1");
        let id = *caged.first().unwrap();
        let moved = run(&mut d, &caged, "Copy 1 0 0");
        let child = *moved.first().unwrap();
        d.evaluate();
        let expected = d.last_eval.outputs[&child][0].clone();
        let before = d.graph.clone();

        assert_eq!(run(&mut d, &caged, "ReleaseFromCage"), caged);
        assert_eq!(d.graph.nodes[&id].type_name, "imported_geometry");
        assert!(!d.graph.edges.iter().any(|edge| edge.to.0 == id));
        assert!(d
            .graph
            .edges
            .iter()
            .any(|edge| edge.from.0 == id && edge.to.0 == child));
        d.evaluate();
        assert_eq!(d.last_eval.outputs[&child][0], expected);
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
        d.redo_pending().unwrap();
        d.evaluate();
        assert_eq!(d.last_eval.outputs[&child][0], expected);
    }

    #[test]
    fn extract_original_captives_copies_undeformed_geometry_and_keeps_cage_history() {
        use crate::viewport::{layers, ViewportPanel};

        let mut d = doc();
        let mut viewport = ViewportPanel::new();
        viewport
            .layer_command(&mut d, &BTreeSet::new(), &["add", "Fixture"])
            .unwrap();
        viewport
            .layer_command(&mut d, &BTreeSet::new(), &["current", "Fixture"])
            .unwrap();
        let layer = viewport.active_layer(&d.graph).unwrap();
        let line = execute_in_layer(&mut d, &BTreeSet::new(), "Line 0 0 0 2 2 2", Some(layer))
            .unwrap()
            .selection;
        let source = *line.first().unwrap();
        let caged = run(&mut d, &line, "CageEdit 8 0 0 1");
        let cage = *caged.first().unwrap();
        let controls = select_cage_links(&d.graph, &caged, true, &[])
            .unwrap()
            .selection;
        let control = BTreeSet::from([*controls.first().unwrap()]);
        d.evaluate();
        let original = d.last_eval.outputs[&source][0].clone();
        let deformed = d.last_eval.outputs[&cage][0].clone();
        assert_ne!(original, deformed);
        let before = d.graph.clone();

        assert!(execute(&mut d, &BTreeSet::new(), "ExtractOriginalCaptives").is_err());
        assert_eq!(d.graph, before);
        let copies = run(&mut d, &control, "ExtractOriginalCaptives");
        assert_eq!(copies.len(), 1);
        let copy = *copies.first().unwrap();
        assert_eq!(d.graph.nodes[&copy].type_name, "imported_geometry");
        assert_eq!(
            layers::membership(&d.graph, &d.graph.nodes[&copy]),
            Some(layer)
        );
        assert_eq!(d.graph.edges, before.edges);
        d.evaluate();
        assert_eq!(d.last_eval.outputs[&copy][0], original);
        assert_eq!(d.last_eval.outputs[&cage][0], deformed);
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
        d.redo_pending().unwrap();
        d.evaluate();
        assert_eq!(d.last_eval.outputs[&copy][0], original);
        assert_eq!(d.last_eval.outputs[&cage][0], deformed);
    }

    #[test]
    fn all_examples_evaluate_on_appropriate_selection() {
        for spec in COMMANDS {
            let mut d = doc();
            let selection = match spec.name {
                "SrfControlPtGrid" | "SrfPtGrid" => {
                    let (u_count, v_count) = if spec.name == "SrfControlPtGrid" {
                        (3, 2)
                    } else {
                        (4, 3)
                    };
                    (0..v_count)
                        .flat_map(|v| (0..u_count).map(move |u| (u, v)))
                        .flat_map(|(u, v)| {
                            run(&mut d, &BTreeSet::new(), &format!("Point {u} {v} 0"))
                        })
                        .collect()
                }
                "EnableClippingPlane" | "DisableClippingPlane" => {
                    run(&mut d, &BTreeSet::new(), "ClippingPlane -5 -5 5 5")
                }
                "SetPt" | "Align" => run(&mut d, &BTreeSet::new(), "Point 2 3 4"),
                "DimCurveLength" => run(&mut d, &BTreeSet::new(), "Line 0 0 0 3 4 0"),
                "Hatch" => run(&mut d, &BTreeSet::new(), "Rectangle 10 8"),
                "RevCloud" => run(&mut d, &BTreeSet::new(), "Circle 5"),
                "SetDotText" => run(&mut d, &BTreeSet::new(), "Dot 0 0 0 Initial note"),
                "SetText" => run(&mut d, &BTreeSet::new(), "Text 2 0 0 0 | Initial text"),
                "SetLeaderText" => run(
                    &mut d,
                    &BTreeSet::new(),
                    "Leader 0 0 0 2 2 0 | Initial note",
                ),
                "CloseCrv" => run(&mut d, &BTreeSet::new(), "Polyline 0 0 0 4 0 0 4 3 0"),
                "Block" => run(&mut d, &BTreeSet::new(), "Box 1 2 3"),
                "Insert" | "ExplodeBlock" | "CreateUniqueBlock" => {
                    let geometry = run(&mut d, &BTreeSet::new(), "Box 1 2 3");
                    run(&mut d, &geometry, "Block 0 0 0 Bracket")
                }
                "ReplaceBlock" => {
                    let geometry = run(&mut d, &BTreeSet::new(), "Box 1 2 3");
                    let bracket = run(&mut d, &geometry, "Block 0 0 0 Bracket");
                    let geometry = run(&mut d, &BTreeSet::new(), "Sphere 2");
                    run(&mut d, &geometry, "Block 0 0 0 Alternate");
                    bracket
                }
                "ReducePolyline" => run(
                    &mut d,
                    &BTreeSet::new(),
                    "Polyline 0 0 0 1 0.02 0 2 0 0 2 2 0",
                ),
                "RemoveKnot" => run(&mut d, &BTreeSet::new(), "Polyline 0 0 0 2 0 0 4 0 0"),
                "RemoveMultiKnot" => {
                    let cubic = run(&mut d, &BTreeSet::new(), "Curve 0 0 0 1 3 0 4 2 0 5 0 0");
                    let inserted = run(&mut d, &cubic, "InsertKnot 0.5");
                    run(&mut d, &inserted, "InsertKnot 0.5")
                }
                "InsertKnot" | "SetControlPoint" => {
                    run(&mut d, &BTreeSet::new(), "Line 0 0 0 4 0 0")
                }
                "Distribute" => ["Point 0 0 0", "Point 1 1 0", "Point 5 2 0"]
                    .into_iter()
                    .flat_map(|command| run(&mut d, &BTreeSet::new(), command))
                    .collect(),
                "BlendCurve" | "CurveContinuity" | "Match" => {
                    let a = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 0 0");
                    let b = run(&mut d, &BTreeSet::new(), "Line 4 1 0 6 1 0");
                    a.union(&b).copied().collect()
                }
                "MeshBooleanUnion" | "MeshBooleanDifference" | "MeshBooleanIntersection" => {
                    let a = run(&mut d, &BTreeSet::new(), "Box 2 2 2");
                    let b = run(&mut d, &BTreeSet::new(), "Box 1 1 1");
                    a.union(&b).copied().collect()
                }
                "MeshBooleanSplit" => {
                    let a = run(&mut d, &BTreeSet::new(), "Box 2 2 2");
                    let b = run(&mut d, &a, "Copy 1 0 0");
                    a.union(&b).copied().collect()
                }
                "ExtractDuplicateMeshFaces" => {
                    let a = run(&mut d, &BTreeSet::new(), "Box 2 2 2");
                    let b = run(&mut d, &BTreeSet::new(), "Box 2 2 2");
                    run(&mut d, &a.union(&b).copied().collect(), "Join")
                }
                "ExtractNonManifoldMeshEdges" => nonmanifold_mesh_fixture(&mut d),
                "MeshTrimPlane"
                | "MeshSplitPlane"
                | "RebuildMeshNormals"
                | "UnifyMeshNormals"
                | "CullDegenerateMeshFaces"
                | "Weld"
                | "Unweld"
                | "Twist"
                | "Taper"
                | "Bend"
                | "Stretch"
                | "CageEdit"
                | "Smooth" => run(&mut d, &BTreeSet::new(), "Box 10 10 10"),
                "ReduceMesh" => run(&mut d, &BTreeSet::new(), "Sphere 5"),
                "Area" | "DimArea" | "DimVolume" | "Volume" | "VolumeCentroid" | "Section"
                | "Contour" | "ExtractWireframe" | "Make2D" => {
                    run(&mut d, &BTreeSet::new(), "Box 1 2 3")
                }
                "Revolve" => run(&mut d, &BTreeSet::new(), "Line 5 0 0 5 0 10"),
                "DupBorder" | "OffsetMesh" => {
                    let profile = run(&mut d, &BTreeSet::new(), "Rectangle 4 3");
                    run(&mut d, &profile, "PlanarSrf")
                }
                "Cap" | "FillMeshHoles" | "FillMeshHole" => {
                    let profile = run(&mut d, &BTreeSet::new(), "Line 3 0 0 3 0 5");
                    run(&mut d, &profile, "Revolve 360")
                }
                "Project" | "Pull" => {
                    let profile = run(&mut d, &BTreeSet::new(), "Rectangle 4 4");
                    let target = run(&mut d, &profile, "PlanarSrf");
                    let source = run(&mut d, &BTreeSet::new(), "Line 1 1 2 3 1 2");
                    target.union(&source).copied().collect()
                }
                "OrientOnSrf" => {
                    let surface = run(&mut d, &BTreeSet::new(), "Box 2 2 2");
                    let source = run(&mut d, &BTreeSet::new(), "Line 0 0 0 0 0 1");
                    surface.union(&source).copied().collect()
                }
                "OrientOnCrv" => {
                    let path = run(&mut d, &BTreeSet::new(), "Arc 4 0 90");
                    let source = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 0 0");
                    path.union(&source).copied().collect()
                }
                "ReleaseFromCage" | "ExtractOriginalCaptives" => {
                    let mesh = run(&mut d, &BTreeSet::new(), "Box 2 2 2");
                    run(&mut d, &mesh, "CageEdit 8 0 0 1")
                }
                "Flow" => {
                    let base = run(&mut d, &BTreeSet::new(), "Line 0 0 0 4 0 0");
                    let target = run(
                        &mut d,
                        &BTreeSet::new(),
                        "Arc3Pt 0 0 0 2.828427 1.171573 0 4 4 0",
                    );
                    let mesh = run(&mut d, &BTreeSet::new(), "Box 4 1 0.5");
                    base.into_iter().chain(target).chain(mesh).collect()
                }
                "ArrayCrv" => {
                    let path = run(&mut d, &BTreeSet::new(), "Line 0 0 0 6 0 0");
                    let point = run(&mut d, &BTreeSet::new(), "Point 0 1 0");
                    path.union(&point).copied().collect()
                }
                "ArrayPolar" => {
                    let circle = run(&mut d, &BTreeSet::new(), "Circle 2");
                    run(&mut d, &circle, "Move 5 0 0")
                }
                "Intersect" | "Split" | "Trim" => {
                    let a = run(&mut d, &BTreeSet::new(), "Line 0 0 0 4 0 0");
                    let b = run(&mut d, &BTreeSet::new(), "Line 2 -1 0 2 1 0");
                    a.union(&b).copied().collect()
                }
                "CurveBoolean" => {
                    let a = run(&mut d, &BTreeSet::new(), "Rectangle 4 4");
                    let b = run(&mut d, &BTreeSet::new(), "Circle 2 3 3 0");
                    a.union(&b).copied().collect()
                }
                "Join" | "JoinCopy" => {
                    let a = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 0 0");
                    let b = run(&mut d, &BTreeSet::new(), "Line 2 0 0 2 3 0");
                    a.union(&b).copied().collect()
                }
                "SplitDisjointMesh" => {
                    let a = run(&mut d, &BTreeSet::new(), "Box 1 1 1");
                    let b = run(&mut d, &a, "Copy 3 0 0");
                    run(&mut d, &a.union(&b).copied().collect(), "Join")
                }
                "Fillet" | "Chamfer" => {
                    let a = run(&mut d, &BTreeSet::new(), "Line 5 0 0 0 0 0");
                    let b = run(&mut d, &BTreeSet::new(), "Line 0 5 0 0 0 0");
                    a.union(&b).copied().collect()
                }
                "FilletCorners" => run(&mut d, &BTreeSet::new(), "Rectangle 4 3"),
                "Extend" => run(&mut d, &BTreeSet::new(), "Line 0 0 0 4 0 0"),
                "Explode" => run(&mut d, &BTreeSet::new(), "Rectangle 2 3"),
                "Loft" => {
                    let a = run(&mut d, &BTreeSet::new(), "Circle 2");
                    let b = run(&mut d, &a, "Copy 0 0 5");
                    a.union(&b).copied().collect()
                }
                "EdgeSrf" => {
                    let profile = run(&mut d, &BTreeSet::new(), "Rectangle 4 3");
                    run(&mut d, &profile, "Explode")
                }
                "Sweep1" => {
                    let rail = run(&mut d, &BTreeSet::new(), "Line 0 0 0 0 0 5");
                    let section = run(&mut d, &BTreeSet::new(), "Line 0 0 0 3 0 0");
                    rail.union(&section).copied().collect()
                }
                "Sweep2" => {
                    let a = run(&mut d, &BTreeSet::new(), "Line 0 0 0 0 5 0");
                    let b = run(&mut d, &BTreeSet::new(), "Line 3 0 0 4 5 0");
                    let section = run(&mut d, &BTreeSet::new(), "Line 0 0 0 3 0 0");
                    a.iter().chain(&b).chain(&section).copied().collect()
                }
                _ => run(&mut d, &BTreeSet::new(), "Circle 2"),
            };
            execute(&mut d, &selection, spec.example)
                .unwrap_or_else(|e| panic!("{}: {e}", spec.name));
            d.evaluate();
            assert!(d.last_eval.errors.is_empty(), "{}", spec.name);
        }
    }
    #[test]
    fn history_view_rejects_commands() {
        let mut d = doc();
        run(&mut d, &BTreeSet::new(), "Circle 2");
        d.commit("circle", 1).unwrap();
        d.set_view(Some(0)).unwrap();
        let graph = d.graph.clone();
        assert!(execute(&mut d, &BTreeSet::new(), "Sphere 3").is_err());
        assert_eq!(d.graph, graph);
        assert!(d.pending.is_empty());
    }

    #[test]
    fn curve_quality_commands_keep_sources_and_replay_with_undo() {
        let mut d = doc();
        let circle = run(&mut d, &BTreeSet::new(), "Circle 5");
        let before = d.graph.clone();
        let comb = run(&mut d, &circle, "CurvatureComb 16 2");
        d.evaluate();
        let outputs = &d.last_eval.outputs[comb.first().unwrap()];
        let Value::List(teeth) = &outputs[0] else {
            panic!("comb curves")
        };
        assert_eq!(teeth.len(), 16);
        let Value::List(curvatures) = &outputs[1] else {
            panic!("curvature samples")
        };
        assert!(curvatures
            .iter()
            .all(|v| (v.as_number().unwrap() - 0.2).abs() < 1e-9));
        assert!(d.graph.nodes[circle.first().unwrap()].preview());
        d.undo_pending().unwrap();
        assert_eq!(d.graph, before);
        d.redo_pending().unwrap();

        let a = run(&mut d, &BTreeSet::new(), "Line 0 0 0 2 0 0");
        let b = run(&mut d, &BTreeSet::new(), "Line 4 1 0 6 1 0");
        let pair = a.union(&b).copied().collect();
        let blend_ids = run(&mut d, &pair, "BlendCurve 1");
        let blend = first(&mut d, &blend_ids).as_curve().unwrap();
        assert!(blend.point_at(0.0).distance(Vec3::new(2.0, 0.0, 0.0)) < 1e-9);
        assert!(blend.point_at(1.0).distance(Vec3::new(4.0, 1.0, 0.0)) < 1e-9);
        assert!(blend.tangent_at(0.0).distance(Vec3::X) < 1e-3);
        assert!(blend.tangent_at(1.0).distance(Vec3::X) < 1e-3);
        assert!(d.graph.nodes[a.first().unwrap()].preview());
        assert!(d.graph.nodes[b.first().unwrap()].preview());

        let report = run(&mut d, &pair, "CurveContinuity 0.001 0.5 0.001");
        d.evaluate();
        let values = &d.last_eval.outputs[report.first().unwrap()];
        assert!((values[0].as_number().unwrap() - 5.0_f64.sqrt()).abs() < 1e-9);
        assert_eq!(values[3].as_bool(), Some(false));
        assert_eq!(values[4].as_bool(), Some(false));
        assert_eq!(values[5].as_bool(), Some(false));
        let graph = d.graph.clone();
        let expected = d.last_eval.outputs.clone();
        d.commit("curve quality and blend", 1).unwrap();
        d.chain.validate().unwrap();
        let replay = d.chain.replay(None).unwrap();
        assert_eq!(replay, graph);
        let result = Evaluator::new().evaluate(&replay, &d.registry);
        assert!(result.errors.is_empty());
        assert_eq!(result.outputs, expected);
    }

    #[test]
    fn curve_quality_rejects_bad_parameters_and_selection_atomically() {
        let mut d = doc();
        let circle = run(&mut d, &BTreeSet::new(), "Circle 5");
        let before = d.graph.clone();
        let pending = d.pending.clone();
        for input in [
            "CurvatureComb 1",
            "CurvatureComb 2049",
            "CurvatureComb 3.5",
            "CurvatureComb 32 -1",
            "CurveContinuity",
            "CurveContinuity 0.1",
            "CurveContinuity -1 1 1",
            "CurveContinuity 1 181 1",
            "BlendCurve",
            "BlendCurve 0",
            "BlendCurve 11",
        ] {
            assert!(execute(&mut d, &circle, input).is_err(), "{input}");
            assert_eq!(d.graph, before);
            assert_eq!(d.pending, pending);
        }
        let box_ids = run(&mut d, &BTreeSet::new(), "Box 1 2 3");
        let before = d.graph.clone();
        assert!(execute(&mut d, &box_ids, "CurvatureComb").is_err());
        assert_eq!(d.graph, before);
    }

    #[test]
    fn obj_export_rebases_faces_and_honors_preview() {
        let mut d = doc();
        assert!(visible_mesh_obj(&mut d, &crate::viewport::ObjectVisibility::default()).is_err());
        let box_ids = run(&mut d, &BTreeSet::new(), "Box 1 2 3");
        let _copy = run(&mut d, &box_ids, "Copy 10 0 0");
        let obj = visible_mesh_obj(&mut d, &crate::viewport::ObjectVisibility::default()).unwrap();
        assert_eq!(obj.lines().filter(|l| l.starts_with("v ")).count(), 48);
        assert_eq!(obj.lines().filter(|l| l.starts_with("f ")).count(), 24);
        let last_face = obj.lines().rfind(|l| l.starts_with("f ")).unwrap();
        assert!(last_face.split_whitespace().skip(1).all(|index| index
            .split('/')
            .next()
            .unwrap()
            .parse::<u32>()
            .unwrap()
            > 24));
        d.set_param(
            *box_ids.first().unwrap(),
            "__preview",
            ParamValue::Bool(false),
        )
        .unwrap();
        assert_eq!(
            visible_mesh_obj(&mut d, &crate::viewport::ObjectVisibility::default())
                .unwrap()
                .lines()
                .filter(|l| l.starts_with("v "))
                .count(),
            24
        );
    }
}
