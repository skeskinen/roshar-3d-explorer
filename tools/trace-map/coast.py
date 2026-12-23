#!/usr/bin/env python3
"""Trace the coastline and add rivers from the 17th Shard's map: world/terrain/coast.bin, rivers.toml.

    python3 tools/fetch-references/fetch.py && python3 tools/trace-map/coast.py

Needs numpy and Pillow, takes about a minute. Only the outline of the land is read from `hq_map.png`:
its green channel is the distance to the shore, 127 on it and less on land. The blue channel is the
borders of nations, not rivers. `world/lore/warp.toml` says where a point of that map lies in our
world.

Two things of the coastline before stay, which is why this reads the files that it writes:
- The shore around towns, authored sites and roads, which were laid out along it.
- The rivers. That map draws them as strips of water up to 7 km wide; those become land again, and
  the ones that we did not have yet are added as lines.
"""

import struct
import tomllib
import zlib
from collections import deque
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

ROOT = Path(__file__).resolve().parents[2]
CELL = 1.28  # kilometres
W, H = 4096, 2458
REACH = 5.6  # the largest distance to the shore that is kept, kilometres
# The old shore stays within the first distance of a town or site, and fades out up to the second.
KEEP, FADE = 20.0, 45.0
# A point on each river that we did not have, in kilometres. The names are ours.
NEW_RIVERS = {
    "Herdaz west": (4250, 2155),
    "Herdaz middle": (4275, 2150),
    "Marat": (2986, 1144),
    "Vedenar west": (3369, 1104),
    "Vedenar middle": (3400, 1085),
    "Vedenar east": (3455, 1106),
    "Frostlands middle": (3694, 812),
    "Frostlands east fork": (4052, 776),
    "Deathbend valley fork": (4284, 1053),
    "Frostlands coast west": (3569, 653),
    "Frostlands coast middle": (3978, 693),
    "Frostlands coast east": (4026, 680),
}


def parts(m):
    """8-connected parts of a mask, each a list of runs (row, first, end)."""
    runs, parent, before = [], [], []

    def find(a):
        while parent[a] != a:
            parent[a] = parent[parent[a]]
            a = parent[a]
        return a

    for y in range(m.shape[0]):
        d = np.diff(np.r_[0, m[y].astype(np.int8), 0])
        here, k = [], 0
        for a, b in zip(np.flatnonzero(d > 0), np.flatnonzero(d < 0)):
            i = len(runs)
            runs.append((y, a, b))
            parent.append(i)
            here.append(i)
            while k < len(before) and runs[before[k]][2] < a:
                k += 1
            q = k
            while q < len(before) and runs[before[q]][1] <= b:
                parent[find(before[q])] = find(i)
                q += 1
        before = here
    groups = {}
    for i, run in enumerate(runs):
        groups.setdefault(find(i), []).append(run)
    return list(groups.values())


def paint(m, runs, value):
    for y, a, b in runs:
        m[y, a:b] = value


def size(runs):
    return sum(b - a for _, a, b in runs)


def bilinear(f, x, y):
    x = np.clip(x, 0, f.shape[1] - 1.001)
    y = np.clip(y, 0, f.shape[0] - 1.001)
    i, j = x.astype(int), y.astype(int)
    s, t = (x - i).astype(np.float32), (y - j).astype(np.float32)
    if f.ndim == 3:
        s, t = s[..., None], t[..., None]
    lo = f[j, i] * (1 - s) + f[j, i + 1] * s
    return lo * (1 - t) + (f[j + 1, i] * (1 - s) + f[j + 1, i + 1] * s) * t


def map_positions():
    """Where each cell of our world is on their map, in map units."""
    warp = tomllib.loads((ROOT / "world/lore/warp.toml").read_text())["warp"]
    grid, step = np.array(warp["world_km"]), warp["step"]
    across, down = grid[8, 17] - grid[8, 16], grid[9, 16] - grid[8, 16]
    back = np.linalg.inv(np.c_[across, down]) * step
    # A coarse grid is enough, because the warp bends slowly.
    world = np.stack(np.meshgrid(np.arange(W // 8 + 2), np.arange(H // 8 + 2)), -1) * 8 * CELL
    p = np.full(world.shape, 256.0)
    for _ in range(30):
        off = world - bilinear(grid, p[..., 0] / step, p[..., 1] / step)
        p += off @ back.T
        p = np.clip(p, 0, [1023.9, 511.9])
    x, y = np.meshgrid(np.arange(W) / 8, np.arange(H) / 8)
    p = bilinear(p, x, y)
    return p[..., 0], p[..., 1]


def shore_distance(land):
    """Signed distance to the shore in kilometres, positive on land, up to `REACH`."""
    to_water = np.full(land.shape, REACH + CELL, np.float32)
    to_land = to_water.copy()
    n = int(REACH / CELL) + 1
    for j in range(-n, n + 1):
        for i in range(-n, n + 1):
            d = np.hypot(i, j) * CELL
            if 0 < d < REACH + CELL:
                s = np.roll(land, (j, i), (0, 1))
                to_water[~s] = np.minimum(to_water[~s], d)
                to_land[s] = np.minimum(to_land[s], d)
    return np.clip(np.where(land, to_water - CELL / 2, CELL / 2 - to_land), -REACH, REACH)


def opened(m, cells):
    """`m` without everything narrower than `cells`."""
    image = Image.fromarray(m.astype(np.uint8) * 255)
    image = image.filter(ImageFilter.MinFilter(cells)).filter(ImageFilter.MaxFilter(cells))
    return np.asarray(image) > 0


def old_shore():
    """The stored nodes of the coastline before, and its distances on our finer cells."""
    data = (ROOT / "world/terrain/coast.bin").read_bytes()
    width, height = struct.unpack("<HH", data[4:8])
    raw = np.frombuffer(zlib.decompress(data[12:], -15), np.uint8).reshape(height, width)
    distance = ((raw & 15) - 8.0).astype(np.float32) * 0.8
    x, y = np.meshgrid(np.arange(W) / 2, np.arange(H) / 2)
    return raw, bilinear(distance, x, y)


def sites():
    """Positions of towns and authored sites, and of points along the roads, kilometres."""
    world = tomllib.loads((ROOT / "world/world.toml").read_text())
    found = [t["pos"][:2] for t in world["settlements"]]
    for road in world["roads"]:
        for a, b in zip(road["points"], road["points"][1:]):
            a, b = np.array(a[:2]), np.array(b[:2])
            n = int(np.hypot(*(b - a)) / 10_000) + 1
            found += [a + (b - a) * k / n for k in range(n + 1)]
    for path in sorted((ROOT / "world/spots").glob("*.toml")):
        for entry in tomllib.loads(path.read_text()).get("spots", []):
            found.append((entry.get("center") or entry["pos"])[:2])
    return np.array(found) / 1000


def thin_line(points, tolerance):
    if len(points) < 3:
        return points
    a, d = points[0], points[-1] - points[0]
    off = np.abs(d[0] * (points[:, 1] - a[1]) - d[1] * (points[:, 0] - a[0]))
    off /= np.hypot(*d) + 1e-9
    k = off.argmax()
    if off[k] <= tolerance:
        return points[[0, -1]]
    first, second = thin_line(points[: k + 1], tolerance), thin_line(points[k:], tolerance)
    return np.concatenate([first[:-1], second])


def centre_line(runs, wide, lines):
    """The river along a strip of water, from its mouth to its far end, in kilometres."""
    cells = {(x, y) for y, a, b in runs for x in range(a, b)}
    around = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)]

    def walk(starts):
        came, order = dict.fromkeys(starts), deque(starts)
        last = None
        while order:
            last = order.popleft()
            for i, j in around:
                n = (last[0] + i, last[1] + j)
                if n in cells and n not in came:
                    came[n] = last
                    order.append(n)
        path = [last]
        while came[path[-1]] is not None:
            path.append(came[path[-1]])
        return path[::-1]

    # The mouth is the middle of where the strip meets wider water, the lowest if there are more.
    touching = [c for c in cells if any(wide[c[1] + j, c[0] + i] for i, j in around)]
    far = walk(touching)[-1]
    back = walk([far])
    mouth = np.mean([c for c in touching if np.hypot(c[0] - back[-1][0], c[1] - back[-1][1]) < 6], 0)
    start = min(cells, key=lambda c: np.hypot(*(np.array(c) - mouth)))
    path = np.array(walk([start]), float)
    # Shortest ways hug the banks: pull every point to the middle of the strip around it.
    every = np.array(list(cells), float)
    middle = [every[np.hypot(*(every - p).T) < 5].mean(0) for p in path]
    middle[-1] = path[-1]
    path = np.array(middle)
    for _ in range(4):
        path[1:-1] = (path[:-2] + 2 * path[1:-1] + path[2:]) / 4
    path *= CELL
    # A side river starts on the river that it joins.
    near = min(lines, key=lambda line: np.hypot(*(line - path[0]).T).min())
    gap = np.hypot(*(near - path[0]).T)
    if gap.min() < 18:
        path = np.concatenate([near[[gap.argmin()]], path])
    return thin_line(path, 1.2)


def main():
    Image.MAX_IMAGE_PIXELS = None
    image = Image.open(ROOT / "references/roshar-map/hq_map.png")
    green = np.asarray(image.getchannel("G")).astype(np.float32)
    x, y = map_positions()
    wet = bilinear(green, x * 8 - 0.5, y * 8 - 0.5) > 127.5
    old_nodes, old = old_shore()

    # Rivers: narrow strips where the old map has land, all along or at the known ones.
    path = ROOT / "world/terrain/rivers.toml"
    text = path.read_text()
    rivers = tomllib.loads(text)["rivers"]
    known = {r["name"] for r in rivers}
    lines = []
    for r in rivers:
        p = np.array(r["points_km"], float)
        t = np.linspace(0, len(p) - 1, 40 * len(p))
        lines.append(np.c_[np.interp(t, range(len(p)), p[:, 0]), np.interp(t, range(len(p)), p[:, 1])])
    beside = np.zeros((H, W), bool)
    for q in np.concatenate(lines) / CELL:
        i, j = q.astype(int)
        beside[max(j - 9, 0) : j + 10, max(i - 9, 0) : i + 10] = True
    wide = opened(wet, 9)
    added = []
    for runs in parts(wet & ~wide):
        cells = size(runs)
        share = sum(int(beside[j, a:b].sum()) for j, a, b in runs) / cells
        name = None
        for n, (px, py) in NEW_RIVERS.items():
            i, j = px / CELL, py / CELL
            if any(abs(r - j) < 3 and a - 3 < i < b + 3 for r, a, b in runs) and cells > 40:
                name = n
        if name is None and share < 0.5:
            continue  # a strait or an inlet
        if name and name not in known:
            added.append((name, centre_line(runs, wide, lines)))
        for j, a, b in runs:
            wet[j, a:b] &= old[j, a:b] < 0
    for name, line in added:
        text += f'\n[[rivers]]\nname = "{name}"\npoints_km = ['
        text += ", ".join(f"[{a:.1f}, {b:.1f}]" for a, b in line) + "]\n"
        print(f"new river {name}: {np.hypot(*np.diff(line, axis=0).T).sum():.0f} km, {len(line)} points")
    path.write_text(text)

    # Around the towns the shore stays.
    distance = shore_distance(~wet)
    keep = np.zeros((H, W), np.float32)
    for sx, sy in sites():
        i0, i1 = (max(int((sx + s * FADE) / CELL), 0) for s in (-1, 1))
        j0, j1 = (max(int((sy + s * FADE) / CELL), 0) for s in (-1, 1))
        gx, gy = np.meshgrid(np.arange(i0, min(i1, W)) * CELL - sx, np.arange(j0, min(j1, H)) * CELL - sy)
        t = np.clip((FADE - np.hypot(gx, gy)) / (FADE - KEEP), 0, 1)
        part = keep[j0:j1, i0:i1]
        np.maximum(part, t * t * (3 - 2 * t), out=part)
    land = distance + (old - distance) * keep > 0

    kind = np.zeros((H, W), np.uint8)
    for runs in parts(~land):
        cells = size(runs)
        if any(j == int(1690 / CELL) and a <= 2300 / CELL < b for j, a, b in runs):
            paint(kind, runs, 2)  # the Purelake
        elif cells > 200_000:
            paint(kind, runs, 1)
        elif cells > 1500:
            paint(kind, runs, 3)
            print(f"lake of {cells * CELL**2:.0f} km2")
    land = kind == 0
    islands = [runs for runs in parts(land)]
    for runs in islands:
        if size(runs) < 5:
            paint(kind, runs, 1)
    land = kind == 0
    print(f"{sum(size(r) >= 5 for r in islands)} islands and mainlands")

    distance = shore_distance(land)[::2, ::2]
    q = np.clip(np.round(distance / 0.8), -7, 7).astype(int)
    q[(q == 0) & (distance > 0)] = 1
    lake = np.zeros((H // 2, W // 2), np.uint8)
    for v in (2, 3):
        image = Image.fromarray((kind == v).astype(np.uint8)).filter(ImageFilter.MaxFilter(5))
        lake[np.asarray(image)[::2, ::2] > 0] = v
    raw = ((q + 8) | (lake << 4)).astype(np.uint8)
    # Harbours need the shore to the metre.
    raw = np.where(keep[::2, ::2] > 0.9, old_nodes, raw)
    head = b"RSHC" + struct.pack("<HHf", raw.shape[1], raw.shape[0], CELL * 2000)
    data = head + zlib.compress(raw.tobytes(), 9)[2:-4]
    (ROOT / "world/terrain/coast.bin").write_bytes(data)
    print(f"coast.bin: {len(data)} bytes, {(q > 0).sum()} land nodes")


if __name__ == "__main__":
    main()
