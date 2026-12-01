"""Quick MuJoCo renders of a model state to PNG (debug and README figures)."""
from __future__ import annotations

import zlib
import struct

import mujoco
import numpy as np


def write_png(path, img):
    h, w, _ = img.shape
    raw = b"".join(b"\x00" + img[y].tobytes() for y in range(h))
    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b"")
    open(path, "wb").write(png)


def render(m, d, path, views=((35, -15), (125, -10), (180, -60)), lookat=None, dist=0.42, size=(480, 480), groups=(0, 1, 2)):
    r = mujoco.Renderer(m, size[1], size[0])
    opt = mujoco.MjvOption()
    for g in range(6):
        opt.geomgroup[g] = 1 if g in groups else 0
    opt.flags[mujoco.mjtVisFlag.mjVIS_TENDON] = 1
    imgs = []
    for az, el in views:
        cam = mujoco.MjvCamera()
        cam.lookat[:] = lookat if lookat is not None else d.site("cup").xpos
        cam.distance = dist
        cam.azimuth = az
        cam.elevation = el
        r.update_scene(d, cam, opt)
        imgs.append(r.render())
    write_png(path, np.concatenate(imgs, axis=1))
    r.close()
