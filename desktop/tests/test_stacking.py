import os
import threading

import numpy as np
import pytest
from PIL import Image

from tests.conftest import wait_until
from timelapse_studio import stacking as S
from timelapse_studio.__main__ import main
from timelapse_studio.engine import Cancelled
from timelapse_studio.selftest import make_bracket

try:
    S.engine_exe()
except S.EngineMissing:
    # CI builds it (scripts/build_engine.py) and sets this, so that these tests cannot go missing there.
    if os.environ.get("REQUIRE_ENGINE"):
        raise
    pytest.skip("the stacking engine is not built", allow_module_level=True)


@pytest.fixture
def brackets(tmp_path):
    """Two sets of three exposures, then two photos at the same exposure. The folder's name is not ASCII."""
    d = tmp_path / "照片 photos"
    make_bracket(d, start=1)
    make_bracket(d, start=11)
    make_bracket(d, stops=(0, 0), start=21)
    return d


def test_photos_are_found_once_and_in_order(tmp_path):
    for name in ("IMG_10.JPG", "IMG_9.jpg", "IMG_9.ARW", "IMG_11.arw", "notes.txt", ".hidden.jpg", "x.png"):
        (tmp_path / name).write_bytes(b"")
    names = [p.name for p in S.find_photos([tmp_path, tmp_path / "IMG_9.jpg"])]
    assert names == ["IMG_9.jpg", "IMG_10.JPG", "IMG_11.arw"]


def test_sets_are_found_and_merged(brackets, capsys):
    photos = S.find_photos([brackets])
    sets = S.find_sets(photos)
    assert [[p.name for p in s] for s in sets] == [["B0001.jpg", "B0002.jpg", "B0003.jpg"], ["B0011.jpg", "B0012.jpg", "B0013.jpg"]]
    assert main(["--stack", "hdr", str(brackets)]) == 0
    said = capsys.readouterr().out
    assert "2 sets of exposures; 2 photos are in none" in said
    made = sorted(p.name for p in brackets.glob("*_hdr_*"))
    assert made == ["B0001_hdr_3.jpg", "B0011_hdr_3.jpg"]
    # Clearer in the shade than the normal exposure, and not blown out in the light.
    merged = np.asarray(Image.open(brackets / made[0]).convert("L"), float)
    normal = np.asarray(Image.open(brackets / "B0001.jpg").convert("L"), float)
    assert merged[:, 40:280].mean() > normal[:, 40:280].mean() + 3
    assert (merged[:, 360:] > 250).mean() < 0.02
    # The results are not taken for photos, unless they are chosen themselves.
    assert S.find_photos([brackets]) == photos
    assert S.find_photos([brackets / made[0]]) == [brackets / made[0]]
    # A second time does not overwrite the first.
    assert S.result_path(sets[0], "hdr", "jpeg").name == "B0001_hdr_3 (2).jpg"


def test_every_kind_and_both_formats(brackets, tmp_path):
    photos = S.find_photos([brackets])[:3]
    for mode, kind in S.KINDS.items():
        events = []
        r = S.stack(photos, mode, S.result_path(photos, mode, "tiff", tmp_path / "out"), preview=tmp_path / "p.jpg",
                    on_event=events.append)
        assert r.path.name == f"B0001_{kind.file}_3.tif" and r.frames == 3 and not r.skipped
        with Image.open(r.path) as im:
            assert im.size == (640, 480)
        assert [e["done"] for e in events if e["event"] == "photo"] == [1, 2, 3]
        assert (tmp_path / "p.jpg").exists()
    # Nothing but the results is left behind.
    assert all(p.suffix == ".tif" for p in (tmp_path / "out").iterdir())


def test_big_pictures_are_shown_sharp(tmp_path):
    photos = [tmp_path / f"{i}.jpg" for i in range(2)]
    for i, p in enumerate(photos):
        Image.new("RGB", (3000, 2000), (90 + i, 100, 110)).save(p)
    S.look(photos[0], tmp_path / "look.jpg")
    S.stack(photos, "mean", tmp_path / "out.jpg", preview=tmp_path / "p.jpg")
    for shown in ("look.jpg", "p.jpg"):
        with Image.open(tmp_path / shown) as im:
            assert im.size == (3000, 2000)


def test_what_does_not_fit_is_left_out(brackets, tmp_path):
    other = tmp_path / "other.jpg"
    rng = np.random.default_rng(99)
    Image.fromarray(np.kron(rng.integers(0, 255, (24, 32, 3), np.uint8), np.ones((20, 20, 1), np.uint8))).save(other)
    photos = S.find_photos([brackets])[:3] + [other]
    r = S.stack(photos, "mean", tmp_path / "a.jpg")
    assert r.frames == 3 and [name for name, _ in r.skipped] == ["other.jpg"]
    assert "does not fit" in r.notes()[0]
    assert S.stack(photos, "mean", tmp_path / "b.jpg", line_up=False).frames == 4


def test_problems_are_explained(brackets, tmp_path, monkeypatch, capsys):
    photos = S.find_photos([brackets])
    with pytest.raises(RuntimeError, match="at least 2"):
        S.stack(photos[:1], "mean", tmp_path / "x.jpg")
    with pytest.raises(RuntimeError, match="up to 256"):
        S.stack(photos * 40, "median", tmp_path / "x.jpg")
    bad = tmp_path / "bad.jpg"
    bad.write_bytes(b"nothing like a photo")
    with pytest.raises(RuntimeError, match="None of the photos"):
        S.stack([bad, bad], "mean", tmp_path / "x.jpg")
    cancel = threading.Event()
    cancel.set()
    with pytest.raises(Cancelled):
        S.stack(photos * 10, "mean", tmp_path / "x.jpg", cancel=cancel)
    assert not (tmp_path / "x.jpg").exists() and not (tmp_path / "x.partial").exists()
    assert main(["--stack", "mean", str(tmp_path / "nowhere")]) == 1
    assert "Not found" in capsys.readouterr().out
    monkeypatch.setattr(S, "Path", lambda *a: tmp_path / "no" / "engine.py")
    monkeypatch.setattr(S.shutil, "which", lambda name: None)
    monkeypatch.delenv("TIMESTACK_ENGINE", raising=False)
    with pytest.raises(S.EngineMissing, match="build_engine"):
        S.engine_exe()


# ---------------------------------------------------------------- the window
@pytest.fixture
def window(brackets, monkeypatch):
    pytest.importorskip("PySide6.QtWidgets")
    from PySide6.QtWidgets import QApplication, QMessageBox

    from timelapse_studio.stack_window import StackWindow
    app = QApplication.instance() or QApplication([])
    said = []
    for kind in ("question", "critical", "information", "warning"):
        monkeypatch.setattr(QMessageBox, kind, staticmethod(lambda *a, **k: said.append(a[2]) or QMessageBox.StandardButton.Yes))
    w = StackWindow([str(brackets)])
    w.show()
    w.said = said
    w.wait = lambda cond, timeout=60: wait_until(cond, timeout, pump=app.processEvents)
    assert w.wait(lambda: not w._task and w.groups)
    yield w
    w.close()


def test_window_makes_a_picture_of_each_set(window, brackets):
    w = window
    assert [len(g.photos) for g in w.groups] == [3, 3, 2] and w.groups[2].loose
    assert w.btn_go.text() == "Make 2 pictures" and w.wait(w.view.has_image)
    # Without a set, and one photo less in the other.
    w.tree.topLevelItem(1).setCheckState(0, w.tree.topLevelItem(1).checkState(0).__class__.Unchecked)
    first = w.tree.topLevelItem(0)
    first.child(2).setCheckState(0, first.child(2).checkState(0).__class__.Unchecked)
    assert w.btn_go.text() == "Stack 2 photos"
    w.start()
    assert w.wait(lambda: not w._task)
    assert w.groups[0].result.frames == 2 and (brackets / "B0001_hdr_2.jpg").exists()
    assert first.text(1) == "B0001_hdr_2.jpg" and w.groups[1].result is None
    assert "B0001_hdr_2.jpg: 2 photos, 640 x 480" in w.caption.text() and not w.btn_open.isHidden()
    assert not w.said
    # Then the other set alone: the first one keeps its own picture.
    first.setCheckState(0, first.checkState(0).__class__.Unchecked)
    w.tree.topLevelItem(1).setCheckState(0, w.tree.topLevelItem(1).checkState(0).__class__.Checked)
    w.start()
    assert w.wait(lambda: not w._task) and w.groups[1].result.frames == 3
    assert w.groups[0].picture[0] != w.groups[1].picture[0] and w.groups[0].picture[0].exists()


def test_window_other_kinds_take_all_photos(window, brackets, tmp_path):
    w = window
    w.kinds.buttons()[1].setChecked(True)
    assert w.mode == "mean" and len(w.groups) == 1 and w.btn_go.text() == "Stack 8 photos"
    assert not w.line_up.isHidden() and w.length.isHidden()
    w.kinds.buttons()[4].setChecked(True)
    assert w.mode == "comet" and w.line_up.isHidden() and not w.length.isHidden()
    w.kinds.buttons()[1].setChecked(True)
    w.format.setCurrentIndex(1)
    w.out_edit.setText(str(tmp_path / "pictures"))
    w.start()
    assert w.wait(lambda: not w._task)
    made = w.groups[0].result
    assert made.path == tmp_path / "pictures" / "B0001_average_8.tif" and made.path.exists()
    # Back to HDR: the sets are still known, without reading the photos again.
    w.kinds.buttons()[0].setChecked(True)
    assert len(w.groups) == 3 and not w._task


def test_window_can_be_stopped(window, brackets):
    w = window
    w.kinds.buttons()[2].setChecked(True)
    w.start()
    w.cancel()
    assert w.wait(lambda: not w._task)
    assert w.status_lbl.text() == "Cancelled." and not list(brackets.glob("*_clean_*"))
    assert not list(brackets.glob(".stacking-*")) and w.btn_go.isEnabled()


def test_window_offers_dng_for_raw_hdr(window, tmp_path):
    from tests.test_raw_hdr import write_dng

    w = window
    assert w.fast_hdr.isHidden() and w.format.findData("dng") < 0
    photos = tmp_path / "raw"
    photos.mkdir()
    for n in (1, 2, 4):
        write_dng(photos / f"{n}.dng", n)
        Image.new("RGB", (128, 96)).save(photos / f"{n}.jpg")
    w.open_paths([photos])
    assert w.wait(lambda: not w._task)
    assert not w.fast_hdr.isHidden() and not w.fast_hdr.isChecked()
    assert len(w.photos) == 3 and all(p.suffix == ".dng" for p in w.photos)
    w.fast_hdr.setChecked(True)
    assert w.format.findData("dng") < 0
    w.fast_hdr.setChecked(False)
    w.format.setCurrentIndex(w.format.findData("dng"))
    assert w.format.currentData() == "dng"
    w.start()
    assert w.wait(lambda: not w._task)
    assert w.groups[0].result.path == photos / "1_hdr_3.dng"
    assert w.groups[0].result.path.is_file() and not w.said
    w.kinds.buttons()[1].setChecked(True)
    assert w.fast_hdr.isHidden() and w.format.findData("dng") < 0
    assert len(w.photos) == 3 and all(p.suffix == ".jpg" for p in w.photos)
