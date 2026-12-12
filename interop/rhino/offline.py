#!/usr/bin/env python3
"""Bundle the local review page as a single HTML file from wasm-bindgen --target web output."""

import argparse
from base64 import b64encode
import gzip
import json
from pathlib import Path
import re


ROOT = Path(__file__).resolve().parents[2]
APP = ROOT / 'crates/mantis-app'


def bundle(bindings, destination):
    wasm = (bindings / 'mantis-app_bg.wasm').read_bytes()
    if not wasm.startswith(b'\0asm'):
        raise ValueError("Expected a WebAssembly module")
    module = (bindings / 'mantis-app.js').read_text(encoding='utf-8')
    if not all(f'function review_{name}(' in module for name in ['font', 'sample', 'compare']):
        raise ValueError("Build a current mantis-app with wasm-bindgen --target web")
    # No network requests or file:// module downloads. The browser decompresses
    # the same local WASM module that handles both the reader and editor.
    payload = b64encode(gzip.compress(wasm, compresslevel=6, mtime=0)).decode('ascii')
    module = json.dumps(module).replace('<', r'\u003c')
    boot = f"""<script type="module">
    try {{
        const url = URL.createObjectURL(new Blob([{module}], {{type:'text/javascript'}}));
        const api = await import(url);
        URL.revokeObjectURL(url);
        const compressed = Uint8Array.from(atob('{payload}'), c => c.charCodeAt(0));
        const stream = new Blob([compressed]).stream().pipeThrough(new DecompressionStream('gzip'));
        await api.default({{module_or_path: await new Response(stream).arrayBuffer()}});
        window.wasmBindings = api;
        window.dispatchEvent(new Event('TrunkApplicationStarted'));
    }} catch (error) {{
        const loading = document.getElementById("loading");
        if (loading) loading.textContent = "Cannot start MantisCAD Review. Use a current browser with WebAssembly and WebGL 2.";
        console.error(error);
    }}
    </script>"""
    html = (APP / 'index.html').read_text(encoding='utf-8')
    # The promotional website is independent of the single-file reader.
    html = re.sub(r'^    <link data-trunk rel="copy-file" href="rhino/[^"]+" />\n', '', html, flags=re.M)
    html = re.sub(r'<link data-trunk rel="rust".*?/>', '', html, flags=re.S)
    html = html.replace(' nonce="{{__MANTIS_CSP_NONCE__}}"', '')
    html = html.replace('<title>MantisCAD</title>', '<title>MantisCAD Review</title>')
    css = (APP / 'review.css').read_text(encoding='utf-8')
    html = html.replace('<link data-trunk rel="css" href="review.css" />', f'<style>{css}</style>')
    script = (APP / 'review.js').read_text(encoding='utf-8').replace('</script', r'<\/script')
    html = html.replace('<script data-trunk src="review.js"></script>',
                        '<script>if (!location.hash) history.replaceState(null, "", "#review/lamp");\n'
                        + script + '</script>\n' + boot)
    if "data-trunk" in html or boot not in html or css not in html:
        raise ValueError("Update the offline template to match index.html")
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_text(html, encoding='utf-8', newline='\n')
    print(destination, destination.stat().st_size)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bindings", type=Path)
    parser.add_argument("--output", type=Path,
                        default=ROOT / 'dist-downloads/rhino/MantisCAD-Review.html')
    args = parser.parse_args()
    bundle(args.bindings, args.output)
