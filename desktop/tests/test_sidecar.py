"""The <video>.tls.json sidecar written next to every rendered video."""
import json
import os
import threading

import pytest

from timelapse_studio import engine as E
from timelapse_studio.selftest import make_sequence


@pytest.fixture
def rendered(tmp_path):
    seq = make_sequence(tmp_path / "Shoot" / "LR", n=16, size=(320, 180))
    an = E.analyze(seq, E.scan_folder(seq))
    curve = E.CurveParams(smooth_frames=90, anchors=[[4, 120.0]])
    fit = E.fit_target(an.means, curve, an.hist)
    out = E.OutputParams(path=str(tmp_path / "videos" / "shoot.mp4"), width=160, height=90, fps=29.97)
    res = E.render(an, fit, out, curve=curve, order="name")
    yield res, an, fit, tmp_path
    an.close()


def _strings(o):
    if isinstance(o, dict):
        for v in o.values():
            yield from _strings(v)
    elif isinstance(o, list):
        for v in o:
            yield from _strings(v)
    elif isinstance(o, str):
        yield o


def test_sidecar_is_written_next_to_the_video(rendered):
    res, an, fit, tmp = rendered
    assert res.sidecar == str(tmp / "videos" / "shoot.mp4.tls.json")
    meta = json.loads(open(res.sidecar, encoding="utf-8").read())
    assert meta["schema"] == "timelapse-studio/render" and meta["schema_version"] == 1
    assert meta["app"]["version"] == E.VERSION
    v, s, d = meta["video"], meta["source"], meta["deflicker"]
    assert (v["file"], v["codec"], v["width"], v["height"]) == ("shoot.mp4", "h264", 160, 90)
    assert v["frame_rate"] == "30000/1001" and v["frames"] == 16 and v["bit_depth"] == 8
    assert s["folder"] == "../Shoot/LR" and s["folder_name"] == "LR"
    assert (s["frame_count"], s["first_frame"], s["last_frame"]) == (16, "FRAME_0001.jpg", "FRAME_0016.jpg")
    assert s["order"] == "name" and s["region"] == [0, 0, 320, 180] and s["replaced_frames"] == []
    assert d["smooth_frames"] == 90 and d["anchors"] == [[4, 120.0]] and d["direction_resolved"] == fit.direction
    assert d["flicker_after_predicted"] < d["flicker_before"]
    assert meta["files"] == {"brightness_csv": "shoot_brightness.csv", "frames_dir": None}


def test_sidecar_holds_no_absolute_paths(rendered):
    res, an, fit, tmp = rendered
    meta = json.loads(open(res.sidecar, encoding="utf-8").read())
    for text in _strings(meta):
        assert not os.path.isabs(text) and str(tmp) not in text and ":\\" not in text


def test_folder_on_another_drive_is_recorded_as_null(rendered, monkeypatch):
    res, an, fit, tmp = rendered
    monkeypatch.setattr(os.path, "relpath", lambda *a: (_ for _ in ()).throw(ValueError("different drive")))
    monkeypatch.setattr(an.frames[0], "taken", "2025:08:26 19:02:11")  # EXIF DateTimeOriginal format
    monkeypatch.setattr(an.frames[-1], "taken", "2025:08:26 20:05:21")
    meta = E.render_metadata(an, fit, E.OutputParams(path=str(tmp / "x.mp4")), tmp / "x.mp4")
    s = meta["source"]
    assert s["folder"] is None and s["folder_name"] == "LR"
    # Without a path, these are how other tools find the frames: they must still be there.
    assert (s["frame_count"], s["first_frame"], s["last_frame"]) == (16, "FRAME_0001.jpg", "FRAME_0016.jpg")
    assert (s["first_taken"], s["last_taken"]) == ("2025-08-26T19:02:11", "2025-08-26T20:05:21")


def test_extra_files_are_added(rendered):
    res, *_ = rendered
    E.add_sidecar_files(res.path, brightness_chart="shoot_brightness.png")
    meta = json.loads(open(res.sidecar, encoding="utf-8").read())
    assert meta["files"]["brightness_chart"] == "shoot_brightness.png"
    assert meta["files"]["brightness_csv"] == "shoot_brightness.csv"


def test_crop_region_in_source_pixels():
    f = E.Frame("x", "x", width=6000, height=4000)                    # 3:2 frame into a 16:9 video
    assert E.source_region(f, 3840, 2160, "crop") == [0, 312, 6000, 3687]
    assert E.source_region(f, 3840, 2160, "fit") == [0, 0, 6000, 4000]


def test_cancelled_render_writes_no_sidecar(tmp_path):
    seq = make_sequence(tmp_path / "s", n=30, size=(320, 180))
    an = E.analyze(seq, E.scan_folder(seq))
    fit = E.fit_target(an.means, E.CurveParams(), an.hist)
    out = E.OutputParams(path=str(tmp_path / "c.mp4"), width=320, height=180)
    cancel = threading.Event()
    with pytest.raises(E.Cancelled):
        E.render(an, fit, out, lambda i, n, m: i >= 3 and cancel.set(), cancel)
    an.close()
    assert not E.sidecar_path(out.path).exists() and not os.path.exists(out.path)
