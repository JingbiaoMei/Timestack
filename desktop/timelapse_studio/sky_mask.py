"""Paint corrections over the upright sky preview. Coordinates are fractions
of the picture, so zooming changes neither an earlier stroke nor its width."""
from __future__ import annotations

import copy
from pathlib import Path

from PySide6.QtCore import QPointF, Qt
from PySide6.QtGui import QColor, QPainter, QPen, QPixmap, QPolygonF
from PySide6.QtWidgets import (
    QDialog,
    QDialogButtonBox,
    QHBoxLayout,
    QLabel,
    QPushButton,
    QRadioButton,
    QScrollArea,
    QSlider,
    QVBoxLayout,
    QWidget,
)


class MaskCanvas(QWidget):
    def __init__(self, path: Path, strokes):
        super().__init__()
        self.image = QPixmap(str(path))
        self.strokes = copy.deepcopy(strokes)
        self.sky = True
        self.radius = 0.012
        self.drawing = False
        self.setCursor(Qt.CursorShape.CrossCursor)

    def point(self, event):
        p = event.position()
        return [max(0, min(1, p.x() / self.width())), max(0, min(1, p.y() / self.height()))]

    def mousePressEvent(self, event):
        if event.button() == Qt.MouseButton.LeftButton:
            self.strokes.append({"sky": self.sky, "radius": self.radius, "points": [self.point(event)]})
            self.drawing = True
            self.update()

    def mouseMoveEvent(self, event):
        if self.drawing:
            self.strokes[-1]["points"].append(self.point(event))
            self.update()

    def mouseReleaseEvent(self, event):
        if self.drawing:
            self.mouseMoveEvent(event)
            self.drawing = False

    def undo(self):
        if self.strokes:
            self.drawing = False
            self.strokes.pop()
            self.update()

    def paintEvent(self, _):
        painter = QPainter(self)
        painter.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)
        painter.setRenderHint(QPainter.RenderHint.Antialiasing)
        painter.drawPixmap(self.rect(), self.image)
        for stroke in self.strokes:
            colour = QColor("#249fff" if stroke["sky"] else "#f09f36")
            colour.setAlpha(175)
            pen = QPen(colour, stroke["radius"] * max(self.width(), self.height()) * 2)
            pen.setCapStyle(Qt.PenCapStyle.RoundCap)
            pen.setJoinStyle(Qt.PenJoinStyle.RoundJoin)
            painter.setPen(pen)
            points = QPolygonF([QPointF(x * self.width(), y * self.height()) for x, y in stroke["points"]])
            painter.drawPoint(points[0])
            painter.drawPolyline(points)
        painter.end()


class SkyMask(QDialog):
    def __init__(self, parent, layers, strokes):
        super().__init__(parent)
        self.setWindowTitle("Correct the sky")
        self.resize(940, 670)
        self.canvas = MaskCanvas(layers / "overlay.jpg", strokes)
        self.scroll = QScrollArea()
        self.scroll.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self.scroll.setWidget(self.canvas)
        layout = QVBoxLayout(self)
        layout.addWidget(QLabel("Blue marks the sky. Paint over any mistakes, then save a copy."))
        layout.addWidget(self.scroll, 1)
        tools = QHBoxLayout()
        layout.addLayout(tools)
        sky, ground = QRadioButton("Sky"), QRadioButton("Ground")
        sky.setChecked(True)
        sky.toggled.connect(lambda checked: setattr(self.canvas, "sky", checked))
        tools.addWidget(sky)
        tools.addWidget(ground)
        tools.addWidget(QLabel("Brush size"))
        self.size_slider = QSlider(Qt.Orientation.Horizontal)
        self.size_slider.setRange(1, 120)
        self.size_slider.setValue(24)
        self.size_slider.valueChanged.connect(lambda n: setattr(self.canvas, "radius", n / 2000))
        tools.addWidget(self.size_slider)
        undo = QPushButton("Undo")
        undo.clicked.connect(self.canvas.undo)
        tools.addWidget(undo)
        tools.addWidget(QLabel("Zoom"))
        self.zoom = QSlider(Qt.Orientation.Horizontal)
        self.zoom.setRange(1, 8)
        self.zoom.valueChanged.connect(self.scale)
        tools.addWidget(self.zoom)
        buttons = QDialogButtonBox(QDialogButtonBox.StandardButton.Cancel)
        save = buttons.addButton("Save a copy", QDialogButtonBox.ButtonRole.AcceptRole)
        save.setEnabled(not self.canvas.image.isNull())
        buttons.accepted.connect(self.accept)
        buttons.rejected.connect(self.reject)
        tools.addWidget(buttons)

    def scale(self):
        size = self.canvas.image.size().scaled(self.scroll.size(), Qt.AspectRatioMode.KeepAspectRatio)
        self.canvas.setFixedSize(size * (self.zoom.value() * 0.95))

    def resizeEvent(self, event):
        super().resizeEvent(event)
        self.scale()
