import re
import sys
from pathlib import Path

import pytest

from timelapse_studio import __version__

ROOT = Path(__file__).resolve().parents[1]


def _norm(req):
    return re.sub(r"\s+", "", req).lower()


@pytest.mark.skipif(sys.version_info < (3, 11), reason="tomllib needs Python 3.11")
def test_requirements_txt_matches_pyproject():
    import tomllib
    deps = tomllib.loads((ROOT / "pyproject.toml").read_text())["project"]["dependencies"]
    reqs = [ln for ln in (ROOT / "requirements.txt").read_text().splitlines() if ln.strip() and not ln.startswith("#")]
    assert sorted(map(_norm, deps)) == sorted(map(_norm, reqs))


def test_changelog_has_this_version():
    assert f"## [{__version__}]" in (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")


def test_resources_exist():
    assert (ROOT / "timelapse_studio" / "resources" / "icon.png").exists()
    if not (ROOT / "packaging").exists():
        pytest.skip("source distribution without build files")
    for name in ("icon.ico", "icon.icns", "timelapse_studio.spec"):
        assert (ROOT / "packaging" / name).exists()
