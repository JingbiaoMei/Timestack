"""Light and dark colours for the window and the charts.

Both palettes are set explicitly instead of taken from the system, so that the app looks the same on every
platform; "system" only decides which of the two is used.
"""
from __future__ import annotations

from PySide6.QtCore import Qt
from PySide6.QtGui import QColor, QGuiApplication, QPalette

THEMES = {"system": "Same as the system", "light": "Light", "dark": "Dark"}

LIGHT = {
    "window": "#f3f4f6", "base": "#ffffff", "alt": "#eceef1", "button": "#ffffff", "text": "#202124",
    "muted": "#5f6368", "disabled": "#a5a9af", "border": "#d5d8dd", "accent": "#1a73e8", "accent_hover": "#1765cc",
    "accent_off": "#a8c7fa", "on_accent": "#ffffff", "ok": "#188038", "warn": "#a05a00", "fail": "#c5221f",
    "chart": "#ffffff", "axis": "#3c4043", "orig": "#9aa0a6", "target": "#1a73e8", "result": "#188038",
    "outlier": "#d93025", "cursor": "#5f6368", "cursor_hover": "#202124", "fill": (26, 115, 232, 60),
}
DARK = {
    "window": "#1f2124", "base": "#2f3237", "alt": "#363a40", "button": "#3a3e44", "text": "#e6e7e9",
    "muted": "#a3a8ae", "disabled": "#7b8087", "border": "#3b3f44", "accent": "#4c8df6", "accent_hover": "#6aa1f8",
    "accent_off": "#2f4a75", "on_accent": "#ffffff", "ok": "#6fcf8b", "warn": "#f2b45a", "fail": "#ff8a80",
    "chart": "#17181a", "axis": "#c1c5ca", "orig": "#8b9096", "target": "#6aa6ff", "result": "#6fcf8b",
    "outlier": "#ff7a6e", "cursor": "#a3a8ae", "cursor_hover": "#ffffff", "fill": (106, 166, 255, 70),
}
ANCHOR, ANCHOR_EDGE, ANCHOR_HOVER = "#f9ab00", "#b06000", "#fdd663"


def system_is_dark() -> bool:
    return QGuiApplication.styleHints().colorScheme() == Qt.ColorScheme.Dark


def colors(theme: str) -> dict:
    return DARK if theme == "dark" or (theme == "system" and system_is_dark()) else LIGHT


def palette(c: dict) -> QPalette:
    p = QPalette()
    role = QPalette.ColorRole
    for roles, key in (((role.Window,), "window"), ((role.Base, role.ToolTipBase), "base"), ((role.AlternateBase,), "alt"),
                       ((role.Button,), "button"), ((role.Highlight, role.Link), "accent"),
                       ((role.WindowText, role.Text, role.ButtonText, role.ToolTipText), "text"),
                       ((role.HighlightedText,), "on_accent"), ((role.PlaceholderText,), "muted")):
        for r in roles:
            p.setColor(r, QColor(c[key]))
    for r in (role.WindowText, role.Text, role.ButtonText):
        p.setColor(QPalette.ColorGroup.Disabled, r, QColor(c["disabled"]))
    p.setColor(QPalette.ColorGroup.Disabled, role.Highlight, QColor(c["border"]))
    return p


def stylesheet(c: dict) -> str:
    return f"""
        QGroupBox {{ font-weight: 600; border: 1px solid {c['border']}; border-radius: 6px; margin-top: 10px;
                     padding-top: 6px; }}
        QGroupBox::title {{ subcontrol-origin: margin; left: 8px; padding: 0 4px; }}
        QPushButton#primary {{ background: {c['accent']}; color: {c['on_accent']}; font-weight: 600;
                               padding: 8px 18px; border-radius: 4px; border: none; }}
        QPushButton#primary:hover {{ background: {c['accent_hover']}; }}
        QPushButton#primary:disabled {{ background: {c['accent_off']}; }}
        QLabel#hint {{ color: {c['muted']}; font-size: 11px; }}
        QLabel#title {{ font-size: 20px; font-weight: 600; }}
        QFrame#drop {{ border: 2px dashed {c['border']}; border-radius: 10px; }}
        QScrollArea#settings {{ border: none; }}
        QToolButton#more {{ border: none; color: {c['accent']}; padding: 2px 0; }}
        QPushButton#recent {{ text-align: left; padding: 6px 10px; }}
    """
