import subprocess
import threading

import numpy as np
import pytest
from PIL import Image

from timelapse_studio import engine as E
from timelapse_studio.iccprofile import adobe_rgb, rgb_profile


def _luma(path, w, h):
    raw = subprocess.run([E.ffmpeg_exe(), "-v", "error", "-i", str(path), "-f", "rawvideo", "-pix_fmt", "gray", "-"],
                         capture_output=True, check=True).stdout
    return np.frombuffer(raw, np.uint8).reshape(-1, h, w).mean(axis=(1, 2))


def _probe(path):
    return subprocess.run([E.ffmpeg_exe(), "-hide_banner", "-i", str(path)], capture_output=True, text=True).stderr


@pytest.fixture
def analysed(seq):
    an = E.analyze(seq, E.scan_folder(seq))
    fit = E.fit_target(an.means, E.CurveParams(), an.hist)
    yield an, fit
    an.close()


@pytest.mark.parametrize("codec,tol,pix", [("h264", 1.5, "yuv420p(tv, bt709"), ("prores", 0.5, "yuv422p10le")])
def test_render_matches_prediction(analysed, tmp_path, codec, tol, pix):
    an, fit = analysed
    out = E.OutputParams(path=str(tmp_path / f"v{E.CODECS[codec][1]}"), width=320, height=180, codec=codec, crf=12)
    res = E.render(an, fit, out)
    y = _luma(res.path, 320, 180)
    assert len(y) == len(an.frames)
    off = np.median(y - fit.result)
    assert np.max(np.abs(y - fit.result - off)) < tol
    assert pix in _probe(res.path)
    assert (tmp_path / "v_brightness.csv").exists()
    assert not E.partial_path(res.path).exists()


def test_video_of_photos_in_other_colours(tmp_path):
    """Display P3 and Adobe RGB photos give the same video as sRGB photos of the same colours."""
    marked = Image.Exif()                                               # as cameras write Adobe RGB
    marked.get_ifd(0x8769).update({0xA001: 0xFFFF, 0xA005: {1: "R03", 2: b"0100"}})
    p3 = rgb_profile("Display P3", (0.51512, 0.2412, -0.00105), (0.29198, 0.69225, 0.04189), (0.1571, 0.06657, 0.78407))
    seen = {}
    for name, colour, tags in [("p3", (120, 200, 100), {"icc_profile": p3}),
                               ("adobe", (120, 200, 100), {"icc_profile": adobe_rgb()}),
                               ("marked", (120, 200, 100), {"exif": marked}),
                               ("srgb", (120, 200, 100), {})]:
        folder = tmp_path / name
        folder.mkdir()
        for i in range(8):
            Image.new("RGB", (320, 180), colour).save(folder / f"{i}.jpg", quality=98, **tags)
        an = E.analyze(folder, E.scan_folder(folder))
        try:
            out = E.OutputParams(path=str(tmp_path / f"{name}.mp4"), width=320, height=180, crf=12)
            res = E.render(an, E.fit_target(an.means, E.CurveParams(), an.hist), out)
        finally:
            an.close()
        raw = subprocess.run([E.ffmpeg_exe(), "-v", "error", "-i", str(res.path), "-vf", "scale=in_color_matrix=bt709",
                              "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], capture_output=True, check=True).stdout
        seen[name] = np.frombuffer(raw, np.uint8).reshape(-1, 180, 320, 3)[4, 80:100, 150:170].mean(axis=(0, 1))
    for name, expected in [("p3", (89, 203, 85)), ("adobe", (51, 201, 92)), ("marked", (51, 201, 92)), ("srgb", (120, 200, 100))]:
        assert np.abs(seen[name] - expected).max() < 5, (name, seen)


def test_unreadable_frame_is_replaced(analysed, tmp_path):
    an, fit = analysed
    victim = an.frames[5]
    data = open(victim.path, "rb").read()
    open(victim.path, "wb").write(data[: len(data) // 3])                # damaged after analysis
    out = E.OutputParams(path=str(tmp_path / "v.mp4"), width=320, height=180)
    res = E.render(an, fit, out)
    assert [n for n, _ in res.replaced] == [victim.name]
    assert len(_luma(res.path, 320, 180)) == len(an.frames)


def test_cancel_keeps_the_existing_video_and_leaves_no_partial_file(analysed, tmp_path):
    an, fit = analysed
    target = tmp_path / "v.mp4"
    target.write_bytes(b"previous render")
    cancel = threading.Event()

    def progress(i, n, msg):
        if i >= 5:
            cancel.set()

    with pytest.raises(E.Cancelled):
        E.render(an, fit, E.OutputParams(path=str(target), width=320, height=180), progress, cancel)
    assert target.read_bytes() == b"previous render"
    assert not E.partial_path(target).exists()


@pytest.mark.parametrize("mode", ["crop", "fit", "stretch"])
@pytest.mark.parametrize("hi", [False, True])
def test_render_frame_sizes_and_orientation(tmp_path, mode, hi):
    img = Image.new("RGB", (300, 200), (200, 100, 50))
    exif = Image.Exif()
    exif[274] = 6                                                          # rotated 90 degrees
    img.save(tmp_path / "r.jpg", exif=exif.tobytes())
    f = E.scan_folder(tmp_path)[0]
    assert (f.width, f.height) == (200, 300)
    data, prev = E.render_frame(f, 160, 90, mode, 1.1, "gain", hi)
    assert len(data) == 160 * 90 * 3 * (2 if hi else 1)
    assert prev.size == (160, 90)
