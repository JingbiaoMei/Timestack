from pathlib import Path

import pytest
from PIL import Image

from timelapse_studio import __version__
from timelapse_studio import engine as E
from timelapse_studio.__main__ import main
from timelapse_studio.selftest import run_self_test


def test_version(capsys):
    with pytest.raises(SystemExit) as e:
        main(["--version"])
    assert e.value.code == 0
    assert __version__ in capsys.readouterr().out


def test_batch_renders_and_saves_settings(seq, tmp_path):
    out_dir = tmp_path / "videos"
    assert main(["--batch", str(seq), "--size", "320x180", "--out-dir", str(out_dir)]) == 0
    videos = list(out_dir.glob("*.mp4"))
    assert len(videos) == 1 and videos[0].stat().st_size > 1000
    assert E.load_settings(seq) is not None


def test_batch_skips_folders_that_fail_checks(tmp_path):
    d = tmp_path / "square"
    d.mkdir()
    for i in range(3):
        Image.new("RGB", (100, 100), (90, 90, 90)).save(d / f"f{i}.jpg")
    assert main(["--batch", str(d), "--size", "64x64"]) == 1
    assert not list(Path(d).glob("*.mp4"))
    assert main(["--batch", str(d), "--size", "64x64", "--force"]) == 0


def test_self_test_passes():
    assert run_self_test(codecs=("h264",)) == 0
