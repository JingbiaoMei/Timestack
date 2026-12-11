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
    assert w.cur == 20 and w.img_corr._pix is not None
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
