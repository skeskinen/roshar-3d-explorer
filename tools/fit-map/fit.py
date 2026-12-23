#!/usr/bin/env python3
"""Fit the 17th Shard's map of Roshar to our world and write world/lore/warp.toml.

    python3 tools/fetch-references/fetch.py && python3 tools/fit-map/fit.py

Needs numpy and Pillow, takes about a minute. Both maps go back to the same drawing, but a straight
line fit through the cities is off by 80 km RMS, and some of our inland towns are not where that map has
them. The coastlines are the same, though: each round pairs every shore point with the nearest one of
the other map that faces the same way, then solves for a smooth grid of positions that brings the pairs
together, with less smoothing each time. The towns only give the first guess.
"""

import struct
import tomllib
import zlib
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
STEP = 32.0  # map units between grid points
COLUMNS, ROWS = 33, 17
ROUNDS = 40
# Our Hearthstone and Akinah are far from theirs.
NOT_SHARED = {"hearthstone", "akinah"}


def shores(land):
    """Points (x, y) where `land` crosses zero, and the direction inland, in grid steps."""
    gy, gx = np.gradient(land)
    points, inland = [], []
    for a, b, horizontal in ((land[:, :-1], land[:, 1:], 1), (land[:-1], land[1:], 0)):
        y, x = np.nonzero((a > 0) != (b > 0))
        t = a[y, x] / (a[y, x] - b[y, x])
        points.append(np.c_[x + t * horizontal, y + t * (1 - horizontal)])
        inland.append(np.c_[gx[y, x], gy[y, x]])
    inland = np.concatenate(inland)
    return np.concatenate(points), inland / (np.hypot(*inland.T)[:, None] + 1e-9)


def our_shore():
    data = (ROOT / "world/terrain/coast.bin").read_bytes()
    width, height, dx = struct.unpack("<HHf", data[4:12])
    raw = np.frombuffer(zlib.decompress(data[12:], -15), np.uint8).reshape(height, width)
    points, inland = shores((raw & 15) - 8.0)
    return points * dx / 1000, inland


def their_shore():
    """The green channel of their map is the distance to the shore, 127 on it and less on land."""
    Image.MAX_IMAGE_PIXELS = None
    image = Image.open(ROOT / "references/roshar-map/hq_map.png").convert("RGB")
    green = np.asarray(image)[..., 1].reshape(1024, 4, 2048, 4).mean((1, 3))
    points, inland = shores(127.5 - green)
    return (points + 0.5) / 2, inland * [1, -1]  # y goes down on their map


def bilinear(p):
    u = np.clip(p / STEP, 0, [COLUMNS - 1.001, ROWS - 1.001])
    i = u.astype(int)
    t = u - i
    corner = i[:, 1] * COLUMNS + i[:, 0]
    index = np.c_[corner, corner + 1, corner + COLUMNS, corner + COLUMNS + 1]
    (x, y) = t.T
    return index, np.c_[(1 - x) * (1 - y), x * (1 - y), (1 - x) * y, x * y]


def warp(grid, p):
    index, weight = bilinear(p)
    return (grid[index] * weight[..., None]).sum(1)


def bending():
    rows = []
    for c in range(COLUMNS * ROWS):
        x, y = c % COLUMNS, c // COLUMNS
        if 0 < x < COLUMNS - 1:
            rows.append({c - 1: 1, c: -2, c + 1: 1})
        if 0 < y < ROWS - 1:
            rows.append({c - COLUMNS: 1, c: -2, c + COLUMNS: 1})
        if x < COLUMNS - 1 and y < ROWS - 1:
            rows.append({c: 1.4, c + 1: -1.4, c + COLUMNS: -1.4, c + COLUMNS + 1: 1.4})
    m = np.zeros((len(rows), COLUMNS * ROWS))
    for r, row in enumerate(rows):
        for c, v in row.items():
            m[r, c] = v
    return m.T @ m


def solve(p, target, weight, stiffness):
    a = stiffness + 1e-6 * np.eye(COLUMNS * ROWS)
    b = np.zeros((COLUMNS * ROWS, 2))
    index, w = bilinear(p)
    for i in range(4):
        np.add.at(b, index[:, i], (weight * w[:, i])[:, None] * target)
        for j in range(4):
            np.add.at(a, (index[:, i], index[:, j]), weight * w[:, i] * w[:, j])
    return np.linalg.solve(a, b)


def nearest(a, a_inland, b, b_inland):
    """For each of `a`, the closest of `b`; facing the other way counts as up to 85 km more."""
    found = np.empty(len(a), int)
    bb = (b**2).sum(1)
    for s in range(0, len(a), 1000):
        q = a[s : s + 1000]
        d2 = (q**2).sum(1)[:, None] + bb - 2 * q @ b.T
        found[s : s + 1000] = (d2 - 3600 * a_inland[s : s + 1000] @ b_inland.T).argmin(1)
    return found, np.hypot(*(a - b[found]).T)


def main():
    towns = tomllib.loads((ROOT / "world/world.toml").read_text())["settlements"]
    towns = {t["name"]: t["pos"] for t in towns}
    places = tomllib.loads((ROOT / "world/lore/places.toml").read_text())["places"]
    shared = [p for p in places if "settlement" in p and "map" in p and p["id"] not in NOT_SHARED]
    theirs = np.array([p["map"] for p in shared], float)
    ours = np.array([towns[p["settlement"]] for p in shared]) / 1000

    start = np.linalg.lstsq(np.c_[np.ones(len(theirs)), theirs], ours, rcond=None)[0]
    x, y = np.meshgrid(np.arange(COLUMNS) * STEP, np.arange(ROWS) * STEP)
    grid = np.c_[np.ones(x.size), x.ravel(), y.ravel()] @ start

    (a, a_in), (b, b_in) = their_shore(), our_shore()
    a, a_in, b, b_in = a[::5], a_in[::5], b[::5], b_in[::5]
    bend = bending()
    for k in np.linspace(0, 1, ROUNDS):
        reach = 130 - 105 * k
        moved = warp(grid, a)
        i, d = nearest(moved, a_in, b, b_in)
        j, e = nearest(b, b_in, moved, a_in)
        weight = np.maximum(0, 1 - (np.r_[d, e] / reach) ** 2) ** 2
        grid = solve(np.r_[a, a[j]], np.r_[b[i], b], weight, 10 ** (5 - 3 * k) * bend)
    print(f"shore to shore: median {np.median(e):.1f} km, 90 % within {np.percentile(e, 90):.0f} km")
    off = np.hypot(*(warp(grid, theirs) - ours).T)
    print("our towns against theirs, km:")
    for o, p in sorted(zip(off, shared), key=lambda t: -t[0]):
        print(f"  {o:4.0f}  {p['name']}")

    lines = [
        "# Where points of the 17th Shard's map lie in our world: a grid of world positions in kilometres,",
        "# one row of the map per line, `step` map units apart. Written by tools/fit-map/fit.py.",
        "",
        "[warp]",
        f"step = {STEP}",
        "world_km = [",
    ]
    for row in grid.reshape(ROWS, COLUMNS, 2):
        lines.append("    [" + ", ".join(f"[{x:.1f}, {y:.1f}]" for x, y in row) + "],")
    (ROOT / "world/lore/warp.toml").write_text("\n".join([*lines, "]"]) + "\n")


if __name__ == "__main__":
    main()
