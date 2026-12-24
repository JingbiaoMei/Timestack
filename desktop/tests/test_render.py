import subprocess
import threading

import numpy as np
import pytest
from PIL import Image

from timelapse_studio import engine as E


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
