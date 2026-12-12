"""Integration checks against real openNURBS and OpenCascade, without Rhino."""

import base64
import copy
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import rhino3dm as rhino
import common
import ocp_bridge as ocp
import rhino_bridge as bridge
from grasshopper.check_facade_bake import check_bake


def p(x=0, y=0, z=0):
    return dict(x=x, y=y, z=z)


class CompatibilityTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)

    def tearDown(self):
        self.temp.cleanup()

    def test_rhino_text_dots_round_trip_as_editable_native_objects(self):
        document = rhino.File3dm()
        layer = rhino.Layer()
        layer.Name = "Notes"
        attributes = rhino.ObjectAttributes()
        attributes.LayerIndex = document.Layers.Add(layer)
        attributes.Name = "Review note"
        dot = rhino.TextDot("검토 A", rhino.Point3d(1, -2, 3))
        dot.FontHeight, dot.FontFace, dot.SecondaryText = 24, "Arial", "추가 설명"
        self.assertTrue(document.Objects.Add(dot, attributes).int)
        path = self.root / "native-text-dot.3dm"
        self.assertTrue(document.Write(str(path), 8))

        imported = bridge.import_3dm({"path": str(path)})
        record, = imported["objects"]
        self.assertEqual(imported["warnings"], [])
        self.assertEqual(record["layer"], "Notes")
        geometry = record["geometry"]
        self.assertEqual(geometry, {
            "kind": "annotation_dot", "anchor": p(1, -2, 3), "text": "검토 A",
            "style": {"font_height": 24, "font_face": "Arial", "secondary_text": "추가 설명"},
        })

        unchanged = self.root / "unchanged.3dm"
        self.assertTrue(bridge.export_3dm({
            "path": str(unchanged), "objects": imported["objects"], "document": imported["document"],
        })["preserved_document"])
        self.assertEqual(unchanged.read_bytes(), path.read_bytes())

        geometry.update(anchor=p(2, -2, 3), text="검토 완료")
        record.pop("source")
        changed = self.root / "edited.3dm"
        result = bridge.export_3dm({"path": str(changed), "objects": [record]})
        self.assertEqual(result["written"], 1)
        saved_document = rhino.File3dm.Read(str(changed))
        saved, = list(saved_document.Objects)
        self.assertIsInstance(saved.Geometry, rhino.TextDot)
        self.assertEqual(saved.Geometry.Text, "검토 완료")
        self.assertEqual((saved.Geometry.Point.X, saved.Geometry.Point.Y, saved.Geometry.Point.Z), (2, -2, 3))
        self.assertEqual((saved.Geometry.FontHeight, saved.Geometry.FontFace, saved.Geometry.SecondaryText),
                         (24, "Arial", "추가 설명"))
        self.assertEqual(saved_document.Layers.FindIndex(saved.Attributes.LayerIndex).Name, "Notes")

    def test_iges_roundtrip_preserves_solids_curves_and_points(self):
        line = {"name": "Guide", "geometry": {"kind": "curve", "curve": {
            "Line": {"a": p(0, 7, 0), "b": p(3, 7, 4)}}}}
        point = {"name": "Datum", "geometry": {"kind": "point", "point": p(9, 4, 2)}}
        controls = [{"geometry": {"kind": "point", "point": p(x, y, z)}}
                    for y in (10, 12) for x, z in ((0, 0), (2, 1), (4, 0))]
        grid = ocp.brep({"operation": "surface_control_point_grid", "objects": controls,
                         "parameters": {"counts": [3, 2], "degrees": [2, 1]}})
        face, sheet = ocp.standalone_nurbs_face(grid["objects"], [], None, "IGES fixture")
        sheet.SetPole(2, 1, sheet.Pole(2, 1), .75)
        surface = ocp.shape_record(ocp.refined_nurbs_face(face, sheet), "Rational sheet")
        path = self.root / "editable.IGES"
        request = {"path": str(path), "objects": [self.box(), surface, line, point]}
        self.assertEqual(ocp.export_iges(request)["written"], 4)
        saved = path.read_bytes()
        with self.assertRaisesRegex(common.BridgeError, "already exists"):
            ocp.export_iges(request)
        self.assertEqual(path.read_bytes(), saved)

        process = subprocess.run([sys.executable, "-I", str(Path(__file__).with_name("compat.py")), "import_iges"],
                                 input=json.dumps({"path": str(path)}).encode(), capture_output=True)
        self.assertEqual(process.returncode, 0, process.stderr)
        restored = json.loads(process.stdout)
        self.assertEqual(restored["document"], {"units": 2, "format": "IGES", "coordinate_units": "millimeters"})
        shapes = [ocp.decode_shape(record["source"]["data"]) for record in restored["objects"]
                  if record["geometry"]["kind"] == "mesh"]
        solid, = [shape for shape in shapes if shape.ShapeType() == ocp.TopAbs_SOLID]
        recovered, = [shape for shape in shapes if shape.ShapeType() != ocp.TopAbs_SOLID]
        self.assertAlmostEqual(ocp.metrics(solid)["volume"], 24.0)
        face, = ocp.explore(recovered, ocp.TopAbs_FACE)
        spline = ocp.BRepAdaptor_Surface(ocp.TopoDS.Face_s(face)).BSpline()
        self.assertTrue(spline.IsURational() or spline.IsVRational())
        self.assertLess(spline.Value(.5, .4).Distance(sheet.Value(.5, .4)), 1e-8)
        curve, = [record["geometry"]["curve"] for record in restored["objects"] if record["geometry"]["kind"] == "curve"]
        reopened = bridge.curve_to_rhino(curve)
        self.assertAlmostEqual(reopened.PointAtStart.DistanceTo(reopened.PointAtEnd), 5.0)
        datum, = [record["geometry"]["point"] for record in restored["objects"] if record["geometry"]["kind"] == "point"]
        self.assertEqual(datum, point["geometry"]["point"])

    def test_iges_import_converts_an_independent_inch_file_to_millimeters(self):
        from OCP.IGESControl import IGESControl_Writer

        shape = ocp.decode_shape(self.box()["source"]["data"])
        writer = IGESControl_Writer("INCH", 1)
        self.assertTrue(writer.AddShape(shape))
        writer.ComputeModel()
        self.assertEqual(writer.Model().GlobalSection().UnitValue(), 25.4)
        path = self.root / "inch-solid.igs"
        self.assertTrue(writer.Write(str(path)))
        restored = ocp.import_iges({"path": str(path)})
        self.assertAlmostEqual(restored["metrics"]["volume"], 24.0, places=6)
        self.assertEqual(restored["objects"][0]["source"]["format"], "ocp-brep")

    def test_baked_facade_checks_endpoint_tolerance_and_rejects_duplicates(self):
        path = self.root / "facade.3dm"
        segments = [((18000, 0, z), (0, 0, z)) for z in range(0, 15001, 3000)]
        segments += [((x, 0, 0), (x, 0, 15000)) for x in range(0, 16001, 2000)]

        def write(last):
            model = rhino.File3dm()
            model.Settings.ModelUnitSystem = rhino.UnitSystem.Millimeters
            for start, end in [*segments, last]:
                model.Objects.AddLine(rhino.Point3d(*start), rhino.Point3d(*end))
            self.assertTrue(model.Write(str(path), 8))

        write(((18000, 0, 0), (18000, 0.009, 15000)))
        self.assertAlmostEqual(check_bake(path, 5)["max_endpoint_error_mm"], 0.009)
        for invalid in (((18000, 0, 0), (18000, 0.011, 15000)), segments[0]):
            with self.subTest(invalid=invalid):
                write(invalid)
                with self.assertRaisesRegex(ValueError, "Unexpected or duplicate facade line"):
                    check_bake(path, 5)

    def box(self, origin=None, size=None):
        return ocp.brep({"operation": "box", "parameters": {
            "origin": origin or p(), "size": size or p(2, 3, 4)}})["objects"][0]

    def skewed_prism(self):
        profile = {"geometry": {"kind": "curve", "curve": {"Polyline": {
            "points": [p(), p(2, 1), p(2, 4), p(0, 3)], "closed": True}}}}
        return ocp.brep({"operation": "extrude_curve", "objects": [profile],
                         "parameters": {"distance": 4, "solid": True}})["objects"][0]

    def fixture(self):
        document = rhino.File3dm()
        document.Settings.ModelUnitSystem = rhino.UnitSystem.Millimeters
        document.Settings.ModelAbsoluteTolerance = 0.002
        layer = rhino.Layer()
        layer.Name, layer.Color = "Precision", (20, 80, 130, 255)
        layer_index = document.Layers.Add(layer)
        attributes = rhino.ObjectAttributes()
        attributes.Name, attributes.LayerIndex = "Origin", layer_index
        material = rhino.Material()
        material.Name, material.DiffuseColor = "Copper", (180, 80, 30, 255)
        attributes.MaterialIndex = document.Materials.Add(material)
        attributes.MaterialSource = rhino.ObjectMaterialSource.MaterialFromObject
        attributes.SetUserString("fixture", "한글 metadata")
        document.Objects.AddPoint(rhino.Point3d(1, 2, 3), attributes)
        document.Objects.AddCurve(rhino.LineCurve(rhino.Point3d(0, 0, 0), rhino.Point3d(2, 0, 0)))
        document.Objects.AddCurve(rhino.Circle(2).ToNurbsCurve())
        document.Objects.AddBrep(rhino.Brep.CreateFromBoundingBox(rhino.BoundingBox(0, 0, 0, 2, 3, 4)))
        path = self.root / "source.3dm"
        self.assertTrue(document.Write(str(path), 8))
        return path

    def test_atomic_export_flushes_a_writable_descriptor(self):
        path = self.root / "model.3dm"
        fsync = os.fsync

        def flush(descriptor):
            # A zero-byte write checks access without changing the file.
            self.assertEqual(os.write(descriptor, b""), 0)
            fsync(descriptor)

        with patch.object(common.os, "fsync", side_effect=flush) as flushed:
            common.atomic_export({"path": str(path)}, (".3dm",),
                                 lambda temporary: temporary.write_bytes(b"geometry"))
            flushed.assert_called_once()
        self.assertEqual(path.read_bytes(), b"geometry")

    def test_exact_document_roundtrip(self):
        source = self.fixture()
        imported = bridge.import_3dm({"path": str(source)})
        self.assertEqual(len(imported["objects"]), 4)
        self.assertEqual(imported["document"]["units"], 2)
        output = self.root / "roundtrip.3dm"
        result = bridge.export_3dm(dict(imported, path=str(output)))
        self.assertTrue(result["preserved_document"])
        self.assertEqual(source.read_bytes(), output.read_bytes())

    def test_imported_nested_blocks_preview_placed_members_and_keep_native_references(self):
        doc = rhino.File3dm()
        origin = rhino.Point3d(0, 0, 0)
        attributes = rhino.ObjectAttributes()
        members = (rhino.LineCurve(origin, rhino.Point3d(2, 0, 0)),
                   rhino.Point(rhino.Point3d(1, 1, 1)))
        inner = doc.InstanceDefinitions.Add("Inner", "", "", "", origin, members, (attributes, attributes))
        definition = doc.InstanceDefinitions[inner]
        scale = rhino.Transform.Scale(origin, 2)
        nested = rhino.InstanceReference(definition.Id, scale)
        outer = doc.InstanceDefinitions.Add("Outer", "", "", "", origin, (nested,), (attributes,))
        outer_id = doc.InstanceDefinitions[outer].Id
        first = rhino.Transform.Identity()
        first.M00, first.M10, first.M01, first.M11 = 0, 1, -3, 0
        first.M03, first.M13 = 10, 20
        attributes.Name = "Rotated"
        self.assertTrue(doc.Objects.AddInstanceObject(rhino.InstanceReference(outer_id, first), attributes).int)
        attributes.Name = "Translated"
        second = rhino.Transform.Translation(50, 0, 0)
        self.assertTrue(doc.Objects.AddInstanceObject(rhino.InstanceReference(outer_id, second), attributes).int)
        source = self.root / "nested-blocks.3dm"
        self.assertTrue(doc.Write(str(source), 8))

        imported = bridge.import_3dm({"path": str(source)})
        self.assertEqual(imported["warnings"], [])
        placements = {item["name"]: item["geometry"] for item in imported["objects"]}
        self.assertEqual(set(placements), {"Rotated", "Translated"})
        for name, start, end, point in [
            ("Rotated", p(10, 20), p(10, 24), p(4, 22, 2)),
            ("Translated", p(50), p(54), p(52, 2, 2)),
        ]:
            self.assertEqual(placements[name]["kind"], "collection")
            items = {item["kind"]: item for item in placements[name]["items"]}
            self.assertEqual(items["curve"]["curve"]["Line"], {"a": start, "b": end})
            self.assertEqual(items["point"]["point"], point)

        output = self.root / "nested-roundtrip.3dm"
        self.assertTrue(bridge.export_3dm(dict(imported, path=str(output)))["preserved_document"])
        self.assertEqual(source.read_bytes(), output.read_bytes())
        subset = self.root / "nested-selection.3dm"
        bridge.export_3dm(dict(imported, path=str(subset), objects=imported["objects"][:1]))
        reopened = rhino.File3dm.Read(str(subset))
        references = [item.Geometry for item in reopened.Objects if not item.Attributes.IsInstanceDefinitionObject]
        self.assertEqual(len(references), 1)
        self.assertIsInstance(references[0], rhino.InstanceReference)
        self.assertEqual(references[0].ParentIdefId, outer_id)

    def test_authored_block_placements_remain_native_rhino_instances(self):
        member = {
            "name": "Bracket member",
            "geometry": {"kind": "curve", "curve": {"Line": {"a": p(), "b": p(2)}}},
        }
        destination = self.root / "authored-blocks.3dm"
        request = {
            "path": str(destination),
            "objects": [],
            "blocks": {
                "definitions": {"bracket": {"name": "Bracket", "members": [member]}},
                "placements": [
                    {"definition": "bracket", "name": "Bracket", "transform": [
                        [1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 0], [0, 0, 0, 1],
                    ]},
                    {"definition": "bracket", "name": "Scaled Bracket", "layer": "Assembly", "transform": [
                        [0, 2, 0, 0], [-2, 0, 0, 0], [0, 0, 2, 0], [11, 2, 0, 1],
                    ]},
                ],
            },
        }
        result = bridge.export_3dm(request)
        self.assertEqual(result["written"], 2)
        doc = rhino.File3dm.Read(str(destination))
        self.assertEqual(len(doc.InstanceDefinitions), 1)
        definition = doc.InstanceDefinitions[0]
        self.assertEqual(definition.Name, "Bracket")
        instances = {obj.Attributes.Name: obj for obj in doc.Objects
                     if isinstance(obj.Geometry, rhino.InstanceReference)}
        self.assertEqual(set(instances), {"Bracket", "Scaled Bracket"})
        for obj in instances.values():
            self.assertEqual(obj.Geometry.ParentIdefId, definition.Id)
        placed = instances["Scaled Bracket"]
        self.assertEqual(doc.Layers.FindIndex(placed.Attributes.LayerIndex).Name, "Assembly")
        matrix = placed.Geometry.Xform
        self.assertEqual((matrix.M03, matrix.M13, matrix.M10, matrix.M01), (11, 2, 2, -2))

    def test_layer_styles_and_hierarchy_survive_export(self):
        source = self.fixture()
        source_bytes = source.read_bytes()
        imported = bridge.import_3dm({"path": str(source)})
        original_objects = self.root / "recolored.3dm"
        changed = bridge.export_3dm(dict(
            imported, path=str(original_objects),
            layer_styles={"Precision": {"color": [27, 84, 205], "visible": False}},
        ))
        self.assertFalse(changed.get("preserved_document", False))
        self.assertEqual(source.read_bytes(), source_bytes)
        recolored = rhino.File3dm.Read(str(original_objects))
        layer = next(layer for layer in recolored.Layers if layer.FullPath == "Precision")
        self.assertEqual(layer.Color, (27, 84, 205, 255))
        self.assertFalse(layer.Visible)

        imported["objects"][0]["layer"] = "Build::Fixtures"
        moved_objects = self.root / "moved.3dm"
        bridge.export_3dm(dict(
            imported, path=str(moved_objects),
            layer_styles={"Build::Fixtures": {"color": [32, 128, 192], "visible": True}},
        ))
        moved = rhino.File3dm.Read(str(moved_objects))
        target = next(obj for obj in moved.Objects if obj.Attributes.Name == "Origin")
        destination = moved.Layers.FindIndex(target.Attributes.LayerIndex)
        self.assertEqual(destination.FullPath, "Build::Fixtures")
        self.assertEqual(destination.Color, (32, 128, 192, 255))
        self.assertTrue(destination.Visible)
        self.assertEqual(target.Attributes.GetUserString("fixture"), "한글 metadata")

    def test_import_reports_layer_colors_and_ancestor_visibility(self):
        document = rhino.File3dm()
        parent = rhino.Layer()
        parent.Name, parent.Visible = "Assembly", False
        parent_index = document.Layers.Add(parent)
        child = rhino.Layer()
        child.Name, child.Color = "Fasteners", (87, 112, 160, 255)
        child.ParentLayerId = document.Layers.FindIndex(parent_index).Id
        attributes = rhino.ObjectAttributes()
        attributes.LayerIndex = document.Layers.Add(child)
        document.Objects.AddPoint(rhino.Point3d(1, 2, 3), attributes)
        source = self.root / "layered.3dm"
        self.assertTrue(document.Write(str(source), 8))

        imported = bridge.import_3dm({"path": str(source)})
        self.assertEqual(imported["objects"][0]["layer"], "Assembly::Fasteners")
        self.assertEqual(
            imported["document"]["model_layer_styles"]["Assembly::Fasteners"],
            {"color": [87, 112, 160], "visible": False},
        )
        output = self.root / "unchanged.3dm"
        self.assertTrue(bridge.export_3dm(dict(imported, path=str(output)))["preserved_document"])
        self.assertEqual(source.read_bytes(), output.read_bytes())

    def test_individual_source_retains_attributes_and_regenerates_edits(self):
        imported = bridge.import_3dm({"path": str(self.fixture())})
        imported["document"].pop("source_3dm_base64")
        output = self.root / "individual.3dm"
        bridge.export_3dm(dict(imported, path=str(output)))
        written = rhino.File3dm.Read(str(output))
        self.assertEqual(written.Objects[0].Attributes.GetUserString("fixture"), "한글 metadata")
        self.assertEqual(written.Objects[0].Attributes.Name, "Origin")
        self.assertEqual(written.Materials[written.Objects[0].Attributes.MaterialIndex].Name, "Copper")
        self.assertEqual(written.Objects[0].Attributes.MaterialSource, rhino.ObjectMaterialSource.MaterialFromObject)
        self.assertEqual(written.Layers[0].Color, (20, 80, 130, 255))
        self.assertAlmostEqual(written.Settings.ModelAbsoluteTolerance, 0.002)
        imported["objects"][0]["geometry"]["point"]["x"] = 17
        result = bridge.export_3dm(dict(imported, path=str(output), overwrite=True))
        self.assertTrue(any("changed geometry" in warning for warning in result["warnings"]))
        self.assertEqual(rhino.File3dm.Read(str(output)).Objects[0].Geometry.Location.X, 17)

    def test_rational_nurbs_and_signed_arcs(self):
        original = rhino.Circle(2).ToNurbsCurve()
        restored = bridge.curve_to_rhino(bridge.curve_from_rhino(original))
        for fraction in (0, 0.13, 0.5, 0.88, 1):
            a = original.PointAt(original.Domain.T0 + fraction * (original.Domain.T1 - original.Domain.T0))
            b = restored.PointAt(restored.Domain.T0 + fraction * (restored.Domain.T1 - restored.Domain.T0))
            self.assertLess(a.DistanceTo(b), 1e-10)
        for start, end in ((0.3, 2.2), (2.2, 0.3)):
            curve = bridge.curve_to_rhino({"Arc": {"plane": {"origin": p(1, 2, 3),
                "x_axis": p(1), "y_axis": p(0, 1)}, "radius": 5,
                "start_angle": start, "end_angle": end}})
            for actual, angle in ((curve.PointAtStart, start), (curve.PointAtEnd, end)):
                self.assertLess(actual.DistanceTo(rhino.Point3d(1 + 5 * math.cos(angle), 2 + 5 * math.sin(angle), 3)), 1e-9)

    def test_3dm_joined_mixed_curve_remains_a_closed_polycurve(self):
        plane = {"origin": p(), "x_axis": p(1), "y_axis": p(0, 1)}
        parts = [
            {"Line": {"a": p(), "b": p(1)}},
            {"Arc": {"plane": plane, "radius": 1, "start_angle": 0, "end_angle": math.pi / 2}},
            {"Line": {"a": p(0, 1), "b": p()}},
        ]
        path = self.root / "polycurve.3dm"
        geometry = {"kind": "curve", "curve": {"PolyCurve": {"segments": parts, "closed": True}}}
        bridge.export_3dm({"path": str(path), "objects": [{"name": "joined profile", "geometry": geometry}]})
        curve = rhino.File3dm.Read(str(path)).Objects[0].Geometry
        self.assertIsInstance(curve, rhino.PolyCurve)
        self.assertTrue(curve.IsClosed)
        self.assertEqual(curve.SegmentCount, 3)
        arc = curve.SegmentCurve(1)
        middle = (arc.Domain.T0 + arc.Domain.T1) / 2
        self.assertLess(arc.PointAt(middle).DistanceTo(
            rhino.Point3d(math.sqrt(0.5), math.sqrt(0.5), 0)
        ), 1e-10)
        imported = bridge.import_3dm({"path": str(path)})
        polycurve = imported["objects"][0]["geometry"]["curve"]["PolyCurve"]
        self.assertTrue(polycurve["closed"])
        self.assertEqual([next(iter(piece)) for piece in polycurve["segments"]],
                         ["Line", "Nurbs", "Line"])

    def test_exact_booleans_trim_and_curved_primitives(self):
        a, b = self.box(), self.box(p(1))
        for operation, volume in (("union", 36), ("difference", 12), ("intersection", 12)):
            result = ocp.brep({"operation": operation, "objects": [a, b]})
            self.assertTrue(result["metrics"]["valid"])
            self.assertAlmostEqual(result["metrics"]["volume"], volume, places=7)
        trim = ocp.brep({"operation": "trim", "objects": [a], "parameters": {"origin": p(0, 0, 2)}})
        self.assertAlmostEqual(trim["metrics"]["volume"], 12, places=7)
        sphere = ocp.brep({"operation": "sphere", "parameters": {"radius": 2}})
        self.assertAlmostEqual(sphere["metrics"]["volume"], 4 / 3 * math.pi * 8, places=7)
        cylinder = ocp.brep({"operation": "cylinder", "parameters": {"radius": 2, "height": 3}})
        self.assertAlmostEqual(cylinder["metrics"]["volume"], math.pi * 4 * 3, places=7)

    def test_planar_rhino_brep_exact_conversion(self):
        imported = bridge.import_3dm({"path": str(self.fixture())})
        shape = ocp.shape_from_record(imported["objects"][3], [])
        self.assertAlmostEqual(ocp.metrics(shape)["volume"], 24, places=7)

    def test_naturally_bounded_rhino_solids_preview_and_round_trip_step(self):
        document = rhino.File3dm()
        document.Settings.ModelUnitSystem = rhino.UnitSystem.Centimeters
        sphere = rhino.Brep.CreateFromSphere(rhino.Sphere(rhino.Point3d(3, 4, 5), 2))
        cylinder = rhino.Brep.CreateFromCylinder(rhino.Cylinder(rhino.Circle(3), 5), True, True)
        for part in (sphere, cylinder):
            self.assertTrue(all(face.GetMesh(rhino.MeshType.Render) is None for face in part.Faces))
            document.Objects.AddBrep(part)
        path = self.root / "natural-brep-solids.3dm"
        self.assertTrue(document.Write(str(path), 8))
        imported = bridge.import_3dm({"path": str(path)})
        self.assertEqual(len(imported["objects"]), 2)
        volume = 0
        for record, expected_volume, expected_area in zip(
                imported["objects"], (32 * math.pi / 3, 45 * math.pi), (16 * math.pi, 48 * math.pi)):
            self.assertTrue(record["geometry"]["mesh"]["indices"])
            self.assertEqual(record["source"]["format"], "rhino3dm")
            shape = ocp.shape_from_record(record, [], imported["document"])
            self.assertEqual(shape.ShapeType(), ocp.TopAbs_SOLID)
            measurements = ocp.metrics(shape)
            self.assertAlmostEqual(measurements["volume"] / 1000, expected_volume, places=5)
            self.assertAlmostEqual(measurements["area"] / 100, expected_area, places=5)
            volume += expected_volume * 1000
        step = self.root / "natural-brep-solids.step"
        ocp.export_step(dict(imported, path=str(step)))
        restored = ocp.import_step({"path": str(step)})
        self.assertAlmostEqual(restored["metrics"]["volume"], volume, delta=0.002)

    def test_rhino_raw_periodic_surface_preserves_its_seam_and_parameters(self):
        from OCP.BRepAdaptor import BRepAdaptor_Surface

        def profile(radius, z):
            points = [rhino.Point3d(radius * math.cos(i * math.tau / 6),
                                    radius * math.sin(i * math.tau / 6), z)
                      for i in range(6)]
            return rhino.NurbsCurve.Create(True, 3, points)

        surface = rhino.NurbsSurface.CreateRuledSurface(profile(2, 0), profile(3, 3))
        self.assertTrue(surface.IsPeriodic(0))
        document = rhino.File3dm()
        document.Settings.ModelUnitSystem = rhino.UnitSystem.Millimeters
        document.Objects.AddSurface(surface)
        path = self.root / "native-periodic-surface.3dm"
        self.assertTrue(document.Write(str(path), 8))
        imported = bridge.import_3dm({"path": str(path)})
        record, = imported["objects"]
        self.assertTrue(record["geometry"]["mesh"]["indices"])
        shape = ocp.shape_from_record(record, [], imported["document"])
        face = ocp.TopoDS.Face_s(next(ocp.explore(shape, ocp.TopAbs_FACE)))
        kernel = BRepAdaptor_Surface(face)
        self.assertEqual(len(ocp.unique_edges(face)), 3)
        self.assertEqual(ocp.metrics(shape)["volume"], 0)
        u_bounds, v_bounds = surface.Domain(0), surface.Domain(1)
        for fraction in (0, 0.17, 0.41, 0.72, 1):
            u = u_bounds.T0 + (u_bounds.T1 - u_bounds.T0) * fraction
            v = v_bounds.T0 + (v_bounds.T1 - v_bounds.T0) * 0.43
            a = surface.PointAt(u, v)
            self.assertLess(kernel.Value(u, v).Distance(ocp.gp_Pnt(a.X, a.Y, a.Z)), 1e-9)

    def test_source_units_scale_once_into_millimeters(self):
        imported = bridge.import_3dm({"path": str(self.fixture())})
        record = imported["objects"][3]
        warnings = []
        shape = ocp.shape_from_record(record, warnings, {"units": 4})  # millimeters -> source meters
        self.assertAlmostEqual(ocp.metrics(shape)["volume"] / 1e9, 24, places=7)
        self.assertTrue(warnings)
        exact = self.skewed_prism()
        unchanged = ocp.shape_from_record(exact, [], {"units": 4})
        self.assertAlmostEqual(ocp.metrics(unchanged)["volume"], 24, places=7)
        output = self.root / "units.3dm"
        bridge.export_3dm({"path": str(output), "objects": [exact]})
        self.assertEqual(rhino.File3dm.Read(str(output)).Settings.ModelUnitSystem, rhino.UnitSystem.Millimeters)
        output_m = self.root / "meters.3dm"
        bridge.export_3dm({"path": str(output_m), "objects": [exact], "document": {"units": 4}})
        restored = bridge.import_3dm({"path": str(output_m)})
        self.assertAlmostEqual(max(v["x"] for v in restored["objects"][0]["geometry"]["mesh"]["positions"]), 0.002)
        self.assertAlmostEqual(ocp.metrics(ocp.shape_from_record(restored["objects"][0], [], restored["document"]))["volume"], 24)
        # Bypass unchanged-document shortcut: a recovered preview is already in
        # destination meters, although its exact BREP payload remains in mm.
        restored["objects"][0]["name"] = "renamed"
        subset = self.root / "renamed-meters.3dm"
        bridge.export_3dm(dict(restored, path=str(subset)))
        again = bridge.import_3dm({"path": str(subset)})
        self.assertAlmostEqual(max(v["x"] for v in again["objects"][0]["geometry"]["mesh"]["positions"]), 0.002)
        self.assertAlmostEqual(ocp.metrics(ocp.shape_from_record(again["objects"][0], [], again["document"]))["volume"], 24)

    def test_fillet_step_and_rhino_pole_mesh_roundtrip(self):
        fillet = ocp.brep({"operation": "fillet", "objects": [self.box(size=p(10, 10, 10))],
                           "parameters": {"radius": 1, "edges": []}})
        self.assertLess(fillet["metrics"]["volume"], 1000)
        self.assertGreater(fillet["metrics"]["faces"], 6)
        step = self.root / "fillet.step"
        ocp.export_step({"path": str(step), "objects": fillet["objects"]})
        restored = ocp.import_step({"path": str(step)})
        self.assertAlmostEqual(restored["metrics"]["volume"], fillet["metrics"]["volume"], places=6)
        cli_output = self.root / "cli.step"
        process = subprocess.run([sys.executable, "-I", str(Path(__file__).with_name("compat.py")), "export_step"],
                                 input=json.dumps({"path": str(cli_output), "objects": fillet["objects"]}).encode(),
                                 capture_output=True, timeout=30)
        self.assertEqual(process.returncode, 0, process.stderr)
        self.assertEqual(json.loads(process.stdout)["written"], 1)  # No native C++ stdout contaminates the protocol.
        path = self.root / "fillet.3dm"
        result = bridge.export_3dm({"path": str(path), "objects": restored["objects"]})
        self.assertTrue(any("Rhino mesh" in warning for warning in result["warnings"]))
        imported = bridge.import_3dm({"path": str(path)})
        self.assertEqual(imported["objects"][0]["source"]["format"], "ocp-brep")
        exact = ocp.shape_from_record(imported["objects"][0], [])
        self.assertAlmostEqual(ocp.metrics(exact)["volume"], fillet["metrics"]["volume"], places=6)

    def test_single_edge_chamfer_keeps_an_exact_solid_through_step(self):
        box = self.box(size=p(10, 10, 10))
        result = ocp.brep({
            "operation": "chamfer",
            "objects": [box],
            "parameters": {"distance": 1, "edges": [0, 0]},
        })
        self.assertTrue(result["metrics"]["valid"])
        self.assertEqual(result["metrics"]["faces"], 7)
        self.assertAlmostEqual(result["metrics"]["volume"], 995.0)
        step = self.root / "chamfer.step"
        ocp.export_step({"path": str(step), "objects": result["objects"]})
        restored = ocp.import_step({"path": str(step)})
        self.assertAlmostEqual(restored["metrics"]["volume"], 995.0, places=6)
        with self.assertRaisesRegex(common.BridgeError, "edge index"):
            ocp.brep({"operation": "chamfer", "objects": [box],
                      "parameters": {"distance": 1, "edges": [100]}})

    def test_surface_offsets_preserve_exact_shape_and_signed_distance(self):
        from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeFace
        from OCP.gp import gp_Dir, gp_Pln, gp_Pnt

        box = self.box()
        request = {"operation": "offset", "objects": [box]}
        expanded = ocp.brep(dict(request, parameters={"distance": 0.5, "corner": "sharp"}))
        contracted = ocp.brep(dict(request, parameters={"distance": -0.25}))
        rounded = ocp.brep(dict(request, parameters={"distance": 0.5, "corner": "round"}))
        self.assertAlmostEqual(expanded["metrics"]["volume"], 60.0)
        self.assertAlmostEqual(contracted["metrics"]["volume"], 13.125)
        self.assertEqual(expanded["metrics"]["faces"], 6)
        self.assertGreater(rounded["metrics"]["faces"], 6)
        self.assertAlmostEqual(rounded["metrics"]["volume"], 50 + math.pi * (9 / 4 + 1 / 6), places=6)

        face = BRepBuilderAPI_MakeFace(gp_Pln(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1)), 0, 2, 0, 3).Face()
        plane = ocp.shape_record(face, "Plate face")
        for distance in (2, -1):
            result = ocp.brep({"operation": "offset", "objects": [plane], "parameters": {"distance": distance}})
            self.assertAlmostEqual(result["metrics"]["area"], 6.0)
            vertices = result["objects"][0]["geometry"]["mesh"]["positions"]
            self.assertTrue(vertices)
            for vertex in vertices:
                self.assertAlmostEqual(vertex["z"], distance)

        destination = self.root / "offset.step"
        ocp.export_step({"path": str(destination), "objects": expanded["objects"]})
        restored = ocp.import_step({"path": str(destination)})
        self.assertAlmostEqual(restored["metrics"]["volume"], 60.0, places=6)
        with self.assertRaisesRegex(common.BridgeError, "greater than the tolerance"):
            ocp.brep(dict(request, parameters={"distance": 0.0}))

    def test_surface_offset_can_create_a_solid_on_either_side(self):
        from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeFace
        from OCP.gp import gp_Dir, gp_Pln, gp_Pnt

        face = BRepBuilderAPI_MakeFace(gp_Pln(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1)), 0, 2, 0, 3).Face()
        surface = ocp.shape_record(face, "Plate face")
        for distance in (2, -1):
            result = ocp.brep({"operation": "offset", "objects": [surface],
                               "parameters": {"distance": distance, "solid": True}})
            self.assertAlmostEqual(result["metrics"]["volume"], 6 * abs(distance))
            self.assertEqual(result["metrics"]["faces"], 6)
            vertices = result["objects"][0]["geometry"]["mesh"]["positions"]
            self.assertAlmostEqual(min(vertex["z"] for vertex in vertices), min(0, distance))
            self.assertAlmostEqual(max(vertex["z"] for vertex in vertices), max(0, distance))

        box = self.box()
        for distance, expected in ((0.5, 36.0), (-0.25, 10.875)):
            result = ocp.brep({"operation": "offset", "objects": [box],
                               "parameters": {"distance": distance, "solid": True}})
            self.assertAlmostEqual(result["metrics"]["volume"], expected)
            self.assertEqual(result["metrics"]["faces"], 12)

    def test_shell_opens_selected_faces_and_keeps_an_exact_solid(self):
        box = self.box()
        request = {"operation": "shell", "objects": [box]}
        result = ocp.brep(dict(request, parameters={"thickness": 0.25, "faces": [5, 5]}))
        self.assertTrue(result["metrics"]["valid"])
        self.assertAlmostEqual(result["metrics"]["volume"], 9.9375)
        self.assertEqual(result["metrics"]["faces"], 11)
        destination = self.root / "shell.step"
        ocp.export_step({"path": str(destination), "objects": result["objects"]})
        restored = ocp.import_step({"path": str(destination)})
        self.assertAlmostEqual(restored["metrics"]["volume"], 9.9375, places=6)
        self.assertEqual(restored["metrics"]["faces"], 11)
        for faces, error in (([], "at least one face"), ([6], "outside the B-rep"),
                             (list(range(6)), "Leave at least one face")):
            with self.subTest(faces=faces), self.assertRaisesRegex(common.BridgeError, error):
                ocp.brep(dict(request, parameters={"thickness": 0.25, "faces": faces}))

    def test_plane_split_yields_independent_exact_solids(self):
        request = {"operation": "split_plane", "objects": [self.box()]}
        result = ocp.brep(dict(request, parameters={"origin": p(0, 0, 1.5), "normal": p(0, 0, 1)}))
        pieces = result["objects"]
        self.assertEqual([piece["name"] for piece in pieces], ["Negative side", "Positive side"])
        self.assertAlmostEqual(result["metrics"]["volume"], 24.0)
        for piece, volume, zmin, zmax in zip(pieces, (9.0, 15.0), (0, 1.5), (1.5, 4)):
            shape = ocp.shape_from_record(piece, [])
            self.assertAlmostEqual(ocp.metrics(shape)["volume"], volume)
            vertices = piece["geometry"]["mesh"]["positions"]
            self.assertAlmostEqual(min(vertex["z"] for vertex in vertices), zmin)
            self.assertAlmostEqual(max(vertex["z"] for vertex in vertices), zmax)
        destination = self.root / "split.step"
        ocp.export_step({"path": str(destination), "objects": pieces})
        restored = ocp.import_step({"path": str(destination)})
        self.assertAlmostEqual(restored["metrics"]["volume"], 24.0, places=6)
        with self.assertRaisesRegex(common.BridgeError, "both sides"):
            ocp.brep(dict(request, parameters={"origin": p(0, 0, 4)}))

    def test_boolean_split_returns_only_target_solids(self):
        target = self.box(size=p(6, 2, 2))
        cutters = [self.box(origin=p(x, -1, -1), size=p(1, 4, 4)) for x in (1, 4)]
        request = {"operation": "split_solid", "objects": [target, *cutters]}
        response = ocp.brep(request)
        self.assertAlmostEqual(response["metrics"]["volume"], 24)

        pieces = []
        for record in response["objects"]:
            shape = ocp.shape_from_record(record, [])
            self.assertEqual(len(list(ocp.explore(shape, ocp.TopAbs_SOLID))), 1)
            vertices = record["geometry"]["mesh"]["positions"]
            pieces.append((min(v["x"] for v in vertices), max(v["x"] for v in vertices),
                           ocp.metrics(shape)["volume"]))
        expected = [(0, 1, 4), (1, 2, 4), (2, 4, 8), (4, 5, 4), (5, 6, 4)]
        self.assertEqual(len(pieces), len(expected))
        for piece, bounds in zip(sorted(pieces), expected):
            for actual, value in zip(piece, bounds):
                self.assertAlmostEqual(actual, value)

        destination = self.root / "boolean-split.step"
        ocp.export_step({"path": str(destination), "objects": response["objects"]})
        restored = ocp.import_step({"path": str(destination)})
        self.assertAlmostEqual(restored["metrics"]["volume"], 24, places=6)
        for x in (6, 7):
            cutter = self.box(origin=p(x, -1, -1), size=p(1, 4, 4))
            with self.subTest(x=x), self.assertRaisesRegex(common.BridgeError, "did not divide"):
                ocp.brep(dict(request, objects=[target, cutter]))

    def test_join_surfaces_keeps_separate_parts_and_respects_tolerance(self):
        plane = ocp.gp_Pln(ocp.gp_Pnt(0, 0, 0), ocp.gp_Dir(0, 0, 1))
        inputs = []
        for x in (0, 2.0002, 7):
            face = ocp.BRepBuilderAPI_MakeFace(plane, x, x + 2, 0, 2).Face()
            inputs.append(ocp.shape_record(face, "Planar face"))
        request = {"operation": "join_surfaces", "objects": inputs}
        with self.assertRaisesRegex(common.BridgeError, "No boundary edges joined"):
            ocp.brep(request)
        result = ocp.brep(dict(request, parameters={"tolerance": 0.001}))
        parts = [ocp.shape_from_record(item, []) for item in result["objects"]]
        self.assertCountEqual([shape.ShapeType() for shape in parts],
                              [ocp.TopAbs_FACE, ocp.TopAbs_SHELL])
        self.assertEqual(result["metrics"]["faces"], 3)
        self.assertAlmostEqual(result["metrics"]["area"], 12, delta=0.001)
        with self.assertRaisesRegex(common.BridgeError, "No boundary edges joined"):
            ocp.brep(dict(request, objects=result["objects"]))

    def test_join_surfaces_builds_a_closed_solid_and_round_trips_step(self):
        box = ocp.shape_from_record(self.box(), [])
        faces = [ocp.shape_record(face, "Box face") for face in ocp.explore(box, ocp.TopAbs_FACE)]
        result = ocp.brep({"operation": "join_surfaces", "objects": faces})
        self.assertEqual(len(result["objects"]), 1)
        solid = ocp.shape_from_record(result["objects"][0], [])
        self.assertEqual(solid.ShapeType(), ocp.TopAbs_SOLID)
        self.assertEqual(result["metrics"]["faces"], 6)
        self.assertAlmostEqual(result["metrics"]["volume"], 24)
        path = self.root / "joined.step"
        ocp.export_step({"path": str(path), "objects": result["objects"]})
        imported = ocp.import_step({"path": str(path)})
        self.assertAlmostEqual(imported["metrics"]["volume"], 24, places=6)

    def test_brep_loft_preserves_open_profiles_and_rational_solid_volume(self):
        def section(curve):
            return {"geometry": {"kind": "curve", "curve": bridge.curve_from_rhino(curve)}}

        lines = [section(rhino.LineCurve(rhino.Point3d(0, 0, z), rhino.Point3d(4, 0, z)))
                 for z in (0, 3)]
        ruled = {"operation": "loft", "parameters": {"ruled": True}}
        open_loft = ocp.brep(dict(ruled, objects=lines))
        self.assertAlmostEqual(open_loft["metrics"]["area"], 12)
        self.assertEqual(open_loft["metrics"]["volume"], 0)
        self.assertEqual(open_loft["objects"][0]["source"]["format"], "ocp-brep")

        profiles = [section(rhino.NurbsCurve.CreateFromCircle(rhino.Circle(rhino.Point3d(0, 0, z), radius)))
                    for radius, z in ((2, 0), (1, 6))]
        open_curved = ocp.brep(dict(ruled, objects=profiles))
        self.assertGreater(open_curved["metrics"]["area"], 0)
        self.assertEqual(open_curved["metrics"]["volume"], 0)
        capped = ocp.brep(dict(ruled, objects=profiles, parameters={"ruled": True, "solid": True}))
        self.assertEqual(capped["metrics"]["faces"], 3)
        self.assertAlmostEqual(capped["metrics"]["volume"], 14 * math.pi, places=6)
        target = self.root / "loft.step"
        ocp.export_step({"path": str(target), "objects": capped["objects"]})
        imported = ocp.import_step({"path": str(target)})
        self.assertAlmostEqual(imported["metrics"]["volume"], 14 * math.pi, places=6)

        tip = {"geometry": {"kind": "point", "point": p(0, 0, 3)}}
        tapered = ocp.brep(dict(ruled, objects=[profiles[0], tip], parameters={"ruled": True, "solid": True}))
        self.assertAlmostEqual(tapered["metrics"]["volume"], 4 * math.pi, places=6)
        with self.assertRaisesRegex(common.BridgeError, "all be open or all be closed"):
            ocp.brep(dict(ruled, objects=[lines[0], profiles[1]]))

    def test_brep_loft_connects_polyline_corners_as_distinct_faces(self):
        sections = [{"geometry": {"kind": "curve", "curve": {"Polyline": {
            "points": [p(0, 0, z), p(2, 0, z), p(2, 3, z), p(0, 3, z)], "closed": True,
        }}}} for z in (0, 4)]
        result = ocp.brep({"operation": "loft", "objects": sections,
                           "parameters": {"ruled": True, "solid": True}})
        self.assertEqual(result["metrics"]["faces"], 6)
        self.assertAlmostEqual(result["metrics"]["volume"], 24)

    def test_brep_extrusion_caps_closed_profiles_and_keeps_open_profiles(self):
        rectangle = {"geometry": {"kind": "curve", "curve": {"Polyline": {
            "points": [p(), p(2), p(2, 3), p(0, 3)], "closed": True,
        }}}}
        line = {"geometry": {"kind": "curve", "curve": {"Line": {"a": p(0, 5), "b": p(4, 5)}}}}
        request = {"operation": "extrude_curve", "objects": [rectangle, line]}
        options = {"direction": p(1, 0, 1), "distance": 4 * math.sqrt(2), "solid": True}
        result = ocp.brep(dict(request, parameters=options))
        self.assertEqual(len(result["objects"]), 2)
        self.assertAlmostEqual(result["metrics"]["volume"], 24)
        closed, opened = [ocp.shape_from_record(item, []) for item in result["objects"]]
        self.assertEqual(closed.ShapeType(), ocp.TopAbs_SOLID)
        self.assertEqual(ocp.metrics(opened)["volume"], 0)
        vertices = result["objects"][0]["geometry"]["mesh"]["positions"]
        self.assertAlmostEqual(max(vertex["x"] for vertex in vertices), 6)
        self.assertAlmostEqual(max(vertex["z"] for vertex in vertices), 4)
        target = self.root / "oblique-extrusion.step"
        ocp.export_step({"path": str(target), "objects": result["objects"]})
        imported = ocp.import_step({"path": str(target)})
        self.assertAlmostEqual(imported["metrics"]["volume"], 24, places=6)

    def test_brep_extrusion_both_sides_and_nonplanar_profile(self):
        rectangle = {"geometry": {"kind": "curve", "curve": {"Polyline": {
            "points": [p(), p(2), p(2, 3), p(0, 3)], "closed": True,
        }}}}
        request = {"operation": "extrude_curve", "objects": [rectangle]}
        options = {"distance": 2, "solid": True, "both_sides": True}
        result = ocp.brep(dict(request, parameters=options))
        vertices = result["objects"][0]["geometry"]["mesh"]["positions"]
        self.assertAlmostEqual(min(vertex["z"] for vertex in vertices), -2)
        self.assertAlmostEqual(max(vertex["z"] for vertex in vertices), 2)
        self.assertAlmostEqual(result["metrics"]["volume"], 24)

        profile = {"geometry": {"kind": "curve", "curve": {"Polyline": {
            "points": [p(), p(2), p(2, 3, 1), p(0, 3)], "closed": True,
        }}}}
        open_ends = ocp.brep(dict(request, objects=[profile], parameters={"distance": -2, "solid": True}))
        self.assertEqual(open_ends["metrics"]["volume"], 0)
        self.assertTrue(any("open ends" in warning for warning in open_ends["warnings"]))

    def test_brep_revolve_supports_a_shifted_horizontal_axis_and_step_round_trip(self):
        profile = {"geometry": {"kind": "curve", "curve": {"Polyline": {
            "points": [p(5, -2), p(5, -1), p(8, -1), p(8, -2)], "closed": True,
        }}}}
        result = ocp.brep({"operation": "revolve_curve", "objects": [profile], "parameters": {
            "origin": p(5, -3), "direction": p(1), "solid": True,
        }})
        self.assertEqual(len(result["objects"]), 1)
        self.assertAlmostEqual(result["metrics"]["volume"], 9 * math.pi, places=6)
        target = self.root / "revolved.step"
        ocp.export_step({"path": str(target), "objects": result["objects"]})
        imported = ocp.import_step({"path": str(target)})
        self.assertAlmostEqual(imported["metrics"]["volume"], 9 * math.pi, places=6)

    def test_brep_revolve_respects_start_angle_signed_sweep_and_open_profiles(self):
        profile = {"geometry": {"kind": "curve", "curve": {"Polyline": {
            "points": [p(1), p(2), p(2, 0, 3), p(1, 0, 3)], "closed": True,
        }}}}
        request = {"operation": "revolve_curve", "objects": [profile]}
        sector = ocp.brep(dict(request, parameters={"start_angle": 90, "sweep_angle": -90, "solid": True}))
        self.assertAlmostEqual(sector["metrics"]["volume"], 9 * math.pi / 4, places=6)
        vertices = sector["objects"][0]["geometry"]["mesh"]["positions"]
        for axis in ("x", "y"):
            self.assertGreaterEqual(min(v[axis] for v in vertices), -1e-9)
            self.assertAlmostEqual(max(v[axis] for v in vertices), 2)

        line = {"geometry": {"kind": "curve", "curve": {"Line": {"a": p(2), "b": p(2, 0, 3)}}}}
        shell = ocp.brep(dict(request, objects=[line]))
        self.assertEqual(shell["metrics"]["volume"], 0)
        self.assertAlmostEqual(shell["metrics"]["area"], 12 * math.pi, places=6)
        with self.assertRaisesRegex(common.BridgeError, "nonzero sweep"):
            ocp.brep(dict(request, parameters={"sweep_angle": 0}))

    def test_brep_sweep_one_rail_connects_multiple_sections_and_round_trips_step(self):
        rail = {"geometry": {"kind": "curve", "curve": {"Line": {"a": p(), "b": p(0, 0, 6)}}}}
        profiles = []
        for radius, z in ((2, 0), (1, 6)):
            circle = rhino.Circle(rhino.Point3d(0, 0, z), radius)
            curve = bridge.curve_from_rhino(rhino.NurbsCurve.CreateFromCircle(circle))
            profiles.append({"geometry": {"kind": "curve", "curve": curve}})
        request = {"operation": "sweep_one", "objects": [rail, *profiles]}
        result = ocp.brep(dict(request, parameters={"solid": True}))
        self.assertEqual(len(result["objects"]), 1)
        self.assertEqual(result["objects"][0]["source"]["format"], "ocp-brep")
        self.assertAlmostEqual(result["metrics"]["volume"], 14 * math.pi, places=5)
        target = self.root / "one-rail-sweep.step"
        ocp.export_step({"path": str(target), "objects": result["objects"]})
        imported = ocp.import_step({"path": str(target)})
        self.assertAlmostEqual(imported["metrics"]["volume"], 14 * math.pi, places=5)
        tip = {"geometry": {"kind": "point", "point": p(0, 0, 6)}}
        tapered = ocp.brep(dict(request, objects=[rail, profiles[0], tip], parameters={"solid": True}))
        self.assertAlmostEqual(tapered["metrics"]["volume"], 8 * math.pi, places=5)

    def test_brep_sweep_one_rail_keeps_a_fixed_frame_on_a_curved_rail(self):
        middle = rhino.Point3d(5 / math.sqrt(2), 5 / math.sqrt(2), 0)
        start = rhino.Point3d(5, 0, 0)
        arc = rhino.Arc(start, middle, rhino.Point3d(0, 5, 0))
        rail = {"geometry": {"kind": "curve", "curve": bridge.curve_from_rhino(
            rhino.NurbsCurve.CreateFromArc(arc))}}
        circle = rhino.Circle(1)
        circle.Plane = rhino.Plane(start, rhino.Vector3d(1, 0, 0), rhino.Vector3d(0, 0, 1))
        profile = {"geometry": {"kind": "curve", "curve": bridge.curve_from_rhino(
            rhino.NurbsCurve.CreateFromCircle(circle))}}
        request = {"operation": "sweep_one", "objects": [rail, profile]}
        result = ocp.brep(dict(request, parameters={"solid": True, "fixed_axis": p(0, 0, 1)}))
        self.assertAlmostEqual(result["metrics"]["volume"], 5 * math.pi ** 2 / 2, places=4)
        with self.assertRaisesRegex(common.BridgeError, "corner transition"):
            ocp.brep(dict(request, parameters={"transition": "invalid"}))

    def test_cap_planar_holes_keeps_the_bore_of_an_open_tube_and_round_trips_step(self):
        from OCP.BRepAdaptor import BRepAdaptor_Surface
        from OCP.GeomAbs import GeomAbs_Cylinder

        outer = ocp.BRepPrimAPI_MakeCylinder(3., 4.).Shape()
        inner = ocp.BRepPrimAPI_MakeCylinder(1., 4.).Shape()
        tube = ocp.BRepAlgoAPI_Cut(outer, inner).Shape()
        walls = [face for face in ocp.explore(tube, ocp.TopAbs_FACE)
                 if BRepAdaptor_Surface(ocp.TopoDS.Face_s(face)).GetType() == GeomAbs_Cylinder]
        self.assertEqual(len(walls), 2)
        source = ocp.shape_record(ocp.compound(walls), "Open tube")
        result = ocp.brep({"operation": "cap_planar_holes", "objects": [source]})
        self.assertEqual(result["metrics"]["faces"], 4)
        self.assertAlmostEqual(result["metrics"]["volume"], 32 * math.pi, places=6)
        shape = ocp.shape_from_record(result["objects"][0], [])
        self.assertEqual(shape.ShapeType(), ocp.TopAbs_SOLID)
        path = self.root / "capped-tube.step"
        ocp.export_step({"path": str(path), "objects": result["objects"]})
        self.assertAlmostEqual(ocp.import_step({"path": str(path)})["metrics"]["volume"],
                               32 * math.pi, places=6)

    def test_cap_planar_holes_fills_a_flat_ring_without_duplicating_its_surface(self):
        plane = ocp.gp_Pln(ocp.gp_Pnt(0, 0, 0), ocp.gp_Dir(0, 0, 1))
        outer = ocp.BRepBuilderAPI_MakeFace(plane, -3, 3, -3, 3).Face()
        inner = ocp.BRepBuilderAPI_MakeFace(plane, -1, 1, -1, 1).Face()
        ring = ocp.BRepAlgoAPI_Cut(outer, inner).Shape()
        result = ocp.brep({"operation": "cap_planar_holes",
                           "objects": [ocp.shape_record(ring, "Flat ring")]})
        self.assertEqual(result["metrics"]["faces"], 2)
        self.assertAlmostEqual(result["metrics"]["area"], 36)
        self.assertEqual(result["metrics"]["volume"], 0)
        with self.assertRaisesRegex(common.BridgeError, "no planar opening"):
            ocp.brep({"operation": "cap_planar_holes", "objects": result["objects"]})

    def test_cap_planar_holes_keeps_nonplanar_boundaries_and_other_selected_objects(self):
        from OCP.BRepFill import BRepFill

        solid = self.box(origin=p(20, 0, 0))
        box = ocp.shape_from_record(self.box(), [])
        side_faces = list(ocp.explore(box, ocp.TopAbs_FACE))[:-1]
        first = ocp.BRepBuilderAPI_MakeEdge(ocp.gp_Pnt(10, 0, 0), ocp.gp_Pnt(12, 0, 0)).Edge()
        second = ocp.BRepBuilderAPI_MakeEdge(ocp.gp_Pnt(10, 2, 0), ocp.gp_Pnt(12, 2, 2)).Edge()
        twisted = BRepFill.Face_s(first, second)
        source = ocp.shape_record(ocp.compound([ocp.sew_faces(side_faces, False), twisted]),
                                  "Open box and ruled face")
        result = ocp.brep({"operation": "cap_planar_holes", "objects": [source, solid]})
        self.assertEqual(len(result["objects"]), 1)
        self.assertEqual(result["unchanged_objects"], [1])
        self.assertEqual(result["metrics"]["faces"], 7)
        self.assertAlmostEqual(result["metrics"]["volume"], 24)
        self.assertTrue(any("Nonplanar" in warning for warning in result["warnings"]))
        self.assertTrue(any("Object 2" in warning for warning in result["warnings"]))

    def test_duplicate_brep_edges_preserves_trimmed_conics_and_reuses_the_curves(self):
        from OCP.BRepAdaptor import BRepAdaptor_Curve
        from OCP.GeomAbs import GeomAbs_Circle

        cylinder = ocp.BRepPrimAPI_MakeCylinder(2., 3., math.pi / 2).Shape()
        placement = ocp.gp_Trsf()
        placement.SetTranslation(ocp.gp_Vec(4, 5, 6))
        cylinder = ocp.BRepBuilderAPI_Transform(cylinder, placement, False).Shape()
        request = {"operation": "duplicate_edges", "objects": [ocp.shape_record(cylinder, "Sector")]}
        recovered = ocp.shape_from_record(request["objects"][0], [])
        for index, edge in enumerate(ocp.unique_edges(recovered)):
            adaptor = BRepAdaptor_Curve(edge)
            if adaptor.GetType() == GeomAbs_Circle:
                break
        else:
            self.fail("The test sector has no circular edge")
        result = ocp.brep(dict(request, parameters={"edges": [index, index]}))
        duplicated, = result["objects"]
        geometry = duplicated["geometry"]
        self.assertEqual(geometry["kind"], "curve")
        curve = bridge.curve_to_rhino(geometry["curve"])
        self.assertFalse(curve.IsClosed)
        for fraction in (0, 0.17, 0.49, 0.87, 1):
            t = curve.Domain.T0 + fraction * (curve.Domain.T1 - curve.Domain.T0)
            point = curve.PointAt(t)
            self.assertAlmostEqual(math.hypot(point.X - 4, point.Y - 5), 2)
        parameter = (adaptor.LastParameter() if edge.Orientation() == ocp.TopAbs_REVERSED
                     else adaptor.FirstParameter())
        start = adaptor.Value(parameter)
        self.assertAlmostEqual(curve.PointAtStart.X, start.X())
        self.assertAlmostEqual(curve.PointAtStart.Y, start.Y())
        self.assertAlmostEqual(curve.PointAtStart.Z, start.Z())
        extrusion = ocp.brep({"operation": "extrude_curve", "objects": [duplicated],
                              "parameters": {"distance": 2}})
        self.assertAlmostEqual(extrusion["metrics"]["area"], 2 * math.pi, places=5)

    def test_duplicate_brep_edges_copies_lines_and_checks_indices(self):
        request = {"operation": "duplicate_edges", "objects": [self.box()]}
        result = ocp.brep(request)
        lines = [record["geometry"]["curve"]["Line"] for record in result["objects"]]
        self.assertEqual(len(lines), 12)
        lengths = [math.dist(common.xyz(line["a"]), common.xyz(line["b"])) for line in lines]
        self.assertCountEqual(lengths, [2.] * 4 + [3.] * 4 + [4.] * 4)
        with self.assertRaisesRegex(common.BridgeError, "index is outside"):
            ocp.brep(dict(request, parameters={"edges": [12]}))
        with self.assertRaisesRegex(common.BridgeError, "requires one object"):
            ocp.brep(dict(request, objects=[]))
        sphere, = ocp.brep({"operation": "sphere"})["objects"]
        result = ocp.brep(dict(request, objects=[sphere]))
        self.assertEqual(len(result["objects"]), 1)
        self.assertEqual(len(result["warnings"]), 2)
        self.assertTrue(all("degenerate boundary" in warning for warning in result["warnings"]))

    def test_duplicate_brep_full_rim_extrudes_to_the_expected_cylinder(self):
        cylinder = ocp.brep({"operation": "cylinder", "parameters": {"radius": 2, "height": 3}})
        edges = ocp.brep({"operation": "duplicate_edges", "objects": cylinder["objects"]})
        rims = [edge for edge in edges["objects"] if "Nurbs" in edge["geometry"]["curve"]]
        self.assertEqual(len(rims), 2)
        destination = self.root / "cylinder-rims.3dm"
        bridge.export_3dm({"path": str(destination), "objects": rims})
        restored = bridge.import_3dm({"path": str(destination)})
        for rim in restored["objects"]:
            result = ocp.brep({"operation": "extrude_curve", "objects": [rim],
                               "parameters": {"distance": 2, "solid": True},
                               "document": restored["document"]})
            self.assertAlmostEqual(result["metrics"]["volume"], 8 * math.pi, delta=1e-6)
            self.assertAlmostEqual(result["metrics"]["area"], 16 * math.pi, delta=1e-5)

    def test_duplicate_brep_borders_preserves_outer_and_inner_closed_curves(self):
        plane = ocp.gp_Pln(ocp.gp_Pnt(0, 0, 0), ocp.gp_Dir(0, 0, 1))
        outer = ocp.BRepBuilderAPI_MakeFace(plane, -3, 3, -3, 3).Face()
        inner = ocp.BRepBuilderAPI_MakeFace(plane, -1, 1, -1, 1).Face()
        ring = ocp.BRepAlgoAPI_Cut(outer, inner).Shape()
        request = {"operation": "duplicate_borders",
                   "objects": [self.box(), ocp.shape_record(ring, "Plate")]}
        result = ocp.brep(request)
        self.assertEqual(len(result["objects"]), 2)
        self.assertTrue(any("Object 1 has no free boundary" in warning for warning in result["warnings"]))
        widths = []
        for record in result["objects"]:
            data = record["geometry"]["curve"]["PolyCurve"]
            self.assertTrue(data["closed"])
            self.assertEqual(len(data["segments"]), 4)
            curve = bridge.curve_to_rhino(record["geometry"]["curve"])
            widths.append(curve.GetBoundingBox().Max.X - curve.GetBoundingBox().Min.X)
        self.assertCountEqual(widths, [2., 6.])
        destination = self.root / "plate-borders.3dm"
        bridge.export_3dm({"path": str(destination), "objects": result["objects"]})
        self.assertTrue(all(isinstance(obj.Geometry, rhino.PolyCurve) and obj.Geometry.IsClosed
                            for obj in rhino.File3dm.Read(str(destination)).Objects))
        with self.assertRaisesRegex(common.BridgeError, "no free boundary"):
            ocp.brep(dict(request, objects=[self.box()]))

    def test_duplicate_brep_borders_omits_internal_seams_and_joins_mixed_edges(self):
        from OCP.BRepAdaptor import BRepAdaptor_Surface
        from OCP.GeomAbs import GeomAbs_Cylinder
        from OCP.gp import gp_Circ

        cylinder = ocp.BRepPrimAPI_MakeCylinder(2., 4.).Shape()
        wall, = (face for face in ocp.explore(cylinder, ocp.TopAbs_FACE)
                 if BRepAdaptor_Surface(ocp.TopoDS.Face_s(face)).GetType() == GeomAbs_Cylinder)
        circle = gp_Circ(ocp.gp_Ax2(ocp.gp_Pnt(5, 0, 0), ocp.gp_Dir(0, 0, 1)), 1.)
        arc = ocp.BRepBuilderAPI_MakeEdge(circle, 0., math.pi).Edge()
        line = ocp.BRepBuilderAPI_MakeEdge(ocp.gp_Pnt(4, 0, 0), ocp.gp_Pnt(6, 0, 0)).Edge()
        wire = ocp.BRepBuilderAPI_MakeWire(arc, line).Wire()
        plate = ocp.BRepBuilderAPI_MakeFace(wire, True).Face()
        result = ocp.brep({"operation": "duplicate_borders",
                           "objects": [ocp.shape_record(wall, "Cylinder wall"), ocp.shape_record(plate, "Plate")]})
        a, b, mixed = [record["geometry"]["curve"] for record in result["objects"]]
        circles = [bridge.curve_to_rhino(item) for item in (a, b)]
        self.assertTrue(all(curve.IsClosed for curve in circles))
        self.assertCountEqual([curve.PointAtStart.Z for curve in circles], [0., 4.])
        self.assertTrue(mixed["PolyCurve"]["closed"])
        self.assertCountEqual([next(iter(seg)) for seg in mixed["PolyCurve"]["segments"]], ["Nurbs", "Line"])
        self.assertTrue(bridge.curve_to_rhino(mixed).IsClosed)

    def test_project_onto_brep_returns_points_and_curves_at_each_sheet(self):
        body = self.box(origin=p(-2, -2, 0), size=p(4, 4, 2))
        point = {"geometry": {"kind": "point", "point": p(0, 0, 4)}, "name": "Aim"}
        line = {"geometry": {"kind": "curve", "curve": {"Line": {"a": p(-1, 0, 4), "b": p(1, 0, 4)}}}}
        miss = {"geometry": {"kind": "point", "point": p(10, 0, 4)}}
        response = ocp.brep({"operation": "project_to_brep", "objects": [point, body, line, miss]})
        points = [row["geometry"]["point"] for row in response["objects"] if row["geometry"]["kind"] == "point"]
        curves = [row["geometry"]["curve"]["Line"] for row in response["objects"] if row["geometry"]["kind"] == "curve"]
        self.assertCountEqual(points, [p(0, 0, 0), p(0, 0, 2)])
        self.assertCountEqual([curve["a"]["z"] for curve in curves], [0, 2])
        for curve in curves:
            self.assertAlmostEqual(math.dist(common.xyz(curve["a"]), common.xyz(curve["b"])), 2)
        self.assertTrue(any("Source 3 did not intersect" in warning for warning in response["warnings"]))
        with self.assertRaisesRegex(common.BridgeError, "No source geometry intersected"):
            ocp.brep({"operation": "project_to_brep", "objects": [body, miss]})

    def test_project_onto_brep_scales_source_units_and_honors_custom_direction(self):
        cylinder, = ocp.brep({"operation": "cylinder", "parameters": {"radius": 2, "height": 4}})["objects"]
        line = {"geometry": {"kind": "curve", "curve": {"Line": {"a": p(1, .1, .1), "b": p(1, .1, .3)}}}}
        point = {"geometry": {"kind": "point", "point": p(1, .1, .2)}}
        result = ocp.brep({"operation": "project_to_brep", "objects": [cylinder, line, point],
                           "parameters": {"direction": p(1, 0, 0)}, "document": {"units": 3}})
        self.assertEqual(len(result["objects"]), 4)
        for record in result["objects"]:
            geometry = record["geometry"]
            if geometry["kind"] == "point":
                self.assertAlmostEqual(abs(geometry["point"]["x"]), math.sqrt(3), places=6)
                self.assertAlmostEqual(geometry["point"]["z"], 2)
            else:
                curve = bridge.curve_to_rhino(geometry["curve"])
                for point in (curve.PointAtStart, curve.PointAtEnd):
                    self.assertAlmostEqual(math.hypot(point.X, point.Y), 2, places=6)
                self.assertCountEqual([curve.PointAtStart.Z, curve.PointAtEnd.Z], [1, 3])

    def test_split_surface_with_projected_circle_preserves_inner_and_outer_areas(self):
        plane = ocp.gp_Pln(ocp.gp_Pnt(0, 0, 0), ocp.gp_Dir(0, 0, 1))
        plate = ocp.BRepBuilderAPI_MakeFace(plane, -3, 3, -2, 2).Face()
        circle = rhino.Circle(rhino.Point3d(0, 0, 5), 1)
        cutter = {"geometry": {"kind": "curve",
                               "curve": bridge.curve_from_rhino(rhino.NurbsCurve.CreateFromCircle(circle))}}
        request = {"operation": "split_surface_curves", "objects": [ocp.shape_record(plate, "Plate"), cutter]}
        result = ocp.brep(request)
        area = sorted(ocp.surface_area(ocp.shape_from_record(piece, [])) for piece in result["objects"])
        self.assertEqual(len(area), 2)
        self.assertAlmostEqual(area[0], math.pi, places=6)
        self.assertAlmostEqual(area[1], 24 - math.pi, places=6)
        self.assertAlmostEqual(result["metrics"]["area"], 24)
        miss = {"geometry": {"kind": "curve", "curve": {"Line": {"a": p(7, 0, 3), "b": p(7, 4, 3)}}}}
        with self.assertRaisesRegex(common.BridgeError, "did not divide"):
            ocp.brep(dict(request, objects=[request["objects"][0], miss]))

    def test_split_surface_with_projected_line_keeps_adjacent_faces_joined(self):
        faces = []
        for vertices in ([(0, 0, 0), (6, 0, 0), (6, 4, 0), (0, 4, 0)],
                         [(0, 0, 0), (0, 4, 0), (0, 4, 3), (0, 0, 3)]):
            wire = ocp.BRepBuilderAPI_MakePolygon()
            for vertex in vertices:
                wire.Add(ocp.gp_Pnt(*vertex))
            wire.Close()
            faces.append(ocp.BRepBuilderAPI_MakeFace(wire.Wire(), True).Face())
        folded = ocp.shape_record(ocp.sew_faces(faces, False), "Folded sheet")
        cutter = {"geometry": {"kind": "curve", "curve": {"Line": {"a": p(-2, 2, 5), "b": p(8, 2, 5)}}}}
        result = ocp.brep({"operation": "split_surface_curves", "objects": [cutter, folded]})
        self.assertEqual(len(result["objects"]), 2)
        for record in result["objects"]:
            shell = ocp.shape_from_record(record, [])
            self.assertEqual(shell.ShapeType(), ocp.TopAbs_SHELL)
            self.assertEqual(len(list(ocp.explore(shell, ocp.TopAbs_FACE))), 2)
            self.assertAlmostEqual(ocp.surface_area(shell), 18)
        destination = self.root / "split-folded-sheet.step"
        ocp.export_step(dict(result, path=str(destination)))
        restored = ocp.import_step({"path": str(destination)})
        self.assertAlmostEqual(restored["metrics"]["area"], 36)
        self.assertEqual(restored["metrics"]["faces"], 4)

    def test_brep_make_2d_removes_occlusion_and_exports_separate_layers(self):
        cover = self.box(origin=p(0, 0, 2), size=p(5, 4, 1))
        part = self.box(origin=p(1, 1, 0), size=p(2, 1, 1))
        request = {"operation": "make_brep_drawing", "objects": [cover, part],
                   "parameters": {"view_plane": {"origin": p(10, 20, 0)}}}
        visible = ocp.brep(request)
        self.assertEqual(len(visible["objects"]), 4)
        self.assertCountEqual(list(visible["document"]["model_layer_styles"]), ["Make2D::Visible"])
        request["parameters"]["hidden_lines"] = True
        drawing = ocp.brep(request)
        exterior = [record for record in drawing["objects"] if record["layer"] == "Make2D::Visible"]
        interior = [record for record in drawing["objects"] if record["layer"] == "Make2D::Hidden"]
        self.assertEqual(len(exterior), 4)
        self.assertEqual(len(interior), 4)
        ends = [point for record in exterior for point in record["geometry"]["curve"]["Line"].values()]
        self.assertCountEqual({(point["x"], point["y"], point["z"]) for point in ends},
                              [(-10, -20, 0), (-5, -20, 0), (-10, -16, 0), (-5, -16, 0)])
        destination = self.root / "make-2d.3dm"
        bridge.export_3dm(dict(drawing, path=str(destination), layer_styles=drawing["document"]["model_layer_styles"]))
        restored = bridge.import_3dm({"path": str(destination)})
        self.assertCountEqual([record["layer"] for record in restored["objects"]],
                              ["Make2D::Visible"] * 4 + ["Make2D::Hidden"] * 4)

    def test_brep_make_2d_preserves_circular_and_side_silhouettes(self):
        cylinder, = ocp.brep({"operation": "cylinder", "parameters": {"radius": 2, "height": 4}})["objects"]
        request = {"operation": "make_brep_drawing", "objects": [cylinder],
                   "parameters": {"hidden_lines": True}}
        top = ocp.brep(request)
        circle, = top["objects"]
        curve = bridge.curve_to_rhino(circle["geometry"]["curve"])
        self.assertTrue(curve.IsClosed)
        for fraction in (0, .12, .27, .49, .61, .83, 1):
            pos = curve.PointAt(curve.Domain.T0 + fraction * (curve.Domain.T1 - curve.Domain.T0))
            self.assertAlmostEqual(math.hypot(pos.X, pos.Y), 2)
            self.assertEqual(pos.Z, 0)
        request["parameters"]["view_plane"] = {"normal": p(0, -1, 0), "x_axis": p(1, 0, 0)}
        side = ocp.brep(request)
        self.assertEqual(len(side["objects"]), 4)
        edges = [bridge.curve_to_rhino(item["geometry"]["curve"]) for item in side["objects"]]
        limits = [(c.GetBoundingBox().Min.X, c.GetBoundingBox().Max.X,
                   c.GetBoundingBox().Min.Y, c.GetBoundingBox().Max.Y) for c in edges]
        self.assertCountEqual(limits, [(-2, 2, 0, 0), (-2, 2, 4, 4), (-2, -2, 0, 4), (2, 2, 0, 4)])

    def test_brep_section_joins_edges_and_returns_tangent_points(self):
        request = {"operation": "section_brep", "objects": [self.box()],
                   "parameters": {"origin": p(0, 0, 1)}}
        result = ocp.brep(request)
        outline, = result["objects"]
        curve = outline["geometry"]["curve"]["PolyCurve"]
        self.assertTrue(curve["closed"])
        self.assertEqual(len(curve["segments"]), 4)
        self.assertTrue(all(point["z"] == 1 for segment in curve["segments"]
                            for point in segment["Line"].values()))
        sphere, = ocp.brep({"operation": "sphere", "parameters": {"radius": 2}})["objects"]
        point, = ocp.brep(dict(request, objects=[sphere], parameters={"origin": p(0, 0, 2)}))["objects"]
        self.assertEqual(point["geometry"]["kind"], "point")
        self.assertLess(math.dist(common.xyz(point["geometry"]["point"]), (0, 0, 2)), 1e-12)
        with self.assertRaisesRegex(common.BridgeError, "did not intersect"):
            ocp.brep(dict(request, parameters={"origin": p(0, 0, 5)}))

    def test_brep_contour_preserves_circles_and_plane_spacing(self):
        cylinder, = ocp.brep({"operation": "cylinder", "parameters": {"radius": 2, "height": 4}})["objects"]
        request = {"operation": "contour_brep", "objects": [cylinder],
                   "parameters": {"origin": p(0, 0, .5), "spacing": 1}}
        result = ocp.brep(request)
        curves = [bridge.curve_to_rhino(record["geometry"]["curve"]) for record in result["objects"]]
        self.assertEqual([curve.PointAtStart.Z for curve in curves], [.5, 1.5, 2.5, 3.5])
        for curve in curves:
            self.assertTrue(curve.IsClosed)
            mid = curve.PointAt((curve.Domain.T0 + curve.Domain.T1) / 2)
            self.assertAlmostEqual(math.hypot(mid.X, mid.Y), 2)
            self.assertAlmostEqual(mid.Z, curve.PointAtStart.Z)
        with self.assertRaisesRegex(common.BridgeError, "limit of 64 planes"):
            ocp.brep(dict(request, parameters={"spacing": .01}))

    def test_brep_sweep_two_rails_matches_curved_boundaries_through_step(self):
        def quarter(radius):
            arc = rhino.Arc(rhino.Point3d(radius, 0, 0),
                            rhino.Point3d(radius / math.sqrt(2), radius / math.sqrt(2), 0),
                            rhino.Point3d(0, radius, 0))
            return {"geometry": {"kind": "curve", "curve": bridge.curve_from_rhino(
                rhino.NurbsCurve.CreateFromArc(arc))}}

        def line(a, b):
            return {"geometry": {"kind": "curve", "curve": {"Line": {"a": a, "b": b}}}}

        objects = [quarter(1), quarter(3), line(p(1, 0), p(3, 0)), line(p(0, 1), p(0, 3))]
        result = ocp.brep({"operation": "sweep_two", "objects": objects})
        self.assertAlmostEqual(result["metrics"]["area"], 2 * math.pi, places=6)
        self.assertEqual(result["metrics"]["volume"], 0)
        boundary = ocp.brep({"operation": "duplicate_borders", "objects": result["objects"]})
        outline, = boundary["objects"]
        curves = outline["geometry"]["curve"]["PolyCurve"]["segments"]
        self.assertEqual(len(curves), 4)
        radii = []
        for curve in curves:
            native = bridge.curve_to_rhino(curve)
            start, end = native.PointAtStart, native.PointAtEnd
            radius = math.hypot(start.X, start.Y)
            if math.isclose(radius, math.hypot(end.X, end.Y)):
                position = native.PointAt((native.Domain.T0 + native.Domain.T1) / 2)
                self.assertAlmostEqual(math.hypot(position.X, position.Y), radius)
                radii.append(math.hypot(position.X, position.Y))
        self.assertCountEqual([round(radius, 7) for radius in radii], [1., 3.])
        path = self.root / "two-rail-sweep.step"
        ocp.export_step({"path": str(path), "objects": result["objects"]})
        self.assertAlmostEqual(ocp.import_step({"path": str(path)})["metrics"]["area"],
                               2 * math.pi, places=6)

    def test_brep_sweep_two_rails_extends_one_section_and_accepts_reversed_inputs(self):
        def line(a, b):
            return {"geometry": {"kind": "curve", "curve": {"Line": {"a": a, "b": b}}}}

        first_rail = line(p(), p(0, 0, 4))
        second_rail = line(p(3, 0, 4), p(2, 0, 0))
        section = line(p(2.5, 0, 2), p(0, 0, 2))
        request = {"operation": "sweep_two", "objects": [first_rail, second_rail, section]}
        result = ocp.brep(request)
        self.assertAlmostEqual(result["metrics"]["area"], 10)
        self.assertEqual(result["metrics"]["faces"], 2)
        far = line(p(2.5, 1, 2), p(0, 0, 2))
        with self.assertRaisesRegex(common.BridgeError, "must touch both rails"):
            ocp.brep(dict(request, objects=[first_rail, second_rail, far]))

    def test_brep_planar_surfaces_preserve_nested_circular_boundaries_through_step(self):
        def circle(radius):
            plane = {"origin": p(4, 5, 6), "x_axis": p(0, 1, 0), "y_axis": p(0, 0, 1)}
            return {"geometry": {"kind": "curve", "curve": {"Circle": {
                "radius": radius, "plane": plane}}}}

        request = {"operation": "planar_srf", "objects": [circle(2), circle(3), circle(1)]}
        result = ocp.brep(request)
        self.assertEqual(len(result["objects"]), 2)
        self.assertEqual(result["metrics"]["faces"], 2)
        self.assertAlmostEqual(result["metrics"]["area"], 6 * math.pi, places=6)
        borders = ocp.brep({"operation": "duplicate_borders", "objects": result["objects"]})
        self.assertEqual(len(borders["objects"]), 3)
        for record in borders["objects"]:
            curve = bridge.curve_to_rhino(record["geometry"]["curve"])
            self.assertTrue(curve.IsClosed)
            for fraction in (0.0, 0.3, 0.6):
                position = curve.PointAt(curve.Domain.T0 + fraction * (curve.Domain.T1 - curve.Domain.T0))
                self.assertAlmostEqual(position.X, 4)
                radius = math.hypot(position.Y - 5, position.Z - 6)
                self.assertAlmostEqual(radius, round(radius))
        path = self.root / "nested-planar-surfaces.step"
        ocp.export_step({"path": str(path), "objects": result["objects"]})
        self.assertAlmostEqual(ocp.import_step({"path": str(path)})["metrics"]["area"],
                               6 * math.pi, places=6)

    def test_brep_planar_surfaces_keep_partial_overlaps_separate_and_reject_invalid_planes(self):
        def rectangle(x, z=0):
            return {"geometry": {"kind": "curve", "curve": {"Polyline": {
                "closed": True, "points": [p(x, 0, z), p(x + 2, 0, z), p(x + 2, 2, z), p(x, 2, z)]}}}}

        request = {"operation": "planar_srf", "objects": [rectangle(0), rectangle(1)]}
        result = ocp.brep(request)
        self.assertEqual(result["metrics"]["faces"], 2)
        self.assertAlmostEqual(result["metrics"]["area"], 8)
        with self.assertRaisesRegex(common.BridgeError, "same plane"):
            ocp.brep(dict(request, objects=[rectangle(0), rectangle(1, 1)]))
        bow_tie = rectangle(0)
        points = bow_tie["geometry"]["curve"]["Polyline"]["points"]
        points[1], points[2] = points[2], points[1]
        with self.assertRaisesRegex(common.BridgeError, "non-self-intersecting"):
            ocp.brep(dict(request, objects=[bow_tie]))

    def test_brep_intersect_objects_finds_points_overlaps_and_solid_crossings(self):
        def line(name, a, b):
            return {"name": name, "geometry": {"kind": "curve", "curve": {"Line": {"a": a, "b": b}}}}

        horizontal = line("Horizontal", p(-1, 1, 1), p(3, 1, 1))
        vertical = line("Vertical", p(1, 1, 0), p(1, 1, 2))
        request = {"operation": "intersect_objects", "objects": [horizontal, vertical]}
        crossing, = ocp.brep(request)["objects"]
        self.assertEqual(crossing["name"], "Intersection Horizontal × Vertical")
        self.assertEqual(crossing["geometry"], {"kind": "point", "point": p(1, 1, 1)})
        partial = line("Partial", p(2, 1, 1), p(4, 1, 1))
        overlap, = ocp.brep(dict(request, objects=[horizontal, partial]))["objects"]
        limits = overlap["geometry"]["curve"]["Line"]
        self.assertCountEqual(limits.values(), [p(2, 1, 1), p(3, 1, 1)])
        solid_points = ocp.brep(dict(request, objects=[horizontal, self.box()]))["objects"]
        self.assertCountEqual([record["geometry"]["point"] for record in solid_points], [p(0, 1, 1), p(2, 1, 1)])
        separate = line("Separate", p(0, 5, 0), p(3, 5, 0))
        with self.assertRaisesRegex(common.BridgeError, "did not intersect"):
            ocp.brep(dict(request, objects=[horizontal, separate]))

    def test_brep_intersect_objects_preserves_curved_intersections_through_3dm(self):
        sphere, = ocp.brep({"operation": "sphere", "parameters": {"radius": 2}})["objects"]
        plane = ocp.gp_Pln(ocp.gp_Pnt(0, 0, 1), ocp.gp_Dir(0, 0, 1))
        face = ocp.BRepBuilderAPI_MakeFace(plane, -3, 3, -3, 3).Face()
        request = {"operation": "intersect_objects", "objects": [sphere, ocp.shape_record(face, "Plane")]}
        result = ocp.brep(request)
        path = self.root / "intersection.3dm"
        bridge.export_3dm({"path": str(path), "objects": result["objects"]})
        record, = bridge.import_3dm({"path": str(path)})["objects"]
        curve = bridge.curve_to_rhino(record["geometry"]["curve"])
        self.assertTrue(curve.IsClosed)
        for fraction in (0.0, 0.3, 0.6):
            point = curve.PointAt(curve.Domain.T0 + fraction * (curve.Domain.T1 - curve.Domain.T0))
            self.assertAlmostEqual(point.Z, 1)
            self.assertAlmostEqual(math.hypot(point.X, point.Y), math.sqrt(3))

    def test_brep_pull_points_and_curves_follow_cylindrical_face_normals(self):
        from OCP.GeomAbs import GeomAbs_Cylinder

        cylinder, = ocp.brep({"operation": "cylinder", "parameters": {"radius": 2, "height": 4}})["objects"]
        source_point = {"geometry": {"kind": "point", "point": p(.003, .001, .002)}}
        source_curve = {"geometry": {"kind": "curve", "curve": {"Line": {
            "a": p(.003, .001, .001), "b": p(.001, .003, .003)}}}}
        shape = ocp.shape_from_record(cylinder, [])
        face_index = next(index for index, face in enumerate(ocp.explore(shape, ocp.TopAbs_FACE))
                          if ocp.BRepAdaptor_Surface(ocp.TopoDS.Face_s(face)).GetType() == GeomAbs_Cylinder)
        request = {"operation": "pull_to_brep", "document": {"units": 4},
                   "objects": [cylinder, source_point, source_curve], "parameters": {"face_index": face_index}}
        point, curve = [record["geometry"] for record in ocp.brep(request)["objects"]]
        target = (6 / math.sqrt(10), 2 / math.sqrt(10), 2)
        self.assertLess(math.dist(common.xyz(point["point"]), target), 1e-10)
        native = bridge.curve_to_rhino(curve["curve"])
        for fraction in (0.0, 0.23, 0.61, 1.0):
            position = native.PointAt(native.Domain.T0 + fraction * (native.Domain.T1 - native.Domain.T0))
            self.assertAlmostEqual(math.hypot(position.X, position.Y), 2, delta=1e-5)
            self.assertAlmostEqual(position.Z, 1 + 2 * fraction, delta=1e-6)
        with self.assertRaisesRegex(common.BridgeError, "face index"):
            ocp.brep(dict(request, parameters={"face_index": 99}))

    def test_brep_pull_clips_curves_to_trimmed_faces(self):
        plane = ocp.gp_Pln(ocp.gp_Pnt(), ocp.gp_Dir(0, 0, 1))
        face = ocp.BRepBuilderAPI_MakeFace(plane, -1, 1, -1, 1).Face()
        line = {"geometry": {"kind": "curve", "curve": {"Line": {"a": p(-2, 0, 2), "b": p(2, 0, 2)}}}}
        request = {"operation": "pull_to_brep", "objects": [ocp.shape_record(face, "Face"), line]}
        record, = ocp.brep(request)["objects"]
        corner = bridge.curve_to_rhino(record["geometry"]["curve"])
        self.assertAlmostEqual(corner.PointAtStart.DistanceTo(rhino.Point3d(-1, 0, 0)), 0)
        self.assertAlmostEqual(corner.PointAtEnd.DistanceTo(rhino.Point3d(1, 0, 0)), 0)

    def test_brep_extract_isocurves_respects_trims_and_direction(self):
        plane = ocp.gp_Pln(ocp.gp_Pnt(), ocp.gp_Dir(0, 0, 1))
        outer = ocp.BRepBuilderAPI_MakeFace(plane, -3, 3, -3, 3).Face()
        hole = ocp.BRepBuilderAPI_MakeFace(plane, -1, 1, -1, 1).Face()
        ring = ocp.BRepAlgoAPI_Cut(outer, hole).Shape()
        request = {"operation": "extract_isocurves", "objects": [ocp.shape_record(ring, "Ring")],
                   "parameters": {"iso_direction": "u", "v": .5}}

        def endpoints(result):
            curves = [item["geometry"]["curve"]["Line"] for item in result["objects"]]
            self.assertTrue(all(point["y"] == point["z"] == 0 for curve in curves for point in curve.values()))
            return [tuple(sorted(point["x"] for point in curve.values())) for curve in curves]

        self.assertCountEqual(endpoints(ocp.brep(request)), [(-3, -1), (1, 3)])
        self.assertEqual(endpoints(ocp.brep(dict(request, parameters=dict(request["parameters"], ignore_trims=True)))),
                         [(-3, 3)])
        with self.assertRaisesRegex(common.BridgeError, "between 0 and 1"):
            ocp.brep(dict(request, parameters=dict(request["parameters"], v=1.1)))

    def test_brep_extract_isocurves_preserves_closed_exact_curves_on_nurbs_surface(self):
        from OCP.GeomAbs import GeomAbs_Cylinder

        cylinder = ocp.BRepPrimAPI_MakeCylinder(2, 4).Shape()
        wall = next(ocp.TopoDS.Face_s(face) for face in ocp.explore(cylinder, ocp.TopAbs_FACE)
                    if ocp.BRepAdaptor_Surface(ocp.TopoDS.Face_s(face)).GetType() == GeomAbs_Cylinder)
        surface = ocp.BRepBuilderAPI_NurbsConvert(wall, True).Shape()
        request = {"operation": "extract_isocurves", "objects": [ocp.shape_record(surface, "NURBS cylinder")],
                   "parameters": {"iso_direction": "both", "u": .25, "v": .3}}
        records = ocp.brep(request)["objects"]
        self.assertEqual([record["name"] for record in records], ["U isocurve", "V isocurve"])
        circle, upright = [bridge.curve_to_rhino(record["geometry"]["curve"]) for record in records]
        self.assertTrue(circle.IsClosed)
        for fraction in (0.0, 0.27, 0.63):
            position = circle.PointAt(circle.Domain.T0 + fraction * (circle.Domain.T1 - circle.Domain.T0))
            self.assertAlmostEqual(math.hypot(position.X, position.Y), 2)
            self.assertAlmostEqual(position.Z, 1.2)
        self.assertCountEqual([upright.PointAtStart.Z, upright.PointAtEnd.Z], [0, 4])

    def test_brep_extract_isocurves_omits_collapsed_curve_at_sphere_pole(self):
        sphere = ocp.brep({"operation": "sphere", "parameters": {"radius": 2}})["objects"]
        request = {"operation": "extract_isocurves", "objects": sphere, "parameters": {"v": 1}}
        result = ocp.brep(request)
        self.assertEqual([record["name"] for record in result["objects"]], ["V isocurve"])
        self.assertIn("The U isocurve collapses at this parameter", result["warnings"])

    def test_brep_untrim_holes_can_preserve_one_hole_and_duplicate_a_removed_trim(self):
        plane = ocp.gp_Pln(ocp.gp_Pnt(0, 0, 2), ocp.gp_Dir(0, 0, 1))
        outer = ocp.BRepBuilderAPI_MakeFace(plane, -5, 5, -5, 5).Face()
        small = ocp.BRepBuilderAPI_MakeFace(plane, -3, -2, -1, 0).Face()
        large = ocp.BRepBuilderAPI_MakeFace(plane, 1, 3, 0, 2).Face()
        perforated = ocp.BRepAlgoAPI_Cut(outer, ocp.compound([small, large])).Shape()
        request = {"operation": "untrim_holes", "objects": [ocp.shape_record(perforated, "Perforated plate")]}
        full = ocp.brep(request)
        self.assertAlmostEqual(full["metrics"]["area"], 100)
        partial = ocp.brep(dict(request, parameters={"holes": [0, 0], "keep_trim_curves": True}))
        self.assertIn(round(partial["metrics"]["area"], 6), [96, 99])
        face, removed = partial["objects"]
        self.assertEqual(len(list(ocp.explore(ocp.shape_from_record(face, []), ocp.TopAbs_WIRE))), 2)
        curve = bridge.curve_to_rhino(removed["geometry"]["curve"])
        self.assertTrue(curve.IsClosed)
        self.assertAlmostEqual(curve.PointAtStart.Z, 2)
        with self.assertRaisesRegex(common.BridgeError, "Hole indices"):
            ocp.brep(dict(request, parameters={"holes": [2]}))

    def test_brep_untrim_holes_restores_transformed_curved_face_through_step(self):
        from OCP.GeomAbs import GeomAbs_Cylinder

        cylinder = ocp.BRepPrimAPI_MakeCylinder(2, 4).Shape()
        wall = next(face for face in ocp.explore(cylinder, ocp.TopAbs_FACE)
                    if ocp.BRepAdaptor_Surface(ocp.TopoDS.Face_s(face)).GetType() == GeomAbs_Cylinder)
        block = ocp.BRepPrimAPI_MakeBox(ocp.gp_Pnt(-3, -.4, 1), 2, .8, 2).Shape()
        perforated = ocp.BRepAlgoAPI_Cut(wall, block).Shape()
        location = ocp.gp_Trsf()
        location.SetTranslation(ocp.gp_Vec(5, 6, 7))
        positioned = ocp.BRepBuilderAPI_Transform(perforated, location, False).Shape()
        original = ocp.shape_record(positioned, "Cylinder with window")
        request = {"operation": "untrim_holes", "objects": [original]}
        result = ocp.brep(request)
        self.assertLess(ocp.metrics(positioned)["area"], result["metrics"]["area"])
        self.assertAlmostEqual(result["metrics"]["area"], 16 * math.pi, places=6)
        path = self.root / "untrimmed-cylinder.step"
        ocp.export_step({"path": str(path), "objects": result["objects"]})
        restored = ocp.import_step({"path": str(path)})
        self.assertAlmostEqual(restored["metrics"]["area"], 16 * math.pi, places=6)
        vertices = restored["objects"][0]["geometry"]["mesh"]["positions"]
        self.assertAlmostEqual(min(vertex["z"] for vertex in vertices), 7)
        self.assertAlmostEqual(max(vertex["z"] for vertex in vertices), 11)

    def test_brep_extract_surfaces_keeps_the_unselected_faces_joined(self):
        source = dict(self.box(), layer="Panels")
        request = {"operation": "extract_surfaces", "objects": [source], "parameters": {"faces": [0]}}
        copied = ocp.brep(request)
        face, = copied["objects"]
        self.assertEqual(face["layer"], "Panels")
        self.assertAlmostEqual(copied["metrics"]["area"], 12)
        separated = ocp.brep(dict(request, parameters={"faces": [0, 0], "copy": False}))
        removed, remainder = separated["objects"]
        self.assertTrue(removed["name"].startswith("Extracted face"))
        rest = ocp.shape_from_record(remainder, [])
        self.assertEqual(rest.ShapeType(), ocp.TopAbs_SHELL)
        self.assertEqual(len(list(ocp.explore(rest, ocp.TopAbs_FACE))), 5)
        self.assertAlmostEqual(separated["metrics"]["area"], 52)
        rebuilt = ocp.brep({"operation": "join_surfaces", "objects": separated["objects"]})
        self.assertAlmostEqual(rebuilt["metrics"]["volume"], 24)
        self.assertEqual(ocp.brep(dict(request, parameters={"faces": [], "copy": False}))["metrics"]["faces"], 6)
        with self.assertRaisesRegex(common.BridgeError, "Face indices"):
            ocp.brep(dict(request, parameters={"faces": [6]}))

    def test_brep_extract_surfaces_preserves_untouched_solid_parts(self):
        a = ocp.shape_from_record(self.box(), [])
        b = ocp.shape_from_record(self.box(origin=p(10, 0, 0)), [])
        both = ocp.shape_record(ocp.compound([a, b]), "Two boxes")
        result = ocp.brep({"operation": "extract_surfaces", "objects": [both],
                           "parameters": {"faces": [0], "copy": False}})
        parts = [ocp.shape_from_record(record, []) for record in result["objects"]]
        self.assertCountEqual([part.ShapeType() for part in parts],
                              [ocp.TopAbs_FACE, ocp.TopAbs_SHELL, ocp.TopAbs_SOLID])
        self.assertAlmostEqual(result["metrics"]["volume"], 24)

    def test_brep_pipe_supports_flat_open_and_tapered_ends(self):
        rail = {"name": "Axis", "geometry": {"kind": "curve", "curve": {"Line": {"a": p(0, 0, 4), "b": p()}}}}
        request = {"operation": "pipe_curves", "objects": [rail]}
        solid = ocp.brep(request)
        self.assertEqual(solid["objects"][0]["name"], "Pipe Axis")
        self.assertEqual(solid["metrics"]["faces"], 3)
        self.assertAlmostEqual(solid["metrics"]["volume"], 4 * math.pi)
        uncapped = ocp.brep(dict(request, parameters={"cap": False}))
        self.assertEqual(uncapped["metrics"]["volume"], 0)
        self.assertEqual(len(ocp.brep({"operation": "duplicate_borders", "objects": uncapped["objects"]})["objects"]), 2)
        tapered = ocp.brep(dict(request, parameters={"end_radius": 2}))
        path = self.root / "tapered-pipe.step"
        ocp.export_step({"path": str(path), "objects": tapered["objects"]})
        restored = ocp.import_step({"path": str(path)})
        self.assertAlmostEqual(restored["metrics"]["volume"], 28 * math.pi / 3, places=6)
        section = ocp.brep({"operation": "section_brep", "objects": restored["objects"],
                            "parameters": {"origin": p(0, 0, 1)}})
        curve, = [bridge.curve_to_rhino(record["geometry"]["curve"]) for record in section["objects"]]
        self.assertAlmostEqual(curve.PointAtStart.DistanceTo(rhino.Point3d(0, 0, 1)), 1.75)

    def test_brep_pipe_closes_circular_rails_with_constant_radius(self):
        plane = {"origin": p(), "x_axis": p(1), "y_axis": p(0, 1)}
        circle = {"geometry": {"kind": "curve", "curve": {"Circle": {"radius": 4, "plane": plane}}}}
        request = {"operation": "pipe_curves", "objects": [circle], "parameters": {"cap": False}}
        result = ocp.brep(request)
        self.assertAlmostEqual(result["metrics"]["volume"], 8 * math.pi**2, places=5)
        self.assertAlmostEqual(result["metrics"]["area"], 16 * math.pi**2, places=5)
        with self.assertRaisesRegex(common.BridgeError, "constant radius"):
            ocp.brep(dict(request, parameters={"end_radius": 2}))

    def test_brep_cone_and_frustum_keep_dimensions_along_custom_axis(self):
        parameters = {"origin": p(1, 2, 3), "direction": p(0, 1, 0), "height": 4, "radius": 3}
        request = {"operation": "cone", "parameters": parameters}
        cone = ocp.brep(request)
        self.assertEqual(cone["metrics"]["faces"], 2)
        self.assertAlmostEqual(cone["metrics"]["volume"], 12 * math.pi)
        frustum = ocp.brep(dict(request, parameters=dict(parameters, end_radius=1)))
        self.assertAlmostEqual(frustum["metrics"]["volume"], 52 * math.pi / 3)
        opened = ocp.brep(dict(request, parameters=dict(parameters, end_radius=1, solid=False)))
        self.assertAlmostEqual(opened["metrics"]["area"], 4 * math.pi * math.sqrt(20))
        self.assertEqual(opened["metrics"]["volume"], 0)
        borders = ocp.brep({"operation": "duplicate_borders", "objects": opened["objects"]})
        ends = []
        for record in borders["objects"]:
            curve = bridge.curve_to_rhino(record["geometry"]["curve"])
            self.assertTrue(curve.IsClosed)
            start = curve.PointAtStart
            ends.append((round(start.Y, 7), round(math.hypot(start.X - 1, start.Z - 3), 7)))
        self.assertCountEqual(ends, [(2, 3), (6, 1)])
        with self.assertRaisesRegex(common.BridgeError, "zero or positive"):
            ocp.brep(dict(request, parameters=dict(parameters, end_radius=-1)))

    def test_brep_torus_preserves_analytic_surface_through_step(self):
        from OCP.GeomAbs import GeomAbs_Torus

        parameters = {"center": p(2, 3, 4), "direction": p(1, 0, 0), "major_radius": 4, "minor_radius": 1}
        request = {"operation": "torus", "parameters": parameters}
        result = ocp.brep(request)
        self.assertAlmostEqual(result["metrics"]["volume"], 8 * math.pi**2)
        self.assertAlmostEqual(result["metrics"]["area"], 16 * math.pi**2)
        path = self.root / "torus.step"
        ocp.export_step({"path": str(path), "objects": result["objects"]})
        restored = ocp.import_step({"path": str(path)})
        shape = ocp.shape_from_record(restored["objects"][0], [])
        face, = list(ocp.explore(shape, ocp.TopAbs_FACE))
        surface = ocp.BRepAdaptor_Surface(ocp.TopoDS.Face_s(face))
        self.assertEqual(surface.GetType(), GeomAbs_Torus)
        torus = surface.Torus()
        self.assertAlmostEqual(torus.Location().Distance(ocp.gp_Pnt(2, 3, 4)), 0)
        self.assertAlmostEqual(abs(torus.Axis().Direction().X()), 1)
        self.assertAlmostEqual(restored["metrics"]["volume"], 8 * math.pi**2)
        with self.assertRaisesRegex(common.BridgeError, "smaller"):
            ocp.brep(dict(request, parameters=dict(parameters, minor_radius=4)))

    def test_brep_transform_keeps_analytic_cylinder_through_move_rotation_and_uniform_scale(self):
        from OCP.GeomAbs import GeomAbs_Cylinder

        cylinder, = ocp.brep({"operation": "cylinder", "parameters": {"radius": 2, "height": 4}})["objects"]
        cylinder.update(name="Barrel", layer="Parts")
        request = {"operation": "transform_brep", "objects": [cylinder]}
        moved = ocp.brep(dict(request, parameters={"offset": p(3, 4, 5)}))
        turned = ocp.brep(dict(request, objects=moved["objects"], parameters={
            "transform": "rotate", "origin": p(1, 2, 3), "direction": p(0, 1, 0), "angle": 90}))
        record, = turned["objects"]
        self.assertEqual((record["name"], record["layer"]), ("Barrel", "Parts"))
        shape = ocp.shape_from_record(record, [])
        surfaces = [ocp.BRepAdaptor_Surface(ocp.TopoDS.Face_s(face)) for face in ocp.explore(shape, ocp.TopAbs_FACE)]
        turned_cylinder, = [surface.Cylinder() for surface in surfaces if surface.GetType() == GeomAbs_Cylinder]
        self.assertAlmostEqual(turned_cylinder.Location().Distance(ocp.gp_Pnt(3, 4, 1)), 0)
        self.assertAlmostEqual(turned_cylinder.Axis().Direction().X(), 1)
        self.assertAlmostEqual(turned["metrics"]["volume"], 16 * math.pi)
        scaled = ocp.brep(dict(request, objects=turned["objects"], parameters={
            "transform": "scale", "origin": p(3, 4, 1), "factors": p(2, 2, 2)}))
        self.assertAlmostEqual(scaled["metrics"]["volume"], 128 * math.pi)

    def test_brep_nonuniform_scale_preserves_ellipsoid_volume_through_step(self):
        sphere, = ocp.brep({"operation": "sphere", "parameters": {"center": p(1, 0, 0), "radius": 2}})["objects"]
        request = {"operation": "transform_brep", "objects": [sphere],
                   "parameters": {"transform": "scale", "origin": p(1, 0, 0), "factors": p(2, 1.5, 1)}}
        result = ocp.brep(request)
        self.assertAlmostEqual(result["metrics"]["volume"], 32 * math.pi)
        path = self.root / "scaled-ellipsoid.step"
        ocp.export_step({"path": str(path), "objects": result["objects"]})
        imported = ocp.import_step({"path": str(path)})
        self.assertAlmostEqual(imported["metrics"]["volume"], 32 * math.pi, places=6)
        shape = ocp.shape_from_record(imported["objects"][0], [])
        bounds = ocp.Bnd_Box()
        ocp.BRepBndLib.AddOptimal_s(shape, bounds, False, False)
        for actual, expected in zip(bounds.Get(), (-3, -3, -2, 5, 3, 2)):
            self.assertAlmostEqual(actual, expected, places=5)
        with self.assertRaisesRegex(common.BridgeError, "Scale factors must be positive"):
            ocp.brep(dict(request, parameters=dict(request["parameters"], factors=p(1, 0, 1))))

    def test_brep_measurement_reports_weighted_totals_and_a_volume_centroid_point(self):
        first = self.box()
        second = self.box(origin=p(10, 0, 0), size=p(1, 1, 1))
        result = ocp.brep({"operation": "measure_brep", "objects": [first, second],
                           "parameters": {"centroid": "volume"}})
        first_row, second_row = result["measurements"]["objects"]
        self.assertAlmostEqual(first_row["volume"], 24)
        self.assertAlmostEqual(second_row["volume"], 1)
        total = result["measurements"]["total"]
        self.assertAlmostEqual(total["area"], 58)
        self.assertAlmostEqual(total["volume"], 25)
        self.assertLess(math.dist(common.xyz(total["area_centroid"]), (115 / 58, 81 / 58, 107 / 58)), 1e-10)
        self.assertLess(math.dist(common.xyz(total["volume_centroid"]), (1.38, 1.46, 1.94)), 1e-10)
        placed, = result["objects"]
        self.assertEqual(placed["geometry"], {"kind": "point", "point": total["volume_centroid"]})

    def test_brep_measurement_accepts_closed_planar_curves_and_unavailable_volume(self):
        center = p(3, 4, 5)
        plane = {"origin": center, "x_axis": p(1), "y_axis": p(0, 1)}
        record = {"geometry": {"kind": "curve", "curve": {"Circle": {"radius": 2, "plane": plane}}}}
        request = {"operation": "measure_brep", "objects": [record]}
        result = ocp.brep(dict(request, parameters={"centroid": "area"}))
        total = result["measurements"]["total"]
        self.assertAlmostEqual(total["area"], 4 * math.pi)
        self.assertNotIn("volume", total)
        self.assertLess(math.dist(common.xyz(total["area_centroid"]), common.xyz(center)), 1e-10)
        self.assertEqual(result["objects"][0]["geometry"]["point"], total["area_centroid"])
        unavailable = ocp.brep(dict(request, parameters={"centroid": "volume"}))
        self.assertEqual(unavailable["objects"], [])
        self.assertTrue(any("no closed volume" in warning for warning in unavailable["warnings"]))

    def test_export_3dm_writes_editable_analytic_solids_in_document_units(self):
        cylinder, = ocp.brep({"operation": "cylinder", "parameters": {
            "origin": p(1, 2, 3), "direction": p(1, 0, 0), "radius": 2, "height": 4}})["objects"]
        sphere, = ocp.brep({"operation": "sphere", "parameters": {"center": p(10, 0, 0), "radius": 3}})["objects"]
        path = self.root / "analytic-solids.3dm"
        exported = bridge.export_3dm({"path": str(path), "objects": [cylinder, sphere], "document": {"units": 4}})
        self.assertFalse(any("Rhino mesh" in warning for warning in exported["warnings"]))
        document = rhino.File3dm.Read(str(path))
        self.assertEqual(document.Settings.ModelUnitSystem, rhino.UnitSystem.Meters)
        native_cylinder, native_sphere = [item.Geometry for item in document.Objects]
        for geometry in (native_cylinder, native_sphere):
            self.assertIsInstance(geometry, rhino.Brep)
            self.assertTrue(geometry.IsSolid)
        self.assertAlmostEqual(native_cylinder.GetBoundingBox().Min.X, .001)
        self.assertAlmostEqual(native_cylinder.GetBoundingBox().Max.X, .005)
        self.assertAlmostEqual(native_sphere.GetBoundingBox().Max.X, .013)
        imported = bridge.import_3dm({"path": str(path)})
        volumes = [ocp.metrics(ocp.shape_from_record(record, [], imported["document"]))["volume"]
                   for record in imported["objects"]]
        for actual, expected in zip(volumes, (16 * math.pi, 36 * math.pi)):
            self.assertAlmostEqual(actual, expected, places=6)

    def test_export_3dm_keeps_complete_cylinder_open_and_partial_trim_on_mesh_fallback(self):
        from OCP.GeomAbs import GeomAbs_Cylinder

        lateral_faces = []
        for sweep in (math.tau, math.pi):
            model = ocp.BRepPrimAPI_MakeCylinder(2, 4, sweep).Shape()
            lateral_faces.append(next(face for face in ocp.explore(model, ocp.TopAbs_FACE)
                                      if ocp.BRepAdaptor_Surface(ocp.TopoDS.Face_s(face)).GetType() == GeomAbs_Cylinder))
        records = [ocp.shape_record(face, name) for face, name in zip(lateral_faces, ("Open", "Partial"))]
        path = self.root / "open-and-partial.3dm"
        exported = bridge.export_3dm({"path": str(path), "objects": records})
        self.assertTrue(any("Partial: exported as a Rhino mesh" in warning for warning in exported["warnings"]))
        document = rhino.File3dm.Read(str(path))
        complete, partial = [item.Geometry for item in document.Objects]
        self.assertIsInstance(complete, rhino.Brep)
        self.assertFalse(complete.IsSolid)
        self.assertIsInstance(partial, rhino.Mesh)
        imported = bridge.import_3dm({"path": str(path)})
        self.assertEqual(imported["objects"][1]["source"]["data"], records[1]["source"]["data"])

    def test_export_3dm_writes_editable_full_cones_and_toruses(self):
        parameters = {"origin": p(1, 2, 3), "direction": p(1, 0, 0), "radius": 3, "height": 4}
        cone, = ocp.brep({"operation": "cone", "parameters": parameters})["objects"]
        frustum, = ocp.brep({"operation": "cone", "parameters": dict(parameters, end_radius=1)})["objects"]
        open_cone, = ocp.brep({"operation": "cone", "parameters": dict(parameters, solid=False)})["objects"]
        torus, = ocp.brep({"operation": "torus", "parameters": {
            "center": p(2, 3, 4), "direction": p(0, 1, 0), "major_radius": 4, "minor_radius": 1}})["objects"]
        path = self.root / "editable-revolved-primitives.3dm"
        exported = bridge.export_3dm({"path": str(path), "objects": [cone, frustum, open_cone, torus]})
        self.assertFalse(any("Rhino mesh" in warning for warning in exported["warnings"]))
        document = rhino.File3dm.Read(str(path))
        shapes = [item.Geometry for item in document.Objects]
        self.assertTrue(all(isinstance(shape, rhino.Brep) for shape in shapes))
        self.assertEqual([shape.IsSolid for shape in shapes], [True, True, False, True])
        self.assertAlmostEqual(shapes[0].GetBoundingBox().Min.X, 1)
        self.assertAlmostEqual(shapes[0].GetBoundingBox().Max.X, 5)
        bounds = shapes[3].GetBoundingBox()
        self.assertAlmostEqual(bounds.Min.Y, 2)
        self.assertAlmostEqual(bounds.Max.Y, 4)
        imported = bridge.import_3dm({"path": str(path)})
        measured = [ocp.metrics(ocp.shape_from_record(record, [], imported["document"]))
                    for record in imported["objects"]]
        for actual, expected in zip(measured, (12 * math.pi, 52 * math.pi / 3, 0, 8 * math.pi**2)):
            self.assertAlmostEqual(actual["volume"], expected, delta=1e-5)

    def test_export_3dm_preserves_rotated_rectangular_solid_and_rejects_skewed_prism(self):
        box = ocp.shape_from_record(self.box(), [])
        rotation = ocp.gp_Trsf()
        rotation.SetRotation(ocp.gp_Ax1(ocp.gp_Pnt(4, 5, 6), ocp.gp_Dir(1, 2, 3)), math.radians(35))
        posed = ocp.BRepBuilderAPI_Transform(box, rotation, True).Shape()
        exported_box = ocp.shape_record(posed, "Rotated box")
        skewed = dict(self.skewed_prism(), name="Skewed prism")
        path = self.root / "box-and-skewed.3dm"
        bridge.export_3dm({"path": str(path), "objects": [exported_box, skewed]})
        document = rhino.File3dm.Read(str(path))
        rectangle, prism = [item.Geometry for item in document.Objects]
        self.assertIsInstance(rectangle, rhino.Brep)
        self.assertTrue(rectangle.IsSolid)
        self.assertEqual(len(rectangle.Faces), 6)
        self.assertIsInstance(prism, rhino.Mesh)
        imported = bridge.import_3dm({"path": str(path)})
        restored = ocp.shape_from_record(imported["objects"][0], [], imported["document"])
        properties = ocp.volume_properties(restored, centroid=True)
        self.assertAlmostEqual(properties.Mass(), 24)
        expected = ocp.gp_Pnt(1, 1.5, 2).Transformed(rotation)
        self.assertAlmostEqual(properties.CentreOfMass().Distance(expected), 0)

    def test_export_3dm_preserves_rational_sweep_surface_and_retains_trimmed_source(self):
        from OCP.BRepBuilderAPI import BRepBuilderAPI_NurbsConvert

        def quarter(z):
            arc = rhino.Arc(rhino.Point3d(2, 0, z), rhino.Point3d(math.sqrt(2), math.sqrt(2), z),
                            rhino.Point3d(0, 2, z))
            return {"geometry": {"kind": "curve", "curve": bridge.curve_from_rhino(
                rhino.NurbsCurve.CreateFromArc(arc))}}

        def line(a, b):
            return {"geometry": {"kind": "curve", "curve": {"Line": {"a": a, "b": b}}}}

        sweep, = ocp.brep({"operation": "sweep_two", "objects": [quarter(0), quarter(3),
                         line(p(2, 0, 0), p(2, 0, 3)), line(p(0, 2, 0), p(0, 2, 3))]})["objects"]
        plane = ocp.gp_Pln(ocp.gp_Pnt(0, 0, 0), ocp.gp_Dir(0, 0, 1))
        outer = ocp.BRepBuilderAPI_MakeFace(plane, -3, 3, -3, 3).Face()
        hole = ocp.BRepBuilderAPI_MakeFace(plane, -1, 1, -1, 1).Face()
        ring = ocp.BRepAlgoAPI_Cut(outer, hole).Shape()
        spline_ring = BRepBuilderAPI_NurbsConvert(ring).Shape()
        trimmed = ocp.shape_record(spline_ring, "Trimmed ring")

        path = self.root / "rational-sweep-and-ring.3dm"
        exported = bridge.export_3dm({"path": str(path), "objects": [sweep, trimmed]})
        self.assertTrue(any("Trimmed ring: exported as a Rhino mesh" in warning for warning in exported["warnings"]))
        document = rhino.File3dm.Read(str(path))
        curved, planar = [item.Geometry for item in document.Objects]
        self.assertIsInstance(curved, rhino.Brep)
        self.assertIsInstance(planar, rhino.Mesh)
        face, = curved.Faces
        surface = face.ToNurbsSurface()
        self.assertTrue(surface.IsRational)
        self.assertFalse(face.IsPlanar())
        point = surface.PointAt(*[(domain.T0 + domain.T1) / 2 for domain in (surface.Domain(0), surface.Domain(1))])
        self.assertAlmostEqual(math.hypot(point.X, point.Y), 2)
        self.assertAlmostEqual(point.Z, 1.5)
        imported = bridge.import_3dm({"path": str(path)})
        restored = ocp.shape_from_record(imported["objects"][0], [], imported["document"])
        self.assertAlmostEqual(ocp.surface_properties(restored).Mass(), 3 * math.pi, delta=1e-7)
        self.assertEqual(imported["objects"][1]["source"]["data"], trimmed["source"]["data"])

    def test_export_3dm_preserves_plane_with_multiple_curved_holes_and_reversed_orientation(self):
        origin, up = ocp.gp_Pnt(), ocp.gp_Dir(0, 0, 1)
        plane = ocp.gp_Pln(origin, up)
        sheet = ocp.BRepBuilderAPI_MakeFace(plane, -5, 5, -5, 5).Face()
        holes = [ocp.gp_Circ(ocp.gp_Ax2(ocp.gp_Pnt(x, y, 0), up), radius)
                 for x, y, radius in [(-2, 0, 2), (2, 1, 1)]]
        cut = sheet
        for hole in holes:
            wire = ocp.BRepBuilderAPI_MakeWire(ocp.BRepBuilderAPI_MakeEdge(hole).Edge()).Wire()
            cut = ocp.BRepAlgoAPI_Cut(cut, ocp.BRepBuilderAPI_MakeFace(plane, wire).Face()).Shape()
        ring, = ocp.shape_parts(cut)
        ring = ocp.TopoDS.Face_s(ring.Reversed())
        rotation = ocp.gp_Trsf()
        rotation.SetRotation(ocp.gp_Ax1(ocp.gp_Pnt(3, 4, 6), ocp.gp_Dir(1, 2, 3)), math.radians(40))
        tilted = ocp.BRepBuilderAPI_Transform(ring, rotation, True).Shape()

        path = self.root / "trimmed-planes.3dm"
        exported = bridge.export_3dm({"path": str(path), "objects": [ocp.shape_record(sheet, "Sheet"),
                                                                    ocp.shape_record(tilted, "Tilted panel")]})
        self.assertFalse(any("Rhino mesh" in warning for warning in exported["warnings"]))
        document = rhino.File3dm.Read(str(path))
        patches = [item.Geometry for item in document.Objects]
        self.assertTrue(all(isinstance(patch, rhino.Brep) and patch.IsValid for patch in patches))
        self.assertEqual([len(patch.Faces[0].Loops) for patch in patches], [1, 3])
        self.assertTrue(patches[1].Faces[0].OrientationIsReversed)
        imported = bridge.import_3dm({"path": str(path)})
        restored = [ocp.shape_from_record(record, [], imported["document"]) for record in imported["objects"]]
        self.assertAlmostEqual(ocp.surface_area(restored[0]), 100)
        self.assertAlmostEqual(ocp.surface_area(restored[1]), 100 - 5 * math.pi, delta=1e-6)
        original_centroid = ocp.surface_properties(tilted).CentreOfMass()
        self.assertLess(ocp.surface_properties(restored[1]).CentreOfMass().Distance(original_centroid), 1e-6)

    def quarter_annulus_surface(self):
        def quarter(radius):
            arc = rhino.Arc(rhino.Point3d(radius, 0, 0),
                            rhino.Point3d(radius / math.sqrt(2), radius / math.sqrt(2), 0),
                            rhino.Point3d(0, radius, 0))
            return {"geometry": {"kind": "curve", "curve": bridge.curve_from_rhino(
                rhino.NurbsCurve.CreateFromArc(arc))}}

        def line(a, b):
            return {"geometry": {"kind": "curve", "curve": {"Line": {"a": a, "b": b}}}}

        rails = [quarter(1), quarter(3), line(p(1, 0), p(3, 0)), line(p(0, 1), p(0, 3))]
        surface, = ocp.brep({"operation": "sweep_two", "objects": rails})["objects"]
        return dict(surface, name="Trim panel", layer="Profiles")

    def test_insert_surface_knots_adds_control_rows_without_changing_rational_geometry(self):
        original = self.quarter_annulus_surface()
        request = {"operation": "insert_surface_knots", "objects": [original]}
        refined, = ocp.brep(dict(request, parameters={"u": 0.24, "v": 0.63}))["objects"]
        self.assertEqual((refined["name"], refined["layer"]), ("Trim panel", "Profiles"))
        source, edited = [ocp.BRep_Tool.Surface_s(ocp.TopoDS.Face_s(ocp.decode_shape(record["source"]["data"])))
                          for record in (original, refined)]
        self.assertEqual((edited.NbUPoles(), edited.NbVPoles()), (source.NbUPoles() + 1, source.NbVPoles() + 1))
        vertical, = ocp.brep(dict(request, parameters={"iso_direction": "v", "v": 0.63}))["objects"]
        vertical_face = ocp.TopoDS.Face_s(ocp.decode_shape(vertical["source"]["data"]))
        vertical_surface = ocp.BRep_Tool.Surface_s(vertical_face)
        self.assertEqual((vertical_surface.NbUPoles(), vertical_surface.NbVPoles()),
                         (source.NbUPoles(), source.NbVPoles() + 1))
        u0, u1, v0, v1 = source.Bounds()
        for u in (u0, u0 + .24 * (u1 - u0), u1):
            for v in (v0, v0 + .63 * (v1 - v0), v1):
                self.assertLess(edited.Value(u, v).Distance(source.Value(u, v)), 1e-12)

        path = self.root / "refined-nurbs.3dm"
        bridge.export_3dm({"path": str(path), "objects": [refined]})
        patch = rhino.File3dm.Read(str(path)).Objects[0].Geometry
        self.assertIsInstance(patch, rhino.Brep)
        self.assertTrue(patch.Faces[0].ToNurbsSurface().IsRational)
        restored = bridge.import_3dm({"path": str(path)})
        shape = ocp.shape_from_record(restored["objects"][0], [], restored["document"])
        self.assertAlmostEqual(ocp.surface_area(shape), 2 * math.pi, delta=1e-7)
        with self.assertRaisesRegex(common.BridgeError, "strictly inside"):
            ocp.brep(dict(request, parameters={"iso_direction": "v", "v": 1}))
        with self.assertRaisesRegex(common.BridgeError, "standalone NURBS face"):
            ocp.brep(dict(request, objects=[self.box()]))

    def test_increase_surface_degree_preserves_shape_parameters_and_rhino_orders(self):
        original = self.quarter_annulus_surface()
        request = {"operation": "elevate_surface_degree", "objects": [original]}
        refined, = ocp.brep(dict(request, parameters={"degree_u": 4, "degree_v": 3}))["objects"]
        self.assertEqual((refined["name"], refined["layer"]), ("Trim panel", "Profiles"))
        source, edited = [ocp.BRep_Tool.Surface_s(ocp.TopoDS.Face_s(ocp.decode_shape(record["source"]["data"])))
                          for record in (original, refined)]
        self.assertEqual((edited.UDegree(), edited.VDegree()), (4, 3))
        self.assertEqual(source.Bounds(), edited.Bounds())
        u0, u1, v0, v1 = source.Bounds()
        for u in (u0, u0 + .24 * (u1 - u0), u1):
            for v in (v0, v0 + .63 * (v1 - v0), v1):
                self.assertLess(edited.Value(u, v).Distance(source.Value(u, v)), 1e-12)
        single, = ocp.brep(dict(request, parameters={"degree_u": 3}))["objects"]
        single_face = ocp.TopoDS.Face_s(ocp.decode_shape(single["source"]["data"]))
        single_surface = ocp.BRep_Tool.Surface_s(single_face)
        self.assertEqual((single_surface.UDegree(), single_surface.VDegree()), (3, source.VDegree()))

        path = self.root / "higher-degree.3dm"
        bridge.export_3dm({"path": str(path), "objects": [refined]})
        rhino_surface = rhino.File3dm.Read(str(path)).Objects[0].Geometry.Faces[0].ToNurbsSurface()
        self.assertTrue(rhino_surface.IsRational)
        self.assertEqual((rhino_surface.OrderU, rhino_surface.OrderV), (5, 4))
        restored = bridge.import_3dm({"path": str(path)})
        shape = ocp.shape_from_record(restored["objects"][0], [], restored["document"])
        self.assertAlmostEqual(ocp.surface_area(shape), 2 * math.pi, delta=1e-7)
        with self.assertRaisesRegex(common.BridgeError, "must be at least 2"):
            ocp.brep(dict(request, parameters={"degree_u": 1}))
        with self.assertRaisesRegex(common.BridgeError, "Choose a higher degree"):
            ocp.brep(request)

    def test_increase_curve_degree_preserves_rational_and_straight_3dm_control_geometry(self):
        circle = rhino.Circle(2)
        arc = rhino.Arc(circle, math.pi / 2).ToNurbsCurve()
        records = [
            {"name": "Quarter arc", "layer": "Profiles", "geometry": {"kind": "curve", "curve": bridge.curve_from_rhino(arc)}},
            {"name": "Line", "layer": "Construction", "geometry": {"kind": "curve", "curve": {"Line": {"a": p(), "b": p(4)}}}},
        ]
        request = {"operation": "elevate_curve_degree", "objects": records, "parameters": {"degree": 4}}
        refined = ocp.brep(request)["objects"]
        for original, output in zip(records, refined):
            self.assertEqual((output["name"], output["layer"]), (original["name"], original["layer"]))
            before = bridge.curve_to_rhino(original["geometry"]["curve"])
            after = bridge.curve_to_rhino(output["geometry"]["curve"])
            self.assertEqual(after.Degree, 4)
            self.assertAlmostEqual(after.Domain.T0, before.Domain.T0)
            self.assertAlmostEqual(after.Domain.T1, before.Domain.T1)
            for step in range(11):
                parameter = before.Domain.T0 + (before.Domain.T1 - before.Domain.T0) * step / 10
                self.assertLess(before.PointAt(parameter).DistanceTo(after.PointAt(parameter)), 1e-12)
        output = self.root / "degree-four-curves.3dm"
        bridge.export_3dm({"path": str(output), "objects": refined})
        written = rhino.File3dm.Read(str(output))
        self.assertEqual([item.Geometry.Degree for item in written.Objects], [4, 4])
        restored = bridge.import_3dm({"path": str(output)})
        self.assertEqual([item["geometry"]["curve"]["Nurbs"]["degree"] for item in restored["objects"]], [4, 4])
        with self.assertRaisesRegex(common.BridgeError, "must be at least 2"):
            ocp.brep(dict(request, parameters={"degree": 1}))
        with self.assertRaisesRegex(common.BridgeError, "higher degree"):
            ocp.brep(dict(request, objects=refined))

    def test_refit_curves_preserves_units_degree_and_closure_through_3dm(self):
        plane = {"origin": p(2, 3, 4), "x_axis": p(1, 0, 0), "y_axis": p(0, 1, 0)}
        circle = {"name": "Circle", "layer": "Design",
                  "geometry": {"kind": "curve", "curve": {"Circle": {"plane": plane, "radius": 4}}}}
        arc = {"name": "Arc", "layer": "Design",
               "geometry": {"kind": "curve", "curve": {"Arc": {"plane": plane, "radius": 4,
                                                                  "start_angle": 0, "end_angle": 1.7}}}}
        document = {"units": int(rhino.UnitSystem.Centimeters)}
        request = {"operation": "refit_curves", "objects": [circle, arc], "document": document,
                   "parameters": {"tolerance": .1, "degree": 5}}
        result = ocp.brep(request)
        self.assertLessEqual(result["metrics"]["curve_refit_deviation"], .1)
        self.assertEqual([record["layer"] for record in result["objects"]], ["Design", "Design"])
        path = self.root / "refitted-curves.3dm"
        bridge.export_3dm({"path": str(path), "objects": result["objects"], "document": document})
        saved = rhino.File3dm.Read(str(path))
        self.assertEqual(saved.Settings.ModelUnitSystem, rhino.UnitSystem.Centimeters)
        curves = [item.Geometry for item in saved.Objects]
        self.assertEqual([curve.IsClosed for curve in curves], [True, False])
        for curve in curves:
            self.assertEqual(curve.Degree, 5)
            self.assertFalse(curve.IsRational)
            for i in range(31):
                point = curve.PointAt(curve.Domain.T0 + (curve.Domain.T1 - curve.Domain.T0) * i / 30)
                self.assertLess(abs(math.hypot(point.X - 2, point.Y - 3) - 4), .01)
                self.assertAlmostEqual(point.Z, 4)
        with self.assertRaisesRegex(common.BridgeError, "degree must be an integer"):
            ocp.brep(dict(request, parameters={"degree": 0}))

    def test_remove_curve_knot_reverses_exact_refinement_and_respects_tolerance(self):
        arc = rhino.Arc(rhino.Circle(2), math.pi / 2).ToNurbsCurve()
        original = ocp.nurbs_from_curve_data(bridge.curve_from_rhino(arc)["Nurbs"])
        refined = original.Copy()
        start, end = original.FirstParameter(), original.LastParameter()
        refined.InsertKnot(start + .37 * (end - start), 1, 0.0, True)
        record = {"name": "Quarter arc", "layer": "Profiles",
                  "geometry": {"kind": "curve", "curve": ocp.nurbs_curve_data(refined)}}
        request = {"operation": "remove_curve_knot", "objects": [record],
                   "parameters": {"knot_parameter": .36, "tolerance": 1e-8}}
        result, = ocp.brep(request)["objects"]
        restored = ocp.nurbs_from_curve_data(result["geometry"]["curve"]["Nurbs"])
        self.assertEqual((result["name"], result["layer"]), ("Quarter arc", "Profiles"))
        self.assertEqual(restored.NbPoles(), refined.NbPoles() - 1)
        self.assertEqual((restored.FirstParameter(), restored.LastParameter()), (start, end))
        for step in range(21):
            parameter = start + (end - start) * step / 20
            self.assertLess(original.Value(parameter).Distance(restored.Value(parameter)), 1e-12)
        with self.assertRaisesRegex(common.BridgeError, "no interior knots"):
            ocp.brep(dict(request, objects=[result]))
        bent = {"Nurbs": {"degree": 2, "control_points": [p(), p(1, 4), p(3, -4), p(5)],
                          "weights": [1, 1, 1, 1], "knots": [0, 0, 0, .5, 1, 1, 1]}}
        with self.assertRaisesRegex(common.BridgeError, "cannot be removed within the requested tolerance"):
            ocp.brep(dict(request, objects=[{"geometry": {"kind": "curve", "curve": bent}}]))

    def test_remove_surface_knots_reverses_rational_uv_refinement(self):
        original = self.quarter_annulus_surface()
        refined, = ocp.brep({"operation": "insert_surface_knots", "objects": [original],
                            "parameters": {"u": .34, "v": .61}})["objects"]
        request = {"operation": "remove_surface_knots", "objects": [refined],
                   "parameters": {"u": .31, "v": .65, "tolerance": 1e-8}}
        restored, = ocp.brep(request)["objects"]
        self.assertEqual((restored["name"], restored["layer"]), (original["name"], original["layer"]))
        source, edited = [ocp.BRep_Tool.Surface_s(ocp.TopoDS.Face_s(ocp.decode_shape(record["source"]["data"])))
                          for record in (original, restored)]
        self.assertEqual((edited.NbUPoles(), edited.NbVPoles()), (source.NbUPoles(), source.NbVPoles()))
        self.assertEqual(edited.Bounds(), source.Bounds())
        u0, u1, v0, v1 = source.Bounds()
        for u in (u0, u0 + .34 * (u1 - u0), u1):
            for v in (v0, v0 + .61 * (v1 - v0), v1):
                self.assertLess(edited.Value(u, v).Distance(source.Value(u, v)), 1e-12)
        parameters = dict(request["parameters"], iso_direction="u")
        single, = ocp.brep(dict(request, parameters=parameters))["objects"]
        single_face = ocp.TopoDS.Face_s(ocp.decode_shape(single["source"]["data"]))
        surface = ocp.BRep_Tool.Surface_s(single_face)
        self.assertEqual((surface.NbUPoles(), surface.NbVPoles()), (source.NbUPoles(), source.NbVPoles() + 1))
        with self.assertRaisesRegex(common.BridgeError, "no interior U knots"):
            ocp.brep(dict(request, objects=[original]))

    def test_surface_direction_changes_uv_independently_of_the_face_normal(self):
        def face_surface(record):
            face = ocp.TopoDS.Face_s(ocp.decode_shape(record["source"]["data"]))
            return face, ocp.BRep_Tool.Surface_s(face)

        def normal(face, surface, u, v):
            du, dv = ocp.gp_Vec(), ocp.gp_Vec()
            surface.D1(u, v, ocp.gp_Pnt(), du, dv)
            direction = du.Crossed(dv).Normalized()
            return direction.Reversed() if face.Orientation() == ocp.TopAbs_REVERSED else direction

        source = self.quarter_annulus_surface()
        original_face, original = face_surface(source)
        a, b, c, d = original.Bounds()
        u, v = a + .29 * (b - a), c + .63 * (d - c)
        location = original.Value(u, v)
        outward = normal(original_face, original, u, v)
        modes = {"reverse_u": (original.UReversedParameter(u), v),
                 "reverse_v": (u, original.VReversedParameter(v)), "swap_uv": (v, u), "flip_normal": (u, v)}
        records = []
        for mode, uv in modes.items():
            output = ocp.brep({"operation": "reorient_surface", "objects": [source],
                               "parameters": {"surface_direction": mode}})
            record, = output["objects"]
            records.append(record)
            face, surface = face_surface(record)
            self.assertLess(surface.Value(*uv).Distance(location), 1e-12)
            self.assertAlmostEqual(normal(face, surface, *uv).Dot(outward), -1 if mode == "flip_normal" else 1)
            self.assertAlmostEqual(output["metrics"]["area"], 2 * math.pi, delta=1e-7)

        path = self.root / "reoriented-nurbs.3dm"
        bridge.export_3dm({"path": str(path), "objects": records})
        objects = rhino.File3dm.Read(str(path)).Objects
        self.assertTrue(all(isinstance(item.Geometry, rhino.Brep) for item in objects))
        swapped = objects[2].Geometry.Faces[0].ToNurbsSurface()
        self.assertEqual((swapped.OrderU, swapped.OrderV), (original.VDegree() + 1, original.UDegree() + 1))
        flipped = objects[3].Geometry.Faces[0]
        orientation = -1 if flipped.OrientationIsReversed else 1
        self.assertAlmostEqual(orientation * flipped.NormalAt(u, v).Z, -outward.Z())

    def test_surface_from_corners_builds_exact_planar_and_warped_rhino_faces(self):
        def corner(x, y, z=0):
            return {"geometry": {"kind": "point", "point": p(x, y, z)}}

        request = {"operation": "surface_from_corners"}
        origin, right, upper = corner(0, 0), corner(4, 0), corner(0, 2)
        triangle = ocp.brep(dict(request, objects=[origin, right, upper]))
        self.assertEqual(triangle["metrics"]["edges"], 3)
        self.assertAlmostEqual(triangle["metrics"]["area"], 4)
        warped = ocp.brep(dict(request, objects=[origin, right, corner(4, 2, 2), upper]))
        record, = warped["objects"]
        face = ocp.TopoDS.Face_s(ocp.decode_shape(record["source"]["data"]))
        surface = ocp.BRep_Tool.Surface_s(face)
        self.assertAlmostEqual(surface.Value(.5, .5).Distance(ocp.gp_Pnt(2, 1, .5)), 0)
        self.assertGreater(warped["metrics"]["area"], 8)

        path = self.root / "corner-surfaces.3dm"
        bridge.export_3dm({"path": str(path), "objects": [triangle["objects"][0], record]})
        planar, patch = [item.Geometry for item in rhino.File3dm.Read(str(path)).Objects]
        self.assertTrue(planar.Faces[0].IsPlanar())
        self.assertIsInstance(patch, rhino.Brep)
        self.assertFalse(patch.Faces[0].IsPlanar())
        self.assertAlmostEqual(patch.Faces[0].PointAt(.5, .5).DistanceTo(rhino.Point3d(2, 1, .5)), 0)
        with self.assertRaisesRegex(common.BridgeError, "without crossing edges"):
            ocp.brep(dict(request, objects=[origin, corner(4, 2), right, upper]))
        with self.assertRaisesRegex(common.BridgeError, "must be distinct"):
            ocp.brep(dict(request, objects=[origin, right, upper, origin]))

    def test_surface_control_point_grid_builds_editable_nurbs_with_independent_degrees(self):
        def control(x, y, z):
            return {"geometry": {"kind": "point", "point": p(x, y, z)}}

        controls = [control(x, y, z) for y in (0, 2) for x, z in ((0, 0), (2, 2), (4, 0))]
        request = {"operation": "surface_control_point_grid", "objects": controls,
                   "parameters": {"counts": [3, 2], "degrees": [2, 1]}}
        object_record, = ocp.brep(request)["objects"]
        face = ocp.TopoDS.Face_s(ocp.decode_shape(object_record["source"]["data"]))
        surface = ocp.BRep_Tool.Surface_s(face)
        self.assertEqual((surface.NbUPoles(), surface.NbVPoles()), (3, 2))
        self.assertAlmostEqual(surface.Value(.5, .5).Distance(ocp.gp_Pnt(2, 1, 1)), 0)
        self.assertAlmostEqual(surface.Pole(2, 2).Distance(ocp.gp_Pnt(2, 2, 2)), 0)

        path = self.root / "control-point-grid.3dm"
        bridge.export_3dm({"path": str(path), "objects": [object_record]})
        geometry = rhino.File3dm.Read(str(path)).Objects[0].Geometry
        self.assertIsInstance(geometry, rhino.Brep)
        saved = geometry.Faces[0].ToNurbsSurface()
        self.assertEqual((saved.OrderU, saved.OrderV), (3, 2))
        self.assertAlmostEqual(saved.PointAt(.5, .5).DistanceTo(rhino.Point3d(2, 1, 1)), 0)

        wider = [control(x, y, z) for y in (0, 2) for x, z in ((0, 0), (1, 2), (3, 2), (4, 0))]
        wider_record, = ocp.brep(dict(request, objects=wider, parameters={"counts": [4, 2], "degrees": [2, 1]}))["objects"]
        wider_face = ocp.TopoDS.Face_s(ocp.decode_shape(wider_record["source"]["data"]))
        wider_surface = ocp.BRep_Tool.Surface_s(wider_face)
        self.assertEqual(list(wider_surface.UKnots()), [0, .5, 1])
        with self.assertRaisesRegex(common.BridgeError, "Select 6 points"):
            ocp.brep(dict(request, objects=controls[:-1]))
        with self.assertRaisesRegex(common.BridgeError, "below its control-point count"):
            ocp.brep(dict(request, parameters={"counts": [3, 2], "degrees": [3, 1]}))

    def test_refit_surface_reduces_controls_within_tolerance_in_rhino(self):
        points = [{"geometry": {"kind": "point", "point": p(x, y, height * (1 + y/2))}}
                  for y in (0, 2) for x, height in ((0, 0), (2, 2), (4, 0))]
        initial = ocp.brep({"operation": "surface_control_point_grid", "objects": points,
                            "parameters": {"counts": [3, 2], "degrees": [2, 1]}})["objects"][0]
        face, surface = ocp.standalone_nurbs_face([initial], [], None, "Test fixture")
        for knot in (.2, .4, .6, .8):
            surface.InsertUKnot(knot, 1, 0.)
            surface.InsertVKnot(knot, 1, 0.)
        refined = ocp.BRepBuilderAPI_MakeFace(surface, 1e-7).Face()
        refined.Reverse()
        source = ocp.shape_record(refined, "Refit source")
        source["layer"] = "Design"
        options = {"degree_u": 2, "degree_v": 1, "tolerance": .0001}
        request = {"operation": "refit_nurbs_surface", "objects": [source], "parameters": options}
        result = ocp.brep(request)
        refit = result["metrics"]["surface_refit"]
        self.assertEqual((refit["before"], refit["after"]), (42, 6))
        self.assertLess(refit["deviation"], options["tolerance"])
        record, = result["objects"]
        self.assertEqual((record["name"], record["layer"]), ("Refit source", "Design"))

        path = self.root / "refit-surface.3dm"
        bridge.export_3dm({"path": str(path), "objects": [record]})
        patch = rhino.File3dm.Read(str(path)).Objects[0].Geometry
        self.assertIsInstance(patch, rhino.Brep)
        saved_face = patch.Faces[0]
        self.assertTrue(saved_face.OrientationIsReversed)
        saved = saved_face.ToNurbsSurface()
        self.assertEqual((saved.Points.CountU, saved.Points.CountV, saved.OrderU, saved.OrderV), (3, 2, 3, 2))
        for u in (.05, .3, .5, .7, .95):
            for v in (.05, .5, .95):
                self.assertLess(saved.PointAt(u, v).DistanceTo(rhino.Point3d(*surface.Value(u, v).Coord())), 1e-10)
        with self.assertRaisesRegex(common.BridgeError, "did not reach the requested tolerance"):
            ocp.brep(dict(request, parameters=dict(options, degree_u=1)))
        with self.assertRaisesRegex(common.BridgeError, "did not reduce the number of control points"):
            ocp.brep(dict(request, objects=[initial]))

    def test_split_surface_at_isocurves_preserves_exact_patches_and_orientation(self):
        coordinates = [p(x, y, z) for y in (0, 2) for x, z in ((0, 0), (2, 2), (4, 0))]
        points = [{"geometry": {"kind": "point", "point": coordinate}} for coordinate in coordinates]
        original = ocp.brep({"operation": "surface_control_point_grid", "objects": points,
                             "parameters": {"counts": [3, 2], "degrees": [2, 1]}})
        face, surface = ocp.standalone_nurbs_face(original["objects"], [], None, "Split fixture")
        face.Reverse()
        source = ocp.shape_record(face, "Warped sheet")
        source["layer"] = "Design"
        request = {"operation": "split_surface_at_isocurves", "objects": [source],
                   "parameters": {"iso_direction": "both", "u": .25, "v": .6}}
        result = ocp.brep(request)
        self.assertEqual(len(result["objects"]), 4)
        expected_area = 4 * (math.sqrt(2) + math.asinh(1))
        self.assertAlmostEqual(result["metrics"]["area"], expected_area, delta=1e-6)
        self.assertEqual([obj["name"] for obj in result["objects"]], [f"Warped sheet {i}" for i in range(1, 5)])
        self.assertTrue(all(obj["layer"] == "Design" for obj in result["objects"]))

        path = self.root / "split-isocurves.3dm"
        bridge.export_3dm({"path": str(path), "objects": result["objects"]})
        patches = [item.Geometry for item in rhino.File3dm.Read(str(path)).Objects]
        bounds = [(0, .25, 0, .6), (.25, 1, 0, .6), (0, .25, .6, 1), (.25, 1, .6, 1)]
        self.assertEqual(len(patches), len(bounds))
        for patch, (u0, u1, v0, v1) in zip(patches, bounds):
            self.assertIsInstance(patch, rhino.Brep)
            saved = patch.Faces[0]
            self.assertTrue(saved.OrientationIsReversed)
            self.assertEqual((saved.Domain(0).T0, saved.Domain(0).T1, saved.Domain(1).T0, saved.Domain(1).T1),
                             (u0, u1, v0, v1))
            for u, v in ((.25, .6), ((u0 + u1)/2, (v0 + v1)/2)):
                self.assertLess(saved.PointAt(u, v).DistanceTo(rhino.Point3d(*surface.Value(u, v).Coord())), 1e-12)

        self.assertEqual(len(ocp.brep(dict(request, parameters={"iso_direction": "v", "v": .6}))["objects"]), 2)
        with self.assertRaisesRegex(common.BridgeError, "strictly inside"):
            ocp.brep(dict(request, parameters={"iso_direction": "u", "u": 1}))

    def test_extract_surface_control_points_preserves_uv_order_and_rhino_units(self):
        surface = rhino.NurbsSurface.Create(3, False, 3, 2, 3, 2)
        positions = [p(x, y, z) for y in (0, 2) for x, z in ((0, 0), (2, 3), (4, 0))]
        for index, coords in enumerate(positions):
            v, u = divmod(index, 3)
            surface.Points[u, v] = rhino.Point4d(*common.xyz(coords), 1.)
        for index, knot in enumerate((0, 0, 1, 1)):
            surface.KnotsU[index] = knot
        for index, knot in enumerate((0, 1)):
            surface.KnotsV[index] = knot
        self.assertTrue(surface.IsValid)
        model = rhino.File3dm()
        model.Settings.ModelUnitSystem = rhino.UnitSystem.Centimeters
        attributes = rhino.ObjectAttributes()
        attributes.Name = "Fixture surface"
        model.Objects.AddBrep(rhino.Brep.CreateFromSurface(surface), attributes)
        source = self.root / "control-source.3dm"
        self.assertTrue(model.Write(str(source), 8))
        imported = bridge.import_3dm({"path": str(source)})
        result = ocp.brep({"operation": "extract_surface_control_points", "objects": imported["objects"],
                           "document": imported["document"]})
        self.assertEqual(result["metrics"]["surface_controls"],
                         {"u_count": 3, "v_count": 2, "u_degree": 2, "v_degree": 1})
        self.assertEqual([item["geometry"]["point"] for item in result["objects"]], positions)
        self.assertEqual([item["name"] for item in result["objects"]],
                         [f"Fixture surface U{u} V{v}" for v in (1, 2) for u in (1, 2, 3)])
        path = self.root / "control-points.3dm"
        bridge.export_3dm({"path": str(path), "objects": result["objects"], "document": result["document"]})
        saved = rhino.File3dm.Read(str(path))
        self.assertEqual(saved.Settings.ModelUnitSystem, rhino.UnitSystem.Centimeters)
        self.assertEqual([p(item.Geometry.Location.X, item.Geometry.Location.Y, item.Geometry.Location.Z)
                          for item in saved.Objects], positions)

    def test_edit_surface_control_point_preserves_exact_control_net_in_3dm(self):
        points = [{"geometry": {"kind": "point", "point": p(x, y, z)}}
                  for y in (0, 2) for x, z in ((0, 0), (2, 1), (4, 0))]
        records = ocp.brep({"operation": "surface_control_point_grid", "objects": points,
                            "parameters": {"counts": [3, 2], "degrees": [2, 1]}})["objects"]
        face, original = ocp.standalone_nurbs_face(records, [], None, "Control point fixture")
        face.Reverse()
        record = ocp.shape_record(face, "Control sheet")
        record["layer"] = "Design"
        request = {"operation": "edit_surface_control_point", "objects": [record]}
        result = ocp.brep(dict(request, parameters={"u_index": 2, "v_index": 2,
                                                   "offset": p(0, 0, 2), "weight": .5}))
        edited, = result["objects"]
        self.assertEqual((edited["name"], edited["layer"]), ("Control sheet", "Design"))
        _, surface = ocp.standalone_nurbs_face([edited], [], None, "Edited control sheet")
        self.assertEqual((surface.UDegree(), surface.VDegree(), surface.Bounds()),
                         (original.UDegree(), original.VDegree(), original.Bounds()))
        for v in (1, 2):
            for u in (1, 2, 3):
                expected = original.Pole(u, v)
                if (u, v) == (2, 2):
                    expected.Translate(ocp.gp_Vec(0, 0, 2))
                self.assertLess(surface.Pole(u, v).Distance(expected), 1e-12)
                self.assertEqual(surface.Weight(u, v), .5 if (u, v) == (2, 2) else 1.)

        move = ocp.brep(dict(request, objects=[edited], parameters={"u_index": 2, "v_index": 2, "offset": p(0, 0, 1)}))
        _, moved = ocp.standalone_nurbs_face(move["objects"], [], None, "Moved rational control sheet")
        self.assertEqual(moved.Weight(2, 2), .5)
        self.assertAlmostEqual(moved.Pole(2, 2).Z(), 4.)

        path = self.root / "edited-control-point.3dm"
        bridge.export_3dm({"path": str(path), "objects": [edited]})
        saved = rhino.File3dm.Read(str(path)).Objects[0].Geometry.Faces[0]
        self.assertTrue(saved.OrientationIsReversed)
        self.assertAlmostEqual(saved.ToNurbsSurface().Points[1, 1].W, .5)
        for u in (0., .2, .7, 1.):
            for v in (0., .6, 1.):
                self.assertLess(saved.PointAt(u, v).DistanceTo(rhino.Point3d(*surface.Value(u, v).Coord())), 1e-12)
        for parameters, error in [({"u_index": 4}, "Control point U"),
                                  ({"weight": 0}, "control point weight"),
                                  ({}, "offset or a different weight")]:
            with self.subTest(parameters=parameters), self.assertRaisesRegex(common.BridgeError, error):
                ocp.brep(dict(request, parameters=parameters))

    def test_edit_surface_control_point_follows_local_tangents_and_oriented_normal(self):
        points = [{"geometry": {"kind": "point", "point": p(x + y / 2, y, z + y / 2)}}
                  for y in (0, 2) for x, z in ((0, 0), (2, 2), (4, 0))]
        records = ocp.brep({"operation": "surface_control_point_grid", "objects": points,
                            "parameters": {"counts": [3, 2], "degrees": [2, 1]}})["objects"]
        face, original = ocp.standalone_nurbs_face(records, [], None, "Local direction fixture")
        face.Reverse()
        source = ocp.shape_record(face, "Tilted curved sheet")
        source["layer"] = "Design"
        parameters = {"u_index": 2, "v_index": 1, "offset": p(.5, 1.25, .75),
                      "offset_directions": "surface"}
        request = {"operation": "edit_surface_control_point_uvn", "objects": [source], "parameters": parameters}
        result = ocp.brep(request)
        record, = result["objects"]
        self.assertEqual(record["layer"], "Design")

        # At the middle U control point, the U tangent is horizontal. The
        # V tangent follows (1, 2, 1), and the face normal is reversed.
        v_step, n_step = 1.25 / math.sqrt(6), .75 / math.sqrt(5)
        expected = (2.5 + v_step, 2 * v_step + n_step, 2 + v_step - 2 * n_step)
        path = self.root / "surface-local-move.3dm"
        bridge.export_3dm({"path": str(path), "objects": [record]})
        saved = rhino.File3dm.Read(str(path)).Objects[0].Geometry.Faces[0]
        self.assertTrue(saved.OrientationIsReversed)
        controls = saved.ToNurbsSurface().Points
        for v in range(2):
            for u in range(3):
                point = controls[u, v]
                position = expected if (u, v) == (1, 0) else original.Pole(u + 1, v + 1).Coord()
                self.assertLess(math.dist((point.X, point.Y, point.Z), position), 1e-12)
                self.assertEqual(point.W, 1.)
        with self.assertRaisesRegex(common.BridgeError, "world axes or surface directions"):
            ocp.brep(dict(request, parameters=dict(parameters, offset_directions="bad")))

    def test_extend_nurbs_surface_keeps_original_region_and_exports_editable_3dm(self):
        def make_surface(bulge):
            points = [{"geometry": {"kind": "point", "point": p(x, y, z)}}
                      for y in (0, 2) for x, z in ((0, 0), (2, bulge), (4, 0))]
            return ocp.brep({"operation": "surface_control_point_grid", "objects": points,
                             "parameters": {"counts": [3, 2], "degrees": [2, 1]}})["objects"]

        request = {"operation": "extend_nurbs_surface"}
        planar = ocp.brep(dict(request, objects=make_surface(0),
                               parameters={"surface_extend_side": "u_min", "distance": .5}))
        self.assertAlmostEqual(planar["metrics"]["area"], 9.)
        face, source = ocp.standalone_nurbs_face(make_surface(2), [], None, "Extension fixture")
        face.Reverse()
        record = ocp.shape_record(face, "Curved sheet")
        record["layer"] = "Design"
        result = ocp.brep(dict(request, objects=[record],
                               parameters={"surface_extend_side": "v_max", "distance": .5}))
        extended, = result["objects"]
        self.assertEqual((extended["name"], extended["layer"]), ("Curved sheet", "Design"))
        path = self.root / "extended-surface.3dm"
        bridge.export_3dm({"path": str(path), "objects": [extended]})
        patch = rhino.File3dm.Read(str(path)).Objects[0].Geometry
        self.assertIsInstance(patch, rhino.Brep)
        saved = patch.Faces[0]
        self.assertTrue(saved.OrientationIsReversed)
        self.assertEqual((saved.Domain(0).T0, saved.Domain(0).T1, saved.Domain(1).T0, saved.Domain(1).T1),
                         (0, 1, 0, 1.25))
        for u in (.1, .55, .9):
            for v in (0., .6, 1.):
                self.assertLess(saved.PointAt(u, v).DistanceTo(rhino.Point3d(*source.Value(u, v).Coord())), 1e-12)
        self.assertAlmostEqual(saved.PointAt(.5, 1.25).DistanceTo(saved.PointAt(.5, 1.)), .5)
        with self.assertRaisesRegex(common.BridgeError, "extension distance"):
            ocp.brep(dict(request, objects=[record], parameters={"distance": 0}))

        annulus = self.quarter_annulus_surface()
        rational, = ocp.brep(dict(request, objects=[annulus],
                                  parameters={"surface_extend_side": "u_max", "distance": .1}))["objects"]
        path = self.root / "extended-rational-surface.3dm"
        bridge.export_3dm({"path": str(path), "objects": [rational]})
        saved_rational = rhino.File3dm.Read(str(path)).Objects[0].Geometry.Faces[0].ToNurbsSurface()
        self.assertTrue(saved_rational.IsRational)

    def test_match_surface_boundary_preserves_position_and_tangent_in_3dm(self):
        def grid(coordinates, counts, degrees):
            points = [{"geometry": {"kind": "point", "point": p(*xyz)}} for xyz in coordinates]
            record, = ocp.brep({"operation": "surface_control_point_grid", "objects": points,
                                "parameters": {"counts": counts, "degrees": degrees}})["objects"]
            return record

        source = grid([(x, y, 0) for y in (0, 1, 2) for x in (0, 3)], [2, 3], [1, 1])
        moving_face, moving = ocp.standalone_nurbs_face([source], [], None, "Moving fixture")
        moving_face.Reverse()
        source = ocp.shape_record(moving_face, "Moving sheet")
        source["layer"] = "Design"
        vertices = [(4, 2, 0), (5, 1.5, 1), (4, .6, .6), (4, 0, 0)]
        reference = grid([(x + d, y, z + .3*d) for d in (0, 2) for x, y, z in vertices], [4, 2], [2, 1])
        reference_face, guide = ocp.standalone_nurbs_face([reference], [], None, "Reference fixture")
        guide.InsertUKnot(.28, 1, 0, False)
        guide.SetPole(2, 1, guide.Pole(2, 1), .75)
        reference = ocp.shape_record(ocp.refined_nurbs_face(reference_face, guide), "Reference sheet")
        request = {"operation": "match_surface_boundary", "objects": [source, reference],
                   "parameters": {"moving_side": "u_max", "reference_side": "v_min",
                                  "reverse_reference": True}}
        result = ocp.brep(request)
        matched, = result["objects"]
        self.assertEqual((matched["name"], matched["layer"]), ("Moving sheet", "Design"))
        path = self.root / "matched-surface.3dm"
        bridge.export_3dm({"path": str(path), "objects": [matched]})
        patch = rhino.File3dm.Read(str(path)).Objects[0].Geometry.Faces[0]
        self.assertTrue(patch.OrientationIsReversed)
        self.assertTrue(patch.ToNurbsSurface().IsRational)
        self.assertEqual((patch.Degree(0), patch.Degree(1)), (1, 2))
        for i in range(21):
            t = i / 20
            boundary = rhino.Point3d(*guide.Value(1 - t, 0).Coord())
            self.assertLess(patch.PointAt(1, t).DistanceTo(boundary), 1e-10)
            opposite_edge = rhino.Point3d(*moving.Value(0, t).Coord())
            self.assertLess(patch.PointAt(0, t).DistanceTo(opposite_edge), 1e-10)
        invalid = dict(request["parameters"], moving_side="invalid")
        with self.assertRaisesRegex(common.BridgeError, "Choose a U minimum"):
            ocp.brep(dict(request, parameters=invalid))

        strength = .65
        tangent_request = dict(request["parameters"], continuity="tangency", tangent_scale=strength)
        tangent = ocp.brep(dict(request, parameters=tangent_request))
        path = self.root / "tangent-surface.3dm"
        bridge.export_3dm({"path": str(path), "objects": tangent["objects"]})
        imported = bridge.import_3dm({"path": str(path)})
        _, restored = ocp.standalone_nurbs_face(imported["objects"], [], imported["document"], "Restored tangent match")
        self.assertEqual((restored.UDegree(), restored.VDegree()), (2, 2))
        for i in range(21):
            t = i / 20
            point, du, dv = ocp.gp_Pnt(), ocp.gp_Vec(), ocp.gp_Vec()
            reference_point, reference_du, reference_dv = ocp.gp_Pnt(), ocp.gp_Vec(), ocp.gp_Vec()
            restored.D1(1, t, point, du, dv)
            guide.D1(1 - t, 0, reference_point, reference_du, reference_dv)
            self.assertLess(point.Distance(reference_point), 1e-10)
            self.assertLess(du.Crossed(reference_dv).Magnitude(), 1e-9)
            self.assertGreater(du.Dot(reference_dv), 0.)
            self.assertAlmostEqual(du.Magnitude() / reference_dv.Magnitude(), strength, places=9)
            self.assertLess(restored.Value(0, t).Distance(moving.Value(0, t)), 1e-10)
        with self.assertRaisesRegex(common.BridgeError, "tangent scale"):
            ocp.brep(dict(request, parameters=dict(tangent_request, tangent_scale=0)))

    def test_match_surface_boundary_matches_curvature_across_nonuniform_rational_patches(self):
        def patch(coordinates, counts, label):
            points = [{"geometry": {"kind": "point", "point": p(*xyz)}} for xyz in coordinates]
            result = ocp.brep({"operation": "surface_control_point_grid", "objects": points,
                               "parameters": {"counts": counts, "degrees": [2, 2]}})
            return ocp.standalone_nurbs_face(result["objects"], [], None, label)

        face, moving = patch([(x, y, .12 * y) for y in (0, 1, 2) for x in (0, 1.5, 3)], [3, 3], "Moving surface")
        moving.InsertUKnot(.32, 1, 0, False)
        face.Reverse()
        source = ocp.shape_record(ocp.refined_nurbs_face(face, moving), "Moving surface")
        edge = [(4, 2, .3), (4, 1, .8), (4, 0, 0)]
        ref_face, guide = patch([(x + d, y, z + .45 * d * d) for d in (0, 1, 2) for x, y, z in edge],
                                [3, 3], "Reference surface")
        guide.InsertVKnot(.2, 1, 0, False)
        guide.SetPole(2, 1, guide.Pole(2, 1), .94)
        reference = ocp.shape_record(ocp.refined_nurbs_face(ref_face, guide), "Reference surface")

        strength = .6
        result = ocp.brep({"operation": "match_surface_boundary_curvature", "objects": [source, reference],
                           "parameters": {"moving_side": "u_max", "reference_side": "v_min",
                                          "reverse_reference": True, "continuity": "curvature",
                                          "tangent_scale": strength}})
        path = self.root / "curvature-matched-surface.3dm"
        bridge.export_3dm({"path": str(path), "objects": result["objects"]})
        imported = bridge.import_3dm({"path": str(path)})
        restored_face, restored = ocp.standalone_nurbs_face(imported["objects"], [], imported["document"],
                                                            "Reopened curvature match")
        self.assertTrue(restored_face.Orientation() == ocp.TopAbs_REVERSED)
        self.assertTrue(restored.IsURational() or restored.IsVRational())
        self.assertEqual((restored.UDegree(), restored.VDegree()), (2, 2))

        def derivatives(surface, u, v):
            point = ocp.gp_Pnt()
            vectors = [ocp.gp_Vec() for _ in range(5)]
            surface.D2(u, v, point, *vectors)
            return point, *vectors

        for step in range(21):
            t = step / 20
            point, du, _, duu, _, duv = derivatives(restored, 1, t)
            target, _, dv, _, dvv, duv_ref = derivatives(guide, 1 - t, 0)
            self.assertLess(point.Distance(target), 1e-10)
            self.assertLess(du.Subtracted(dv.Multiplied(strength)).Magnitude(), 1e-9)
            self.assertLess(duu.Subtracted(dvv.Multiplied(strength ** 2)).Magnitude(), 1e-8)
            self.assertLess(duv.Added(duv_ref.Multiplied(strength)).Magnitude(), 1e-8)
            self.assertLess(restored.Value(0, t).Distance(moving.Value(0, t)), 1e-10)

    def test_blend_surface_boundaries_keeps_both_positions_and_tangents_in_3dm(self):
        def grid(coordinates, counts, degrees):
            points = [{"geometry": {"kind": "point", "point": p(*xyz)}} for xyz in coordinates]
            record, = ocp.brep({"operation": "surface_control_point_grid", "objects": points,
                                "parameters": {"counts": counts, "degrees": degrees}})["objects"]
            record["layer"] = "Design"
            return record

        first = grid([(x, y, .2*x) for y in (0, 1, 2) for x in (0, 3)], [2, 3], [1, 1])
        reference = [(6, 2, 0), (7, 1.5, 1), (6, .6, .6), (6, 0, 0)]
        second = grid([(x + d, y, z + .3*d) for d in (0, 2) for x, y, z in reference], [4, 2], [2, 1])
        second_face, second_surface = ocp.standalone_nurbs_face([second], [], None, "Second fixture")
        second_surface.InsertUKnot(.28, 1, 0, False)
        second_surface.SetPole(2, 1, second_surface.Pole(2, 1), .75)
        second = ocp.shape_record(ocp.refined_nurbs_face(second_face, second_surface), "Second sheet")
        second["layer"] = "Design"
        _, first_surface = ocp.standalone_nurbs_face([first], [], None, "First fixture")
        request = {"operation": "blend_surface_boundaries", "objects": [first, second],
                   "parameters": {"moving_side": "u_max", "reference_side": "v_min",
                                  "reverse_reference": True, "tangent_scales": [.4, .7]}}
        result = ocp.brep(request)
        self.assertEqual(result["metrics"]["faces"], 1)
        self.assertEqual(result["objects"][0]["layer"], "Design")
        path = self.root / "surface-blend.3dm"
        bridge.export_3dm({"path": str(path), "objects": result["objects"]})
        imported = bridge.import_3dm({"path": str(path)})
        _, blend = ocp.standalone_nurbs_face(imported["objects"], [], imported["document"], "Reopened blend")
        self.assertEqual((blend.UDegree(), blend.VDegree()), (3, 2))
        self.assertTrue(blend.IsURational() or blend.IsVRational())
        for i in range(21):
            t = i / 20
            start, du_start, end, du_end = ocp.gp_Pnt(), ocp.gp_Vec(), ocp.gp_Pnt(), ocp.gp_Vec()
            a, du_a, b, dv_b = ocp.gp_Pnt(), ocp.gp_Vec(), ocp.gp_Pnt(), ocp.gp_Vec()
            blend.D1(0, t, start, du_start, ocp.gp_Vec())
            blend.D1(1, t, end, du_end, ocp.gp_Vec())
            first_surface.D1(1, t, a, du_a, ocp.gp_Vec())
            second_surface.D1(1 - t, 0, b, ocp.gp_Vec(), dv_b)
            self.assertLess(start.Distance(a), 1e-10)
            self.assertLess(end.Distance(b), 1e-10)
            self.assertLess(du_start.Crossed(du_a).Magnitude(), 1e-9)
            self.assertLess(du_end.Crossed(dv_b).Magnitude(), 1e-9)
            self.assertGreater(du_start.Dot(du_a), 0.)
            self.assertGreater(du_end.Dot(dv_b), 0.)
            self.assertAlmostEqual(du_start.Magnitude() / du_a.Magnitude(), .4, places=9)
            self.assertAlmostEqual(du_end.Magnitude() / dv_b.Magnitude(), .7, places=9)
        with self.assertRaisesRegex(common.BridgeError, "one tangent scale for each"):
            ocp.brep(dict(request, parameters={"tangent_scales": [.5]}))

    def test_blend_surface_boundaries_supports_independent_curvature_continuity(self):
        def patch(coordinates):
            points = [{"geometry": {"kind": "point", "point": p(*xyz)}} for xyz in coordinates]
            result = ocp.brep({"operation": "surface_control_point_grid", "objects": points,
                               "parameters": {"counts": [3, 3], "degrees": [2, 2]}})
            return ocp.standalone_nurbs_face(result["objects"], [], None, "Blend fixture")

        face, first = patch([(x, y, .1 * x * x + .2 * y) for y in (0, 1, 2) for x in (0, 1.5, 3)])
        first.InsertUKnot(.38, 1, 0, False)
        first.SetPole(first.NbUPoles(), 2, first.Pole(first.NbUPoles(), 2), .97)
        source = ocp.shape_record(ocp.refined_nurbs_face(face, first), "First patch")
        face, second = patch([(6 + d, y, .4 + .3 * d - .08 * d * d + .15 * y)
                              for d in (0, 1, 2) for y in (2, 1, 0)])
        second.InsertVKnot(.23, 1, 0, False)
        second.SetPole(2, 1, second.Pole(2, 1), .96)
        target = ocp.shape_record(ocp.refined_nurbs_face(face, second), "Second patch")

        def derivatives(surface, u, v):
            point = ocp.gp_Pnt()
            vectors = [ocp.gp_Vec() for _ in range(5)]
            surface.D2(u, v, point, *vectors)
            return point, *vectors

        for each, degree in [(["curvature", "curvature"], 5), (["position", "curvature"], 3),
                             (["position", "position"], 1)]:
            request = {"operation": "blend_surface_boundaries_with_continuity", "objects": [source, target],
                       "parameters": {"moving_side": "u_max", "reference_side": "v_min",
                                      "reverse_reference": True, "continuities": each,
                                      "tangent_scales": [.39, .56]}}
            result = ocp.brep(request)
            path = self.root / f"surface-blend-degree-{degree}.3dm"
            bridge.export_3dm({"path": str(path), "objects": result["objects"]})
            imported = bridge.import_3dm({"path": str(path)})
            _, blend = ocp.standalone_nurbs_face(imported["objects"], [], imported["document"], "Reopened blend")
            self.assertEqual(blend.UDegree(), degree)
            for step in range(21):
                t = step / 20
                start, start_du, _, start_duu, _, _ = derivatives(blend, 0, t)
                end, end_du, _, end_duu, _, _ = derivatives(blend, 1, t)
                a, du, _, duu, _, _ = derivatives(first, 1, t)
                b, _, dv, _, dvv, _ = derivatives(second, 1 - t, 0)
                self.assertLess(start.Distance(a), 1e-10)
                self.assertLess(end.Distance(b), 1e-10)
                if each[0] == "curvature":
                    self.assertLess(start_du.Subtracted(du.Multiplied(.39)).Magnitude(), 1e-9)
                    self.assertLess(start_duu.Subtracted(duu.Multiplied(.39 ** 2)).Magnitude(), 1e-8)
                if each[1] == "curvature":
                    self.assertLess(end_du.Subtracted(dv.Multiplied(.56)).Magnitude(), 1e-9)
                    self.assertLess(end_duu.Subtracted(dvv.Multiplied(.56 ** 2)).Magnitude(), 1e-8)

    def test_fillet_adjacent_surfaces_creates_exact_rounded_patch_and_joined_step(self):
        def face(corners):
            points = [{"geometry": {"kind": "point", "point": p(*xyz)}} for xyz in corners]
            record, = ocp.brep({"operation": "surface_from_corners", "objects": points})["objects"]
            record["layer"] = "Sheet"
            return record

        floor = face([(0, 0, 0), (5, 0, 0), (5, 4, 0), (0, 4, 0)])
        side = face([(5, 0, 0), (0, 0, 0), (0, 0, 3), (5, 0, 3)])
        radius = .5
        request = {"operation": "fillet_surfaces", "objects": [floor, side],
                   "parameters": {"radius": radius}}
        joined = ocp.brep(request)
        self.assertEqual(joined["metrics"]["faces"], 3)
        self.assertAlmostEqual(joined["metrics"]["area"], 35 - 10 * radius + 5 * radius * math.pi / 2)
        self.assertEqual(joined["objects"][0]["layer"], "Sheet")
        path = self.root / "surface-fillet.step"
        ocp.export_step({"path": str(path), "objects": joined["objects"]})
        restored = ocp.import_step({"path": str(path)})
        self.assertEqual(restored["metrics"]["faces"], 3)
        self.assertAlmostEqual(restored["metrics"]["area"], joined["metrics"]["area"], places=7)

        patch = ocp.brep(dict(request, parameters={"radius": radius, "trim": False}))
        record, = patch["objects"]
        self.assertEqual(patch["metrics"]["faces"], 1)
        self.assertAlmostEqual(patch["metrics"]["area"], 5 * radius * math.pi / 2)
        shape = ocp.decode_shape(record["source"]["data"])
        surface = ocp.BRepAdaptor_Surface(ocp.TopoDS.Face_s(shape))
        cylinder = surface.Cylinder()
        self.assertAlmostEqual(cylinder.Radius(), radius)
        self.assertEqual(cylinder.Axis().Direction().Coord(), (1., 0., 0.))
        rails = []
        for edge in ocp.unique_edges(shape):
            curve = ocp.BRepAdaptor_Curve(edge)
            point = curve.Value((curve.FirstParameter() + curve.LastParameter()) / 2)
            if abs(point.X() - 2.5) < 1e-8:
                rails.append((point.Y(), point.Z()))
        self.assertEqual(len(rails), 2)
        for actual, expected in zip(sorted(rails), [(0., radius), (radius, 0.)]):
            self.assertAlmostEqual(actual[0], expected[0])
            self.assertAlmostEqual(actual[1], expected[1])

        separated = face([(5, -1, 0), (0, -1, 0), (0, -1, 3), (5, -1, 3)])
        with self.assertRaisesRegex(common.BridgeError, "share one boundary edge"):
            ocp.brep(dict(request, objects=[floor, separated]))
        with self.assertRaisesRegex(common.BridgeError, "fillet radius"):
            ocp.brep(dict(request, parameters={"radius": 0}))

    def test_chamfer_adjacent_surfaces_keeps_distances_with_the_selected_faces(self):
        def face(corners):
            points = [{"geometry": {"kind": "point", "point": p(*coordinates)}} for coordinates in corners]
            record, = ocp.brep({"operation": "surface_from_corners", "objects": points})["objects"]
            return record

        floor = face([(0, 0, 0), (5, 0, 0), (5, 4, 0), (0, 4, 0)])
        wall = face([(5, 0, 0), (0, 0, 0), (0, 0, 3), (5, 0, 3)])
        parameters = {"first_distance": .4, "second_distance": .7, "trim": False}
        request = {"operation": "chamfer_surfaces", "objects": [floor, wall], "parameters": parameters}
        bevel_area = 5 * math.hypot(.4, .7)
        for inputs, expected in [([floor, wall], [(0., .7), (.4, 0.)]),
                                 ([wall, floor], [(0., .4), (.7, 0.)])]:
            result = ocp.brep(dict(request, objects=inputs))
            self.assertEqual(result["metrics"]["faces"], 1)
            self.assertAlmostEqual(result["metrics"]["area"], bevel_area)
            shape = ocp.decode_shape(result["objects"][0]["source"]["data"])
            self.assertEqual(ocp.BRepAdaptor_Surface(ocp.TopoDS.Face_s(shape)).GetType(), ocp.GeomAbs_Plane)
            rails = []
            for edge in ocp.unique_edges(shape):
                curve = ocp.BRepAdaptor_Curve(edge)
                point = curve.Value((curve.FirstParameter() + curve.LastParameter()) / 2)
                if abs(point.X() - 2.5) < 1e-8:
                    rails.append((point.Y(), point.Z()))
            self.assertEqual(len(rails), 2)
            for actual, target in zip(sorted(rails), expected):
                self.assertAlmostEqual(actual[0], target[0])
                self.assertAlmostEqual(actual[1], target[1])

        joined = ocp.brep(dict(request, parameters=dict(parameters, trim=True)))
        path = self.root / "chamfered-surfaces.step"
        ocp.export_step({"objects": joined["objects"], "path": str(path)})
        imported = ocp.import_step({"path": str(path)})
        self.assertEqual(imported["metrics"]["faces"], 3)
        self.assertAlmostEqual(imported["metrics"]["area"], 35 - 5*(.4 + .7) + bevel_area)
        with self.assertRaisesRegex(common.BridgeError, "second chamfer distance"):
            ocp.brep(dict(request, parameters=dict(parameters, second_distance=0)))

    def test_connect_planar_surfaces_extends_and_trims_to_a_shared_step_edge(self):
        def face(corners, name):
            points = [{"geometry": {"kind": "point", "point": p(*coordinates)}} for coordinates in corners]
            record, = ocp.brep({"operation": "surface_from_corners", "objects": points})["objects"]
            return dict(record, name=name, layer="Design")

        def wall(start, y=0):
            return face([(4, y, start), (4, y + 2, start), (4, y + 2, 4), (4, y, 4)], "Wall")

        for floor_end, wall_start in [(3, 1), (5, -1)]:
            floor = face([(0, 0, 0), (floor_end, 0, 0), (floor_end, 2, 0), (0, 2, 0)], "Floor")
            request = {"operation": "connect_planar_surfaces", "objects": [floor, wall(wall_start)],
                       "parameters": {"boundary_edges": [1, 0], "join": False}}
            separate = ocp.brep(request)
            first, second = separate["objects"]
            self.assertEqual([record["name"] for record in (first, second)], ["Floor", "Wall"])
            self.assertAlmostEqual(separate["metrics"]["area"], 16.)
            floor_points = first["geometry"]["mesh"]["positions"]
            wall_points = second["geometry"]["mesh"]["positions"]
            self.assertAlmostEqual(max(point["x"] for point in floor_points), 4.)
            self.assertAlmostEqual(min(point["z"] for point in wall_points), 0.)
            joined = ocp.brep(dict(request, parameters=dict(request["parameters"], join=True)))
            self.assertEqual(joined["objects"][0]["layer"], "Design")
            path = self.root / f"connected-{floor_end}.step"
            ocp.export_step({"objects": joined["objects"], "path": str(path)})
            restored = ocp.import_step({"path": str(path)})
            self.assertEqual((restored["metrics"]["faces"], restored["metrics"]["edges"]), (2, 7))
            self.assertAlmostEqual(restored["metrics"]["area"], 16.)

        with self.assertRaisesRegex(common.BridgeError, "shared edge"):
            ocp.brep(dict(request, objects=[floor, wall(1, y=3)]))
        with self.assertRaisesRegex(common.BridgeError, "intersect along a line"):
            ocp.brep(dict(request, objects=[floor, floor]))

    def test_surface_through_point_grid_interpolates_every_input_sample(self):
        coordinates = [p(x, y, x*x/4 + y*y/3) for y in (0, 1, 3) for x in (0, 2, 5)]
        points = [{"geometry": {"kind": "point", "point": coordinate}} for coordinate in coordinates]
        request = {"operation": "surface_through_point_grid", "objects": points, "parameters": {"counts": [3, 3]}}
        record, = ocp.brep(request)["objects"]
        face = ocp.TopoDS.Face_s(ocp.decode_shape(record["source"]["data"]))
        surface = ocp.BRep_Tool.Surface_s(face)
        self.assertEqual((surface.UDegree(), surface.VDegree()), (3, 3))
        for index, expected in enumerate(coordinates):
            v, u = divmod(index, 3)
            self.assertLess(surface.Value(u / 2, v / 2).Distance(ocp.gp_Pnt(*common.xyz(expected))), 1e-12)

        path = self.root / "surface-through-points.3dm"
        bridge.export_3dm({"path": str(path), "objects": [record]})
        patch = rhino.File3dm.Read(str(path)).Objects[0].Geometry
        self.assertIsInstance(patch, rhino.Brep)
        for index, expected in enumerate(coordinates):
            v, u = divmod(index, 3)
            self.assertLess(patch.Faces[0].PointAt(u / 2, v / 2).DistanceTo(rhino.Point3d(*common.xyz(expected))), 1e-12)
        with self.assertRaisesRegex(common.BridgeError, "Select 9 points"):
            ocp.brep(dict(request, objects=points[:-1]))

    def test_edge_surface_matches_curved_boundaries_in_3dm(self):
        def line(first, last):
            return {"geometry": {"kind": "curve", "curve": {"Line": {"a": first, "b": last}}}}

        def curved(first, middle, last):
            nurbs = {"degree": 2, "control_points": [first, middle, last],
                     "weights": [1, math.sqrt(.5), 1], "knots": [0, 0, 0, 1, 1, 1]}
            return {"geometry": {"kind": "curve", "curve": {"Nurbs": nurbs}}}

        a, b, c, d = p(0, 0, 0), p(4, 0, 0), p(4, 3, 2), p(0, 3, 0)
        base = curved(a, p(2, 0, -1), b)
        opposite = curved(c, p(2, 3, 3), d)
        cases = [[base, opposite], [base, line(a, c), line(c, b)],
                 [base, opposite, line(a, d), line(c, b)]]
        results = [ocp.brep({"operation": "surface_from_edge_curves", "objects": curves}) for curves in cases]
        self.assertEqual([result["metrics"]["faces"] for result in results], [1, 1, 1])
        path = self.root / "edge-surfaces.3dm"
        bridge.export_3dm({"path": str(path), "objects": [result["objects"][0] for result in results]})
        patches = [item.Geometry for item in rhino.File3dm.Read(str(path)).Objects]
        self.assertEqual(len(patches), len(cases))

        def sample_curve(curve):
            domain = curve.Domain
            return [curve.PointAt(domain.T0 + (domain.T1 - domain.T0) * i / 8) for i in range(9)]

        for patch, curves, edge_count in zip(patches, cases, [4, 3, 4]):
            self.assertIsInstance(patch, rhino.Brep)
            self.assertEqual(len(patch.Edges), edge_count)
            saved_samples = [point for edge in patch.Edges for point in sample_curve(edge)]
            for record in curves:
                source = bridge.curve_to_rhino(record["geometry"]["curve"])
                for sample in sample_curve(source):
                    self.assertLess(min(sample.DistanceTo(saved) for saved in saved_samples), 1e-7)

        request = {"operation": "surface_from_edge_curves"}
        with self.assertRaisesRegex(common.BridgeError, "one closed boundary"):
            ocp.brep(dict(request, objects=[base, line(a, d), line(c, b)]))
        with self.assertRaisesRegex(common.BridgeError, "crossing edges"):
            flat_c = p(4, 3, 0)
            ocp.brep(dict(request, objects=[line(a, flat_c), line(flat_c, b), line(b, d), line(d, a)]))

    def test_rhino_mesh_edit_invalidates_embedded_exact_source(self):
        path = self.root / "editable.3dm"
        bridge.export_3dm({"path": str(path), "objects": [self.skewed_prism()]})
        doc = rhino.File3dm.Read(str(path))
        obj = doc.Objects[0]
        geometry, attributes = obj.Geometry, obj.Attributes
        geometry.Translate(rhino.Vector3d(10, 0, 0))
        doc.Objects.Delete(attributes.Id)
        doc.Objects.Add(geometry, attributes)
        self.assertTrue(doc.Write(str(path), 8))
        imported = bridge.import_3dm({"path": str(path)})
        self.assertEqual(imported["objects"][0]["source"]["format"], "rhino3dm")
        self.assertTrue(any("stale" in warning for warning in imported["warnings"]))
        self.assertGreaterEqual(min(v["x"] for v in imported["objects"][0]["geometry"]["mesh"]["positions"]), 10)

    def test_no_overwrite_and_invalid_input_leave_file_untouched(self):
        path = self.root / "sentinel.3dm"
        path.write_bytes(b"KEEP")
        with self.assertRaises(common.BridgeError):
            bridge.export_3dm({"path": str(path), "objects": [self.box()]})
        self.assertEqual(path.read_bytes(), b"KEEP")
        for source in ("garbage", {"format": "python", "data": "ignored"}):
            item = self.box()
            item["source"] = source
            with self.assertRaises(common.BridgeError):
                bridge.export_3dm({"path": str(path), "objects": [item], "overwrite": True})
        self.assertEqual(path.read_bytes(), b"KEEP")

    def test_cli_rejects_malformed_and_nonfinite_json_cleanly(self):
        for payload in (b"{", b"[]", b'{"radius":NaN}', b'{"radius":1e999}'):
            process = subprocess.run([sys.executable, "-I", str(Path(__file__).with_name("compat.py")), "capabilities"],
                                     input=payload, capture_output=True, timeout=20)
            self.assertNotEqual(process.returncode, 0)
            self.assertEqual(process.stdout, b"")
            self.assertNotIn(b"Traceback", process.stderr)
        process = subprocess.run([sys.executable, "-I", str(Path(__file__).with_name("compat.py")), "brep"],
                                 input=b'{"operation":"box"}', capture_output=True, timeout=30)
        self.assertEqual(process.returncode, 0, process.stderr)
        self.assertAlmostEqual(json.loads(process.stdout)["metrics"]["volume"], 1)

    def test_rejects_corrupt_source_and_nonmanifold_mesh(self):
        with self.assertRaises(common.BridgeError):
            common.decode_compressed(base64.b64encode(b"bad zlib").decode())
        with self.assertRaises(common.BridgeError):
            ocp.decode_shape(base64.b64encode(b"not BREP").decode())
        with self.assertRaises(common.BridgeError):
            ocp.mesh_to_shape({"positions": [p(), p(1), p(0, 1)], "indices": [[0, 1, 2]]})
        with self.assertRaises(common.BridgeError):
            common.mesh_data({"positions": [p()], "indices": [[0, 1, 2]]})


if __name__ == "__main__":
    unittest.main()
