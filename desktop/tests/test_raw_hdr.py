"""A small Bayer DNG with no embedded JPEG exercises real raw input through Studio."""
import struct

import numpy as np
import pytest
from PIL import Image
from PIL.TiffImagePlugin import ImageFileDirectory_v2

from timelapse_studio import stacking as S
from timelapse_studio.__main__ import main


def write_dng(path, exposure):
    w, h = 128, 96
    # Red and blue have half the sensitivity of green. A neutral object therefore
    # needs a multiplier of two for both after black subtraction.
    y, x = np.indices((h, w))
    sensor = np.minimum(65535, (x + 20) * 100 * exposure * (1 + (x + y) % 2)).astype("<u2")
    tags = [
        (254, 4, 1, 0), (256, 4, 1, w), (257, 4, 1, h), (258, 3, 1, 16), (259, 3, 1, 1),
        (262, 3, 1, 32803), (271, 2, 2, 65), (272, 2, 2, 66), (273, 4, 1, 1024),
        (274, 3, 1, 6), (277, 3, 1, 1), (278, 4, 1, h), (279, 4, 1, sensor.nbytes),
        (33421, 3, 2, 0x20002), (33422, 1, 4, 0x2010100), (34665, 4, 1, 512),
        (50706, 1, 4, 1025), (50707, 1, 4, 257), (50708, 2, 2, 66),
        (50714, 3, 1, 0), (50717, 4, 1, 65535), (50721, 10, 9, 640), (50728, 5, 3, 720), (50778, 3, 1, 21),
    ]
    block = bytearray(1024)
    struct.pack_into("<2sHIH", block, 0, b"II", 42, 8, len(tags))
    for i, t in enumerate(tags):
        struct.pack_into("<HHII", block, 10 + 12 * i, *t)
    struct.pack_into("<HHHII", block, 512, 1, 33434, 5, 1, 600)
    struct.pack_into("<II", block, 600, exposure, 100)
    for i in range(9):
        struct.pack_into("<ii", block, 640 + 8 * i, int(i % 4 == 0), 1)
    struct.pack_into("<IIIIII", block, 720, 1, 2, 1, 1, 1, 2)
    path.write_bytes(block + sensor.tobytes())


def test_raw_hdr_formats(tmp_path):
    photos = [tmp_path / f"{n}.dng" for n in (1, 2, 4)]
    for p, exposure in zip(photos, (1, 2, 4)):
        write_dng(p, exposure)
    assert S.look(photos[0], tmp_path / "look.jpg") == 6
    for ext in (".jpg", ".tif", ".dng"):
        out = tmp_path / ("merged" + ext)
        r = S.stack(photos, "hdr", out, preview=tmp_path / "preview.jpg")
        assert r.frames == 3 and not r.skipped and r.orientation == 6
        if ext == ".dng":
            # The shortest exposure sets the stored scale. One stop of baseline
            # exposure brings it back to the middle photo when an editor opens it.
            with out.open("rb") as f:
                tags = ImageFileDirectory_v2(f.read(8))
                f.seek(tags.next)
                tags.load(f)
                assert tags[262] == 34892 and tags[274] == 6
                assert tags[50730] == pytest.approx(1.0)
                assert tags[50728] == (0.5, 1.0, 0.5)
                assert tags[50721] == tuple(np.eye(3).ravel())
                f.seek(tags[273][0])
                pixels = np.frombuffer(f.read(tags[279][0]), dtype="<u2").reshape(96, 128, 3)
                # The longest exposure saturated green here.
                assert tuple(pixels[20, 100]) == (12000, 24000, 12000)
            # Round-trip the linear result with no JPEG available.
            assert S.stack([out, out], "hdr", tmp_path / "again.jpg").frames == 2
        else:
            with Image.open(out) as picture:
                assert picture.getexif()[274] == 6
                assert float(picture.getexif().get_ifd(34665)[33434]) == pytest.approx(0.02)
        assert not list(tmp_path.glob(".stacking-*"))
    assert main(["--stack", "hdr", "--dng", *map(str, photos)]) == 0
    assert (tmp_path / "1_hdr_3.dng").is_file()
    with pytest.raises(RuntimeError, match="linear DNG"):
        S.stack(photos, "hdr", tmp_path / "invalid.dng", fast=True)
    with pytest.raises(RuntimeError, match="JPEG"):
        S.stack(photos, "hdr", tmp_path / "fast.jpg", fast=True)


def test_matching_files_and_mixed_input(tmp_path):
    jpeg, raw = tmp_path / "pair.jpg", tmp_path / "pair.dng"
    Image.new("RGB", (128, 96)).save(jpeg)
    write_dng(raw, 1)
    assert S.find_photos([tmp_path]) == [jpeg]
    assert S.find_photos([tmp_path], prefer_raw=True) == [raw]
    with pytest.raises(RuntimeError, match="raw files or JPEGs"):
        S.stack([jpeg, raw], "hdr", tmp_path / "mixed.jpg")
    with pytest.raises(RuntimeError, match="linear DNG"):
        S.stack([jpeg, jpeg], "hdr", tmp_path / "bad.dng")
