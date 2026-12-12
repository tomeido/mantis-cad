#!/usr/bin/env python3
"""Build the Rhino, Grasshopper and MantisCAD files for the review walkthroughs."""

import argparse
import base64
import json
import math
from pathlib import Path
import subprocess
import tempfile
import uuid
import xml.etree.ElementTree as ET

import rhino3dm as rhino

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
SAMPLES = ROOT / "examples" / "review"
PETALS = 20
BAYS = (6, 9)
HEIGHTS = (240, 320)


def stable_id(name):
    return str(uuid.uuid5(uuid.NAMESPACE_URL, f"https://github.com/tomeido/mantis-cad/examples/{name}"))


def polar(radius, angle, z):
    return [round(radius * math.cos(angle), 4), round(radius * math.sin(angle), 4), round(z, 4)]


def quad(faces, a, b, c, d):
    faces.extend([[a, b, c], [a, c, d]])


def slat(index, count, height):
    """Loft a rectangular strip around a twisting, asymmetric shade profile."""
    points, faces = [], []
    steps = 16
    for j in range(steps + 1):
        t = j / steps
        bulge = math.sin(math.pi * t)
        radius = 76 - 40 * t + (72 + 11 * math.cos(math.pi * t)) * bulge
        angle = math.tau * index / count + 0.95 * t
        width = (0.27 + 0.07 * bulge) * math.tau / count
        z = 3 + (height - 44) * t
        for side, edge in [(-1, -1), (1, -1), (1, 1), (-1, 1)]:
            points.append(polar(radius + side * 2.3, angle + edge * width, z))
        if j:
            for k in range(4):
                a = (j - 1) * 4 + k
                b = (j - 1) * 4 + (k + 1) % 4
                quad(faces, a, b, b + 4, a + 4)
    quad(faces, 3, 2, 1, 0)
    quad(faces, *range(len(points) - 4, len(points)))
    return points, faces


def turned(profile, hollow=False, segments=24):
    """Revolve a radius/height profile, with flat caps or a closed ring section."""
    points = [polar(r, i * math.tau / segments, z) for r, z in profile for i in range(segments)]
    faces = []
    n = len(points)
    for j in range(len(profile) if hollow else len(profile) - 1):
        for i in range(segments):
            a = segments * j + i
            b = segments * j + (i + 1) % segments
            quad(faces, a, b, (b + segments) % n, (a + segments) % n)
    if not hollow:
        points.extend([[0, 0, profile[0][1]], [0, 0, profile[-1][1]]])
        for i in range(segments):
            k = (i + 1) % segments
            faces.extend([[n, k, i], [n + 1, n - segments + i, n - segments + k]])
    return points, faces


def lamp(height):
    parts = []

    def part(name, shape):
        points, triangles = shape
        parts.append(dict(id=stable_id(name), kind="mesh", points=points, triangles=triangles))

    for i in range(PETALS):
        part(f"Petal {i + 1:02}", slat(i, PETALS, height))
    part("Rim", turned([(79, 0), (79, 4), (72, 4), (72, 0)], hollow=True, segments=48))
    part("Opal", turned([(31, 12), (45, 15), (53, 23), (58, 40), (60, 64),
                          (54, height - 94), (38, height - 68), (25, height - 42)]))
    part("Socket", turned([(39, height - 42), (39, height - 38), (21, height - 33),
                          (21, height - 26), (8, height - 26), (8, height - 21)]))
    part("Cable", turned([(2.5, height - 21), (2.5, height)], segments=12))
    return parts


def facade(bays):
    lines = []
    component = stable_id("Facade capture")

    def line(start, end):
        lines.append(dict(id=f"{component}:{{0}}:{len(lines)}", kind="polyline", points=[start, end]))

    for z in range(0, 12001, 3000):
        line([0, 0, z], [18000, 0, z])
    for i in range(bays + 1):
        x = i * 18000 // bays
        line([x, 0, 0], [x, 0, 12000])
    return lines


def revisions(name):
    if name == "lamp":
        source, variable, values, generate = "rhino", "Height (mm)", HEIGHTS, lamp
        messages = ["Set the pendant height to 240 mm", "Lengthen the shade by 80 mm"]
    else:
        source, variable, values, generate = "grasshopper", "Bays", BAYS, facade
        messages = ["Divide 18 m into six 3 m bays", "Reduce the module to 2 m with nine bays"]
    return [
        dict(author="demo-designer", message=message,
             capture=dict(source=source, variables={variable: value}, objects=generate(value)))
        for value, message in zip(values, messages)
    ]


def add_view(model, center, radius, direction, name):
    view = rhino.ViewInfo()
    view.Name = name
    viewport = view.Viewport
    viewport.SetScreenPort((0, 0, 1200, 900))
    vp = rhino.Point3d(*(c - d * radius * 5 for c, d in zip(center, direction)))
    viewport.SetCameraLocation(vp)
    viewport.SetCameraDirection(rhino.Vector3d(*direction))
    viewport.SetCameraUp(rhino.Vector3d(0, 0, 1))
    viewport.TargetPoint = rhino.Point3d(*center)
    w = 4 * radius / 3
    viewport.SetFrustum(-w, w, -radius, radius, radius, radius * 10)
    if not viewport.IsValid:
        raise ValueError(viewport.IsValidWithLog)
    model.Views.Add(view)
    model.NamedViews.Add(view)


def model_file(path, objects):
    model = rhino.File3dm()
    model.Settings.ModelUnitSystem = rhino.UnitSystem.Millimeters
    model.ApplicationName = "MantisCAD Review"
    model.ApplicationUrl = "https://github.com/tomeido/mantis-cad"
    layers = {}

    def attributes(name, color, object_id):
        layer = name.split(" ")[0]
        if layer not in layers:
            material = rhino.Material()
            material.Name = layer
            material.DiffuseColor = (*color, 255)
            material.Shine = 24
            if layer == "Opal":
                material.EmissionColor = (192, 154, 98, 255)
            style = rhino.Layer()
            style.Name = layer
            style.Color = (*color, 255)
            style.RenderMaterialIndex = model.Materials.Add(material)
            layers[layer] = model.Layers.Add(style)
        a = rhino.ObjectAttributes()
        a.Id = uuid.UUID(object_id)
        a.Name = name
        a.LayerIndex = layers[layer]
        return a

    if objects[0]["kind"] == "mesh":
        height = max(p[2] for obj in objects for p in obj["points"])
        add_view(model, (0, 0, height / 2), 194, (-0.53, 0.85, -0.20), "Pendant")
        for i, obj in enumerate(objects):
            if i < PETALS:
                name, rgb = f"Petal {i + 1:02}", (180, 99, 53)
            else:
                name, rgb = [
                    ("Rim", (120, 61, 39)), ("Opal", (255, 236, 188)),
                    ("Socket", (178, 127, 57)), ("Cable", (38, 42, 50))
                ][i - PETALS]
            mesh = rhino.Mesh()
            mesh.Vertices.UseDoublePrecisionVertices = True
            for point in obj["points"]:
                mesh.Vertices.AddPoint3d(*point)
            for triangle in obj["triangles"]:
                mesh.Faces.AddFace(*triangle)
            mesh.Normals.ComputeNormals()
            mesh.Compact()
            if not mesh.IsValid or not mesh.IsClosed or mesh.IsManifold(True) != (True, True, False):
                raise ValueError(f"Invalid pendant part {name}")
            model.Objects.AddMesh(mesh, attributes(name, rgb, obj["id"]))
    else:
        add_view(model, (9000, 0, 6000), 8150, (0, 1, 0), "Elevation")
        for i, obj in enumerate(objects):
            if i < 5:
                name, rgb = f"Floor {i}", (60, 75, 105)
            else:
                name, rgb = f"Bay {i - 5}", (10, 142, 148)
            start, end = (rhino.Point3d(*point) for point in obj["points"])
            model.Objects.AddLine(start, end, attributes(name, rgb, stable_id(name)))
    # Encode in memory to keep local build paths out of the archive.
    options = rhino.File3dmWriteOptions()
    options.Version = 8
    path.write_bytes(base64.b64decode(model.Encode(options)))
    read_back = rhino.File3dm.Read(str(path))
    if not read_back or read_back.Settings.ModelUnitSystem != rhino.UnitSystem.Millimeters:
        raise ValueError(f"Could not read {path} in mm")
    if len(read_back.Objects) != len(objects) or not read_back.Views[0].Viewport.IsValid:
        raise ValueError(f"Missing objects or view in {path}")
    for obj, expected in zip(read_back.Objects, objects):
        geometry = obj.Geometry
        if not geometry.IsValid:
            raise ValueError(f"Invalid {obj.Attributes.Name} in {path}")
        if isinstance(geometry, rhino.Mesh):
            if str(obj.Attributes.Id) != expected["id"] or not geometry.IsClosed:
                raise ValueError(f"Invalid mesh or ID for {obj.Attributes.Name}")
            if geometry.Faces.TriangleCount != len(expected["triangles"]) or any(
                list(geometry.Faces[i][:3]) != face for i, face in enumerate(expected["triangles"])
            ):
                raise ValueError(f"Mesh topology differs from the review in {path}")
            points = geometry.Vertices.ToPoint3dArray()
        else:
            points = [geometry.PointAtStart, geometry.PointAtEnd]
        if len(points) != len(expected["points"]) or any(
            math.dist((p.X, p.Y, p.Z), q) > 0.0001 for p, q in zip(points, expected["points"])
        ):
            raise ValueError(f"Geometry differs from the review in {path}")


def grasshopper_file(path, converter):
    """The editable source definition has only native Grasshopper components."""
    source = (HERE / "facade.ghx").read_bytes()
    subprocess.run([converter, "encode", path], input=source, check=True, timeout=45)
    decoded = subprocess.check_output([converter, "decode", path], timeout=45)
    before, after = ET.fromstring(source), ET.fromstring(decoded)
    def values(xml, name):
        return sorted((item.get("index", ""), (item.text or "").strip())
                      for item in xml.findall(f".//item[@name='{name}']"))

    for name in ["GUID", "InstanceGuid", "Source", "NickName", "Value", "ObjectCount"]:
        if values(before, name) != values(after, name):
            raise ValueError(f"Grasshopper binary round-trip changed {name}")
    ids = [value for _, value in values(after, "InstanceGuid")]
    if len(ids) != len(set(ids)) or any(source not in ids for _, source in values(after, "Source")):
        raise ValueError("Duplicate Grasshopper component or dangling wire")
    for node in after.findall(".//chunk[@name='Container']"):
        if node.findtext("items/item[@name='NickName']") == "Bays":
            slider = node.find("chunks/chunk[@name='Slider']")
            if slider is not None and float(slider.findtext("items/item[@name='Value']")) == BAYS[0]:
                return
    raise ValueError("The Bays slider must start at the first review value")


def tower_file(path):
    chain = json.loads((ROOT / "examples/demo-chain.json").read_bytes())
    workspace = dict(format_version=1, id="tower", name="Twisted tower",
                     updated_ms=chain["blocks"][-1]["timestamp_ms"],
                     chain=chain, pending=[], recovery_ops=[])
    path.write_text(json.dumps(workspace, indent=2) + "\n", encoding="utf-8", newline="\n")


def build(directory, helper, converter):
    for name in ("lamp", "facade"):
        entries = revisions(name)
        for i, entry in enumerate(entries):
            if name == "facade" and i:
                continue
            base = name if i == 0 else "lamp-320"
            model_file(directory / f"{base}.3dm", entry["capture"]["objects"])
        subprocess.run([helper, directory / f"{name}.mantis"],
                       input=json.dumps(entries).encode(), check=True, timeout=45)
    grasshopper_file(directory / "facade.gh", converter)
    tower_file(directory / "tower.mantis")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--review-sample", type=Path, required=True, help="Rust review_sample executable")
    parser.add_argument("--gh-io", type=Path, required=True, help="MantisCAD mantis-gh-io executable")
    parser.add_argument("--output", type=Path, default=SAMPLES, help="Directory for the example files")
    args = parser.parse_args()
    args.output.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=args.output) as folder:
        staging = Path(folder)
        build(staging, args.review_sample.resolve(), args.gh_io.resolve())
        for path in sorted(staging.iterdir()):
            print(f"{path.name}  {path.stat().st_size:,} bytes")
            path.replace(args.output / path.name)


if __name__ == "__main__":
    main()
