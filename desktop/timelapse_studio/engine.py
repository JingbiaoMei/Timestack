"""
Timelapse Studio - processing engine (no GUI code in this module).

Pipeline
    scan_folder()  -> sorted list of Frame (header info only, fast)
    run_checks()   -> sanity checks: readable, aspect ratio, resolution, numbering
    analyze()      -> per-frame luma histogram + small preview thumbnail (cached on disk)
    fit_target()   -> target brightness curve + per-frame correction
    render()       -> corrected frames streamed straight into ffmpeg (no temp files)

Target curve model
    The target t is the minimiser of

        sum_i w_i (x_i - t_i)^2                      data: stay close to the measured brightness
      + lam_s * sum (second difference of t)^2       smoothness (Whittaker smoother)
      + lam_m * sum max(0, -s * (t_i+1 - t_i))^2     soft monotonic penalty (s = +1 brighter, -1 darker)
      + W_a * sum over anchors (t_k - a_k)^2         user keyframes dragged on the chart

    w_i are robust (Huber) weights from iteratively reweighted least squares, so single-frame
    exposure jumps and cloud dips stop pulling the curve. Each iteration is one banded
    (pentadiagonal) solve, so tens of thousands of frames refit in milliseconds.

Correction
    Each frame is scaled in gamma-encoded space so that its mean brightness lands on the
    target. A gain k on 8-bit sRGB-ish values equals a linear-light exposure gain of k^2.2,
    and keeps colour ratios. The exact k (accounting for highlight clipping) is solved from
    the frame's luma histogram. The "midtones" method uses a gamma curve instead, which never
    clips highlights or lifts black.

Colour
    Frames with an embedded non-sRGB ICC profile (Adobe RGB, Display P3, ...) are converted to
    sRGB when decoded, because the video is tagged BT.709 (same primaries as sRGB). Many cameras
    write Adobe RGB photos with no profile, only a mark in the EXIF: those count as Adobe RGB too.

16-bit frames
    16-bit TIFF / PNG frames are decoded by ffmpeg at full precision (see image16.py), measured and
    corrected in floating point, and rounded once, at the end, to the output bit depth.
"""
from __future__ import annotations

import csv
import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import tempfile
import threading
import time
from collections import Counter, deque
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict, dataclass, field, fields
from fractions import Fraction
from pathlib import Path
from typing import Optional

import numpy as np
from PIL import Image, ImageCms, ImageFile
from scipy.linalg import solveh_banded

from . import image16
from ._version import __version__ as VERSION
from .iccprofile import adobe_rgb
from .paths import user_data_dir

ImageFile.LOAD_TRUNCATED_IMAGES = False  # never silently fill a short read with grey (see _decode_rgb)
Image.MAX_IMAGE_PIXELS = None            # 100 MP+ cameras are normal here

IMAGE_EXTS = {".jpg", ".jpeg", ".tif", ".tiff", ".png"}
PROJECT_DIRNAME = "_timelapse_studio"
THUMB_WIDTH = 640
GAMMA = 2.2
ANCHOR_WEIGHT = 1e5
LEVELS = np.arange(256, dtype=np.float64)
CACHE_VERSION = 4          # 2: non-sRGB frames measured after conversion to sRGB; 3: 16-bit frames at 16 bits;
                           # 4: frames only marked as Adobe RGB in their EXIF converted too

Progress = Optional[Callable[[int, int, str], None]]


class Cancelled(Exception):
    """Raised when the user cancels a long operation."""


def default_workers() -> int:
    return max(1, min(8, (os.cpu_count() or 2) - 1))


def _report(cb: Progress, i: int, n: int, msg: str = "") -> None:
    if cb:
        cb(i, n, msg)


def _check_cancel(cancel) -> None:
    if cancel is not None and cancel.is_set():
        raise Cancelled()


# --------------------------------------------------------------------------------------
# Scanning
# --------------------------------------------------------------------------------------
@dataclass
class Frame:
    path: str
    name: str
    width: int = 0          # after EXIF rotation
    height: int = 0
    orientation: int = 1
    mtime: float = 0.0
    fsize: int = 0
    taken: str = ""
    error: str = ""
    icc: str = ""                    # description of the embedded ICC profile ("" = none)
    marked_adobe: bool = False       # no profile, but the EXIF says Adobe RGB (`icc` then names it)
    colorspace_unknown: bool = False  # no profile and EXIF colour space "uncalibrated"
    bits: int = 8                    # bits per channel; 16-bit TIFF / PNG take the full-precision path
    gray: bool = False               # single channel (greyscale)
    precise: bool = True             # 16-bit only: its colour profile can be converted in float
    pil_oriented: bool = False       # Pillow applies the EXIF orientation itself when decoding (TIFF)


def natural_key(s: str):
    return [int(t) if t.isdigit() else t.lower() for t in re.split(r"(\d+)", s)]


# --------------------------------------------------------------------------------------
# Colour management
# --------------------------------------------------------------------------------------
_ICC_LOCK = threading.Lock()
_ICC_DESC: dict = {}
_ICC_XFORM: dict = {}
_SRGB_PROFILE = None
_LCMS_FLAGS = 0x2000 | 0x0040    # black-point compensation | no cache (transform is shared by threads)
_INTENT_RELATIVE = 1


def icc_description(data: bytes | None) -> str:
    """Human-readable name of an ICC profile, e.g. 'sRGB IEC61966-2.1' or 'Adobe RGB (1998)'."""
    if not data:
        return ""
    with _ICC_LOCK:
        d = _ICC_DESC.get(data)
        if d is None:
            try:
                d = ImageCms.getProfileDescription(ImageCms.ImageCmsProfile(io.BytesIO(data))).strip()
            except Exception:
                d = ""
            d = d or "unnamed profile"
            _ICC_DESC[data] = d
        return d


def _marked_adobe_rgb(im: Image.Image) -> bool:
    """Does this JPEG say in its EXIF that it is Adobe RGB? The DCF standard's interoperability index
    "R03", which cameras write instead of embedding a profile."""
    if im.format not in ("JPEG", "MPO") or im.info.get("icc_profile"):
        return False
    try:
        return str(im.getexif().get_ifd(0xA005).get(1, "")).rstrip("\0 ") == "R03"
    except Exception:
        return False


def photo_profile(im: Image.Image) -> bytes | None:
    """The ICC profile of an opened image's colours (None = none given, so treated as sRGB)."""
    return im.info.get("icc_profile") or (adobe_rgb() if _marked_adobe_rgb(im) else None)


def is_srgb(desc: str) -> bool:
    return not desc or "srgb" in desc.lower().replace(" ", "")


def _srgb_transform(data: bytes):
    """Cached lcms transform from an embedded RGB profile to sRGB (None if it can't be built)."""
    global _SRGB_PROFILE
    with _ICC_LOCK:
        if data in _ICC_XFORM:
            return _ICC_XFORM[data]
        try:
            if _SRGB_PROFILE is None:
                _SRGB_PROFILE = ImageCms.createProfile("sRGB")
            src = ImageCms.ImageCmsProfile(io.BytesIO(data))
            xf = ImageCms.buildTransform(src, _SRGB_PROFILE, "RGB", "RGB",
                                         renderingIntent=_INTENT_RELATIVE, flags=_LCMS_FLAGS)
        except Exception:
            xf = None   # not an RGB profile, or damaged: use the pixels as they are
        _ICC_XFORM[data] = xf
        return xf


def _bit_depth(im: Image.Image) -> tuple[int, bool]:
    """(bits per channel, greyscale?) from the header. Only 16-bit TIFF / PNG get bits=16."""
    gray = im.mode in ("1", "L", "LA", "I", "I;16", "I;16L", "I;16B")
    if im.mode.startswith("I;16"):
        return 16, True
    try:
        if im.format == "TIFF":
            bps = im.tag_v2.get(258)
            bps = max(bps) if isinstance(bps, tuple) else int(bps or 8)
            fmt = im.tag_v2.get(339)                           # SampleFormat: 1 = unsigned integer
            fmt = fmt[0] if isinstance(fmt, tuple) else (fmt or 1)
            if bps == 16 and fmt == 1 and im.mode in ("RGB", "RGBA", "RGBX"):
                return 16, False
        elif im.format == "PNG" and im.tile and ";16" in str(im.tile[0].args):
            return 16, gray
    except Exception:
        pass
    return 8, gray


_TIFF_AUTO_ORIENT = None


def _pillow_orients_tiff() -> bool:
    """Newer Pillow versions apply a TIFF's EXIF orientation themselves: the size is reported rotated
    on open and the pixels are rotated on load. Older versions don't. Probed once."""
    global _TIFF_AUTO_ORIENT
    if _TIFF_AUTO_ORIENT is None:
        try:
            ex = Image.Exif()
            ex[274] = 6
            buf = io.BytesIO()
            Image.new("L", (3, 2)).save(buf, "TIFF", exif=ex)
            with Image.open(io.BytesIO(buf.getvalue())) as im:
                _TIFF_AUTO_ORIENT = im.size == (2, 3)
        except Exception:
            _TIFF_AUTO_ORIENT = False
    return _TIFF_AUTO_ORIENT


def _pil_orientation(frame: Frame) -> int:
    """The orientation still to apply to pixels decoded by Pillow."""
    return 1 if frame.pil_oriented else frame.orientation


def _read_header(p: Path) -> Frame:
    st = p.stat()
    f = Frame(str(p), p.name, mtime=st.st_mtime, fsize=st.st_size)
    try:
        with Image.open(p) as im:
            w, h = im.size
            f.bits, f.gray = _bit_depth(im)          # before getexif(), which loads (and untiles) PNGs
            exif = im.getexif()
            o = int(exif.get(274, 1) or 1)
            auto = im.format == "TIFF" and o != 1 and _pillow_orients_tiff()   # size already rotated
            if o in (5, 6, 7, 8) and not auto:
                w, h = h, w
            f.width, f.height, f.orientation, f.pil_oriented = w, h, o, auto
            f.marked_adobe = _marked_adobe_rgb(im)
            f.icc = icc_description(photo_profile(im))
            if f.bits > 8 and f.icc and not is_srgb(f.icc):
                f.precise = image16.parse_matrix_trc(im.info.get("icc_profile")) is not None
            try:
                sub = exif.get_ifd(0x8769)
                f.taken = str(sub.get(36867) or exif.get(306) or "")
                f.colorspace_unknown = not f.icc and sub.get(0xA001) == 0xFFFF
            except Exception:
                pass
    except Exception as e:  # unreadable / not an image
        f.error = str(e) or e.__class__.__name__
    return f


def scan_folder(folder, sort: str = "name") -> list[Frame]:
    """List image files in `folder` (not recursive) and read their headers."""
    folder = Path(folder)
    paths = [p for p in folder.iterdir()
             if p.is_file() and p.suffix.lower() in IMAGE_EXTS and not p.name.startswith(".")]
    with ThreadPoolExecutor(8) as ex:
        frames = list(ex.map(_read_header, paths))
    if sort == "time":
        frames.sort(key=lambda f: (f.taken or "~", natural_key(f.name)))
    else:
        frames.sort(key=lambda f: natural_key(f.name))
    return frames


# --------------------------------------------------------------------------------------
# Sanity checks
# --------------------------------------------------------------------------------------
RATIO_PRESETS = ["16:9", "3:2", "4:3", "21:9", "2.39:1", "1:1", "9:16", "Any"]


@dataclass
class Check:
    name: str
    status: str            # pass | warn | fail
    message: str
    details: list = field(default_factory=list)


def parse_ratio(s: str) -> float | None:
    if not s or s.strip().lower() == "any":
        return None
    a, b = re.split(r"[:x/]", s.strip())
    return float(a) / float(b)


def _approx_ratio(w: int, h: int) -> str:
    fr = Fraction(w, h).limit_denominator(32)
    return f"{fr.numerator}:{fr.denominator}"


def run_checks(frames: list[Frame], ratio_label: str = "16:9", tol: float = 0.002) -> list[Check]:
    n = len(frames)
    if n == 0:
        return [Check("Images", "fail", "No images (.jpg/.tif/.png) found in this folder")]
    out: list[Check] = []
    bad = [f for f in frames if f.error]
    ok = [f for f in frames if not f.error]

    # 1. readable
    if bad:
        out.append(Check("Readable", "fail", f"{len(bad)} of {n} files cannot be opened",
                         [f"{f.name}: {f.error}" for f in bad[:50]]))
    else:
        out.append(Check("Readable", "pass", f"All {n} files open"))

    # 2. aspect ratio
    ratio = parse_ratio(ratio_label)
    if ratio is None:
        out.append(Check("Aspect ratio", "pass", "Not checked (target is Any)"))
    else:
        off = [f for f in ok if abs((f.width / f.height) / ratio - 1) > tol]
        if off:
            groups = Counter((f.width, f.height) for f in off)
            det = [f"{w}x{h} (~{_approx_ratio(w, h)}) x{c}, e.g. "
                   f"{next(f.name for f in off if (f.width, f.height) == (w, h))}"
                   for (w, h), c in groups.most_common()]
            out.append(Check("Aspect ratio", "fail", f"{len(off)} of {len(ok)} frames are not {ratio_label}", det))
        else:
            out.append(Check("Aspect ratio", "pass", f"All frames are {ratio_label}"))

    # 3. resolution consistency
    sizes = Counter((f.width, f.height) for f in ok)
    if len(sizes) > 1:
        det = [f"{w}x{h} x{c}" for (w, h), c in sizes.most_common()]
        out.append(Check("Resolution", "fail", f"{len(sizes)} different sizes - the video would jump", det))
    elif sizes:
        (w, h), = sizes
        mp = w * h / 1e6
        out.append(Check("Resolution", "pass", f"All frames {w}x{h} ({mp:.0f} MP)" if mp >= 10 else
                         f"All frames {w}x{h} ({mp:.1f} MP)"))

    # 4. numbering gaps (missing frames)
    nums = []
    for f in frames:
        m = re.search(r"(\d+)(?!.*\d)", Path(f.name).stem)
        nums.append(int(m.group(1)) if m else None)
    if n > 1 and all(v is not None for v in nums):
        gaps = []
        for a, b, fa, fb in zip(nums, nums[1:], frames, frames[1:]):
            if b - a != 1 and not (a > b and b < 10):         # allow counter wrap 9999 -> 0001
                gaps.append(f"{fa.name} -> {fb.name}" + (f" ({b - a - 1} missing)" if b > a else ""))
        if gaps:
            out.append(Check("Numbering", "warn", f"{len(gaps)} gap(s) in file numbering - frames may be missing",
                             gaps[:50]))
        else:
            out.append(Check("Numbering", "pass", "File numbering is continuous"))

    # 5. colour profile
    if ok:
        profiles = Counter(f.icc for f in ok)
        other = [(d, c) for d, c in profiles.most_common() if d and not is_srgb(d)]
        unknown = sum(1 for f in ok if f.colorspace_unknown)
        if other:
            names = ", ".join(d for d, _ in other)
            out.append(Check("Colour profile", "warn",
                             f"{sum(c for _, c in other)} frame(s) are {names} - converted to sRGB for the video",
                             [f"{d}: {c} frame(s)" for d, c in other]))
        elif unknown:
            out.append(Check("Colour profile", "warn",
                             f"{unknown} frame(s) have no colour profile and an 'uncalibrated' colour space "
                             f"- treated as sRGB, colours may look muted"))
        else:
            out.append(Check("Colour profile", "pass",
                             "sRGB" if any(profiles) else "No embedded profile - treated as sRGB"))

    # 6. bit depth
    if ok:
        deep = [f for f in ok if f.bits > 8]
        coarse = [f for f in deep if not f.precise]
        if coarse:
            names = ", ".join(sorted({f.icc for f in coarse}))
            out.append(Check("Bit depth", "warn",
                             f"{len(coarse)} 16-bit frame(s) use a profile ({names}) that can only be converted "
                             f"at 8-bit precision", [f.name for f in coarse[:50]]))
        elif deep:
            out.append(Check("Bit depth", "pass", "16-bit - processed at full precision" if len(deep) == len(ok)
                             else f"{len(deep)} 16-bit and {len(ok) - len(deep)} 8-bit frames"))
        else:
            out.append(Check("Bit depth", "pass", "8-bit"))
    return out


# --------------------------------------------------------------------------------------
# Analysis (brightness measurement + thumbnails), cached per folder
# --------------------------------------------------------------------------------------
def _writable(d: Path) -> bool:
    try:
        d.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryFile(dir=d):
            pass
        return True
    except OSError:
        return False


def project_dir(folder) -> Path:
    """Settings/cache folder: <input>/_timelapse_studio, or a per-user folder if the input is read-only."""
    d = Path(folder) / PROJECT_DIRNAME
    if _writable(d):
        stale = d / ".write_test"           # left behind by versions before 0.1.0
        if stale.exists():
            try:
                stale.unlink()
            except OSError:
                pass
        return d
    h = hashlib.sha1(str(Path(folder).resolve()).encode()).hexdigest()[:12]
    d = user_data_dir() / "projects" / h
    d.mkdir(parents=True, exist_ok=True)
    return d


_TRANSPOSE = {2: Image.Transpose.FLIP_LEFT_RIGHT, 3: Image.Transpose.ROTATE_180,
              4: Image.Transpose.FLIP_TOP_BOTTOM, 5: Image.Transpose.TRANSPOSE,
              6: Image.Transpose.ROTATE_270, 7: Image.Transpose.TRANSVERSE, 8: Image.Transpose.ROTATE_90}


def _orient(im: Image.Image, o: int) -> Image.Image:
    t = _TRANSPOSE.get(o)
    return im.transpose(t) if t is not None else im


def _jpeg_truncated(path: str) -> bool:
    if not path.lower().endswith((".jpg", ".jpeg")):
        return False
    try:
        with open(path, "rb") as fh:
            fh.seek(0, 2)
            size = fh.tell()
            fh.seek(max(0, size - 8192))
            return b"\xff\xd9" not in fh.read()
    except OSError:
        return False


def _decode_rgb(path: str, draft=None, retries: int = 4, to_srgb: bool = True) -> Image.Image:
    """Read the whole file, then decode it to RGB (converted to sRGB if it embeds another profile).
    Retries on errors: external / network drives occasionally return a short read, which would
    otherwise decode as a half-grey frame."""
    last = None
    for attempt in range(retries):
        try:
            with open(path, "rb") as fh:
                data = fh.read()
            with Image.open(io.BytesIO(data)) as im:
                if draft is not None:
                    im.draft("RGB", draft(im.size))
                icc = photo_profile(im) if to_srgb else None
                rgb = im.convert("RGB")
            break
        except (OSError, SyntaxError, ValueError) as e:
            last = e
            time.sleep(0.3 * (attempt + 1))
    else:
        raise OSError(f"cannot decode {Path(path).name}: {last}")
    if icc and not is_srgb(icc_description(icc)):
        xf = _srgb_transform(icc)
        if xf is not None:
            rgb = ImageCms.applyTransform(rgb, xf)
    return rgb


def _file_size(frame: Frame) -> tuple[int, int]:
    """Pixel size as stored in the file (before EXIF rotation)."""
    rot = frame.orientation in (5, 6, 7, 8)
    return (frame.height, frame.width) if rot else (frame.width, frame.height)


def _orient_array(a: np.ndarray, o: int) -> np.ndarray:
    """EXIF orientation for an (h, w, ...) array; the same result as _orient() on an image."""
    if o == 2:
        a = a[:, ::-1]
    elif o == 3:
        a = a[::-1, ::-1]
    elif o == 4:
        a = a[::-1]
    elif o == 5:
        a = a.swapaxes(0, 1)
    elif o == 6:
        a = np.rot90(a, -1)
    elif o == 7:
        a = a[::-1, ::-1].swapaxes(0, 1)
    elif o == 8:
        a = np.rot90(a, 1)
    return np.ascontiguousarray(a)


def decode_float(frame: Frame, out_size: tuple[int, int] | None = None, scaler: str = "lanczos") -> np.ndarray:
    """A 16-bit frame as float32 sRGB (h, w, 3) on the 0-255 scale, oriented. `out_size` (w, h, after
    orientation) lets ffmpeg resize it first. Frames whose profile can't be converted in float fall
    back to the 8-bit decoder (and are reported by run_checks)."""
    if not frame.precise:
        img = _orient(_decode_rgb(frame.path), _pil_orientation(frame))
        if out_size is not None and img.size != tuple(out_size):
            img = img.resize(tuple(out_size), Image.Resampling.LANCZOS)
        return np.asarray(img, np.float32)
    req = None
    if out_size is not None:
        rot = frame.orientation in (5, 6, 7, 8)
        req = (out_size[1], out_size[0]) if rot else tuple(out_size)
    a16 = image16.decode16(frame.path, _file_size(frame), req, gray=frame.gray, scaler=scaler)
    icc = None
    if frame.icc and not is_srgb(frame.icc):
        with Image.open(frame.path) as im:
            icc = im.info.get("icc_profile")
    a = image16.to_srgb(a16, icc) if icc else None
    if a is None:
        a = image16.as_float(a16)
    return _orient_array(a, frame.orientation)           # ffmpeg returns the stored (unrotated) layout


def measure_frame(frame: Frame):
    """Return (luma histogram[256] normalised, thumbnail JPEG bytes, truncated?)."""
    if frame.bits > 8:
        w, h = frame.width, frame.height
        a = decode_float(frame, (max(1, w // 8), max(1, h // 8)), scaler="area")   # 1/8 size, area average
        luma = a[..., 0] * 0.299 + a[..., 1] * 0.587 + a[..., 2] * 0.114        # same weights as Pillow "L"
        hist = np.bincount(np.clip(np.rint(luma), 0, 255).astype(np.int64).ravel(), minlength=256)
        hist = hist.astype(np.float64)
        rgb = Image.fromarray(np.clip(np.rint(a), 0, 255).astype(np.uint8), "RGB")
    else:
        rgb = _decode_rgb(frame.path, lambda sz: (max(1, sz[0] // 8), max(1, sz[1] // 8)))  # fast 1/8 decode
        rgb = _orient(rgb, _pil_orientation(frame))
        hist = np.asarray(rgb.convert("L").histogram(), dtype=np.float64)
    hist /= max(hist.sum(), 1.0)
    tw = min(THUMB_WIDTH, rgb.width)
    th = max(1, round(rgb.height * tw / rgb.width))
    buf = io.BytesIO()
    rgb.resize((tw, th), Image.Resampling.BILINEAR, reducing_gap=2.0).save(buf, "JPEG", quality=88)
    return hist.astype(np.float32), buf.getvalue(), _jpeg_truncated(frame.path)


class ThumbStore:
    """Append-only file of preview JPEGs. Only (offset, length) pairs are kept in memory, so a
    10,000-frame sequence doesn't hold every thumbnail in RAM. One handle serves appends and reads;
    with no path (nowhere writable) the data lives in memory instead."""

    def __init__(self, path: Path | None = None):
        self.path = path
        self._lock = threading.Lock()
        self._fh = None
        if path is not None:
            try:
                self._fh = open(path, "a+b")  # noqa: SIM115 (lives as long as the store)
            except OSError:
                self.path = None
        if self._fh is None:
            self._fh = io.BytesIO()

    def append(self, data: bytes) -> tuple:
        with self._lock:
            self._fh.seek(0, 2)
            off = self._fh.tell()
            self._fh.write(data)
            return off, len(data)

    def read(self, off: int, length: int) -> bytes:
        with self._lock:
            if self._fh is None:
                raise OSError("thumbnail store is closed")
            self._fh.seek(off)
            data = self._fh.read(length)
        if len(data) != length:
            raise OSError("thumbnail cache is damaged - delete the _timelapse_studio folder and analyze again")
        return data

    def flush(self) -> None:
        with self._lock:
            if self._fh is not None:
                self._fh.flush()

    def close(self) -> None:
        with self._lock:
            if self._fh is not None:
                self._fh.close()
                self._fh = None


@dataclass
class Analysis:
    folder: str
    frames: list            # list[Frame] that were measured successfully
    hist: np.ndarray        # (n, 256) float32
    thumb_refs: list        # [(offset, length)] of each frame's preview JPEG in `store`
    truncated: list         # names of JPEGs that look truncated
    failed: list            # (name, error) frames that could not be decoded (excluded)
    store: ThumbStore | None = None

    @property
    def means(self) -> np.ndarray:
        return self.hist.astype(np.float64) @ LEVELS

    def thumb(self, i: int) -> Image.Image:
        return Image.open(io.BytesIO(self.store.read(*self.thumb_refs[i]))).convert("RGB")

    def close(self) -> None:
        if self.store is not None:
            self.store.close()


_BLOB_RE = re.compile(r"thumbs(?:-(\d+))?\.bin")
_COMPACT_SLACK = 16 * 1024 * 1024


def _load_index(pdir: Path):
    """Return (blob file name, {name: (mtime, fsize, hist, offset, length, version)})."""
    try:
        with np.load(pdir / "cache.npz", allow_pickle=False) as z:
            names, mt, fs, hist = z["names"], z["mtimes"], z["fsizes"], z["hist"]
            if "toff" in z.files:
                blob, toff, tlen, ver = str(z["blob"]), z["toff"], z["tlen"], z["ver"]
            else:                                     # format 1: one contiguous thumbs.bin
                offs = z["offs"]
                blob, toff, tlen, ver = "thumbs.bin", offs[:-1], np.diff(offs), np.ones(len(names), np.int64)
        if not _BLOB_RE.fullmatch(blob):
            return "", {}
        size = (pdir / blob).stat().st_size
        return blob, {str(names[i]): (float(mt[i]), int(fs[i]), hist[i], int(toff[i]), int(tlen[i]), int(ver[i]))
                      for i in range(len(names)) if int(toff[i]) + int(tlen[i]) <= size}
    except Exception:
        return "", {}


def _save_index(pdir: Path, blob: str, frames, hist, refs, valid) -> None:
    idx = [i for i in range(len(frames)) if valid[i]]
    try:
        np.savez(pdir / "cache.part.npz",
                 blob=np.array(blob), names=np.array([frames[i].name for i in idx], dtype=str),
                 mtimes=np.array([frames[i].mtime for i in idx], dtype=np.float64),
                 fsizes=np.array([frames[i].fsize for i in idx], np.int64),
                 hist=hist[idx] if idx else np.zeros((0, 256), np.float32),
                 toff=np.array([refs[i][0] for i in idx], np.int64),
                 tlen=np.array([refs[i][1] for i in idx], np.int64),
                 ver=np.full(len(idx), CACHE_VERSION, np.int64))
        os.replace(pdir / "cache.part.npz", pdir / "cache.npz")
    except OSError:
        pass   # the cache is an optimisation only


def _new_blob_name(pdir: Path) -> str:
    gens = [int(m.group(1) or 0) for p in pdir.glob("thumbs*.bin") if (m := _BLOB_RE.fullmatch(p.name))]
    return f"thumbs-{max(gens, default=0) + 1}.bin"


def _remove_other_blobs(pdir: Path, keep: str) -> None:
    for p in pdir.glob("thumbs*.bin"):
        if p.name != keep and _BLOB_RE.fullmatch(p.name):
            try:
                p.unlink()
            except OSError:
                pass   # still open elsewhere (Windows); removed next time


def _open_store(pdir: Path, blob: str, refs: list, valid: list):
    """Reuse the existing thumbnail file, or copy the live thumbnails into a new one when most of
    the old file is stale (frames re-exported or deleted). Never rewrites a file in place, so a
    window still showing the previous analysis keeps reading valid data."""
    old = pdir / blob if blob else None
    size = old.stat().st_size if old is not None and old.exists() else 0
    live = sum(refs[i][1] for i in range(len(refs)) if valid[i])
    if old is not None and size <= 2 * live + _COMPACT_SLACK:
        return blob, ThumbStore(old)
    new = _new_blob_name(pdir)
    store = ThumbStore(pdir / new)
    if live:
        with open(old, "rb") as src:
            for i in range(len(refs)):
                if valid[i]:
                    src.seek(refs[i][0])
                    refs[i] = store.append(src.read(refs[i][1]))
    return new, store


def _cache_current(ver: int, f: Frame) -> bool:
    """Is a cached measurement from cache version `ver` still right for this frame?"""
    if ver >= CACHE_VERSION:
        return True
    if f.marked_adobe:
        return False                       # before v4, these were measured unconverted
    if f.bits > 8:
        return ver >= 3                    # before v3, 16-bit frames were measured at 8 bits
    return ver >= 2 or is_srgb(f.icc)      # before v2, non-sRGB frames were measured unconverted


def analyze(folder, frames: list[Frame], progress: Progress = None, cancel=None,
            workers: int = 0, use_cache: bool = True) -> Analysis:
    """Measure every frame (reusing the on-disk cache for unchanged files)."""
    frames = [f for f in frames if not f.error]
    pdir = project_dir(folder)
    blob, cached = _load_index(pdir) if use_cache else ("", {})
    n = len(frames)
    hist = np.zeros((n, 256), np.float32)
    refs: list = [(0, 0)] * n
    valid = [False] * n
    truncated, failed = [], []
    todo = []
    for i, f in enumerate(frames):
        c = cached.get(f.name)
        if c and abs(c[0] - f.mtime) < 1e-3 and c[1] == f.fsize and _cache_current(c[5], f):
            hist[i], refs[i], valid[i] = c[2], (c[3], c[4]), True
        else:
            todo.append(i)
    done = n - len(todo)
    _report(progress, done, n, "Using cached measurements" if done else "Measuring brightness")

    try:
        blob, store = _open_store(pdir, blob, refs, valid)
    except OSError:
        blob, store = "", ThumbStore(None)
        valid = [False] * n
        todo = list(range(n))
    persist = store.path is not None

    def save():
        if persist:
            store.flush()
            _save_index(pdir, blob, frames, hist, refs, valid)

    def job(i):
        try:
            return i, measure_frame(frames[i]), None
        except Exception as e:
            return i, None, str(e) or e.__class__.__name__

    try:
        if todo:
            last_save = time.time()
            ex = ThreadPoolExecutor(workers or default_workers())
            try:
                for i, res, err in ex.map(job, todo):
                    if cancel is not None and cancel.is_set():
                        ex.shutdown(wait=False, cancel_futures=True)
                        save()
                        raise Cancelled()
                    if err:
                        failed.append((frames[i].name, err))
                    else:
                        h, thumb, tr = res
                        hist[i], refs[i], valid[i] = h, store.append(thumb), True
                        if tr:
                            truncated.append(frames[i].name)
                    done += 1
                    _report(progress, done, n, frames[i].name)
                    if time.time() - last_save > 15:
                        save()
                        last_save = time.time()
            finally:
                ex.shutdown(wait=True, cancel_futures=True)
        save()
        if persist:
            _remove_other_blobs(pdir, blob)
    except BaseException:
        store.close()
        raise

    keep = [i for i in range(n) if valid[i]]
    return Analysis(str(folder), [frames[i] for i in keep], hist[keep], [refs[i] for i in keep],
                    truncated, failed, store)


# --------------------------------------------------------------------------------------
# Target curve fitting
# --------------------------------------------------------------------------------------
DIRECTIONS = {"auto": "Auto-detect", "down": "Getting darker (sunset)",
              "up": "Getting brighter (sunrise)", "none": "No direction constraint"}
METHODS = {"gain": "Exposure gain (like aperture/shutter flicker)",
           "gamma": "Midtones curve (never clips highlights)"}


@dataclass
class CurveParams:
    smooth_frames: float = 120.0   # changes faster than ~this many frames are treated as flicker
    direction: str = "auto"        # auto | down | up | none
    monotonic: float = 50.0        # 0..100  penalty for the curve reversing direction (cloud dips)
    outliers: float = 50.0         # 0..100  how hard single bad frames are ignored
    strength: float = 100.0        # 0..100  % of the correction applied
    max_ev: float = 1.0            # largest correction per frame, in stops
    method: str = "gain"           # gain | gamma
    anchors: list = field(default_factory=list)   # [[frame, brightness], ...]

    @classmethod
    def from_dict(cls, d: dict) -> "CurveParams":
        names = {f.name for f in fields(cls)}
        return cls(**{k: v for k, v in (d or {}).items() if k in names})


@dataclass
class Fit:
    original: np.ndarray     # measured mean brightness per frame
    target: np.ndarray       # fitted target curve
    result: np.ndarray       # predicted brightness after correction (strength / clamp applied)
    ev: np.ndarray           # applied change in stops
    param: np.ndarray        # per-frame gain k or gamma
    weight: np.ndarray       # robust weight 0..1 (low = treated as outlier)
    direction: str           # resolved direction
    method: str

    @staticmethod
    def jumpiness(x) -> float:
        x = np.asarray(x, float)
        return float(np.mean(np.abs(np.diff(x)))) if len(x) > 1 else 0.0


def resolve_direction(x: np.ndarray, direction: str) -> str:
    if direction in ("up", "down", "none"):
        return direction
    n = len(x)
    if n < 6:
        return "none"
    k = max(3, n // 10)
    a, b = np.median(x[:k]), np.median(x[-k:])
    if abs(b - a) < 0.02 * max(float(np.median(x)), 1.0):
        return "none"
    return "up" if b > a else "down"


_BANDS: dict = {}


def _d2_bands(n: int):
    """Diagonals of D2'D2 (D2 = second-difference matrix), cached per n."""
    if n not in _BANDS:
        r = np.arange(n - 2)
        d0 = np.zeros(n)
        np.add.at(d0, r, 1.0)
        np.add.at(d0, r + 1, 4.0)
        np.add.at(d0, r + 2, 1.0)
        d1 = np.zeros(n - 1)
        np.add.at(d1, r, -2.0)
        np.add.at(d1, r + 1, -2.0)
        d2 = np.ones(n - 2)
        if len(_BANDS) > 16:
            _BANDS.clear()
        _BANDS[n] = (d0, d1, d2)
    return _BANDS[n]


def smoothness_lambda(frames: float) -> float:
    """Whittaker lambda whose cut-off period is ~`frames` frames: P = 2*pi*lam^(1/4)."""
    return (max(float(frames), 2.0) / (2 * np.pi)) ** 4


def monotonic_lambda(strength: float) -> float:
    # 50 (default) ~ 1600: mostly monotonic, small reversals allowed; 100 ~ 1.6e6: practically strict
    return 0.0 if strength <= 0 else 10 ** (0.2 + 6 * strength / 100.0)


def fit_curve(x: np.ndarray, p: CurveParams):
    """Return (target, robust weights, resolved direction)."""
    x = np.asarray(x, float)
    n = len(x)
    direction = resolve_direction(x, p.direction)
    w = np.ones(n)
    wa = np.zeros(n)
    av = np.zeros(n)
    for a in p.anchors:
        k = int(round(a[0]))
        if 0 <= k < n:
            wa[k], av[k] = ANCHOR_WEIGHT, float(a[1])
    if n < 3:
        t = np.where(wa > 0, av, x)
        return t, w, direction

    lam = smoothness_lambda(p.smooth_frames)
    d0, d1, d2 = _d2_bands(n)
    lam_m = monotonic_lambda(p.monotonic) if direction != "none" else 0.0
    s = 1.0 if direction == "up" else -1.0
    c = None if p.outliers <= 0 else 6.0 - 5.0 * min(p.outliers, 100) / 100.0   # Huber threshold (sigmas)
    v = np.zeros(n - 1)
    t = x.copy()
    ab = np.zeros((3, n))
    for _ in range(60):
        diag = w + wa + lam * d0
        off1 = lam * d1
        if lam_m:
            diag = diag + lam_m * (np.r_[v, 0.0] + np.r_[0.0, v])
            off1 = off1 - lam_m * v
        ab[0, 2:] = lam * d2
        ab[1, 1:] = off1
        ab[2, :] = diag
        t_new = solveh_banded(ab, w * x + wa * av, check_finite=False)
        changed = False
        if lam_m:
            v_new = (s * np.diff(t_new) < 0).astype(float)
            changed = not np.array_equal(v_new, v)
            v = v_new
        if c is not None:
            r = x - t_new
            sig = 1.4826 * np.median(np.abs(r - np.median(r))) + 1e-6
            u = np.abs(r) / (c * sig)
            w_new = np.where(u <= 1.0, 1.0, 1.0 / np.maximum(u, 1e-12))
            changed = changed or float(np.max(np.abs(w_new - w))) > 1e-3
            w = w_new
        delta = float(np.max(np.abs(t_new - t)))
        t = t_new
        if not changed and delta < 1e-4:
            break
    return t, w, direction


def _mean_after(H: np.ndarray, prm: np.ndarray, method: str) -> np.ndarray:
    if method == "gamma":
        vals = 255.0 * (LEVELS[None, :] / 255.0) ** prm[:, None]
    else:
        vals = np.minimum(255.0, LEVELS[None, :] * prm[:, None])
    return (H * vals).sum(1)


def solve_params(hist: np.ndarray, goal: np.ndarray, method: str):
    """Per-frame gain (or gamma) that moves each frame's mean luma to `goal`."""
    H = np.asarray(hist, np.float64)
    goal = np.clip(goal, 0.5, 254.5)
    lo = np.full(len(goal), -4.0)
    hi = np.full(len(goal), 4.0)
    for _ in range(36):
        mid = 0.5 * (lo + hi)
        low = _mean_after(H, np.exp(mid), method) < goal
        if method == "gamma":            # larger gamma = darker
            hi = np.where(low, mid, hi)
            lo = np.where(low, lo, mid)
        else:
            lo = np.where(low, mid, lo)
            hi = np.where(low, hi, mid)
    prm = np.exp(0.5 * (lo + hi))
    return prm, _mean_after(H, prm, method)


def fit_target(means: np.ndarray, p: CurveParams, hist: np.ndarray | None = None) -> Fit:
    x = np.asarray(means, float)
    t, w, direction = fit_curve(x, p)
    xs = np.maximum(x, 1e-6)
    lim = 2.0 ** (max(p.max_ev, 0.01) / GAMMA)
    ratio = np.clip(t / xs, 1 / lim, lim) ** (np.clip(p.strength, 0, 100) / 100.0)
    goal = xs * ratio
    if hist is not None and len(hist) == len(x):
        prm, result = solve_params(hist, goal, p.method)
    else:
        prm = ratio if p.method == "gain" else np.ones_like(ratio)
        result = goal
    ev = GAMMA * np.log2(np.maximum(result, 1e-6) / xs)
    return Fit(x, t, result, ev, prm, w, direction, p.method)


def make_lut(prm: float, method: str) -> list:
    if method == "gamma":
        lut = 255.0 * (LEVELS / 255.0) ** prm
    else:
        lut = LEVELS * prm
    return np.clip(np.round(lut), 0, 255).astype(np.uint8).tolist() * 3


def apply_correction(img: Image.Image, prm: float, method: str) -> Image.Image:
    return img.point(make_lut(float(prm), method))


def correct_float(a: np.ndarray, prm: float, method: str) -> np.ndarray:
    """The same correction on float pixel values (0-255 scale), without 8-bit rounding."""
    a = np.clip(a, 0.0, 255.0)
    if method == "gamma":
        return 255.0 * np.power(a / 255.0, float(prm))
    return np.minimum(a * float(prm), 255.0)


# --------------------------------------------------------------------------------------
# Output
# --------------------------------------------------------------------------------------
CODECS = {"h264": ("H.264 (MP4) - plays everywhere", ".mp4"),
          "h265": ("H.265 / HEVC (MP4) - smaller files", ".mp4"),
          "prores": ("ProRes 422 HQ (MOV) - for further editing", ".mov")}
SIZE_PRESETS = [("4K UHD  3840x2160", 3840, 2160), ("1080p  1920x1080", 1920, 1080),
                ("1440p  2560x1440", 2560, 1440), ("DCI 4K  4096x2160", 4096, 2160),
                ("8K UHD  7680x4320", 7680, 4320)]
FIT_MODES = {"crop": "Crop to fill", "fit": "Fit (black bars)", "stretch": "Stretch"}
PRESETS = ["ultrafast", "veryfast", "fast", "medium", "slow"]


@dataclass
class OutputParams:
    path: str = ""
    fps: float = 30.0
    width: int = 3840
    height: int = 2160
    fit: str = "crop"
    codec: str = "h264"
    crf: int = 16
    preset: str = "veryfast"
    save_frames: bool = False
    workers: int = 0

    @classmethod
    def from_dict(cls, d: dict) -> "OutputParams":
        names = {f.name for f in fields(cls)}
        return cls(**{k: v for k, v in (d or {}).items() if k in names})


GENERIC_NAMES = {"lr", "jpg", "jpeg", "export", "exports", "output", "out", "images", "frames",
                 "raw", "tif", "tiff", "png", "edited", "final"}


def sequence_name(folder) -> str:
    p = Path(folder).resolve()
    name = p.name
    if (name.lower() in GENERIC_NAMES or len(name) <= 2) and p.parent.name:
        name = p.parent.name
    return re.sub(r'[<>:"/\\|?*]', "_", name)


def default_output_path(folder, out: OutputParams) -> str:
    ext = CODECS.get(out.codec, CODECS["h264"])[1]
    return str(Path(folder) / f"{sequence_name(folder)}_deflickered_{out.width}x{out.height}_{out.fps:g}fps{ext}")


def ffmpeg_exe() -> str:
    try:
        import imageio_ffmpeg
        exe = imageio_ffmpeg.get_ffmpeg_exe()
        if exe and os.path.exists(exe):
            return exe
    except Exception:
        pass
    exe = shutil.which("ffmpeg")
    if exe:
        return exe
    raise RuntimeError("ffmpeg not found. Install it with:  pip install imageio-ffmpeg")


def _even(v: int) -> int:
    return max(2, int(v) // 2 * 2)


def frame_rate_arg(fps: float) -> str:
    """ffmpeg rate string; 23.976 / 29.97 / 59.94 become the exact NTSC rationals (24000/1001, ...)."""
    if abs(fps - round(fps)) < 1e-6:
        return str(int(round(fps)))
    ntsc = fps * 1.001
    if abs(ntsc - round(ntsc)) < 0.01:
        return f"{int(round(ntsc)) * 1000}/1001"
    fr = Fraction(fps).limit_denominator(1000)
    return f"{fr.numerator}/{fr.denominator}"


def high_precision(out: OutputParams) -> bool:
    """10-bit ProRes gets a 16-bit pipeline: resize and correction in float, no 8-bit rounding."""
    return out.codec == "prores"


def ffmpeg_command(out: OutputParams, W: int, H: int, path: str | None = None) -> list:
    cmd = [ffmpeg_exe(), "-hide_banner", "-loglevel", "error", "-y",
           "-f", "rawvideo", "-pix_fmt", "rgb48le" if high_precision(out) else "rgb24", "-video_size", f"{W}x{H}",
           "-framerate", frame_rate_arg(out.fps), "-i", "-"]
    tags = ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"]
    tagf = ",setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709"
    if out.codec == "prores":
        v = ["-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv422p10le" + tagf,
             "-c:v", "prores_ks", "-profile:v", "3", "-vendor", "apl0"]
    else:
        v = ["-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p" + tagf,
             "-c:v", "libx265" if out.codec == "h265" else "libx264",
             "-crf", str(int(out.crf)), "-preset", out.preset]
        if out.codec == "h265":
            v += ["-tag:v", "hvc1", "-x265-params", "log-level=error"]
        v += ["-movflags", "+faststart"]
    return cmd + v + tags + [path or out.path]


def _decode_for_output(frame: Frame, W: int, H: int, mode: str) -> Image.Image:
    rot = _pil_orientation(frame) in (5, 6, 7, 8)

    def draft_size(size):                        # decode JPEG at the smallest scale >= output
        sw, sh = (size[1], size[0]) if rot else size
        s = max(W / sw, H / sh) if mode == "crop" else min(W / sw, H / sh)
        req = (max(1, int(sw * s)), max(1, int(sh * s)))
        return req[::-1] if rot else req

    return _orient(_decode_rgb(frame.path, draft_size), _pil_orientation(frame))


def _fit(img: Image.Image, W: int, H: int, mode: str) -> Image.Image:
    """Resize to W x H by crop / fit / stretch. Works for "RGB" and single-channel "F" images."""
    w, h = img.size
    L = Image.Resampling.LANCZOS
    if mode == "stretch" or (w, h) == (W, H):
        return img if (w, h) == (W, H) else img.resize((W, H), L)
    if mode == "crop":
        s = max(W / w, H / h)
        nw, nh = max(W, round(w * s)), max(H, round(h * s))
        img = img.resize((nw, nh), L)
        x0, y0 = (nw - W) // 2, (nh - H) // 2
        return img.crop((x0, y0, x0 + W, y0 + H))
    s = min(W / w, H / h)
    nw, nh = min(W, max(1, round(w * s))), min(H, max(1, round(h * s)))
    canvas = Image.new(img.mode, (W, H))
    canvas.paste(img.resize((nw, nh), L), ((W - nw) // 2, (H - nh) // 2))
    return canvas


def _prescale_size(frame: Frame, W: int, H: int, mode: str) -> tuple[int, int]:
    """The size _fit() would resize this frame to (after orientation), so ffmpeg can do that resize."""
    w, h = frame.width, frame.height
    if mode == "stretch":
        return W, H
    if mode == "crop":
        s = max(W / w, H / h)
        return max(W, round(w * s)), max(H, round(h * s))
    s = min(W / w, H / h)
    return min(W, max(1, round(w * s))), min(H, max(1, round(h * s)))


def _render_float(frame: Frame, W: int, H: int, mode: str) -> np.ndarray:
    """The frame at output size as float32 (H, W, 3), 0-255 scale, uncorrected."""
    if frame.bits > 8:
        a = decode_float(frame, _prescale_size(frame, W, H, mode))
        chans = [Image.fromarray(np.ascontiguousarray(a[..., c]), "F") for c in range(3)]
    else:
        chans = [c.convert("F") for c in _decode_for_output(frame, W, H, mode).split()]
    return np.stack([np.asarray(_fit(c, W, H, mode), dtype=np.float32) for c in chans], axis=-1)


def load_for_output(frame: Frame, W: int, H: int, mode: str = "crop") -> Image.Image:
    """The frame at output size, uncorrected (8-bit RGB)."""
    if frame.bits > 8:
        a = _render_float(frame, W, H, mode)
        return Image.fromarray(np.clip(np.rint(a), 0, 255).astype(np.uint8), "RGB")
    return _fit(_decode_for_output(frame, W, H, mode), W, H, mode)


def render_frame(frame: Frame, W: int, H: int, mode: str, prm: float, method: str, hi: bool = False):
    """Decode, correct and resize one frame. Returns (raw rgb24 / rgb48le bytes, 8-bit Image).

    8-bit frames, 8-bit output: the correction is applied before downscaling, so the rounding gaps a
    gain leaves in the histogram are averaged away by the resize. 16-bit output (ProRes) or 16-bit
    frames: resize and correction run in float, rounded once at the end."""
    if not hi and frame.bits <= 8:
        img = _fit(apply_correction(_decode_for_output(frame, W, H, mode), prm, method), W, H, mode)
        return img.tobytes(), img
    a = correct_float(_render_float(frame, W, H, mode), prm, method)
    if not hi:
        img = Image.fromarray(np.clip(np.rint(a), 0, 255).astype(np.uint8), "RGB")
        return img.tobytes(), img
    a16 = np.clip(a * 257.0 + 0.5, 0, 65535).astype("<u2")
    return a16.tobytes(), Image.fromarray((a16 >> 8).astype(np.uint8), "RGB")


def write_report(path: str, analysis: Analysis, fit: Fit) -> None:
    with open(path, "w", newline="", encoding="utf-8") as fh:
        wr = csv.writer(fh)
        wr.writerow(["frame", "file", "original_brightness", "target", "result", "correction_ev", "weight"])
        for i, f in enumerate(analysis.frames):
            wr.writerow([i, f.name, f"{fit.original[i]:.3f}", f"{fit.target[i]:.3f}",
                         f"{fit.result[i]:.3f}", f"{fit.ev[i]:+.4f}", f"{fit.weight[i]:.3f}"])


@dataclass
class RenderResult:
    path: str
    replaced: list = field(default_factory=list)   # [(frame name, error)] frames that could not be read
    sidecar: str = ""                              # <video>.tls.json ("" if it could not be written)


# --------------------------------------------------------------------------------------
# Render sidecar: <video>.tls.json (format documented in docs/sidecar-format.md)
# --------------------------------------------------------------------------------------
SIDECAR_SCHEMA = "timelapse-studio/render"
SIDECAR_VERSION = 1


def sidecar_path(video) -> Path:
    p = Path(video)
    return p.with_name(p.name + ".tls.json")


def _relative(target, start) -> str | None:
    """`target` relative to the folder `start`, with "/" separators; None if impossible (other drive)."""
    try:
        return Path(os.path.relpath(Path(target).resolve(), Path(start).resolve())).as_posix()
    except ValueError:
        return None


def _taken_iso(taken: str) -> str | None:
    """EXIF "YYYY:MM:DD HH:MM:SS" -> "YYYY-MM-DDTHH:MM:SS" (local camera time, no zone)."""
    m = re.match(r"(\d{4}):(\d{2}):(\d{2})[ T](\d{2}):(\d{2}):(\d{2})", taken or "")
    return f"{m[1]}-{m[2]}-{m[3]}T{m[4]}:{m[5]}:{m[6]}" if m else None


def source_region(frame: Frame, W: int, H: int, mode: str) -> list[int]:
    """[left, top, right, bottom] of the source frame (after EXIF rotation) that is visible in the video."""
    w, h = frame.width, frame.height
    if mode != "crop":
        return [0, 0, w, h]
    s = max(W / w, H / h)
    cw, ch = min(w, W / s), min(h, H / s)
    x0, y0 = round((w - cw) / 2), round((h - ch) / 2)
    return [x0, y0, x0 + round(cw), y0 + round(ch)]


def render_metadata(analysis: Analysis, fit: Fit, out: OutputParams, video, replaced=(),
                    curve: CurveParams | None = None, order: str | None = None, files: dict | None = None) -> dict:
    """The sidecar contents. Only file names and relative paths: no absolute paths."""
    from datetime import datetime, timezone

    frames = analysis.frames
    video = Path(video)
    W, H = _even(out.width), _even(out.height)
    hi = high_precision(out)
    first, last = frames[0], frames[-1]
    deep = sorted({f.bits for f in frames})
    return {
        "schema": SIDECAR_SCHEMA,
        "schema_version": SIDECAR_VERSION,
        "created": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "app": {"name": "Timelapse Studio", "version": VERSION},
        "video": {
            "file": video.name,
            "codec": out.codec,
            "width": W, "height": H,
            "fps": out.fps,
            "frame_rate": frame_rate_arg(out.fps),
            "frames": len(frames),
            "duration_s": round(len(frames) / out.fps, 3) if out.fps else None,
            "bit_depth": 10 if hi else 8,
            "pixel_format": "yuv422p10le" if hi else "yuv420p",
            "colour": "bt709",
            "fit": out.fit,
            "crf": None if out.codec == "prores" else int(out.crf),
            "preset": None if out.codec == "prores" else out.preset,
        },
        "source": {
            "folder": _relative(analysis.folder, video.parent),
            "folder_name": Path(analysis.folder).resolve().name,
            "frame_count": len(frames),
            "first_frame": first.name,
            "last_frame": last.name,
            "first_taken": _taken_iso(first.taken),
            "last_taken": _taken_iso(last.taken),
            "order": order,
            "width": first.width, "height": first.height,
            "bit_depth": deep[-1] if deep else 8,
            "region": source_region(first, W, H, out.fit),
            "replaced_frames": [{"file": n, "error": e} for n, e in replaced],
        },
        "deflicker": {
            **(asdict(curve) if curve is not None else {}),
            "method": fit.method,
            "direction_resolved": fit.direction,
            "flicker_before": round(Fit.jumpiness(fit.original), 4),
            "flicker_after_predicted": round(Fit.jumpiness(fit.result), 4),
            "correction_ev_min": round(float(np.min(fit.ev)), 4) if len(fit.ev) else 0.0,
            "correction_ev_max": round(float(np.max(fit.ev)), 4) if len(fit.ev) else 0.0,
        },
        "files": files or {},
    }


def add_sidecar_files(video, **files) -> None:
    """Record extra files written next to the video (e.g. the chart the GUI exports) in its sidecar."""
    p = sidecar_path(video)
    try:
        meta = json.loads(p.read_text(encoding="utf-8"))
        meta.setdefault("files", {}).update(files)
        write_sidecar(meta, video)
    except (OSError, ValueError):
        pass


def write_sidecar(meta: dict, video) -> str:
    """Write <video>.tls.json atomically; returns its path."""
    p = sidecar_path(video)
    tmp = p.with_name(p.name + ".part")
    tmp.write_text(json.dumps(meta, indent=2, ensure_ascii=False), encoding="utf-8")
    os.replace(tmp, p)
    return str(p)


def partial_path(path) -> Path:
    p = Path(path)
    return p.with_name(f"{p.stem}.partial{p.suffix}")


def render(analysis: Analysis, fit: Fit, out: OutputParams, progress: Progress = None, cancel=None,
           curve: CurveParams | None = None, order: str | None = None) -> RenderResult:
    """Correct every frame and encode the video.

    Next to the video it writes <name>_brightness.csv (per-frame data) and <name>.<ext>.tls.json
    (sidecar with the source and settings; `curve` and `order` are recorded in it when given).

    The video is written to <name>.partial.<ext> and renamed when it is complete, so a cancelled,
    failed or killed render never leaves a truncated file under the real name (and never destroys
    an existing video). A frame that cannot be read (after retries) is replaced by the previous good
    frame so a long render is not lost; those frames are listed in RenderResult.replaced."""
    frames = analysis.frames
    n = len(frames)
    if n == 0:
        raise RuntimeError("Nothing to render")
    W, H = _even(out.width), _even(out.height)
    hi = high_precision(out)
    outp = Path(out.path)
    outp.parent.mkdir(parents=True, exist_ok=True)
    tmp = partial_path(outp)
    frames_dir = None
    if out.save_frames:
        frames_dir = outp.parent / f"{outp.stem}_frames"
        frames_dir.mkdir(exist_ok=True)

    cmd = ffmpeg_command(out, W, H, str(tmp))
    flags = getattr(subprocess, "CREATE_NO_WINDOW", 0) if os.name == "nt" else 0
    proc = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
                            stderr=subprocess.PIPE, creationflags=flags)
    errbuf: list = []
    t_err = threading.Thread(target=lambda: errbuf.append(proc.stderr.read()), daemon=True)
    t_err.start()

    def work(i: int):
        try:
            data, img = render_frame(frames[i], W, H, out.fit, fit.param[i], fit.method, hi)
        except OSError as e:
            return e
        if frames_dir is not None:
            img.save(frames_dir / f"{i + 1:05d}.jpg", quality=95)
        return data

    workers = out.workers or default_workers()
    q: deque = deque()
    ok = False
    replaced: list = []
    last_good = None
    try:
        with ThreadPoolExecutor(workers) as ex:
            nxt = 0
            try:
                for i in range(n):
                    while nxt < n and len(q) < workers * 2:
                        q.append(ex.submit(work, nxt))
                        nxt += 1
                    data = q.popleft().result()
                    _check_cancel(cancel)
                    if isinstance(data, Exception):
                        if last_good is None:
                            raise RuntimeError(f"First frame cannot be read: {data}")
                        replaced.append((frames[i].name, str(data)))
                        data = last_good
                    last_good = data
                    try:
                        proc.stdin.write(data)
                    except (BrokenPipeError, OSError):
                        proc.wait()
                        t_err.join(2)
                        raise RuntimeError("ffmpeg stopped:\n" + b"".join(errbuf).decode(errors="replace")) from None
                    _report(progress, i + 1, n, frames[i].name)
            finally:
                for f in q:
                    f.cancel()
        proc.stdin.close()
        rc = proc.wait()
        t_err.join(5)
        if rc != 0:
            raise RuntimeError("ffmpeg failed:\n" + b"".join(errbuf).decode(errors="replace"))
        ok = True
    finally:
        if not ok:
            try:
                proc.kill()
            except Exception:
                pass
            try:
                proc.wait(5)
            except Exception:
                pass
            try:
                tmp.unlink()
            except OSError:
                pass
    try:
        os.replace(tmp, outp)
    except OSError as e:
        raise RuntimeError(f"The video was rendered to {tmp.name} but could not be renamed to {outp.name} "
                           f"(is it open in another program?): {e}") from e
    csv_path = outp.with_name(outp.stem + "_brightness.csv")
    try:
        write_report(str(csv_path), analysis, fit)
    except OSError:
        csv_path = None
    sidecar = ""
    try:
        files = {"brightness_csv": csv_path.name if csv_path else None,
                 "frames_dir": frames_dir.name if frames_dir is not None else None}
        meta = render_metadata(analysis, fit, out, outp, replaced, curve, order, files)
        sidecar = write_sidecar(meta, outp)
    except (OSError, ValueError, TypeError):
        pass
    return RenderResult(str(outp), replaced, sidecar)


# --------------------------------------------------------------------------------------
# Settings persistence
# --------------------------------------------------------------------------------------
def save_settings(folder, curve: CurveParams, out: OutputParams, extra: dict | None = None) -> None:
    try:
        d = {"version": VERSION, "curve": asdict(curve), "output": asdict(out)}
        d.update(extra or {})
        p = project_dir(folder) / "settings.json"
        tmp = p.with_suffix(".part")
        tmp.write_text(json.dumps(d, indent=2), encoding="utf-8")
        os.replace(tmp, p)
    except OSError:
        pass


def load_settings(folder):
    """Return (CurveParams, OutputParams, extra dict) or None."""
    try:
        d = json.loads((project_dir(folder) / "settings.json").read_text(encoding="utf-8"))
        extra = {k: v for k, v in d.items() if k not in ("curve", "output")}
        return CurveParams.from_dict(d.get("curve")), OutputParams.from_dict(d.get("output")), extra
    except Exception:
        return None
