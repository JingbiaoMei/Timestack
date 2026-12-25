"""The before / after picture: side by side, split with a line to drag, or the corrected frame alone."""
from __future__ import annotations

from PySide6.QtCore import QPointF, QRectF, Qt, Signal
from PySide6.QtGui import QColor, QImage, QPainter, QPen, QPixmap
from PySide6.QtWidgets import QSizePolicy, QWidget

MODES = {"side": "Side by side", "split": "Split", "corrected": "Corrected only"}
GAP = 6


def _pixmap(img) -> QPixmap:
    q = QImage(img.tobytes("raw", "RGB"), img.width, img.height, 3 * img.width, QImage.Format.Format_RGB888)
    return QPixmap.fromImage(q.copy())


class CompareView(QWidget):
    mode_changed = Signal(str)

    def __init__(self):
        super().__init__()
        self.mode = "side"
        self.split = 0.5
        self._orig = self._corr = None
        self._scaled: dict = {}
        self.setSizePolicy(QSizePolicy.Policy.Ignored, QSizePolicy.Policy.Ignored)
        self.setMinimumSize(160, 90)
        self.setMouseTracking(True)

    def has_images(self) -> bool:
        return self._corr is not None

    def set_images(self, orig, corr) -> None:
        self._orig = _pixmap(orig) if orig is not None else None
        self._corr = _pixmap(corr) if corr is not None else None
        self._scaled.clear()
        self.update()

    def set_mode(self, mode: str) -> None:
        if mode in MODES and mode != self.mode:
            self.mode = mode
            self.unsetCursor()
            self.update()
            self.mode_changed.emit(mode)

    # ---------------------------------------------------------------- layout
    def _fit(self, box: QRectF) -> QRectF:
        """The picture's place inside `box`: whole, centred."""
        w, h = self._corr.width(), self._corr.height()
        s = min(box.width() / w, box.height() / h)
        r = QRectF(0, 0, w * s, h * s)
        r.moveCenter(box.center())
        return r

    def _boxes(self) -> tuple[QRectF, QRectF]:
        """Two places side by side, or one above the other where that makes the pictures larger."""
        w, h = self.width(), self.height()
        row = (QRectF(0, 0, (w - GAP) / 2, h), QRectF((w + GAP) / 2, 0, (w - GAP) / 2, h))
        column = (QRectF(0, 0, w, (h - GAP) / 2), QRectF(0, (h + GAP) / 2, w, (h - GAP) / 2))
        return column if self._fit(column[0]).width() > self._fit(row[0]).width() else row

    def _draw(self, p: QPainter, name: str, r: QRectF) -> None:
        dpr = self.devicePixelRatioF()
        size = (max(1, round(r.width() * dpr)), max(1, round(r.height() * dpr)))
        if self._scaled.get(name, (None,))[0] != size:
            pix = (self._orig if name == "orig" else self._corr).scaled(
                *size, Qt.AspectRatioMode.IgnoreAspectRatio, Qt.TransformationMode.SmoothTransformation)
            self._scaled[name] = (size, pix)
        pix = self._scaled[name][1]
        p.drawPixmap(r, pix, QRectF(pix.rect()))

    @staticmethod
    def _tag(p: QPainter, r: QRectF, text: str, right: bool = False) -> None:
        w, h = p.fontMetrics().horizontalAdvance(text) + 16, p.fontMetrics().height() + 6
        if w + 12 > r.width():
            return
        box = QRectF(r.right() - w - 6 if right else r.left() + 6, r.top() + 6, w, h)
        p.setPen(Qt.PenStyle.NoPen)
        p.setBrush(QColor(0, 0, 0, 150))
        p.drawRoundedRect(box, 4, 4)
        p.setPen(QColor("#ffffff"))
        p.drawText(box, Qt.AlignmentFlag.AlignCenter, text)

    def paintEvent(self, _):
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        p.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)
        p.setPen(Qt.PenStyle.NoPen)
        p.setBrush(QColor("#17181a"))           # pictures are always judged on near-black
        p.drawRoundedRect(QRectF(self.rect()), 4, 4)
        if self._corr is None or self._orig is None:
            p.setPen(QColor("#9aa0a6"))
            p.drawText(self.rect(), Qt.AlignmentFlag.AlignCenter, "The frames appear here")
            return
        if self.mode == "side":
            for name, text, box in zip(("orig", "corr"), ("Original", "Corrected"), self._boxes()):
                r = self._fit(box)
                self._draw(p, name, r)
                self._tag(p, r, text)
            return
        r = self._fit(QRectF(self.rect()))
        self._draw(p, "corr", r)
        if self.mode == "split":
            x = r.left() + self.split * r.width()
            p.save()
            p.setClipRect(QRectF(r.left(), r.top(), x - r.left(), r.height()))
            self._draw(p, "orig", r)
            p.restore()
            p.setPen(QPen(QColor("#ffffff"), 2))
            p.drawLine(QPointF(x, r.top()), QPointF(x, r.bottom()))
            p.setPen(QPen(QColor(0, 0, 0, 120), 1))
            p.setBrush(QColor("#ffffff"))
            p.drawEllipse(QPointF(x, r.center().y()), 7, 7)
            self._tag(p, r, "Original")
        self._tag(p, r, "Corrected", right=self.mode == "split")

    # ---------------------------------------------------------------- dragging the line
    def _drag_to(self, pos) -> None:
        r = self._fit(QRectF(self.rect()))
        self.split = min(1.0, max(0.0, (pos.x() - r.left()) / max(r.width(), 1)))
        self.update()

    def mousePressEvent(self, ev):
        if self.mode == "split" and self._corr is not None and ev.button() == Qt.MouseButton.LeftButton:
            self._drag_to(ev.position())

    def mouseMoveEvent(self, ev):
        if self.mode == "split" and self._corr is not None:
            self.setCursor(Qt.CursorShape.SplitHCursor)
            if ev.buttons() & Qt.MouseButton.LeftButton:
                self._drag_to(ev.position())
