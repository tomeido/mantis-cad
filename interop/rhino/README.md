# MantisCAD Review for Rhino

[Install and compare · 설치와 비교](../../docs/RHINO_REVIEW.md) · [Example sources](examples/README.md) · [Host acceptance](dotnet/README.md) · [Launch checklist](../../docs/review/launch.md)

This preview targets Windows x64, Rhino 8.21+ within the 8 series, .NET 8 and Grasshopper 1. It is separate from the standalone GH_IO file converter. The single Yak includes the Rhino command and panel, Grasshopper component, shared .NET library, a Rust helper, offline HTML viewer and samples. The starter ZIP contains the browser viewer, guides and examples.

## Build and verify

Run commands from the repository root. Use the pinned Rust toolchain, .NET SDK 8.0.424, Python 3.12 and [Yak](https://developer.rhino3d.com/guides/yak/yak-cli-reference/). The [Windows packaging workflow](../../.github/workflows/rhino.yml) verifies the downloaded Yak executable and pins NuGet restore via package locks.

For the offline page, use the wasm-bindgen CLI version matching Cargo.lock. The workflow reads the version from the lockfile. This step can run on Linux or Windows.

```sh
cargo build --locked --release -p mantis-app --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir target/review-web target/wasm32-unknown-unknown/release/mantis-app.wasm
python interop/rhino/offline.py target/review-web
```

On Windows, leave the HTML in `dist-downloads/rhino` and run the following in PowerShell. Point `--yak` at a compatible Yak executable if Rhino is installed elsewhere.

```powershell
cargo test --locked -p mantis-review
cargo build --locked --release -p mantis-review --bin mantis-review
foreach ($project in 'Rhino','Grasshopper','Smoke') {
    dotnet build interop/rhino/dotnet/$project -c Release -p:RestoreLockedMode=true
    if ($LASTEXITCODE) { throw "Failed to build $project" }
}
dotnet run --project interop/rhino/dotnet/Smoke -c Release --no-build -- target/release/mantis-review.exe examples/review
python interop/rhino/package.py --yak "$env:ProgramFiles\Rhino 8\System\Yak.exe"
python interop/rhino/smoke_windows.py (Get-Item dist-downloads/rhino/*.yak).FullName
```

The packaged helper test uses a temporary LOCALAPPDATA directory. It exercises DPAPI, encrypted backup and restore, tamper and stale-write checks, and both fixtures without changing the production key. Then complete the [Rhino and GH tests](dotnet/README.md) in a disposable Windows profile. The .NET bridge tests also work on Linux with a native Linux helper. That helper supports reading reviews and declines signing.

## What is shared

- The Rhino panel snapshots a complete selection. The Grasshopper component reads the current solution only when the user chooses **Capture in MantisCAD…**. Its object IDs combine the component instance GUID, path and item index. Reordering a tree can change object correspondence.
- Each operation starts the bundled helper and exchanges one JSON request and response over standard streams. The helper signs explicitly requested saves using a current-user DPAPI key. Only public identity details reach the panel. The encrypted backup uses the same format as the main app.
- Each review is a `PortableWorkspaceV1` with a scoped, signed chain. A metadata panel holds source, units and named numbers. Imported geometry nodes carry points, polylines and triangle meshes in mm. New revisions record changed nodes, including removals. The complete file is limited to 32 MiB, each capture to 10,000 objects and 100 numbers. Use a local drive with hard-link support for atomic file creation.
- The web reader validates the review vocabulary and the signed history before evaluating the requested revisions. The browser opens the two built-in samples by hash or reads a file that the user selects. No private key, editor database or project sync is initialized in review mode. The signature authenticates the recorded data under the displayed key. The display name alone cannot identify a person. The exported review includes its entire history.
- To reproduce comparisons with the CLI, run `cargo run --locked -p mantis-cli -- verify examples/review/lamp.mantis` and `cargo run --locked -p mantis-cli -- diff examples/review/lamp.mantis --from 1 --to 2`. Keep editable Rhino and Grasshopper files separately.

## Web and press kit

Use the existing Trunk app build. At its configured base URL, `#review` opens the lamp and accepts local drops. `#review/lamp` and `#review/facade` select the two included examples. Serve the same build under the public base path before publishing invitations. The browser CI runs `.github/scripts/review_smoke.py` with ChromeDriver.

To record real browser sessions, install Playwright and imageio-ffmpeg in a virtual environment and use a new captures directory. For instance, from a local Trunk build served on port 8080, run the following commands.

```sh
python -m pip install playwright imageio-ffmpeg
python -m playwright install chromium
python interop/rhino/media/clips.py http://127.0.0.1:8080/ dist-downloads/captures
python interop/rhino/media/films.py dist-downloads/captures --archive dist-downloads/rhino/MantisCAD-Review-media.zip
```

The archive contains desktop and mobile captures, exported comparison PNGs, three 15-second clips, a 30-second introduction, a two-minute bilingual guide, English and Korean subtitle files and draft outreach copy. The guide presents Windows steps as instruction screens. Use a verified Windows host for any live Rhino recording.

## Release controls

A manual workflow run builds artifacts. A matching `rhino-v0.1.0-beta.1` tag also prepares a GitHub **draft**. The workflow never pushes to the Yak registry or posts to a community. Use GitHub prereleases for public testing. Keep the stable release pending until the [pilot and installation criteria](../../docs/review/launch.md) are met. Record the exact artifact hashes with test results. A build from a different toolchain needs its own verification.

### Publish the existing GitHub asset to Yak

1. In [Verify or publish a Rhino release to Yak](https://github.com/tomeido/mantis-cad/actions/workflows/rhino-yak.yml), enter the existing GitHub release tag and leave **Publish** unchecked. The Windows job checks the asset digest from the GitHub API and SHA256SUMS, then installs, lists and uninstalls the public .yak using the McNeel CLI. This does not exercise Rhino's UI or register the package.
2. For publication, keep the prerelease suffix on a beta. Run `Yak.exe login --ci` on a trusted workstation with the package owner's Rhino account. Place the output in the repository's Actions secret `YAK_TOKEN`. Keep the token out of source, logs and issues.
3. Run the workflow on `main` with the same tag and **Publish** checked. After validation it uploads the verified bytes and checks the public index. Yak versions cannot be overwritten. If search is delayed after a successful push, check `Yak.exe search --all --prerelease MantisCAD-Review` before attempting another upload.

See [McNeel's publishing guide](https://developer.rhino3d.com/en/guides/yak/pushing-a-package-to-the-server/) and [CI authentication](https://discourse.mcneel.com/t/yak-on-a-ci-server/130129/2).

### Reproduce the Windows ZIP for 0.1.0-beta.1

Place the original published .yak in a clean directory and run `python interop/rhino/windows-kit/build.py PATH_TO_DIRECTORY`. This produces the ZIP and a matching .sha256 file. The script pins the original .yak digest and normalizes Windows text files and ZIP metadata. The ZIP contains no redistribution of McNeel software. For another release, update the version and verified digest in the builder, installer, instructions and checks together.

The [Windows kit check](https://github.com/tomeido/mantis-cad/actions/workflows/rhino-kit.yml) tests the local script with the official Yak CLI under a simulated Rhino install path. A manual run also compares the published ZIP byte for byte with the build. It does not start Rhino or publish to any registry.
