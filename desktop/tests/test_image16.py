"""16-bit TIFF / PNG input: decoded at full precision instead of Pillow's 8-bit reduction."""
import numpy as np
import pytest
from PIL import Image, ImageCms

from timelapse_studio import engine as E
from timelapse_studio import image16 as I
from timelapse_studio.iccprofile import adobe_rgb

WRITERS = {".tif": I.write_tiff16, ".png": I.write_png16}


def _deep_sequence(folder, n=24, size=(96, 54), seed=0):
    """16-bit frames with sub-8-bit detail, a sunset trend and flicker."""
    folder.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(seed)
    w, h = size
    base = np.linspace(150, 100, n) + rng.normal(0, 4.0, n)
    ramp = np.linspace(-20, 20, w)[None, :, None]
    for i in range(n):
        v = (base[i] + ramp + np.zeros((h, w, 3))) * 257 + rng.integers(0, 257, (h, w, 3))
        I.write_tiff16(folder / f"F_{i + 1:03d}.tif", np.clip(v, 0, 65535).astype(np.uint16))
    return folder


@pytest.mark.parametrize("ext", [".tif", ".png"])
def test_0x1234_decodes_to_4660_not_18(tmp_path, ext):
    a = np.zeros((4, 5, 3), np.uint16)
    a[...] = (0x1234, 0xABCD, 0x0001)
    WRITERS[ext](tmp_path / f"a{ext}", a)
    with Image.open(tmp_path / f"a{ext}") as im:
        assert im.getpixel((0, 0)) == (0x12, 0xAB, 0x00)               # what Pillow alone gives
    f, = E.scan_folder(tmp_path)
    assert f.bits == 16 and not f.gray
    v = E.decode_float(f)[0, 0]
    assert np.allclose(v / 255.0, np.array([0x1234, 0xABCD, 0x0001]) / 65535.0, atol=1e-6)


@pytest.mark.parametrize("ext", [".tif", ".png"])
def test_grey_16_bit(tmp_path, ext):
    g = np.arange(20, dtype=np.uint16).reshape(4, 5) * 3001
    WRITERS[ext](tmp_path / f"g{ext}", g)
    f, = E.scan_folder(tmp_path)
    assert f.bits == 16 and f.gray
    out = E.decode_float(f) * 257.0
    assert np.allclose(out, np.repeat(g[..., None], 3, axis=2), atol=0.01)


@pytest.mark.parametrize("algo", ["deflate", "lzw", "packbits"])
def test_compressed_16_bit_tiff(tmp_path, algo):
    import subprocess
    a = np.random.default_rng(3).integers(0, 65536, (9, 11, 3), dtype=np.uint16)
    subprocess.run([E.ffmpeg_exe(), "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb48le", "-s", "11x9",
                    "-i", "-", "-compression_algo", algo, "-pix_fmt", "rgb48le", str(tmp_path / "c.tif")],
                   input=a.tobytes(), check=True)
    f, = E.scan_folder(tmp_path)
    assert f.bits == 16
    assert np.allclose(E.decode_float(f) * 257.0, a, atol=0.01)


def test_eight_bit_files_keep_the_8_bit_path(seq):
    assert {f.bits for f in E.scan_folder(seq)} == {8}


@pytest.mark.parametrize("o", range(1, 9))
def test_orient_array_matches_pillow(o):
    a = np.random.default_rng(o).integers(0, 256, (5, 7, 3), dtype=np.uint8)
    assert np.array_equal(E._orient_array(a, o), np.asarray(E._orient(Image.fromarray(a, "RGB"), o)))


def test_exif_rotation_is_applied_once(tmp_path):
    a = np.zeros((6, 10, 3), np.uint16)
    a[0, 0] = 65535                                                    # top-left marker
    I.write_tiff16(tmp_path / "r.tif", a, orientation=6)               # "rotate 90 CW to display"
    f, = E.scan_folder(tmp_path)
    assert (f.width, f.height) == (6, 10)
    out = E.decode_float(f)
    assert out.shape == (10, 6, 3) and out[0, -1, 0] == pytest.approx(255.0)


def test_float_profile_conversion_matches_littlecms():
    img8 = np.random.default_rng(5).integers(0, 256, (48, 48, 3), dtype=np.uint8)
    icc = adobe_rgb()
    ref = np.asarray(ImageCms.applyTransform(Image.fromarray(img8, "RGB"), E._srgb_transform(icc)), np.float32)
    ours = I.to_srgb(img8.astype(np.uint16) * 257, icc)
    assert np.abs(ours - ref).max() <= 1.0                             # LittleCMS output is rounded to 8 bits


def test_16_bit_adobe_rgb_frame_is_converted_in_float(tmp_path):
    a = np.full((4, 4, 3), (40000, 30000, 20000), np.uint16)
    I.write_tiff16(tmp_path / "x.tif", a, icc=adobe_rgb())
    f, = E.scan_folder(tmp_path)
    assert f.icc == "Adobe RGB (1998)" and f.precise
    v = E.decode_float(f)[0, 0]
    ref = ImageCms.applyTransform(Image.new("RGB", (1, 1), tuple(int(c) // 257 for c in a[0, 0])),
                                  E._srgb_transform(adobe_rgb())).getpixel((0, 0))
    assert np.allclose(v, ref, atol=1.5)
    assert not np.allclose(v, np.round(v))                             # sub-8-bit precision survives
    checks = {c.name: c for c in E.run_checks([f], "Any")}
    assert checks["Bit depth"].status == "pass" and "16-bit" in checks["Bit depth"].message


def test_lut_profile_falls_back_and_is_reported(tmp_path):
    icc = bytearray(adobe_rgb())
    icc[132:136] = b"A2B0"                                             # pretend the first tag is a LUT
    I.write_tiff16(tmp_path / "x.tif", np.full((4, 4, 3), 30000, np.uint16), icc=bytes(icc))
    f, = E.scan_folder(tmp_path)
    assert f.bits == 16 and not f.precise
    assert E.decode_float(f).shape == (4, 4, 3)
    assert {c.name: c.status for c in E.run_checks([f], "Any")}["Bit depth"] == "warn"


def test_16_bit_sequence_is_measured_and_rendered_at_full_precision(tmp_path):
    seq = _deep_sequence(tmp_path / "deep")
    frames = E.scan_folder(seq)
    an = E.analyze(seq, frames)
    try:
        assert len(an.frames) == 24 and not an.failed
        # measurement: rounded 16-bit luma, not truncated 8-bit (which would read ~0.5 level darker)
        truth = [np.asarray(E.decode_float(f)).dot([0.299, 0.587, 0.114]).mean() for f in frames]
        assert np.allclose(an.means, truth, atol=0.15)
        fit = E.fit_target(an.means, E.CurveParams(), an.hist)
        assert np.std(np.diff(fit.result)) < 0.2 * np.std(np.diff(fit.original))   # flicker, not the trend
        # identity correction at the native size: the 16-bit output equals the 16-bit input exactly
        f = frames[0]
        data, _ = E.render_frame(f, f.width, f.height, "crop", 1.0, "gain", hi=True)
        src = I.decode16(f.path, (f.width, f.height))
        assert np.array_equal(np.frombuffer(data, "<u2").reshape(src.shape), src)
        # 8-bit output from a 16-bit frame: corrected in float, rounded once
        data8, img8 = E.render_frame(f, 48, 27, "crop", 1.1, "gain", hi=False)
        assert img8.size == (48, 27) and len(data8) == 48 * 27 * 3
        out = E.OutputParams(path=str(tmp_path / "v.mov"), width=96, height=54, codec="prores")
        res = E.render(an, fit, out)
        assert res.sidecar and not res.replaced
    finally:
        an.close()


def test_old_cache_entries_of_16_bit_frames_are_remeasured(tmp_path, monkeypatch):
    seq = _deep_sequence(tmp_path / "deep", n=6)
    frames = E.scan_folder(seq)
    E.analyze(seq, frames).close()
    pdir = E.project_dir(seq)
    d = dict(np.load(pdir / "cache.npz"))
    d["ver"] = np.full(len(d["names"]), 2, np.int64)                   # written by 0.1.x
    np.savez(pdir / "cache.npz", **d)
    calls = []
    real = E.measure_frame
    monkeypatch.setattr(E, "measure_frame", lambda f: calls.append(f.name) or real(f))
    E.analyze(seq, frames).close()
    assert len(calls) == 6
    calls.clear()
    E.analyze(seq, frames).close()                                     # and now they are current
    assert calls == []


@pytest.mark.parametrize("o", [3, 6, 8])
def test_rotated_8_bit_tiff_is_rotated_once_like_jpeg(tmp_path, o):
    # Pillow 13+ rotates TIFFs itself on load; the result must match the JPEG path either way
    a = np.zeros((60, 100, 3), np.uint8)
    a[:20, :20] = 255                                                  # bright block at the stored top-left
    ex = Image.Exif()
    ex[274] = o
    Image.fromarray(a, "RGB").save(tmp_path / "t.tif", exif=ex)
    Image.fromarray(a, "RGB").save(tmp_path / "t.jpg", exif=ex, quality=95)
    tif, jpg = sorted(E.scan_folder(tmp_path), key=lambda f: f.name, reverse=True)
    assert (tif.width, tif.height) == (jpg.width, jpg.height)
    w, h = jpg.width, jpg.height
    for f in (tif, jpg):
        img = np.asarray(E.load_for_output(f, w, h, "stretch"))[..., 0]
        pos = np.unravel_index(np.argmax(img > 128), img.shape)
        assert pos == np.unravel_index(np.argmax(np.asarray(E._orient(Image.fromarray(a), o))[..., 0] > 128),
                                       img.shape)
