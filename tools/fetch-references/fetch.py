#!/usr/bin/env python3
"""Download map references for working on the world into the git-ignored references/ folder.

    python3 tools/fetch-references/fetch.py

Needs only Python 3 and about 15 MB. Files that are already there and intact are skipped.
Nothing here is needed to build or run the project, and nothing here may be committed: the maps
and texts belong to their authors.

Sources:
- roshar-map/: the interactive map of the 17th Shard, https://github.com/17thshard/roshar-map,
  pinned to one commit so that everybody works from the same files
- way-of-kings-vr/: pictures of the VR game "The Way of Kings: Escape the Shattered Plains"
  (Arcturus, 2018) from its Steam page and a Vive article, as direction for characters
"""
import hashlib
import sys
import urllib.request
from pathlib import Path

COMMIT = "b818948f0d9cb691c8455047deb767ec2baa499e"
BASE = f"https://raw.githubusercontent.com/17thshard/roshar-map/{COMMIT}/"
OUT = Path(__file__).resolve().parents[2] / "references"

# Address -> (where it goes, what it is, SHA-256).
FILES = {
    BASE + "src/assets/textures/lossless/hq_map.png": (
        "roshar-map/hq_map.png",
        "Land, coast and rivers as distance fields, 8192x4096, no labels",
        "66280e9391ccda220fb615cb976938751853a816d5db7c6ba3274ed8ca709e13",
    ),
    BASE + "src/assets/textures/lossy/hq_map_bg.jpg": (
        "roshar-map/hq_map_bg.jpg",
        "Painted relief and ground colours, 4096x2048",
        "9d01bbe506c2828293e8ec2a28e9b736e9da87486f538a674397fb9a05ccfbd2",
    ),
    BASE + "src/assets/textures/localized/en-US/hq_map_text.png": (
        "roshar-map/hq_map_text.png",
        "Place names, drawn to lie over the maps",
        "535f99332246045af36c12a5528fc623d39018f577038fb91316b3282fea26bd",
    ),
    BASE + "src/assets/textures/lossless/hq_silver_kingdoms.png": (
        "roshar-map/hq_silver_kingdoms.png",
        "Borders of the Silver Kingdoms",
        "298d8dac9d63c03e035649887ffa0ba2b8b67bca7ae09be1830eb4a40ef3db36",
    ),
    BASE + "src/assets/textures/lossy/hq_factions.png": (
        "roshar-map/hq_factions.png",
        "Which nation is on which side",
        "931cc205cb667c8777724ff5991452f95260f89176d0c356daf9dcf78a9cadae",
    ),
    BASE + "src/assets/textures/lossy/shadesmar_map_bg.png": (
        "roshar-map/shadesmar_map_bg.png",
        "Painted map of Shadesmar",
        "d2e88b9fe02b6f9ff4c3bf358623c400cd59ca57aba0b62d49dce9b867d9c969",
    ),
    BASE + "src/stores/locations.json": (
        "roshar-map/locations.json",
        "Every place with its map position and wiki links",
        "cfb923cad040986be6864237bc7616202ceeb318e9990124e264d587b5775d3b",
    ),
    BASE + "src/stores/events.json": (
        "roshar-map/events.json",
        "Timeline of events with places and dates",
        "2dc15629c8ebeac46c4ada85d9ef07d39050bdf6e40e5c81ab9cc97524bb3397",
    ),
    BASE + "LICENSE": (
        "roshar-map/LICENSE",
        "Licence of the roshar-map code",
        "10a5cf9a41068748c78f94475b0a87966533c8d8102500523680020132c9eeee",
    ),
    "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/773770/ss_e8481905218adefe4eb0abef090fada0d50887e7.1920x1080.jpg": (
        "way-of-kings-vr/parshendi.jpg",
        "Parshendi warriors on a plateau",
        "dfdc44d5eedfbe5c2dabf0be257106f4623d7531a4ec41bf8871922fb088f649",
    ),
    "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/773770/ss_9e03e844a83cc165cbf789697734df8229c31b44.1920x1080.jpg": (
        "way-of-kings-vr/highstorm-hands.jpg",
        "Kaladin's hands in shackles, highstorm",
        "46453899eb6fbc9998b54b889ba5e5afce123244b29d158cf3144f827133088b",
    ),
    "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/773770/ss_3aae9a85b0f5a7b58507f0ec7001ef21f5f09fdd.1920x1080.jpg": (
        "way-of-kings-vr/chasmfiend.jpg",
        "Parshendi and chasmfiend",
        "f0d8e002dae42876065d79e0a1afff99435eedabeb7faae1ac2c61b808e5447b",
    ),
    "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/773770/ss_331c77ce97010d794f9abd336c72600b4e4bfea3.1920x1080.jpg": (
        "way-of-kings-vr/chasm-stormlight.jpg",
        "Glowing Stormlight on wreckage in a chasm",
        "2e23666d0f94b8ea34a982d18f6add8f323c5027718b0ae61937270c0449ca56",
    ),
    "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/773770/ss_45ca85adb58574f1cd604af491f4ff18cc1e9d38.1920x1080.jpg": (
        "way-of-kings-vr/syl-ribbon.jpg",
        "Syl as a ribbon of light",
        "000b7e42e42873b2a67737a5de34d43413f00f643ad316d2108c957d565728aa",
    ),
    "https://d201n44z4ifond.cloudfront.net/wp-content/uploads/sites/6/2018/03/05134904/syl-concept.jpg": (
        "way-of-kings-vr/syl-concept.jpg",
        "Three concept drawings of Syl",
        "bb20bc7dac26efb6e7f8ee8a36eb2660478c7d0a5cabd7970a26c5144d34594b",
    ),
}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest() if path.exists() else None


def main():
    failed = 0
    for address, (name, about, want) in FILES.items():
        target = OUT / name
        target.parent.mkdir(parents=True, exist_ok=True)
        state = "ok"
        if digest(target) != want:
            part = target.with_name(target.name + ".part")
            try:
                with urllib.request.urlopen(address, timeout=60) as reply:
                    part.write_bytes(reply.read())
                if digest(part) != want:
                    raise ValueError("checksum does not match")
                part.replace(target)
                state = "downloaded"
            except (OSError, ValueError) as error:
                part.unlink(missing_ok=True)
                failed += 1
                state = f"FAILED ({error})"
        print(f"{state:<11} {name:<38} {about}")
    print(f"\nReferences are in {OUT}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
