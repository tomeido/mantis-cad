#!/usr/bin/env python3
"""Check Windows performance reports against the release candidate and its targets."""

import argparse
import hashlib
import json
import math
from pathlib import Path
from zipfile import BadZipFile, ZipFile


def read_report(path, mode, installer_size, installer_hash, executable_hash):
    # Windows PowerShell 5.1 writes UTF-16 with a BOM when redirected using >.
    report = json.loads(path.read_bytes())
    if not isinstance(report, dict):
        raise ValueError(f"{path}: expected a JSON object")
    for key, expected in {
        "mode": mode,
        "installer_bytes": installer_size,
        "installer_sha256": installer_hash,
        "executable_sha256": executable_hash,
    }.items():
        value = report.get(key)
        if isinstance(value, str):
            value = value.lower()
        if type(value) is not type(expected) or value != expected:
            raise ValueError(f"{path}: {key} does not match this candidate or run mode")
    return report


def samples(report, field, count, types):
    values = report.get(field)
    if (
        not isinstance(values, list)
        or len(values) != count
        or any(type(value) not in types or not 0 < value < math.inf for value in values)
    ):
        raise ValueError(f"{field}: expected {count} positive finite samples")
    return values


def check(installer, portable, startup_file, model_file):
    installer_size = installer.stat().st_size
    with installer.open("rb") as source:
        installer_hash = hashlib.file_digest(source, "sha256").hexdigest()
    with ZipFile(portable) as archive:
        executables = [
            entry for entry in archive.infolist()
            if entry.filename.rsplit("/", 1)[-1] == "MantisCAD.exe"
        ]
        if len(executables) != 1:
            raise ValueError(f"{portable}: expected exactly one MantisCAD.exe")
        with archive.open(executables[0]) as source:
            executable_hash = hashlib.file_digest(source, "sha256").hexdigest()

    startup = read_report(startup_file, "startup", installer_size, installer_hash, executable_hash)
    model = read_report(model_file, "model", installer_size, installer_hash, executable_hash)
    startup_max = max(samples(startup, "startup_ms", 5, (int, float)))
    edit_p95 = sorted(samples(model, "edit_ms", 40, (int, float)))[37]
    working_set_max = max(samples(model, "working_set_bytes_at_100_bays", 20, (int,)))

    return {
        "installer_bytes": installer_size,
        "installer_sha256": installer_hash,
        "executable_sha256": executable_hash,
        "max_startup_ms": startup_max,
        "edit_p95_ms": edit_p95,
        "max_working_set_bytes": working_set_max,
        "passed": (
            installer_size <= 8 * 1024**2
            and startup_max <= 2000
            and edit_p95 <= 100
            and working_set_max <= 250 * 1024**2
        ),
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("installer", type=Path, help="Windows x64 setup EXE")
    parser.add_argument("portable", type=Path, help="Windows x64 portable ZIP from the same build")
    parser.add_argument("startup", type=Path, help="Startup JSON from measure_windows.ps1")
    parser.add_argument("model", type=Path, help="Model JSON from measure_windows.ps1")
    args = parser.parse_args()
    try:
        summary = check(args.installer, args.portable, args.startup, args.model)
    except (BadZipFile, OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")
    print(json.dumps(summary, indent=2))
    raise SystemExit(0 if summary["passed"] else 1)
