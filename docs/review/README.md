# Compare two design revisions

[한국어](ko.md) · [Rhino plug-in guide](../RHINO_REVIEW.md) · [Sample files](../../examples/review/)

**No Rhino installation?** Extract the starter ZIP and open `MantisCAD-Review.html`. The two signed samples work offline. Use the links at the bottom of the page to switch between them.

**Try the pendant first.** In Rhino, run `MantisCADReview`, choose **Lamp · 240 → 320** and click **Fit in view**. Toggle **A only** and **B only**, then **A + B overlay**. The base stays put. The top rises 80 mm. Switch to **Facade · 6 → 9** in a front view to see which grid lines moved. Use **Off** to clear the preview.

Open the [pendant](https://domeido.asuscomm.com/mantis/#review/lamp) and [facade](https://domeido.asuscomm.com/mantis/#review/facade) demos in your browser. You can also drop [lamp.mantis](../../examples/review/lamp.mantis) or [facade.mantis](../../examples/review/facade.mantis) there. Choose **Side by side** or **Overlay**. **Save PNG** creates a comparison image. The viewer reads the file locally.

## Capture the pendant in Rhino

1. Choose **Sample files** in the panel. Open [lamp.3dm](../../examples/review/lamp.3dm) in Rhino. Select all 24 meshes, run `MantisCADReview` and choose **Save selection…**. On first use, enter your display name to create a local signing key.
2. Check that **New review** is selected. Enter `Height (mm)` and `240`, add a note, then choose **Sign and save…**. Save as `my-lamp.mantis` in your own folder.
3. Open [lamp-320.3dm](../../examples/review/lamp-320.3dm). Run `MantisCADReview` and use **Open review…** to reopen `my-lamp.mantis` in this document. Select all 24 meshes and choose **Save selection… → Add revision**. Use the same variable name with `320`, describe the change and save.
4. Set A to #1 and B to #2. Click **Compare**, then **Fit in view**. The last of the three measured dimensions should match your recorded heights. The two models use the same object IDs.

## Change the 18 m facade in Grasshopper

1. Start with an empty Rhino document in **millimetres**. In Grasshopper, open [facade.gh](../../examples/review/facade.gh). It uses native components. [facade.3dm](../../examples/review/facade.3dm) is a separate six-bay reference, so you can leave it closed.
2. Add **MantisCAD → Review → MantisCAD Capture**. Connect **Floor lines** to **G**. Hold **Shift** while connecting **Bay lines** to the same input. Wire a text panel containing `Bays` to **N** and the **Bays** slider to **V**.
3. At **6**, check that **C** reports 12 objects. Right-click Capture, choose **Capture in MantisCAD…** and sign a new review with a note.
4. Move **Bays** to **9**. Recomputing updates **C** to 15. Capture again and choose **Add revision**. Confirm the new object set after checking the count. The width stays at 18,000 mm, spacing drops from 3,000 to 2,000 mm and total line length grows from 174,000 to 210,000 mm.

## Share or keep designing

**Export copy…** includes earlier geometry, notes, display names and public keys. Check the entire history before sharing. **Copy invitation** copies text only. Attach the exported `.mantis` separately and keep `.mantis-key` private. The sample signing keys are public demonstration keys. To confirm an author's identity, compare their public key through a trusted channel.

The review stores captured geometry and values. Edit the source design in Rhino or Grasshopper. To try parametric editing, open **Web viewer** from the Rhino panel. In the viewer, choose **Open MantisCAD** and use **File → Open workspace / chain…** to open [tower.mantis](../../examples/review/tower.mantis) in the main editor. Change **levels** from 12 to 18 in **Design parameters** and press **F** over the viewport.
