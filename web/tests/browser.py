#!/usr/bin/env python3
"""Runs the built web app (web/dist) in a real browser: every kind of stack and time lapse with the sample
photos, compared with the desktop engine's results.

    scripts/test_web.sh [--shots DIR]

Needs Playwright, numpy and Pillow, and ffprobe for the videos.
"""
import argparse
import functools
import http.server
import io
import json
import subprocess
import tempfile
import threading
import time
from pathlib import Path

import numpy as np
from PIL import Image, ImageCms
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parent.parent.parent
DIST = ROOT / "web/dist"


class Server(http.server.ThreadingHTTPServer):
    # Of more waiting connections than this (5 unless set), a busy computer drops some, and the page waits for long.
    request_queue_size = 128


class Quiet(http.server.SimpleHTTPRequestHandler):
    extensions_map = {**http.server.SimpleHTTPRequestHandler.extensions_map, ".js": "text/javascript", ".wasm": "application/wasm"}

    def log_message(self, *args):
        pass


def pixels(path):
    return np.asarray(Image.open(path).convert("RGB"), np.int16)


def probe(path):
    out = subprocess.run(["ffprobe", "-v", "error", "-count_frames", "-show_streams", "-of", "json", str(path)], capture_output=True, text=True, check=True).stdout
    return json.loads(out)["streams"][0]


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--stack", required=True, help="the desktop engine's stack example")
    p.add_argument("--browser", default="chromium", choices=["chromium", "firefox", "webkit"])
    p.add_argument("--channel", default="chrome", help="Playwright browser channel ('' for its own Chromium, which has no H.264)")
    p.add_argument("--shots", type=Path)
    a = p.parse_args()
    server = Server(("127.0.0.1", 0), functools.partial(Quiet, directory=str(DIST)))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}/"
    failures = []

    def check(ok, what):
        print(("ok    " if ok else "FAILED ") + what)
        if not ok:
            failures.append(what)

    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as pw:
        tmp = Path(tmp)
        if a.browser == "chromium":
            browser = pw.chromium.launch(headless=True, args=["--disable-gpu", "--disable-features=Vulkan,VizDisplayCompositor"], **({"channel": a.channel} if a.channel else {}))
        else:
            # Firefox would go through a proxy set in the environment, even to this computer.
            prefs = {"firefox_user_prefs": {"network.proxy.type": 0}} if a.browser == "firefox" else {}
            browser = getattr(pw, a.browser).launch(headless=True, **prefs)

        def page_with(choices, sample, route=None, **options):
            page = browser.new_context(viewport={"width": 1360, "height": 860}, reduced_motion="reduce", locale="en-GB", accept_downloads=True, **options).new_page()
            page.set_default_timeout(10_000)
            page.problems = []
            page.said = []
            page.on("console", lambda m: page.said.append(m.text))
            # Playwright's WebKit lacks some icons of its own video controls, and says so.
            page.on("console", lambda m: m.type in ("error", "warning") and "iconName = " not in m.text and page.problems.append(m.text))
            page.on("pageerror", lambda e: page.problems.append(str(e)))
            page.add_init_script(f"localStorage.setItem('choices', {json.dumps(json.dumps(choices))})")
            if route:
                page.context.route("**/js/stacker.js", route)
            page.goto(url)
            page.click(f'[data-sample="{sample}"]')
            page.wait_for_selector("#go:not([disabled])")
            return page

        def pick(page, name, value):
            page.locator(f'input[name="{name}"][value="{value}"]').evaluate("e => e.click()")

        def run(page):
            page.click("#go")
            page.wait_for_selector("#result:not([hidden]), #notice:not([hidden])", timeout=30_000)
            check(page.locator("#notice").is_hidden(), "no error: " + page.locator("#notice").inner_text())

        def save(page, link):
            with page.expect_download() as d:
                page.click(link)
            to = tmp / d.value.suggested_filename
            d.value.save_as(to)
            return to

        for kind, sample in [("lighten", "night"), ("comet", "night"), ("mean", "square"), ("median", "square"), ("darken", "night")]:
            page = page_with({"make": "stack", "kind": kind, "format": "jpeg", "length": 10}, sample)
            pick(page, "kind", kind)
            run(page)
            made = save(page, "#save-picture")
            native = tmp / f"native_{kind}.jpg"
            frames = sorted((DIST / "samples" / sample).glob("*.jpg"))
            subprocess.run([a.stack, "--mode", kind, "--length", "10", "--out", str(native), *map(str, frames)], check=True, capture_output=True)
            worst = int(np.abs(pixels(made) - pixels(native)).max())
            check(worst == 0, f"{kind}: {made.name} is the desktop engine's picture (largest difference {worst})")
            check(not page.problems, f"{kind}: quiet console {page.problems}")
            if a.shots and kind in ("lighten", "median"):
                page.screenshot(path=a.shots / f"result-{kind}.png")
            page.context.close()

        # Exposures taken by hand, lined up by the page's decoders: the desktop engine's picture, but for
        # what the order they are lined up in changes in the last digits.
        # On a screen with finer pixels than the page's, as on most phones and many laptops.
        page = page_with({"make": "both", "kind": "lighten", "format": "jpeg"}, "valley", device_scale_factor=1.5)
        check(page.locator('input[name="kind"][value="hdr"]').is_checked() and page.locator('input[name="lineUp"]').is_checked(), "the valley sample is set up for HDR")
        run(page)
        made = save(page, "#save-picture")
        native = tmp / "native_hdr.jpg"
        valley = [str(f) for f in sorted((DIST / "samples/valley").glob("*.jpg"))]
        subprocess.run([a.stack, "--mode", "hdr", "--line-up", "--out", str(native), *valley], check=True, capture_output=True)
        apart = np.abs(pixels(made) - pixels(native))
        check(made.name == "valley_0001_hdr_5.jpg" and apart.mean() < 0.3, f"hdr: {made.name} is the desktop engine's picture (mean difference {apart.mean():.3f}, largest {apart.max()})")
        check(page.locator("#skipped").is_hidden() and page.locator("#result-notes").is_hidden(), "hdr: every photo was used")
        check(not page.problems, f"hdr: quiet console {page.problems}")
        if a.shots:
            page.screenshot(path=a.shots / "result-hdr.png")
        page.set_viewport_size({"width": 600, "height": 560})
        page.click("#picture")
        sides = page.evaluate("[picture.getBoundingClientRect().width * devicePixelRatio, picture.naturalWidth]")
        check(abs(sides[0] - sides[1]) < 1.5, f"hdr: zoomed, each pixel of the picture is one of the screen's {sides}")
        page.click("#again")
        pick(page, "make", "both")
        check(page.locator('input[name="kind"][value="hdr"]').count() == 0 and page.locator('input[name="kind"]:checked').count() == 1, "hdr: not offered with a time lapse")
        page.context.close()

        # A photo of something else among them is left out, and one switch turns lining up off.
        stranger = tmp / "valley_0001b.jpg"
        stranger.write_bytes((DIST / "samples/square/square_0001.jpg").read_bytes())
        for on in (True, False):
            page = browser.new_context(locale="en-GB", accept_downloads=True).new_page()
            page.set_default_timeout(10_000)
            page.add_init_script(f"localStorage.setItem('choices', {json.dumps(json.dumps({'make': 'stack', 'kind': 'mean', 'format': 'jpeg'}))})")
            page.goto(url)
            page.set_input_files("#pick-photos", [valley[0], valley[1], str(stranger), valley[2]])
            page.wait_for_selector("#go:not([disabled])")
            if not on:
                page.uncheck('input[name="lineUp"]')
            run(page)
            said = page.locator("#skipped").text_content().strip()
            check(("1 photo skipped" in said and "valley_0001b.jpg: It does not fit the others" in said) if on else page.locator("#skipped").is_hidden(), f"line up {'on' if on else 'off'}: {said!r}")
            page.context.close()

        page = page_with({"make": "both", "kind": "lighten", "format": "tiff", "size": 1080, "fps": 24, "plain": False}, "night")
        run(page)
        tiff, video = save(page, "#save-picture"), save(page, "#save-video")
        check(Image.open(tiff).size == (1080, 608), f"both: {tiff.name}")
        info = probe(video)
        check((info["width"], info["height"], int(info["nb_read_frames"]), info["r_frame_rate"]) == (1072, 608, 40 + 48, "24/1"),
              f"both: {video.name} {info['codec_name']} {info['width']}x{info['height']} {info['nb_read_frames']} frames at {info['r_frame_rate']}")
        # The video ends on the finished stack.
        last = tmp / "last.png"
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-sseof", "-0.2", "-i", str(video), "-frames:v", "1", str(last)], check=True)
        native = Image.open(tmp / "native_lighten.jpg").convert("RGB")
        x = (native.width - 1072) // 2
        apart = np.abs(pixels(last) - np.asarray(native.crop((x, 0, x + 1072, 608)), np.int16)).mean()
        check(apart < 4, f"both: the last frame is the picture (mean difference {apart:.2f})")
        page.click("#tab-video")
        page.wait_for_function("document.querySelector('#video').readyState >= 2")
        check(page.evaluate("document.querySelector('#video').error") is None, "both: the page plays its video")
        page.context.close()

        page = page_with({"make": "timelapse", "style": "latest", "size": 2160, "fps": 30}, "square")
        run(page)
        info = probe(save(page, "#save-video"))
        check(int(info["nb_read_frames"]) == 16, f"plain time lapse: {info['nb_read_frames']} frames")
        page.context.close()

        # Photos in Adobe RGB, as cameras write them: no profile, only a mark in their details. The picture
        # keeps their colours and gets a profile; the preview and the video are sRGB.
        marked = Image.Exif()
        marked.get_ifd(0x8769).update({0xA001: 0xFFFF, 0xA005: {1: "R03", 2: b"0100"}})
        patches = {(120, 200, 100): (51, 201, 92), (200, 100, 50): (227, 100, 42), (128, 128, 128): (129, 129, 129)}
        photo = Image.new("RGB", (640, 480))
        for i, colour in enumerate(patches):
            photo.paste(colour, (i * 200, 0, i * 200 + 240, 480))
        for i in range(4):
            photo.save(tmp / f"adobe_{i}.jpg", quality=98, subsampling=0, exif=marked)
        page = browser.new_context(locale="en-GB", accept_downloads=True).new_page()
        page.set_default_timeout(10_000)
        page.add_init_script(f"localStorage.setItem('choices', {json.dumps(json.dumps({'make': 'both', 'kind': 'lighten', 'format': 'tiff', 'size': 1080, 'fps': 24, 'plain': False}))})")
        page.goto(url)
        page.set_input_files("#pick-photos", [str(tmp / f"adobe_{i}.jpg") for i in range(4)])
        page.wait_for_selector("#go:not([disabled])")
        run(page)
        tiff, video = Image.open(save(page, "#save-picture")), save(page, "#save-video")
        profile = tiff.info.get("icc_profile")
        name = ImageCms.getProfileDescription(ImageCms.ImageCmsProfile(io.BytesIO(profile))).strip() if profile else None
        shown = page.evaluate("[100, 320, 540].map((x) => { const c = document.querySelector('#preview'); return [...c.getContext('2d').getImageData(x * c.width / 640, c.height / 2, 1, 1).data].slice(0, 3); })")
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", str(video), "-frames:v", "1", str(last)], check=True)
        seen = {"the preview": shown, "the video": [Image.open(last).convert("RGB").getpixel((x, 240)) for x in (100, 320, 540)]}
        if profile:
            turned = ImageCms.profileToProfile(tiff.convert("RGB"), ImageCms.ImageCmsProfile(io.BytesIO(profile)), ImageCms.createProfile("sRGB"), renderingIntent=1)
            seen["the picture"] = [turned.getpixel((x, 240)) for x in (100, 320, 540)]
        check(profile is not None and "Adobe RGB" in name, f"Adobe RGB: the picture's profile is {name}")
        for what, colours in seen.items():
            worst = max(abs(a - b) for got, want in zip(colours, patches.values()) for a, b in zip(got, want))
            check(worst <= 6, f"Adobe RGB: {what} has the right colours (within {worst}): {colours}")
        page.context.close()

        # A photo of another size, and a file that only claims to be a photo, are skipped and listed.
        good = sorted((DIST / "samples/night").glob("*.jpg"))[:3]
        odd, broken = tmp / "a_first.jpg", tmp / "z_broken.JPG"
        broken.write_bytes(b"\xff\xd8 not a photo")
        Image.new("RGB", (640, 480)).save(odd)
        page = browser.new_context(locale="en-GB").new_page()
        page.goto(url)
        page.set_input_files("#pick-photos", [str(f) for f in [good[0], broken, good[1], tmp / "a_first.jpg", good[2]]])
        page.wait_for_selector("#go:not([disabled])")
        check(page.inner_text("#photo-count") == "5 photos", "five files chosen")
        pick(page, "kind", "lighten")
        run(page)
        # In name order the odd one comes first, so it sets the size and only it is stacked.
        check("skipped" in page.locator("#skipped summary").text_content(), page.locator("#skipped").text_content().strip()[:160])
        page.context.close()
        # When the browser's storage goes wrong: no private files at all, then files that are full.
        def broken_stacker(old, new):
            source = (DIST / "js/stacker.js").read_text(encoding="utf-8")
            assert source.count(old) == 1, old
            return lambda route: route.fulfill(body=source.replace(old, new), content_type="text/javascript")

        for old, new, works in [("await navigator.storage.getDirectory()", "await Promise.reject(new Error('none'))", True), ("file.write(from, at) !== from.length", "offset > 0", False)]:
            page = page_with({"make": "stack", "kind": "median", "format": "jpeg"}, "square", route=broken_stacker(old, new))
            page.click("#go")
            page.wait_for_selector("#result:not([hidden]), #notice:not([hidden])", timeout=20_000)
            if works:
                worst = int(np.abs(pixels(save(page, "#save-picture")) - pixels(tmp / "native_median.jpg")).max())
                check(worst == 0, "median without private files: the same picture")
            elif any(s.startswith("No private files here") for s in page.said):
                # As in WebKit's private windows, which the tests use: there is no storage to fill up.
                check(page.locator("#result").is_visible(), "median: this browser keeps the photos in memory")
            else:
                check("GB" in page.inner_text("#notice") and page.locator("#setup").is_visible(), "median with full storage stops: " + page.inner_text("#notice"))
            page.context.close()

        # Stopping part way, then making it after all.
        page = page_with({"make": "stack", "kind": "lighten", "format": "jpeg"}, "night")
        page.evaluate("document.querySelector('#go').click(); document.querySelector('#stop').click()")
        check(page.locator("#setup").is_visible() and page.locator("#progress").is_hidden(), "stopped at once")
        run(page)
        check(page.inner_text("#result-text").startswith("40 photos"), "and made after all")
        page.context.close()

        # On a slow connection an early click must not be lost, and a failed start must say so.
        for late in (True, False):
            page = browser.new_context(reduced_motion="reduce").new_page()
            page.set_default_timeout(10_000)
            page.route("**/words/*.json", lambda route: (time.sleep(1.5), route.continue_()) if late else route.abort())
            page.goto(url, wait_until="commit")
            if late:
                page.click('[data-sample="square"]')
                page.wait_for_selector("#go:not([disabled])")
                check(True, "a click before the words arrive")
            else:
                page.wait_for_selector("#notice:not([hidden])")
                check("could not load" in page.inner_text("#notice"), "no words: " + page.inner_text("#notice"))
            page.context.close()

        # Every language has all its words, and none is wider than a phone.
        page = browser.new_context(viewport={"width": 360, "height": 740}, reduced_motion="reduce").new_page()
        problems = []
        page.on("console", lambda m: m.type in ("error", "warning") and problems.append(m.text))
        page.goto(url)
        page.click('[data-sample="square"]')
        page.wait_for_selector("#go:not([disabled])")
        for language in page.eval_on_selector_all("#language option", "all => all.map((o) => o.value)"):
            page.select_option("#language", language)
            page.wait_for_function("(l) => document.documentElement.lang === l", arg=language)
            for make in ("both", "timelapse", "stack"):
                pick(page, "make", make)
                if page.evaluate("document.documentElement.scrollWidth > innerWidth"):
                    problems.append(f"{language}: {make} is too wide")
        check(not problems, f"ten languages {problems}")
        browser.close()
    server.shutdown()
    if failures:
        raise SystemExit(f"{len(failures)} failed")
    print("All passed.")


main()
