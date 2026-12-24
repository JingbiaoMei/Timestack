import os
import sys
import time
from pathlib import Path

import pytest

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
ROOT = Path(__file__).resolve().parents[1]
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))


@pytest.fixture(autouse=True)
def isolated_home(tmp_path, monkeypatch):
    """Keep logs, settings and fallback project folders out of the real user profile."""
    monkeypatch.setenv("TIMELAPSE_STUDIO_HOME", str(tmp_path / "home"))
    return tmp_path / "home"


@pytest.fixture
def seq(tmp_path):
    from timelapse_studio.selftest import make_sequence
    return make_sequence(tmp_path / "seq", n=40, size=(320, 180))


def wait_until(cond, timeout=60.0, pump=None):
    t0 = time.time()
    while time.time() - t0 < timeout:
        if pump:
            pump()
        if cond():
            return True
        time.sleep(0.01)
    return False
