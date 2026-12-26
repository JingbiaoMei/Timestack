"""The "Stack photos" window: many photos into one picture (see stacking.py).

    left  : the picture, and below it the photos in groups, each of which becomes one picture: for HDR its
            sets of exposures, otherwise all of them together
    right : what to make and how to save it; below, always in view, the button (while it works: its progress)
"""
from __future__ import annotations

import logging
import shutil
import tempfile
import threading
import time
import traceback
from pathlib import Path

from PySide6.QtCore import QRectF, QSettings, QSize, Qt, QUrl, Signal
from PySide6.QtGui import QColor, QDesktopServices, QIcon, QKeySequence, QPainter, QShortcut
from PySide6.QtWidgets import (
    QButtonGroup,
    QCheckBox,
    QComboBox,
    QFileDialog,
    QFormLayout,
    QGroupBox,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QLineEdit,
    QMainWindow,
    QMessageBox,
    QProgressBar,
    QPushButton,
    QRadioButton,
    QScrollArea,
    QSizePolicy,
    QSplitter,
    QTreeWidget,
    QTreeWidgetItem,
    QVBoxLayout,
    QWidget,
)

from . import engine as E
from . import stacking as S
from .compare import _pixmap
from .gui import APP, ICON_PATH, SliderRow, TaskBridge, flexible, fmt_time, log
from .paths import log_path, user_data_dir

ROLE = Qt.ItemDataRole.UserRole         # a photo's path, or a group's Group
CHECKED = Qt.CheckState.Checked
WAITING, WORKING = "Waiting", "Working..."


class Group:
    """Photos that become one picture."""

    def __init__(self, photos: list[Path], loose: bool = False):
        self.photos = photos
        self.loose = loose              # HDR: in no set, so not used
        self.result: S.Result | None = None
        self.picture: tuple[Path, int] | None = None        # a small copy of the result, and how to turn it


class PictureView(QWidget):
    """A picture on near-black, whole and centred."""

    def __init__(self):
        super().__init__()
        self._pix = self._scaled = None
        self.text = "Drop photos or a folder here"
        self.setSizePolicy(QSizePolicy.Policy.Ignored, QSizePolicy.Policy.Ignored)
        self.setMinimumSize(240, 160)

    def show_image(self, img) -> None:
        self._pix, self._scaled = (_pixmap(img) if img is not None else None), None
        self.update()

    def has_image(self) -> bool:
        return self._pix is not None

    def paintEvent(self, _):
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        p.setPen(Qt.PenStyle.NoPen)
        p.setBrush(QColor("#17181a"))
        p.drawRoundedRect(QRectF(self.rect()), 4, 4)
        if self._pix is None:
            p.setPen(QColor("#9aa0a6"))
            p.drawText(self.rect(), Qt.AlignmentFlag.AlignCenter, self.text)
            return
        dpr = self.devicePixelRatioF()
        size = self._pix.size().scaled(QSize(round(self.width() * dpr), round(self.height() * dpr)),
                                       Qt.AspectRatioMode.KeepAspectRatio)
        if self._scaled is None or self._scaled.size() != size:
            self._scaled = self._pix.scaled(size, Qt.AspectRatioMode.IgnoreAspectRatio,
                                            Qt.TransformationMode.SmoothTransformation)
        r = QRectF(0, 0, size.width() / dpr, size.height() / dpr)
        r.moveCenter(QRectF(self.rect()).center())
        p.drawPixmap(r, self._scaled, QRectF(self._scaled.rect()))


def _load(path: Path, orientation: int):
    return E._orient(E._decode_rgb(str(path), retries=1), orientation)


class StackWindow(QMainWindow):
    _seen = Signal(object, object)      # what was asked to be shown, its image or None

    def __init__(self, paths=()):
        super().__init__()
        self.setWindowTitle(f"Stack photos - {APP}")
        if ICON_PATH.exists():
            self.setWindowIcon(QIcon(str(ICON_PATH)))
        self.setAcceptDrops(True)
        self.setMinimumSize(860, 560)
        self.qs = QSettings(str(user_data_dir() / "settings.ini"), QSettings.Format.IniFormat)
        self.sources = []
        self.photos: list[Path] = []
        self.groups: list[Group] = []
        self._sets: list[list[Path]] | None = None          # found for these photos; None if not looked yet
        self._task = None
        self._thread = None
        self._wanted = None                                 # the photo or group to show next
        self._looking = False
        self._reader = None
        self._filling = False
        self._runs = 0
        self.tmp = Path(tempfile.mkdtemp(prefix="tlstudio-stack-"))
        self._seen.connect(self._show_seen)
        self._build()
        geometry = self.qs.value("stack/geometry")
        if geometry is None or not self.restoreGeometry(geometry):
            room = self.screen().availableGeometry()
            self.resize(min(1240, int(room.width() * 0.9)), min(820, int(room.height() * 0.86)))
        self._kind_changed()
        self._set_busy(False)
        try:
            S.engine_exe()
            self.missing = None
        except S.EngineMissing as e:
            self.missing = str(e)
            self.status(self.missing)
        if paths:
            self.open_paths(paths)

    # ---------------------------------------------------------------- construction
    def _build(self):
        self.view = PictureView()
        self.caption = flexible(QLabel())
        self.caption.setObjectName("hint")
        self.caption.setWordWrap(True)
        top = QWidget()
        tl = QVBoxLayout(top)
        tl.setContentsMargins(0, 0, 0, 0)
        tl.addWidget(self.view, 1)
        tl.addWidget(self.caption)

        self.tree = QTreeWidget()
        self.tree.setHeaderLabels(["Photos", ""])
        self.tree.setUniformRowHeights(True)
        self.tree.header().setStretchLastSection(True)
        self.tree.header().setSectionResizeMode(0, QHeaderView.ResizeMode.Interactive)
        self.tree.header().resizeSection(0, 330)
        self.tree.itemChanged.connect(self._ticked)
        self.tree.currentItemChanged.connect(lambda now, _: self._show_item(now))
        self.tree.itemDoubleClicked.connect(lambda item, _: self.open_result(item))
        self.btn_files = QPushButton("Choose photos...")
        self.btn_files.clicked.connect(self.choose_files)
        self.btn_folder = QPushButton("Choose folder...")
        self.btn_folder.clicked.connect(self.choose_folder)
        self.btn_open = QPushButton("Open picture")
        self.btn_open.clicked.connect(lambda: self.open_result(self.tree.currentItem()))
        self.btn_show = QPushButton("Show in folder")
        self.btn_show.clicked.connect(self.show_result)
        row = QHBoxLayout()
        row.addWidget(self.btn_files)
        row.addWidget(self.btn_folder)
        row.addStretch(1)
        self.btn_mask = QPushButton("Correct the sky...")
        self.btn_mask.clicked.connect(self.edit_mask)
        row.addWidget(self.btn_mask)
        row.addWidget(self.btn_open)
        row.addWidget(self.btn_show)
        bottom = QWidget()
        bl = QVBoxLayout(bottom)
        bl.setContentsMargins(0, 0, 0, 0)
        bl.addWidget(self.tree, 1)
        bl.addLayout(row)

        left = QSplitter(Qt.Orientation.Vertical)
        left.addWidget(top)
        left.addWidget(bottom)
        left.setStretchFactor(0, 3)
        left.setStretchFactor(1, 2)
        left.setSizes([470, 290])
        left.setChildrenCollapsible(False)

        # --- what to make
        self.kind_group = QGroupBox("What to make")
        kl = QVBoxLayout(self.kind_group)
        self.kinds = QButtonGroup(self)
        saved = str(self.qs.value("stack/kind", "hdr"))
        for i, (mode, kind) in enumerate(S.KINDS.items()):
            b = QRadioButton(kind.title)
            b.setProperty("mode", mode)
            b.setToolTip(kind.text)
            b.setChecked(mode == (saved if saved in S.KINDS else "hdr"))
            self.kinds.addButton(b, i)
            kl.addWidget(b)
        self.kind_text = QLabel()
        self.kind_text.setObjectName("hint")
        self.kind_text.setWordWrap(True)
        kl.addWidget(self.kind_text)
        self.kinds.idToggled.connect(lambda _, on: on and self._kind_changed())
        self.line_up = QCheckBox("Line up the photos")
        self.line_up.setChecked(str(self.qs.value("stack/line_up", "true")) == "true")
        self.line_up.setToolTip("Tripod photos stay exactly as they are.")
        self.line_up_text = QLabel("For photos taken by hand: each is moved to fit the others. Photos that show something "
                                   "else are left out.")
        self.line_up_text.setObjectName("hint")
        self.line_up_text.setWordWrap(True)
        self.length = SliderRow(5, 200, float(self.qs.value("stack/comet_length", 30)), lambda v: f"{round(v)} photos",
                                tip="How many photos a trail takes to fade")
        kl.addWidget(self.line_up)
        kl.addWidget(self.line_up_text)
        kl.addWidget(self.length)
        self.fast_hdr = QCheckBox("Use the JPEGs inside raw files (faster)")
        self.fast_hdr.toggled.connect(self._update_go)
        kl.addWidget(self.fast_hdr)

        # --- how to save it
        self.save_group = QGroupBox("Save")
        form = QFormLayout(self.save_group)
        self.format = QComboBox()
        self.format.addItem("JPEG, to view and share", "jpeg")
        self.format.addItem("16-bit TIFF, to edit further", "tiff")
        self.format.setCurrentIndex(max(0, self.format.findData(self.qs.value("stack/format", "jpeg"))))
        self.out_edit = QLineEdit(str(self.qs.value("stack/out", "")))
        self.out_edit.setPlaceholderText("Beside the photos")
        self.out_edit.setClearButtonEnabled(True)
        self.btn_out = QPushButton("...")
        self.btn_out.setFixedWidth(34)
        self.btn_out.clicked.connect(self.choose_out)
        out = QHBoxLayout()
        out.addWidget(self.out_edit, 1)
        out.addWidget(self.btn_out)
        form.addRow("Format", self.format)
        form.addRow("Folder", out)

        body = QWidget()
        v = QVBoxLayout(body)
        v.setContentsMargins(0, 0, 6, 0)
        v.addWidget(self.kind_group)
        v.addWidget(self.save_group)
        v.addStretch(1)
        scroll = QScrollArea()
        scroll.setObjectName("settings")
        scroll.setWidgetResizable(True)
        scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        scroll.setWidget(body)

        self.btn_go = QPushButton()
        self.btn_go.setObjectName("primary")
        self.btn_go.clicked.connect(self.start)
        self.progress = QProgressBar()
        self.btn_cancel = QPushButton("Cancel")
        self.btn_cancel.clicked.connect(self.cancel)
        foot = QHBoxLayout()
        foot.addWidget(self.btn_go, 1)
        foot.addWidget(self.progress, 1)
        foot.addWidget(self.btn_cancel)
        side = QWidget()
        side.setMinimumWidth(330)
        sl = QVBoxLayout(side)
        sl.setContentsMargins(0, 0, 0, 0)
        sl.addWidget(scroll, 1)
        sl.addLayout(foot)

        split = QSplitter(Qt.Orientation.Horizontal)
        split.addWidget(left)
        split.addWidget(side)
        split.setStretchFactor(0, 1)
        split.setStretchFactor(1, 0)
        split.setSizes([860, 350])
        split.setChildrenCollapsible(False)
        central = QWidget()
        root = QVBoxLayout(central)
        root.setContentsMargins(10, 10, 10, 4)
        root.addWidget(split)
        self.setCentralWidget(central)
        self.status_lbl = flexible(QLabel())
        self.statusBar().addWidget(self.status_lbl, 1)
        QShortcut(QKeySequence.StandardKey.Open, self, activated=self.choose_files)
        QShortcut(QKeySequence.StandardKey.Close, self, activated=self.close)

    # ---------------------------------------------------------------- the photos
    @property
    def mode(self) -> str:
        return self.kinds.checkedButton().property("mode")

    def _start_folder(self) -> str:
        return str(self.qs.value("stack/last_folder", "") or self.qs.value("last_folder", "") or Path.home())

    def choose_files(self):
        if self._task:
            return
        kinds = " ".join(f"*{x} *{x.upper()}" for x in sorted(S.JPEG_EXTS | S.RAW_EXTS))
        files, _ = QFileDialog.getOpenFileNames(self, "Choose the photos", self._start_folder(), f"Photos ({kinds})")
        if files:
            self.open_paths(files)

    def choose_folder(self):
        if self._task:
            return
        d = QFileDialog.getExistingDirectory(self, "Choose the folder with the photos", self._start_folder())
        if d:
            self.open_paths([d])

    def choose_out(self):
        d = QFileDialog.getExistingDirectory(self, "Save the pictures in", self.out_edit.text() or self._start_folder())
        if d:
            self.out_edit.setText(d)

    def dragEnterEvent(self, ev):
        if not self._task and any(u.isLocalFile() for u in ev.mimeData().urls()):
            ev.acceptProposedAction()

    def dropEvent(self, ev):
        paths = [u.toLocalFile() for u in ev.mimeData().urls() if u.isLocalFile()]
        if paths and not self._task:
            ev.acceptProposedAction()
            self.open_paths(paths)

    def _find(self, paths):
        return S.find_photos(paths, prefer_raw=self.mode == "hdr", nightscape=self.mode == "nightscape")

    def open_paths(self, paths):
        try:
            photos = self._find(paths)
        except OSError as e:
            QMessageBox.warning(self, APP, f"The photos could not be read:\n{e}")
            return
        if not photos:
            QMessageBox.information(self, APP, "There are no JPEGs or raw files there that can be stacked.")
            return
        self.sources = paths
        first = Path(paths[0])
        self.qs.setValue("stack/last_folder", str(first if first.is_dir() else first.parent))
        self.photos, self._sets = photos, None
        self.view.show_image(None)
        self.caption.setText("")
        self._regroup()

    def _kind_changed(self):
        kind = S.KINDS[self.mode]
        self.kind_text.setText(kind.text)
        for w in (self.line_up, self.line_up_text):
            w.setVisible(kind.can_line_up)
        self.length.setVisible(self.mode == "comet")
        if self.sources:
            try:
                photos = self._find(self.sources)
                if photos != self.photos:
                    self.photos, self._sets = photos, None
            except OSError as e:
                self.status(str(e))
        self._regroup()

    def _regroup(self):
        """Sorts the photos into what becomes one picture each."""
        if self.mode == "hdr" and self.photos and self._sets is None and not self.missing_engine():
            photos = self.photos
            self._run("Looking for sets of exposures", lambda progress, cancel: S.find_sets(photos, cancel), self._sets_found)
            return
        if self.mode == "hdr" and self._sets:
            groups = [Group(s) for s in self._sets]
            used = {p for s in self._sets for p in s}
            rest = [p for p in self.photos if p not in used]
            self._fill(groups + ([Group(rest, loose=True)] if rest else []))
            many = "1 set" if len(self._sets) == 1 else f"{len(self._sets)} sets"
            self.status(f"{many} of exposures" + (f". {len(rest)} photos are in no set and are left out." if rest else "."))
        else:
            self._fill([Group(self.photos)] if self.photos else [])
            if self.mode == "hdr" and self.photos:
                self.status("The photos do not say that they are sets of different exposures: they are taken as one set.")
            elif self.photos:
                self.status(f"{len(self.photos)} photos")

    def missing_engine(self) -> bool:
        return getattr(self, "missing", None) is not None

    def _sets_found(self, sets):
        self._sets = sets
        self._regroup()

    def _fill(self, groups: list[Group]):
        self.groups = groups
        self._filling = True
        self.tree.clear()
        for g in groups:
            names = f"{g.photos[0].name} to {g.photos[-1].name}" if len(g.photos) > 1 else g.photos[0].name
            top = QTreeWidgetItem(["In no set" if g.loose else names, f"{len(g.photos)} photos"])
            top.setData(0, ROLE, g)
            if not g.loose:
                top.setFlags(top.flags() | Qt.ItemFlag.ItemIsUserCheckable | Qt.ItemFlag.ItemIsAutoTristate)
            for p in g.photos:
                child = QTreeWidgetItem([p.name])
                child.setData(0, ROLE, p)
                child.setToolTip(0, str(p))
                if not g.loose:
                    child.setCheckState(0, CHECKED)
                top.addChild(child)
            self.tree.addTopLevelItem(top)
        self._filling = False
        if len(groups) == 1:
            self.tree.topLevelItem(0).setExpanded(True)
        if groups:
            self.tree.setCurrentItem(self.tree.topLevelItem(0))
        self._update_go()

    def _ticked(self, *_):
        if not self._filling:
            self._update_go()

    def chosen(self) -> list[tuple[Group, list[Path]]]:
        """The groups to make a picture of, with the photos that are ticked."""
        out = []
        for i, g in enumerate(self.groups):
            top = self.tree.topLevelItem(i)
            photos = [top.child(k).data(0, ROLE) for k in range(top.childCount()) if top.child(k).checkState(0) == CHECKED]
            if not g.loose and len(photos) >= 2:
                out.append((g, photos))
        return out

    def _update_go(self):
        jobs = self.chosen()
        raw = self.mode == "hdr" and any(p.suffix.lower() in S.RAW_EXTS for p in self.photos)
        self.fast_hdr.setVisible(raw)
        linear = raw and not self.fast_hdr.isChecked() and all(
            p.suffix.lower() in S.RAW_EXTS for _, photos in jobs for p in photos)
        dng = self.format.findData("dng")
        if linear and dng < 0:
            self.format.addItem("Linear DNG, to develop as raw", "dng")
        elif not linear and dng >= 0:
            self.format.removeItem(dng)
        n = len(jobs[0][1]) if len(jobs) == 1 else 0
        too_many = self.mode in ("median", "nightscape") and n > S.MAX_MEDIAN
        self.btn_go.setText(f"Up to {S.MAX_MEDIAN} photos for this" if too_many else f"Stack {n} photos" if n else
                            f"Make {len(jobs)} pictures" if jobs else "Choose at least 2 photos")
        self.btn_go.setEnabled(bool(jobs) and not too_many and not self._task and not self.missing_engine())
        item = self.tree.currentItem()
        made = item is not None and self._result_of(item) is not None
        self.btn_mask.setVisible(bool(made and self._result_of(item).layers))
        self.btn_mask.setEnabled(not self._task)
        self.btn_open.setVisible(made)
        self.btn_show.setVisible(made)

    # ---------------------------------------------------------------- looking at a photo or a result
    def _group_of(self, item) -> Group | None:
        g = (item.parent() or item).data(0, ROLE) if item is not None else None
        return g if isinstance(g, Group) else None

    def _result_of(self, item) -> S.Result | None:
        """The picture made of this group. Its photos show themselves."""
        g = self._group_of(item)
        return g.result if g and item.parent() is None else None

    def _show_item(self, item):
        if item is None:
            return
        self._update_go()
        if self._task and self._task[3]:
            return                                          # the picture being made is on view
        g, what = self._group_of(item), item.data(0, ROLE)
        if item.parent() is None and g is not None:
            if g.picture:
                self.view.show_image(_load(*g.picture))
                self.caption.setText(self._about(g.result))
                return
            what = g.photos[0]
        self._look(what)

    def _about(self, r: S.Result) -> str:
        w, h = (r.height, r.width) if r.orientation >= 5 else (r.width, r.height)
        return "\n".join([f"{r.path.name}: {r.frames} photos, {w} x {h}, made in {fmt_time(max(1, r.seconds))}", *r.notes()])

    def _look(self, photo: Path):
        """Shows a photo as soon as it is read; only the last one asked for matters."""
        self._wanted = photo
        if self._looking or self.missing_engine():
            return
        self._looking = True

        def read():
            out = self.tmp / "look.jpg"
            try:
                img = _load(out, S.look(photo, out))
            except Exception as e:
                log(f"{photo.name} cannot be shown: {e}")
                img = None
            try:
                self._seen.emit(photo, img)
            except RuntimeError:
                pass                                        # the window has gone
        self._reader = threading.Thread(target=read, daemon=True, name="look")
        self._reader.start()

    def _show_seen(self, photo, img):
        self._looking = False
        if photo != self._wanted:
            if self._wanted is not None:
                self._look(self._wanted)
            return
        if self._task and self._task[3]:
            return
        self.view.text = "This photo cannot be shown"
        self.view.show_image(img)
        self.caption.setText(photo.name)

    def edit_mask(self):
        from .sky_mask import SkyMask

        group = self._group_of(self.tree.currentItem())
        result = group.result
        dialog = SkyMask(self, result.layers, result.strokes)
        if not dialog.exec():
            return
        strokes = dialog.canvas.strokes
        out = S.result_path(group.photos, "nightscape", "tiff" if result.path.suffix == ".tif" else "jpeg",
                            result.path.parent)
        small = self.tmp / ("edit-" + out.name + ".jpg")

        def job(progress, cancel):
            S.rejoin(result, strokes, out, small, cancel)

        def finished(_):
            result.path, result.strokes = out, strokes
            result.check_border = False
            self._made("made", result, (small, 1), group)
            self._all_made([])

        self._run("Saving", job, finished, makes=True)

    def open_result(self, item):
        r = self._result_of(item) if item is not None else None
        if r is not None:
            QDesktopServices.openUrl(QUrl.fromLocalFile(str(r.path)))

    def show_result(self):
        r = self._result_of(self.tree.currentItem()) if self.tree.currentItem() else None
        if r is not None:
            QDesktopServices.openUrl(QUrl.fromLocalFile(str(r.path.parent)))

    # ---------------------------------------------------------------- making the pictures
    def start(self):
        jobs = self.chosen()
        if self._task or not jobs or self.missing_engine():
            return
        mode, fmt, folder = self.mode, self.format.currentData(), self.out_edit.text().strip().strip('"')
        line_up, length = self.line_up.isChecked(), self.length.value()
        fast = mode == "hdr" and self.fast_hdr.isChecked()
        for key, value in (("kind", mode), ("format", fmt), ("out", folder), ("comet_length", length),
                           ("line_up", "true" if line_up else "false")):
            self.qs.setValue(f"stack/{key}", value)
        tops = {id(g): self.tree.topLevelItem(i) for i, g in enumerate(self.groups)}
        for g, _ in jobs:
            g.result = g.picture = None
            tops[id(g)].setText(1, WAITING)
            tops[id(g)].setToolTip(1, "")
        total = sum(len(photos) for _, photos in jobs)
        self._runs += 1
        run = self._runs

        def job(progress, cancel):
            before, failed = 0, []
            for i, (g, photos) in enumerate(jobs):
                name = f"Picture {i + 1} of {len(jobs)}" if len(jobs) > 1 else "Stacking"
                small = self.tmp / f"preview-{run}-{i}.jpg"
                turned = [1]

                def tell(e, before=before, name=name, small=small, turned=turned, g=g):
                    if e["event"] == "photo":
                        progress(before + e["done"], total, (name, None, None, g))
                    elif e["event"] == "preview":
                        turned[0] = e["orientation"]
                        progress(-1, 0, ("", small, e["orientation"], g))
                    elif e["event"] == "finishing":
                        progress(round(100 * e["done"] / e["total"]), 100, ("Comparing the photos", None, None, g))
                    elif e["event"] == "saving":
                        progress(0, 0, ("Saving", None, None, g))
                progress(before, total, (name, None, None, g))
                try:
                    r = S.stack(photos, mode, S.result_path(photos, mode, fmt, folder or None), line_up=line_up,
                                comet_length=length, preview=small, on_event=tell, cancel=cancel, fast=fast,
                                layers=self.tmp / f"nightscape-{run}-{i}" if mode == "nightscape" else None)
                    progress(-1, 0, ("made", r, (small, turned[0]), g))
                except E.Cancelled:
                    raise
                except (RuntimeError, OSError) as e:
                    log(f"stacking {photos[0].name} failed: {e}")
                    failed.append((photos, str(e)))
                    progress(-1, 0, ("failed", str(e), None, g))
                before += len(photos)
            return failed
        self._run("Stacking", job, self._all_made, makes=True)

    def _made(self, what, value, extra, g: Group):
        i = next((i for i, x in enumerate(self.groups) if x is g), None)
        if i is None:
            return
        top = self.tree.topLevelItem(i)
        if what == "made":
            g.result, g.picture = value, (extra if extra[0].exists() else None)
            notes = value.notes()
            top.setText(1, value.path.name + ("" if not notes else f"  ·  {' '.join(notes)}"))
            top.setToolTip(1, "\n".join([str(value.path), *notes]))
        else:
            top.setText(1, f"Failed: {value.splitlines()[0]}")
            top.setToolTip(1, value)

    def _all_made(self, failed):
        made = [i for i, g in enumerate(self.groups) if g.result]
        if made:
            last = self.tree.topLevelItem(made[-1])
            if self.tree.currentItem() is last:
                self._show_item(last)
            else:
                self.tree.setCurrentItem(last)
        self._update_go()
        where = ""
        if made:
            folders = {str(self.groups[i].result.path.parent) for i in made}
            where = f" in {folders.pop()}" if len(folders) == 1 else ""
        self.status(f"{len(made)} {'picture' if len(made) == 1 else 'pictures'} saved{where}"
                    + (f"; {len(failed)} failed" if failed else ""))
        if failed:
            photos, why = failed[0]
            QMessageBox.critical(self, APP, f"{photos[0].name} to {photos[-1].name} could not be stacked:\n\n{why[:1500]}\n\n"
                                 f"Log: {log_path()}")

    # ---------------------------------------------------------------- background work
    def _run(self, label, fn, on_done, makes=False):
        if self._task:
            return
        bridge, cancel = Bridge(), threading.Event()
        self._task = (bridge, cancel, label, makes, time.time())
        bridge.progress.connect(self._progress)
        bridge.finished.connect(lambda res: self._finished(res, on_done))
        bridge.failed.connect(self._failed)

        def work():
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
        self._thread = threading.Thread(target=work, daemon=True, name=f"stack-{label}")
        self._thread.start()

    def _progress(self, i, n, what):
        if not self._task:
            return
        text, value, extra, g = what
        if text in ("made", "failed"):
            self._made(text, value, extra, g)
            return
        if value is not None:                               # a new picture so far
            try:
                self.view.show_image(_load(value, extra))
                self.caption.setText("The picture so far")
            except OSError as e:
                log(f"preview: {e}", logging.INFO)
            return
        top = next((self.tree.topLevelItem(k) for k, x in enumerate(self.groups) if x is g), None)
        if top is not None and top.text(1) == WAITING:
            top.setText(1, WORKING)
        self.progress.setRange(0, n)
        self.progress.setValue(i)
        left = ""
        spent = time.time() - self._task[4]
        if text != "Comparing the photos" and 0 < i < n and spent > 2:
            left = f"  ·  {fmt_time(spent / i * (n - i))} left"
        self.status(f"{text}" + (f"  {i} of {n}" if n and text != "Comparing the photos" else "") + left)

    def _finished(self, res, on_done):
        self._task = None
        self._set_busy(False)
        on_done(res)

    def _failed(self, msg, cancelled):
        label = self._task[2] if self._task else "The task"
        self._task = None
        self._set_busy(False)
        for i, g in enumerate(self.groups):
            if self.tree.topLevelItem(i).text(1) in (WAITING, WORKING):
                self.tree.topLevelItem(i).setText(1, f"{len(g.photos)} photos")
        if cancelled:
            self.status("Cancelled.")
            self._show_item(self.tree.currentItem())
        else:
            self.status(f"{label} failed: {msg.splitlines()[0]}")
            QMessageBox.critical(self, APP, f"{label} failed:\n\n{msg[:2000]}\n\nLog: {log_path()}")

    def cancel(self):
        if self._task:
            self._task[1].set()
            self.status("Cancelling...")

    def _set_busy(self, busy: bool):
        for w in (self.kind_group, self.save_group, self.btn_files, self.btn_folder):
            w.setEnabled(not busy)
        self.btn_go.setVisible(not busy)
        self.progress.setVisible(busy)
        self.btn_cancel.setVisible(busy)
        self._update_go()

    def status(self, text: str):
        self.status_lbl.setText(text)
        self.status_lbl.setToolTip(text)

    def closeEvent(self, ev):
        if self._task and self._task[3]:
            if QMessageBox.question(self, APP, "The photos are still being stacked. Stop and close?") != \
                    QMessageBox.StandardButton.Yes:
                ev.ignore()
                return
        if self._task:
            self._task[1].set()
            self._thread.join(10)
        if self._reader is not None:
            self._reader.join(3)                            # it writes into the folder removed below
        self.qs.setValue("stack/geometry", self.saveGeometry())
        shutil.rmtree(self.tmp, ignore_errors=True)
        super().closeEvent(ev)


class Bridge(TaskBridge):
    """Progress here also carries pictures and results."""
    progress = Signal(int, int, object)
