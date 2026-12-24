#!/usr/bin/env python3
"""Outlines of today's nations from the 17th Shard's map: world/lore/nations.toml.

    python3 tools/fetch-references/fetch.py && python3 tools/trace-map/borders.py

Needs numpy, scipy and Pillow, takes about half a minute. The blue channel of `hq_map.png` holds the borders
where no river marks them, the green one the distance to the shore, so that rivers are strips of water. In
the mountains both are open: that map does not say who owns them. `CLOSE` closes them there, and these
lines, the colours and what belongs to nobody are our own.
"""

from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw
from scipy import ndimage

ROOT = Path(__file__).resolve().parents[2]
# Cells of the outlines in a unit of the map, which is 1024 units wide.
FINE = 4
# How far a nation reaches into the sea, units. Our own coast cuts it off.
REACH = 14
# Corners closer than this to the line between others are left out, units.
SMOOTH = 0.45
# The smallest piece that is kept, square units.
LEAST = 4

# name, colour and points in every part of the land that belongs to it.
NATIONS = [
    ("Shinovar", (0.55, 0.95, 0.55), [(275, 260), (285, 235), (310, 243), (310, 268), (262, 200), (298, 290)]),
    ("Iri", (1.00, 0.82, 0.35), [(342, 172), (331, 212), (329, 121), (308, 175), (280, 172), (300, 154)]),
    ("Rira", (0.95, 0.55, 0.40), [(400, 166), (366, 205), (380, 136), (411, 201)]),
    ("Babatharnam", (0.65, 0.60, 1.00), [(387, 233), (350, 245)]),
    ("Marabethia", (0.45, 0.85, 0.85), [(475, 226), (440, 226), (481, 213), (460, 216)]),
    ("Tu Bayla", (1.00, 0.70, 0.80), [(541, 250), (548, 200), (543, 195), (520, 285)]),
    ("Yulay", (0.90, 0.75, 0.45), [(455, 277), (420, 265)]),
    ("Azir", (1.00, 0.92, 0.50), [(415, 303)]),
    ("Desh", (0.50, 0.80, 0.55), [(370, 286)]),
    ("Yezier", (0.85, 0.60, 0.95), [(356, 313)]),
    ("Alm", (0.45, 0.70, 1.00), [(330, 320), (295, 320)]),
    ("Tashikk", (1.00, 0.60, 0.50), [(378, 344), (310, 338)]),
    ("Liafor", (0.55, 0.90, 0.80), [(345, 350)]),
    ("Steen", (0.95, 0.85, 0.60), [(304, 353)]),
    ("Emul", (0.60, 0.65, 1.00), [(439, 342)]),
    ("Tukar", (0.60, 0.90, 0.45), [(411, 381), (308, 389), (279, 384)]),
    ("Marat", (1.00, 0.72, 0.45), [(479, 373)]),
    ("Greater Hexi", (0.80, 0.55, 0.75), [(512, 350), (542, 367)]),
    ("Tu Fallia", (0.50, 0.90, 0.95), [(528, 332)]),
    ("Triax", (0.95, 0.90, 0.45), [(564, 335), (556, 331), (575, 330), (576, 347)]),
    ("Jah Keved", (0.90, 0.45, 0.45), [(620, 245), (588, 292), (600, 330), (620, 320), (636, 325), (598, 315)]),
    ("Herdaz", (1.00, 0.75, 0.30), [(665, 185), (695, 180), (730, 158), (765, 165)]),
    (
        "Alethkar",
        (0.40, 0.60, 1.00),
        [(719, 277), (760, 220), (700, 225), (725, 190), (660, 330), (700, 330), (725, 330), (735, 230), (660, 358)]
        + [(690, 300), (716, 295), (740, 335), (727, 352), (735, 262), (730, 335), (720, 215), (738, 345)],
    ),
    ("Kharbranth", (0.95, 0.95, 0.95), [(580, 372)]),
    ("Thaylenah", (0.45, 0.85, 0.65), [(613, 429), (547, 408), (581, 410)]),
    (
        "Reshi Isles",
        (0.45, 0.90, 0.60),
        [(502, 88), (476, 89), (659, 124), (645, 135), (432, 94), (456, 157), (577, 90), (558, 107), (607, 99)]
        + [(538, 92), (546, 83), (664, 115), (527, 81), (697, 150), (669, 137), (630, 106), (706, 141), (574, 109)]
        + [(658, 141), (448, 92), (715, 138), (432, 141), (443, 138), (454, 137), (471, 138), (490, 143)],
    ),
    ("Aimia", (0.80, 0.75, 1.00), [(195, 313), (187, 239), (207, 273)]),
    ("New Natanan", (0.95, 0.60, 0.75), [(832, 372)]),
]
# Lands of no nation.
FREE = [(485, 318), (540, 306), (794, 289), (709, 385), (700, 405), (660, 375), (768, 364), (690, 430), (720, 370)]
FREE += [(854, 208), (841, 349), (864, 223), (844, 329), (848, 224), (748, 437), (735, 357)]

CLOSE = [
    # The Misted Mountains around Shinovar.
    [(303, 225), (318, 221), (332, 230), (336, 245), (337, 262), (332, 278), (318, 290), (300, 291)],
    # Iri, Rira and Babatharnam.
    [(345, 214), (341, 218), (347, 217)],
    [(341, 218), (332, 230)],
    # Babatharnam in the south.
    [(404, 262), (400, 272), (391, 278)],
    [(391, 278), (375, 272), (350, 278), (334, 272)],
    [(356, 286), (350, 278)],
    [(343, 299), (341, 285), (332, 278)],
    [(343, 309), (342, 312)],
    [(338, 331), (332, 333)],
    # Yulay, and Azir below it.
    [(429, 284), (415, 281), (400, 272)],
    [(444, 286), (460, 290), (470, 303)],
    [(460, 290), (490, 291), (516, 293)],
    # Around the mountains of Urithiru.
    [(470, 303), (474, 320), (468, 342), (457, 348)],
    [(468, 342), (483, 353)],
    [(474, 320), (490, 320), (504, 324)],
    [(504, 324), (520, 315), (540, 318)],
    [(516, 293), (545, 299), (568, 288)],
    [(540, 318), (562, 315), (582, 319)],
    [(562, 315), (561, 303), (568, 288)],
    [(601, 301), (596, 311), (582, 319)],
    # Kharbranth has little land.
    [(572, 383), (584, 381), (599, 376)],
    # Where the Frostlands end is a guess.
    [(740, 350), (745, 349), (749, 345)],
    [(813, 377), (815, 386), (819, 397)],
]


def runs(labels):
    """Chains of cell corners between places where three areas meet, with the areas on both sides."""
    h, w = labels.shape
    ends = {}
    # Edges between neighbours that differ, from corner to corner: the area on the left first.
    for y, x in zip(*np.nonzero(labels[:, 1:] != labels[:, :-1])):
        ends.setdefault((x + 1, y), []).append((x + 1, y + 1))
        ends.setdefault((x + 1, y + 1), []).append((x + 1, y))
    for y, x in zip(*np.nonzero(labels[1:] != labels[:-1])):
        ends.setdefault((x, y + 1), []).append((x + 1, y + 1))
        ends.setdefault((x + 1, y + 1), []).append((x, y + 1))
    used = set()

    def follow(a, b):
        chain = [a, b]
        used.update([(a, b), (b, a)])
        while len(ends[b]) == 2 and b != a:
            c = next((c for c in ends[b] if (b, c) not in used), None)
            if c is None:
                break
            used.update([(b, c), (c, b)])
            chain.append(c)
            b = c
        return chain

    corners = [p for p, e in ends.items() if len(e) != 2]
    for p in corners + list(ends):
        for q in ends[p]:
            if (p, q) not in used:
                yield follow(p, q)


def simple(points, far):
    """Leave out what is not needed to stay within `far` of the line."""
    points = np.array(points, float)
    if (points[0] == points[-1]).all():
        # A ring: cut it in two where it is widest.
        k = int(np.argmax(((points - points[0]) ** 2).sum(1)))
        return simple(points[: k + 1], far)[:-1] + simple(points[k:], far)
    keep, todo = {0, len(points) - 1}, [(0, len(points) - 1)]
    while todo:
        a, b = todo.pop()
        if b - a < 2:
            continue
        p, d = points[a], points[b] - points[a]
        off = points[a + 1 : b] - p
        t = np.clip(off @ d / (d @ d), 0, 1)
        away = np.hypot(*(off - t[:, None] * d).T)
        k = int(np.argmax(away))
        if away[k] > far:
            keep.add(a + 1 + k)
            todo += [(a, a + 1 + k), (a + 1 + k, b)]
    return [tuple(points[i]) for i in sorted(keep)]


def main():
    image = Image.open(ROOT / "references/roshar-map/hq_map.png").convert("RGB")
    scale = image.width / 1024
    red, green, blue = (np.asarray(c) for c in image.split())
    lines = Image.fromarray(blue < 160)
    draw = ImageDraw.Draw(lines)
    for line in CLOSE:
        draw.line([(x * scale, y * scale) for x, y in line], fill=1, width=10)
    lines = np.asarray(lines)
    # Ends of lines and rivers almost touch.
    shut = ndimage.distance_transform_edt((green < 127) & ~lines) <= 9
    open_land = ~shut
    parts, count = ndimage.label(open_land)

    owner = np.zeros(count + 1, int)
    points = [(k + 1, p) for k, (_, _, at) in enumerate(NATIONS) for p in at]
    points += [(len(NATIONS) + 1, p) for p in FREE]
    for who, (x, y) in points:
        # The next land, if the point is on a line or in a river.
        px, py = int(x * scale), int(y * scale)
        r = 40
        around = parts[py - r : py + r + 1, px - r : px + r + 1]
        if not around.any():
            print(f"no land at {x}, {y}")
            continue
        yy, xx = np.nonzero(around)
        k = np.argmin((yy - r) ** 2 + (xx - r) ** 2)
        part = around[yy[k], xx[k]]
        name = lambda i: NATIONS[i - 1][0] if i <= len(NATIONS) else "nobody"
        if owner[part] not in (0, who):
            raise SystemExit(f"{name(owner[part])} and {name(who)} are one at {x}, {y}")
        owner[part] = who
    labels = owner[parts]
    left = np.bincount(parts.ravel())[1:]
    for part in np.argsort(-left)[:200] + 1:
        if owner[part] == 0 and left[part - 1] > 3_000:
            y, x = np.argwhere(parts == part)[0]
            print(f"nobody was named for {left[part - 1]} pixels at {x / scale:.0f}, {y / scale:.0f}")

    # Grow over lines, rivers and the sea.
    step = int(scale / FINE)
    labels = labels[step // 2 :: step, step // 2 :: step]
    far, (iy, ix) = ndimage.distance_transform_edt(labels == 0, return_indices=True)
    labels = np.where(far <= REACH * FINE, labels[iy, ix], 0)
    labels[labels == len(NATIONS) + 1] = 0
    # An even line, and nothing small.
    best = np.zeros(labels.shape)
    even = np.zeros_like(labels)
    for k in range(len(NATIONS) + 1):
        share = ndimage.gaussian_filter((labels == k).astype(float), 1.5)
        even[share > best], best = k, np.maximum(best, share)
    labels = even

    chains = []
    for chain in runs(labels):
        (ax, ay), (bx, by) = chain[0], chain[1]
        # Cells left and right of the first step, y down.
        if ax == bx:
            y = min(ay, by)
            l, r = labels[y, ax], labels[y, ax - 1]
            if by < ay:
                l, r = r, l
        else:
            x = min(ax, bx)
            l, r = labels[ay - 1, x], labels[ay, x]
            if bx < ax:
                l, r = r, l
        chains.append((l, r, simple(chain, SMOOTH * FINE)))

    out = [
        "# Outlines of today's nations, written by tools/trace-map/borders.py. Don't edit them here.",
        "# From the interactive map of Roshar by the 17th Shard; through the mountains they are our own guess.",
        "# Coordinates are those of `map` in places.toml.",
    ]
    total = 0
    for k, (name, color, _) in enumerate(NATIONS, 1):
        mine = [c for l, r, c in chains if l == k] + [c[::-1] for l, r, c in chains if r == k]
        rings = []
        while mine:
            ring = mine.pop()
            while ring[0] != ring[-1]:
                nexts = [i for i, c in enumerate(mine) if c[0] == ring[-1]]
                if not nexts:
                    raise SystemExit(f"{name} does not close at {ring[-1]}")
                ring = ring + mine.pop(nexts[0])[1:]
            rings.append(np.array(ring[:-1]) / FINE)
        for ring in sorted(rings, key=lambda r: -len(r)):
            x, y = ring.T
            area = 0.5 * (x @ np.roll(y, -1) - y @ np.roll(x, -1))
            if len(ring) < 3 or abs(area) < LEAST:
                continue
            total += len(ring)
            corners = ", ".join(f"[{x:g}, {y:g}]" for x, y in ring.round(1))
            strongest = max(color)
            color = [round(c / strongest, 2) for c in color]
            out += ["", "[[nations]]", f'name = "{name}"', f"color = {color}", f"area = [{corners}]"]
    (ROOT / "world/lore/nations.toml").write_text("\n".join(out) + "\n")
    print(f"{len(NATIONS)} nations, {total} corners")
    return labels


if __name__ == "__main__":
    main()
