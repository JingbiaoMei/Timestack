import numpy as np
import pytest
from PIL import Image

from timelapse_studio import engine as E
from timelapse_studio.iccprofile import adobe_rgb


def _save(path, size=(320, 180), value=120, **kw):
    Image.new("RGB", size, (value, value, value)).save(path, quality=92, **kw)


# ---------------------------------------------------------------- scanning + checks
def test_scan_and_checks_pass(seq):
    frames = E.scan_folder(seq)
    assert [f.name for f in frames][:2] == ["FRAME_0001.jpg", "FRAME_0002.jpg"]
    checks = {c.name: c.status for c in E.run_checks(frames, "16:9")}
    assert set(checks.values()) == {"pass"}
    assert {"Readable", "Aspect ratio", "Resolution", "Numbering", "Colour profile"} <= set(checks)


def test_checks_detect_problems(tmp_path):
    d = tmp_path / "bad"
    d.mkdir()
    _save(d / "IMG_0001.jpg")
    _save(d / "IMG_0002.jpg", size=(320, 240))          # 4:3 and a different size
    _save(d / "IMG_0005.jpg")                           # gap: 0003, 0004 missing
    (d / "IMG_0006.jpg").write_bytes(b"not a jpeg")
    checks = {c.name: c for c in E.run_checks(E.scan_folder(d), "16:9")}
    assert checks["Readable"].status == "fail"
    assert checks["Aspect ratio"].status == "fail"
    assert checks["Resolution"].status == "fail"
    assert checks["Numbering"].status == "warn"
    assert "2 missing" in " ".join(checks["Numbering"].details)


def test_natural_sort(tmp_path):
    for name in ("img10.jpg", "img2.jpg", "img1.jpg"):
        _save(tmp_path / name)
    assert [f.name for f in E.scan_folder(tmp_path)] == ["img1.jpg", "img2.jpg", "img10.jpg"]


# ---------------------------------------------------------------- colour management
def test_adobe_rgb_is_converted_to_srgb(tmp_path):
    prof = adobe_rgb()
    assert E.icc_description(prof) == "Adobe RGB (1998)"
    img = np.zeros((90, 160, 3), np.uint8)
    img[:, :80] = (90, 150, 90)       # saturated-ish green: sRGB needs more saturation for the same colour
    img[:, 80:] = (128, 128, 128)     # neutral grey must stay neutral
    Image.fromarray(img).save(tmp_path / "a.jpg", quality=98, icc_profile=prof)
    Image.fromarray(img).save(tmp_path / "b.jpg", quality=98)          # untagged = sRGB
    fa, fb = E.scan_folder(tmp_path)
    assert fa.icc == "Adobe RGB (1998)" and fb.icc == ""
    conv = np.asarray(E._decode_rgb(fa.path), np.int16)
    raw = np.asarray(E._decode_rgb(fb.path), np.int16)
    green_c, green_r = conv[45, 40], raw[45, 40]
    assert green_c[1] - green_c[0] > green_r[1] - green_r[0] + 5        # more saturated after conversion
    grey = conv[45, 120]
    assert np.ptp(grey) <= 2 and abs(int(grey[0]) - 128) <= 3
    chk = {c.name: c for c in E.run_checks([fa, fb], "16:9")}["Colour profile"]
    assert chk.status == "warn" and "Adobe RGB" in chk.message


def _adobe_marked(index="R03"):
    """The EXIF of a camera's Adobe RGB JPEG, which carries no profile."""
    ex = Image.Exif()
    ex.get_ifd(0x8769).update({0xA001: 0xFFFF, 0xA005: {1: index, 2: b"0100"}})
    return ex


def test_adobe_rgb_marked_only_in_exif_is_converted_too(tmp_path):
    img = Image.new("RGB", (160, 90), (120, 200, 100))
    img.save(tmp_path / "1.jpg", quality=98, icc_profile=adobe_rgb())
    img.save(tmp_path / "2.jpg", quality=98, exif=_adobe_marked())
    img.save(tmp_path / "3.jpg", quality=98, exif=_adobe_marked("R98"))     # sRGB
    tagged, marked, plain = E.scan_folder(tmp_path)
    assert marked.marked_adobe and marked.icc == tagged.icc and not marked.colorspace_unknown
    assert not tagged.marked_adobe and not plain.marked_adobe and plain.icc == ""
    a, b, c = (np.asarray(E._decode_rgb(f.path), np.int16)[45, 80] for f in (tagged, marked, plain))
    assert np.array_equal(a, b) and np.abs(b - (51, 201, 92)).max() <= 3
    assert np.abs(c - (120, 200, 100)).max() <= 2
    chk = {c.name: c for c in E.run_checks([marked], "16:9")}["Colour profile"]
    assert chk.status == "warn" and "Adobe RGB (1998) - converted" in chk.message
    # Measured before this was known, they are measured again; other frames are not.
    assert [E._cache_current(3, f) for f in (tagged, marked, plain)] == [True, False, True]
    assert E._cache_current(E.CACHE_VERSION, marked)


def test_srgb_profile_is_left_alone(tmp_path):
    from PIL import ImageCms
    srgb = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
    _save(tmp_path / "s.jpg", value=100, icc_profile=srgb)
    f = E.scan_folder(tmp_path)[0]
    assert E.is_srgb(f.icc)
    assert {c.name: c.status for c in E.run_checks([f], "16:9")}["Colour profile"] == "pass"


# ---------------------------------------------------------------- analysis + cache
def test_analyze_uses_cache_and_remeasures_changed_files(seq, monkeypatch):
    frames = E.scan_folder(seq)
    an = E.analyze(seq, frames)
    first = an.means.copy()
    an.close()
    calls = []
    real = E.measure_frame
    monkeypatch.setattr(E, "measure_frame", lambda f: calls.append(f.name) or real(f))
    an = E.analyze(seq, E.scan_folder(seq))
    assert calls == [] and np.allclose(an.means, first)
    an.close()
    _save(seq / "FRAME_0007.jpg", size=(320, 180), value=30)           # re-exported frame
    an = E.analyze(seq, E.scan_folder(seq))
    assert calls == ["FRAME_0007.jpg"]
    assert an.means[6] < 40
    assert an.thumb(6).getpixel((5, 5))[0] < 40                      # thumbnail updated too
    an.close()


def test_thumbnail_store_compacts_into_a_new_file(seq, monkeypatch):
    an1 = E.analyze(seq, E.scan_folder(seq))
    pdir = E.project_dir(seq)
    assert [p.name for p in pdir.glob("thumbs*.bin")] == ["thumbs-1.bin"]
    for i in range(1, 41):                                             # every frame re-exported
        _save(seq / f"FRAME_{i:04d}.jpg", value=60 + i)
    monkeypatch.setattr(E, "_COMPACT_SLACK", 0)
    an2 = E.analyze(seq, E.scan_folder(seq))
    assert (pdir / "thumbs-2.bin").exists()
    assert an2.thumb(39).getpixel((10, 10))[0] == pytest.approx(99, abs=3)
    assert an1.thumb(0).size == (40, 23)          # the old analysis still reads its own (open) file
    an1.close()
    an2.close()


def test_legacy_cache_format_is_reused(seq, monkeypatch):
    frames = E.scan_folder(seq)
    an = E.analyze(seq, frames)
    pdir = E.project_dir(seq)
    blobs = [an.store.read(*r) for r in an.thumb_refs]
    an.close()
    for p in pdir.glob("thumbs*.bin"):
        p.unlink()
    (pdir / "thumbs.bin").write_bytes(b"".join(blobs))                # version-1 layout
    offs = np.concatenate([[0], np.cumsum([len(b) for b in blobs])]).astype(np.int64)
    np.savez(pdir / "cache.npz", names=np.array([f.name for f in frames]),
             mtimes=np.array([f.mtime for f in frames]), fsizes=np.array([f.fsize for f in frames], np.int64),
             hist=an.hist, offs=offs)
    monkeypatch.setattr(E, "measure_frame", lambda f: pytest.fail("should come from the cache"))
    an2 = E.analyze(seq, frames)
    assert np.allclose(an2.means, an.means)
    assert an2.thumb(3).size == (40, 23)          # 1/8-scale decode of a 320 px frame
    an2.close()


def test_failed_frames_are_excluded(seq):
    data = (seq / "FRAME_0010.jpg").read_bytes()
    (seq / "FRAME_0010.jpg").write_bytes(data[: len(data) // 2])        # header fine, image data cut off
    frames = E.scan_folder(seq)
    an = E.analyze(seq, frames)
    assert [n for n, _ in an.failed] == ["FRAME_0010.jpg"]
    assert len(an.frames) == 39
    an.close()


def test_project_dir_falls_back_when_folder_is_read_only(seq, monkeypatch, isolated_home):
    monkeypatch.setattr(E, "_writable", lambda d: False)
    d = E.project_dir(seq)
    assert str(d).startswith(str(isolated_home)) and d.is_dir()


# ---------------------------------------------------------------- curve fitting
def _noisy(n=300, seed=1):
    rng = np.random.default_rng(seed)
    return np.linspace(140, 90, n) + rng.normal(0, 3, n)


def test_direction_detection():
    assert E.resolve_direction(_noisy(), "auto") == "down"
    assert E.resolve_direction(_noisy()[::-1], "auto") == "up"
    assert E.resolve_direction(np.full(100, 120.0), "auto") == "none"


def test_anchor_is_honoured():
    x = _noisy()
    fit = E.fit_target(x, E.CurveParams(anchors=[[150, 100.0]]))
    assert fit.target[150] == pytest.approx(100.0, abs=0.05)


def test_strict_monotonic_curve():
    x = _noisy()
    x[120:140] += 15                                        # a cloud brightening the sunset
    t, _, d = E.fit_curve(x, E.CurveParams(monotonic=100, smooth_frames=20))
    assert d == "down"
    assert np.max(np.diff(t)) < 0.05


def test_outlier_is_downweighted():
    x = _noisy()
    x[77] += 40
    fit = E.fit_target(x, E.CurveParams())
    assert fit.weight[77] < 0.5
    assert np.median(fit.weight) == 1.0


def test_flicker_is_removed():
    x = _noisy()
    fit = E.fit_target(x, E.CurveParams())
    assert np.std(np.diff(fit.target)) < 0.1 * np.std(np.diff(x))


@pytest.mark.parametrize("method", ["gain", "gamma"])
def test_solve_params_hits_the_goal_including_clipping(method):
    rng = np.random.default_rng(0)
    hist = rng.random((20, 256)) ** 4
    hist[:, 250:] += 0.05                                   # bright highlights that will clip
    hist /= hist.sum(1, keepdims=True)
    means = hist @ E.LEVELS
    goal = means * np.linspace(0.8, 1.2, 20)
    prm, result = E.solve_params(hist, goal, method)
    assert np.max(np.abs(result - goal)) < 0.05


def test_correct_float_matches_lut():
    a = np.arange(256, dtype=np.float32)
    for method, prm in (("gain", 1.17), ("gamma", 0.83)):
        lut = np.array(E.make_lut(prm, method)[:256])
        assert np.max(np.abs(np.round(E.correct_float(a, prm, method)) - lut)) <= 1


# ---------------------------------------------------------------- misc
@pytest.mark.parametrize("fps,arg", [(30, "30"), (29.97, "30000/1001"), (23.976, "24000/1001"),
                                     (59.94, "60000/1001"), (25.0, "25"), (12.5, "25/2")])
def test_frame_rate_arg(fps, arg):
    assert E.frame_rate_arg(fps) == arg


def test_settings_roundtrip(seq):
    curve = E.CurveParams(smooth_frames=80, anchors=[[3, 120.5]], method="gamma")
    out = E.OutputParams(fps=24, width=1920, height=1080, codec="h265")
    E.save_settings(seq, curve, out, {"ratio": "16:9", "order": "time"})
    c2, o2, extra = E.load_settings(seq)
    assert c2 == curve and o2 == out and extra["order"] == "time" and extra["version"] == E.VERSION


def test_sequence_name_skips_generic_folder_names(tmp_path):
    d = tmp_path / "2025 Copper Building" / "LR"
    d.mkdir(parents=True)
    assert E.sequence_name(d) == "2025 Copper Building"
