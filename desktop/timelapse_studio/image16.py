"""16-bit frames (TIFF / PNG): decoding without the 8-bit reduction, and conversion to sRGB.

Pillow reads 16-bit RGB TIFF and PNG files as 8-bit (it keeps only the high byte), and its colour
management (LittleCMS) works on 8-bit images only. So 16-bit frames are decoded by the bundled ffmpeg
(which also handles LZW / Deflate / PackBits compression and tiled TIFFs) into 16-bit RGB, and
converted to sRGB here with the profile's matrix and tone curves, in floating point.

Pixel values are returned as float32 on the same 0-255 scale as 8-bit frames (a 16-bit value v becomes
v / 257), so measurement and correction code is shared with the 8-bit path.
"""
from __future__ import annotations

import os
import struct
import subprocess
import threading
import time
import zlib
from functools import lru_cache
from pathlib import Path

import numpy as np

_FLAGS = getattr(subprocess, "CREATE_NO_WINDOW", 0) if os.name == "nt" else 0


# --------------------------------------------------------------------------------------
# Decoding with ffmpeg
# --------------------------------------------------------------------------------------
def decode16(path: str, size: tuple[int, int], out_size: tuple[int, int] | None = None, gray: bool = False,
             scaler: str = "lanczos", retries: int = 4) -> np.ndarray:
    """Decode one 16-bit TIFF / PNG to a uint16 array (h, w, 3), optionally resized by ffmpeg.

    `size` is the file's pixel size (before EXIF rotation), `out_size` the size to scale to.
    EXIF orientation is NOT applied here (the caller does it, as for 8-bit frames)."""
    from .engine import ffmpeg_exe

    w, h = out_size or size
    demux = "png_pipe" if path.lower().endswith(".png") else "tiff_pipe"
    cmd = [ffmpeg_exe(), "-hide_banner", "-loglevel", "error", "-noautorotate", "-f", demux,
           "-i", "file:" + str(Path(path).resolve())]
    if out_size and tuple(out_size) != tuple(size):
        cmd += ["-vf", f"scale={w}:{h}:flags={scaler}+accurate_rnd+full_chroma_int"]
    pix = "gray16le" if gray else "rgb48le"
    cmd += ["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", pix, "-"]
    expect = w * h * (2 if gray else 6)
    last = ""
    for attempt in range(retries):
        p = subprocess.run(cmd, capture_output=True, creationflags=_FLAGS)
        if p.returncode == 0 and len(p.stdout) == expect:
            a = np.frombuffer(p.stdout, "<u2")
            if gray:
                return np.repeat(a.reshape(h, w, 1), 3, axis=2)
            return a.reshape(h, w, 3)
        lines = p.stderr.decode(errors="replace").strip().splitlines()
        last = lines[-1] if lines else f"got {len(p.stdout)} bytes, expected {expect}"
        time.sleep(0.3 * (attempt + 1))
    raise OSError(f"cannot decode {Path(path).name}: {last}")


# --------------------------------------------------------------------------------------
# ICC matrix / TRC profiles -> sRGB, in floating point
# --------------------------------------------------------------------------------------
def _xyz(tag: bytes) -> list[float]:
    if tag[:4] != b"XYZ ":
        raise ValueError("not an XYZ tag")
    return [v / 65536.0 for v in struct.unpack(">3i", tag[8:20])]


def _curve(tag: bytes, x: np.ndarray) -> np.ndarray:
    """Evaluate an ICC 'curv' or 'para' tone curve at x (0..1)."""
    kind = tag[:4]
    if kind == b"curv":
        n = struct.unpack(">I", tag[8:12])[0]
        if n == 0:
            return x.copy()
        if n == 1:
            return np.power(x, struct.unpack(">H", tag[12:14])[0] / 256.0)
        table = np.frombuffer(tag[12:12 + 2 * n], ">u2").astype(np.float64) / 65535.0
        return np.interp(x, np.linspace(0.0, 1.0, n), table)
    if kind == b"para":
        ftype = struct.unpack(">H", tag[8:10])[0]
        count = {0: 1, 1: 3, 2: 4, 3: 5, 4: 7}[ftype]
        p = [v / 65536.0 for v in struct.unpack(f">{count}i", tag[12:12 + 4 * count])]
        g = p[0]
        if ftype == 0:
            return np.power(x, g)
        a, b = p[1], p[2]
        base = np.power(np.maximum(a * x + b, 0.0), g)
        if ftype == 1:
            return np.where(x >= -b / a, base, 0.0)
        if ftype == 2:
            return np.where(x >= -b / a, base + p[3], p[3])
        if ftype == 3:
            return np.where(x >= p[4], base, p[3] * x)
        return np.where(x >= p[4], base + p[5], p[3] * x + p[6])
    raise ValueError("unsupported curve type")


@lru_cache(maxsize=16)
def parse_matrix_trc(data: bytes | None):
    """(3x3 RGB->XYZ(D50) matrix, [3 tone curves as 65536-entry float32 tables]) for a matrix/TRC
    RGB profile, or None (no profile, damaged, or LUT-based profile that needs LittleCMS)."""
    try:
        if not data or len(data) < 132 or data[16:20] != b"RGB " or data[20:24] != b"XYZ ":
            return None
        n = struct.unpack(">I", data[128:132])[0]
        tags = {}
        for k in range(n):
            sig, off, sz = struct.unpack(">4sII", data[132 + 12 * k:144 + 12 * k])
            tags[sig] = data[off:off + sz]
        if any(t in tags for t in (b"A2B0", b"A2B1", b"A2B2")):
            return None
        m = np.array([_xyz(tags[b"rXYZ"]), _xyz(tags[b"gXYZ"]), _xyz(tags[b"bXYZ"])], np.float64).T
        x = np.linspace(0.0, 1.0, 65536)
        curves = [_curve(tags[t], x).astype(np.float32) for t in (b"rTRC", b"gTRC", b"bTRC")]
        if not np.all(np.isfinite(m)) or abs(np.linalg.det(m)) < 1e-6:
            return None
        return m, curves
    except (KeyError, ValueError, struct.error, IndexError):
        return None


_SRGB = None
_SRGB_LOCK = threading.Lock()
_ENC_BITS = 20                                   # resolution of the linear -> sRGB encoding table


def _srgb_tables():
    """XYZ(D50)->linear sRGB matrix taken from LittleCMS's own sRGB profile (the target the 8-bit
    path converts to), and a table for the sRGB encoding curve."""
    global _SRGB
    with _SRGB_LOCK:
        if _SRGB is None:
            from PIL import ImageCms
            prof = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
            m, _ = parse_matrix_trc(prof)
            lin = np.linspace(0.0, 1.0, (1 << _ENC_BITS) + 1)
            enc = np.where(lin <= 0.0031308, 12.92 * lin, 1.055 * np.power(lin, 1 / 2.4) - 0.055)
            _SRGB = (np.linalg.inv(m), (enc * 255.0).astype(np.float32))
        return _SRGB


def to_srgb(a16: np.ndarray, icc: bytes | None) -> np.ndarray | None:
    """Convert uint16 RGB in the given profile to float32 sRGB on a 0-255 scale.
    Returns None if the profile can't be handled here (the caller falls back to the 8-bit path)."""
    prof = parse_matrix_trc(icc)
    if prof is None:
        return None
    m, curves = prof
    inv, enc = _srgb_tables()
    lin = np.empty(a16.shape, np.float32)
    for c in range(3):
        lin[..., c] = curves[c][a16[..., c]]
    t = (inv @ m).astype(np.float32)                     # source linear RGB -> linear sRGB
    out = lin.reshape(-1, 3) @ t.T
    np.clip(out, 0.0, 1.0, out=out)                       # relative colorimetric: clip out-of-gamut colours
    idx = (out * float(1 << _ENC_BITS) + 0.5).astype(np.int32)
    return enc[idx].reshape(a16.shape)


def as_float(a16: np.ndarray) -> np.ndarray:
    """uint16 (already sRGB) to float32 on the 0-255 scale."""
    return a16.astype(np.float32) * np.float32(1.0 / 257.0)


# --------------------------------------------------------------------------------------
# Minimal 16-bit writers (used by the tests and the self-test)
# --------------------------------------------------------------------------------------
def write_tiff16(path, a: np.ndarray, icc: bytes | None = None, orientation: int = 1) -> None:
    """Uncompressed little-endian 16-bit TIFF, RGB (h, w, 3) or grey (h, w)."""
    a = np.ascontiguousarray(a, "<u2")
    h, w = a.shape[:2]
    spp = 1 if a.ndim == 2 else a.shape[2]
    data = a.tobytes()
    base = 8 + len(data)
    blob = bytearray()

    def add(b: bytes) -> int:                       # append at an even offset, return that offset
        if (base + len(blob)) % 2:
            blob.append(0)
        off = base + len(blob)
        blob.extend(b)
        return off

    bps = add(struct.pack(f"<{spp}H", *([16] * spp))) if spp > 1 else 16
    icc_off = add(icc) if icc else 0
    pos = add(b"")                                  # IFD offset
    entries = [(256, 3, 1, w), (257, 3, 1, h), (258, 3, spp, bps), (259, 3, 1, 1),
               (262, 3, 1, 2 if spp >= 3 else 1), (273, 4, 1, 8), (274, 3, 1, orientation), (277, 3, 1, spp),
               (278, 3, 1, h), (279, 4, 1, len(data)), (284, 3, 1, 1)]
    if icc:
        entries.append((34675, 7, len(icc), icc_off))
    ifd = struct.pack("<H", len(entries))
    for tag, typ, count, val in sorted(entries):
        if typ == 3 and count == 1:
            ifd += struct.pack("<HHIHH", tag, typ, count, val, 0)
        else:
            ifd += struct.pack("<HHII", tag, typ, count, val)
    ifd += struct.pack("<I", 0)
    Path(path).write_bytes(b"II*\0" + struct.pack("<I", pos) + data + bytes(blob) + ifd)


def write_png16(path, a: np.ndarray) -> None:
    """16-bit PNG, RGB (h, w, 3) or grey (h, w), no filtering."""
    a = np.ascontiguousarray(a, ">u2")
    h, w = a.shape[:2]
    colour = 0 if a.ndim == 2 else 2
    rows = a.reshape(h, -1).view(np.uint8)
    raw = np.concatenate([np.zeros((h, 1), np.uint8), rows], axis=1).tobytes()

    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    Path(path).write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 16, colour, 0, 0, 0))
                           + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b""))
