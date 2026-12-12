#!/usr/bin/env python3
"""Record the two bundled designs through the served MantisCAD Review UI.

Install playwright and imageio-ffmpeg, then run playwright install chromium.
Pass the root URL of a local web build and a directory for the PNGs and H.264 clips.
"""

import argparse
import math
import os
import subprocess
from pathlib import Path
from urllib.parse import urldefrag

from imageio_ffmpeg import get_ffmpeg_exe
from playwright.sync_api import sync_playwright


def open_sample(browser, base, sample, locale, mobile=False):
    size = (390, 844) if mobile else (1440, 900)
    page = browser.new_page(
        viewport={"width": size[0], "height": size[1]},
        locale=locale,
        is_mobile=mobile,
        has_touch=mobile,
        timezone_id="UTC",
    )
    page.goto(base + "#review/" + sample)
    page.wait_for_selector("#verified", timeout=60000)
    page.evaluate("document.fonts.ready")
    if page.locator("#notice").is_visible() or page.locator("#history details").count() != 2:
        raise RuntimeError("Missing signed sample or unexpected review state")
    return page


def mode(page, name):
    page.locator(f'#modes button[value="{name}"]').click()
    page.mouse.move(1, 1)
    page.wait_for_timeout(180)


def stills(page, output, stem):
    page.screenshot(path=output / (stem + ".png"))
    with page.expect_download() as download:
        page.locator("#export").click()
    download.value.save_as(output / ("card-" + stem + ".png"))


def record(page, path, story):
    # Encode actual screenshots at a fixed cadence so slow software-rendered
    # frames never stretch the timing or introduce dropped-frame jumps.
    fps = 12
    command = [
        get_ffmpeg_exe(), "-loglevel", "error", "-y",
        "-framerate", str(fps), "-f", "image2pipe", "-vcodec", "png", "-i", "-",
        "-an", "-threads", "2", "-c:v", "libx264", "-crf", "16", "-preset", "veryfast",
        "-r", "24", "-pix_fmt", "yuv420p", "-movflags", "+faststart", str(path),
    ]
    with subprocess.Popen(command, stdin=subprocess.PIPE) as proc:
        def hold(seconds):
            image = page.screenshot()
            for _ in range(round(seconds * fps)):
                proc.stdin.write(image)

        def move(seconds, action):
            frames = seconds * fps
            for step in range(1, frames + 1):
                action((1 - math.cos(math.pi * step / frames)) / 2)
                hold(1 / fps)

        hold(2)
        if story == "lamp":
            box = page.locator("#mantis_canvas").bounding_box()
            x, y = box["x"] + box["width"] / 2, box["y"] + box["height"] / 2
            page.mouse.move(x, y)
            page.mouse.down()
            move(5, lambda t: page.mouse.move(x + 220 * t, y + 56 * math.sin(math.pi * t)))
            page.mouse.up()
            mode(page, "overlay")
            hold(3)
            mode(page, "b")
            hold(2)
            mode(page, "split")
            hold(3)
        elif story == "facade":
            for view, seconds in [("a", 2), ("b", 2), ("overlay", 4), ("split", 2)]:
                mode(page, view)
                hold(seconds)
            page.locator("#history summary").first.click()
            page.locator("aside").evaluate("el => el.scrollTop = el.scrollHeight")
            hold(3)
        elif story == "mobile":
            mode(page, "overlay")
            hold(2)
            mode(page, "split")
            height = page.evaluate("document.documentElement.scrollHeight - innerHeight")
            move(2, lambda t: page.evaluate("y => scrollTo(0,y)", height * t))
            hold(2)
            page.locator("#history summary").first.click()
            hold(2)
            height = page.evaluate("scrollY")
            move(2, lambda t: page.evaluate("y => scrollTo(0,y)", height * (1 - t)))
            hold(3)
        proc.stdin.close()
        if proc.wait() != 0:
            raise RuntimeError(f"ffmpeg failed while creating {path.name}")
    print(path, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url")
    parser.add_argument("output", type=Path)
    parser.add_argument("--stills-only", action="store_true")
    options = parser.parse_args()
    base = urldefrag(options.url).url
    output = options.output
    output.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(
            executable_path=os.getenv("CHROME_PATH"),
            args=["--enable-unsafe-swiftshader", "--use-gl=angle", "--use-angle=swiftshader-webgl"],
        )
        pages = {}
        for sample, lang in [("lamp", "en"), ("lamp", "ko"), ("facade", "en")]:
            page = open_sample(browser, base, sample, lang)
            stills(page, output, sample + "-" + lang)
            if lang == "ko":
                page.close()
                continue
            pages[sample] = page
            if sample == "lamp":
                mode(page, "overlay")
                page.screenshot(path=output / "lamp-overlay-en.png")
                mode(page, "split")
        mobile = open_sample(browser, base, "lamp", "ko", mobile=True)
        mobile.screenshot(path=output / "mobile-ko.png")
        print(f"Wrote screenshots and comparison PNGs to {output}", flush=True)
        if not options.stills_only:
            record(pages["lamp"], output / "lamp-turn.mp4", "lamp")
            record(pages["facade"], output / "facade-overlay.mp4", "facade")
            record(mobile, output / "mobile-review.mp4", "mobile")
        browser.close()


if __name__ == "__main__":
    main()
