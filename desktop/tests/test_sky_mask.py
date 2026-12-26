import numpy as np
import pytest
from PIL import Image

from timelapse_studio import stacking as S


def star_photos(folder):
    rng = np.random.default_rng(29)
    y, x = np.indices((260, 440))
    light = np.zeros_like(y, float)
    for u, v in rng.uniform([0, 0], [440, 165], (95, 2)):
        light += 180 * np.exp(-((x - u)**2 + (y - v)**2) / 5)
    photos = []
    for i in range(10):
        value = np.where(y < 172, 49 + np.roll(light, i * 3, 1), 14)
        noisy = np.clip(value + rng.normal(0, 2, value.shape), 0, 255).astype(np.uint8)
        path = folder / f"{i}.jpg"
        Image.fromarray(noisy).convert("RGB").save(path, quality=98)
        photos.append(path)
    return photos


def test_rejoin_after_removing_the_sources(tmp_path):
    photos = star_photos(tmp_path)
    layers = tmp_path / "layers"
    result = S.stack(photos, "nightscape", tmp_path / "stars.tif", preview=tmp_path / "p.jpg", layers=layers)
    assert not result.warning and result.layers == layers
    assert (layers / "overlay.jpg").exists()
    assert not list(layers.glob("frame-*"))
    for path in photos:
        path.unlink()
    stroke = {"sky": False, "radius": 0.1, "points": [[0.2, 0.3], [0.8, 0.3]]}
    for name, edits in [("ground", [stroke]), ("undo", [])]:
        S.rejoin(result, edits, tmp_path / f"{name}.tif", tmp_path / "preview.jpg")
    original, changed, undone = [np.asarray(Image.open(tmp_path / f"{name}.tif")) for name in ("stars", "ground", "undo")]
    assert np.array_equal(original, undone)
    assert np.array_equal(original[150:], changed[150:])
    assert np.count_nonzero(original != changed) > 2000


def test_raw_pair_selection_and_ground_warning(tmp_path):
    a = tmp_path / "a.jpg"
    Image.new("RGB", (72, 48)).save(a)
    raw = a.with_suffix(".ARW")
    raw.touch()
    assert S.find_photos([tmp_path], nightscape=True) == [raw]
    assert S.find_photos([tmp_path]) == [a]
    result = S.stack([a, a], "nightscape", tmp_path / "ground.jpg")
    assert result.path.is_file() and result.layers is None and "Too few photos" in result.notes()[0]


def test_too_many_photos_before_reading_any_files(tmp_path):
    with pytest.raises(RuntimeError, match="Nightscape takes up to 256"):
        S.stack([tmp_path / "unused.dng"] * 257, "nightscape", tmp_path / "result.tif")


def test_uncertain_sky_still_allows_correction(tmp_path, monkeypatch):
    def finished(request, *_):
        return dict(out=request["out"], width=300, height=200, frames=5, orientation=1,
                    skipped=[], blurred=[], seconds=1, check_border=True)

    monkeypatch.setattr(S, "_talk", finished)
    layers = tmp_path / "layers"
    result = S.stack([tmp_path / "photo.jpg"] * 5, "nightscape", tmp_path / "joined.jpg", layers=layers)
    assert result.notes() == ["Check the border between sky and ground."]
    assert not result.warning and result.layers == layers and layers.exists()


def test_paint_sky_and_ground_then_undo(tmp_path):
    pytest.importorskip("PySide6.QtWidgets")
    from PySide6.QtCore import QPoint, Qt
    from PySide6.QtTest import QTest
    from PySide6.QtWidgets import QApplication, QRadioButton

    from timelapse_studio.sky_mask import SkyMask

    app = QApplication.instance() or QApplication([])
    Image.new("RGB", (480, 320)).save(tmp_path / "overlay.jpg")
    dialog = SkyMask(None, tmp_path, [])
    dialog.show()
    app.processEvents()
    canvas = dialog.canvas
    for sky in (True, False):
        next(b for b in dialog.findChildren(QRadioButton) if b.text() == ("Sky" if sky else "Ground")).click()
        dialog.size_slider.setValue(20 if sky else 40)
        QTest.mousePress(canvas, Qt.MouseButton.LeftButton, pos=QPoint(30, 50))
        QTest.mouseRelease(canvas, Qt.MouseButton.LeftButton, pos=QPoint(140, 50))
        app.processEvents()
        assert canvas.strokes[-1]["sky"] is sky
        assert canvas.strokes[-1]["radius"] == (0.01 if sky else 0.02)
    canvas.undo()
    assert len(canvas.strokes) == 1
    assert canvas.strokes[0]["points"][-1][0] == pytest.approx(140 / canvas.width())
    dialog.close()


def test_studio_correction_saves_a_second_picture(tmp_path, monkeypatch):
    pytest.importorskip("PySide6.QtWidgets")
    from PySide6.QtWidgets import QApplication, QMessageBox

    from tests.conftest import wait_until
    from timelapse_studio.sky_mask import SkyMask
    from timelapse_studio.stack_window import StackWindow

    app = QApplication.instance() or QApplication([])
    errors = []
    monkeypatch.setattr(QMessageBox, "critical", staticmethod(lambda *a: errors.append(a[2])))
    window = StackWindow()
    window.show()
    try:
        next(b for b in window.kinds.buttons() if b.property("mode") == "nightscape").setChecked(True)
        window.open_paths(star_photos(tmp_path))
        window.start()
        assert wait_until(lambda: not window._task, 60, pump=app.processEvents)
        assert not errors and window.btn_mask.isVisible()
        original = window.groups[0].result.path

        def paint(dialog):
            dialog.canvas.strokes.append({"sky": False, "radius": 0.1, "points": [[0.4, 0.2]]})
            return True

        monkeypatch.setattr(SkyMask, "exec", paint)
        window.btn_mask.click()
        assert wait_until(lambda: not window._task, 60, pump=app.processEvents)
        edited = window.groups[0].result
        assert not errors and edited.strokes[0]["sky"] is False
        assert edited.path != original and original.read_bytes() != edited.path.read_bytes()
        assert window.view.has_image()
        layers = edited.layers
    finally:
        window.close()
    assert not layers.exists()
