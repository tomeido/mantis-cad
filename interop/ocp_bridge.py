"""Optional exact OpenCascade B-rep modeling and STEP/IGES exchange (without VTK)."""

import base64
from collections import Counter
import io
from itertools import combinations, pairwise
import math
from pathlib import Path
import tempfile

from OCP.Approx import Approx_IsoParametric
from OCP.BRep import BRep_Builder, BRep_Tool
from OCP.BRepAdaptor import BRepAdaptor_Curve, BRepAdaptor_Curve2d, BRepAdaptor_Surface
from OCP.BRepAlgoAPI import (BRepAlgoAPI_Common, BRepAlgoAPI_Cut, BRepAlgoAPI_Fuse, BRepAlgoAPI_Section,
                            BRepAlgoAPI_Splitter)
from OCP.BRepBuilderAPI import (BRepBuilderAPI_FindPlane, BRepBuilderAPI_GTransform,
                               BRepBuilderAPI_MakeEdge, BRepBuilderAPI_MakeFace,
                               BRepBuilderAPI_MakePolygon, BRepBuilderAPI_MakeSolid,
                               BRepBuilderAPI_MakeVertex, BRepBuilderAPI_MakeWire, BRepBuilderAPI_NurbsConvert,
                               BRepBuilderAPI_RightCorner, BRepBuilderAPI_RoundCorner,
                               BRepBuilderAPI_Sewing, BRepBuilderAPI_Transform,
                               BRepBuilderAPI_Transformed)
from OCP.BRepCheck import BRepCheck_Analyzer
from OCP.BRepExtrema import BRepExtrema_DistShapeShape
from OCP.BRepFilletAPI import BRepFilletAPI_MakeChamfer, BRepFilletAPI_MakeFillet
from OCP.BRepGProp import BRepGProp
from OCP.BRepLib import BRepLib
from OCP.BRepMesh import BRepMesh_IncrementalMesh
from OCP.BRepOffset import BRepOffset_Skin
from OCP.BRepOffsetAPI import (BRepOffsetAPI_MakeOffsetShape, BRepOffsetAPI_MakePipeShell,
                               BRepOffsetAPI_MakeThickSolid, BRepOffsetAPI_NormalProjection,
                               BRepOffsetAPI_ThruSections)
from OCP.BRepPrimAPI import (BRepPrimAPI_MakeBox, BRepPrimAPI_MakeCone, BRepPrimAPI_MakeCylinder,
                            BRepPrimAPI_MakeHalfSpace, BRepPrimAPI_MakePrism,
                            BRepPrimAPI_MakeRevol, BRepPrimAPI_MakeSphere, BRepPrimAPI_MakeTorus)
from OCP.BRepProj import BRepProj_Projection
from OCP.BRepTools import BRepTools, BRepTools_ReShape, BRepTools_WireExplorer
from OCP.BRepBndLib import BRepBndLib
from OCP.Bnd import Bnd_Box
from OCP.GProp import GProp_GProps
from OCP.Geom import Geom_BezierSurface, Geom_BSplineCurve, Geom_BSplineSurface, Geom_TrimmedCurve
from OCP.GeomAPI import GeomAPI_PointsToBSplineSurface, GeomAPI_ProjectPointOnCurve
from OCP.GeomAbs import (GeomAbs_Arc, GeomAbs_BSplineCurve, GeomAbs_BSplineSurface, GeomAbs_C0, GeomAbs_C1,
                         GeomAbs_Circle, GeomAbs_Cone, GeomAbs_Cylinder, GeomAbs_Intersection,
                         GeomAbs_Line, GeomAbs_OffsetCurve, GeomAbs_Plane,
                         GeomAbs_Sphere, GeomAbs_SurfaceOfExtrusion, GeomAbs_Torus)
from OCP.GeomConvert import (GeomConvert, GeomConvert_ApproxCurve, GeomConvert_ApproxSurface,
                             GeomConvert_CompCurveToBSplineCurve)
from OCP.GeomFill import GeomFill_BSplineCurves, GeomFill_StretchStyle
from OCP.HLRAlgo import HLRAlgo_Projector
from OCP.HLRBRep import HLRBRep_Algo, HLRBRep_HLRToShape
from OCP.IFSelect import IFSelect_RetDone
from OCP.IntCurvesFace import IntCurvesFace_ShapeIntersector
from OCP.Interface import Interface_Static
from OCP.Precision import Precision
from OCP.ShapeAnalysis import ShapeAnalysis_FreeBounds
from OCP.STEPControl import STEPControl_AsIs, STEPControl_Reader, STEPControl_Writer
from OCP.Standard import Standard_ConstructionError, Standard_DomainError
from OCP.TColgp import TColgp_Array1OfPnt, TColgp_Array2OfPnt
from OCP.TColStd import TColStd_Array1OfInteger, TColStd_Array1OfReal, TColStd_Array2OfReal
from OCP.TopAbs import (TopAbs_COMPOUND, TopAbs_EDGE, TopAbs_FACE, TopAbs_REVERSED,
                        TopAbs_SHELL, TopAbs_SOLID, TopAbs_VERTEX, TopAbs_WIRE)
from OCP.TopExp import TopExp, TopExp_Explorer
from OCP.TopLoc import TopLoc_Location
from OCP.TopoDS import TopoDS, TopoDS_Compound, TopoDS_Face, TopoDS_Iterator, TopoDS_Shape, TopoDS_Shell
from OCP.TopTools import (TopTools_FormatVersion_VERSION_3, TopTools_HSequenceOfShape,
                          TopTools_IndexedMapOfShape, TopTools_ListOfShape)
from OCP.gp import (gp_Ax1, gp_Ax2, gp_Ax3, gp_Circ, gp_Dir, gp_GTrsf, gp_Lin, gp_Mat,
                    gp_Pln, gp_Pnt, gp_Trsf, gp_Vec, gp_XYZ)

from common import (BridgeError, MAX_OBJECTS, MAX_TRIANGLES, MAX_VERTICES, atomic_export,
                    decode_base64, mesh_data, number, point, read_file, records,
                    strict_json, vector, xyz)

ZERO = {"x": 0, "y": 0, "z": 0}
Z = {"x": 0, "y": 0, "z": 1}


def explore(shape, kind):
    explorer = TopExp_Explorer(shape, kind)
    while explorer.More():
        yield explorer.Current()
        explorer.Next()


def valid(shape):
    if shape.IsNull() or not BRepCheck_Analyzer(shape).IsValid():
        raise BridgeError("OpenCascade produced or received an invalid B-rep")
    return shape


def decode_shape(source):
    data = decode_base64(source)
    if not data.lstrip().startswith((b"DBRep_DrawableShape", b"CASCADE Topology")):
        raise BridgeError("Source is not an OpenCascade BREP document")
    shape = TopoDS_Shape()
    BRepTools.Read_s(shape, io.BytesIO(data), BRep_Builder())
    return valid(shape)


def encode_shape(shape):
    output = io.BytesIO()
    BRepTools.Write_s(shape, output, False, False, TopTools_FormatVersion_VERSION_3)
    return base64.b64encode(output.getvalue()).decode("ascii")


def compound(shapes):
    result = TopoDS_Compound()
    builder = BRep_Builder()
    builder.MakeCompound(result)
    for shape in shapes:
        builder.Add(result, shape)
    return result


def sew_shapes(shapes, tolerance):
    sewing = BRepBuilderAPI_Sewing(tolerance)
    for shape in shapes:
        sewing.Add(shape)
    sewing.Perform()
    return sewing


def solid_from_shell(shell):
    solid = BRepBuilderAPI_MakeSolid(TopoDS.Shell_s(shell)).Solid()
    if not BRepLib.OrientClosedSolid_s(solid):
        raise BridgeError("The surface shell cannot form a closed solid")
    return valid(solid)


def sew_faces(faces, require_solid):
    sewing = sew_shapes(faces, 1e-7)
    shape = sewing.SewedShape()
    if require_solid:
        if shape.ShapeType() == TopAbs_FACE:
            shell = TopoDS_Shell()
            builder = BRep_Builder()
            builder.MakeShell(shell)
            builder.Add(shell, shape)
            shell.Closed(BRep_Tool.IsClosed_s(shell))
            shape = shell
        solids = [solid_from_shell(shell) for shell in explore(shape, TopAbs_SHELL)]
        if not solids:
            raise BridgeError("No closed shell could be constructed from the input")
        shape = solids[0] if len(solids) == 1 else compound(solids)
    return valid(shape)


def mesh_to_shape(mesh):
    positions, indices = mesh_data(mesh)
    if not indices or len(indices) > 20000:
        raise BridgeError("B-rep conversion needs a closed mesh with 1–20000 triangles")
    # Rendering meshes often split identical positions to keep sharp normals.
    # Weld exact duplicates for the topology check without moving any vertex.
    lookup, welded = {}, []
    for p in positions:
        key = xyz(p)
        if key not in lookup:
            lookup[key] = len(lookup)
        welded.append(lookup[key])
    topology = [[welded[index] for index in tri] for tri in indices]
    edges = Counter(tuple(sorted((a, b))) for tri in topology for a, b in zip(tri, tri[1:] + tri[:1]))
    if any(count != 2 for count in edges.values()):
        raise BridgeError("Mesh must be closed and manifold before conversion to a solid B-rep")
    faces = []
    for tri in indices:
        polygon = BRepBuilderAPI_MakePolygon()
        for index in tri:
            polygon.Add(gp_Pnt(*xyz(positions[index])))
        polygon.Close()
        if not polygon.IsDone():
            raise BridgeError("Mesh contains an invalid triangle")
        builder = BRepBuilderAPI_MakeFace(polygon.Wire(), True)
        if not builder.IsDone():
            raise BridgeError("Mesh triangle could not become a planar B-rep face")
        faces.append(builder.Face())
    return sew_faces(faces, True)


def spline_knots(values):
    unique, counts = [], []
    for knot in values:
        if unique and knot == unique[-1]:
            counts[-1] += 1
        else:
            unique.append(knot)
            counts.append(1)
    knots = TColStd_Array1OfReal(1, len(unique))
    multiplicities = TColStd_Array1OfInteger(1, len(unique))
    for i, (knot, count) in enumerate(zip(unique, counts), 1):
        knots.SetValue(i, knot)
        multiplicities.SetValue(i, count)
    return knots, multiplicities


def rhino_edge(edge):
    import rhino_bridge
    if edge.IsLinear():
        a, b = edge.PointAtStart, edge.PointAtEnd
        return BRepBuilderAPI_MakeEdge(gp_Pnt(a.X, a.Y, a.Z), gp_Pnt(b.X, b.Y, b.Z)).Edge()
    data = rhino_bridge.curve_from_rhino(edge)
    if "Nurbs" not in data:
        raise BridgeError("This planar B-rep edge cannot be converted exactly")
    return BRepBuilderAPI_MakeEdge(nurbs_from_curve_data(data["Nurbs"])).Edge()


def nurbs_from_curve_data(curve):
    n = len(curve["control_points"])
    poles, weights = TColgp_Array1OfPnt(1, n), TColStd_Array1OfReal(1, n)
    for i, (p, w) in enumerate(zip(curve["control_points"], curve["weights"]), 1):
        poles.SetValue(i, gp_Pnt(*xyz(p)))
        weights.SetValue(i, w)
    knots, multiplicities = spline_knots(curve["knots"])
    return Geom_BSplineCurve(poles, weights, knots, multiplicities, curve["degree"], False)


def natural_rhino_face(face):
    if not face.DuplicateFace(False).IsSurface:
        raise BridgeError("Exact conversion of trimmed curved Rhino faces requires STEP input")
    surface = face.ToNurbsSurface()
    if surface is None:
        raise BridgeError("Rhino could not provide an exact NURBS surface")
    nu, nv = surface.Points.CountU, surface.Points.CountV
    if nu * nv > MAX_VERTICES:
        raise BridgeError("Rhino NURBS surface exceeds the control-point limit")
    poles = TColgp_Array2OfPnt(1, nu, 1, nv)
    weights = TColStd_Array2OfReal(1, nu, 1, nv)
    for u in range(nu):
        for v in range(nv):
            pole = surface.Points.GetControlPoint(u, v)
            poles.SetValue(u + 1, v + 1, gp_Pnt(pole.X / pole.W, pole.Y / pole.W, pole.Z / pole.W))
            weights.SetValue(u + 1, v + 1, pole.W)
    # OpenNURBS omits the superfluous end knots in each direction.
    u_values, v_values = list(surface.KnotsU), list(surface.KnotsV)
    uk, um = spline_knots([u_values[0], *u_values, u_values[-1]])
    vk, vm = spline_knots([v_values[0], *v_values, v_values[-1]])
    geometry = Geom_BSplineSurface(poles, weights, uk, vk, um, vm,
                                   surface.OrderU - 1, surface.OrderV - 1, False, False)
    builder = BRepBuilderAPI_MakeFace(geometry, 1e-7)
    if not builder.IsDone():
        raise BridgeError("The natural boundaries of the Rhino NURBS surface could not be reconstructed")
    return valid(builder.Face())


def rhino_brep(brep):
    """Reconstruct planar trims and naturally bounded curved faces."""
    import rhino3dm
    faces = []
    if len(brep.Faces) > 20000:
        raise BridgeError("B-rep exceeds the face-conversion limit")
    for face in brep.Faces:
        if not face.IsPlanar(1e-7):
            result = natural_rhino_face(face)
            if face.OrientationIsReversed:
                result.Reverse()
            faces.append(result)
            continue
        outer, inner = None, []
        for loop in face.Loops:
            wire = BRepBuilderAPI_MakeWire()
            for trim in loop.Trims:
                if trim.EdgeIndex < 0:
                    continue
                edge = rhino_edge(brep.Edges[trim.EdgeIndex])
                if trim.IsReversed:
                    edge.Reverse()
                wire.Add(edge)
            if not wire.IsDone():
                raise BridgeError("Trimmed planar boundary could not be assembled exactly")
            if loop.LoopType == rhino3dm.BrepLoopType.Outer:
                outer = wire.Wire()
            elif loop.LoopType == rhino3dm.BrepLoopType.Inner:
                inner.append(wire.Wire())
            else:
                raise BridgeError("Unsupported singular or slit loop in planar B-rep")
        if outer is None:
            raise BridgeError("Planar B-rep face has no outer boundary")
        builder = BRepBuilderAPI_MakeFace(outer, True)
        for hole in inner:
            builder.Add(hole)
        if not builder.IsDone():
            raise BridgeError("Planar face could not be reconstructed")
        result = builder.Face()
        if face.OrientationIsReversed:
            result.Reverse()
        faces.append(result)
    return sew_faces(faces, bool(brep.IsSolid))


def _shape_from_record(record, warnings):
    source = record.get("source") or {}
    if source.get("format") == "ocp-brep":
        return decode_shape(source["data"])
    if source.get("format") == "rhino3dm":
        import rhino3dm
        from common import fingerprint
        saved = strict_json(source["data"])
        if saved.get("geometry_hash") == fingerprint(record["geometry"]):
            import rhino_bridge
            preserved_document, preserved_object = rhino_bridge.decode_preserved(saved)
            geometry = preserved_object.Geometry
            if isinstance(geometry, rhino3dm.Extrusion):
                geometry = geometry.ToBrep()
            elif isinstance(geometry, rhino3dm.Surface):
                geometry = rhino3dm.Brep.CreateFromSurface(geometry)
            if isinstance(geometry, rhino3dm.Brep):
                return rhino_brep(geometry)
    if record["geometry"].get("kind") == "mesh":
        warnings.append(f"{record.get('name') or '(unnamed)'}: converted the closed triangle mesh into a faceted B-rep; smooth analytic surfaces were not reconstructed")
        return mesh_to_shape(record["geometry"]["mesh"])
    raise BridgeError("This operation needs preserved B-rep geometry or a closed triangle mesh")


def shape_from_record(record, warnings, document=None):
    shape = _shape_from_record(record, warnings)
    if (record.get("source") or {}).get("format") == "ocp-brep":
        return shape  # Stored OpenCascade payloads always use millimeters.
    import rhino_bridge
    factor = rhino_bridge.unit_scale_to_mm(document, warnings)
    if factor != 1:
        transform = gp_Trsf()
        transform.SetScale(gp_Pnt(0, 0, 0), factor)
        shape = valid(BRepBuilderAPI_Transform(shape, transform, True).Shape())
        warnings.append(f"{record.get('name') or '(unnamed)'}: source coordinates scaled by {factor:g} to millimeters")
    return shape


def rhino_analytic_caps(faces, surfaces, side, axis, ends, solid):
    capped = set()
    for index, surface in enumerate(surfaces):
        if index == side:
            continue
        if surface.GetType() != GeomAbs_Plane:
            return None
        plane = surface.Plane()
        if not plane.Axis().Direction().IsParallel(axis, 1e-8):
            return None
        distances = [plane.Distance(position) for position, _ in ends]
        end = min(range(len(ends)), key=distances.__getitem__)
        radius = ends[end][1]
        if (distances[end] > Precision.Confusion_s() or radius <= Precision.Confusion_s() or
                not math.isclose(surface_area(faces[index]), math.pi * radius**2, rel_tol=1e-8)):
            return None
        capped.add(end)
    closed = all(index in capped or radius <= Precision.Confusion_s() for index, (_, radius) in enumerate(ends))
    if len(capped) != len(faces) - 1 or solid != closed:
        return None
    return 0 in capped, 1 in capped


def rhino_rectangular_solid(shape, faces):
    import rhino3dm as rhino

    edges = unique_edges(shape)
    if len(edges) != 12 or any(BRepAdaptor_Curve(edge).GetType() != GeomAbs_Line for edge in edges):
        return None
    if any(len(unique_edges(face)) != 4 or len(list(explore(face, TopAbs_WIRE))) != 1 for face in faces):
        return None
    vertices = TopTools_IndexedMapOfShape()
    TopExp.MapShapes_s(shape, TopAbs_VERTEX, vertices)
    if vertices.Extent() != 8:
        return None
    origin_vertex = vertices.FindKey(1)
    origin = BRep_Tool.Pnt_s(TopoDS.Vertex_s(origin_vertex))
    directions = []
    for edge in edges:
        first, last = TopExp.FirstVertex_s(edge), TopExp.LastVertex_s(edge)
        if first.IsSame(origin_vertex):
            directions.append(gp_Vec(origin, BRep_Tool.Pnt_s(last)))
        elif last.IsSame(origin_vertex):
            directions.append(gp_Vec(origin, BRep_Tool.Pnt_s(first)))
    if len(directions) != 3 or min(vector.Magnitude() for vector in directions) <= Precision.Confusion_s():
        return None
    if directions[0].Crossed(directions[1]).Dot(directions[2]) < 0:
        directions[1], directions[2] = directions[2], directions[1]
    sizes = tuple(vector.Magnitude() for vector in directions)
    axes = [vector.Normalized() for vector in directions]
    if any(abs(a.Dot(b)) > 1e-8 for a, b in combinations(axes, 2)):
        return None

    corners = set()
    for index in range(1, vertices.Extent() + 1):
        point = BRep_Tool.Pnt_s(TopoDS.Vertex_s(vertices.FindKey(index)))
        delta = gp_Vec(origin, point)
        coordinates = [delta.Dot(axis) / size for axis, size in zip(axes, sizes)]
        corner = tuple(round(value) for value in coordinates)
        if any(bit not in (0, 1) or abs(value - bit) > 1e-8 for value, bit in zip(coordinates, corner)):
            return None
        corners.add(corner)
    if len(corners) != 8:
        return None
    box = rhino.Brep.CreateFromBoundingBox(rhino.BoundingBox(rhino.Point3d(0, 0, 0), rhino.Point3d(*sizes)))
    x_axis, y_axis = [rhino.Vector3d(axis.X(), axis.Y(), axis.Z()) for axis in axes[:2]]
    placement = rhino.Plane(rhino.Point3d(origin.X(), origin.Y(), origin.Z()), x_axis, y_axis)
    transform = rhino.Transform.PlaneToPlane(rhino.Plane.WorldXY(), placement)
    return box if box.Transform(transform) else None


def rectangular_uv_bounds(face):
    wires = list(explore(face, TopAbs_WIRE))
    edges = unique_edges(face)
    if len(wires) != 1 or len(edges) != 4:
        return None
    bounds = BRepTools.UVBounds_s(face)
    u0, u1, v0, v1 = bounds
    du, dv = u1 - u0, v1 - v0
    if not all(map(math.isfinite, bounds)) or du <= 0 or dv <= 0:
        return None
    sides = set()
    for edge in edges:
        trim = BRepAdaptor_Curve2d(edge, face)
        if trim.GetType() != GeomAbs_Line:
            return None
        corners = []
        for parameter in (trim.FirstParameter(), trim.LastParameter()):
            uv = trim.Value(parameter)
            coordinates = ((uv.X() - u0) / du, (uv.Y() - v0) / dv)
            if not all(map(math.isfinite, coordinates)):
                return None
            corner = tuple(round(value) for value in coordinates)
            if any(bit not in (0, 1) or abs(value - bit) > 1e-8 for value, bit in zip(coordinates, corner)):
                return None
            corners.append(corner)
        if sum(a != b for a, b in zip(*corners)) != 1:
            return None
        sides.add(frozenset(corners))
    return bounds if len(sides) == 4 else None


def rectangular_nurbs_surface(face):
    surface = BRep_Tool.Surface_s(face)
    if not isinstance(surface, Geom_BSplineSurface) or surface.IsUPeriodic() or surface.IsVPeriodic():
        return None
    bounds = rectangular_uv_bounds(face)
    if bounds is None:
        return None
    surface = surface.Copy()
    surface.Segment(*bounds)
    return surface


def rhino_native_nurbs_face(face):
    import rhino3dm as rhino

    source = rectangular_nurbs_surface(face)
    if source is None:
        return None
    nu, nv = source.NbUPoles(), source.NbVPoles()
    if nu * nv > MAX_VERTICES:
        return None
    rational = source.IsURational() or source.IsVRational()
    surface = rhino.NurbsSurface.Create(3, rational, source.UDegree() + 1, source.VDegree() + 1, nu, nv)
    if surface is None:
        return None
    for u in range(1, nu + 1):
        for v in range(1, nv + 1):
            pole, weight = source.Pole(u, v), source.Weight(u, v)
            surface.Points[u - 1, v - 1] = rhino.Point4d(pole.X() * weight, pole.Y() * weight,
                                                        pole.Z() * weight, weight)
    # Rhino omits the first and last redundant knots on each axis.
    for knots, values in ((surface.KnotsU, source.UKnotSequence()), (surface.KnotsV, source.VKnotSequence())):
        for index, value in enumerate(list(values)[1:-1]):
            knots[index] = value
    result = rhino.Brep.CreateFromSurface(surface) if surface.IsValid else None
    if result is not None and face.Orientation() == TopAbs_REVERSED:
        result.Flip()
    return result


def rhino_trimmed_planar_face(face, plane):
    import rhino3dm as rhino
    from rhino_bridge import curve_to_rhino

    outer = BRepTools.OuterWire_s(face)
    if outer.IsNull():
        return None
    wires = [outer, *(wire for wire in explore(face, TopAbs_WIRE) if not wire.IsSame(outer))]
    tolerance = Precision.Confusion_s()
    curves = []
    for wire in wires:
        parts = border_curve_parts(wire, True, [])
        if len(parts) != 1:
            return None
        boundary = parts[0]
        if "PolyCurve" in boundary and all("Line" in part for part in boundary["PolyCurve"]["segments"]):
            points = [part["Line"]["a"] for part in boundary["PolyCurve"]["segments"]]
            boundary = {"Polyline": {"points": points, "closed": True}}
        curve = curve_to_rhino(boundary)
        if not curve.IsClosed:
            return None
        start = curve.PointAtStart
        gap = start.DistanceTo(curve.PointAtEnd)
        if gap > tolerance or (gap > 0 and not curve.SetEndPoint(start)):
            return None
        curves.append(curve)

    if len(curves) == 1:
        result = rhino.Brep.CreateTrimmedPlane(plane, curves[0])
    else:
        # The Rhino extrusion cap builder can create planar faces with inner loops.
        xy = rhino.Plane.WorldXY()
        to_xy = rhino.Transform.PlaneToPlane(plane, xy)
        for curve in curves:
            if not curve.Transform(to_xy):
                return None
            bounds = curve.GetBoundingBox()
            if max(abs(bounds.Min.Z), abs(bounds.Max.Z)) > tolerance:
                return None
        extrusion = rhino.Extrusion.CreateWithPlane(curves[0], xy, 1, True)
        if extrusion is None or not all(extrusion.AddInnerProfile(curve) for curve in curves[1:]):
            return None
        brep = extrusion.ToBrep(True)
        if brep is None or not brep.IsValid or not brep.IsSolid:
            return None
        bottom = []
        for cap in brep.Faces:
            if cap.IsPlanar() and len(cap.Loops) == len(curves):
                patch = cap.DuplicateFace(False)
                bounds = patch.GetBoundingBox()
                if patch.IsValid and max(abs(bounds.Min.Z), abs(bounds.Max.Z)) <= tolerance:
                    bottom.append(patch)
        if len(bottom) != 1:
            return None
        result = bottom[0]
        if not result.Transform(rhino.Transform.PlaneToPlane(xy, plane)):
            return None
    if result is not None and result.Faces[0].OrientationIsReversed != (face.Orientation() == TopAbs_REVERSED):
        result.Flip()
    return result


def rhino_editable_brep(shape):
    """Export faces whose geometry and boundaries can be represented exactly in Rhino."""
    import rhino3dm as rhino

    def position(point):
        return rhino.Point3d(point.X(), point.Y(), point.Z())

    def direction(vector):
        return rhino.Vector3d(vector.X(), vector.Y(), vector.Z())

    def revolve(profile, center, axis, caps):
        line = rhino.Line(position(center), position(center.Translated(gp_Vec(axis))))
        surface = rhino.RevSurface.Create(profile, line, 0, math.tau)
        return rhino.Brep.CreateFromRevSurface(surface, *caps) if surface is not None else None

    parts = list(shape_parts(shape))
    if len(parts) != 1 or parts[0].ShapeType() not in (TopAbs_FACE, TopAbs_SHELL, TopAbs_SOLID):
        return None
    faces = [TopoDS.Face_s(face) for face in explore(shape, TopAbs_FACE)]
    if not 1 <= len(faces) <= 6:
        return None
    surfaces = [BRepAdaptor_Surface(face) for face in faces]
    kinds = [surface.GetType() for surface in surfaces]
    solid = parts[0].ShapeType() == TopAbs_SOLID
    if parts[0].ShapeType() == TopAbs_FACE and kinds == [GeomAbs_Plane]:
        axes = surfaces[0].Plane().Position()
        plane = rhino.Plane(position(axes.Location()), direction(axes.XDirection()), direction(axes.YDirection()))
        return rhino_trimmed_planar_face(faces[0], plane)
    if parts[0].ShapeType() == TopAbs_FACE and kinds == [GeomAbs_BSplineSurface]:
        return rhino_native_nurbs_face(faces[0])
    if solid and kinds == [GeomAbs_Plane] * 6:
        return rhino_rectangular_solid(shape, faces)
    if len(faces) > 3:
        return None
    if solid and kinds == [GeomAbs_Sphere]:
        sphere = surfaces[0].Sphere()
        if math.isclose(surface_area(shape), 4 * math.pi * sphere.Radius() ** 2, rel_tol=1e-8):
            return rhino.Sphere(position(sphere.Location()), sphere.Radius()).ToBrep()
        return None
    if solid and kinds == [GeomAbs_Torus]:
        torus = surfaces[0].Torus()
        if not math.isclose(surface_area(shape), 4 * math.pi**2 * torus.MajorRadius() * torus.MinorRadius(), rel_tol=1e-8):
            return None
        center, axis = torus.Location(), torus.Axis().Direction()
        radial = torus.Position().XDirection()
        profile_center = center.Translated(gp_Vec(radial).Multiplied(torus.MajorRadius()))
        circle = rhino.Circle(torus.MinorRadius())
        circle.Plane = rhino.Plane(position(profile_center), direction(radial), direction(axis))
        return revolve(circle.ToNurbsCurve(), center, axis, (False, False))

    curved = [index for index, kind in enumerate(kinds) if kind in (GeomAbs_Cylinder, GeomAbs_Cone)]
    if len(curved) != 1:
        return None
    side = curved[0]
    surface = surfaces[side]
    u0, u1, v0, v1 = BRepTools.UVBounds_s(faces[side])
    if not math.isclose(u1 - u0, math.tau, rel_tol=1e-8):
        return None
    primitive = surface.Cylinder() if kinds[side] == GeomAbs_Cylinder else surface.Cone()
    axis, center = primitive.Axis().Direction(), primitive.Location()
    section_points = [surface.Value(u0, parameter) for parameter in (v0, v1)]
    ends = []
    for point in section_points:
        offset = gp_Vec(center, point).Dot(gp_Vec(axis))
        projected = center.Translated(gp_Vec(axis).Multiplied(offset))
        ends.append((projected, point.Distance(projected)))
    (bottom, r0), (top, r1) = ends
    height = bottom.Distance(top)
    if height <= Precision.Confusion_s() or not math.isclose(
            surface_area(faces[side]), math.pi * (r0 + r1) * math.hypot(height, r1 - r0), rel_tol=1e-8):
        return None
    caps = rhino_analytic_caps(faces, surfaces, side, axis, ends, solid)
    if caps is None:
        return None
    if kinds[side] == GeomAbs_Cylinder:
        circle = rhino.Circle(primitive.Radius())
        circle.Plane = rhino.Plane(position(bottom), direction(axis))
        return rhino.Cylinder(circle, height).ToBrep(*caps)
    points = [end if radius <= Precision.Confusion_s() else point
              for point, (end, radius) in zip(section_points, ends)]
    return revolve(rhino.LineCurve(*(position(point) for point in points)), center, axis, caps)


def tessellate(shape, deflection=0.05):
    bounds = Bnd_Box()
    BRepBndLib.Add_s(shape, bounds, False)
    xmin, ymin, zmin, xmax, ymax, zmax = bounds.Get()
    diagonal = math.sqrt((xmax - xmin) ** 2 + (ymax - ymin) ** 2 + (zmax - zmin) ** 2)
    # Preview-only accuracy floor prevents enormous tessellations for huge
    # coordinate ranges or adversarial tiny deflection values. BREP stays exact.
    effective = max(number(deflection, "deflection", positive=True), diagonal * 0.001, 1e-6)
    mesher = BRepMesh_IncrementalMesh(shape, effective, False, 0.3, False)
    if not mesher.IsDone():
        raise BridgeError("B-rep preview tessellation failed")
    positions, triangles = [], []
    for raw_face in explore(shape, TopAbs_FACE):
        face = TopoDS.Face_s(raw_face)
        location = TopLoc_Location()
        triangulation = BRep_Tool.Triangulation_s(face, location)
        if triangulation is None:
            continue
        if len(positions) + triangulation.NbNodes() > MAX_VERTICES or len(triangles) + triangulation.NbTriangles() > MAX_TRIANGLES:
            raise BridgeError("B-rep preview exceeds the mesh limit; increase deflection")
        offset = len(positions)
        for i in range(1, triangulation.NbNodes() + 1):
            p = triangulation.Node(i).Transformed(location.Transformation())
            positions.append({"x": p.X(), "y": p.Y(), "z": p.Z()})
        for i in range(1, triangulation.NbTriangles() + 1):
            a, b, c = triangulation.Triangle(i).Get()
            if face.Orientation() == TopAbs_REVERSED:
                b, c = c, b
            triangles.append([offset + a - 1, offset + b - 1, offset + c - 1])
    normals = [[0.0, 0.0, 0.0] for _ in positions]
    for a, b, c in triangles:
        p, q, r = (positions[index] for index in (a, b, c))
        u = [q[axis] - p[axis] for axis in ("x", "y", "z")]
        v = [r[axis] - p[axis] for axis in ("x", "y", "z")]
        cross = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
        for index in (a, b, c):
            for axis in range(3):
                normals[index][axis] += cross[axis]
    normalized = []
    for normal in normals:
        length = math.sqrt(sum(v * v for v in normal))
        normalized.append(dict(zip(("x", "y", "z"), [v / length for v in normal] if length > 1e-20 else [0, 0, 1])))
    return {"positions": positions, "normals": normalized, "indices": triangles}


def volume_properties(shape, centroid=False):
    volume = GProp_GProps()
    # Integrate knot spans explicitly for closed solids with rational surfaces.
    error = BRepGProp.VolumePropertiesGK_s(shape, volume, 1e-10, True, True, centroid, False, False)
    if error < 0:
        volume = GProp_GProps()
        BRepGProp.VolumeProperties_s(shape, volume, 1e-8, True, False)
    return volume


def metrics(shape):
    return {"volume": volume_properties(shape).Mass(), "area": surface_area(shape), "valid": True,
            "faces": len(list(explore(shape, TopAbs_FACE))), "edges": len(unique_edges(shape))}


def unique_edges(shape):
    mapped = TopTools_IndexedMapOfShape()
    TopExp.MapShapes_s(shape, TopAbs_EDGE, mapped)
    return [TopoDS.Edge_s(mapped.FindKey(i)) for i in range(1, mapped.Extent() + 1)]


def point_data(point):
    return {"x": point.X(), "y": point.Y(), "z": point.Z()}


def nurbs_curve_data(spline, normalize=False):
    indices = range(1, spline.NbPoles() + 1)
    if not 2 <= len(indices) <= 100000:
        raise BridgeError("The curve exceeds the NURBS control-point limit")
    knots = list(spline.KnotSequence())
    if normalize:
        start, end = spline.FirstParameter(), spline.LastParameter()
        knots = [(knot - start) / (end - start) for knot in knots]
    return {"Nurbs": {"degree": spline.Degree(),
                       "control_points": [point_data(spline.Pole(i)) for i in indices],
                       "weights": [spline.Weight(i) for i in indices], "knots": knots}}


def duplicate_edge_curve(edge):
    first, last = BRep_Tool.Range_s(edge)
    if BRep_Tool.Curve_s(edge, first, last) is None:
        raise BridgeError("The selected edge has no exact supported 3D curve")
    adaptor = BRepAdaptor_Curve(edge)

    if adaptor.GetType() == GeomAbs_Line:
        a, b = (last, first) if edge.Orientation() == TopAbs_REVERSED else (first, last)
        return {"Line": {"a": point_data(adaptor.Value(a)), "b": point_data(adaptor.Value(b))}}
    return nurbs_curve_data(edge_bspline(edge), normalize=True)


def edge_bspline(edge):
    first, last = BRep_Tool.Range_s(edge)
    native = BRep_Tool.Curve_s(edge, first, last)
    if native is None or BRepAdaptor_Curve(edge).GetType() == GeomAbs_OffsetCurve:
        raise BridgeError("The selected edge has no exact supported 3D curve")
    trimmed = Geom_TrimmedCurve(native, first, last, True, False)
    try:
        spline = GeomConvert.CurveToBSplineCurve_s(trimmed)
    except RuntimeError as error:
        raise BridgeError("The selected edge cannot be represented exactly as a NURBS curve") from error
    if spline.IsPeriodic():
        spline.SetNotPeriodic()
    if edge.Orientation() == TopAbs_REVERSED:
        spline.Reverse()
    return spline


def duplicate_edges(inputs, parameters, warnings, document):
    if len(inputs) != 1:
        raise BridgeError("Duplicate B-rep edges requires one object")
    shape = shape_from_record(inputs[0], warnings, document)
    edges = unique_edges(shape)
    indices = parameters.get("edges")
    if indices is None or indices == []:
        indices = list(range(len(edges)))
    if not isinstance(indices, list) or not indices or len(indices) > 10000:
        raise BridgeError("Select 1–10000 B-rep edges")
    if any(type(index) is not int or not 0 <= index < len(edges) for index in indices):
        raise BridgeError("Duplicate edge index is outside the B-rep")
    objects = []
    for index in dict.fromkeys(indices):
        edge = edges[index]
        if BRep_Tool.Degenerated_s(edge):
            warnings.append(f"Edge {index} is a degenerate boundary without a curve")
            continue
        curve = duplicate_edge_curve(edge)
        objects.append({"name": f"B-rep edge {index}", "layer": "MantisCAD BRep",
                        "geometry": {"kind": "curve", "curve": curve}})
    if not objects:
        raise BridgeError("The selected edges have no curves to duplicate")
    return {"objects": objects, "warnings": warnings}


def border_curve_parts(wire, closed, warnings):
    from rhino_bridge import curve_to_rhino

    explorer = BRepTools_WireExplorer(TopoDS.Wire_s(wire))
    ordered = []
    while explorer.More():
        edge = explorer.Current()
        if not BRep_Tool.Degenerated_s(edge):
            ordered.append(edge)
        explorer.Next()

    edges = [edge for edge in unique_edges(wire) if not BRep_Tool.Degenerated_s(edge)]
    if len(ordered) != len(edges):
        warnings.append("A boundary could not be ordered; its exact edges were returned separately")
        return [duplicate_edge_curve(edge) for edge in edges]
    segments = [duplicate_edge_curve(edge) for edge in ordered]
    if len(segments) <= 1:
        return segments
    if len(segments) > 4096:
        warnings.append("A boundary exceeded the polycurve size limit; its exact edges were returned separately")
        return segments

    endpoints = []
    for segment in segments:
        curve = curve_to_rhino(segment)
        start, end = curve.PointAtStart, curve.PointAtEnd
        endpoints.append(((start.X, start.Y, start.Z), (end.X, end.Y, end.Z)))
        if "Nurbs" in segment:
            poles = segment["Nurbs"]["control_points"]
            extents = [max(p[axis] for p in poles) - min(p[axis] for p in poles) for axis in ("x", "y", "z")]
            if start.DistanceTo(end) < 1e-9 * max(1., math.hypot(*extents)):
                warnings.append("A boundary contains a closed edge; its exact edges were returned separately")
                return segments
    # PolyCurve accepts join gaps up to the Rust kernel's floating-point roundoff.
    following = endpoints[1:] + endpoints[:1] if closed else endpoints[1:]
    for (_, end), (start, _) in zip(endpoints, following):
        scale = max(1., *map(abs, end), *map(abs, start))
        if math.dist(end, start) > 32 * math.ulp(1.) * scale:
            warnings.append("A boundary has geometric gaps; its exact edges were returned separately")
            return segments
    return [{"PolyCurve": {"segments": segments, "closed": closed}}]


def duplicate_borders(inputs, warnings, document):
    if not 1 <= len(inputs) <= 64:
        raise BridgeError("Duplicate B-rep borders requires 1–64 objects")
    objects = []
    for index, record in enumerate(inputs, 1):
        shape = shape_from_record(record, warnings, document)
        bounds = ShapeAnalysis_FreeBounds(shape, False, True, False)
        source_name = record.get("name") or f"B-rep {index}"
        count = 0
        for wires, closed in ((bounds.GetClosedWires(), True), (bounds.GetOpenWires(), False)):
            for wire in explore(wires, TopAbs_WIRE):
                for curve in border_curve_parts(wire, closed, warnings):
                    count += 1
                    name = (f"Border {count} of {source_name}")[:1024]
                    objects.append({"name": name, "layer": "MantisCAD BRep",
                                    "geometry": {"kind": "curve", "curve": curve}})
                    if len(objects) > 10000:
                        raise BridgeError("The selected B-reps exceed the border curve limit")
        if not count:
            warnings.append(f"Object {index} has no free boundary")
    if not objects:
        raise BridgeError("The selected B-reps have no free boundary to duplicate")
    return {"objects": objects, "warnings": warnings}


def project_to_brep(inputs, parameters, warnings, document):
    import rhino_bridge

    if not 2 <= len(inputs) <= 64:
        raise BridgeError("Project onto B-reps requires 2–64 selected objects")
    sources, targets = [], []
    for record in inputs:
        if record["geometry"].get("kind") in ("point", "curve"):
            sources.append(record)
        else:
            targets.append(shape_from_record(record, warnings, document))
    if not sources or not targets:
        raise BridgeError("Select source points or curves and at least one target B-rep")
    target = targets[0] if len(targets) == 1 else compound(targets)
    if next(explore(target, TopAbs_FACE), None) is None:
        raise BridgeError("The projection target must have at least one B-rep face")
    scale = rhino_bridge.unit_scale_to_mm(document, warnings)
    direction = gp_Dir(*xyz(vector(parameters.get("direction", Z))))
    intersector = IntCurvesFace_ShapeIntersector()
    tolerance = 1e-7
    intersector.Load(target, tolerance)
    bounds = Bnd_Box()
    BRepBndLib.Add_s(target, bounds, False)
    xmin, ymin, zmin, xmax, ymax, zmax = bounds.Get()
    diagonal = math.dist((xmin, ymin, zmin), (xmax, ymax, zmax))
    center = gp_Pnt((xmin + xmax) / 2, (ymin + ymax) / 2, (zmin + zmax) / 2)
    objects = []
    for index, record in enumerate(sources, 1):
        geometry = record["geometry"]
        name = record.get("name") or f"source {index}"
        results = []
        if geometry["kind"] == "point":
            origin = gp_Pnt(*(coordinate * scale for coordinate in xyz(geometry["point"])))
            offset = gp_Vec(origin, center).Dot(gp_Vec(direction))
            reach = diagonal + tolerance
            intersector.Perform(gp_Lin(origin, direction), offset - reach, offset + reach)
            if not intersector.IsDone():
                raise BridgeError("OpenCascade could not intersect a projected point with the target")
            last = None
            for hit in range(1, intersector.NbPnt() + 1):
                position = intersector.Pnt(hit)
                if last is not None and position.Distance(last) <= tolerance:
                    continue
                results.append({"kind": "point", "point": {"x": position.X(), "y": position.Y(), "z": position.Z()}})
                last = position
        else:
            wire = curve_wire(geometry["curve"], scale)
            projection = BRepProj_Projection(wire, target, direction)
            if projection.IsDone():
                while projection.More():
                    projected = projection.Current()
                    curves = border_curve_parts(projected, BRep_Tool.IsClosed_s(projected), warnings)
                    results.extend({"kind": "curve", "curve": curve} for curve in curves)
                    projection.Next()
        if not results:
            warnings.append(f"Source {index} did not intersect a target B-rep")
        for result in results:
            objects.append({"name": f"Projected {name}"[:1024], "layer": "MantisCAD BRep", "geometry": result})
            if len(objects) > 10000:
                raise BridgeError("Projection exceeds the result geometry limit")
    if not objects:
        raise BridgeError("No source geometry intersected the target B-reps in the projection direction")
    return {"objects": objects, "warnings": warnings}


def pull_to_brep(inputs, parameters, warnings, document):
    import rhino_bridge

    if not 2 <= len(inputs) <= 64:
        raise BridgeError("Pull requires a target B-rep and 1–63 source points or curves")
    sources, targets = [], []
    for record in inputs:
        selection = sources if record["geometry"].get("kind") in ("point", "curve") else targets
        selection.append(record)
    if len(targets) != 1 or not sources:
        raise BridgeError("Select exactly one target B-rep and at least one source point or curve")
    target = indexed_face(targets[0], parameters, warnings, document, "Pull")
    tolerance = number(parameters.get("tolerance", 1e-5), "pull tolerance", positive=True)
    scale = rhino_bridge.unit_scale_to_mm(document, warnings)
    objects = []
    for index, record in enumerate(sources, 1):
        geometry = record["geometry"]
        if geometry["kind"] == "point":
            origin = gp_Pnt(*(coordinate * scale for coordinate in xyz(geometry["point"])))
            vertex = BRepBuilderAPI_MakeVertex(origin).Vertex()
            closest = BRepExtrema_DistShapeShape(vertex, target)
            if not closest.IsDone() or not closest.NbSolution():
                raise BridgeError(f"OpenCascade could not pull point {index} to the target face")
            position = closest.PointOnShape2(1)
            results = [{"kind": "point", "point": {"x": position.X(), "y": position.Y(), "z": position.Z()}}]
        else:
            projection = BRepOffsetAPI_NormalProjection(target)
            projection.SetLimit(True)
            projection.SetParams(tolerance, tolerance, GeomAbs_C1, 14, 32)
            projection.Compute3d(True)
            projection.Add(curve_wire(geometry["curve"], scale))
            projection.Build()
            if not projection.IsDone():
                raise BridgeError(f"OpenCascade could not pull curve {index} to the target face")
            results = list(intersection_geometry(projection.Projection(), warnings))
        if not results:
            warnings.append(f"Source {index} did not reach the selected face")
        name = record.get("name") or f"source {index}"
        for result in results:
            objects.append({"name": f"Pulled {name}"[:1024], "layer": "MantisCAD BRep", "geometry": result})
            if len(objects) > 10000:
                raise BridgeError("Pull exceeds the result geometry limit")
    if not objects:
        raise BridgeError("No source geometry reached the selected face")
    return {"objects": objects, "warnings": warnings}


def indexed_face(record, parameters, warnings, document, operation):
    faces = list(explore(shape_from_record(record, warnings, document), TopAbs_FACE))
    index = parameters.get("face_index", 0)
    if type(index) is not int or not 0 <= index < len(faces):
        raise BridgeError(f"{operation} face index must identify one of the target's {len(faces)} faces")
    return TopoDS.Face_s(faces[index])


def standalone_nurbs_face(inputs, warnings, document, operation):
    if len(inputs) != 1:
        raise BridgeError(f"{operation} requires one NURBS surface")
    parts = list(shape_parts(shape_from_record(inputs[0], warnings, document)))
    if len(parts) != 1 or parts[0].ShapeType() != TopAbs_FACE:
        raise BridgeError(f"{operation} requires a standalone NURBS face")
    face = TopoDS.Face_s(parts[0])
    surface = rectangular_nurbs_surface(face)
    if surface is None:
        raise BridgeError(f"{operation} requires a nonperiodic NURBS face with four complete UV sides")
    return face, surface


def refined_nurbs_face(face, surface):
    builder = BRepBuilderAPI_MakeFace(surface, Precision.Confusion_s())
    if not builder.IsDone():
        raise BridgeError("OpenCascade could not rebuild the refined surface")
    result = builder.Face()
    if face.Orientation() == TopAbs_REVERSED:
        result.Reverse()
    return valid(result)


def refined_nurbs_result(face, surface, source, parameters, warnings):
    result = refined_nurbs_face(face, surface)
    record = shape_record(result, source.get("name") or "Refined NURBS surface", parameters.get("deflection", 0.05))
    record["layer"] = source.get("layer") or record["layer"]
    return {"objects": [record], "warnings": warnings, "metrics": metrics(result)}


def extract_surface_control_points(inputs, warnings, document):
    # Use the original coordinate units so the extracted points align with the source in the model.
    _, surface = standalone_nurbs_face(inputs, warnings, None, "Extract Surface Control Points")
    nu, nv = surface.NbUPoles(), surface.NbVPoles()
    if nu * nv > MAX_OBJECTS:
        raise BridgeError("The surface has more than 10,000 control points")
    source = inputs[0]
    name = source.get("name") or "Surface"
    layer = source.get("layer") or "MantisCAD BRep"
    points = []
    for v in range(1, nv + 1):
        for u in range(1, nu + 1):
            suffix = f" U{u} V{v}"
            points.append({"name": name[:1024 - len(suffix)] + suffix, "layer": layer,
                           "geometry": {"kind": "point", "point": point_data(surface.Pole(u, v))}})
    result = {"objects": points, "warnings": warnings, "metrics": {"surface_controls": {
        "u_count": nu, "v_count": nv, "u_degree": surface.UDegree(), "v_degree": surface.VDegree()}}}
    if isinstance(document, dict) and (source.get("source") or {}).get("format") == "rhino3dm":
        result["document"] = {key: document[key] for key in ("units", "layers") if key in document}
    return result


def surface_control_parameter(index, degree, knots, multiplicities):
    # The average of the next degree knots gives this control point's Greville parameter.
    sequence = [value for value, count in zip(knots, multiplicities) for _ in range(count)]
    return math.fsum(value / degree for value in sequence[index:index + degree])


def surface_control_displacement(face, surface, u_index, v_index, offset):
    u = surface_control_parameter(u_index, surface.UDegree(), surface.UKnots(), surface.UMultiplicities())
    v = surface_control_parameter(v_index, surface.VDegree(), surface.VKnots(), surface.VMultiplicities())
    u_min, u_max, v_min, v_max = surface.Bounds()
    position, tangent_u, tangent_v = gp_Pnt(), gp_Vec(), gp_Vec()
    try:
        surface.D1(min(max(u, u_min), u_max), min(max(v, v_min), v_max), position, tangent_u, tangent_v)
    except RuntimeError as error:
        raise BridgeError("The selected control point has no usable surface tangents") from error

    def direction(vector, min_length=0.0):
        components = vector.Coord()
        length = math.hypot(*components)
        if not math.isfinite(length) or length <= min_length:
            raise BridgeError("The selected control point has no usable surface directions")
        return gp_Vec(*(component / length for component in components))

    u_axis, v_axis = direction(tangent_u), direction(tangent_v)
    normal = direction(u_axis.Crossed(v_axis), 1e-10)
    if face.Orientation() == TopAbs_REVERSED:
        normal.Reverse()
    du, dv, dn = offset
    return u_axis.Multiplied(du).Added(v_axis.Multiplied(dv)).Added(normal.Multiplied(dn))


def edit_surface_control_point(inputs, parameters, warnings, document):
    face, surface = standalone_nurbs_face(inputs, warnings, document, "Edit Surface Control Point")
    u, v = parameters.get("u_index", 1), parameters.get("v_index", 1)
    nu, nv = surface.NbUPoles(), surface.NbVPoles()
    if type(u) is not int or type(v) is not int or not (1 <= u <= nu and 1 <= v <= nv):
        raise BridgeError(f"Control point U must be 1–{nu} and V must be 1–{nv}")
    offset = xyz(parameters.get("offset", ZERO))
    directions = parameters.get("offset_directions", "world")
    if directions not in ("world", "surface"):
        raise BridgeError("Choose world axes or surface directions")
    current_weight = surface.Weight(u, v)
    weight = number(parameters.get("weight", current_weight), "control point weight", positive=True)
    if not any(offset) and weight == current_weight:
        raise BridgeError("Enter a control point offset or a different weight")
    displacement = (surface_control_displacement(face, surface, u, v, offset)
                    if directions == "surface" and any(offset) else gp_Vec(*offset))
    pole = surface.Pole(u, v).Translated(displacement)
    edited = surface.Copy()
    edited.SetPole(u, v, pole, weight)
    return refined_nurbs_result(face, edited, inputs[0], parameters, warnings)


def surface_boundary_curve(surface, side):
    u_min, u_max, v_min, v_max = surface.Bounds()
    sides = {"u_min": (surface.UIso, u_min), "u_max": (surface.UIso, u_max),
             "v_min": (surface.VIso, v_min), "v_max": (surface.VIso, v_max)}
    if not isinstance(side, str) or side not in sides:
        raise BridgeError("Choose a U minimum, U maximum, V minimum, or V maximum boundary")
    isocurve, parameter = sides[side]
    curve = isocurve(parameter)
    if not isinstance(curve, Geom_BSplineCurve):
        raise BridgeError("The selected boundary must be a NURBS curve")
    return curve


def insert_boundary_knots(curve, insert, tolerance):
    values = [curve.Knot(i) for i in range(2, curve.NbKnots())
              for _ in range(curve.Multiplicity(i))]
    if values:
        knots, multiplicities = spline_knots(values)
        insert(knots, multiplicities, tolerance, False)


def boundary_pole_index(surface, side, index, inward=0):
    if side == "u_min":
        return 1 + inward, index
    if side == "u_max":
        return surface.NbUPoles() - inward, index
    if side == "v_min":
        return index, 1 + inward
    return index, surface.NbVPoles() - inward


def boundary_derivative_interval(surface, side):
    if side.startswith("u"):
        knot, count, degree = surface.UKnot, surface.NbUKnots(), surface.UDegree()
    else:
        knot, count, degree = surface.VKnot, surface.NbVKnots(), surface.VDegree()
    end = 1 if side.endswith("min") else count - 1
    return (knot(end + 1) - knot(end)) / degree


def rescaled_boundary_knots(curve, first, last):
    minimum, maximum = curve.FirstParameter(), curve.LastParameter()
    if first >= last or minimum >= maximum:
        raise BridgeError("Both boundaries must have nonempty parameter ranges")
    knots = TColStd_Array1OfReal(1, curve.NbKnots())
    for i in range(1, curve.NbKnots() + 1):
        fraction = (curve.Knot(i) - minimum) / (maximum - minimum)
        knots.SetValue(i, first + fraction * (last - first))
    return knots


def compatible_boundary_knots(first, second, tolerance):
    return (first.NbPoles() == second.NbPoles() and first.NbKnots() == second.NbKnots()
            and all(abs(first.Knot(i) - second.Knot(i)) <= tolerance and first.Multiplicity(i) == second.Multiplicity(i)
                    for i in range(1, first.NbKnots() + 1)))


def refine_surface_boundary(surface, side, guide, flip, tolerance):
    along_u = side.startswith("v")
    if flip:
        (surface.UReverse if along_u else surface.VReverse)()
    edge = surface_boundary_curve(surface, side)
    other_count = surface.NbVPoles() if along_u else surface.NbUPoles()
    if guide.NbPoles() * other_count > MAX_VERTICES:
        raise BridgeError("The refined surface would exceed the control-point limit")
    knots = rescaled_boundary_knots(edge, guide.FirstParameter(), guide.LastParameter())
    (surface.SetUKnots if along_u else surface.SetVKnots)(knots)
    degree = guide.Degree()
    surface.IncreaseDegree(degree if along_u else surface.UDegree(), surface.VDegree() if along_u else degree)
    insert_boundary_knots(guide, surface.InsertUKnots if along_u else surface.InsertVKnots, tolerance)
    if not compatible_boundary_knots(surface_boundary_curve(surface, side), guide, tolerance):
        raise BridgeError("The reference could not be refined to the common boundary knots")


def boundary_tangent_control(surface, side, guide, index, factor):
    boundary = boundary_pole_index(surface, side, index)
    adjacent = boundary_pole_index(surface, side, index, inward=1)
    weight = guide.Weight(index)
    w0, w1 = surface.Weight(*boundary), surface.Weight(*adjacent)
    w = weight - factor * (w1 - w0)
    if not math.isfinite(w) or w <= 0:
        raise BridgeError("Use a smaller tangent scale to preserve positive NURBS weights")
    p0, p1, seam = surface.Pole(*boundary), surface.Pole(*adjacent), guide.Pole(index)
    # Scale the transverse difference in homogeneous coordinates for rational boundaries.
    coords = [(weight * component - factor * (w1 * next_value - w0 * edge_value)) / w
              for component, edge_value, next_value in zip(seam.Coord(), p0.Coord(), p1.Coord())]
    if not all(math.isfinite(coordinate) for coordinate in coords):
        raise BridgeError("The tangent scale produced a nonfinite control point")
    return gp_Pnt(*coords), w


def elevate_boundary_cross_degree(surface, side, min_degree, min_rows):
    transverse_u = side.startswith("u")
    degree, count, knots, along_count = ((surface.UDegree(), surface.NbUPoles(), surface.NbUKnots(), surface.NbVPoles())
                                         if transverse_u else
                                         (surface.VDegree(), surface.NbVPoles(), surface.NbVKnots(), surface.NbUPoles()))
    target = max(degree, min_degree)
    if count + (target - degree) * (knots - 1) < min_rows:
        target += 1
    if (count + (target - degree) * (knots - 1)) * along_count > MAX_VERTICES:
        raise BridgeError("The surface match would exceed the control-point limit")
    surface.IncreaseDegree(target if transverse_u else surface.UDegree(),
                           surface.VDegree() if transverse_u else target)


def boundary_curvature_intervals(surface, side):
    if side.startswith("u"):
        degree, knots, multiplicities = surface.UDegree(), surface.UKnots(), surface.UMultiplicities()
    else:
        degree, knots, multiplicities = surface.VDegree(), surface.VKnots(), surface.VMultiplicities()
    knots, multiplicities = list(knots), list(multiplicities)
    if side.endswith("max"):
        knots.reverse()
        multiplicities.reverse()
    if multiplicities[0] != degree + 1:
        raise BridgeError("Curvature matching needs clamped transverse knots at both boundaries")
    first = abs(knots[1] - knots[0])
    next_knot = 1 if multiplicities[1] >= 2 else 2
    second = abs(knots[next_knot] - knots[0])
    return first / degree, second / degree, first / (degree - 1)


def boundary_control_row(surface, side, index, count):
    indices = (boundary_pole_index(surface, side, index, inward) for inward in range(count))
    return [(surface.Pole(*pole), surface.Weight(*pole)) for pole in indices]


def curvature_boundary_control(controls, reference, intervals, reference_intervals, strength):
    move_first, move_second, move_derivative = intervals
    ref_first, ref_second, ref_derivative = reference_intervals

    def homogeneous(point, weight):
        return (*(weight * value for value in point.Coord()), weight)

    a, b, c = (homogeneous(*entry) for entry in reference)
    start, tangent = (homogeneous(*entry) for entry in controls)
    # The first derivative spline's next control determines the seam's
    # second derivative after scaling the transverse parameter.
    result = []
    for p0, p1, p2, q0, q1 in zip(a, b, c, start, tangent):
        second_derivative = ((p2 - p1) / ref_second - (p1 - p0) / ref_first) / ref_derivative
        derivative = (q1 - q0) / move_first
        result.append(q1 + move_second * (derivative + move_derivative * (strength ** 2) * second_derivative))
    weight = result[3]
    if weight <= 0 or not all(math.isfinite(value) for value in result):
        raise BridgeError("Use a smaller tangent scale to preserve finite, positive curvature controls")
    coords = [value / weight for value in result[:3]]
    if not all(math.isfinite(value) for value in coords):
        raise BridgeError("Use a smaller tangent scale to preserve finite curvature controls")
    return gp_Pnt(*coords), weight


def match_surface_curvature(moving, moving_side, reference, reference_side, count, strength):
    intervals = boundary_curvature_intervals(moving, moving_side)
    reference_intervals = boundary_curvature_intervals(reference, reference_side)
    for index in range(1, count + 1):
        controls = boundary_control_row(moving, moving_side, index, 2)
        reference_controls = boundary_control_row(reference, reference_side, index, 3)
        point, weight = curvature_boundary_control(controls, reference_controls, intervals, reference_intervals, strength)
        moving.SetPole(*boundary_pole_index(moving, moving_side, index, inward=2), point, weight)


def match_surface_derivatives(moving, moving_side, reference, reference_side, guide, flip, tolerance, strength,
                              match_curvature):
    refine_surface_boundary(reference, reference_side, guide, flip, tolerance)
    transverse_u = moving_side.startswith("u")
    transverse_count = moving.NbUPoles() if transverse_u else moving.NbVPoles()
    if match_curvature:
        elevate_boundary_cross_degree(moving, moving_side, 2, 4)
        elevate_boundary_cross_degree(reference, reference_side, 2, 3)
    elif transverse_count == 2:
        elevate_boundary_cross_degree(moving, moving_side, 2, 3)
    moving_interval = boundary_derivative_interval(moving, moving_side)
    reference_interval = boundary_derivative_interval(reference, reference_side)
    factor = strength * moving_interval / reference_interval
    for i in range(1, guide.NbPoles() + 1):
        point, weight = boundary_tangent_control(reference, reference_side, guide, i, factor)
        moving.SetPole(*boundary_pole_index(moving, moving_side, i, inward=1), point, weight)
    if match_curvature:
        match_surface_curvature(moving, moving_side, reference, reference_side, guide.NbPoles(), strength)


def match_surface_boundary(inputs, parameters, warnings, document):
    if len(inputs) != 2:
        raise BridgeError("Match Surface Boundary needs a moving face and a reference face")
    face, moving = standalone_nurbs_face(inputs[:1], warnings, document, "Match Surface Boundary")
    _, reference = standalone_nurbs_face(inputs[1:], warnings, document, "Match Surface Boundary")
    moving_side = parameters.get("moving_side", "u_max")
    reference_side = parameters.get("reference_side", "u_min")
    continuity = parameters.get("continuity", "position")
    if continuity not in ("position", "tangency", "curvature"):
        raise BridgeError("Choose position, tangency, or curvature continuity")
    edge = surface_boundary_curve(moving, moving_side)
    guide = surface_boundary_curve(reference, reference_side)
    flip = parameters.get("reverse_reference", False)
    if type(flip) is not bool:
        raise BridgeError("Reverse reference must be true or false")
    if flip:
        guide.Reverse()
    first, last = edge.FirstParameter(), edge.LastParameter()
    guide.SetKnots(rescaled_boundary_knots(guide, first, last))

    along_u = moving_side.startswith("v")
    degree = max(edge.Degree(), guide.Degree())
    moving_count = edge.NbPoles() + (degree - edge.Degree()) * (edge.NbKnots() - 1)
    guide_count = guide.NbPoles() + (degree - guide.Degree()) * (guide.NbKnots() - 1)
    crossing_count = moving.NbVPoles() if along_u else moving.NbUPoles()
    if (moving_count + guide_count - degree - 1) * crossing_count > MAX_VERTICES:
        raise BridgeError("The matched surface would exceed the control-point limit")
    moving.IncreaseDegree(degree if along_u else moving.UDegree(), moving.VDegree() if along_u else degree)
    guide.IncreaseDegree(degree)
    tolerance = (last - first) * 1e-12
    insert_boundary_knots(guide, moving.InsertUKnots if along_u else moving.InsertVKnots, tolerance)
    edge = surface_boundary_curve(moving, moving_side)
    insert_boundary_knots(edge, guide.InsertKnots, tolerance)
    if not compatible_boundary_knots(edge, guide, tolerance):
        raise BridgeError("The surface boundaries could not be refined to compatible knots")
    for i in range(1, guide.NbPoles() + 1):
        moving.SetPole(*boundary_pole_index(moving, moving_side, i), guide.Pole(i), guide.Weight(i))
    if continuity in ("tangency", "curvature"):
        strength = number(parameters.get("tangent_scale", 1.), "tangent scale", positive=True)
        match_surface_derivatives(moving, moving_side, reference, reference_side, guide, flip, tolerance,
                                  strength, continuity == "curvature")
    return refined_nurbs_result(face, moving, inputs[0], parameters, warnings)


def blend_surface_boundaries(inputs, parameters, warnings, document):
    if len(inputs) != 2:
        raise BridgeError("Blend Surface Boundaries needs two standalone NURBS faces")
    _, first = standalone_nurbs_face(inputs[:1], warnings, document, "Blend Surface Boundaries")
    _, second = standalone_nurbs_face(inputs[1:], warnings, document, "Blend Surface Boundaries")
    first_side = parameters.get("moving_side", "u_max")
    second_side = parameters.get("reference_side", "u_min")
    first_guide, second_guide = surface_boundary_curve(first, first_side), surface_boundary_curve(second, second_side)
    flip = parameters.get("reverse_reference", False)
    if type(flip) is not bool:
        raise BridgeError("Reverse reference must be true or false")
    scales = parameters.get("tangent_scales", [.5, .5])
    if not isinstance(scales, list) or len(scales) != 2:
        raise BridgeError("Enter one tangent scale for each surface boundary")
    continuities = parameters.get("continuities", ["tangency", "tangency"])
    rows_by_continuity = {"position": 1, "tangency": 2, "curvature": 3}
    if (not isinstance(continuities, list) or len(continuities) != 2
            or any(not isinstance(value, str) or value not in rows_by_continuity for value in continuities)):
        raise BridgeError("Choose position, tangency, or curvature continuity for each blend boundary")
    row_counts = [rows_by_continuity[value] for value in continuities]
    row_count = sum(row_counts)
    cross_degree = row_count - 1
    scales = [number(scale, "tangent scale", positive=True) if rows > 1 else 0.
              for scale, rows in zip(scales, row_counts)]
    if flip:
        second_guide.Reverse()
    first_parameter, last_parameter = first_guide.FirstParameter(), first_guide.LastParameter()
    second_guide.SetKnots(rescaled_boundary_knots(second_guide, first_parameter, last_parameter))
    degree = max(first_guide.Degree(), second_guide.Degree())
    first_count = first_guide.NbPoles() + (degree - first_guide.Degree()) * (first_guide.NbKnots() - 1)
    second_count = second_guide.NbPoles() + (degree - second_guide.Degree()) * (second_guide.NbKnots() - 1)
    if row_count * (first_count + second_count - degree - 1) > MAX_VERTICES:
        raise BridgeError("The blend would exceed the control-point limit")
    first_guide.IncreaseDegree(degree)
    second_guide.IncreaseDegree(degree)
    tolerance = (last_parameter - first_parameter) * 1e-12
    insert_boundary_knots(second_guide, first_guide.InsertKnots, tolerance)
    insert_boundary_knots(first_guide, second_guide.InsertKnots, tolerance)
    if not compatible_boundary_knots(first_guide, second_guide, tolerance):
        raise BridgeError("The blend boundaries could not be refined to compatible knots")
    refine_surface_boundary(first, first_side, first_guide, False, tolerance)
    refine_surface_boundary(second, second_side, second_guide, flip, tolerance)
    ends = []
    for face, side, edge, rows, scale in zip((first, second), (first_side, second_side),
                                            (first_guide, second_guide), row_counts, scales):
        if rows == 3:
            elevate_boundary_cross_degree(face, side, 2, 3)
        ref_intervals = boundary_curvature_intervals(face, side) if rows == 3 else None
        factor = scale / (cross_degree * boundary_derivative_interval(face, side)) if rows > 1 else 0.
        ends.append((face, side, edge, rows, scale, ref_intervals, factor))
    first_interval = 1. / cross_degree
    intervals = (first_interval, first_interval, 1. / max(1, cross_degree - 1))
    count = first_guide.NbPoles()
    poles = TColgp_Array2OfPnt(1, row_count, 1, count)
    weights = TColStd_Array2OfReal(1, row_count, 1, count)
    for i in range(1, count + 1):
        columns = []
        for face, side, edge, rows, scale, ref_intervals, factor in ends:
            controls = [(edge.Pole(i), edge.Weight(i))]
            if rows > 1:
                controls.append(boundary_tangent_control(face, side, edge, i, factor))
            if ref_intervals is not None:
                reference_controls = boundary_control_row(face, side, i, 3)
                controls.append(curvature_boundary_control(controls, reference_controls, intervals, ref_intervals, scale))
            columns.append(controls)
        row = columns[0] + columns[1][::-1]
        for j, (point, weight) in enumerate(row, 1):
            poles.SetValue(j, i, point)
            weights.SetValue(j, i, weight)
    u_knots, u_counts = spline_knots([0.] * row_count + [1.] * row_count)
    v_knots, v_counts = spline_knots(first_guide.KnotSequence())
    surface = Geom_BSplineSurface(poles, weights, u_knots, v_knots, u_counts, v_counts, cross_degree, degree, False, False)
    builder = BRepBuilderAPI_MakeFace(surface, Precision.Confusion_s())
    if not builder.IsDone():
        raise BridgeError("OpenCascade could not build the blend surface")
    result = valid(builder.Face())
    if surface_area(result) <= Precision.Confusion_s()**2:
        raise BridgeError("The two boundaries enclose no blend surface area")
    record = shape_record(result, "Surface blend", parameters.get("deflection", 0.05))
    if inputs[0].get("layer") and inputs[0].get("layer") == inputs[1].get("layer"):
        record["layer"] = inputs[0]["layer"]
    return {"objects": [record], "warnings": warnings, "metrics": metrics(result)}


def split_surface_at_isocurves(inputs, parameters, warnings, document):
    face, surface = standalone_nurbs_face(inputs, warnings, document, "Split at Isocurves")
    direction = parameters.get("iso_direction", "both")
    if direction not in ("u", "v", "both"):
        raise BridgeError("Select U, V, or both split coordinates")
    u0, u1, v0, v1 = surface.Bounds()
    tolerance = Precision.PConfusion_s()

    def intervals(axis, first, last):
        if direction not in (axis, "both"):
            return [(first, last)]
        fraction = number(parameters.get(axis, .5), f"normalized {axis.upper()} coordinate")
        middle = first + fraction * (last - first)
        if not 0 < fraction < 1 or min(middle - first, last - middle) <= tolerance:
            raise BridgeError(f"The {axis.upper()} split must lie strictly inside the surface domain")
        return [(first, middle), (middle, last)]

    columns = intervals("u", u0, u1)
    rows = intervals("v", v0, v1)
    source = inputs[0]
    name = source.get("name") or "Surface"
    deflection = parameters.get("deflection", 0.05)
    faces, records = [], []
    for v_min, v_max in rows:
        for u_min, u_max in columns:
            patch = surface.Copy()
            patch.Segment(u_min, u_max, v_min, v_max, tolerance, tolerance)
            piece = refined_nurbs_face(face, patch)
            if surface_area(piece) <= Precision.Confusion_s()**2:
                raise BridgeError("The split produced a region with no surface area")
            label = f" {len(records) + 1}"
            record = shape_record(piece, name[:1024 - len(label)] + label, deflection)
            record["layer"] = source.get("layer") or record["layer"]
            faces.append(piece)
            records.append(record)
    return {"objects": records, "warnings": warnings, "metrics": metrics(compound(faces))}


def extend_nurbs_surface(inputs, parameters, warnings, document):
    face, surface = standalone_nurbs_face(inputs, warnings, document, "Extend Surface")
    sides = {"u_min": 0, "u_max": 1, "v_min": 2, "v_max": 3}
    side = parameters.get("surface_extend_side", "u_max")
    if not isinstance(side, str) or side not in sides:
        raise BridgeError("Choose the start or end of the U or V surface direction")
    index = sides[side]
    distance = number(parameters.get("distance", 1.), "extension distance", positive=True)
    before = surface.Bounds()
    result = TopoDS_Face()
    try:
        BRepLib.ExtendFace_s(face, distance, *(i == index for i in range(4)), result)
    except (RuntimeError, Standard_ConstructionError, Standard_DomainError) as error:
        raise BridgeError("OpenCascade could not extend the selected surface side") from error
    if result.IsNull():
        raise BridgeError("OpenCascade could not extend the selected surface side")
    extended = rectangular_nurbs_surface(result)
    if extended is None:
        raise BridgeError("The surface extension did not produce a complete NURBS face")
    after = extended.Bounds()
    tolerance = Precision.PConfusion_s()
    growth = (after[index] - before[index]) * (1 if index % 2 else -1)
    if growth <= tolerance or any(not math.isclose(a, b, rel_tol=0., abs_tol=tolerance)
                                   for i, (a, b) in enumerate(zip(before, after)) if i != index):
        raise BridgeError("OpenCascade could not extend only the requested surface side")
    return refined_nurbs_result(face, extended, inputs[0], parameters, warnings)


def insert_surface_knots(inputs, parameters, warnings, document):
    face, surface = standalone_nurbs_face(inputs, warnings, document, "Insert Surface Knots")
    direction = parameters.get("iso_direction", "both")
    if direction not in ("u", "v", "both"):
        raise BridgeError("Knot direction must be U, V, or both")
    nu, nv = surface.NbUPoles(), surface.NbVPoles()
    if (nu + (direction != "v")) * (nv + (direction != "u")) > MAX_VERTICES:
        raise BridgeError("The refined surface would exceed the control-point limit")
    u0, u1, v0, v1 = surface.Bounds()
    for axis, first, last, insert, count in (("u", u0, u1, surface.InsertUKnot, surface.NbUPoles),
                                            ("v", v0, v1, surface.InsertVKnot, surface.NbVPoles)):
        if direction not in (axis, "both"):
            continue
        normalized = number(parameters.get(axis, .5), f"normalized {axis.upper()} parameter")
        parameter = first + normalized * (last - first)
        if not 0 < normalized < 1 or not first < parameter < last:
            raise BridgeError(f"The {axis.upper()} knot must be strictly inside the normalized domain")
        previous = count()
        insert(parameter, 1, 0.0, True)
        if count() != previous + 1:
            raise BridgeError(f"The {axis.upper()} knot is already at its maximum multiplicity")
    return refined_nurbs_result(face, surface, inputs[0], parameters, warnings)


def elevate_surface_degree(inputs, parameters, warnings, document):
    face, surface = standalone_nurbs_face(inputs, warnings, document, "Increase Surface Degree")
    maximum = Geom_BSplineSurface.MaxDegree_s()
    old_u, old_v = surface.UDegree(), surface.VDegree()
    degrees = []
    for axis, current in (("u", old_u), ("v", old_v)):
        degree = parameters.get(f"degree_{axis}", 0)
        if type(degree) is not int or not 0 <= degree <= maximum:
            raise BridgeError(f"The {axis.upper()} degree must be an integer between 0 and {maximum}")
        if degree and degree < current:
            raise BridgeError(f"The {axis.upper()} degree must be at least {current} to preserve the shape")
        degrees.append(degree or current)
    new_u, new_v = degrees
    if (new_u, new_v) == (old_u, old_v):
        raise BridgeError("Choose a higher degree in at least one direction")
    # Degree elevation increases the multiplicity of every distinct knot by the degree increase.
    nu = surface.NbUPoles() + (new_u - old_u) * (surface.NbUKnots() - 1)
    nv = surface.NbVPoles() + (new_v - old_v) * (surface.NbVKnots() - 1)
    if nu * nv > MAX_VERTICES:
        raise BridgeError("The refined surface would exceed the control-point limit")
    surface.IncreaseDegree(new_u, new_v)
    return refined_nurbs_result(face, surface, inputs[0], parameters, warnings)


def refit_nurbs_surface(inputs, parameters, warnings, document):
    face, surface = standalone_nurbs_face(inputs, warnings, document, "Refit Surface")
    tolerance = number(parameters.get("tolerance", .01), "surface refit tolerance", positive=True)
    degrees = [parameters.get(f"degree_{axis}", 3) for axis in ("u", "v")]
    if any(type(degree) is not int or not 1 <= degree <= 11 for degree in degrees):
        raise BridgeError("Surface refit maximum degrees must be integers between 1 and 11")
    continuity = [GeomAbs_C0 if degree < 3 else GeomAbs_C1 for degree in degrees]
    try:
        fit = GeomConvert_ApproxSurface(surface, tolerance, *continuity, *degrees, 48, 3)
    except RuntimeError as error:
        raise BridgeError("OpenCascade could not refit the surface with the requested degrees") from error
    if not fit.IsDone() or not fit.HasResult():
        raise BridgeError("Refitting the surface did not reach the requested tolerance")
    deviation = fit.MaxError()
    if not math.isfinite(deviation) or not 0 <= deviation <= tolerance:
        raise BridgeError("Refitting the surface did not reach the requested tolerance")
    fitted = fit.Surface()
    before = surface.NbUPoles() * surface.NbVPoles()
    after = fitted.NbUPoles() * fitted.NbVPoles()
    if after >= before:
        raise BridgeError("Refitting at this tolerance did not reduce the number of control points")
    result = refined_nurbs_result(face, fitted, inputs[0], parameters, warnings)
    result["metrics"]["surface_refit"] = {"before": before, "after": after, "deviation": deviation}
    return result


def elevate_curve_degree(inputs, parameters, warnings):
    from rhino_bridge import curve_from_rhino, curve_to_rhino

    if not inputs:
        raise BridgeError("Increase Curve Degree requires at least one curve")
    target = parameters.get("degree", 3)
    maximum = Geom_BSplineCurve.MaxDegree_s()
    if type(target) is not int or not 1 <= target <= maximum:
        raise BridgeError(f"The curve degree must be an integer between 1 and {maximum}")
    output = []
    changed = False
    for index, record in enumerate(inputs, 1):
        geometry = record.get("geometry", {})
        name = record.get("name") or f"Curve {index}"
        if geometry.get("kind") != "curve":
            raise BridgeError(f"{name}: Increase Curve Degree requires a curve")
        curve = curve_to_rhino(geometry["curve"]).ToNurbsCurve()
        if curve is None or not curve.IsValid:
            raise BridgeError(f"{name}: Rhino could not create an exact NURBS curve")
        degree = curve.Degree
        if target < degree:
            raise BridgeError(f"{name}: the degree must be at least {degree} to preserve the shape")
        if target == degree:
            output.append(record)
            continue
        count = len(curve.Points) + (target - degree) * (len(set(curve.Knots)) - 1)
        if count > MAX_VERTICES:
            raise BridgeError(f"{name}: the refined curve would exceed the control-point limit")
        if not curve.IncreaseDegree(target) or not curve.IsValid:
            raise BridgeError(f"{name}: Rhino could not increase the curve degree")
        output.append({"name": name, "layer": record.get("layer") or "MantisCAD BRep",
                       "geometry": {"kind": "curve", "curve": curve_from_rhino(curve)}})
        changed = True
    if not changed:
        raise BridgeError("Choose a higher degree for at least one curve")
    return {"objects": output, "warnings": warnings}


def nearest_interior_knot(knots, start, end, normalized):
    parameter = start + normalized * (end - start)
    nearest = min(((abs(value - parameter), index) for index, value in enumerate(knots, 1)
                   if start < value < end), default=None)
    return nearest[1] if nearest is not None else None


def remove_curve_knot(inputs, parameters, warnings):
    from rhino_bridge import curve_to_rhino

    if not inputs:
        raise BridgeError("Remove Curve Knot requires at least one NURBS curve")
    normalized = number(parameters.get("knot_parameter", .5), "normalized knot parameter")
    tolerance = number(parameters.get("tolerance", 1e-5), "knot removal tolerance", positive=True)
    if not 0 < normalized < 1:
        raise BridgeError("The knot parameter must be strictly between 0 and 1")
    output = []
    for index, record in enumerate(inputs, 1):
        geometry = record.get("geometry", {})
        curve = geometry.get("curve", {})
        name = record.get("name") or f"Curve {index}"
        if geometry.get("kind") != "curve" or "Nurbs" not in curve:
            raise BridgeError(f"{name}: Remove Curve Knot requires a NURBS curve")
        curve_to_rhino(curve)
        spline = nurbs_from_curve_data(curve["Nurbs"])
        start, end = spline.FirstParameter(), spline.LastParameter()
        knot = nearest_interior_knot(spline.Knots(), start, end, normalized)
        if knot is None:
            raise BridgeError(f"{name}: the curve has no interior knots")
        if not spline.RemoveKnot(knot, spline.Multiplicity(knot) - 1, tolerance):
            raise BridgeError(f"{name}: the nearest knot cannot be removed within the requested tolerance")
        output.append({"name": name, "layer": record.get("layer") or "MantisCAD BRep",
                       "geometry": {"kind": "curve", "curve": nurbs_curve_data(spline)}})
    return {"objects": output, "warnings": warnings}


def remove_surface_knots(inputs, parameters, warnings, document):
    face, surface = standalone_nurbs_face(inputs, warnings, document, "Remove Surface Knots")
    direction = parameters.get("iso_direction", "both")
    if direction not in ("u", "v", "both"):
        raise BridgeError("Knot direction must be U, V, or both")
    tolerance = number(parameters.get("tolerance", 1e-5), "knot removal tolerance", positive=True)
    u0, u1, v0, v1 = surface.Bounds()
    axes = (("u", u0, u1, surface.UKnots, surface.UMultiplicity, surface.RemoveUKnot),
            ("v", v0, v1, surface.VKnots, surface.VMultiplicity, surface.RemoveVKnot))
    for axis, start, end, knots, multiplicity, remove in axes:
        if direction not in (axis, "both"):
            continue
        normalized = number(parameters.get(axis, .5), f"normalized {axis.upper()} knot parameter")
        if not 0 < normalized < 1:
            raise BridgeError(f"The {axis.upper()} knot parameter must be strictly between 0 and 1")
        knot = nearest_interior_knot(knots(), start, end, normalized)
        if knot is None:
            raise BridgeError(f"The surface has no interior {axis.upper()} knots")
        if not remove(knot, multiplicity(knot) - 1, tolerance):
            raise BridgeError(f"The nearest {axis.upper()} knot cannot be removed within the requested tolerance")
    return refined_nurbs_result(face, surface, inputs[0], parameters, warnings)


def reorient_surface(inputs, parameters, warnings, document):
    face, surface = standalone_nurbs_face(inputs, warnings, document, "Surface Direction")
    direction = parameters.get("surface_direction", "reverse_u")
    operations = {"reverse_u": surface.UReverse, "reverse_v": surface.VReverse,
                  "swap_uv": surface.ExchangeUV, "flip_normal": None}
    if not isinstance(direction, str) or direction not in operations:
        raise BridgeError("Surface Direction requires Reverse U, Reverse V, Swap U and V, or Flip Normal")
    change = operations[direction]
    if change is not None:
        change()
    # A parameter reversal or exchange flips the cross product of the tangents.
    # Reversing the face preserves its normal in those modes and flips it in Flip Normal mode.
    face.Reverse()
    return refined_nurbs_result(face, surface, inputs[0], parameters, warnings)


def surface_input_points(inputs, operation):
    points = []
    for record in inputs:
        geometry = record.get("geometry", {})
        if geometry.get("kind") != "point":
            raise BridgeError(f"{operation} requires point objects")
        points.append(gp_Pnt(*xyz(geometry["point"])))
    return points


def surface_from_corners(inputs):
    if len(inputs) not in (3, 4):
        raise BridgeError("Surface from Corners requires three or four points")
    corners = surface_input_points(inputs, "Surface from Corners")
    tolerance = Precision.Confusion_s()
    if any(a.Distance(b) <= tolerance for a, b in combinations(corners, 2)):
        raise BridgeError("The surface corners must be distinct")
    edges = [BRepBuilderAPI_MakeEdge(a, b).Edge() for a, b in zip(corners, corners[1:] + corners[:1])]
    if len(edges) == 4:
        for a, b in ((edges[0], edges[2]), (edges[1], edges[3])):
            distance = BRepExtrema_DistShapeShape(a, b)
            if not distance.IsDone() or distance.Value() <= tolerance:
                raise BridgeError("The surface corners must follow a boundary without crossing edges")

    wire_builder = BRepBuilderAPI_MakeWire()
    for edge in edges:
        wire_builder.Add(edge)
    if not wire_builder.IsDone():
        raise BridgeError("OpenCascade could not connect the surface corners")
    wire = wire_builder.Wire()
    if BRepBuilderAPI_FindPlane(wire, tolerance).Found():
        face = BRepBuilderAPI_MakeFace(wire, True)
    elif len(corners) == 4:
        net = TColgp_Array2OfPnt(1, 2, 1, 2)
        for (u, v), point in zip(((1, 1), (2, 1), (2, 2), (1, 2)), corners):
            net.SetValue(u, v, point)
        surface = GeomConvert.SurfaceToBSplineSurface_s(Geom_BezierSurface(net))
        face = BRepBuilderAPI_MakeFace(surface, tolerance)
    else:
        raise BridgeError("The three corners must enclose a nonzero area")
    if not face.IsDone() or surface_area(face.Face()) <= tolerance**2:
        raise BridgeError("The corners must enclose a surface with nonzero area")
    return valid(face.Face())


def ordered_point_grid(inputs, parameters, operation):
    counts = parameters.get("counts", [4, 4])
    if not isinstance(counts, list) or len(counts) != 2 or any(type(count) is not int or count < 2 for count in counts):
        raise BridgeError(f"{operation} requires at least two points in each direction")
    nu, nv = counts
    if len(inputs) != nu * nv:
        raise BridgeError(f"Select {nu * nv} points for the {nu} by {nv} grid")
    points = surface_input_points(inputs, operation)
    grid = TColgp_Array2OfPnt(1, nu, 1, nv)
    for index, point in enumerate(points):
        v, u = divmod(index, nu)
        grid.SetValue(u + 1, v + 1, point)
    return grid, counts


def natural_surface_face(surface, source):
    tolerance = Precision.Confusion_s()
    face = BRepBuilderAPI_MakeFace(surface, tolerance)
    if not face.IsDone() or surface_area(face.Face()) <= tolerance**2:
        raise BridgeError(f"{source} must enclose a surface with nonzero area")
    return valid(face.Face())


def surface_control_point_grid(inputs, parameters):
    poles, counts = ordered_point_grid(inputs, parameters, "Control Point Grid")
    degrees = parameters.get("degrees", [min(3, count - 1) for count in counts])
    maximum = Geom_BSplineSurface.MaxDegree_s()
    if not isinstance(degrees, list) or len(degrees) != 2 or any(
            type(degree) is not int or not 1 <= degree <= min(maximum, count - 1)
            for count, degree in zip(counts, degrees)):
        raise BridgeError("Each grid degree must be a positive integer below its control-point count")

    def clamped_knots(count, degree):
        spans = count - degree
        return spline_knots([0.] * (degree + 1) + [i / spans for i in range(1, spans)] + [1.] * (degree + 1))

    nu, nv = counts
    pu, pv = degrees
    uk, um = clamped_knots(nu, pu)
    vk, vm = clamped_knots(nv, pv)
    surface = Geom_BSplineSurface(poles, uk, vk, um, vm, pu, pv, False, False)
    return natural_surface_face(surface, "The grid")


def surface_through_point_grid(inputs, parameters):
    points, _ = ordered_point_grid(inputs, parameters, "Surface through Point Grid")
    interpolation = GeomAPI_PointsToBSplineSurface()
    interpolation.Interpolate(points, Approx_IsoParametric)
    if not interpolation.IsDone():
        raise BridgeError("OpenCascade could not interpolate the point grid")
    return natural_surface_face(interpolation.Surface(), "The grid")


def extract_isocurves(inputs, parameters, warnings, document):
    if len(inputs) != 1:
        raise BridgeError("ExtractIsocurve requires one B-rep object")
    direction = parameters.get("iso_direction", "both")
    if direction not in ("u", "v", "both"):
        raise BridgeError("Isocurve direction must be U, V, or both")
    ignore_trims = parameters.get("ignore_trims", False)
    if type(ignore_trims) is not bool:
        raise BridgeError("Ignore trims must be a boolean")
    face = indexed_face(inputs[0], parameters, warnings, document, "ExtractIsocurve")
    surface = BRep_Tool.Surface_s(face)
    bounds = BRepTools.UVBounds_s(face)
    if ignore_trims:
        bounds = tuple(fallback if Precision.IsInfinite_s(limit) else limit
                       for limit, fallback in zip(surface.Bounds(), bounds))
    u0, u1, v0, v1 = bounds
    objects = []
    for axis, iso, low, high in (("u", surface.VIso, u0, u1), ("v", surface.UIso, v0, v1)):
        if direction not in (axis, "both"):
            continue
        opposite, first, last = ("v", v0, v1) if axis == "u" else ("u", u0, u1)
        parameter = number(parameters.get(opposite, .5), f"normalized {opposite.upper()}")
        if not 0 <= parameter <= 1:
            raise BridgeError("Normalized UV parameters must be between 0 and 1")
        edge_builder = BRepBuilderAPI_MakeEdge(iso(first + (last - first) * parameter), low, high)
        result = edge_builder.Edge() if edge_builder.IsDone() else None
        length = GProp_GProps()
        if result is not None:
            BRepGProp.LinearProperties_s(result, length)
        if result is None or length.Mass() <= Precision.Confusion_s():
            warnings.append(f"The {axis.upper()} isocurve collapses at this parameter")
            continue
        if not ignore_trims:
            common = BRepAlgoAPI_Common(face, result)
            if not common.IsDone():
                raise BridgeError(f"OpenCascade could not trim the {axis.upper()} isocurve")
            result = common.Shape()
        for geometry in intersection_geometry(result, warnings):
            if geometry["kind"] == "curve":
                objects.append({"name": f"{axis.upper()} isocurve", "layer": "MantisCAD BRep", "geometry": geometry})
                if len(objects) > 10000:
                    raise BridgeError("ExtractIsocurve exceeds the result geometry limit")
    if not objects:
        raise BridgeError("No usable isocurve remained at the selected parameters")
    return {"objects": objects, "warnings": warnings}


def untrim_face_holes(inputs, parameters, warnings, document):
    if len(inputs) != 1:
        raise BridgeError("Untrim Holes requires one B-rep object")
    face = indexed_face(inputs[0], parameters, warnings, document, "Untrim Holes")
    outer = BRepTools.OuterWire_s(face)
    holes = [wire for wire in explore(face, TopAbs_WIRE) if not wire.IsSame(outer)]
    if not holes:
        raise BridgeError("The selected face has no interior trim boundaries")
    indices = parameters.get("holes", [])
    if not isinstance(indices, list) or any(type(index) is not int or not 0 <= index < len(holes) for index in indices):
        raise BridgeError(f"Hole indices must identify the target face's {len(holes)} interior boundaries")
    keep_trims = parameters.get("keep_trim_curves", False)
    if type(keep_trims) is not bool:
        raise BridgeError("Keep removed trim curves must be a boolean")
    selected = sorted(set(indices)) if indices else range(len(holes))
    reshaper = BRepTools_ReShape()
    for index in selected:
        reshaper.Remove(holes[index])
    result = valid(reshaper.Apply(face))
    objects = [shape_record(result, "Untrimmed face", parameters.get("deflection", 0.05))]
    if keep_trims:
        for index in selected:
            curves = border_curve_parts(holes[index], True, warnings)
            for curve in curves:
                objects.append({"name": f"Removed trim {index}", "layer": "MantisCAD BRep",
                                "geometry": {"kind": "curve", "curve": curve}})
                if len(objects) > 10000:
                    raise BridgeError("Untrim Holes exceeds the result geometry limit")
    return {"objects": objects, "warnings": warnings, "metrics": metrics(result)}


def axis_range(shape, direction):
    bounds = Bnd_Box()
    BRepBndLib.Add_s(shape, bounds, False)
    limits = bounds.Get()
    extents = [(a * axis, b * axis) for a, b, axis in
               zip(limits[:3], limits[3:], (direction.X(), direction.Y(), direction.Z()))]
    return math.fsum(map(min, extents)), math.fsum(map(max, extents))


def surface_regions(shape, separators):
    faces = list(explore(shape, TopAbs_FACE))
    edge_map = TopTools_IndexedMapOfShape()
    owners, adjacent = {}, [set() for _ in faces]
    for index, face in enumerate(faces):
        for edge in unique_edges(face):
            if separators.Contains(edge) or BRep_Tool.Degenerated_s(edge):
                continue
            key = edge_map.Add(edge)
            neighbor = owners.setdefault(key, index)
            if neighbor != index:
                adjacent[index].add(neighbor)
                adjacent[neighbor].add(index)

    visited, parts = set(), []
    for index in range(len(faces)):
        if index in visited:
            continue
        members, pending = [], [index]
        visited.add(index)
        while pending:
            current = pending.pop()
            members.append(faces[current])
            for neighbor in sorted(adjacent[current]):
                if neighbor not in visited:
                    visited.add(neighbor)
                    pending.append(neighbor)
        if len(members) == 1:
            parts.append(members[0])
        else:
            shell = TopoDS_Shell()
            builder = BRep_Builder()
            builder.MakeShell(shell)
            for face in members:
                builder.Add(shell, face)
            shell.Closed(BRep_Tool.IsClosed_s(shell))
            parts.append(valid(shell))
    return parts


def extract_brep_faces(inputs, parameters, warnings, document):
    if len(inputs) != 1:
        raise BridgeError("ExtractSrf requires one B-rep object")
    source = shape_from_record(inputs[0], warnings, document)
    faces = list(explore(source, TopAbs_FACE))
    if not faces:
        raise BridgeError("The selected B-rep has no faces to extract")
    indices = parameters.get("faces", [])
    if not isinstance(indices, list) or any(type(index) is not int or not 0 <= index < len(faces) for index in indices):
        raise BridgeError(f"Face indices must identify one or more of the target's {len(faces)} faces")
    copy = parameters.get("copy", True)
    if type(copy) is not bool:
        raise BridgeError("Copy faces must be a boolean")
    selected = sorted(set(indices)) if indices else range(len(faces))
    extracted = [(faces[index], f"Extracted face {index}") for index in selected]
    results = extracted.copy()
    if not copy:
        removed, separators = TopTools_IndexedMapOfShape(), TopTools_IndexedMapOfShape()
        for face, _ in extracted:
            removed.Add(face)
        remaining = []
        for part in shape_parts(source):
            members = list(explore(part, TopAbs_FACE))
            kept = [face for face in members if not removed.Contains(face)]
            if len(kept) == len(members):
                remaining.append(part)
            elif kept:
                remaining.extend(surface_regions(compound(kept), separators))
        results.extend((part, f"Remaining B-rep {index}") for index, part in enumerate(remaining, 1))
    if len(results) > 10000:
        raise BridgeError("ExtractSrf exceeds the result geometry limit")
    deflection = parameters.get("deflection", 0.05)
    layer = inputs[0].get("layer") or "MantisCAD BRep"
    objects = [dict(shape_record(part, name, deflection), layer=layer) for part, name in results]
    return {"objects": objects, "warnings": warnings, "metrics": metrics(compound(part for part, _ in results))}


def split_surface_curves(inputs, parameters, warnings, document):
    import rhino_bridge

    curves, surfaces = [], []
    for record in inputs:
        if record["geometry"].get("kind") == "curve":
            curves.append(record["geometry"]["curve"])
        else:
            surfaces.append(record)
    if len(surfaces) != 1 or not 1 <= len(curves) <= 63:
        raise BridgeError("Split with curves requires one open B-rep and 1–63 cutting curves")
    source = shape_from_record(surfaces[0], warnings, document)
    if next(explore(source, TopAbs_SOLID), None) is not None or next(explore(source, TopAbs_FACE), None) is None:
        raise BridgeError("Select an open B-rep surface or polysurface to split")
    axis = gp_Dir(*xyz(vector(parameters.get("direction", Z))))
    direction = gp_Vec(axis)
    scale = rhino_bridge.unit_scale_to_mm(document, warnings)
    target_min, target_max = axis_range(source, axis)
    targets, tools = TopTools_ListOfShape(), TopTools_ListOfShape()
    targets.Append(source)
    for index, curve in enumerate(curves, 1):
        wire = curve_wire(curve, scale)
        curve_min, curve_max = axis_range(wire, axis)
        gap = max(1e-5, (target_max - target_min) * 1e-6,
                  *(64 * math.ulp(value) for value in (target_min, target_max, curve_min, curve_max)))
        shift = target_min - curve_max - gap
        length = target_max - (curve_min + shift) + gap
        transform = gp_Trsf()
        transform.SetTranslation(direction.Multiplied(shift))
        wire = BRepBuilderAPI_Transform(wire, transform, True).Shape()
        try:
            prism = BRepPrimAPI_MakePrism(wire, direction.Multiplied(length), True, True)
            tool = prism.Shape()
        except RuntimeError as error:
            raise BridgeError(f"Curve {index} could not create a cutting surface in that direction") from error
        if not prism.IsDone() or next(explore(tool, TopAbs_FACE), None) is None:
            raise BridgeError(f"Curve {index} could not create a cutting surface in that direction")
        tools.Append(valid(tool))

    splitter = BRepAlgoAPI_Splitter()
    splitter.SetArguments(targets)
    splitter.SetTools(tools)
    splitter.SetNonDestructive(True)
    splitter.SetRunParallel(False)
    splitter.Build()
    if not splitter.IsDone():
        raise BridgeError("OpenCascade could not split the surface with those curves")
    separators = TopTools_IndexedMapOfShape()
    original_regions = [region for part in shape_parts(source) for region in surface_regions(part, separators)]
    for edge in splitter.SectionEdges():
        separators.Add(edge)
    parts = [region for part in shape_parts(valid(splitter.Shape())) for region in surface_regions(part, separators)]
    if len(parts) <= len(original_regions):
        raise BridgeError("The projected curves did not divide the B-rep into separate pieces")
    deflection = parameters.get("deflection", 0.05)
    objects = [shape_record(part, f"Split surface {index}", deflection) for index, part in enumerate(parts, 1)]
    return {"objects": objects, "warnings": warnings, "metrics": metrics(compound(parts))}


def drawing_curve_key(edge, curve):
    def point_key(p):
        return tuple(round(value, 7) for value in xyz(p))

    if "Line" in curve:
        return ("line", *sorted(point_key(p) for p in curve["Line"].values()))
    adaptor = BRepAdaptor_Curve(edge)
    if adaptor.GetType() == GeomAbs_Circle and adaptor.IsClosed():
        circle = adaptor.Circle()
        center = circle.Location()
        return ("circle", *(round(value, 7) for value in
                            (center.X(), center.Y(), center.Z(), circle.Radius())))
    spline = curve["Nurbs"]
    poles = tuple(point_key(p) for p in spline["control_points"])
    weights = tuple(round(weight, 12) for weight in spline["weights"])
    knots = tuple(round(knot, 12) for knot in spline["knots"])
    reversed_knots = tuple(round(1 - knot, 12) for knot in reversed(knots))
    signature = min((poles, weights, knots), (poles[::-1], weights[::-1], reversed_knots))
    return ("nurbs", spline["degree"], signature)


def make_brep_drawing(inputs, parameters, warnings, document):
    import rhino_bridge

    if not 1 <= len(inputs) <= 64:
        raise BridgeError("Make2D requires 1–64 B-rep objects")
    plane = parameters.get("view_plane", {})
    if not isinstance(plane, dict):
        raise BridgeError("The Make2D projection plane must be an object")
    scale = rhino_bridge.unit_scale_to_mm(document, warnings)
    origin = gp_Pnt(*(value * scale for value in xyz(point(plane.get("origin", ZERO)))))
    direction = gp_Dir(*xyz(vector(plane.get("normal", Z))))
    horizontal = gp_Dir(*xyz(vector(plane.get("x_axis", {"x": 1, "y": 0, "z": 0}))))
    if direction.IsParallel(horizontal, 1e-7):
        raise BridgeError("The Make2D horizontal axis cannot be parallel to the view direction")
    hidden = parameters.get("hidden_lines", False)
    tangent = parameters.get("tangent_edges", False)
    if type(hidden) is not bool or type(tangent) is not bool:
        raise BridgeError("Make2D line visibility options must be boolean")
    shapes = [shape_from_record(record, warnings, document) for record in inputs]
    if any(next(explore(shape, TopAbs_FACE), None) is None for shape in shapes):
        raise BridgeError("Make2D requires B-rep objects with surfaces")
    algorithm = HLRBRep_Algo()
    algorithm.Projector(HLRAlgo_Projector(gp_Ax2(origin, direction, horizontal)))
    algorithm.Add(compound(shapes), 0)
    algorithm.Update()
    algorithm.Hide()

    drawing = HLRBRep_HLRToShape(algorithm)
    visible = [drawing.VCompound(), drawing.OutLineVCompound()]
    obscured = [drawing.HCompound(), drawing.OutLineHCompound()] if hidden else []
    if tangent:
        visible.append(drawing.Rg1LineVCompound())
        if hidden:
            obscured.append(drawing.Rg1LineHCompound())
    objects, layers, seen = [], {}, set()
    for name, shapes, color in (("Visible", visible, None), ("Hidden", obscured, [135, 145, 160])):
        layer = f"Make2D::{name}"
        for shape in shapes:
            if shape.IsNull():
                continue
            if not BRepLib.BuildCurves3d_s(shape):
                raise BridgeError("OpenCascade could not recover the projected drawing curves")
            for edge in unique_edges(shape):
                if BRep_Tool.Degenerated_s(edge):
                    continue
                curve = duplicate_edge_curve(edge)
                key = drawing_curve_key(edge, curve)
                if key in seen:
                    continue
                seen.add(key)
                layers[layer] = {"color": color, "visible": True}
                objects.append({"name": f"{name} drawing curve", "layer": layer,
                                "geometry": {"kind": "curve", "curve": curve}})
                if len(objects) > 10000:
                    raise BridgeError("Make2D exceeds the drawing curve limit")
    if not objects:
        raise BridgeError("The selected B-reps produced no drawing from this direction")
    return {"objects": objects, "warnings": warnings,
            "document": {"units": 2, "format": "Make2D", "model_layer_styles": layers}}


def section_geometry(shape, plane, warnings):
    section = BRepAlgoAPI_Section(shape, plane, False)
    section.SetRunParallel(False)
    section.Approximation(True)
    section.Build()
    if not section.IsDone():
        raise BridgeError("OpenCascade could not intersect the B-rep with the section plane")
    return intersection_geometry(section.Shape(), warnings)


def intersection_geometry(result, warnings):
    edges, wires = TopTools_HSequenceOfShape(), TopTools_HSequenceOfShape()
    endpoints = TopTools_IndexedMapOfShape()
    for edge in unique_edges(result):
        if not BRep_Tool.Degenerated_s(edge):
            edges.Append(edge)
            TopExp.MapShapes_s(edge, TopAbs_VERTEX, endpoints)
    ShapeAnalysis_FreeBounds.ConnectEdgesToWires_s(edges, 1e-7, True, wires)
    for index in range(1, wires.Length() + 1):
        wire = TopoDS.Wire_s(wires.Value(index))
        for curve in border_curve_parts(wire, BRep_Tool.IsClosed_s(wire), warnings):
            yield {"kind": "curve", "curve": curve}

    vertices = TopTools_IndexedMapOfShape()
    TopExp.MapShapes_s(result, TopAbs_VERTEX, vertices)
    for index in range(1, vertices.Extent() + 1):
        vertex = vertices.FindKey(index)
        if not endpoints.Contains(vertex):
            point = BRep_Tool.Pnt_s(TopoDS.Vertex_s(vertex))
            yield {"kind": "point", "point": {"x": point.X(), "y": point.Y(), "z": point.Z()}}


def intersect_objects(inputs, warnings, document):
    import rhino_bridge

    if not 2 <= len(inputs) <= 32:
        raise BridgeError("Intersect requires 2–32 curves or B-rep objects")
    targets = []
    for index, record in enumerate(inputs, 1):
        geometry = record["geometry"]
        if geometry.get("kind") == "curve":
            scale = rhino_bridge.unit_scale_to_mm(document, warnings)
            shape = curve_wire(geometry["curve"], scale)
        else:
            shape = shape_from_record(record, warnings, document)
        bounds = Bnd_Box()
        BRepBndLib.Add_s(shape, bounds, False)
        targets.append((record.get("name") or str(index), shape, bounds))

    objects = []
    for (first_name, first, first_bounds), (second_name, second, second_bounds) in combinations(targets, 2):
        if first_bounds.IsOut(second_bounds):
            continue
        section = BRepAlgoAPI_Section(first, second, False)
        section.SetRunParallel(False)
        section.Approximation(True)
        section.Build()
        name = f"Intersection {first_name} × {second_name}"[:1024]
        if not section.IsDone():
            raise BridgeError(f"OpenCascade could not compute {name}")
        for geometry in intersection_geometry(section.Shape(), warnings):
            objects.append({"name": name, "layer": "MantisCAD BRep", "geometry": geometry})
            if len(objects) > 10000:
                raise BridgeError("Intersect exceeds the result geometry limit")
    if not objects:
        raise BridgeError("The selected objects did not intersect")
    return {"objects": objects, "warnings": warnings}


def section_breps(inputs, parameters, warnings, document, contour):
    if not 1 <= len(inputs) <= 64:
        raise BridgeError("Section and Contour require 1–64 B-rep objects")
    origin = gp_Pnt(*xyz(point(parameters.get("origin", ZERO))))
    normal = gp_Dir(*xyz(vector(parameters.get("direction", Z))))
    direction = gp_Vec(normal)
    location = gp_Vec(gp_Pnt(), origin).Dot(direction)
    tolerance = 1e-7
    targets = []
    for record in inputs:
        target = shape_from_record(record, warnings, document)
        if next(explore(target, TopAbs_FACE), None) is None:
            raise BridgeError("Section and Contour require B-rep objects with faces")
        targets.append((target, axis_range(target, normal)))
    if contour:
        spacing = number(parameters.get("spacing", 1), "contour spacing", positive=True)
        lower = (min(bounds[0] for _, bounds in targets) - location - tolerance) / spacing
        upper = (max(bounds[1] for _, bounds in targets) - location + tolerance) / spacing
        if not math.isfinite(lower) or not math.isfinite(upper) or upper - lower >= 65:
            raise BridgeError("Contour exceeds the limit of 64 planes. Increase spacing")
        first, last = math.ceil(lower), math.floor(upper)
        if last - first >= 64:
            raise BridgeError("Contour exceeds the limit of 64 planes. Increase spacing")
        offsets = [index * spacing for index in range(first, last + 1)]
    else:
        offsets = [0.]

    objects = []
    for offset in offsets:
        plane = gp_Pln(origin.Translated(direction.Multiplied(offset)), normal)
        name = f"Contour {offset:g}" if contour else "B-rep section"
        level = location + offset
        for target, (lower, upper) in targets:
            if not lower - tolerance <= level <= upper + tolerance:
                continue
            for geometry in section_geometry(target, plane, warnings):
                objects.append({"name": name, "layer": "MantisCAD BRep", "geometry": geometry})
                if len(objects) > 10000:
                    raise BridgeError("Section or Contour exceeds the result geometry limit")
    if not objects:
        raise BridgeError("The cutting planes did not intersect any selected B-rep")
    return {"objects": objects, "warnings": warnings}


def shape_record(shape, name, deflection=0.05):
    valid(shape)
    source = encode_shape(shape)  # Excludes triangulations; exact B-rep stays compact.
    return {"name": name, "layer": "MantisCAD BRep", "geometry": {"kind": "mesh", "mesh": tessellate(shape, deflection)},
            "source": {"format": "ocp-brep", "data": source}}


def offset_surface(record, parameters, warnings, document):
    distance = number(parameters.get("distance", 1), "offset distance")
    tolerance = number(parameters.get("tolerance", 1e-5), "offset tolerance", positive=True)
    if abs(distance) <= tolerance:
        raise BridgeError("Offset distance must be greater than the tolerance in either direction")
    joins = {"sharp": GeomAbs_Intersection, "round": GeomAbs_Arc}
    corner = parameters.get("corner", "sharp")
    if not isinstance(corner, str) or corner not in joins:
        raise BridgeError("Offset corner must be sharp or round")
    solid = parameters.get("solid", False)
    if type(solid) is not bool:
        raise BridgeError("Create solid must be a boolean")
    source = shape_from_record(record, warnings, document)
    if next(explore(source, TopAbs_FACE), None) is None:
        raise BridgeError("Select a B-rep with at least one face")

    if solid and next(explore(source, TopAbs_SOLID), None) is None:
        thickener = BRepOffsetAPI_MakeThickSolid()
        thickener.MakeThickSolidBySimple(source, distance)
        if not thickener.IsDone() or thickener.Shape().ShapeType() != TopAbs_SOLID:
            raise BridgeError("OpenCascade could not close the thickened surface. Try a smaller distance")
        result = TopoDS.Solid_s(thickener.Shape())
        if not BRepLib.OrientClosedSolid_s(result):
            raise BridgeError("The thickened surface does not enclose a solid")
        return result

    algorithm = BRepOffsetAPI_MakeOffsetShape()
    algorithm.PerformByJoin(source, distance, tolerance, BRepOffset_Skin, False, False, joins[corner], True)
    if not algorithm.IsDone():
        raise BridgeError("OpenCascade surface offset failed. Try a smaller distance or the other corner option")
    offset = algorithm.Shape()
    if not solid:
        return offset

    outer, inner = (offset, source) if distance > 0 else (source, offset)
    difference = BRepAlgoAPI_Cut(outer, inner)
    difference.SetRunParallel(False)
    difference.Build()
    if not difference.IsDone() or next(explore(difference.Shape(), TopAbs_SOLID), None) is None:
        raise BridgeError("OpenCascade could not form a solid between the original and offset shells")
    return difference.Shape()


def shell_solid(record, parameters, warnings, document):
    thickness = number(parameters.get("thickness", 1), "shell thickness", positive=True)
    tolerance = number(parameters.get("tolerance", 1e-5), "shell tolerance", positive=True)
    if thickness <= tolerance:
        raise BridgeError("Shell thickness must be greater than the tolerance")
    indices = parameters.get("faces")
    if not isinstance(indices, list) or not indices or len(indices) > 10000:
        raise BridgeError("Shell needs at least one face index to remove")
    source = shape_from_record(record, warnings, document)
    solids = list(explore(source, TopAbs_SOLID))
    if len(solids) != 1:
        raise BridgeError("Shell needs one closed solid")
    solid = TopoDS.Solid_s(solids[0])
    faces = TopTools_IndexedMapOfShape()
    TopExp.MapShapes_s(solid, TopAbs_FACE, faces)
    if sum(1 for _ in explore(source, TopAbs_FACE)) != faces.Extent():
        raise BridgeError("Shell needs one closed solid without attached surfaces")
    if any(type(index) is not int or not 0 <= index < faces.Extent() for index in indices):
        raise BridgeError("Shell face index is outside the B-rep")
    distinct = set(indices)
    if len(distinct) == faces.Extent():
        raise BridgeError("Leave at least one face in the shell")
    openings = TopTools_ListOfShape()
    for index in sorted(distinct):
        openings.Append(faces.FindKey(index + 1))
    algorithm = BRepOffsetAPI_MakeThickSolid()
    algorithm.MakeThickSolidByJoin(solid, openings, -thickness, tolerance, BRepOffset_Skin,
                                  False, False, GeomAbs_Intersection, True)
    if not algorithm.IsDone() or next(explore(algorithm.Shape(), TopAbs_SOLID), None) is None:
        raise BridgeError("OpenCascade could not form a shell. Try a smaller thickness or fewer openings")
    return algorithm.Shape()


def intersect_half_space(source, face, origin, normal, direction):
    reference = gp_Pnt(*(origin[axis] + direction * normal[axis] for axis in ("x", "y", "z")))
    half_space = BRepPrimAPI_MakeHalfSpace(face, reference).Solid()
    algorithm = BRepAlgoAPI_Common(source, half_space)
    algorithm.Build()
    if not algorithm.IsDone():
        raise BridgeError("OpenCascade plane trim failed")
    return algorithm.Shape()


def split_closed_solid(inputs, parameters, warnings, document):
    if not 2 <= len(inputs) <= 64:
        raise BridgeError("Boolean Split requires one target and 1–63 cutting solids")

    solids = []
    for record in inputs:
        source = shape_from_record(record, warnings, document)
        members = list(explore(source, TopAbs_SOLID))
        if len(members) != 1 or sum(1 for _ in explore(source, TopAbs_FACE)) != sum(
                1 for _ in explore(members[0], TopAbs_FACE)):
            raise BridgeError("Boolean Split requires one closed solid per input")
        solids.append(members[0])

    targets, cutters = TopTools_ListOfShape(), TopTools_ListOfShape()
    targets.Append(solids[0])
    for solid in solids[1:]:
        cutters.Append(solid)
    splitter = BRepAlgoAPI_Splitter()
    splitter.SetArguments(targets)
    splitter.SetTools(cutters)
    splitter.SetNonDestructive(True)
    splitter.SetRunParallel(False)
    splitter.Build()
    if not splitter.IsDone():
        raise BridgeError("OpenCascade Boolean Split failed")

    result = valid(splitter.Shape())
    pieces = list(explore(result, TopAbs_SOLID))
    if len(pieces) < 2:
        raise BridgeError("The cutting solids did not divide the target into separate pieces")
    deflection = parameters.get("deflection", 0.05)
    objects = [shape_record(piece, f"Split solid {index}", deflection)
               for index, piece in enumerate(pieces, 1)]
    return {"objects": objects, "warnings": warnings, "metrics": metrics(result)}


def shape_parts(shape):
    pending = [shape]
    while pending:
        part = pending.pop()
        if part.ShapeType() != TopAbs_COMPOUND:
            yield part
            continue
        children = TopoDS_Iterator(part)
        components = []
        while children.More():
            components.append(children.Value())
            children.Next()
        pending.extend(reversed(components))


def joined_surface_parts(shape):
    for part in shape_parts(valid(shape)):
        kind = part.ShapeType()
        if kind == TopAbs_SHELL:
            yield solid_from_shell(part) if BRep_Tool.IsClosed_s(part) else part
        elif kind == TopAbs_FACE:
            yield part
        else:
            raise BridgeError("Sewing produced a part without surfaces")


def join_open_surfaces(inputs, parameters, warnings, document):
    if not 2 <= len(inputs) <= 64:
        raise BridgeError("Join surfaces requires 2–64 open B-rep objects")
    tolerance = number(parameters.get("tolerance", 1e-5), "join tolerance", positive=True)
    shapes = [shape_from_record(record, warnings, document) for record in inputs]
    if any(next(explore(shape, TopAbs_SOLID), None) is not None or
           next(explore(shape, TopAbs_FACE), None) is None for shape in shapes):
        raise BridgeError("Select open surfaces or polysurfaces with boundary edges")
    sewing = sew_shapes(shapes, tolerance)
    if sewing.NbContigousEdges() == 0:
        raise BridgeError("No boundary edges joined at the selected tolerance")
    if sewing.NbMultipleEdges() or sewing.NbDeletedFaces():
        raise BridgeError("Join would create non-manifold edges or discard faces")

    parts = list(joined_surface_parts(sewing.SewedShape()))
    result = parts[0] if len(parts) == 1 else compound(parts)
    source_faces = sum(1 for shape in shapes for _ in explore(shape, TopAbs_FACE))
    if sum(1 for _ in explore(result, TopAbs_FACE)) != source_faces:
        raise BridgeError("Join did not preserve every input face")
    deflection = parameters.get("deflection", 0.05)
    objects = [shape_record(piece, f"Join surface result {index}", deflection)
               for index, piece in enumerate(parts, 1)]
    return {"objects": objects, "warnings": warnings, "metrics": metrics(result)}


def fillet_or_chamfer_surfaces(operation, inputs, parameters, warnings, document):
    chamfer = operation == "chamfer_surfaces"
    label = "Chamfer" if chamfer else "Fillet"
    if len(inputs) != 2:
        raise BridgeError(f"{label} Adjacent Surfaces requires two separate faces")
    shapes = [list(shape_parts(shape_from_record(record, warnings, document))) for record in inputs]
    if any(len(parts) != 1 or parts[0].ShapeType() != TopAbs_FACE for parts in shapes):
        raise BridgeError("Select two standalone B-rep faces")
    tolerance = number(parameters.get("tolerance", 1e-5), "seam tolerance", positive=True)
    trim = parameters.get("trim", True)
    if type(trim) is not bool:
        raise BridgeError("Trim must be true or false")
    sewing = sew_shapes([parts[0] for parts in shapes], tolerance)
    if sewing.NbContigousEdges() != 1 or sewing.NbMultipleEdges() or sewing.NbDeletedFaces():
        raise BridgeError("The two faces must share one boundary edge at the seam tolerance")
    shell = valid(sewing.SewedShape())
    seam = sewing.ContigousEdge(1)
    if chamfer:
        first = number(parameters.get("first_distance", 1), "first chamfer distance", positive=True)
        second = number(parameters.get("second_distance", first), "second chamfer distance", positive=True)
        source_face = shapes[0][0]
        retained = sewing.Modified(source_face) if sewing.IsModified(source_face) else source_face
        builder = BRepFilletAPI_MakeChamfer(shell)
        builder.Add(first, second, seam, TopoDS.Face_s(retained))
    else:
        radius = number(parameters.get("radius", 1), "fillet radius", positive=True)
        builder = BRepFilletAPI_MakeFillet(shell)
        builder.Add(radius, seam)
    builder.Build()
    if not builder.IsDone():
        adjustment = "smaller chamfer distances" if chamfer else "a smaller fillet radius"
        raise BridgeError(f"OpenCascade could not {label.lower()} the shared edge. Try {adjustment}")
    if trim:
        results = [valid(builder.Shape())]
    else:
        results = [valid(face) for face in builder.Generated(seam) if face.ShapeType() == TopAbs_FACE]
        if not results:
            raise BridgeError(f"OpenCascade produced no standalone {label.lower()} surface")
    deflection = parameters.get("deflection", 0.05)
    name = f"Joined surface {label.lower()}" if trim else f"{label} surface"
    objects = [shape_record(result, name, deflection) for result in results]
    input_layer = inputs[0].get("layer")
    if input_layer and input_layer == inputs[1].get("layer"):
        for record in objects:
            record["layer"] = input_layer
    result = results[0] if len(results) == 1 else compound(results)
    return {"objects": objects, "warnings": warnings, "metrics": metrics(result)}


def planar_quadrilateral(record, index, warnings, document):
    parts = list(shape_parts(shape_from_record(record, warnings, document)))
    if len(parts) != 1 or parts[0].ShapeType() != TopAbs_FACE:
        raise BridgeError("Select two standalone planar faces")
    face = TopoDS.Face_s(parts[0])
    plane = BRepAdaptor_Surface(face)
    edges = unique_edges(face)
    if (plane.GetType() != GeomAbs_Plane or len(edges) != 4 or len(list(explore(face, TopAbs_WIRE))) != 1
            or any(BRepAdaptor_Curve(edge).GetType() != GeomAbs_Line for edge in edges)):
        raise BridgeError("Each face must have one boundary made from four straight edges")
    wire = BRepTools_WireExplorer(BRepTools.OuterWire_s(face), face)
    corners, selected = [], None
    while wire.More():
        if wire.Current().IsSame(edges[index]):
            selected = len(corners)
        corners.append(BRep_Tool.Pnt_s(wire.CurrentVertex()))
        wire.Next()
    if len(corners) != 4 or selected is None:
        raise BridgeError("OpenCascade could not trace the selected boundary")
    return face, plane.Plane(), corners, selected


def connect_planar_boundary(face, plane, corners, selected, target):
    normal = gp_Vec(target.Axis().Direction().XYZ())
    moving_indices = (selected, (selected + 1) % 4)
    fixed_indices = ((selected - 1) % 4, (selected + 2) % 4)
    for moving, fixed in zip(moving_indices, fixed_indices):
        start = corners[moving]
        direction = gp_Vec(start, corners[fixed])
        denominator = direction.Dot(normal)
        if abs(denominator) <= 1e-12 * direction.Magnitude():
            raise BridgeError("A side of the selected boundary cannot reach the other face's plane")
        parameter = gp_Vec(start, target.Location()).Dot(normal) / denominator
        if parameter >= 1 - 1e-10:
            raise BridgeError("The cut would cross the opposite edge. Choose the boundary on the other side")
        result = start.Translated(direction.Multiplied(parameter))
        if not all(math.isfinite(coordinate) and abs(coordinate) <= 1e12 for coordinate in result.Coord()):
            raise BridgeError("The connected face would exceed the supported coordinate range")
        corners[moving] = result
    polygon = BRepBuilderAPI_MakePolygon()
    for point in corners:
        polygon.Add(point)
    polygon.Close()
    if not polygon.IsDone():
        raise BridgeError("The connection produced a degenerate boundary")
    builder = BRepBuilderAPI_MakeFace(polygon.Wire(), True)
    if not builder.IsDone():
        raise BridgeError("OpenCascade could not rebuild the connected face")
    result = builder.Face()
    original = plane.Axis().Direction()
    if face.Orientation() == TopAbs_REVERSED:
        original.Reverse()
    if BRepAdaptor_Surface(result).Plane().Axis().Direction().Dot(original) < 0:
        result.Reverse()
    return valid(result)


def connect_planar_surfaces(inputs, parameters, warnings, document):
    if len(inputs) != 2:
        raise BridgeError("Connect Planar Surfaces needs two standalone planar faces")
    indices = parameters.get("boundary_edges", [1, 0])
    if (not isinstance(indices, list) or len(indices) != 2
            or any(type(index) is not int or not 0 <= index < 4 for index in indices)):
        raise BridgeError("Enter one boundary edge index from 0 to 3 for each face")
    join = parameters.get("join", True)
    if type(join) is not bool:
        raise BridgeError("Join must be true or false")
    tolerance = number(parameters.get("tolerance", 1e-5), "seam tolerance", positive=True)
    first, second = (planar_quadrilateral(record, index, warnings, document)
                     for record, index in zip(inputs, indices))
    if first[1].Axis().Direction().IsParallel(second[1].Axis().Direction(), 1e-10):
        raise BridgeError("The two face planes must intersect along a line")
    adjusted = [connect_planar_boundary(*first, second[1]), connect_planar_boundary(*second, first[1])]
    sewing = sew_shapes(adjusted, tolerance)
    if not sewing.NbContigousEdges() or sewing.NbMultipleEdges() or sewing.NbDeletedFaces():
        raise BridgeError("The selected boundaries do not meet along a shared edge")
    deflection = parameters.get("deflection", 0.05)
    if join:
        result = valid(sewing.SewedShape())
        record = shape_record(result, "Connected planar surfaces", deflection)
        if inputs[0].get("layer") and inputs[0].get("layer") == inputs[1].get("layer"):
            record["layer"] = inputs[0]["layer"]
        return {"objects": [record], "warnings": warnings, "metrics": metrics(result)}
    objects = [shape_record(piece, source.get("name") or "Connected planar face", deflection)
               for piece, source in zip(adjusted, inputs)]
    for record, source in zip(objects, inputs):
        record["layer"] = source.get("layer") or record["layer"]
    return {"objects": objects, "warnings": warnings, "metrics": metrics(compound(adjusted))}


def surface_properties(shape):
    props = GProp_GProps()
    faces = []
    for face in explore(shape, TopAbs_FACE):
        surface = BRepAdaptor_Surface(TopoDS.Face_s(face))
        if (surface.GetType() == GeomAbs_SurfaceOfExtrusion and
                surface.BasisCurve().GetType() == GeomAbs_BSplineCurve):
            # The equivalent bounded spline exposes the extrusion's knot spans to the integrator.
            face = BRepBuilderAPI_NurbsConvert(face, True).Shape()
        faces.append(face)
    if faces:
        BRepGProp.SurfaceProperties_s(compound(faces), props, 1e-9, False)
    return props


def surface_area(shape):
    return surface_properties(shape).Mass()


def planar_loop(wire):
    plane = BRepBuilderAPI_FindPlane(wire)
    if not plane.Found():
        return None
    builder = BRepBuilderAPI_MakeFace(wire, True)
    if not builder.IsDone() or not BRepCheck_Analyzer(builder.Face()).IsValid():
        return None
    face = builder.Face()
    box = Bnd_Box()
    BRepBndLib.Add_s(face, box, False)
    return surface_area(face), plane.Plane().Pln(), box, face


def measurement_row(name, area, volume):
    def center(properties):
        centroid = properties.CentreOfMass()
        return {"x": centroid.X(), "y": centroid.Y(), "z": centroid.Z()}

    result = {"name": name, "area": area.Mass(), "area_centroid": center(area)}
    if volume.Mass() > 0:
        result.update(volume=volume.Mass(), volume_centroid=center(volume))
    return result


def measure_breps(inputs, parameters, warnings, document):
    import rhino_bridge

    if not 1 <= len(inputs) <= 64:
        raise BridgeError("Measure requires 1–64 B-reps or closed planar curves")
    centroid = parameters.get("centroid", "none")
    if centroid not in ("none", "area", "volume"):
        raise BridgeError("Centroid option must be none, area, or volume")
    total_area, total_volume = GProp_GProps(), GProp_GProps()
    measurements = []
    for index, record in enumerate(inputs, 1):
        geometry = record["geometry"]
        if geometry.get("kind") == "curve":
            scale = rhino_bridge.unit_scale_to_mm(document, warnings)
            wire = curve_wire(geometry["curve"], scale)
            loop = planar_loop(wire) if BRep_Tool.IsClosed_s(wire) else None
            if loop is None:
                raise BridgeError(f"Curve {index} must form a closed planar boundary")
            shape = loop[3]
        else:
            shape = shape_from_record(record, warnings, document)
        area = surface_properties(shape)
        if area.Mass() <= 0:
            raise BridgeError(f"Object {index} has no measurable area")
        solids = list(explore(shape, TopAbs_SOLID))
        for part in shape_parts(shape):
            if part.ShapeType() == TopAbs_SHELL and BRep_Tool.IsClosed_s(part):
                solids.append(solid_from_shell(part))
        volume = volume_properties(compound(solids), centroid=True) if solids else GProp_GProps()
        name = record.get("name") or f"Object {index}"
        measurements.append(measurement_row(name, area, volume))
        total_area.Add(area)
        if volume.Mass() > 0:
            total_volume.Add(volume)
    total = measurement_row("Selection total", total_area, total_volume)
    objects = []
    if centroid != "none":
        position = total.get(f"{centroid}_centroid")
        if position is None:
            warnings.append("The selection has no closed volume from which to place a centroid point")
        else:
            objects.append({"name": f"{centroid.capitalize()} centroid", "layer": "MantisCAD BRep",
                            "geometry": {"kind": "point", "point": position}})
    return {"objects": objects, "warnings": warnings,
            "measurements": {"total": total, "objects": measurements}}


def same_plane(first, second, tolerance):
    return (first.Distance(second.Location()) <= tolerance and
            first.Axis().Direction().IsParallel(second.Axis().Direction(), 1e-7))


def nest_planar_loops(loops, tolerance, allow_overlaps=False):
    parents = {}
    holes = [[] for _ in loops]
    for index, (area, plane, box, face) in enumerate(loops):
        area_tolerance = max(1e-14, area * 1e-8)
        for parent in range(index - 1, -1, -1):
            outer_area, support, outer_box, outer = loops[parent]
            if box.IsOut(outer_box) or not same_plane(support, plane, tolerance):
                continue
            common = BRepAlgoAPI_Common(outer, face)
            if not common.IsDone():
                raise BridgeError("OpenCascade could not classify coplanar boundaries")
            overlap = surface_area(common.Shape())
            if abs(overlap - area) <= area_tolerance:
                if allow_overlaps:
                    if outer_area - area <= area_tolerance:
                        continue
                    separation = BRepExtrema_DistShapeShape(BRepTools.OuterWire_s(face),
                                                              BRepTools.OuterWire_s(outer))
                    if not separation.IsDone():
                        raise BridgeError("OpenCascade could not compare nested planar boundaries")
                    if separation.Value() <= tolerance:
                        continue
                parents[index] = parent
                holes[parent].append(face)
                break
            if not allow_overlaps and overlap > area_tolerance:
                raise BridgeError("Planar cap boundaries overlap without forming nested holes")
    return parents, holes


def trim_planar_loop(face, holes):
    for hole in holes:
        cut = BRepAlgoAPI_Cut(face, hole)
        if not cut.IsDone():
            raise BridgeError("OpenCascade could not trim an inner planar boundary")
        face = cut.Shape()
    pieces = list(explore(face, TopAbs_FACE))
    if len(pieces) != 1:
        raise BridgeError("Planar boundaries could not form a single trimmed face")
    return valid(pieces[0])


def capped_openings(source, tolerance, warnings):
    free = ShapeAnalysis_FreeBounds(source, False, True, False)
    boundaries = list(explore(free.GetClosedWires(), TopAbs_WIRE))
    loops = [loop for boundary in boundaries if (loop := planar_loop(TopoDS.Wire_s(boundary))) is not None]
    loops.sort(key=lambda loop: loop[0], reverse=True)
    parents, holes = nest_planar_loops(loops, tolerance)

    caps, capped_loops = [], set()
    for index, (_, _, _, face) in enumerate(loops):
        if parents.get(index) in capped_loops:
            continue
        face = trim_planar_loop(face, holes[index])
        covered = BRepAlgoAPI_Common(source, face)
        if not covered.IsDone():
            raise BridgeError("OpenCascade could not check a cap against existing faces")
        if surface_area(covered.Shape()) <= max(1e-14, surface_area(face) * 1e-8):
            caps.append(face)
            capped_loops.add(index)
    if caps and (next(explore(free.GetOpenWires(), TopAbs_WIRE), None) is not None or
                 len(boundaries) != len(loops)):
        warnings.append("Nonplanar or open boundary loops were left uncapped")
    return caps


def cap_planar_holes(inputs, parameters, warnings, document):
    if not 1 <= len(inputs) <= 64:
        raise BridgeError("Cap Planar Holes requires 1–64 B-rep objects")
    tolerance = number(parameters.get("tolerance", 1e-5), "cap tolerance", positive=True)
    deflection = parameters.get("deflection", 0.05)
    objects, parts, unchanged = [], [], []
    for index, record in enumerate(inputs):
        source = shape_from_record(record, warnings, document)
        untouched, surfaces = [], []
        for part in shape_parts(source):
            (surfaces if part.ShapeType() in (TopAbs_SHELL, TopAbs_FACE) else untouched).append(part)
        surface = surfaces[0] if len(surfaces) == 1 else compound(surfaces)
        caps = capped_openings(surface, tolerance, warnings) if surfaces else []
        if not caps:
            unchanged.append(index)
            warnings.append(f"Object {index + 1} has no planar opening that can be capped")
            continue
        sewing = sew_shapes([*surfaces, *caps], tolerance)
        if sewing.NbMultipleEdges() or sewing.NbDeletedFaces():
            raise BridgeError("Cap Planar Holes would create non-manifold edges or discard faces")
        sewn = list(joined_surface_parts(sewing.SewedShape()))
        face_count = sum(1 for part in sewn for _ in explore(part, TopAbs_FACE))
        if face_count != len(caps) + sum(1 for _ in explore(surface, TopAbs_FACE)):
            raise BridgeError("Cap Planar Holes did not preserve every face")
        free_edges = TopTools_IndexedMapOfShape()
        for edge_index in range(1, sewing.NbFreeEdges() + 1):
            free_edges.Add(sewing.FreeEdge(edge_index))
        for cap in caps:
            joined = sewing.Modified(cap) if sewing.IsModified(cap) else cap
            if any(free_edges.Contains(edge) for edge in unique_edges(joined)):
                raise BridgeError("A planar cap could not be joined to its entire opening")
        result_parts = [*untouched, *sewn]
        result = result_parts[0] if len(result_parts) == 1 else compound(result_parts)
        name = record.get("name") or f"B-rep {index + 1}"
        objects.append(shape_record(result, f"Capped {name}"[:1024], deflection))
        parts.append(result)
    if not objects:
        raise BridgeError("The selected objects have no planar opening that can be capped")
    return {"objects": objects, "unchanged_objects": unchanged, "warnings": warnings,
            "metrics": metrics(compound(parts))}


def profile_edges(curve):
    polyline = curve.TryGetPolyline()
    if polyline is None:
        yield rhino_edge(curve)
        return
    for first, second in pairwise(polyline):
        if first.DistanceTo(second) > 0:
            start = gp_Pnt(first.X, first.Y, first.Z)
            end = gp_Pnt(second.X, second.Y, second.Z)
            yield BRepBuilderAPI_MakeEdge(start, end).Edge()


def curve_wire(value, scale):
    import rhino_bridge
    rhino = rhino_bridge.rhino
    curve = rhino_bridge.curve_to_rhino(value)
    if scale != 1 and not curve.Transform(rhino.Transform.Scale(rhino.Point3d(0, 0, 0), scale)):
        raise BridgeError("Curve profile could not be scaled to millimeters")
    if isinstance(curve, rhino.PolyCurve):
        segments = (curve.SegmentCurve(index) for index in range(curve.SegmentCount))
    else:
        segments = (curve,)
    wire = BRepBuilderAPI_MakeWire()
    for segment in segments:
        for edge in profile_edges(segment):
            wire.Add(edge)
            if not wire.IsDone():
                raise BridgeError("Profile edges do not form a connected wire")
    if not wire.IsDone():
        raise BridgeError("Curve profile has no usable edges")
    result = wire.Wire()
    if BRep_Tool.IsClosed_s(result) != curve.IsClosed:
        raise BridgeError("Curve profile closure could not be preserved")
    return result


def planar_surfaces(inputs, parameters, warnings, document):
    import rhino_bridge

    if not 1 <= len(inputs) <= 32:
        raise BridgeError("PlanarSrf requires 1–32 closed planar boundary curves")
    tolerance = number(parameters.get("tolerance", 1e-7), "planar tolerance", positive=True)
    scale = rhino_bridge.unit_scale_to_mm(document, warnings)
    loops = []
    for index, record in enumerate(inputs, 1):
        geometry = record["geometry"]
        if geometry.get("kind") != "curve":
            raise BridgeError("PlanarSrf requires closed planar boundary curves")
        wire = curve_wire(geometry["curve"], scale)
        loop = planar_loop(wire) if BRep_Tool.IsClosed_s(wire) else None
        if loop is None:
            raise BridgeError(f"Boundary {index} must be closed, planar and non-self-intersecting")
        if loops and not same_plane(loops[0][1], loop[1], tolerance):
            raise BridgeError("PlanarSrf boundaries must lie in the same plane")
        loops.append(loop)
    loops.sort(key=lambda loop: loop[0], reverse=True)
    parents, holes = nest_planar_loops(loops, tolerance, allow_overlaps=True)
    filled, faces = set(), []
    for index, (_, _, _, face) in enumerate(loops):
        if parents.get(index) not in filled:
            filled.add(index)
            faces.append(trim_planar_loop(face, holes[index]))
    deflection = parameters.get("deflection", 0.05)
    objects = [shape_record(face, f"Planar surface {index}", deflection) for index, face in enumerate(faces, 1)]
    return {"objects": objects, "warnings": warnings, "metrics": metrics(compound(faces))}


def loft_profiles(inputs, parameters, warnings, document):
    import rhino_bridge
    if not 2 <= len(inputs) <= 64:
        raise BridgeError("Loft requires 2–64 ordered profiles")
    tolerance = number(parameters.get("tolerance", 1e-5), "loft tolerance", positive=True)
    solid = parameters.get("solid", False)
    ruled = parameters.get("ruled", False)
    if type(solid) is not bool or type(ruled) is not bool:
        raise BridgeError("Loft solid and straight sections options must be boolean")
    scale = rhino_bridge.unit_scale_to_mm(document, warnings)
    builder = BRepOffsetAPI_ThruSections(solid, ruled, tolerance)
    builder.CheckCompatibility(True)
    builder.SetMutableInput(False)
    closed = None
    for index, record in enumerate(inputs):
        geometry = record["geometry"]
        kind = geometry.get("kind")
        if kind == "point" and index in (0, len(inputs) - 1):
            position = gp_Pnt(*(value * scale for value in xyz(geometry["point"])))
            builder.AddVertex(BRepBuilderAPI_MakeVertex(position).Vertex())
        elif kind == "curve":
            wire = curve_wire(geometry["curve"], scale)
            wire_closed = BRep_Tool.IsClosed_s(wire)
            if closed is not None and closed != wire_closed:
                raise BridgeError("Loft profiles must all be open or all be closed")
            closed = wire_closed
            builder.AddWire(wire)
        else:
            raise BridgeError("Loft needs curves and optional points at either end")
    if closed is None:
        raise BridgeError("Loft needs at least one profile curve")
    if solid and not closed:
        raise BridgeError("A capped loft requires closed profile curves")
    builder.Build()
    if not builder.IsDone():
        raise BridgeError("OpenCascade could not loft the ordered profiles")
    result = valid(builder.Shape())
    if solid and next(explore(result, TopAbs_SOLID), None) is None:
        raise BridgeError("OpenCascade could not form a closed loft solid")
    return result


def capped_profile(wire, solid, index, warnings):
    if solid and BRep_Tool.IsClosed_s(wire):
        face = BRepBuilderAPI_MakeFace(wire, True)
        if face.IsDone():
            return valid(face.Face()), True
        warnings.append(f"Profile {index} is not planar. Its result has open ends.")
    return wire, False


def extrude_curves(inputs, parameters, warnings, document):
    import rhino_bridge
    if not 1 <= len(inputs) <= 64:
        raise BridgeError("Extrude requires 1–64 profile curves")
    distance = number(parameters.get("distance", 10), "extrusion distance")
    if abs(distance) < 1e-12:
        raise BridgeError("Extrusion distance must not be zero")
    direction = vector(parameters.get("direction", Z))
    solid = parameters.get("solid", False)
    both_sides = parameters.get("both_sides", False)
    if type(solid) is not bool or type(both_sides) is not bool:
        raise BridgeError("Extrusion cap and both sides options must be boolean")
    scale = rhino_bridge.unit_scale_to_mm(document, warnings)
    sweep = gp_Vec(*(component * distance for component in xyz(direction)))
    shift = gp_Trsf()
    if both_sides:
        shift.SetTranslation(sweep.Reversed())
        sweep.Multiply(2)

    pieces = []
    for index, record in enumerate(inputs, 1):
        geometry = record["geometry"]
        if geometry.get("kind") != "curve":
            raise BridgeError("Extrude needs curve profiles")
        wire = curve_wire(geometry["curve"], scale)
        base, capped = capped_profile(wire, solid, index, warnings)
        if both_sides:
            base = valid(BRepBuilderAPI_Transform(base, shift, True).Shape())
        prism = BRepPrimAPI_MakePrism(base, sweep, True)
        if not prism.IsDone():
            raise BridgeError(f"OpenCascade could not extrude profile {index} in this direction")
        piece = valid(prism.Shape())
        if next(explore(piece, TopAbs_FACE), None) is None:
            raise BridgeError(f"Profile {index} produced no extrusion surface")
        if capped and next(explore(piece, TopAbs_SOLID), None) is None:
            raise BridgeError(f"Profile {index} could not form a closed extrusion solid")
        pieces.append(piece)

    deflection = parameters.get("deflection", 0.05)
    objects = [shape_record(piece, f"Extruded profile {index}", deflection)
               for index, piece in enumerate(pieces, 1)]
    result = pieces[0] if len(pieces) == 1 else compound(pieces)
    return {"objects": objects, "warnings": warnings, "metrics": metrics(result)}


def revolve_curves(inputs, parameters, warnings, document):
    import rhino_bridge
    if not 1 <= len(inputs) <= 64:
        raise BridgeError("Revolve requires 1–64 profile curves")
    start = number(parameters.get("start_angle", 0), "start angle") % 360
    sweep = number(parameters.get("sweep_angle", 360), "sweep angle")
    if not 1e-9 <= abs(sweep) <= 360:
        raise BridgeError("Revolve needs a nonzero sweep of at most 360 degrees")
    solid = parameters.get("solid", False)
    if type(solid) is not bool:
        raise BridgeError("Revolve solid option must be boolean")
    origin = gp_Pnt(*xyz(point(parameters.get("origin", ZERO))))
    direction = gp_Dir(*xyz(vector(parameters.get("direction", Z))))
    axis = gp_Ax1(origin, direction)
    sweep_axis = axis if sweep > 0 else axis.Reversed()
    rotation = gp_Trsf()
    if start:
        rotation.SetRotation(axis, math.radians(start))
    scale = rhino_bridge.unit_scale_to_mm(document, warnings)

    pieces = []
    for index, record in enumerate(inputs, 1):
        geometry = record["geometry"]
        if geometry.get("kind") != "curve":
            raise BridgeError("Revolve needs curve profiles")
        wire = curve_wire(geometry["curve"], scale)
        base, capped = capped_profile(wire, solid, index, warnings)
        if start:
            base = valid(BRepBuilderAPI_Transform(base, rotation, True).Shape())
        revolved = BRepPrimAPI_MakeRevol(base, sweep_axis, math.radians(abs(sweep)), True)
        if not revolved.IsDone():
            raise BridgeError(f"OpenCascade could not revolve profile {index} around this axis")
        piece = valid(revolved.Shape())
        if next(explore(piece, TopAbs_FACE), None) is None:
            raise BridgeError(f"Profile {index} produced no revolved surface")
        if capped and next(explore(piece, TopAbs_SOLID), None) is None:
            raise BridgeError(f"Profile {index} could not form a closed revolved solid")
        pieces.append(piece)

    deflection = parameters.get("deflection", 0.05)
    objects = [shape_record(piece, f"Revolved profile {index}", deflection)
               for index, piece in enumerate(pieces, 1)]
    result = pieces[0] if len(pieces) == 1 else compound(pieces)
    return {"objects": objects, "warnings": warnings, "metrics": metrics(result)}


def sweep_transition(parameters):
    transitions = {"miter": BRepBuilderAPI_RightCorner, "round": BRepBuilderAPI_RoundCorner,
                   "transformed": BRepBuilderAPI_Transformed}
    transition = parameters.get("transition", "miter")
    if not isinstance(transition, str) or transition not in transitions:
        raise BridgeError("Sweep corner transition must be miter, round, or transformed")
    return transitions[transition]


def sweep_one_rail(inputs, parameters, warnings, document):
    import rhino_bridge
    if not 2 <= len(inputs) <= 64:
        raise BridgeError("Sweep1 requires one rail and 1–63 ordered profiles")
    rail = inputs[0]["geometry"]
    if rail.get("kind") != "curve":
        raise BridgeError("The first selected Sweep1 input must be a rail curve")
    tolerance = number(parameters.get("tolerance", 1e-5), "sweep tolerance", positive=True)
    solid = parameters.get("solid", False)
    perpendicular = parameters.get("perpendicular", False)
    if type(solid) is not bool or type(perpendicular) is not bool:
        raise BridgeError("Sweep solid and perpendicular options must be boolean")
    transition = sweep_transition(parameters)
    scale = rhino_bridge.unit_scale_to_mm(document, warnings)
    builder = BRepOffsetAPI_MakePipeShell(curve_wire(rail["curve"], scale))
    fixed_axis = parameters.get("fixed_axis")
    builder.SetMode(False if fixed_axis is None else gp_Dir(*xyz(vector(fixed_axis))))
    builder.SetTransitionMode(transition)
    builder.SetTolerance(tolerance, tolerance)

    closed = None
    for index, record in enumerate(inputs[1:], 1):
        geometry = record["geometry"]
        kind = geometry.get("kind")
        if kind == "point" and index in (1, len(inputs) - 1):
            position = gp_Pnt(*(value * scale for value in xyz(geometry["point"])))
            builder.Add(BRepBuilderAPI_MakeVertex(position).Vertex())
        elif kind == "curve":
            wire = curve_wire(geometry["curve"], scale)
            wire_closed = BRep_Tool.IsClosed_s(wire)
            if closed is not None and closed != wire_closed:
                raise BridgeError("Sweep profiles must all be open or all be closed")
            closed = wire_closed
            builder.Add(wire, False, perpendicular)
        else:
            raise BridgeError("Sweep1 needs profile curves and optional points at either end")
    if closed is None or not builder.IsReady():
        raise BridgeError("Sweep1 needs a profile curve")
    if solid and not closed:
        raise BridgeError("A capped sweep requires closed profile curves")
    builder.Build()
    if not builder.IsDone():
        raise BridgeError("OpenCascade could not sweep the selected profiles along the rail")
    if solid and not builder.MakeSolid():
        raise BridgeError("OpenCascade could not cap the sweep")
    return valid(builder.Shape())


def pipe_profile(edge, at_start, radius):
    curve = BRepAdaptor_Curve(edge)
    reversed_edge = edge.Orientation() == TopAbs_REVERSED
    parameter = curve.FirstParameter() if at_start != reversed_edge else curve.LastParameter()
    position, tangent = gp_Pnt(), gp_Vec()
    curve.D1(parameter, position, tangent)
    if tangent.Magnitude() <= Precision.Confusion_s():
        raise BridgeError("A pipe rail endpoint needs a usable tangent")
    if reversed_edge:
        tangent.Reverse()
    circle = gp_Circ(gp_Ax2(position, gp_Dir(tangent)), radius)
    return BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(circle).Edge()).Wire()


def pipe_curves(inputs, parameters, warnings, document):
    import rhino_bridge

    if not 1 <= len(inputs) <= 64:
        raise BridgeError("Pipe requires 1–64 rail curves")
    radius = number(parameters.get("radius", 1), "start radius", positive=True)
    end_radius = number(parameters.get("end_radius", radius), "end radius", positive=True)
    cap = parameters.get("cap", True)
    if type(cap) is not bool:
        raise BridgeError("Flat caps must be a boolean")
    transition = sweep_transition(parameters)
    tolerance = number(parameters.get("tolerance", 1e-5), "pipe tolerance", positive=True)
    scale = rhino_bridge.unit_scale_to_mm(document, warnings)
    parts, objects = [], []
    for index, record in enumerate(inputs, 1):
        geometry = record["geometry"]
        if geometry.get("kind") != "curve":
            raise BridgeError("Pipe needs curve rails")
        wire = curve_wire(geometry["curve"], scale)
        closed = BRep_Tool.IsClosed_s(wire)
        if closed and radius != end_radius:
            raise BridgeError(f"Closed pipe rail {index} requires a constant radius")
        path = BRepOffsetAPI_MakePipeShell(wire)
        path.SetMode(False)
        path.SetTolerance(tolerance, tolerance)
        path.SetTransitionMode(transition)
        edges = BRepTools_WireExplorer(wire)
        last = edges.Current()
        path.Add(pipe_profile(last, True, radius), False, True)
        if radius != end_radius:
            while edges.More():
                last = edges.Current()
                edges.Next()
            path.Add(pipe_profile(last, False, end_radius), False, True)
        path.Build()
        if not path.IsDone() or ((closed or cap) and not path.MakeSolid()):
            raise BridgeError(f"OpenCascade could not build pipe {index} at the requested radii")
        shape = valid(path.Shape())
        parts.append(shape)
        name = record.get("name") or f"rail {index}"
        objects.append(shape_record(shape, f"Pipe {name}"[:1024], parameters.get("deflection", 0.05)))
    return {"objects": objects, "warnings": warnings, "metrics": metrics(compound(parts))}


def open_profile_spline(data, scale, tolerance, label):
    wire = curve_wire(data, scale)
    if BRep_Tool.IsClosed_s(wire):
        raise BridgeError(f"{label} must be open curves")
    return profile_spline(wire, tolerance, label)


def profile_spline(wire, tolerance, label):
    explorer = BRepTools_WireExplorer(wire)
    spline = edge_bspline(explorer.Current())
    explorer.Next()
    if not explorer.More():
        return spline
    joined = GeomConvert_CompCurveToBSplineCurve(spline)
    while explorer.More():
        if not joined.Add(edge_bspline(explorer.Current()), tolerance, True):
            raise BridgeError(f"{label} must have connected segments")
        explorer.Next()
    return joined.BSplineCurve()


def refit_curves(inputs, parameters, warnings, document):
    import rhino_bridge

    if not inputs:
        raise BridgeError("Refit Curves requires at least one curve")
    target = parameters.get("degree", 3)
    if type(target) is not int or not 1 <= target <= 11:
        raise BridgeError("Curve refit degree must be an integer between 1 and 11")
    scale = rhino_bridge.unit_scale_to_mm(document, warnings)
    tolerance = number(parameters.get("tolerance", .01), "curve refit tolerance", positive=True) / scale
    continuity = GeomAbs_C0 if target < 3 else GeomAbs_C1
    objects = []
    deviation = 0.
    for index, record in enumerate(inputs, 1):
        name = record.get("name") or f"Curve {index}"
        geometry = record["geometry"]
        if geometry.get("kind") != "curve":
            raise BridgeError(f"{name}: Refit Curves requires curve objects")
        wire = curve_wire(geometry["curve"], 1.)
        curve = profile_spline(wire, Precision.Confusion_s(), name)
        try:
            fit = GeomConvert_ApproxCurve(curve, tolerance, continuity, 128, target)
        except RuntimeError as error:
            raise BridgeError(f"{name}: OpenCascade could not refit the curve") from error
        if not fit.IsDone() or not fit.HasResult():
            raise BridgeError(f"{name}: Refitting did not reach the requested tolerance")
        error = fit.MaxError()
        if not math.isfinite(error) or not 0 <= error <= tolerance:
            raise BridgeError(f"{name}: Refitting did not reach the requested tolerance")
        fitted = fit.Curve()
        if fitted.IsClosed() != BRep_Tool.IsClosed_s(wire) or fitted.IsRational():
            raise BridgeError(f"{name}: Refitting could not preserve the curve closure with nonrational controls")
        fitted.IncreaseDegree(target)
        objects.append({"name": name, "layer": record.get("layer") or "MantisCAD BRep",
                        "geometry": {"kind": "curve", "curve": nurbs_curve_data(fitted)}})
        deviation = max(deviation, error * scale)
    return {"objects": objects, "warnings": warnings, "metrics": {"curve_refit_deviation": deviation}}


def closest_curve_parameter(point, curve):
    first, last = curve.FirstParameter(), curve.LastParameter()
    options = [(point.Distance(curve.Value(parameter)), parameter) for parameter in (first, last)]
    projection = GeomAPI_ProjectPointOnCurve(point, curve, first, last)
    if projection.NbPoints():
        options.append((projection.LowerDistance(), projection.LowerDistanceParameter()))
    return min(options)


def boundary_curve_loop(curves, tolerance):
    first, *remaining = curves
    ordered = [first]
    while remaining:
        end = ordered[-1].EndPoint()
        matches = [(index, reverse) for index, curve in enumerate(remaining)
                   for reverse, point in enumerate((curve.StartPoint(), curve.EndPoint()))
                   if end.Distance(point) < tolerance]
        if len(matches) != 1:
            raise BridgeError("Three or four edge curves must form one closed boundary")
        index, reverse = matches[0]
        curve = remaining.pop(index)
        if reverse:
            curve.Reverse()
        ordered.append(curve)
    if ordered[-1].EndPoint().Distance(first.StartPoint()) >= tolerance:
        raise BridgeError("Three or four edge curves must form one closed boundary")
    return ordered


def surface_from_edge_curves(inputs, warnings, document):
    import rhino_bridge

    if not 2 <= len(inputs) <= 4:
        raise BridgeError("Surface from Edge Curves requires two, three, or four open curves")
    scale = rhino_bridge.unit_scale_to_mm(document, warnings)
    tolerance = Precision.Confusion_s()
    curves = []
    for record in inputs:
        geometry = record["geometry"]
        if geometry.get("kind") != "curve":
            raise BridgeError("Surface from Edge Curves requires curve objects")
        curves.append(open_profile_spline(geometry["curve"], scale, tolerance, "Edge curves"))

    if len(curves) == 2:
        first, second = curves
        start, end = first.StartPoint(), first.EndPoint()
        forward = start.Distance(second.StartPoint()) + end.Distance(second.EndPoint())
        backward = start.Distance(second.EndPoint()) + end.Distance(second.StartPoint())
        if backward < forward:
            second.Reverse()
        boundaries = curves
    else:
        boundaries = boundary_curve_loop(curves, tolerance)
        if len(boundaries) == 3:
            # Collapse the side opposite the first input curve to the third corner.
            tip = boundaries[1].EndPoint()
            knots, multiples = spline_knots([0., 0., 1., 1.])
            poles = TColgp_Array1OfPnt(1, 2)
            poles.Init(tip)
            boundaries.insert(2, Geom_BSplineCurve(poles, knots, multiples, 1))
        else:
            edges = [BRepBuilderAPI_MakeEdge(curve).Edge() for curve in boundaries]
            for first, second in ((edges[0], edges[2]), (edges[1], edges[3])):
                distance = BRepExtrema_DistShapeShape(first, second)
                if not distance.IsDone() or distance.Value() < tolerance:
                    raise BridgeError("The surface boundary cannot have crossing edges")

    try:
        surface = GeomFill_BSplineCurves(*boundaries, GeomFill_StretchStyle).Surface()
    except RuntimeError as error:
        raise BridgeError("OpenCascade could not fill the selected edge curves") from error
    face = natural_surface_face(surface, "The edge curves")
    edges = [edge_bspline(edge) for edge in unique_edges(face) if not BRep_Tool.Degenerated_s(edge)]
    for curve in curves:
        start, end = curve.FirstParameter(), curve.LastParameter()
        samples = [curve.Value(start + (end - start) * i / 8) for i in range(9)]
        for index, edge in enumerate(edges):
            if all(closest_curve_parameter(sample, edge)[0] <= tolerance for sample in samples):
                edges.pop(index)
                break
        else:
            raise BridgeError("The generated surface does not match every input edge within tolerance")
    return face


def sweep_section_frame(rails, parameters):
    first, second = rails
    u, v = parameters
    origin = first.Value(u)
    chord = gp_Vec(origin, second.Value(v))
    if chord.Magnitude() < 1e-9:
        raise BridgeError("The rails coincide at a sweep section")
    normal = chord.Crossed(first.DN(u, 1))
    if normal.Magnitude() < 1e-9:
        normal = chord.Crossed(second.DN(v, 1))
    if normal.Magnitude() < 1e-9:
        raise BridgeError("The rail tangents and the section are parallel")
    return gp_Ax3(origin, gp_Dir(normal), gp_Dir(chord)), chord.Magnitude()


def transformed_sweep_section(rails, source, stations):
    original, original_width = sweep_section_frame(rails, source[:2])
    target, width = sweep_section_frame(rails, stations)
    placement = gp_Trsf()
    placement.SetDisplacement(original, target)
    scale = gp_Trsf()
    scale.SetScale(target.Location(), width / original_width)
    scale.Multiply(placement)
    profile = source[2].Copy()
    profile.Transform(scale)
    return (*stations, profile)


def sweep_two_rails(inputs, parameters, warnings, document):
    import rhino_bridge

    if not 3 <= len(inputs) <= 64:
        raise BridgeError("Sweep2 requires two rail curves and 1–62 ordered section curves")
    tolerance = number(parameters.get("tolerance", 1e-5), "sweep tolerance", positive=True)
    scale = rhino_bridge.unit_scale_to_mm(document, warnings)
    curves = []
    for item in inputs:
        geometry = item["geometry"]
        if geometry.get("kind") != "curve":
            raise BridgeError("Sweep2 needs curves for both rails and all sections")
        curves.append(open_profile_spline(geometry["curve"], scale, tolerance, "The two rails and section profiles"))
    rails, profiles = curves[:2], curves[2:]
    sections = []
    for index, profile in enumerate(profiles, 1):
        a, b = [closest_curve_parameter(profile.StartPoint(), rail) for rail in rails]
        c, d = [closest_curve_parameter(profile.EndPoint(), rail) for rail in rails]
        if max(b[0], c[0]) <= tolerance and (max(a[0], d[0]) > tolerance or b[0] + c[0] < a[0] + d[0]):
            profile.Reverse()
            a, d = c, b
        if max(a[0], d[0]) > tolerance:
            raise BridgeError(f"Section {index} must touch both rails")
        profile.SetPole(1, rails[0].Value(a[1]))
        profile.SetPole(profile.NbPoles(), rails[1].Value(d[1]))
        sections.append([a[1], d[1], profile])

    reverse_rails = [sections[0][axis] > sections[-1][axis] for axis in range(2)]
    if len(sections) == 1:
        first, second = rails
        aligned = first.StartPoint().Distance(second.StartPoint()) + first.EndPoint().Distance(second.EndPoint())
        opposed = first.StartPoint().Distance(second.EndPoint()) + first.EndPoint().Distance(second.StartPoint())
        reverse_rails[1] = opposed < aligned
    for axis, (rail, reverse) in enumerate(zip(rails, reverse_rails)):
        if reverse:
            for section in sections:
                section[axis] = rail.ReversedParameter(section[axis])
            rail.Reverse()
    if any(a[0] >= b[0] or a[1] >= b[1] for a, b in pairwise(sections)):
        raise BridgeError("Sweep2 sections must follow the same order along both rails")

    for index, endpoint in ((0, "start"), (-1, "end")):
        station = tuple(rail.FirstParameter() if index == 0 else rail.LastParameter() for rail in rails)
        near = [rail.Value(section).Distance(rail.Value(end)) <= tolerance
                for rail, section, end in zip(rails, sections[index][:2], station)]
        if all(near):
            profile = sections[index][2]
            profile.SetPole(1, rails[0].Value(station[0]))
            profile.SetPole(profile.NbPoles(), rails[1].Value(station[1]))
            sections[index] = [*station, profile]
        elif any(near):
            raise BridgeError(f"The {endpoint} section must meet both rail ends together")
        else:
            extended = transformed_sweep_section(rails, sections[index], station)
            if index == 0:
                sections.insert(0, extended)
            else:
                sections.append(extended)

    faces = []
    for first, last in pairwise(sections):
        segments = [rail.Copy() for rail in rails]
        for axis, segment in enumerate(segments):
            segment.Segment(first[axis], last[axis])
        try:
            patch = GeomFill_BSplineCurves(segments[0], last[2], segments[1], first[2],
                                            GeomFill_StretchStyle).Surface()
        except RuntimeError as error:
            raise BridgeError("OpenCascade could not fit the rails and profiles into a sweep patch") from error
        face = BRepBuilderAPI_MakeFace(patch, tolerance)
        if not face.IsDone():
            raise BridgeError("OpenCascade could not build a face for the two-rail sweep")
        faces.append(valid(face.Face()))
    sewing = sew_shapes(faces, tolerance)
    result = valid(sewing.SewedShape())
    if sewing.NbMultipleEdges() or sewing.NbDeletedFaces() or len(list(shape_parts(result))) != 1:
        raise BridgeError("The two-rail sweep patches could not be joined")
    return result


def conical_primitive(parameters):
    axis = gp_Ax2(gp_Pnt(*xyz(parameters.get("origin", ZERO))), gp_Dir(*xyz(vector(parameters.get("direction", Z)))))
    bottom = number(parameters.get("radius", 1), "base radius", positive=True)
    top = number(parameters.get("end_radius", 0), "top radius")
    height = number(parameters.get("height", 1), "cone height", positive=True)
    solid = parameters.get("solid", True)
    if top < 0:
        raise BridgeError("Cone top radius must be zero or positive")
    if type(solid) is not bool:
        raise BridgeError("Cone caps must be a boolean")
    primitive = (BRepPrimAPI_MakeCylinder(axis, bottom, height) if top == bottom
                 else BRepPrimAPI_MakeCone(axis, bottom, top, height))
    return primitive.Shape() if solid else primitive.Face()


def toroidal_primitive(parameters):
    axis = gp_Ax2(gp_Pnt(*xyz(parameters.get("center", ZERO))), gp_Dir(*xyz(vector(parameters.get("direction", Z)))))
    major = number(parameters.get("major_radius", 3), "major radius", positive=True)
    minor = number(parameters.get("minor_radius", 1), "tube radius", positive=True)
    if minor >= major:
        raise BridgeError("Torus tube radius must be smaller than its major radius")
    return BRepPrimAPI_MakeTorus(axis, major, minor).Shape()


def brep_transform_parameters(parameters):
    action = parameters.get("transform", "move")
    transform = gp_Trsf()
    if action == "move":
        transform.SetTranslation(gp_Vec(*xyz(parameters.get("offset", ZERO))))
    elif action == "rotate":
        pivot = gp_Pnt(*xyz(parameters.get("origin", ZERO)))
        direction = gp_Dir(*xyz(vector(parameters.get("direction", Z))))
        angle = number(parameters.get("angle", 0), "rotation angle")
        transform.SetRotation(gp_Ax1(pivot, direction), math.radians(angle))
    elif action == "scale":
        pivot = xyz(parameters.get("origin", ZERO))
        factors = xyz(point(parameters.get("factors", {"x": 1, "y": 1, "z": 1}), "scale factors"))
        if min(factors) <= 0:
            raise BridgeError("Scale factors must be positive")
        x, y, z = factors
        if x == y == z:
            transform.SetScale(gp_Pnt(*pivot), x)
        else:
            matrix = gp_Mat(x, 0, 0, 0, y, 0, 0, 0, z)
            translation = gp_XYZ(*(coordinate * (1 - factor) for coordinate, factor in zip(pivot, factors)))
            return BRepBuilderAPI_GTransform, gp_GTrsf(matrix, translation)
    else:
        raise BridgeError("B-rep transform must be move, rotate, or scale")
    return BRepBuilderAPI_Transform, transform


def transform_breps(inputs, parameters, warnings, document):
    if not 1 <= len(inputs) <= 64:
        raise BridgeError("Transform requires 1–64 B-rep objects")
    constructor, transform = brep_transform_parameters(parameters)
    parts, objects = [], []
    deflection = parameters.get("deflection", 0.05)
    for index, record in enumerate(inputs, 1):
        source = shape_from_record(record, warnings, document)
        result = constructor(source, transform, True).Shape()
        parts.append(result)
        name = record.get("name") or f"B-rep {index}"
        transformed = shape_record(result, name, deflection)
        transformed["layer"] = record.get("layer") or transformed["layer"]
        objects.append(transformed)
    return {"objects": objects, "warnings": warnings, "metrics": metrics(compound(parts))}


def brep(request):
    operation = request.get("operation")
    parameters = request.get("parameters") or {}
    if not isinstance(parameters, dict):
        raise BridgeError("parameters must be an object")
    warnings = []
    inputs = records(request)
    if operation == "box":
        origin = gp_Pnt(*xyz(parameters.get("origin", ZERO)))
        size = point(parameters.get("size", {"x": 1, "y": 1, "z": 1}))
        shape = BRepPrimAPI_MakeBox(origin, *(number(size[axis], "box size", positive=True) for axis in ("x", "y", "z"))).Shape()
    elif operation == "sphere":
        shape = BRepPrimAPI_MakeSphere(gp_Pnt(*xyz(parameters.get("center", ZERO))), number(parameters.get("radius", 1), "radius", positive=True)).Shape()
    elif operation == "cylinder":
        axis = gp_Ax2(gp_Pnt(*xyz(parameters.get("origin", ZERO))), gp_Dir(*xyz(vector(parameters.get("direction", Z)))))
        shape = BRepPrimAPI_MakeCylinder(axis, number(parameters.get("radius", 1), "radius", positive=True), number(parameters.get("height", 1), "height", positive=True)).Shape()
    elif operation == "cone":
        shape = conical_primitive(parameters)
    elif operation == "torus":
        shape = toroidal_primitive(parameters)
    elif operation == "transform_brep":
        return transform_breps(inputs, parameters, warnings, request.get("document"))
    elif operation == "measure_brep":
        return measure_breps(inputs, parameters, warnings, request.get("document"))
    elif operation in ("union", "difference", "intersection"):
        if len(inputs) < 2 or len(inputs) > 64:
            raise BridgeError("Boolean operations require 2–64 objects")
        shape = shape_from_record(inputs[0], warnings, request.get("document"))
        constructor = {"union": BRepAlgoAPI_Fuse, "difference": BRepAlgoAPI_Cut, "intersection": BRepAlgoAPI_Common}[operation]
        for record in inputs[1:]:
            algorithm = constructor(shape, shape_from_record(record, warnings, request.get("document")))
            algorithm.SetRunParallel(False)
            algorithm.Build()
            if not algorithm.IsDone():
                raise BridgeError("OpenCascade Boolean operation failed")
            algorithm.SimplifyResult(True, True)
            shape = algorithm.Shape()
    elif operation == "split_solid":
        return split_closed_solid(inputs, parameters, warnings, request.get("document"))
    elif operation == "join_surfaces":
        return join_open_surfaces(inputs, parameters, warnings, request.get("document"))
    elif operation in ("fillet_surfaces", "chamfer_surfaces"):
        return fillet_or_chamfer_surfaces(operation, inputs, parameters, warnings, request.get("document"))
    elif operation == "connect_planar_surfaces":
        return connect_planar_surfaces(inputs, parameters, warnings, request.get("document"))
    elif operation == "loft":
        shape = loft_profiles(inputs, parameters, warnings, request.get("document"))
    elif operation == "extrude_curve":
        return extrude_curves(inputs, parameters, warnings, request.get("document"))
    elif operation == "revolve_curve":
        return revolve_curves(inputs, parameters, warnings, request.get("document"))
    elif operation == "sweep_one":
        shape = sweep_one_rail(inputs, parameters, warnings, request.get("document"))
    elif operation == "pipe_curves":
        return pipe_curves(inputs, parameters, warnings, request.get("document"))
    elif operation == "sweep_two":
        shape = sweep_two_rails(inputs, parameters, warnings, request.get("document"))
    elif operation == "planar_srf":
        return planar_surfaces(inputs, parameters, warnings, request.get("document"))
    elif operation == "cap_planar_holes":
        return cap_planar_holes(inputs, parameters, warnings, request.get("document"))
    elif operation == "duplicate_edges":
        return duplicate_edges(inputs, parameters, warnings, request.get("document"))
    elif operation == "duplicate_borders":
        return duplicate_borders(inputs, warnings, request.get("document"))
    elif operation == "project_to_brep":
        return project_to_brep(inputs, parameters, warnings, request.get("document"))
    elif operation == "pull_to_brep":
        return pull_to_brep(inputs, parameters, warnings, request.get("document"))
    elif operation == "extract_isocurves":
        return extract_isocurves(inputs, parameters, warnings, request.get("document"))
    elif operation == "extract_surface_control_points":
        return extract_surface_control_points(inputs, warnings, request.get("document"))
    elif operation in ("edit_surface_control_point", "edit_surface_control_point_uvn"):
        return edit_surface_control_point(inputs, parameters, warnings, request.get("document"))
    elif operation in ("match_surface_boundary", "match_surface_boundary_curvature"):
        return match_surface_boundary(inputs, parameters, warnings, request.get("document"))
    elif operation in ("blend_surface_boundaries", "blend_surface_boundaries_with_continuity"):
        return blend_surface_boundaries(inputs, parameters, warnings, request.get("document"))
    elif operation == "insert_surface_knots":
        return insert_surface_knots(inputs, parameters, warnings, request.get("document"))
    elif operation == "split_surface_at_isocurves":
        return split_surface_at_isocurves(inputs, parameters, warnings, request.get("document"))
    elif operation == "extend_nurbs_surface":
        return extend_nurbs_surface(inputs, parameters, warnings, request.get("document"))
    elif operation == "elevate_surface_degree":
        return elevate_surface_degree(inputs, parameters, warnings, request.get("document"))
    elif operation == "refit_nurbs_surface":
        return refit_nurbs_surface(inputs, parameters, warnings, request.get("document"))
    elif operation == "elevate_curve_degree":
        return elevate_curve_degree(inputs, parameters, warnings)
    elif operation == "refit_curves":
        return refit_curves(inputs, parameters, warnings, request.get("document"))
    elif operation == "remove_curve_knot":
        return remove_curve_knot(inputs, parameters, warnings)
    elif operation == "remove_surface_knots":
        return remove_surface_knots(inputs, parameters, warnings, request.get("document"))
    elif operation == "reorient_surface":
        return reorient_surface(inputs, parameters, warnings, request.get("document"))
    elif operation == "surface_from_corners":
        shape = surface_from_corners(inputs)
    elif operation == "surface_control_point_grid":
        shape = surface_control_point_grid(inputs, parameters)
    elif operation == "surface_through_point_grid":
        shape = surface_through_point_grid(inputs, parameters)
    elif operation == "surface_from_edge_curves":
        shape = surface_from_edge_curves(inputs, warnings, request.get("document"))
    elif operation == "untrim_holes":
        return untrim_face_holes(inputs, parameters, warnings, request.get("document"))
    elif operation == "extract_surfaces":
        return extract_brep_faces(inputs, parameters, warnings, request.get("document"))
    elif operation == "split_surface_curves":
        return split_surface_curves(inputs, parameters, warnings, request.get("document"))
    elif operation == "make_brep_drawing":
        return make_brep_drawing(inputs, parameters, warnings, request.get("document"))
    elif operation == "intersect_objects":
        return intersect_objects(inputs, warnings, request.get("document"))
    elif operation in ("section_brep", "contour_brep"):
        return section_breps(inputs, parameters, warnings, request.get("document"),
                             operation == "contour_brep")
    elif operation in ("trim", "split_plane"):
        if len(inputs) != 1:
            raise BridgeError("Plane trim requires one object" if operation == "trim" else "Plane split requires one closed solid")
        origin = point(parameters.get("origin", ZERO))
        normal = vector(parameters.get("normal", Z))
        keep = parameters.get("keep", "positive")
        if operation == "trim" and keep not in ("positive", "negative"):
            raise BridgeError("Trim keep must be positive or negative")
        plane = gp_Pln(gp_Pnt(*xyz(origin)), gp_Dir(*xyz(normal)))
        face = BRepBuilderAPI_MakeFace(plane).Face()
        source = shape_from_record(inputs[0], warnings, request.get("document"))
        if operation == "trim":
            direction = 1 if keep == "positive" else -1
            shape = intersect_half_space(source, face, origin, normal, direction)
        else:
            solids = list(explore(source, TopAbs_SOLID))
            if len(solids) != 1 or sum(1 for _ in explore(source, TopAbs_FACE)) != sum(1 for _ in explore(solids[0], TopAbs_FACE)):
                raise BridgeError("Plane split requires one closed solid")
            pieces, result = [], []
            deflection = parameters.get("deflection", 0.05)
            for name, direction in (("Negative", -1), ("Positive", 1)):
                half = intersect_half_space(solids[0], face, origin, normal, direction)
                candidates = list(explore(half, TopAbs_SOLID))
                if not candidates:
                    raise BridgeError("The cutting plane must leave solid pieces on both sides")
                for index, piece in enumerate(candidates, 1):
                    label = f"{name} side" if len(candidates) == 1 else f"{name} side {index}"
                    result.append(shape_record(piece, label, deflection))
                    pieces.append(piece)
            return {"objects": result, "warnings": warnings, "metrics": metrics(compound(pieces))}
    elif operation == "offset":
        if len(inputs) != 1:
            raise BridgeError("Surface offset requires one B-rep object")
        shape = offset_surface(inputs[0], parameters, warnings, request.get("document"))
    elif operation == "shell":
        if len(inputs) != 1:
            raise BridgeError("Shell needs one closed solid")
        shape = shell_solid(inputs[0], parameters, warnings, request.get("document"))
    elif operation in ("fillet", "chamfer"):
        if len(inputs) != 1:
            raise BridgeError(f"Edge {operation} requires one object")
        shape = shape_from_record(inputs[0], warnings, request.get("document"))
        parameter = "radius" if operation == "fillet" else "distance"
        measure = number(parameters.get(parameter, 0.1), f"{operation} {parameter}", positive=True)
        edges = unique_edges(shape)
        selected = parameters.get("edges")
        if selected is None or selected == []:
            selected = list(range(len(edges)))
        if not isinstance(selected, list) or not selected or len(selected) > 10000:
            raise BridgeError(f"No supported edges selected for {operation}")
        if any(type(index) is not int or not 0 <= index < len(edges) for index in selected):
            raise BridgeError(f"{operation.capitalize()} edge index is outside the B-rep")
        constructor = BRepFilletAPI_MakeFillet if operation == "fillet" else BRepFilletAPI_MakeChamfer
        builder = constructor(shape)
        for index in sorted(set(selected)):
            builder.Add(measure, edges[index])
        builder.Build()
        if not builder.IsDone():
            raise BridgeError(f"OpenCascade {operation} failed. Reduce the {parameter} or select fewer edges")
        shape = builder.Shape()
    else:
        raise BridgeError(f"Unsupported B-rep operation: {operation}")
    valid(shape)
    if not list(explore(shape, TopAbs_FACE)):
        return {"objects": [], "warnings": warnings + ["The exact operation produced an empty result"], "metrics": {"volume": 0, "area": 0, "faces": 0, "edges": 0}}
    record = shape_record(shape, f"BRep {operation}", parameters.get("deflection", 0.05))
    return {"objects": [record], "warnings": warnings, "metrics": metrics(shape)}


def import_step(request):
    path, _ = read_file(request.get("path"), (".step", ".stp"))
    reader = STEPControl_Reader()
    if reader.ReadFile(str(path)) != IFSelect_RetDone or reader.TransferRoots() == 0:
        raise BridgeError("OpenCascade could not read STEP geometry")
    shape = valid(reader.OneShape())
    return {"objects": [shape_record(shape, path.stem)], "warnings": ["STEP geometry imported exactly; assembly names, colors and non-geometric metadata are not imported"],
            "document": {"units": 2, "format": "STEP", "coordinate_units": "millimeters"}, "metrics": metrics(shape)}


def export_step(request):
    warnings = []
    objects = records(request)
    if not objects:
        raise BridgeError("STEP export needs at least one object")
    shapes = [shape_from_record(record, warnings, request.get("document")) for record in objects]
    def write(target):
        writer = STEPControl_Writer()
        for shape in shapes:
            if writer.Transfer(shape, STEPControl_AsIs) != IFSelect_RetDone:
                raise BridgeError("OpenCascade could not transfer a B-rep to STEP")
        if writer.Write(str(target)) != IFSelect_RetDone:
            raise BridgeError("OpenCascade could not write STEP")
    path = atomic_export(request, (".step", ".stp"), write)
    return {"written": len(objects), "path": path, "warnings": warnings}


IGES_EXTENSIONS = (".igs", ".iges")


def iges_geometry(part, warnings):
    kind = part.ShapeType()
    if kind == TopAbs_VERTEX:
        yield {"kind": "point", "point": point_data(BRep_Tool.Pnt_s(TopoDS.Vertex_s(part)))}
    elif kind == TopAbs_EDGE:
        yield {"kind": "curve", "curve": duplicate_edge_curve(TopoDS.Edge_s(part))}
    elif kind == TopAbs_WIRE:
        for curve in border_curve_parts(part, BRep_Tool.IsClosed_s(part), warnings):
            yield {"kind": "curve", "curve": curve}


def import_iges(request):
    from OCP.IGESControl import IGESControl_Controller, IGESControl_Reader

    path, data = read_file(request.get("path"), IGES_EXTENSIONS)
    IGESControl_Controller.Init_s()
    parameter = "xstep.cascade.unit"
    old_unit = Interface_Static.CVal_s(parameter)
    Interface_Static.SetCVal_s(parameter, "MM")
    try:
        with tempfile.TemporaryDirectory(prefix="mantis-iges-") as directory:
            snapshot = Path(directory) / "source.igs"
            snapshot.write_bytes(data)
            reader = IGESControl_Reader()
            if reader.ReadFile(str(snapshot)) != IFSelect_RetDone:
                raise BridgeError("OpenCascade could not read the IGES file")
            root_count = reader.NbRootsForTransfer()
            if root_count > MAX_OBJECTS:
                raise BridgeError("IGES file exceeds the geometry limit")
            transferred = reader.TransferRoots()
            if not transferred:
                raise BridgeError("OpenCascade could not transfer IGES geometry")
            shape = reader.OneShape()
    finally:
        Interface_Static.SetCVal_s(parameter, old_unit)
    if shape.IsNull():
        raise BridgeError("The IGES file contains no supported geometry")

    warnings = ["IGES import transfers geometry in millimeters"]
    if transferred < root_count:
        warnings.append(f"OpenCascade transferred {transferred} of {root_count} IGES roots")
    objects = []
    for index, part in enumerate(shape_parts(shape), 1):
        name = (f"{path.stem} {index}")[:1024]
        if next(explore(part, TopAbs_FACE), None) is not None:
            objects.append(shape_record(part, name))
        else:
            try:
                geometry = list(iges_geometry(part, warnings))
            except BridgeError as error:
                warnings.append(f"Skipped IGES object {index}: {error}")
                continue
            for item in geometry:
                objects.append({"name": name, "layer": "MantisCAD IGES", "geometry": item})
        if len(objects) > MAX_OBJECTS:
            raise BridgeError("IGES import exceeds the geometry limit")
    if not objects:
        raise BridgeError("The IGES file contains no supported geometry")
    return {"objects": objects, "warnings": warnings, "metrics": metrics(shape),
            "document": {"units": 2, "format": "IGES", "coordinate_units": "millimeters"}}


def export_iges(request):
    from OCP.IGESControl import IGESControl_Writer
    from rhino_bridge import unit_scale_to_mm

    warnings, objects = [], records(request)
    if not objects:
        raise BridgeError("IGES export needs at least one object")
    document = request.get("document")
    scale = unit_scale_to_mm(document, warnings)
    shapes = []
    for record in objects:
        geometry = record["geometry"]
        if geometry.get("kind") == "point":
            point = gp_Pnt(*(component * scale for component in xyz(geometry.get("point"))))
            shapes.append(BRepBuilderAPI_MakeVertex(point).Vertex())
        elif geometry.get("kind") == "curve":
            shapes.append(curve_wire(geometry.get("curve"), scale))
        else:
            shapes.append(shape_from_record(record, warnings, document))

    def write(target):
        writer = IGESControl_Writer("MM", 1)
        for shape in shapes:
            if not writer.AddShape(shape):
                raise BridgeError("OpenCascade could not transfer geometry to IGES")
        writer.ComputeModel()
        if not writer.Write(str(target)):
            raise BridgeError("OpenCascade could not write IGES")

    path = atomic_export(request, IGES_EXTENSIONS, write)
    return {"written": len(objects), "path": path, "warnings": warnings}
