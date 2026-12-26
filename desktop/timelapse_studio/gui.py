"""
Timelapse Studio - desktop GUI (PySide6 + pyqtgraph).

Layout
    start   : drop a folder, choose one, or open a recent one; or stack photos (stack_window.py)
    top     : the folder
    left    : brightness chart (original, target, anchors, outliers) + correction (EV) chart,
              before/after preview with playback
    right   : checks, target-curve controls, output settings; below them, always in view, the summary and
              Render (while something runs: its progress and Cancel)
"""
from __future__ import annotations

import logging
import os
import sys
import threading
import time
import traceback
from pathlib import Path

import numpy as np
import pyqtgraph as pg
import pyqtgraph.exporters  # noqa: F401  (registers ImageExporter)
from PySide6.QtCore import QObject, QSettings, Qt, QTimer, QUrl, Signal
from PySide6.QtGui import (
    QAction,
    QActionGroup,
    QColor,
    QDesktopServices,
    QGuiApplication,
    QIcon,
    QKeySequence,
    QPainter,
    QShortcut,
)
from PySide6.QtWidgets import (
    QApplication,
    QCheckBox,
    QComboBox,
    QDoubleSpinBox,
    QFileDialog,
    QFormLayout,
    QFrame,
    QGroupBox,
    QHBoxLayout,
    QLabel,
    QLineEdit,
    QListWidget,
    QListWidgetItem,
    QMainWindow,
    QMessageBox,
    QProgressBar,
    QPushButton,
    QScrollArea,
    QSizePolicy,
    QSlider,
    QSpinBox,
    QSplitter,
    QStackedWidget,
    QStyle,
    QToolButton,
    QVBoxLayout,
    QWidget,
)

from . import engine as E
from . import theme as T
from .compare import MODES, CompareView
from .paths import log_dir, log_path, setup_logging, user_data_dir

APP = "Timelapse Studio"
HOMEPAGE = "https://github.com/JingbiaoMei/Timestack/tree/main/desktop"
ICON_PATH = Path(__file__).resolve().parent / "resources" / "icon.png"
MAX_RECENT = 6

pg.setConfigOptions(antialias=True)


def log(msg: str, level: int = logging.WARNING) -> None:
    logging.getLogger("timelapse_studio").log(level, msg)


def fmt_time(s: float) -> str:
    s = max(0, int(s))
    return f"{s // 3600}:{s % 3600 // 60:02d}:{s % 60:02d}" if s >= 3600 else f"{s // 60}:{s % 60:02d}"


# --------------------------------------------------------------------------------------
# Small widgets
# --------------------------------------------------------------------------------------
class TaskBridge(QObject):
    progress = Signal(int, int, str)
    finished = Signal(object)
    failed = Signal(str, bool)          # message, cancelled


class SliderRow(QWidget):
    """Horizontal slider with a value label; optional log scale."""
    changed = Signal(float)

    def __init__(self, lo, hi, value, fmt, log_scale=False, steps=1000, tip=""):
        super().__init__()
        self.lo, self.hi, self.fmt, self.log_scale, self.steps = lo, hi, fmt, log_scale, steps
        self._value = float(value)
        lay = QHBoxLayout(self)
        lay.setContentsMargins(0, 0, 0, 0)
        self.slider = QSlider(Qt.Orientation.Horizontal)
        self.slider.setRange(0, steps)
        self.label = QLabel()
        self.label.setMinimumWidth(96)
        self.label.setAlignment(Qt.AlignmentFlag.AlignRight | Qt.AlignmentFlag.AlignVCenter)
        lay.addWidget(self.slider, 1)
        lay.addWidget(self.label)
        if tip:
            self.setToolTip(tip)
        self.slider.valueChanged.connect(self._moved)
        self.setValue(value)

    def _to_pos(self, v):
        if self.log_scale:
            f = (np.log(max(v, self.lo)) - np.log(self.lo)) / (np.log(self.hi) - np.log(self.lo))
        else:
            f = (v - self.lo) / (self.hi - self.lo)
        return int(round(float(np.clip(f, 0, 1)) * self.steps))

    def _to_val(self, pos):
        f = pos / self.steps
        if self.log_scale:
            return float(np.exp(np.log(self.lo) + f * (np.log(self.hi) - np.log(self.lo))))
        return float(self.lo + f * (self.hi - self.lo))

    def value(self) -> float:
        """The exact value last set or chosen (not the slider position rounded to its step grid,
        so opening and saving a folder never changes e.g. 120 to 119.7)."""
        return self._value

    def setValue(self, v) -> None:
        self._value = float(np.clip(v, self.lo, self.hi))
        self.slider.blockSignals(True)
        self.slider.setValue(self._to_pos(v))
        self.slider.blockSignals(False)
        self.refresh_label()

    def refresh_label(self):
        self.label.setText(self.fmt(self.value()))

    def _moved(self, pos):
        self._value = self._to_val(pos)
        self.refresh_label()
        self.changed.emit(self._value)


class FpsSpin(QDoubleSpinBox):
    """Shows 30 or 29.97 instead of 30.000."""

    def textFromValue(self, v):
        return f"{v:.3f}".rstrip("0").rstrip(".").replace(".", self.locale().decimalPoint())


class MoreButton(QToolButton):
    """Shows and hides the settings that are rarely changed."""

    def __init__(self, form: QFormLayout, rows: list):
        super().__init__()
        self.form, self.rows, self.changed = form, rows, False
        self.setObjectName("more")
        self.setCheckable(True)
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.toggled.connect(self._apply)

    def _apply(self, *_):
        on = self.isChecked()
        for row in self.rows:
            self.form.setRowVisible(row, on)
        self.setText("▾ Fewer settings" if on else "▸ More settings" + (" (some are changed)" if self.changed else ""))

    def set_changed(self, changed: bool):
        """A hidden setting that is not at its default must not go unnoticed."""
        self.changed = changed
        self._apply()


def narrow_combo() -> QComboBox:
    """A drop-down that may be narrower than its longest entry."""
    c = QComboBox()
    c.setSizeAdjustPolicy(QComboBox.SizeAdjustPolicy.AdjustToMinimumContentsLengthWithIcon)
    c.setMinimumContentsLength(12)
    return c


def flexible(label: QLabel) -> QLabel:
    """A label whose text never makes the window wider."""
    label.setSizePolicy(QSizePolicy.Policy.Ignored, QSizePolicy.Policy.Preferred)
    return label


class AnchorItem(pg.TargetItem):
    """Draggable keyframe on the brightness chart. Right-click deletes it."""

    def __init__(self, owner, x, y):
        super().__init__(pos=(x, y), size=15, symbol="o", movable=True,
                         pen=pg.mkPen(T.ANCHOR_EDGE, width=2), brush=pg.mkBrush(T.ANCHOR),
                         hoverPen=pg.mkPen(T.ANCHOR_EDGE, width=3), hoverBrush=pg.mkBrush(T.ANCHOR_HOVER))
        self.owner = owner
        self.setZValue(30)
        self.setToolTip("Anchor: drag to set the brightness here, right-click to delete")
        self.sigPositionChanged.connect(lambda *_: owner.anchor_moved(self, False))
        self.sigPositionChangeFinished.connect(lambda *_: owner.anchor_moved(self, True))

    def mouseClickEvent(self, ev):
        if ev.button() == Qt.MouseButton.RightButton:
            ev.accept()
            self.owner.remove_anchor(self)
            return
        super().mouseClickEvent(ev)


# --------------------------------------------------------------------------------------
# Main window
# --------------------------------------------------------------------------------------
class MainWindow(QMainWindow):
    def __init__(self, folder=None):
        super().__init__()
        self.setWindowTitle(f"{APP} {E.VERSION}")
        if ICON_PATH.exists():
            self.setWindowIcon(QIcon(str(ICON_PATH)))
        self.setAcceptDrops(True)
        self.setMinimumSize(960, 600)
        self.qs = QSettings(str(user_data_dir() / "settings.ini"), QSettings.Format.IniFormat)
        self.folder = None
        self.frames: list = []
        self.checks: list = []
        self.analysis = None
        self.fit = None
        self.anchor_items: list = []
        self.cur = 0
        self._task = None
        self._task_thread = None
        self._out_auto = True
        self._syncing = False
        self._history: list = []            # curve settings for undo; _history_at is the one in use
        self._history_at = -1
        self.stack_window = None
        self.theme = str(self.qs.value("theme", "system"))
        self.c = T.colors(self.theme)

        self._build_ui()
        self._place_window()
        self.apply_theme()
        QGuiApplication.styleHints().colorSchemeChanged.connect(self._system_theme_changed)
        self._fit_timer = QTimer(self, singleShot=True, interval=25, timeout=self.refit)
        self._save_timer = QTimer(self, singleShot=True, interval=800, timeout=self.save_project)
        self._history_timer = QTimer(self, singleShot=True, interval=400, timeout=self._note_history)
        self._play_timer = QTimer(self, timeout=self._play_tick)
        self._set_busy(False)
        self.status("")
        if folder:
            QTimer.singleShot(150, lambda: self.open_folder(folder))

    # ---------------------------------------------------------------- UI construction
    def _build_ui(self):
        central = QWidget()
        root = QVBoxLayout(central)
        root.setContentsMargins(10, 8, 10, 4)

        # --- the folder
        top = QHBoxLayout()
        self.in_edit = QLineEdit()
        self.in_edit.setPlaceholderText("Folder with the exported photos")
        self.in_edit.setAcceptDrops(False)              # the window takes the folder instead
        self.in_edit.returnPressed.connect(lambda: self.open_folder(self.in_edit.text()))
        self.btn_in = QPushButton("Choose...")
        self.btn_in.clicked.connect(self.browse_input)
        self.btn_analyze = QPushButton("Reload")
        self.btn_analyze.setToolTip("Read the folder again, for example after exporting more photos. "
                                    "Frames already measured are kept.")
        self.btn_analyze.clicked.connect(lambda: self.open_folder(self.in_edit.text()))
        top.addWidget(QLabel("Folder"))
        top.addWidget(self.in_edit, 1)
        top.addWidget(self.btn_in)
        top.addWidget(self.btn_analyze)
        root.addLayout(top)

        # --- main split
        split = QSplitter(Qt.Orientation.Horizontal)
        left = QSplitter(Qt.Orientation.Vertical)
        left.addWidget(self._build_chart())
        left.addWidget(self._build_preview())
        left.setStretchFactor(0, 3)
        left.setStretchFactor(1, 2)
        left.setSizes([540, 360])
        split.addWidget(left)
        split.addWidget(self._build_controls())
        split.setStretchFactor(0, 1)
        split.setStretchFactor(1, 0)
        split.setSizes([1120, 430])
        split.setChildrenCollapsible(False)
        left.setChildrenCollapsible(False)
        root.addWidget(split, 1)
        self.pages = QStackedWidget()
        self.pages.addWidget(self._build_start())
        self.pages.addWidget(central)
        self.setCentralWidget(self.pages)

        # --- status bar
        self.status_lbl = flexible(QLabel())
        self.statusBar().addWidget(self.status_lbl, 1)

        # --- menu + shortcuts
        m = self.menuBar().addMenu("&File")
        a = QAction("Open folder...", self, shortcut=QKeySequence.StandardKey.Open, triggered=self.browse_input)
        m.addAction(a)
        self.recent_menu = m.addMenu("Open recent")
        self.recent_menu.aboutToShow.connect(self._fill_recent_menu)
        m.addAction(QAction("Stack photos...", self, shortcut="Ctrl+Shift+S", triggered=self.open_stacking))
        m.addSeparator()
        m.addAction(QAction("Render video", self, shortcut="Ctrl+R", triggered=self.start_render))
        m.addAction(QAction("Export chart image...", self, triggered=self.export_chart))
        m.addSeparator()
        m.addAction(QAction("Quit", self, shortcut=QKeySequence.StandardKey.Quit, triggered=self.close))
        e = self.menuBar().addMenu("&Edit")
        self.act_undo = QAction("Undo", self, shortcut=QKeySequence.StandardKey.Undo, triggered=self.undo)
        self.act_redo = QAction("Redo", self, shortcut=QKeySequence.StandardKey.Redo, triggered=self.redo)
        e.addActions([self.act_undo, self.act_redo])
        e.addSeparator()
        e.addAction(QAction("Clear anchors", self, triggered=self.clear_anchors))
        e.addAction(QAction("Reset curve", self, triggered=self.reset_curve))
        vm = self.menuBar().addMenu("&View")
        vm.addAction(QAction("Fit chart", self, shortcut="F", triggered=self.fit_view))
        vm.addSeparator()
        self.mode_actions = self._choices(vm, MODES, self.view.mode, self.view.set_mode)
        self.view.mode_changed.connect(self._mode_changed)
        self._choices(vm.addMenu("Theme"), T.THEMES, self.theme, self.set_theme)
        h = self.menuBar().addMenu("&Help")
        h.addAction(QAction("How it works", self, triggered=self.show_help))
        h.addAction(QAction("Open log folder", self, triggered=lambda: QDesktopServices.openUrl(
            QUrl.fromLocalFile(str(log_dir())))))
        h.addAction(QAction("Project page", self, triggered=lambda: QDesktopServices.openUrl(QUrl(HOMEPAGE))))
        h.addAction(QAction("About", self, triggered=self.show_about))
        QShortcut(QKeySequence(Qt.Key.Key_Space), self, activated=self.toggle_play)
        QShortcut(QKeySequence(Qt.Key.Key_Right), self, activated=lambda: self.set_frame(self.cur + 1))
        QShortcut(QKeySequence(Qt.Key.Key_Left), self, activated=lambda: self.set_frame(self.cur - 1))

    def _choices(self, menu, items: dict, current: str, chosen) -> dict:
        """Menu entries of which one is ticked."""
        group, out = QActionGroup(self), {}
        for key, text in items.items():
            a = QAction(text, self, checkable=True, checked=key == current)
            a.triggered.connect(lambda _=False, k=key: chosen(k))
            group.addAction(a)
            menu.addAction(a)
            out[key] = a
        return out

    def _place_window(self):
        """As it was last time, else as large as is comfortable on this screen."""
        saved = self.qs.value("geometry")
        if saved is not None and self.restoreGeometry(saved):
            return
        room = QGuiApplication.primaryScreen().availableGeometry()
        self.resize(min(1560, int(room.width() * 0.94)), min(960, int(room.height() * 0.9)))

    def _build_start(self):
        page = QWidget()
        outer = QVBoxLayout(page)
        outer.addStretch(1)
        box = QFrame()
        box.setObjectName("drop")
        box.setMinimumWidth(420)
        box.setMaximumWidth(620)
        v = QVBoxLayout(box)
        v.setContentsMargins(32, 28, 32, 28)
        v.setSpacing(12)
        icon = QLabel()
        icon.setPixmap(QIcon(str(ICON_PATH)).pixmap(72, 72))
        title = QLabel("Drop a folder of photos here")
        title.setObjectName("title")
        hint = QLabel("The exported photos of one time lapse (JPEG, TIFF or PNG)")
        hint.setObjectName("hint")
        self.btn_start = QPushButton("Choose folder...")
        self.btn_start.setObjectName("primary")
        self.btn_start.clicked.connect(self.browse_input)
        self.btn_stack = QPushButton("Stack photos into one picture...")
        self.btn_stack.setToolTip("HDR from different exposures, average, without passers-by, star trails")
        self.btn_stack.clicked.connect(self.open_stacking)
        for wd in (icon, title, hint, self.btn_start, self.btn_stack):
            v.addWidget(wd, 0, Qt.AlignmentFlag.AlignHCenter)
        self.recent_box = QVBoxLayout()
        self.recent_box.setSpacing(4)
        v.addLayout(self.recent_box)
        row = QHBoxLayout()
        row.addStretch(1)
        row.addWidget(box, 2)
        row.addStretch(1)
        outer.addLayout(row)
        outer.addStretch(1)
        self._fill_recent()
        return page

    def open_stacking(self):
        from .stack_window import StackWindow
        if self.stack_window is None or not self.stack_window.isVisible():
            self.stack_window = StackWindow()
            self.stack_window.setStyleSheet(T.stylesheet(self.c))
        self.stack_window.show()
        self.stack_window.raise_()
        self.stack_window.activateWindow()

    # ---------------------------------------------------------------- recent folders, drag and drop
    def recent(self) -> list[str]:
        v = self.qs.value("recent", [])
        return [v] if isinstance(v, str) else [str(x) for x in v or []]

    def _set_recent(self, folders: list[str]):
        self.qs.setValue("recent", folders[:MAX_RECENT])

    def _fill_recent(self):
        while self.recent_box.count():
            wd = self.recent_box.takeAt(0).widget()
            if wd:
                wd.deleteLater()
        folders = self.recent()
        if folders:
            self.recent_box.addWidget(QLabel("<b>Recent</b>"))
        for d in folders:
            b = QPushButton(self._short_name(d))
            b.setObjectName("recent")
            b.setToolTip(d)
            b.setSizePolicy(QSizePolicy.Policy.Ignored, QSizePolicy.Policy.Fixed)
            b.clicked.connect(lambda _=False, path=d: self.open_folder(path))
            self.recent_box.addWidget(b)

    def _fill_recent_menu(self):
        self.recent_menu.clear()
        for d in self.recent():
            self.recent_menu.addAction(d.replace("&", "&&"), lambda path=d: self.open_folder(path))
        if self.recent_menu.isEmpty():
            self.recent_menu.addAction("None yet").setEnabled(False)

    @staticmethod
    def _short_name(d: str) -> str:
        """The folder with its parent: exports are often all called the same."""
        parts = Path(d).parts
        return "  ›  ".join(p.rstrip("\\/") for p in parts[-2:]).replace("&", "&&")

    @staticmethod
    def _dropped_folder(ev) -> str | None:
        for u in ev.mimeData().urls():
            p = Path(u.toLocalFile()) if u.isLocalFile() else None
            if p and p.is_dir():
                return str(p)
            if p and p.is_file():
                return str(p.parent)
        return None

    def dragEnterEvent(self, ev):
        if not self._task and self._dropped_folder(ev):
            ev.acceptProposedAction()

    def dropEvent(self, ev):
        d = self._dropped_folder(ev)
        if d:
            ev.acceptProposedAction()
            self.open_folder(d)

    # ---------------------------------------------------------------- theme
    def set_theme(self, theme: str):
        self.theme = theme
        self.qs.setValue("theme", theme)
        self.apply_theme()

    def _system_theme_changed(self, *_):
        if self.theme == "system":
            self.apply_theme()

    def apply_theme(self):
        self.c = c = T.colors(self.theme)
        QApplication.instance().setPalette(T.palette(c))
        self.setStyleSheet(T.stylesheet(c))
        if self.stack_window is not None:
            self.stack_window.setStyleSheet(T.stylesheet(c))
        self._color_chart(c)
        self._set_icons()
        self.show_checks()

    def _set_icons(self):
        """The style's playback icons in the text's colour: they are black, which a dark window hides."""
        sp = QStyle.StandardPixmap
        playing = hasattr(self, "_play_timer") and self._play_timer.isActive()
        for button, which in ((self.btn_back, sp.SP_MediaSeekBackward), (self.btn_fwd, sp.SP_MediaSeekForward),
                              (self.btn_play, sp.SP_MediaPause if playing else sp.SP_MediaPlay)):
            pix = self.style().standardIcon(which).pixmap(button.iconSize(), self.devicePixelRatioF())
            p = QPainter(pix)
            p.setCompositionMode(QPainter.CompositionMode.CompositionMode_SourceIn)
            p.fillRect(pix.rect(), QColor(self.c["text"]))
            p.end()
            button.setIcon(QIcon(pix))

    def _color_chart(self, c: dict):
        self.glw.setBackground(c["chart"])
        for p in (self.p1, self.p2):
            for ax in ("left", "bottom"):
                p.getAxis(ax).setPen(pg.mkPen(c["axis"]))
                p.getAxis(ax).setTextPen(pg.mkPen(c["axis"]))
        self.orig_item.setPen(pg.mkPen(c["orig"], width=1))
        self.orig_item.setSymbolBrush(pg.mkBrush(c["orig"]))
        self.out_item.setPen(pg.mkPen(c["outlier"], width=1.6))
        self.target_item.setPen(pg.mkPen(c["target"], width=3))
        self.result_item.setPen(pg.mkPen(c["result"], width=2, style=Qt.PenStyle.DashLine))
        self.ev_item.setPen(pg.mkPen(c["target"], width=1.5))
        self.ev_item.setFillBrush(pg.mkBrush(*c["fill"]))
        self.zero_line.setPen(pg.mkPen(c["orig"]))
        for line in (self.cursor1, self.cursor2):
            line.setPen(pg.mkPen(c["cursor"], width=1, style=Qt.PenStyle.DashLine))
            line.setHoverPen(pg.mkPen(c["cursor_hover"], width=2))
        self._update_key(c)

    def _update_key(self, c: dict | None = None):
        """The chart's key, above it so that it never covers the curve."""
        c = c or self.c
        parts = [(c["orig"], "●", "Original"), (c["target"], "▬", "Target"), (c["outlier"], "○", "Ignored (outlier)")]
        if self._result_shown:
            parts.append((c["result"], "▬", "Result (after strength / max limit)"))
        self.key.setText("&nbsp;&nbsp;&nbsp;&nbsp;".join(
            f'<span style="color:{col}">{sym}</span> <span style="color:{c["axis"]}">{text}</span>'
            for col, sym, text in parts), size="9pt")

    # ---------------------------------------------------------------- undo
    def _note_history(self):
        now = self.get_curve()
        if self.analysis is None or (self._history and self._history[self._history_at] == now):
            return
        self._history = self._history[:self._history_at + 1][-99:] + [now]
        self._history_at = len(self._history) - 1
        self._update_undo()

    def _update_undo(self):
        self.act_undo.setEnabled(self._history_at > 0)
        self.act_redo.setEnabled(self._history_at < len(self._history) - 1)

    def undo(self):
        self._history_timer.stop()
        self._note_history()                # a change still waiting to be noted
        self._go_to(self._history_at - 1)

    def redo(self):
        self._go_to(self._history_at + 1)

    def _go_to(self, i: int):
        if self._task or not 0 <= i < len(self._history):
            return
        self._history_at = i
        self.set_curve(self._history[i])
        self._update_undo()
        self._fit_timer.start()
        self._save_timer.start()

    def _build_chart(self):
        w = QWidget()
        v = QVBoxLayout(w)
        v.setContentsMargins(0, 0, 0, 0)
        bar = QHBoxLayout()
        self.info_lbl = flexible(QLabel(""))
        btn_view = QPushButton("Fit chart")
        btn_view.setToolTip("Show the whole sequence again (F)")
        btn_view.clicked.connect(self.fit_view)
        bar.addWidget(self.info_lbl, 1)
        bar.addWidget(btn_view)
        v.addLayout(bar)

        self.glw = pg.GraphicsLayoutWidget()
        self.glw.setAcceptDrops(False)                  # a dropped folder is for the window
        self.glw.setMinimumSize(320, 180)
        self._result_shown = False
        self.key = self.glw.addLabel("", row=0, col=0, justify="right")
        self.p1 = self.glw.addPlot(row=1, col=0)
        self.p1.setLabel("left", "Mean brightness (0-255)")
        self.p1.showGrid(x=True, y=True, alpha=0.15)
        self.p1.setMenuEnabled(True)
        self.p2 = self.glw.addPlot(row=2, col=0)
        self.p2.setLabel("left", "Correction (EV)")
        self.p2.setLabel("bottom", "Frame")
        self.p2.showGrid(x=True, y=True, alpha=0.15)
        self.p2.setXLink(self.p1)
        self.p2.setMouseEnabled(x=True, y=False)
        for ax in ("left", "bottom"):
            self.p1.getAxis(ax).enableAutoSIPrefix(False)
            self.p2.getAxis(ax).enableAutoSIPrefix(False)
        for p in (self.p1, self.p2):                    # the same width, or the frames would not line up
            p.getAxis("left").setWidth(58)
        self.glw.ci.layout.setRowStretchFactor(1, 3)
        self.glw.ci.layout.setRowStretchFactor(2, 1)

        # colours: _color_chart
        self.orig_item = self.p1.plot([], [], symbol="o", symbolSize=4, symbolPen=None)
        self.out_item = pg.ScatterPlotItem(size=11, brush=None)
        self.p1.addItem(self.out_item)
        self.target_item = self.p1.plot([], [])
        self.result_item = self.p1.plot([], [])
        self.ev_item = self.p2.plot([], [], fillLevel=0)
        self.zero_line = self.p2.addLine(y=0)
        self.cursor1 = pg.InfiniteLine(angle=90, movable=True)
        self.cursor2 = pg.InfiniteLine(angle=90, movable=True)
        for p, c in ((self.p1, self.cursor1), (self.p2, self.cursor2)):
            c.setZValue(25)
            p.addItem(c, ignoreBounds=True)
            c.sigPositionChanged.connect(self._cursor_dragged)
        self.glw.scene().sigMouseClicked.connect(self._chart_clicked)
        self._hover = pg.SignalProxy(self.glw.scene().sigMouseMoved, rateLimit=30, slot=self._chart_hover)
        v.addWidget(self.glw, 1)
        hint = QLabel("Double-click the chart: add an anchor  ·  drag an anchor: set the brightness there  ·  "
                      "right-click an anchor: delete it  ·  click: go to a frame  ·  scroll: zoom")
        hint.setWordWrap(True)
        hint.setObjectName("hint")
        v.addWidget(hint)
        return w

    def _build_preview(self):
        w = QWidget()
        v = QVBoxLayout(w)
        v.setContentsMargins(0, 4, 0, 0)
        self.view = CompareView()
        self.view.set_mode(str(self.qs.value("preview", "side")))
        v.addWidget(self.view, 1)
        ctl = QHBoxLayout()
        self.btn_back = QPushButton()
        self.btn_back.clicked.connect(lambda: self.set_frame(self.cur - 1))
        self.btn_back.setToolTip("One frame back (Left)")
        self.btn_play = QPushButton(" Play")
        self.btn_play.setToolTip("Play the preview at the output frame rate (Space)")
        self.btn_play.clicked.connect(self.toggle_play)
        self.btn_fwd = QPushButton()
        self.btn_fwd.clicked.connect(lambda: self.set_frame(self.cur + 1))
        self.btn_fwd.setToolTip("One frame on (Right)")
        self.frame_slider = QSlider(Qt.Orientation.Horizontal)
        self.frame_slider.valueChanged.connect(lambda v_: self.set_frame(v_, from_slider=True))
        self.chk_loop = QCheckBox("Loop")
        self.chk_loop.setChecked(True)
        self.frame_lbl = QLabel("")
        self.frame_lbl.setMinimumWidth(76)
        self.mode_combo = QComboBox()
        for k, t in MODES.items():
            self.mode_combo.addItem(t, k)
        self.mode_combo.setCurrentIndex(self.mode_combo.findData(self.view.mode))
        self.mode_combo.setToolTip("How the original and the corrected frame are shown")
        self.mode_combo.currentIndexChanged.connect(lambda _: self.view.set_mode(self.mode_combo.currentData()))
        for wd in (self.btn_back, self.btn_play, self.btn_fwd):
            ctl.addWidget(wd)
        ctl.addWidget(self.frame_slider, 1)
        ctl.addWidget(self.frame_lbl)
        ctl.addWidget(self.chk_loop)
        ctl.addWidget(self.mode_combo)
        v.addLayout(ctl)
        return w

    def _mode_changed(self, mode: str):
        self.mode_combo.setCurrentIndex(self.mode_combo.findData(mode))
        self.mode_actions[mode].setChecked(True)
        self.qs.setValue("preview", mode)

    def _build_controls(self):
        panel = QWidget()
        v = QVBoxLayout(panel)
        v.setContentsMargins(4, 0, 4, 0)

        # 1. checks
        g1 = QGroupBox("1  Checks")
        f1 = QFormLayout(g1)
        self.ratio_combo = narrow_combo()
        self.ratio_combo.addItems(E.RATIO_PRESETS)
        self.ratio_combo.currentIndexChanged.connect(self._ratio_changed)
        self.order_combo = narrow_combo()
        self.order_combo.addItems(["File name", "Capture time (EXIF)"])
        self.order_combo.currentIndexChanged.connect(self._order_changed)
        self.check_lbl = QLabel("-")
        self.btn_checks = QToolButton()
        self.btn_checks.setObjectName("more")
        self.btn_checks.setCheckable(True)
        self.btn_checks.setCursor(Qt.CursorShape.PointingHandCursor)
        self.btn_checks.toggled.connect(self._show_check_list)
        check_row = QHBoxLayout()
        check_row.addWidget(self.check_lbl, 1)
        check_row.addWidget(self.btn_checks)
        self.check_list = QListWidget()
        self.check_list.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        self.check_list.setSizePolicy(QSizePolicy.Policy.Ignored, QSizePolicy.Policy.Fixed)
        f1.addRow("Target aspect ratio", self.ratio_combo)
        f1.addRow("Frame order", self.order_combo)
        f1.addRow(check_row)
        f1.addRow(self.check_list)
        v.addWidget(g1)

        # 2. curve
        g2 = QGroupBox("2  Target brightness curve")
        f2 = QFormLayout(g2)
        self.dir_combo = narrow_combo()
        for k, t in E.DIRECTIONS.items():
            self.dir_combo.addItem(t, k)
        self.dir_combo.setToolTip("Which way the light is going overall. Auto looks at the start and end of the clip.")
        self.sl_smooth = SliderRow(5, 2000, 120, lambda x: f"~{x:.0f} fr ({x / max(self._fps(), 1):.1f} s)",
                                   log_scale=True,
                                   tip="Brightness changes faster than about this many frames are treated as flicker.\n"
                                       "Larger = smoother target curve.")
        self.sl_mono = SliderRow(0, 100, 50, lambda x: "off" if x < 0.5 else f"{x:.0f}",
                                 tip="Penalty for the target reversing direction (e.g. brightening during a sunset\n"
                                     "because a cloud moved). 0 = follow the light freely, 100 = strictly one-way.")
        self.sl_out = SliderRow(0, 100, 50, lambda x: "off" if x < 0.5 else f"{x:.0f}",
                                tip="How strongly single odd frames (exposure jumps, flashes) are ignored when\n"
                                    "fitting the curve. Ignored frames are circled in red.")
        self.sl_strength = SliderRow(0, 100, 100, lambda x: f"{x:.0f} %",
                                     tip="How much of the correction is applied. 100 % puts every frame on the target.")
        self.max_ev = QDoubleSpinBox()
        self.max_ev.setRange(0.1, 4.0)
        self.max_ev.setSingleStep(0.1)
        self.max_ev.setValue(1.0)
        self.max_ev.setSuffix(" EV")
        self.max_ev.setToolTip("Largest exposure change applied to any frame.")
        self.method_combo = narrow_combo()
        for k, t in E.METHODS.items():
            self.method_combo.addItem(t, k)
        f2.addRow("Trend", self.dir_combo)
        f2.addRow("Smoothness", self.sl_smooth)
        f2.addRow("Keep monotonic", self.sl_mono)
        f2.addRow("Ignore outliers", self.sl_out)
        f2.addRow("Strength", self.sl_strength)
        self.more_curve = MoreButton(f2, [self.max_ev, self.method_combo])
        f2.addRow(self.more_curve)
        f2.addRow("Max correction", self.max_ev)
        f2.addRow("Method", self.method_combo)
        row = QHBoxLayout()
        b1 = QPushButton("Clear anchors")
        b1.setToolTip("Edit > Undo brings them back")
        b1.clicked.connect(self.clear_anchors)
        b2 = QPushButton("Reset curve")
        b2.clicked.connect(self.reset_curve)
        row.addWidget(b1)
        row.addWidget(b2)
        f2.addRow(row)
        for wd in (self.sl_smooth, self.sl_mono, self.sl_out, self.sl_strength):
            wd.changed.connect(self._curve_changed)
        self.dir_combo.currentIndexChanged.connect(self._curve_changed)
        self.method_combo.currentIndexChanged.connect(self._curve_changed)
        self.max_ev.valueChanged.connect(self._curve_changed)
        self.curve_group = g2
        v.addWidget(g2)

        # 3. output
        g3 = QGroupBox("3  Output")
        f3 = QFormLayout(g3)
        self.out_edit = QLineEdit()
        self.out_edit.setPlaceholderText("Video file")
        self.out_edit.setAcceptDrops(False)
        self.out_edit.textEdited.connect(self._out_edited)
        self.out_edit.textChanged.connect(self._show_out_end)
        self.btn_out = QPushButton("Choose...")
        self.btn_out.clicked.connect(self.browse_output)
        out_row = QHBoxLayout()
        out_row.addWidget(self.out_edit, 1)
        out_row.addWidget(self.btn_out)
        f3.addRow("Save as", out_row)
        self.fps = FpsSpin()
        self.fps.setRange(1, 240)
        self.fps.setDecimals(3)
        self.fps.setValue(30)
        self.fps.setSuffix(" fps")
        self.size_combo = narrow_combo()
        for label, w_, h_ in E.SIZE_PRESETS:
            self.size_combo.addItem(label, (w_, h_))
        self.size_combo.addItem("Custom", None)
        cw = QWidget()
        cl = QHBoxLayout(cw)
        cl.setContentsMargins(0, 0, 0, 0)
        self.cw_spin = QSpinBox()
        self.ch_spin = QSpinBox()
        for s, val in ((self.cw_spin, 3840), (self.ch_spin, 2160)):
            s.setRange(16, 16384)
            s.setSingleStep(2)
            s.setValue(val)
        cl.addWidget(self.cw_spin)
        cl.addWidget(QLabel("x"))
        cl.addWidget(self.ch_spin)
        self.custom_row = cw
        self.fit_combo = narrow_combo()
        for k, t in E.FIT_MODES.items():
            self.fit_combo.addItem(t, k)
        self.codec_combo = narrow_combo()
        for k, (t, _) in E.CODECS.items():
            self.codec_combo.addItem(t, k)
        self.crf = QSpinBox()
        self.crf.setRange(0, 51)
        self.crf.setValue(16)
        self.crf.setToolTip("Lower = higher quality, bigger file. 14-18 is visually lossless.")
        self.preset_combo = narrow_combo()
        self.preset_combo.addItems(E.PRESETS)
        self.preset_combo.setCurrentText("veryfast")
        self.preset_combo.setToolTip("Slower presets make smaller files at the same quality.")
        self.chk_frames = QCheckBox("Also save corrected frames (JPEG)")
        self.workers = QSpinBox()
        self.workers.setRange(0, 64)
        self.workers.setSpecialValueText("Auto")
        f3.addRow("Frame rate", self.fps)
        f3.addRow("Resolution", self.size_combo)
        f3.addRow("Custom size", cw)
        f3.addRow("Format", self.codec_combo)
        f3.addRow("Quality (CRF)", self.crf)
        self.more_output = MoreButton(f3, [self.fit_combo, self.preset_combo, self.workers, self.chk_frames])
        f3.addRow(self.more_output)
        f3.addRow("If aspect differs", self.fit_combo)
        f3.addRow("Encoder speed", self.preset_combo)
        f3.addRow(self.chk_frames)
        f3.addRow("Threads", self.workers)
        for sig in (self.fps.valueChanged, self.size_combo.currentIndexChanged, self.cw_spin.valueChanged,
                    self.ch_spin.valueChanged, self.fit_combo.currentIndexChanged, self.codec_combo.currentIndexChanged,
                    self.crf.valueChanged, self.preset_combo.currentIndexChanged, self.chk_frames.toggled,
                    self.workers.valueChanged):
            sig.connect(self._output_changed)
        self.output_form = f3
        self.output_group = g3
        v.addWidget(g3)
        v.addStretch(1)
        self._update_output_widgets()
        self._update_more()

        scroll = QScrollArea()
        scroll.setObjectName("settings")
        scroll.setWidgetResizable(True)
        scroll.setWidget(panel)
        scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)

        # always in view below the settings: the summary, and Render or the running task
        foot = QWidget()
        fl = QVBoxLayout(foot)
        fl.setContentsMargins(8, 4, 8, 2)
        self.stats_lbl = flexible(QLabel(""))
        self.stats_lbl.setTextFormat(Qt.TextFormat.RichText)
        self.btn_render = QPushButton("Render video")
        self.btn_render.setObjectName("primary")
        self.btn_render.setToolTip("Ctrl+R")
        self.btn_render.clicked.connect(self.start_render)
        self.progress = QProgressBar()
        self.progress.setTextVisible(True)
        self.btn_cancel = QPushButton("Cancel")
        self.btn_cancel.clicked.connect(self.cancel_task)
        row = QHBoxLayout()
        row.addWidget(self.btn_render, 1)
        row.addWidget(self.progress, 1)
        row.addWidget(self.btn_cancel)
        fl.addWidget(self.stats_lbl)
        fl.addLayout(row)

        side = QWidget()
        sl = QVBoxLayout(side)
        sl.setContentsMargins(0, 0, 0, 0)
        sl.addWidget(scroll, 1)
        sl.addWidget(foot)
        side.setMinimumWidth(370)
        return side

    def _update_more(self):
        """Tell when a hidden setting is not at its default."""
        c, o = self.get_curve(), self.get_output()
        dc, do = E.CurveParams(), E.OutputParams()
        self.more_curve.set_changed((c.max_ev, c.method) != (dc.max_ev, dc.method))
        self.more_output.set_changed((o.fit, o.preset, o.workers, o.save_frames) !=
                                     (do.fit, do.preset, do.workers, do.save_frames))

    def _show_out_end(self, text: str):
        """The end of the path, with the file's name, matters most."""
        self.out_edit.setToolTip(text)
        if not self.out_edit.hasFocus():
            self.out_edit.setCursorPosition(len(text))

    # ---------------------------------------------------------------- parameter plumbing
    def _fps(self) -> float:
        return float(self.fps.value()) if hasattr(self, "fps") else 30.0

    def get_curve(self) -> E.CurveParams:
        return E.CurveParams(
            smooth_frames=round(self.sl_smooth.value(), 1), direction=self.dir_combo.currentData(),
            monotonic=round(self.sl_mono.value(), 1), outliers=round(self.sl_out.value(), 1),
            strength=round(self.sl_strength.value(), 1), max_ev=self.max_ev.value(),
            method=self.method_combo.currentData(),
            anchors=sorted([[int(round(a.pos().x())), round(float(a.pos().y()), 3)] for a in self.anchor_items]))

    def set_curve(self, p: E.CurveParams):
        widgets = (self.sl_smooth, self.sl_mono, self.sl_out, self.sl_strength, self.dir_combo,
                   self.method_combo, self.max_ev)
        for w_ in widgets:
            w_.blockSignals(True)
        self.sl_smooth.setValue(p.smooth_frames)
        self.sl_mono.setValue(p.monotonic)
        self.sl_out.setValue(p.outliers)
        self.sl_strength.setValue(p.strength)
        self.max_ev.setValue(p.max_ev)
        i = self.dir_combo.findData(p.direction)
        self.dir_combo.setCurrentIndex(max(i, 0))
        i = self.method_combo.findData(p.method)
        self.method_combo.setCurrentIndex(max(i, 0))
        for w_ in widgets:
            w_.blockSignals(False)
        for a in list(self.anchor_items):
            self.p1.removeItem(a)
        self.anchor_items = []
        for fr, y in p.anchors:
            self._make_anchor(int(fr), float(y))

    def get_output(self) -> E.OutputParams:
        data = self.size_combo.currentData()
        w_, h_ = data if data else (self.cw_spin.value(), self.ch_spin.value())
        return E.OutputParams(path=self.out_edit.text().strip().strip('"'), fps=self.fps.value(),
                              width=int(w_) // 2 * 2, height=int(h_) // 2 * 2, fit=self.fit_combo.currentData(),
                              codec=self.codec_combo.currentData(), crf=self.crf.value(),
                              preset=self.preset_combo.currentText(), save_frames=self.chk_frames.isChecked(),
                              workers=self.workers.value())

    def set_output(self, o: E.OutputParams):
        widgets = (self.fps, self.size_combo, self.cw_spin, self.ch_spin, self.fit_combo, self.codec_combo,
                   self.crf, self.preset_combo, self.chk_frames, self.workers)
        for w_ in widgets:
            w_.blockSignals(True)
        self.fps.setValue(o.fps)
        idx = next((i for i in range(self.size_combo.count())
                    if self.size_combo.itemData(i) == (o.width, o.height)), self.size_combo.count() - 1)
        self.size_combo.setCurrentIndex(idx)
        self.cw_spin.setValue(o.width)
        self.ch_spin.setValue(o.height)
        self.fit_combo.setCurrentIndex(max(self.fit_combo.findData(o.fit), 0))
        self.codec_combo.setCurrentIndex(max(self.codec_combo.findData(o.codec), 0))
        self.crf.setValue(o.crf)
        self.preset_combo.setCurrentText(o.preset)
        self.chk_frames.setChecked(o.save_frames)
        self.workers.setValue(o.workers)
        for w_ in widgets:
            w_.blockSignals(False)
        if o.path:
            self.out_edit.setText(o.path)
        self._update_output_widgets()

    def _update_output_widgets(self):
        custom = self.size_combo.currentData() is None
        self.output_form.setRowVisible(self.custom_row, custom)
        prores = self.codec_combo.currentData() == "prores"
        self.crf.setEnabled(not prores)
        self.preset_combo.setEnabled(not prores)
        self.sl_smooth.refresh_label()

    def _curve_changed(self, *_):
        self._update_more()
        self._history_timer.start()
        self._fit_timer.start()
        self._save_timer.start()

    def _output_changed(self, *_):
        self._update_output_widgets()
        self._update_more()
        o = self.get_output()
        if self.folder and self._out_auto:
            self.out_edit.setText(E.default_output_path(self.folder, o))
        elif o.path:
            ext = E.CODECS[o.codec][1]
            p = Path(o.path)
            if p.suffix.lower() != ext:
                self.out_edit.setText(str(p.with_suffix(ext)))
        if self._play_timer.isActive():
            self._play_timer.setInterval(int(1000 / self._fps()))
        self.update_stats()
        self._save_timer.start()

    def _out_edited(self, *_):
        self._out_auto = False
        self._save_timer.start()

    def reset_curve(self):
        self.set_curve(E.CurveParams())
        self._curve_changed()

    # ---------------------------------------------------------------- folder / analysis
    def browse_input(self):
        start = self.folder or self.qs.value("last_folder", "") or str(Path.home())
        d = QFileDialog.getExistingDirectory(self, "Choose the image-sequence folder", start)
        if d:
            self.open_folder(d)

    def browse_output(self):
        o = self.get_output()
        ext = E.CODECS[o.codec][1]
        start = o.path or (E.default_output_path(self.folder, o) if self.folder else str(Path.home()))
        p, _ = QFileDialog.getSaveFileName(self, "Save video as", start, f"Video (*{ext})")
        if p:
            if not p.lower().endswith(ext):
                p += ext
            self.out_edit.setText(p)
            self._out_auto = False
            self._save_timer.start()

    def open_folder(self, path):
        path = (path or "").strip().strip('"')
        if self._task:
            return
        if not path or not os.path.isdir(path):
            QMessageBox.warning(self, APP, f"Folder not found:\n{path}")
            if path in self.recent():
                self._set_recent([d for d in self.recent() if d != path])
                self._fill_recent()
            return
        self.stop_play()
        new_folder = str(Path(path))
        if new_folder != self.folder:
            self.cur = 0
        self.folder = new_folder
        self.in_edit.setText(self.folder)
        self.qs.setValue("last_folder", self.folder)
        self._set_recent([self.folder] + [d for d in self.recent() if d != self.folder])
        self._fill_recent()
        self.pages.setCurrentIndex(1)
        self.setWindowTitle(f"{self._short_name(self.folder)} - {APP}".replace("&&", "&"))
        saved = E.load_settings(self.folder)
        if saved:
            curve, out, extra = saved
            self.set_curve(curve)
            self.set_output(out)
            self._out_auto = bool(extra.get("out_auto", True))
            for combo, key in ((self.ratio_combo, "ratio"), (self.order_combo, "order")):
                if extra.get(key) is not None:
                    combo.blockSignals(True)
                    if key == "order":
                        combo.setCurrentIndex(1 if extra[key] == "time" else 0)
                    else:
                        combo.setCurrentText(extra[key])
                    combo.blockSignals(False)
        else:
            self.set_curve(E.CurveParams())
            self._out_auto = True
        if self._out_auto or not self.out_edit.text().strip():
            self._out_auto = True
            self.out_edit.setText(E.default_output_path(self.folder, self.get_output()))
        self._update_more()

        folder = self.folder
        ratio = self.ratio_combo.currentText()
        order = "time" if self.order_combo.currentIndex() == 1 else "name"

        def job(progress, cancel):
            progress(0, 0, "Reading image headers...")
            frames = E.scan_folder(folder, order)
            checks = E.run_checks(frames, ratio)
            if not any(not f.error for f in frames):
                return frames, checks, None
            return frames, checks, E.analyze(folder, frames, progress, cancel)

        self.run_task("Analyzing", job, self._analysis_done)

    def _analysis_done(self, res):
        frames, checks, an = res
        old = self.analysis
        self.frames, self.checks, self.analysis = frames, checks, an
        if old is not None and old is not an:
            old.close()
        self.show_checks()
        if an is None or not an.frames:
            self.fit = None
            self.clear_chart()
            self.status("No usable images in this folder.")
            return
        n = len(an.frames)
        self.frame_slider.blockSignals(True)
        self.frame_slider.setRange(0, n - 1)
        self.frame_slider.blockSignals(False)
        self.cur = min(self.cur, n - 1)
        self._history = [self.get_curve()]
        self._history_at = 0
        self._update_undo()
        self.orig_item.setSymbol("o" if n <= 3000 else None)
        self.refit()
        self.fit_view()
        self.set_frame(self.cur, force=True)
        msg = f"Analyzed {n} frames in {Path(self.folder).name}."
        problems = [c for c in checks if c.status == "fail"]
        if problems:
            msg += "  Some checks failed - see the Checks panel."
        self.status(msg)
        if an.failed:
            QMessageBox.warning(self, APP, "These frames could not be decoded and were left out:\n\n" +
                                "\n".join(f"{nm}: {er}" for nm, er in an.failed[:20]))

    def show_checks(self):
        self.check_list.clear()
        icons = {"pass": ("✓", self.c["ok"]), "warn": ("!", self.c["warn"]), "fail": ("✕", self.c["fail"])}
        extra = []
        if self.analysis is not None:
            if self.analysis.truncated:
                extra.append(E.Check("Truncated files", "warn",
                                     f"{len(self.analysis.truncated)} JPEG(s) look incomplete",
                                     self.analysis.truncated[:50]))
            if self.analysis.failed:
                extra.append(E.Check("Decode", "fail", f"{len(self.analysis.failed)} frame(s) could not be decoded",
                                     [f"{a}: {b}" for a, b in self.analysis.failed[:50]]))
        checks = list(self.checks) + extra
        for c in checks:
            sym, col = icons.get(c.status, ("?", self.c["text"]))
            it = QListWidgetItem(f"{sym}  {c.name}: {c.message}")
            it.setForeground(pg.mkColor(col))
            it.setToolTip("\n".join([c.message] + c.details))
            self.check_list.addItem(it)
        bad = sum(c.status != "pass" for c in checks)
        worst = "fail" if any(c.status == "fail" for c in checks) else "warn" if bad else "pass"
        text = (f"{bad} of {len(checks)} checks need a look" if bad > 1 else "1 check needs a look") if bad else \
            f"All {len(checks)} checks passed"
        self.check_lbl.setText(f'<b style="color:{icons[worst][1]}">{icons[worst][0]}&nbsp; {text}</b>' if checks else "-")
        self.btn_checks.setVisible(bool(checks))
        self.btn_checks.setChecked(bad > 0)
        self._show_check_list()

    def _show_check_list(self, *_):
        on = self.btn_checks.isChecked()
        self.btn_checks.setText("Hide" if on else "Show")
        rows = min(self.check_list.count(), 9)
        self.check_list.setFixedHeight(rows * max(self.check_list.sizeHintForRow(0), 16) + 2 * self.check_list.frameWidth())
        self.check_list.setVisible(on and rows > 0)

    def _ratio_changed(self, *_):
        if self.frames:
            self.checks = E.run_checks(self.frames, self.ratio_combo.currentText())
            self.show_checks()
        self._save_timer.start()

    def _order_changed(self, *_):
        self._save_timer.start()
        if self.folder and not self._task:
            self.save_project()
            self.open_folder(self.folder)

    # ---------------------------------------------------------------- fitting + chart
    def refit(self):
        if self.analysis is None or not self.analysis.frames:
            return
        self.fit = E.fit_target(self.analysis.means, self.get_curve(), self.analysis.hist)
        self.update_chart()
        self.update_stats()
        self.show_frame(self.cur)

    def clear_chart(self):
        for it in (self.orig_item, self.target_item, self.result_item, self.ev_item):
            it.setData([], [])
        self.out_item.setData([], [])
        self.view.set_images(None, None)
        self.stats_lbl.setText("")

    def update_chart(self):
        f = self.fit
        x = np.arange(len(f.original))
        self.orig_item.setData(x, f.original)
        self.target_item.setData(x, f.target)
        show_result = float(np.max(np.abs(f.result - f.target))) > 0.05
        self.result_item.setData(x, f.result) if show_result else self.result_item.setData([], [])
        if show_result != self._result_shown:
            self._result_shown = show_result
            self._update_key()
        o = f.weight < 0.5
        self.out_item.setData(x[o], f.original[o])
        self.ev_item.setData(x, f.ev)

    def fit_view(self):
        if self.fit is None:
            return
        n = len(self.fit.original)
        lo = float(min(self.fit.original.min(), self.fit.target.min()))
        hi = float(max(self.fit.original.max(), self.fit.target.max()))
        pad = max(1.0, 0.08 * (hi - lo))
        self.p1.setXRange(-0.5, n - 0.5, padding=0.01)
        self.p1.setYRange(lo - pad, hi + pad, padding=0)
        m = max(0.05, float(np.max(np.abs(self.fit.ev))) * 1.15)
        self.p2.setYRange(-m, m, padding=0)

    def update_stats(self):
        f = self.fit
        if f is None:
            return
        n = len(f.original)
        fps = self._fps()
        before, after = f.jumpiness(f.original), f.jumpiness(f.result)
        ratio = before / after if after > 1e-9 else float("inf")
        auto = " (auto)" if self.dir_combo.currentData() == "auto" else ""
        dir_txt = {"down": "getting darker", "up": "getting brighter", "none": "no direction"}[f.direction]
        n_out = int(np.sum(f.weight < 0.5))
        self.stats_lbl.setText(
            f"<b>{n}</b> frames, <b>{n / fps:.1f} s</b> at {fps:g} fps  ·  {dir_txt}{auto}<br>"
            f"Flicker <b>{before:.2f} → {after:.3f}</b> ({ratio:.0f}x smoother)  ·  "
            f"{f.ev.min():+.2f} to {f.ev.max():+.2f} EV<br>"
            f"Outliers ignored: {n_out}  ·  anchors: {len(self.anchor_items)}")
        self.stats_lbl.setToolTip("Flicker: the average change of brightness from one frame to the next")

    # ---------------------------------------------------------------- chart interaction
    def _frame_at(self, x) -> int:
        n = len(self.analysis.frames) if self.analysis else 1
        return int(np.clip(round(x), 0, n - 1))

    def _chart_clicked(self, ev):
        if self.analysis is None or ev.isAccepted():
            return
        pos = ev.scenePos()
        for plot in (self.p1, self.p2):
            if plot.vb.sceneBoundingRect().contains(pos):
                pt = plot.vb.mapSceneToView(pos)
                fr = self._frame_at(pt.x())
                if ev.button() == Qt.MouseButton.LeftButton:
                    if ev.double() and plot is self.p1:
                        self.add_anchor(fr, float(pt.y()))
                    else:
                        self.set_frame(fr)
                return

    def _chart_hover(self, evt):
        if self.fit is None:
            return
        pos = evt[0]
        for plot in (self.p1, self.p2):
            if plot.vb.sceneBoundingRect().contains(pos):
                self.info_lbl.setText(self._frame_info(self._frame_at(plot.vb.mapSceneToView(pos).x())))
                return

    def _frame_info(self, i: int) -> str:
        f = self.fit
        name = self.analysis.frames[i].name
        s = (f"Frame {i}  ·  {name}  ·  brightness {f.original[i]:.1f} → {f.result[i]:.1f} "
             f"(target {f.target[i]:.1f}, {f.ev[i]:+.2f} EV)")
        if f.weight[i] < 0.5:
            s += "  ·  ignored as an outlier"
        return s

    def _make_anchor(self, fr, y):
        a = AnchorItem(self, fr, y)
        self.p1.addItem(a)
        self.anchor_items.append(a)
        return a

    def add_anchor(self, fr, y):
        for a in list(self.anchor_items):          # one anchor per frame
            if int(round(a.pos().x())) == fr:
                self.p1.removeItem(a)
                self.anchor_items.remove(a)
        self._make_anchor(fr, y)
        self._curve_changed()

    def anchor_moved(self, item, final):
        if self.analysis is None:
            return
        if final:
            fr = self._frame_at(item.pos().x())
            for a in list(self.anchor_items):
                if a is not item and int(round(a.pos().x())) == fr:
                    self.p1.removeItem(a)
                    self.anchor_items.remove(a)
            item.blockSignals(True)
            item.setPos(fr, item.pos().y())
            item.blockSignals(False)
            self._history_timer.start()
            self._save_timer.start()
        self._fit_timer.start(0 if not final else 1)

    def remove_anchor(self, item):
        if item in self.anchor_items:
            self.p1.removeItem(item)
            self.anchor_items.remove(item)
            self._curve_changed()

    def clear_anchors(self):
        for a in list(self.anchor_items):
            self.p1.removeItem(a)
        self.anchor_items = []
        self._curve_changed()

    def _cursor_dragged(self, line):
        if self._syncing or self.analysis is None:
            return
        self.set_frame(self._frame_at(line.value()))

    # ---------------------------------------------------------------- preview
    def set_frame(self, i, from_slider=False, force=False):
        if self.analysis is None or not self.analysis.frames:
            return
        i = self._frame_at(i)
        if i == self.cur and not force and not from_slider:
            self._sync_cursor(i)
            return
        self.cur = i
        self._sync_cursor(i)
        if not from_slider:
            self.frame_slider.blockSignals(True)
            self.frame_slider.setValue(i)
            self.frame_slider.blockSignals(False)
        self.show_frame(i)

    def _sync_cursor(self, i):
        self._syncing = True
        self.cursor1.setValue(i)
        self.cursor2.setValue(i)
        self._syncing = False

    def show_frame(self, i):
        if self.analysis is None or self.fit is None or not self.analysis.frames:
            return
        i = self._frame_at(i)
        try:
            img = self.analysis.thumb(i)
        except Exception:
            return
        self.view.set_images(img, E.apply_correction(img, self.fit.param[i], self.fit.method))
        self.frame_lbl.setText(f"{i} / {len(self.analysis.frames) - 1}")
        self.info_lbl.setText(self._frame_info(i))

    def toggle_play(self):
        if self._play_timer.isActive():
            self.stop_play()
        elif self.analysis is not None and self.analysis.frames:
            if self.cur >= len(self.analysis.frames) - 1:
                self.set_frame(0)
            self._play_timer.start(int(1000 / self._fps()))
            self.btn_play.setText(" Pause")
            self._set_icons()

    def stop_play(self):
        self._play_timer.stop()
        self.btn_play.setText(" Play")
        self._set_icons()

    def _play_tick(self):
        n = len(self.analysis.frames) if self.analysis else 0
        if not n:
            return self.stop_play()
        nxt = self.cur + 1
        if nxt >= n:
            if not self.chk_loop.isChecked():
                return self.stop_play()
            nxt = 0
        self.set_frame(nxt)

    # ---------------------------------------------------------------- render
    def start_render(self):
        if self._task:
            return
        if self.analysis is None or self.fit is None:
            QMessageBox.information(self, APP, "Choose and analyze an input folder first.")
            return
        self._fit_timer.stop()
        self.refit()
        out = self.get_output()
        if not out.path:
            self.browse_output()
            out = self.get_output()
            if not out.path:
                return
        ext = E.CODECS[out.codec][1]
        if Path(out.path).suffix.lower() != ext:
            out.path = str(Path(out.path).with_suffix(ext))
            self.out_edit.setText(out.path)
        if os.path.exists(out.path) and QMessageBox.question(
                self, APP, f"{Path(out.path).name} already exists. Replace it?") != QMessageBox.StandardButton.Yes:
            return
        failing = [c for c in self.checks if c.status == "fail"]
        if failing and QMessageBox.question(
                self, APP, "Some checks failed:\n\n" + "\n".join(f"- {c.name}: {c.message}" for c in failing) +
                           "\n\nRender anyway?") != QMessageBox.StandardButton.Yes:
            return
        self.stop_play()
        self.save_project()
        analysis, fit, t0 = self.analysis, self.fit, time.time()
        curve, order = self.get_curve(), "time" if self.order_combo.currentIndex() == 1 else "name"
        self.run_task("Rendering",
                      lambda progress, cancel: E.render(analysis, fit, out, progress, cancel, curve, order),
                      lambda res: self._render_done(res, t0))

    def _render_done(self, res, t0):
        path = res.path
        png = Path(path).with_name(Path(path).stem + "_brightness.png")
        self.export_chart(str(png))
        if png.exists():
            E.add_sidecar_files(path, brightness_chart=png.name)
        took = fmt_time(time.time() - t0)
        self.status(f"Saved {path}  ({took})")
        box = QMessageBox(self)
        box.setWindowTitle(APP)
        box.setIcon(QMessageBox.Icon.Information)
        warn = ""
        if res.replaced:
            warn = (f"<br><br><b>{len(res.replaced)} frame(s) could not be read</b> and were replaced by the "
                    f"previous frame: " + ", ".join(n for n, _ in res.replaced[:10]))
            log("render replaced frames: " + "; ".join(f"{n}: {e}" for n, e in res.replaced))
        box.setText(f"<b>Video saved</b> in {took}<br>{path}<br><br>"
                    f"Also saved next to it: brightness chart (.png), per-frame data (.csv) and the render "
                    f"settings (.tls.json)." + warn)
        b_play = box.addButton("Play video", QMessageBox.ButtonRole.ActionRole)
        b_dir = box.addButton("Open folder", QMessageBox.ButtonRole.ActionRole)
        box.addButton(QMessageBox.StandardButton.Close)
        box.exec()
        if box.clickedButton() is b_play:
            QDesktopServices.openUrl(QUrl.fromLocalFile(path))
        elif box.clickedButton() is b_dir:
            QDesktopServices.openUrl(QUrl.fromLocalFile(str(Path(path).parent)))

    def export_chart(self, path=None):
        if self.fit is None:
            return
        if not path:
            start = str(Path(self.get_output().path or Path.home()).with_suffix("")) + "_brightness.png"
            path, _ = QFileDialog.getSaveFileName(self, "Export chart", start, "PNG image (*.png)")
            if not path:
                return
        ranges = [p.vb.viewRange() for p in (self.p1, self.p2)]
        try:                                # always the light colours: the picture is for documents
            self._color_chart(T.LIGHT)
            self.fit_view()
            ex = pg.exporters.ImageExporter(self.glw.ci)
            ex.parameters()["width"] = 1800
            ex.export(path)
        except Exception as e:
            log(f"chart export failed: {e}")
        finally:
            self._color_chart(self.c)
            for p, (xr, yr) in zip((self.p1, self.p2), ranges):
                p.setRange(xRange=xr, yRange=yr, padding=0)

    # ---------------------------------------------------------------- background tasks
    def run_task(self, label, fn, on_done):
        bridge = TaskBridge()
        cancel = threading.Event()
        self._task = (bridge, cancel, label, time.time())
        bridge.progress.connect(self._task_progress)
        bridge.finished.connect(lambda res: self._task_finished(res, on_done))
        bridge.failed.connect(self._task_failed)

        def runner():
            try:
                bridge.finished.emit(fn(bridge.progress.emit, cancel))
            except E.Cancelled:
                bridge.failed.emit("Cancelled.", True)
            except Exception as e:
                log(f"{label} failed:\n{traceback.format_exc()}")
                bridge.failed.emit(str(e) or e.__class__.__name__, False)

        self._set_busy(True)
        self.progress.setRange(0, 0)
        self.status(f"{label}...")
        th = threading.Thread(target=runner, daemon=True, name=f"task-{label}")
        self._task_thread = th
        th.start()

    def _task_progress(self, i, n, msg):
        if not self._task:
            return
        label, t0 = self._task[2], self._task[3]
        if n <= 0:
            self.progress.setRange(0, 0)
            self.status(f"{label}: {msg}")
            return
        self.progress.setRange(0, n)
        self.progress.setValue(i)
        el = time.time() - t0
        eta = f"  ·  {fmt_time(el / i * (n - i))} left" if i > 0 and i < n else ""
        self.setWindowTitle(f"{100 * i // n}% {label} - {APP}")
        self.status(f"{label}: {i}/{n}  {msg}{eta}")

    def _task_finished(self, res, on_done):
        self._task = None
        self._set_busy(False)
        try:
            on_done(res)
        except Exception as e:
            log(traceback.format_exc())
            QMessageBox.critical(self, APP, f"Error: {e}")

    def _task_failed(self, msg, cancelled):
        label = self._task[2] if self._task else "Task"
        self._task = None
        self._set_busy(False)
        if cancelled:
            self.status(f"{label} cancelled.")
        else:
            self.status(f"{label} failed: {msg.splitlines()[0] if msg else ''}")
            QMessageBox.critical(self, APP, f"{label} failed:\n\n{msg[:2000]}\n\nLog: {log_path()}")

    def cancel_task(self):
        if self._task:
            self._task[1].set()
            self.status("Cancelling...")

    def _set_busy(self, busy):
        for w_ in (self.btn_analyze, self.btn_render, self.btn_in, self.btn_out, self.in_edit, self.out_edit,
                   self.output_group, self.ratio_combo, self.order_combo, self.curve_group):
            w_.setEnabled(not busy)
        self.btn_render.setVisible(not busy)
        self.btn_cancel.setVisible(busy)
        self.progress.setVisible(busy)
        for a in (self.act_undo, self.act_redo):
            a.setEnabled(False)
        if not busy:
            self._update_undo()
            if self.folder:
                self.setWindowTitle(f"{self._short_name(self.folder)} - {APP}".replace("&&", "&"))

    def status(self, text):
        self.status_lbl.setText(text)

    # ---------------------------------------------------------------- persistence / misc
    def save_project(self):
        if not self.folder:
            return
        E.save_settings(self.folder, self.get_curve(), self.get_output(),
                        {"ratio": self.ratio_combo.currentText(),
                         "order": "time" if self.order_combo.currentIndex() == 1 else "name",
                         "out_auto": self._out_auto})

    def show_about(self):
        QMessageBox.about(self, APP, (
            f"<b>{APP} {E.VERSION}</b><br>Timelapse deflicker and video export.<br><br>"
            f'<a href="{HOMEPAGE}">{HOMEPAGE}</a><br>'
            "Released under the MIT licence. Bundled components (Qt, ffmpeg, ...) keep their own "
            "licences, see THIRD_PARTY_NOTICES.md.<br><br>"
            f"Log file: {log_path()}"))

    def show_help(self):
        QMessageBox.information(self, f"{APP} - how it works", (
            "<b>1. Analyze</b> measures the mean brightness of every frame (fast, cached in a "
            "<i>_timelapse_studio</i> folder inside the input folder, so re-opening is instant).<br><br>"
            "<b>2. Target curve</b> is the brightness each frame should have. It is fitted to the measured "
            "brightness with:<ul>"
            "<li><b>Smoothness</b> - changes faster than ~N frames are flicker and get removed.</li>"
            "<li><b>Keep monotonic</b> - penalises the curve for reversing direction (a cloud brightening "
            "a sunset). Small reversals stay possible; 100 makes it strictly one-way.</li>"
            "<li><b>Ignore outliers</b> - single odd frames stop pulling the curve (circled in red).</li>"
            "<li><b>Anchors</b> - double-click the chart to pin the brightness at a frame, drag to change it. "
            "Use them to keep the end of a sunset dark, or lift a dip. Edit > Undo takes a change back.</li></ul>"
            "<b>3. Correction</b> scales each frame so its brightness lands on the target. "
            "<i>Exposure gain</i> behaves like changing the shutter speed; <i>Midtones curve</i> never clips "
            "highlights. <b>Max correction</b> limits how far any frame is pushed.<br><br>"
            "<b>4. Render</b> resizes, corrects and streams frames straight into ffmpeg - no temporary files. "
            "A brightness chart (.png) and per-frame data (.csv) are saved next to the video.<br><br>"
            "Your settings and anchors are saved per folder automatically."))

    def closeEvent(self, ev):
        if self._task:
            if QMessageBox.question(self, APP, "A task is still running. Cancel it and quit?") != \
                    QMessageBox.StandardButton.Yes:
                ev.ignore()
                return
            self._task[1].set()
            self.status("Cancelling...")
            self.wait_for_task(60)
        if self.stack_window is not None and self.stack_window.isVisible() and not self.stack_window.close():
            ev.ignore()
            return
        self.stop_play()
        self.save_project()
        self.qs.setValue("geometry", self.saveGeometry())
        QGuiApplication.styleHints().colorSchemeChanged.disconnect(self._system_theme_changed)
        if self.analysis is not None:
            self.analysis.close()
        super().closeEvent(ev)

    def wait_for_task(self, timeout: float) -> bool:
        """Let a cancelled task stop cleanly (ffmpeg closed, partial file removed) before exiting."""
        th = getattr(self, "_task_thread", None)
        t0 = time.time()
        while th is not None and th.is_alive() and time.time() - t0 < timeout:
            QApplication.processEvents()
            th.join(0.05)
        return th is None or not th.is_alive()


def _excepthook(t, v, tb):
    text = "".join(traceback.format_exception(t, v, tb))
    log(text, logging.ERROR)
    try:
        QMessageBox.critical(None, APP, f"Unexpected error:\n{v}\n\nDetails: {log_path()}")
    except Exception:
        sys.__excepthook__(t, v, tb)


def make_app() -> QApplication:
    setup_logging(gui=True)
    app = QApplication.instance() or QApplication(sys.argv)
    app.setApplicationName(APP)
    app.setOrganizationName("TimelapseStudio")
    app.setApplicationVersion(E.VERSION)
    app.setStyle("Fusion")
    if ICON_PATH.exists():
        app.setWindowIcon(QIcon(str(ICON_PATH)))
    sys.excepthook = _excepthook
    return app


def run_gui(folder=None) -> int:
    app = make_app()
    log(f"{APP} {E.VERSION} starting (Python {sys.version.split()[0]}, {sys.platform})", logging.INFO)
    win = MainWindow(folder)
    win.show()
    code = app.exec()
    # Worker threads blocked on a slow or disconnected drive would keep the process alive with no window.
    # The window already cancelled its task (and waited); renders only ever leave a .partial file.
    stuck = [t.name for t in threading.enumerate() if t is not threading.main_thread() and t.is_alive()
             and not t.daemon]
    if stuck:
        log(f"exiting with {len(stuck)} background thread(s) still busy: {', '.join(stuck[:5])}")
        logging.shutdown()
        os._exit(code)
    return code


def gui_smoke_test(folder, timeout: float = 120.0) -> int:
    """Open the window on `folder`, wait for the analysis, render nothing, close. 0 = OK."""
    app = make_app()
    win = MainWindow(folder)
    win.show()
    t0 = time.time()
    while time.time() - t0 < timeout:
        app.processEvents()
        if win.analysis is not None and not win._task:
            break
        time.sleep(0.02)
    ok = win.fit is not None and len(win.analysis.frames) > 0
    if ok:
        win.add_anchor(1, float(win.fit.target[1]))
        win.refit()
        app.processEvents()
        ok = len(win.get_curve().anchors) == 1
    win.open_stacking()
    app.processEvents()
    if getattr(sys, "frozen", False) and win.stack_window.missing:
        print(win.stack_window.missing)
        ok = False
    win.close()
    app.processEvents()
    print(f"GUI smoke test: {'PASS' if ok else 'FAIL'}")
    return 0 if ok else 1
