// This script only mounts on #review. The Rust entrypoint checks the same
// prefix before constructing an editor, signing identity, storage or sync.
(() => {
    "use strict";
    const requested = () => location.hash.startsWith("#review");
    if (!requested()) {
        addEventListener("hashchange", () => { if (requested()) location.reload(); });
        return;
    }
    if (window.wasmBindings) start();
    else addEventListener("TrunkApplicationStarted", start, {once: true});

    function start() {
        const api = window.wasmBindings;
        const font = new FontFace("Nanum Gothic", api.review_font());
        document.fonts.add(font);
        font.load();
        const $ = id => document.getElementById(id);
        const node = (tag, text, parent) => {
            const el = document.createElement(tag);
            el.textContent = text;
            parent.append(el);
            return el;
        };
        let korean = navigator.language.startsWith("ko");
        const t = (en, ko) => korean ? ko : en;
        const sampleName = id => id === "lamp" ? t("Pendant lamp", "펜던트 조명") : t("Facade", "파사드");
        const short = key => key.slice(0, 8) + "…" + key.slice(-6);
        const number = value => value == null ? "—" : value.toLocaleString(korean ? "ko-KR" : "en-US",
            {maximumSignificantDigits: 6});
        let current, loading = 0, viewer, mode = "split";
        document.documentElement.classList.add("review");
        // Only static markup is parsed. All model data is inserted as text.
        document.body.innerHTML = `
          <header>
            <h1><svg width="30" height="30" viewBox="0 0 32 32" aria-hidden="true">
              <rect width="32" height="32" rx="8" fill="#14231f"/>
              <path d="M8 23V9l8 8 8-8v14" stroke="#63dfad" stroke-width="3" fill="none" stroke-linejoin="round" stroke-linecap="round"/>
            </svg>MantisCAD <span data-en="Review" data-ko="리뷰"></span></h1>
            <button id="language"></button>
            <input type="file" id="local" accept=".mantis" hidden>
            <button id="open"><svg viewBox="0 0 24 24"><path d="M3 18V5h7l2 3h8v4M3 19l3-8h16l-3 8z"/></svg>
                <span data-en="Open .mantis" data-ko=".mantis 열기"></span></button>
            <button id="export" disabled><svg viewBox="0 0 24 24"><path d="M12 2v13m-5-5 5 5 5-5M4 15v5h16v-5"/></svg>
                <span data-en="Save PNG" data-ko="PNG 저장"></span></button>
          </header>
          <div id="notice" role="alert" hidden><span></span><button data-en="Dismiss" data-ko="닫기"></button></div>
          <main hidden>
            <section id="workspace">
              <div id="toolbar">
                <div id="revisions">
                  <label class="a">A <select id="from" aria-label="A"></select></label>
                  <label class="b">B <select id="to" aria-label="B"></select></label>
                </div>
                <div id="modes">
                  <button value="split" data-en="Side by side" data-ko="나란히"></button>
                  <button value="overlay" data-en="Overlay" data-ko="겹쳐 보기"></button>
                  <button value="a">A</button><button value="b">B</button>
                </div>
                <button id="reset"><svg viewBox="0 0 24 24"><path d="M9 4H4v5m0 6v5h5m6 0h5v-5m0-6V4h-5"/></svg>
                  <span data-en="Fit" data-ko="맞춤"></span></button>
              </div>
              <div id="stage">
                <canvas id="mantis_canvas" tabindex="0" aria-describedby="controls"></canvas>
                <div id="separator"></div>
                <span class="a" id="tag-a"></span><span class="b" id="tag-b"></span>
                <p id="status" role="status" hidden></p>
              </div>
              <div id="guidance">
                <span id="controls" data-en="Drag to orbit · Scroll or pinch to zoom" data-ko="드래그로 회전 · 휠이나 두 손가락으로 확대"></span>
                <span id="scale"></span>
              </div>
            </section>
            <aside>
              <div id="identity">
                <h2 id="title"></h2>
                <p id="origin"></p>
                <div id="verified"><svg viewBox="0 0 24 24"><path d="M12 2l8 3v6c0 5-4 9-8 11-4-2-8-6-8-11V5zM8 12l3 3 5-6"/></svg>
                  <span data-en="Signatures verified" data-ko="서명 검증 완료"></span></div>
                <a id="download" href="#" data-en="Download sample .mantis" data-ko="예제 .mantis 다운로드"></a>
              </div>
              <section id="changes">
                <h3 data-en="Captured values" data-ko="기록된 변수"></h3>
                <table id="variables"></table>
              </section>
              <section>
                <h3 data-en="Preview geometry" data-ko="미리보기 형상"></h3>
                <table id="metrics"></table>
              </section>
              <section>
                <h3 data-en="History" data-ko="변경 이력"></h3>
                <p data-en="Keys verify the signed data. Names are supplied by the signer." data-ko="키로 데이터의 서명을 확인했습니다. 표시 이름은 서명자가 입력한 정보입니다."></p>
                <div id="history"></div>
              </section>
            </aside>
          </main>
          <footer>
            <button id="drop-zone" data-en="Drop .mantis here · No upload" data-ko=".mantis 파일 놓기 · 업로드 없이 검토"></button>
            <nav><span data-en="Samples" data-ko="예제"></span>
              <a href="#review/facade" data-en="Facade" data-ko="파사드"></a>
              <a href="#review/lamp" data-en="Lamp" data-ko="조명"></a>
            </nav>
            <nav>
              <a href="https://github.com/tomeido/mantis-cad/releases/tag/rhino-v0.1.0-beta.1" rel="noopener noreferrer" target="_blank" data-en="Get Rhino plug-in" data-ko="Rhino 플러그인 설치"></a>
              <a id="editor" rel="noopener noreferrer" target="_blank" data-en="Open MantisCAD" data-ko="MantisCAD 열기"></a>
            </nav>
          </footer>
          <div id="drop" data-en="Drop one .mantis file" data-ko=".mantis 파일 하나를 놓으세요" hidden></div>`;
        $("editor").href = location.protocol === "file:" ? "#editor" : location.href.split("#")[0];
        const main = document.querySelector("main");
        $("notice").querySelector("button").onclick = () => $("notice").hidden = true;
        function notice(message) {
            $("notice").firstElementChild.textContent = message;
            $("notice").hidden = false;
        }

        function translate() {
            document.documentElement.lang = korean ? "ko" : "en";
            document.title = t("Design review", "설계 리뷰") + " · MantisCAD";
            $("language").textContent = t("한국어", "English");
            document.querySelectorAll("[data-en]").forEach(el => el.textContent = t(el.dataset.en, el.dataset.ko));
            $("mantis_canvas").setAttribute("aria-label", t("3D comparison. Use arrows to orbit and plus or minus to zoom.",
                "3D 비교. 화살표 키로 회전하고 더하기 또는 빼기 키로 확대하거나 축소하세요."));
            if (current) describe();
        }
        $("language").onclick = () => { korean = !korean; translate(); };
        translate();

        function rows(table, caption, values) {
            table.setAttribute("aria-label", caption);
            table.replaceChildren();
            const head = table.createTHead().insertRow();
            for (const label of [caption, "A", "B"]) node("th", label, head).scope = "col";
            const body = table.createTBody();
            for (const [key, a, b] of values) {
                const row = body.insertRow();
                node("th", key, row).scope = "row";
                for (const n of [a, b]) {
                    const label = number(n);
                    const cell = node("td", label.length > 8 ? n.toExponential(2) : label, row);
                    if (n != null) {
                        cell.title = String(n);
                        cell.setAttribute("aria-label", String(n));
                    }
                }
                if (a !== b) row.className = "changed";
            }
        }

        function describe() {
            const {sample, fileName, view} = current;
            const {before, after, revisions} = view;
            $("title").textContent = sample ? sampleName(sample) : fileName;
            $("download").hidden = !sample;
            $("origin").textContent = [
                sample ? t("Sample", "예제") : t("Local file", "로컬 파일"),
                after.source === "rhino" ? "Rhino" : "Grasshopper",
                t("Read only", "읽기 전용"),
            ].join(" · ");
            for (const [select, value] of [[$("from"), before], [$("to"), after]]) {
                select.replaceChildren();
                for (const r of revisions) {
                    const option = new Option("#" + r.index, r.index, false, r.index === value.index);
                    option.title = r.message;
                    select.add(option);
                }
                select.disabled = revisions.length < 2;
            }
            $("tag-a").textContent = "A   #" + before.index;
            $("tag-b").textContent = "B   #" + after.index;
            const keys = Array.from(new Set([...Object.keys(before.variables), ...Object.keys(after.variables)]));
            current.vars = keys.map(k => [k, Object.hasOwn(before.variables, k) ? before.variables[k] : null,
                Object.hasOwn(after.variables, k) ? after.variables[k] : null]);
            $("changes").hidden = !keys.length;
            rows($("variables"), t("Parameter", "변수"), current.vars);
            const a = before.summary, b = after.summary;
            const metrics = [[t("Objects", "객체 수"), a.object_count, b.object_count]];
            for (const [key, count, name] of [["curve_length", "curve_count", t("Length (mm)", "곡선 길이 (mm)")],
                ["mesh_surface_area", "mesh_count", t("Mesh area (mm²)", "메시 면적 (mm²)")]]) {
                if (a[count] || b[count]) metrics.push([name, a[key], b[key]]);
            }
            const span = (s, i) => s.bounds ? s.bounds.max[i] - s.bounds.min[i] : null;
            ["X", "Y", "Z"].forEach((axis, i) => metrics.push([axis + " (mm)", span(a, i), span(b, i)]));
            rows($("metrics"), t("Measurement", "측정값"), metrics);
            current.metrics = metrics;
            $("history").replaceChildren();
            for (const r of [...revisions].reverse()) {
                const entry = node("details", "", $("history"));
                const summary = node("summary", "", entry);
                node("strong", "#" + r.index + "  " + r.message, summary);
                node("span", r.author + " · " + short(r.public_key), summary);
                const date = new Date(r.timestamp_ms);
                node("p", date.toLocaleString(korean ? "ko-KR" : "en-US"), entry);
                node("p", t("Signing key", "서명 공개키"), entry);
                node("code", r.public_key, entry);
                node("p", t("Revision hash", "리비전 해시"), entry);
                node("code", r.hash, entry);
            }
            chooseMode(mode);
        }

        function chooseMode(value) {
            mode = value;
            $("stage").dataset.mode = mode;
            for (const btn of $("modes").children) btn.setAttribute("aria-pressed", String(mode === btn.value));
            viewer?.draw(mode);
        }
        for (const btn of $("modes").children) btn.onclick = () => chooseMode(btn.value);
        $("reset").onclick = () => viewer?.reset();
        $("drop-zone").onclick = $("open").onclick = () => $("local").click();
        $("local").onchange = event => {
            const file = event.target.files[0];
            if (file) load({file});
            event.target.value = "";
        };
        const drag = e => {
            if (!e.dataTransfer.types.includes("Files")) return;
            e.preventDefault();
            $("drop").hidden = false;
        };
        addEventListener("dragenter", drag);
        addEventListener("dragover", drag);
        addEventListener("dragleave", e => { if (!e.relatedTarget) $("drop").hidden = true; });
        addEventListener("drop", e => {
            e.preventDefault();
            $("drop").hidden = true;
            if (e.dataTransfer.files.length === 1) load({file: e.dataTransfer.files[0]});
            else notice($("drop").textContent);
        });
        for (const select of [$("from"), $("to")]) select.onchange = () => {
            const from = +$("from").value, to = +$("to").value;
            load({...current, from, to});
        };

        async function load({sample, file, bytes, fileName, from, to}) {
            const request = ++loading;
            $("notice").hidden = true;
            $("status").textContent = t("Checking signatures…", "서명 확인 중…");
            $("status").hidden = false;
            $("export").disabled = true;
            try {
                if (file && (!file.name.toLowerCase().endsWith(".mantis") || file.size > 32 * 1024 * 1024))
                    throw new Error(t("Choose a .mantis file up to 32 MiB.", "32 MiB 이하의 .mantis 파일을 선택하세요."));
                if (!bytes) bytes = file ? new Uint8Array(await file.arrayBuffer()) : api.review_sample(sample);
                if (request !== loading) return;
                const view = JSON.parse(api.review_compare(bytes, from, to));
                if (!viewer) viewer = preview($("mantis_canvas"), $("scale"));
                main.hidden = false;
                viewer.load(view);
                current = {sample, fileName: file?.name || fileName, bytes, view};
                if (file) history.replaceState(null, "", "#review");
                describe();
            } catch (error) {
                if (request !== loading) return;
                if (current) describe();
                notice(t("Could not open this review. ", "리뷰를 열 수 없습니다. ") + String(error).slice(0, 300) +
                    (current ? t(" The previous review is still shown.", " 이전 리뷰를 계속 표시합니다.") : ""));
            } finally {
                if (request === loading) {
                    $("status").hidden = true;
                    $("export").disabled = !current;
                }
            }
        }
        function route() {
            if (!requested()) return location.reload();
            const sample = location.hash === "#review" ? "lamp" : location.hash.slice("#review/".length);
            if (location.hash !== "#review" && !["#review/lamp", "#review/facade"].includes(location.hash)) {
                notice(t("Unknown sample. Choose Facade or Lamp.", "알 수 없는 예제입니다. 파사드나 조명을 선택하세요."));
                return;
            }
            load({sample});
        }
        addEventListener("hashchange", route);
        route();

        function download(blob, name) {
            const link = document.createElement("a");
            link.href = URL.createObjectURL(blob);
            link.download = name;
            link.click();
            setTimeout(() => URL.revokeObjectURL(link.href), 60000);
        }
        $("download").onclick = e => {
            e.preventDefault();
            if (current?.sample) download(new Blob([current.bytes]), current.sample + ".mantis");
        };
        $("export").onclick = () => {
            const {view, vars, metrics} = current;
            const png = document.createElement("canvas");
            png.width = 1600;
            png.height = 1000;
            const ctx = png.getContext("2d");
            function label(text, x, y, size, width, color = "#f1f5f7") {
                ctx.fillStyle = color;
                ctx.font = "500 " + size + "px system-ui, 'Nanum Gothic', sans-serif";
                let str = String(text).slice(0, 120);
                if (ctx.measureText(str).width > width) {
                    while (str && ctx.measureText(str + "…").width > width) str = str.slice(0, -1);
                    str += "…";
                }
                ctx.fillText(str, x, y);
            }
            ctx.fillStyle = "#1c1f24";
            ctx.fillRect(0, 0, png.width, png.height);
            viewer.copyPair(ctx);
            label($("title").textContent, 54, 61, 34, 1100);
            label("MantisCAD Review", 1270, 61, 30, 300, "#69dbb2");
            for (const [i, v] of [view.before, view.after].entries()) {
                const r = view.revisions.find(item => item.index === v.index);
                const x = i * 800 + 54;
                label((i ? "B" : "A") + "  #" + v.index + "    " + r.message, x, 126, 25, 700,
                    i ? "#69dbb2" : "#ffc58d");
                label(r.author + "  ·  " + short(r.public_key), x, 763, 21, 700, "#bcc8d2");
                const changes = [...vars, ...metrics].filter(row => row[1] !== row[2]);
                (changes.length ? changes : metrics).slice(0, 3).forEach(([key, a, b], line) =>
                    label(key + "    " + number(i ? b : a), x, 818 + 45 * line, 25, 700));
                label(short(r.hash), x, 963, 21, 700, "#bcc8d2");
            }
            png.toBlob(blob => {
                if (blob) download(blob, "MantisCAD-" + view.before.index + "-" + view.after.index + ".png");
                else notice(t("PNG export failed.", "PNG 저장에 실패했습니다."));
            });
        };
    }

    // One orthographic camera, including a single centre and scale calculated
    // from the union. A changed model must not appear to shrink to fit its pane.
    function preview(canvas, scale) {
        const gl = canvas.getContext("webgl2", {alpha: false, antialias: true});
        if (!gl) throw new Error("WebGL 2 is required to display the 3D review.");
        const program = gl.createProgram();
        function shader(type, source) {
            const s = gl.createShader(type);
            gl.shaderSource(s, "#version 300 es\n" + source);
            gl.compileShader(s);
            if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s));
            gl.attachShader(program, s);
            gl.deleteShader(s);
        }
        shader(gl.VERTEX_SHADER, `
            layout(location=0) in vec3 position;
            uniform mat3 camera;
            uniform vec3 scale;
            uniform float size;
            out vec3 surface;
            void main(){
                surface = camera * position;
                gl_Position = vec4(surface * scale, 1.);
                gl_PointSize = size;
            }`);
        shader(gl.FRAGMENT_SHADER, `
            precision highp float;
            in vec3 surface;
            uniform vec4 tint;
            uniform bool mesh;
            out vec4 color;
            void main(){
                color = tint;
                if (mesh) {
                    vec3 n = normalize(cross(dFdx(surface),dFdy(surface)));
                    float light = dot(n,normalize(vec3(-0.45,0.76,0.62)));
                    color.rgb *= 0.42 + 0.61*max(0.,light) + 0.12*max(0.,-light);
                }
            }`);
        gl.linkProgram(program);
        if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
        gl.useProgram(program);
        const loc = name => gl.getUniformLocation(program, name);
        const camera = loc("camera"), zoom = loc("scale"), tint = loc("tint"),
            pointSize = loc("size"), mesh = loc("mesh");
        gl.enableVertexAttribArray(0);
        gl.clearColor(28/255, 31/255, 36/255, 1);
        gl.enable(gl.DEPTH_TEST);
        gl.depthFunc(gl.LEQUAL);
        gl.enable(gl.BLEND);
        gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);

        let a, b, grid, step, center, extent, radius, yaw, pitch, factor, mode = "split";
        let buffers = [];
        function buffer(target, data) {
            const handle = gl.createBuffer();
            buffers.push(handle);
            gl.bindBuffer(target, handle);
            gl.bufferData(target, data, gl.STATIC_DRAW);
            return handle;
        }
        function upload(objects) {
            const vertices = [], indices = [[], [], []];
            for (const obj of objects) {
                const offset = vertices.length / 3;
                for (const p of obj.points)
                    vertices.push(p[0] - center[0], p[1] - center[1], p[2] - center[2]);
                if (obj.kind === "mesh") {
                    for (const [i,j,k] of obj.triangles) indices[0].push(offset+i, offset+j, offset+k);
                } else if (obj.kind === "polyline") {
                    for (let i = 1; i < obj.points.length; i++) indices[1].push(offset+i-1, offset+i);
                    if (obj.closed) indices[1].push(offset + obj.points.length - 1, offset);
                } else indices[2].push(offset);
            }
            const vbo = buffer(gl.ARRAY_BUFFER, new Float32Array(vertices));
            const parts = indices.map(data => [data.length, buffer(gl.ELEMENT_ARRAY_BUFFER, new Uint32Array(data))]);
            return (rgb, alpha = 1) => {
                gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
                gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
                gl.uniform4f(tint, ...rgb, alpha);
                for (const [i,[count,ibo]] of parts.entries()) {
                    if (!count) continue;
                    gl.uniform1i(mesh, i === 0 ? 1 : 0);
                    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, ibo);
                    if (!i && alpha < 1) {
                        // Reject hidden faces before blending the two surfaces.
                        gl.colorMask(false, false, false, false);
                        gl.drawElements(gl.TRIANGLES, count, gl.UNSIGNED_INT, 0);
                        gl.colorMask(true, true, true, true);
                    }
                    gl.drawElements([gl.TRIANGLES, gl.LINES, gl.POINTS][i], count, gl.UNSIGNED_INT, 0);
                }
            };
        }

        function load(view) {
            const bounds = [view.before.summary.bounds, view.after.summary.bounds].filter(Boolean);
            const dims = [0, 1, 2];
            const lo = dims.map(i => bounds.length ? Math.min(...bounds.map(v => v.min[i])) : 0);
            const hi = dims.map(i => bounds.length ? Math.max(...bounds.map(v => v.max[i])) : 1);
            center = dims.map(i => (lo[i] + hi[i]) * 0.5);
            extent = dims.map(i => hi[i] - lo[i]);
            radius = Math.hypot(...extent) || 1;
            step = 10 ** Math.floor(Math.log10(radius / 8));
            if (radius / step > 32) step *= 5;
            else if (radius / step > 16) step *= 2;
            scale.textContent = step.toLocaleString(undefined, {maximumSignificantDigits: 4}) + " mm / div";
            buffers.forEach(buf => gl.deleteBuffer(buf));
            buffers = [];
            a = upload(view.before.objects);
            b = upload(view.after.objects);
            const flat = extent.findIndex(v => v === 0);
            const axes = [0,1,2].filter(i => i !== (flat === -1 ? 2 : flat));
            const lines = [];
            for (const axis of axes) {
                for (let i = -20; i <= 20; i++) {
                    const points = [-20, 20].map(j => {
                        const p = [...center];
                        p[flat === -1 ? 2 : flat] = lo[flat === -1 ? 2 : flat];
                        p[axis] += i * step;
                        p[axes.find(n => n !== axis)] += j * step;
                        return p;
                    });
                    lines.push({kind:"polyline", points});
                }
            }
            grid = upload(lines);
            reset();
        }
        function reset() {
            if (!a) return;
            yaw = extent[0] === 0 ? Math.PI / 2 : (extent[1] === 0 || extent[2] === 0 ? 0 : 0.45);
            pitch = extent[2] === 0 ? Math.PI / 2 : (extent[1] === 0 || extent[0] === 0 ? 0 : 0.26);
            factor = 1;
            draw();
        }
        function paint(w, h, layout, zoomFactor) {
            const width = layout === "split" ? Math.floor(w / 2) : w;
            const c = Math.cos(yaw), s = Math.sin(yaw), p = Math.sin(pitch), q = Math.cos(pitch);
            const right = [c, s, 0], up = [-s*p, c*p, q];
            const span = v => v.reduce((sum, value, i) => sum + Math.abs(value) * extent[i], 0);
            const unit = 1.56 * zoomFactor * Math.min(width / (span(right) || radius), h / (span(up) || radius));
            gl.uniformMatrix3fv(camera, false, [c,-s*p,-s*q, s,c*p,c*q, 0,q,-p]);
            gl.uniform3f(zoom, unit / width, unit / h, 1 / radius);
            gl.uniform1f(pointSize, 6 * (devicePixelRatio || 1));
            gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
            const amber = [1, 0.77, 0.55], mint = [0.41, 0.86, 0.70];
            const base = x => {
                gl.viewport(x, 0, width, h);
                grid([0.195,0.215,0.25]);
                gl.clear(gl.DEPTH_BUFFER_BIT);
            };
            base(0);
            if (layout !== "b") a(amber);
            if (layout === "split") base(width);
            if (layout === "overlay") gl.clear(gl.DEPTH_BUFFER_BIT);
            if (layout !== "a") b(mint, layout === "overlay" ? 0.65 : 1);
        }
        function draw(next = mode) {
            mode = next;
            if (!a) return;
            const dpr = Math.min(devicePixelRatio || 1, 2);
            const w = Math.max(2, Math.round(canvas.clientWidth * dpr));
            const h = Math.max(1, Math.round(canvas.clientHeight * dpr));
            if (canvas.width !== w || canvas.height !== h) {
                canvas.width = w;
                canvas.height = h;
            }
            paint(w, h, mode, factor);
        }
        function copyPair(ctx) {
            // Always frame both captures at one scale, even when the interactive
            // view is zoomed in to inspect a detail or showing only one side.
            canvas.width = 1600;
            canvas.height = 580;
            paint(1600, 580, "split", 1);
            ctx.drawImage(canvas, 0, 145);
            draw();
        }
        new ResizeObserver(() => draw()).observe(canvas);
        function change(dx, dy, magnify) {
            yaw -= dx;
            pitch = Math.max(-Math.PI / 2, Math.min(Math.PI / 2, pitch + dy));
            factor = Math.min(20, Math.max(0.2, factor * magnify));
            draw();
        }
        const fingers = new Map();
        const distance = () => {
            const [u,v] = fingers.values();
            return Math.hypot(u.clientX - v.clientX, u.clientY - v.clientY) || 1;
        };
        canvas.onpointerdown = e => {
            canvas.setPointerCapture(e.pointerId);
            fingers.set(e.pointerId, e);
        };
        canvas.onlostpointercapture = e => fingers.delete(e.pointerId);
        canvas.onpointermove = e => {
            if (!fingers.has(e.pointerId)) return;
            const last = fingers.get(e.pointerId);
            const size = fingers.size === 2 && distance();
            fingers.set(e.pointerId, e);
            if (size) change(0, 0, distance() / size);
            else change((e.clientX - last.clientX) * 0.008, (e.clientY - last.clientY) * 0.008, 1);
        };
        canvas.addEventListener("wheel", e => {
            e.preventDefault();
            change(0, 0, Math.exp(-e.deltaY * 0.0015));
        }, {passive: false});
        canvas.onkeydown = e => {
            const moves = {ArrowLeft: [-0.1,0,1], ArrowRight: [0.1,0,1],
                ArrowUp: [0,0.1,1], ArrowDown: [0,-0.1,1], "+": [0,0,1.1], "-": [0,0,0.9]};
            if (Object.hasOwn(moves, e.key)) { e.preventDefault(); change(...moves[e.key]); }
            else if (e.key.toLowerCase() === "f") reset();
        };
        return {load, reset, draw, copyPair};
    }
})();
