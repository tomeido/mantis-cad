#!/usr/bin/env python3
"""Compose bilingual preview films and subtitles from the real browser captures in clips.py."""

from base64 import b64encode
from html import escape
from pathlib import Path
from tempfile import TemporaryDirectory
import argparse
import os
import subprocess
import zipfile

from imageio_ffmpeg import get_ffmpeg_exe
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[3]
FFMPEG = get_ffmpeg_exe()

# Each scene is an equal-length chapter. Timings in the exported subtitle files
# also allow launch partners to replace the captions with a local translation.
TRAILER = [
    ("Rhino + Grasshopper", "240 or 320 mm?", "Which pendant would you hang over your table?",
     "식탁 위에 어떤 높이의 조명을 걸고 싶으세요?", "lamp-turn.mp4", 0),
    ("Rhino", "+80 mm", "Overlay both versions. The base stays put as the shade grows taller.",
     "두 안을 겹쳐 보세요. 밑면은 그대로 두고 갓만 높였습니다.", "lamp-turn.mp4", 6),
    ("Grasshopper", "6 or 9 bays?", "Change the spacing. Keep the facade 18 metres wide.",
     "폭은 18 m 그대로, 파사드의 간격만 바꿔 보세요.", "facade-overlay.mp4", 4),
    ("Browser review", "One .mantis file", "Send both options. Your reviewer can compare them on a phone.",
     "두 안을 파일 하나로 보내세요. 휴대폰에서도 비교할 수 있어요.", "mobile-review.mp4", 0),
    ("Windows · Rhino 8.21+", "Try the lamp", "Run MantisCADReview in Rhino. Pick Lamp and choose Fit in view.",
     "Rhino에서 MantisCADReview를 실행하고 조명과 화면 맞춤을 차례로 선택하세요.", "lamp-turn.mp4", 1),
]
GUIDE = [
    ("Before you start", "Review a design", "Use Rhino 8.21 or later in the 8 series on Windows x64 with .NET 8.",
     "Windows x64에서 Rhino 8.21 이상(Rhino 8 계열)과 .NET 8을 준비하세요.", "lamp-turn.mp4", 0),
    ("Installation", "Check the file", "Download the .yak and SHA256SUMS together. Close Rhino and Grasshopper.",
     "같은 버전의 .yak과 SHA256SUMS를 받고 Rhino와 Grasshopper를 종료하세요.", "INSTALL.md", 0),
    ("Installation", "Install with Yak", "In your downloads folder run the PowerShell block in INSTALL.md. It checks the file before installing.",
     "다운로드 폴더에서 INSTALL.md의 PowerShell 명령을 실행하세요. 파일을 검증한 뒤 설치합니다.", "Yak.exe", 0),
    ("Rhino · command", "MantisCADReview", "Restart Rhino and run this command. Select Lamp, then Fit in view. Try the overlay.",
     "Rhino를 다시 열고 위 명령을 실행하세요. 조명, 화면 맞춤, 겹치기를 차례로 선택합니다.", "lamp-turn.mp4", 3),
    ("Rhino · first capture", "Save selection…", "Open lamp.3dm and select all 24 meshes. Create a signing key or restore your own.",
     "lamp.3dm을 열고 메시 24개를 모두 선택하세요. 서명 키를 만들거나 기존 키를 복원하세요.", "lamp.3dm", 0),
    ("Rhino · revision A", "New review", "Set Height (mm) to 240. Add a note. Choose Sign and save in your own folder.",
     "Height (mm)에 240을 입력하세요. 설명을 적고 개인 폴더에 서명해 저장하세요.", "my-lamp.mantis", 0),
    ("Rhino · revision B", "Add revision", "Open lamp-320.3dm and reopen your review. Select all meshes, record 320 and compare.",
     "lamp-320.3dm과 내 검토 파일을 여세요. 메시 전체를 선택하고 320을 기록한 뒤 비교하세요.", "lamp-turn.mp4", 5),
    ("Grasshopper · facade.gh", "MantisCAD Capture", "Start in millimetres. Connect both line sets to G, the name Bays to N and its slider to V.",
     "mm 문서에서 시작하세요. 두 선 묶음은 G, 변수명 Bays는 N, 슬라이더는 V에 연결하세요.", "G   N   V", 0),
    ("Grasshopper · capture", "6 → 9 bays", "Right-click Capture at 6 to save a new file. At 9, add a revision. Moving the slider alone never saves.",
     "6칸에서 우클릭으로 새 파일을 저장하세요. 9칸에서 리비전을 추가하세요. 저장은 수동입니다.", "facade-overlay.mp4", 0),
    ("Sharing · export", "Export copy…", "Review all history before sharing. Attach the .mantis file. Keep your .mantis-key backup private.",
     "이전 이력까지 확인한 뒤 .mantis만 첨부하세요. .mantis-key 백업은 본인만 보관하세요.", "my-lamp.mantis", 1),
    ("Browser · local file", "Drop the file", "Check the two revisions in the browser. Confirm the public key with the author before trusting the name.",
     "브라우저에 파일을 놓고 두 안을 확인하세요. 작성자의 공개 키는 본인에게 따로 확인하세요.", "mobile-review.mp4", 2),
    ("Browser · share", "Save PNG", "Save a comparison image. Open tower.mantis in the main MantisCAD editor to try 12 and 18 floors.",
     "비교 이미지를 저장하세요. MantisCAD 편집기에서 tower.mantis를 열고 12층을 18층으로 바꿔 보세요.", "card-lamp-ko.png", 0),
]


def data(file):
    return b64encode(file.read_bytes()).decode("ascii")


def encode(*args):
    subprocess.run([FFMPEG, "-v", "error", "-y", *args], check=True)


def timestamp(second):
    return f"00:{second // 60:02}:{second % 60:02},000"


def compose(page, output, tmp, name, scenes, seconds):
    font = data(ROOT / "crates/mantis-app/assets/NanumGothic-Regular.ttf")
    mobile = "mobile-review.mp4"
    subtitles = [[], []]
    parts = []
    for i, (topic, title, en, ko, source, seek) in enumerate(scenes):
        video = source.endswith(".mp4")
        # Typeset instruction pages for steps that require the Windows host.
        # Only genuine browser captures occupy the video inset.
        label = "WEB REVIEW" if video else "SETUP GUIDE"
        panel = '' if video else f'<div class="panel"><b>{escape(source)}</b></div>'
        if source.endswith(".png"):
            label = "EXPORTED PNG"
            panel = f'<img style="position:absolute;left:636px;top:210px;width:768px" src="data:image/png;base64,{data(output / source)}">'
        html = f"""<!doctype html><meta charset=utf-8><style>
        @font-face{{font-family:Nanum;src:url(data:font/ttf;base64,{font})}}
        body{{margin:0;background:#122323;color:#fcfffe;font:28px system-ui,Nanum}}
        header,footer{{position:absolute;left:64px;right:64px;display:flex;align-items:center;justify-content:space-between}}
        header{{top:47px;font-weight:700}} footer{{bottom:42px;font:20px monospace;color:#b8cac7}}
        small{{font:19px monospace;color:#b8cac7;letter-spacing:2px}}
        main{{position:absolute;left:64px;top:158px;width:552px;height:584px;display:flex;flex-direction:column;justify-content:center}}
        h1{{font-size:{min(61, int(766/len(title)))}px;letter-spacing:-1.9px;margin:19px 0 20px;line-height:1.1}}
        strong{{font:600 23px system-ui;color:#72dfb9}}
        p{{margin:12px 0;line-height:1.42;font-size:27px}}
        [lang=ko]{{font:24px/1.55 Nanum;word-break:keep-all;color:#b7d6cf}}
        .panel{{position:absolute;left:664px;top:212px;width:712px;height:476px;display:grid;place-items:center;
          background:#193433;font:44px monospace;color:#f6c695;border:1px solid #42665c}}
        hr{{border:0;position:absolute;bottom:0;left:0;width:{(i+1)*100/len(scenes)}%;margin:0;height:7px;background:#72dfb9}}
        </style><header>MantisCAD Review<small>{label} &nbsp; / &nbsp; {i+1:02} OF {len(scenes):02}</small></header>
        <main><strong>{escape(topic)}</strong><h1>{escape(title)}</h1><p>{escape(en)}</p><p lang=ko>{escape(ko)}</p></main>
        {panel}<footer><span>Rhino 8 &nbsp; + &nbsp; Grasshopper</span><span>github.com/tomeido/mantis-cad</span></footer><hr>"""
        page.set_content(html)
        page.evaluate("document.fonts.ready")
        assert page.evaluate("document.querySelector('main').scrollHeight <= 584 && document.querySelector('h1').scrollWidth <= 552")
        still = tmp / f"{i}.png"
        page.screenshot(path=still)
        part = tmp / f"{i}.mp4"
        # All cuts use identical containers, frame rates and dimensions.
        args = ["-loop", "1", "-framerate", "24", "-i", str(still)]
        if video:
            scale = "scale=-2:676" if source == mobile else "scale=768:480"
            args += ["-ss", str(seek), "-i", str(output / source),
                     "-filter_complex", f"[1:v]{scale}[clip];[0:v][clip]overlay=1020-w/2:450-h/2"]
        encode(*args, "-t", str(seconds), "-an", "-threads", "2", "-pix_fmt", "yuv420p",
               "-c:v", "libx264", "-crf", "17", "-preset", "veryfast", str(part))
        parts.append(f"file '{part.name}'\n")
        for track, text in zip(subtitles, (en, ko)):
            track.append(f"{i+1}\n{timestamp(i*seconds)} --> {timestamp((i+1)*seconds)}\n{text}\n\n")
    listing = tmp / "parts.txt"
    listing.write_text("".join(parts), encoding="utf-8")
    args = ["-f", "concat", "-i", str(listing)]
    for lang, track in zip(("en", "ko"), subtitles):
        filename = output / f"{name}.{lang}.srt"
        filename.write_text("".join(track), encoding="utf-8")
        args += ["-i", str(filename)]
    encode(*args, "-map", "0:v", "-map", "1:s", "-map", "2:s", "-c:v", "copy", "-c:s", "mov_text",
           "-metadata:s:s:0", "language=eng", "-metadata:s:s:1", "language=kor",
           "-disposition:s:0", "0", "-movflags", "+faststart", str(output / f"{name}.mp4"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("captures", type=Path)
    parser.add_argument("--archive", type=Path, help="Write a press ZIP with captions and launch drafts")
    args = parser.parse_args()
    with TemporaryDirectory() as directory, sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=os.getenv("CHROME_PATH"))
        page = browser.new_page(viewport={"width": 1440, "height": 900})
        compose(page, args.captures, Path(directory), "MantisCAD-Review-30s", TRAILER, 6)
        compose(page, args.captures, Path(directory), "MantisCAD-Review-guide", GUIDE, 10)
        browser.close()
    if args.archive:
        args.archive.parent.mkdir(parents=True, exist_ok=True)
        with zipfile.ZipFile(args.archive, "w", compression=zipfile.ZIP_DEFLATED) as kit:
            kit.write(ROOT / "docs/review/launch.md", "launch.md")
            for path in sorted(args.captures.iterdir()):
                if path.suffix in {".png", ".mp4", ".srt"} and path.is_file():
                    kit.write(path, path.name)


if __name__ == "__main__":
    main()
