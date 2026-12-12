# Rhino host checks

Use the .NET 8 SDK. From the repository root, run the following checks after building the native Rust helper. Linux can cross-compile the two Windows assemblies and run the bridge test.

```sh
cargo build --locked -p mantis-review
dotnet build interop/rhino/dotnet/Rhino -c Release -p:RestoreLockedMode=true
dotnet build interop/rhino/dotnet/Grasshopper -c Release -p:RestoreLockedMode=true
dotnet run --project interop/rhino/dotnet/Smoke -c Release -p:RestoreLockedMode=true -- target/debug/mantis-review examples/review
```

On Windows, pass the corresponding `mantis-review.exe` path. The smoke test checks the JSON boundary, local file copy and revision handling without opening Rhino. For Windows identity and backup checks, run `python interop/rhino/smoke_windows.py PATH_TO_PACKAGE.yak` on Windows.

## Test in the host

Use a disposable Windows profile with Rhino 8.21 or newer in the 8 series, running .NET 8. Record the Rhino service release, runtime, language, display scaling and package checksum. Keep the original example files intact.

1. Install the local Yak in a clean profile and restart Rhino. Run `MantisCADReview`, then follow the [lamp and facade walkthroughs](../../../docs/review/README.md). Confirm each explicit save produces exactly one revision. Check both paths, opening Rhino first and starting with the component in Grasshopper before the panel has ever been shown.
2. Change a slider repeatedly, reopen the GH definition and recompute. The review file should stay byte-identical until the next explicit save. Try empty optional variables, mismatched counts, duplicate names, a multi-branch tree and a missing object. Reopening the same GH definition should retain stable IDs for unchanged paths and indices.
3. Capture an inch-long Rhino line in an inch document and verify a length of 25.4 mm. In a millimetre document, capture a closed rectangle, a point, a circle, a quad mesh and a Brep. Verify the preview, including the closing segment and two triangles per quad. Check the Rhino object IDs, face types, visibility, layers and document modified state remain unchanged.
4. In a disposable copy, remove an object from the next selection and cancel the warning. Reopen the file and check the previous head. Open the same review from another Rhino instance, append there, then try to append or export the stale view in the first instance. Reopen to inspect the new revision.
5. Toggle A, B, overlay and off, then hide the panel, close the document and open another file. Check that no geometry remains on screen or in the Rhino object table. Fit should change only the active viewport.
6. Try a local key backup, a wrong password, then a successful restore under a separate clean Windows profile. Compare the public keys. Test export without overwriting, copy the invitation, and verify that the exported file opens in the browser viewer without the key. Uninstall the package and verify that user files remain accessible.
