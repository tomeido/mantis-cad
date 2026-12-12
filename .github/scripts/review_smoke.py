#!/usr/bin/env python3
"""Exercise review-only startup and local file handling using the existing ChromeDriver."""

from __future__ import annotations

import json
import sys
from urllib.parse import urldefrag

from browser_smoke import (
    WebDriverError,
    browser_session,
    execute_script,
    parse_args,
    webdriver_request,
)

# Keep the assertions next to the browser actions. Load the same signed samples
# used by the app through the real picker/drop handlers including a bad signature.
SCENARIO = r"""
const done = arguments[arguments.length - 1];
(async () => {
    const el = id => document.getElementById(id);
    const assert = (ok, msg) => { if (!ok) throw new Error(msg); };
    const until = async (ready, msg) => {
        for (let n = 0; n < 100; ++n) {
            if (ready()) return;
            await new Promise(resolve => setTimeout(resolve, 40));
        }
        throw new Error(msg);
    };
    const lang = document.documentElement.lang;
    assert(el("notice").hidden, el("notice").textContent);
    assert(el("history").children.length === 2 && el("verified").offsetWidth, "missing verified history");
    assert(el("variables").textContent.includes("Height (mm)"), "lamp is missing");
    assert(el("to").value === "2" && el("from").value === "1", "default pair");
    assert(!document.querySelector("input:not([type=file]), textarea, [contenteditable]"), "unexpected editor control");
    el("language").click();
    assert(document.documentElement.lang !== lang, "language did not change");
    el("history").querySelector("summary").click();
    assert(el("history").querySelector("code").textContent.length === 64, "signer key not shown");
    el("modes").querySelector("[value=overlay]").click();
    assert(el("stage").dataset.mode === "overlay", "overlay unavailable");

    // Capture the actual exported image without requiring a downloads directory.
    const png = new Promise(resolve => {
        const create = URL.createObjectURL;
        URL.createObjectURL = function(blob) {
            URL.createObjectURL = create;
            resolve(blob);
            return create.call(URL, blob);
        };
        HTMLAnchorElement.prototype.click = () => {};
    });
    el("export").click();
    const image = await createImageBitmap(await png);
    assert(image.width === 1600 && image.height === 1000, "wrong PNG dimensions");
    const canvas = document.createElement("canvas");
    canvas.width = 1600;
    canvas.height = 1000;
    const ctx = canvas.getContext("2d");
    ctx.drawImage(image, 0, 0);
    for (const offset of [0, 800]) {
        const pixels = ctx.getImageData(offset, 150, 800, 570).data;
        let count = 0;
        for (let i = 0; i < pixels.length; i += 4) {
            const difference = pixels[i] - pixels[i+1];
            if (offset ? difference < -20 : difference > 20) ++count;
        }
        assert(count > 500, "PNG missing a lamp");
    }
    location.hash = "#review/facade";
    await until(() => el("variables").textContent.includes("Bays"), "facade not loaded");
    const set = (id, index) => {
        el(id).value = index;
        el(id).dispatchEvent(new Event("change"));
    };
    set("from", 2);
    set("to", 1);
    const values = Array.from(el("variables").querySelectorAll("td")).map(td => td.textContent);
    assert(values.join(",") === "9,6", "A/B order was not preserved");

    const transfer = (bytes, name) => {
        const data = new DataTransfer();
        data.items.add(new File([bytes], name));
        return data;
    };
    const bytes = window.wasmBindings.review_sample("lamp");
    const local = transfer(bytes, "test-local.mantis");
    el("local").files = local.files;
    el("local").dispatchEvent(new Event("change"));
    await until(() => el("title").textContent === "test-local.mantis", "picker failed");
    assert(el("download").hidden && location.hash === "#review", "local file advertised as sample");
    const model = JSON.parse(new TextDecoder().decode(bytes));
    const bad = model.chain.blocks[1];
    bad.sig = (bad.sig.startsWith("0") ? "1" : "0") + bad.sig.slice(1);
    dispatchEvent(new DragEvent("drop", {
        dataTransfer: transfer(JSON.stringify(model), "invalid.mantis")
    }));
    await until(() => !el("notice").hidden, "tampered file accepted");
    assert(el("title").textContent === "test-local.mantis", "failed open discarded last view");
    dispatchEvent(new DragEvent("drop", {
        dataTransfer: transfer(window.wasmBindings.review_sample("facade"), "drop.mantis")
    }));
    await until(() => el("title").textContent === "drop.mantis", "drop failed");
    assert(el("notice").hidden, "error did not clear");
    assert(!(await indexedDB.databases()).some(db => db.name === "mantis-cad"), "review created editor DB");
    assert(!localStorage.length, "review wrote browser storage");
    assert(!performance.getEntriesByType("resource").some(e => e.name.includes("/api/")), "review contacted API");
    done({ok: true, revisions: el("history").children.length});
})().catch(error => done({failure: String(error)}));
"""


def main() -> int:
    args = parse_args()
    args.url = urldefrag(args.url).url + "#review/lamp"
    with browser_session(args) as (session_id, _):
        result = execute_script(args.webdriver, session_id, SCENARIO, asynchronous=True)
        if not result or not result.get("ok"):
            raise WebDriverError(f"review failed: {result}")
        webdriver_request(
            args.webdriver,
            "POST",
            f"session/{session_id}/goog/cdp/execute",
            {
                "cmd": "Emulation.setDeviceMetricsOverride",
                "params": {"width": 320, "height": 720, "deviceScaleFactor": 2, "mobile": True},
            },
        )
        fits = execute_script(
            args.webdriver, session_id,
            """
            const canvas = document.getElementById("mantis_canvas");
            return document.documentElement.scrollWidth <= 320 &&
                canvas.clientWidth === 320 && canvas.clientHeight > 200;
            """,
        )
        if not fits:
            raise WebDriverError("narrow phone layout overflow or missing viewport")
        print(f"review smoke passed: {json.dumps(result)}")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (WebDriverError, TimeoutError) as exc:
        print(f"review smoke failed: {exc}", file=sys.stderr)
        raise SystemExit(1) from exc
