#!/usr/bin/env python3
"""Download map references for working on the world into the git-ignored references/ folder.

    python3 tools/fetch-references/fetch.py

Needs only Python 3 and about 13 MB. Files that are already there and intact are skipped.
Nothing here is needed to build or run the project, and nothing here may be committed: the maps
and texts belong to their authors.

The source is the interactive map of the 17th Shard, https://github.com/17thshard/roshar-map,
pinned to one commit so that everybody works from the same files.
"""
import hashlib
import sys
import urllib.request
from pathlib import Path

COMMIT = "b818948f0d9cb691c8455047deb767ec2baa499e"
BASE = f"https://raw.githubusercontent.com/17thshard/roshar-map/{COMMIT}/"
OUT = Path(__file__).resolve().parents[2] / "references" / "roshar-map"

# Path in the source repository -> (what it is, SHA-256).
FILES = {
    "src/assets/textures/lossless/hq_map.png": (
        "Land, coast and rivers as distance fields, 8192x4096, no labels",
        "66280e9391ccda220fb615cb976938751853a816d5db7c6ba3274ed8ca709e13",
    ),
    "src/assets/textures/lossy/hq_map_bg.jpg": (
        "Painted relief and ground colours, 4096x2048",
        "9d01bbe506c2828293e8ec2a28e9b736e9da87486f538a674397fb9a05ccfbd2",
    ),
    "src/assets/textures/localized/en-US/hq_map_text.png": (
        "Place names, drawn to lie over the maps",
        "535f99332246045af36c12a5528fc623d39018f577038fb91316b3282fea26bd",
    ),
    "src/assets/textures/lossless/hq_silver_kingdoms.png": (
        "Borders of the Silver Kingdoms",
        "298d8dac9d63c03e035649887ffa0ba2b8b67bca7ae09be1830eb4a40ef3db36",
    ),
    "src/assets/textures/lossy/hq_factions.png": (
        "Which nation is on which side",
        "931cc205cb667c8777724ff5991452f95260f89176d0c356daf9dcf78a9cadae",
    ),
    "src/assets/textures/lossy/shadesmar_map_bg.png": (
        "Painted map of Shadesmar",
        "d2e88b9fe02b6f9ff4c3bf358623c400cd59ca57aba0b62d49dce9b867d9c969",
    ),
    "src/stores/locations.json": (
        "Every place with its map position and wiki links",
        "cfb923cad040986be6864237bc7616202ceeb318e9990124e264d587b5775d3b",
    ),
    "src/stores/events.json": (
        "Timeline of events with places and dates",
        "2dc15629c8ebeac46c4ada85d9ef07d39050bdf6e40e5c81ab9cc97524bb3397",
    ),
    "LICENSE": (
        "Licence of the roshar-map code",
        "10a5cf9a41068748c78f94475b0a87966533c8d8102500523680020132c9eeee",
    ),
}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest() if path.exists() else None


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    failed = 0
    for source, (about, want) in FILES.items():
        target = OUT / Path(source).name
        state = "ok"
        if digest(target) != want:
            part = target.with_name(target.name + ".part")
            try:
                with urllib.request.urlopen(BASE + source, timeout=60) as reply:
                    part.write_bytes(reply.read())
                if digest(part) != want:
                    raise ValueError("checksum does not match")
                part.replace(target)
                state = "downloaded"
            except (OSError, ValueError) as error:
                part.unlink(missing_ok=True)
                failed += 1
                state = f"FAILED ({error})"
        print(f"{state:<11} {target.name:<28} {about}")
    print(f"\nReferences are in {OUT}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
