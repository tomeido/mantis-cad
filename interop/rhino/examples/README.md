# Rebuild the review examples

The two review files contain generated geometry signed with publicly reproducible demo keys. Keep these keys out of real projects. The editable tower wraps the existing signed `examples/demo-chain.json` in a portable workspace.

From the repository root, install [rhino3dm](../../requirements-3dm.txt) in a Python 3.11+ virtual environment. Build the [binary Grasshopper converter](../../grasshopper/README.md) or use the executable from its release archive. The generator uses the native Grasshopper definition in [facade.ghx](facade.ghx) as editable source.

```sh
python3 -m pip install -r interop/requirements-3dm.txt
cargo build --locked -p mantis-review --example review_sample
python3 interop/rhino/examples/generate.py \
  --review-sample target/debug/examples/review_sample \
  --gh-io /path/to/mantis-gh-io \
  --output /tmp/mantis-examples
```

On Windows, use the corresponding `.exe` paths. Omitting `--output` replaces the seven files in `examples/review/`. The generator checks the Rhino files after reopening them, compares the Grasshopper components, wires and slider values through GH_IO and verifies both signed reviews. Rhino archive metadata can vary between runs.

For host acceptance, follow the [walkthrough](../../../docs/review/README.md) in Rhino 8. Check the dimensions of both lamp files, the Grasshopper object counts at six and nine bays, and the same measurements in the browser. A successful binary conversion alone cannot validate an interactive Grasshopper solution.
