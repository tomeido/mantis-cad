#!/usr/bin/env python3
"""Assemble the Windows Yak and starter kit from verified build outputs."""

import argparse
import hashlib
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import zipfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
MANIFEST = HERE / "manifest.yml"
# Some headless Yak builds cannot invoke GH_AssemblyInfo. Keep the
# restore ID in the manifest and verify that it matches the actual GHA.
LIBRARY_ID = re.search(r'const string LibraryId = "([0-9a-f-]+)"',
                       (HERE / "dotnet/Grasshopper/CaptureComponent.cs").read_text(encoding="utf-8"))[1]
VERSION = re.search(r"^version: (\S+)$", MANIFEST.read_text(), re.M)[1]
SAMPLES = ("facade.3dm", "facade.gh", "facade.mantis", "lamp.3dm",
           "lamp-320.3dm", "lamp.mantis", "tower.mantis")


def inputs(helper, viewer):
    files = {
        "tools/mantis-review.exe": helper,
        "MantisCAD-Review.html": viewer,
        "manifest.yml": MANIFEST,
        "mantis-cad.png": ROOT / "packaging/mantis-cad.png",
        "LICENSE.txt": ROOT / "LICENSE",
        "THIRD_PARTY_LICENSES.md": ROOT / "crates/mantis-kernel/THIRD_PARTY_LICENSES.md",
        "INSTALL.md": ROOT / "docs/RHINO_REVIEW.md",
        "README.md": ROOT / "docs/review/README.md",
        "ko.md": ROOT / "docs/review/ko.md",
    }
    for name in SAMPLES:
        files["samples/" + name] = ROOT / "examples/review" / name
    for project, binary in [("Review", "MantisCAD.Review.dll"),
                            ("Rhino", "MantisCADReview.rhp"),
                            ("Grasshopper", "MantisCADCapture.gha")]:
        files[binary] = HERE / "dotnet" / project / "bin/Release/net8.0-windows" / binary
    return files


def build(args):
    if args.tag and args.tag != f"rhino-v{VERSION}":
        raise ValueError("Tag must match manifest version")
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    package = output / f"MantisCAD-Review-{VERSION}-rh8_21-win.yak"
    kit = output / f"MantisCAD-Review-{VERSION}-starter-kit.zip"
    viewer = output / "MantisCAD-Review.html"
    if args.viewer and args.viewer.resolve() != viewer:
        shutil.copyfile(args.viewer, viewer)
    if not viewer.is_file() or b"review_compare" not in viewer.read_bytes():
        raise ValueError("Generate MantisCAD-Review.html with offline.py first")
    files = inputs(args.helper.resolve(), viewer)
    with tempfile.TemporaryDirectory(prefix="mantis-yak-") as directory:
        stage = Path(directory)
        for name, source in files.items():
            target = stage / name
            target.parent.mkdir(parents=True, exist_ok=True)
            if name == "manifest.yml":
                manifest = source.read_text(encoding="utf-8")
                if args.tag:
                    manifest = manifest.replace("/blob/main/", f"/blob/{args.tag}/")
                target.write_text(manifest, encoding="utf-8", newline="\n")
            elif name in ("README.md", "ko.md", "INSTALL.md"):
                text = source.read_text(encoding="utf-8")
                for old, new in [("../../examples/review/", "samples/"),
                                 ("../RHINO_REVIEW.md", "INSTALL.md"),
                                 ("(review/README.md)", "(README.md)"),
                                 ("(review/ko.md)", "(ko.md)")]:
                    text = text.replace(old, new)
                target.write_text(text, encoding="utf-8", newline="\n")
            else:
                shutil.copyfile(source, target)
            if target.suffix in (".exe", ".rhp", ".dll", ".gha"):
                with target.open("rb") as binary:
                    if binary.read(2) != b"MZ":
                        raise ValueError(f"Expected a Windows PE file in {name}")
        subprocess.run([args.yak, "--debug", "build", "--platform", "win"], cwd=stage, check=True)
        archive, = stage.glob("*.yak")
        if archive.name.lower() != package.name.lower():
            raise ValueError(f"Unexpected Yak distribution: {archive.name}")
        with zipfile.ZipFile(archive) as yak:
            names = {f.filename for f in yak.infolist() if not f.is_dir()}
            if names != set(files) or yak.testzip() is not None:
                raise ValueError(f"Unexpected package contents: {names ^ set(files)}")
            for name in files:
                if name != "manifest.yml" and yak.read(name) != (stage / name).read_bytes():
                    raise ValueError(f"Packaged file differs from build input: {name}")
            manifest = yak.read("manifest.yml").decode("utf-8-sig")
            if f"version: {VERSION}" not in manifest.splitlines():
                raise ValueError("Yak manifest has the wrong version")
            if (re.findall(r"guid:([0-9a-f-]+)", manifest.lower()) != [LIBRARY_ID]
                    or LIBRARY_ID.encode() not in yak.read("MantisCADCapture.gha")):
                raise ValueError("Expected one Grasshopper restore ID matching the library")
        shutil.copyfile(archive, package)
        with zipfile.ZipFile(kit, "w", compression=zipfile.ZIP_DEFLATED) as starter:
            for name in files:
                if name.startswith("samples/") or name.endswith((".md", ".txt", ".html")):
                    starter.write(stage / name, name)
    checksums = output / "SHA256SUMS"
    checksums.write_text("".join(
        f"{hashlib.sha256(f.read_bytes()).hexdigest()}  {f.name}\n" for f in (package, kit, viewer)
    ), encoding="ascii")
    print(checksums.read_text())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--yak", default="yak", help="Absolute path or command on PATH")
    parser.add_argument("--helper", type=Path, default=ROOT / "target/release/mantis-review.exe")
    parser.add_argument("--viewer", type=Path, help="Defaults to MantisCAD-Review.html in the output folder")
    parser.add_argument("--output", type=Path, default=ROOT / "dist-downloads/rhino")
    parser.add_argument("--tag", help="Check a rhino-v release tag")
    build(parser.parse_args())
