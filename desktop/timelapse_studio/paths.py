"""Per-user locations (settings, logs, fallback project data) and logging setup.

Set TIMELAPSE_STUDIO_HOME to put everything in one folder instead (used by the tests).
"""
from __future__ import annotations

import faulthandler
import io
import logging
import logging.handlers
import os
import sys
from pathlib import Path

APP_NAME = "TimelapseStudio"
LOGGER = "timelapse_studio"


def _override() -> Path | None:
    v = os.environ.get("TIMELAPSE_STUDIO_HOME")
    return Path(v) if v else None


def user_data_dir() -> Path:
    """Windows: %LOCALAPPDATA%\\TimelapseStudio, macOS: ~/Library/Application Support/TimelapseStudio,
    Linux: $XDG_DATA_HOME/timelapse-studio (~/.local/share/timelapse-studio)."""
    if (o := _override()) is not None:
        return o
    if sys.platform == "win32":
        return Path(os.environ.get("LOCALAPPDATA") or Path.home() / "AppData" / "Local") / APP_NAME
    if sys.platform == "darwin":
        return Path.home() / "Library" / "Application Support" / APP_NAME
    return Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local" / "share") / "timelapse-studio"


def log_dir() -> Path:
    if (o := _override()) is not None:
        return o / "logs"
    if sys.platform == "win32":
        return user_data_dir() / "logs"
    if sys.platform == "darwin":
        return Path.home() / "Library" / "Logs" / APP_NAME
    return Path(os.environ.get("XDG_STATE_HOME") or Path.home() / ".local" / "state") / "timelapse-studio"


def log_path() -> Path:
    return log_dir() / "timelapse_studio.log"


class _LogWriter(io.TextIOBase):
    """Stand-in for sys.stdout / sys.stderr when there is no console (pythonw, windowed builds)."""

    def __init__(self, level: int):
        self._level = level
        self._buf = ""

    def writable(self) -> bool:
        return True

    def write(self, s: str) -> int:
        self._buf += s
        while "\n" in self._buf:
            line, self._buf = self._buf.split("\n", 1)
            if line.strip():
                logging.getLogger(LOGGER).log(self._level, line)
        return len(s)


_configured = False
_crash_file = None


def setup_logging(gui: bool = False) -> Path:
    """Log to a rotating file in log_dir(). In GUI mode also catch hard crashes (faulthandler) and give
    stdout/stderr somewhere to go when the process has no console."""
    global _configured, _crash_file
    path = log_path()
    if _configured:
        return path
    _configured = True
    logger = logging.getLogger(LOGGER)
    logger.setLevel(logging.INFO)
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        h = logging.handlers.RotatingFileHandler(path, maxBytes=2_000_000, backupCount=2, encoding="utf-8")
        h.setFormatter(logging.Formatter("%(asctime)s %(levelname)s %(message)s"))
        logger.addHandler(h)
    except OSError:
        logger.addHandler(logging.NullHandler())
    if gui:
        if sys.stdout is None:
            sys.stdout = _LogWriter(logging.INFO)
        if sys.stderr is None:
            sys.stderr = _LogWriter(logging.WARNING)
        try:
            _crash_file = open(path.parent / "crash.log", "a", encoding="utf-8")  # noqa: SIM115 (kept open)
            faulthandler.enable(_crash_file, all_threads=True)
        except (OSError, ValueError, RuntimeError):
            pass
    return path
