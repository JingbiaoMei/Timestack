import time
from pathlib import Path

import pytest

pytest.importorskip("PySide6.QtWidgets")
from PySide6.QtWidgets import QApplication, QMessageBox  # noqa: E402

from tests.conftest import wait_until  # noqa: E402
from timelapse_studio import engine as E  # noqa: E402


@pytest.fixture(scope="module")
def qapp():
    return QApplication.instance() or QApplication([])


@pytest.fixture(autouse=True)
def no_dialogs(monkeypatch):
    """Modal dialogs would block an offscreen test run: answer them automatically."""
    shown = []
    yes = QMessageBox.StandardButton.Yes

    def fake(kind):
        return lambda *a, **k: shown.append((kind, a[2] if len(a) > 2 else "")) or yes

    for kind in ("question", "warning", "critical", "information", "about"):
        monkeypatch.setattr(QMessageBox, kind, staticmethod(fake(kind)))
    monkeypatch.setattr(QMessageBox, "exec", lambda self: 0)
    return shown


def _open(qapp, folder):
    from timelapse_studio.gui import MainWindow
    w = MainWindow(str(folder))
    w.show()
    assert wait_until(lambda: w.analysis is not None and not w._task, pump=qapp.processEvents)
    return w


def test_open_fit_anchor_export(qapp, seq, tmp_path):
    w = _open(qapp, seq)
    assert len(w.analysis.frames) == 40 and w.fit is not None
    w.add_anchor(10, 130.0)
    w.refit()
    assert w.fit.target[10] == pytest.approx(130.0, abs=0.05)
    png = tmp_path / "chart.png"
    w.export_chart(str(png))
    assert png.stat().st_size > 1000
    w.set_frame(20)
    assert w.cur == 20 and w.view.has_images()
    w.close()
    assert E.load_settings(seq)[0].anchors == [[10, 130.0]]


def test_closing_during_render_cancels_cleanly(qapp, seq, monkeypatch, no_dialogs):
    real = E.render_frame

    def slow(*a, **k):
        time.sleep(0.05)
        return real(*a, **k)

    monkeypatch.setattr(E, "render_frame", slow)
    w = _open(qapp, seq)
    out = Path(w.get_output().path)
    w.out_edit.setText(str(out.with_name("gui_test.mp4")))
    w.size_combo.setCurrentIndex(w.size_combo.count() - 1)      # custom size
    w.cw_spin.setValue(320)
    w.ch_spin.setValue(180)
    w.start_render()
    assert w._task is not None
    assert wait_until(lambda: w.progress.value() >= 3, timeout=30, pump=qapp.processEvents)
    w.close()
    assert not w._task_thread.is_alive()
    target = Path(w.get_output().path)
    assert not target.exists() and not E.partial_path(target).exists()
    assert any(kind == "question" for kind, _ in no_dialogs)


def test_opening_and_closing_does_not_change_saved_settings(qapp, seq):
    curve = E.CurveParams(smooth_frames=120.0, monotonic=37.0, outliers=50.0, strength=90.0)
    E.save_settings(seq, curve, E.OutputParams(), {"ratio": "16:9", "order": "name", "out_auto": True})
    w = _open(qapp, seq)
    w.close()
    saved = E.load_settings(seq)[0]
    assert saved.smooth_frames == 120.0 and saved.monotonic == 37.0 and saved.strength == 90.0


def test_undo_and_redo_bring_curve_settings_and_anchors_back(qapp, seq):
    w = _open(qapp, seq)
    assert not w.act_undo.isEnabled()
    w.add_anchor(10, 130.0)
    w._note_history()
    w.clear_anchors()
    w.undo()                                                    # also while the change is only a moment old
    assert w.get_curve().anchors == [[10, 130.0]] and w.act_redo.isEnabled()
    w.undo()
    assert w.get_curve() == E.CurveParams() and not w.act_undo.isEnabled()
    w.redo()
    assert w.get_curve().anchors == [[10, 130.0]]
    w.close()


def test_window_fits_a_small_laptop_and_long_texts_do_not_widen_it(qapp, seq):
    w = _open(qapp, seq)
    w.status("Saved " + "a long path/" * 40)
    w.info_lbl.setText("a long file name " * 20)
    w.more_curve.setChecked(True)
    w.more_output.setChecked(True)
    qapp.processEvents()
    w.resize(300, 300)
    assert w.width() <= 1000 and w.height() <= 640
    w.close()


def test_charts_line_up_frame_by_frame(qapp, seq):
    w = _open(qapp, seq)
    w.resize(1200, 800)
    qapp.processEvents()
    a, b = (p.vb.sceneBoundingRect() for p in (w.p1, w.p2))
    assert a.left() == pytest.approx(b.left(), abs=0.5) and a.right() == pytest.approx(b.right(), abs=0.5)
    w.close()


def test_checks_fold_away_when_all_pass(qapp, seq):
    w = _open(qapp, seq)
    assert "All" in w.check_lbl.text() and w.check_list.isHidden()
    w.ratio_combo.setCurrentText("1:1")
    assert "needs a look" in w.check_lbl.text() and not w.check_list.isHidden()
    w.close()


def test_hidden_settings_that_were_changed_are_announced(qapp, seq):
    w = _open(qapp, seq)
    assert w.max_ev.isHidden() and "changed" not in w.more_curve.text()
    w.max_ev.setValue(0.5)
    assert "changed" in w.more_curve.text()
    w.close()


def test_themes_and_preview_modes_are_remembered_and_the_exported_chart_stays_light(qapp, seq, tmp_path):
    from PIL import Image

    from timelapse_studio.gui import MainWindow
    w = _open(qapp, seq)
    w.set_theme("dark")
    w.view.set_mode("split")
    w.export_chart(str(tmp_path / "chart.png"))
    assert Image.open(tmp_path / "chart.png").convert("L").getpixel((3, 3)) > 240
    assert w.glw.backgroundBrush().color().lightness() < 60
    for mode in ("side", "split", "corrected"):
        w.view.set_mode(mode)
        assert not w.view.grab().isNull()
    w.view.set_mode("split")
    w.close()
    w = MainWindow()
    assert w.theme == "dark" and w.mode_combo.currentData() == "split"
    w.set_theme("light")
    w.close()


def test_recent_folders_and_dropping_a_folder(qapp, seq, tmp_path, no_dialogs):
    from PySide6.QtCore import QMimeData, QPointF, Qt, QUrl
    from PySide6.QtGui import QDropEvent

    from timelapse_studio.gui import MainWindow
    w = MainWindow()
    w.show()
    assert w.pages.currentIndex() == 0 and w.recent() == []
    data = QMimeData()
    data.setUrls([QUrl.fromLocalFile(str(sorted(seq.glob("*.jpg"))[0]))])      # a photo stands for its folder
    w.dropEvent(QDropEvent(QPointF(5, 5), Qt.DropAction.CopyAction, data, Qt.MouseButton.LeftButton,
                           Qt.KeyboardModifier.NoModifier))
    assert wait_until(lambda: w.analysis is not None and not w._task, pump=qapp.processEvents)
    assert w.pages.currentIndex() == 1 and w.recent() == [str(seq)]
    w._set_recent([str(tmp_path / "gone"), str(seq)])
    w.open_folder(str(tmp_path / "gone"))
    assert w.recent() == [str(seq)] and any(kind == "warning" for kind, _ in no_dialogs)
    w.close()
