# Simulated Roshar

Whole-continent 3D simulation and procedural world engine for Roshar (from *The Stormlight Archive*), built in Rust + `wgpu`. Everything from a 3,250 km orbital view of the entire continent down to walking-scale villages, chasms, warcamps, and lone shepherd's huts renders seamlessly from compact binary packs and runtime procedural assets.

## Repository Layout & Tech Stack

- **Language / Toolchain**: Rust (edition 2024), `wgpu 29`, `glam` (`f64`/`f32` math), `winit 0.30`, `miniz_oxide` (pure-Rust deflate), `rayon`, `serde`/`toml`, `image`, `clap`.
- **Workspace Crates**:
  - `crates/roshar-pack` — Core world data types (`WorldPack`, `RegionLod0`, `ZonePack`, `NodeId`, `Ground`, `Biome`, `FloraSpecies`, `Material`, `Shape`, `Solid`, `FloraInstance`, `Settlement`, `RoadSpline`, `RiverSpline`, `SpotOverride`, `MacroLandmark`) and deflated binary pack codec (`RSHW`/`RSHZ` with zigzag-delta height encoding).
  - `crates/roshar-lore` — Canonical Roshar cartography, traced coastline, mountains and rivers, nation/population/storm-exposure tables, and declarative TOML loader for `world/`.
  - `crates/roshar-gen` — Deterministic 3-layer procedural world generator shared by both offline pack builds and runtime LOD streaming (`geology` → `biology` → `habitation` + `world_pack`). `city` builds planned cities, `tower` Urithiru. `streets` finds the ways of carts through what `city` built, for the pack. `shadesmar` is the same terrain turned into the other world, for the CPU and as WGSL; `beyond` builds what stands only there.
  - `crates/roshar-render` — Device-independent `wgpu` renderer (`lod`, `terrain`, `solids`, `flora`, `water`, `sky`, `effects` for smoke, fire and glows, WGSL shaders) plus load-time procedural array textures (`textures/`) and procedural 3D meshes (`meshes/`).
  - `crates/roshar-figure` — People: skeleton, gait and pose solving, without drawing. `State` → `pose`, or a `Follower` that keeps feet planted ([docs/characters.md](docs/characters.md)). Its tests measure the movement; look at it as strips too. `roshar-render/src/figures` has their meshes and draws them; `crowd` lets them walk about in towns, `traffic` on the roads; `herd`, `wild` and `flocks` have the animals, all invented.
  - `crates/roshar-sound` — All sounds, made at the start: `voice`s that go on, `shot`s heard once, and the `Mixer`. `cargo run --release -p roshar-sound --example listen DIR` writes them as files.
  - `crates/roshar-ui` — The explorer without a window: camera, flight, walking (`walk`), what is heard where (`hearing`), input, HUD layout (`Explorer`) and its drawing (`HudRenderer`). Text comes from a distance field atlas that `text.rs` makes from `fonts/` (Open Font License); draw it with `painter.rs`, which also wraps, clips and finds links. Both apps use it, so interface work can be seen in `roshar-view --input` pictures.
  - `tools/roshar-build` — Pack compiler CLI that compiles `world/` into `world/build/roshar.world` and optional continent survey PNGs (`elevation`, `regions`, `cover`, `population`, `storm`).
  - `apps/roshar-view` — Headless offscreen `wgpu` screenshot and LOD-budget auditing CLI (`--all-presets` or arbitrary `--eye`/`--yaw`/`--pitch`, `--highstorm`).
  - `apps/roshar-window` — Interactive `winit` + `wgpu` orbital-to-ground explorer, on the desktop (`native.rs`) and in a browser (`web.rs`, page made by `tools/web/build.py`). Check the latter with `node tools/web/check.js out.png [--webgpu]`.
- **Data Directories**:
  - `world/` — Declarative TOML definitions: `world.toml` (settlements, roads), `terrain/` (controls of the base terrain solver), `regions/*.toml` (22 canonical nations with population density, storm exposure, biome & architectural tints), `spots/*.toml` (authored hero sites and landmarks), `cities/*.toml` (street plans, traced from the book maps or divided from wards; `roshar_gen::city` builds them), `warcamps.toml` (the ten camps at the Shattered Plains, built by `roshar_gen::city::camp`), `scenes/<event>.toml` (a place as it was during an event: what to hide, paint and add, groups of people, its light and the view; `roshar_lore::scenes` has the format, `WorldPack::with_scene` switches it on), `lore/*.toml` (texts, dates and relations of places, events, people and groups, and the outlines of the map layers; `roshar_lore::lore` checks every reference).
  - `world/pictures/` — Pictures of the places for the place panel, our own renders. Made by `roshar-view --pictures world/pictures`, with `--only <id>` for some of them.
  - `world/build/` (git-ignored) — Compiled `roshar.world` pack and survey PNGs produced by `roshar-build`.
  - `references/` (git-ignored) — Map references downloaded by `tools/fetch-references/fetch.py`.
  - `books/` & `illustrations/` (git-ignored) — Your own copies of the epubs and official maps, if you have them. Never needed to build, run or test.
  - `tmp/` (git-ignored) — Local scratch directory for temporary files, captures, and reports.

## Starting on a Task

The plan and its order are in [TODO.md](TODO.md); the design for figures and their movement is in [docs/characters.md](docs/characters.md).

1. Build and look first: `cargo run --release -p roshar-build`, then a `roshar-view` screenshot of the place you will change.
2. Run `python3 tools/fetch-references/fetch.py` if the task needs map references. It fills `references/roshar-map/`:
   - `hq_map.png` (distances to the coast in green, borders of nations in blue), `hq_map_bg.jpg` (painted relief), `hq_map_text.png` (place names), plus Silver Kingdoms, factions and Shadesmar maps.
   - `locations.json` (places with map positions and Coppermind links) and `events.json` (timeline; full of spoilers).
   - Positions in `locations.json` (1024 x 512, y down) are turned into ours by the grid in `world/lore/warp.toml`, fitted to both coastlines by `tools/fit-map/fit.py`. Coasts agree within about 10 km. Several of our inland towns are not where that map has them (Hearthstone 300 km, Kholinar 124 km).
3. Where to change what:
   - A single site or landmark: `world/spots/<name>.toml`; `[[spots.effects]]` for smoke, fire or a glow. A city with streets: `world/cities/<name>.toml`, see `kholinar.toml` and `roshar_gen::city`.
   - Settlements and roads: `world/world.toml`. Nations: `world/regions/`. What there is to read about them: `world/lore/`.
   - Coast, mountains and rivers: `world/terrain/`. `coast.bin` and the last 12 rivers of `rivers.toml` are written by `tools/trace-map/coast.py` from `hq_map.png`, the borders of nations in `world/lore/nations.toml` by `borders.py` beside it, `mountains.bin` by `trace.py` from two official maps in `illustrations/`; a better source map means changing those scripts, not the build. After a change, render every preset and `--pictures`, since harbours stand on the shore.
4. For lore, use the [Coppermind](https://coppermind.net) and the books. Put facts in your own words and name the book and chapter in a comment. Say what is invented.
5. Work goes straight to `main`, without pull requests. Before a push: the checks under Common Commands pass and the screenshots look right.

## Core Architecture

1. **Whole-World Region Grid + 13-Level Quadtree (`LOD 0..=12`)**:
   - Roshar (`5,242.88 km × 3,145.73 km`, right-handed `x` east, `y` north, `z` up in metres) is partitioned into `20 × 12 = 240` Regions (`262,144 m` each).
   - Every region stays resident on the GPU at `LOD 0` using adaptive shared instanced patches (`4×4` open ocean, `16×16` plains, `32×32` mountains/coasts/islands/Shattered Plains) plus a baked world relief map, so the entire continent renders at all times within a mobile-friendly triangle budget.
   - Objects live in cells of five tiers (`OBJECT_TIERS`), each part until it is about a pixel wide. Coarser terrain tiles show towns and narrow rivers as colours of the ground instead.
   - Zooming anywhere subdivides a `2×2` quadtree down to `LOD 12` (`64 m` chunks), caching active zones in a bounded LRU GPU atlas (`768` slots) with outward skirts hiding LOD seams.
2. **Orbital-to-Ground Precision & WebGPU/WebGL2 Floor**:
   - Reversed-Z infinite perspective (`Depth32Float`, clear `0.0`, `GreaterEqual`, altitude-scaled near plane) with `f64` camera-relative offsets computed on CPU before upload.
   - Keep the renderer WebGPU/WebGL2 compatible for decent phones and low-end desktops: **no compute shaders, no storage buffers, max 2D texture dimension ≤ 2048**, instancing + uniform buffers + `texture_2d_array` only.
3. **Layered Procedural Generation (`roshar-gen`)**:
   - **Layer 1 (Geological)**: The eroded `base_terrain`, solved by `roshar-build` and stored in the pack, gives coast, lakes, sea floor, elevation, rivers and chasms; `geology` adds micro relief and local hero landforms.
   - **Layer 2 (Biological)**: Biome & storm-exposure flora (`Rockbud`, `Shalebark`, `Knobweed`, `Pralla`, `LavisPolyp`, `StormTree`, plus Shinovar `ShinOak`/`ShinPine`).
   - **Layer 3 (Human Habitation & Modification)**: Population-driven wilderness villages, roads, shepherd's huts, chull pens, warcamps, stilt hamlets, and authored `SpotOverride`s — paints human ground cover, seats buildings on foundations, never levels ground except by authored `[[spots.flatten]]` entries, and clears/fells natural flora on top of Layers 1–2.
4. **Procedural Assets at Load**:
   - Binary packs stay small (~200–300 KB for the macro world); `256×256` mipmapped array textures and multi-LOD 3D meshes are synthesized deterministically on CPU at load time.

## Working Rules

- **Scratch directory (`./tmp`)**: Never write scratch files to `/tmp`. Put all temporary files, ad-hoc screenshots, intermediate data, and generated reports under `./tmp/` (already git-ignored).
- **Standalone HTML reports for big efforts**: At the end of any major milestone or multi-part effort, write a single **standalone HTML report** to `./tmp/reports/<slug>.html` (with all images base64-embedded as data URIs so the file is completely self-contained and opens directly in any browser). Keep the HTML/CSS simple and clean — spend effort on the substance (metrics, visual captures, architecture notes, open issues), not ornate styling.
- **Headless-first visual verification**: Do **not** spawn GUI windows (`roshar-window`) unless explicitly asked. Verify rendering changes via headless `roshar-view` offscreen captures (`./tmp/...`), inspecting the output PNGs directly.
- **One GPU process at a time**: Never run heavy GPU jobs concurrently on this machine (concurrent GPU workloads can hang the `amdgpu` gfx ring). Run `roshar-view` commands strictly sequentially, preferring `--all-presets` in a single launch.
- **Git & code hygiene**: Commit meaningful progress regularly on the current branch with clear messages. Never commit `books/`, `illustrations/`, `references/`, `target/`, `tmp/`, or `world/build/`. Keep `cargo test --workspace`, clippy, and formatting clean; avoid unnecessary prose `.md` files beyond this guide.
- **Target directory size**: Periodically check `target/`; clean up if incremental artifacts grow excessive.
- **Communication & autonomy**: Make sensible engineering calls and verify work end-to-end before reporting. Distinguish observations, hypotheses, and unknowns, and back claims with evidence (test results, `FrameStats`, screenshots).

## Common Commands

```bash
# Compile world pack + continent survey PNGs into world/build/
cargo run -p roshar-build -- --surveys

# Run headless verification screenshots + per-view LOD FrameStats
cargo run -p roshar-view -- --all-presets --out-dir ./tmp/shots

# Several views in one launch, as 1.png, 2.png ... : X,Y,Z,YAW,PITCH or the names of presets
cargo run --release -p roshar-view -- --views kholinar 1615170,2635410,136,14,12 --out-dir ./tmp/shots

# Any of these views in Shadesmar; a share such as 0.5 is a moment on the way there
cargo run --release -p roshar-view -- --preset kholinar --shadesmar --out ./tmp/shade.png

# See the interface: replay input (pixels and seconds), then take the picture. --ui alone shows it as it starts
cargo run --release -p roshar-view -- --preset orbital_roshar --input "key:m click:100,265 hold:w:1" --out ./tmp/ui.png

# On foot: v sets someone down where the view looks, w walks, shift runs, a click walks there
cargo run --release -p roshar-view -- --preset kholinar --input "key:v wait:6 hold:w:5" --out ./tmp/walk.png

# Space leaps, Space again flies; several keys at once with a plus
cargo run --release -p roshar-view -- --preset kholinar --input "key:v wait:6 key:space wait:0.3 key:space hold:space:2 hold:shift+w:2" --out ./tmp/fly.png

# What is heard meanwhile, as a file; it also prints which sounds there are and when
cargo run --release -p roshar-view -- --preset kholinar --input "key:v wait:6 hold:w:5" --sound ./tmp/walk.wav --out ./tmp/walk.png

# The same with 15 pictures a second, for a film with ffmpeg (`-framerate 15 -i ./tmp/film/%04d.png -i ./tmp/walk.wav`)
cargo run --release -p roshar-view -- --preset kholinar --input "key:v wait:6 hold:w:5" --sound ./tmp/walk.wav --film ./tmp/film --out ./tmp/walk.png

# As on a phone: --touch, and fingers as input (tap, swipe, and thumb for one that stays there for some seconds)
cargo run --release -p roshar-view -- --preset kholinar --ui --touch --width 390 --height 844 --input "key:v wait:6 thumb:70,774:70,720:2" --out ./tmp/phone.png

# With a place, event, person or group open, by its id in world/lore; --welcome shows the first start
cargo run --release -p roshar-view -- --preset orbital_roshar --open events/boots --out ./tmp/boots.png

# An event with a scene in world/scenes, as it was then; add --ui for the interface
cargo run --release -p roshar-view -- --scene battle-of-kholinar --out ./tmp/scene.png

# Places that changed for good (Rathalas, Vedenar, Urithiru) as they were on a date
cargo run --release -p roshar-view -- --preset rathalas_rift --date 1160 --out ./tmp/then.png

# People: all side by side, and one of them at moments of movements (or a crowd)
cargo run --release -p roshar-view -- --preset lineup --out ./tmp/lineup.png
cargo run --release -p roshar-view -- --strip walk run turn crowd --width 1800 --height 560 --out-dir ./tmp/strips

# Run all workspace unit tests
cargo test --workspace
cargo clippy --workspace --all-targets
cargo fmt --check

# Launch interactive explorer (only when explicitly requested by user)
cargo run --release -p roshar-window
```

## Working without a GPU

`roshar-view` also runs on the CPU through Mesa's software Vulkan driver (it then reports `llvmpipe`):

```bash
apt-get update && apt-get install -y mesa-vulkan-drivers libvulkan1
cargo build --release -p roshar-build -p roshar-view
./target/release/roshar-build
./target/release/roshar-view --preset kholinar --width 640 --height 360 --out-dir ./tmp/shots
```

Pictures at this size are for quick checks; 1920x1080 works too, in 7-9 s per launch. Times on a cloud
machine with 4 cores and 15 GB, to know what to expect:

| Step | Time |
|---|---|
| First release build of `roshar-build` and `roshar-view` | 1 min 40 s |
| World build (`roshar-build` without `--surveys`) | 23 s |
| First build of the tests | 3 min 30 s |
| `cargo test --workspace`, already built | 2 min 25 s |
| `--preset kholinar`, 640x360, whole launch | 6.5 s |
| `--preset urithiru`, 640x360, whole launch | 5.7 s |
| `--preset orbital_roshar`, 640x360, whole launch | 3.1 s |

About 1.5 to 3 s of each launch is loading, so render several views in one launch where possible. These times,
`--bench-fly` and `--bench-layers` say nothing about real hardware on such a machine: report performance as
unmeasured and give the triangle, instance and node counts from `FrameStats`.
