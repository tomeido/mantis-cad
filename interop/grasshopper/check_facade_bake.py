#!/usr/bin/env python3
"""Check line geometry baked by Grasshopper in the 18 m facade release task."""

import argparse
import hashlib
import json
from math import dist
from pathlib import Path

import rhino3dm as rhino


TOLERANCE_MM = 0.01


def check_bake(path, floors):
    model = rhino.File3dm.Read(str(path))
    if model is None:
        raise ValueError(f"Could not read Rhino model {path}")
    if model.Settings.ModelUnitSystem != rhino.UnitSystem.Millimeters:
        raise ValueError("Bake into a millimeter document")

    width = 18_000
    height = floors * 3_000
    expected = [
        ((0, 0, z), (width, 0, z)) for z in range(0, height + 1, 3_000)
    ] + [
        ((x, 0, 0), (x, 0, height)) for x in range(0, width + 1, 2_000)
    ]
    if len(model.Objects) != len(expected):
        raise ValueError(f"Expected {len(expected)} lines, found {len(model.Objects)} objects")

    maximum_error = 0.0
    for obj in model.Objects:
        curve = obj.Geometry
        if (
            not isinstance(curve, rhino.Curve)
            or not curve.IsValid
            or curve.IsClosed
            or not curve.IsLinear(TOLERANCE_MM)
        ):
            raise ValueError(f"Expected an open line at Rhino object {obj.Attributes.Id}")
        start, end = (
            (point.X, point.Y, point.Z) for point in (curve.PointAtStart, curve.PointAtEnd)
        )
        for i, (a, b) in enumerate(expected):
            error = min(max(dist(start, a), dist(end, b)), max(dist(start, b), dist(end, a)))
            if error <= TOLERANCE_MM:
                maximum_error = max(maximum_error, error)
                expected.pop(i)
                break
        else:
            raise ValueError(f"Unexpected or duplicate facade line from {start} to {end}")

    with path.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    return {
        "sha256": digest,
        "floors": floors,
        "floor_lines": floors + 1,
        "bay_lines": 10,
        "max_endpoint_error_mm": maximum_error,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bake", type=Path, help="Millimeter 3DM containing the baked facade lines")
    parser.add_argument("--floors", type=int, choices=[4, 5], required=True)
    args = parser.parse_args()
    try:
        print(json.dumps(check_bake(args.bake, args.floors)))
    except (OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")
