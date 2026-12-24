#!/usr/bin/env python3
"""Make the page that runs the explorer in a browser, in world/build/web.

Needs the wasm target and the wasm-bindgen program of the version in Cargo.lock:

    rustup target add wasm32-unknown-unknown
    cargo install wasm-bindgen-cli --version 0.2.130

`--serve` offers the page at http://localhost:8080 afterwards. To publish it, copy the folder to any web
server that sends .wasm files as application/wasm.
"""

import argparse
import functools
import http.server
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "world/build/web"


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--serve", action="store_true", help="offer the page on this computer")
    parser.add_argument("--port", type=int, default=8080)
    parser.add_argument("--bindgen", default="wasm-bindgen", help="the wasm-bindgen program")
    args = parser.parse_args()

    world = ROOT / "world/build/roshar.world"
    if not world.exists():
        sys.exit("world/build/roshar.world is missing: run `cargo run --release -p roshar-build` first")
    if not shutil.which(args.bindgen):
        lock = (ROOT / "Cargo.lock").read_text()
        version = re.search(r'name = "wasm-bindgen"\nversion = "(.*?)"', lock)[1]
        sys.exit(f"wasm-bindgen is missing: cargo install wasm-bindgen-cli --version {version}")

    target = "wasm32-unknown-unknown"
    cargo = ["cargo", "build", "--release", "--target", target, "-p", "roshar-window"]
    flags = {"CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS": "-C target-feature=+simd128"}
    subprocess.run(cargo, cwd=ROOT, check=True, env=os.environ | flags)
    built = ROOT / "target" / target / "release/roshar-window.wasm"
    OUT.mkdir(parents=True, exist_ok=True)
    bindgen = [args.bindgen, "--target", "web", "--no-typescript", "--out-dir", OUT, built]
    subprocess.run(bindgen, check=True)
    for name in ["index.html", "worker.js"]:
        shutil.copy(Path(__file__).with_name(name), OUT)
    shutil.copy(world, OUT)
    for file in sorted(OUT.iterdir()):
        print(f"{file.stat().st_size / 1e6:8.2f} MB  {os.path.relpath(file, ROOT)}")

    if args.serve:
        handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=OUT)
        print(f"http://localhost:{args.port}")
        http.server.ThreadingHTTPServer(("localhost", args.port), handler).serve_forever()


if __name__ == "__main__":
    main()
