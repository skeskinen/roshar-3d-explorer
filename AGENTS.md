# Simulated Roshar

Whole-continent 3D simulation and procedural world engine for Roshar (from *The Stormlight Archive*), built in Rust + `wgpu`. Everything from a 3,250 km orbital view of the entire continent down to walking-scale villages, chasms, warcamps, and lone shepherd's huts renders seamlessly from compact binary packs and runtime procedural assets.

## Repository Layout & Tech Stack

- **Language / Toolchain**: Rust (edition 2024), `wgpu 29`, `glam` (`f64`/`f32` math), `winit 0.30`, `miniz_oxide` (pure-Rust deflate), `rayon`, `serde`/`toml`, `image`, `clap`.
- **Workspace Crates**:
  - `crates/roshar-pack` — Core world data types (`WorldPack`, `RegionLod0`, `ZonePack`, `NodeId`, `Ground`, `Biome`, `FloraSpecies`, `Material`, `Shape`, `Solid`, `FloraInstance`, `Settlement`, `RoadSpline`, `RiverSpline`, `SpotOverride`, `MacroLandmark`) and deflated binary pack codec (`RSHW`/`RSHZ` with zigzag-delta height encoding).
  - `crates/roshar-lore` — Canonical Roshar cartography, traced coastline, mountains and rivers, nation/population/storm-exposure tables, and declarative TOML loader for `world/`.
  - `crates/roshar-gen` — Deterministic 3-layer procedural world generator shared by both offline pack builds and runtime LOD streaming (`geology` → `biology` → `habitation` + `world_pack`).
  - `crates/roshar-render` — Device-independent `wgpu` renderer (`lod`, `terrain`, `solids`, `flora`, `water`, `sky`, WGSL shaders) plus load-time procedural array textures (`textures/`) and procedural 3D meshes (`meshes/`).
  - `tools/roshar-build` — Pack compiler CLI that compiles `world/` into `world/build/roshar.world` and optional continent survey PNGs (`elevation`, `regions`, `cover`, `population`, `storm`).
  - `apps/roshar-view` — Headless offscreen `wgpu` screenshot and LOD-budget auditing CLI (`--all-presets` or arbitrary `--eye`/`--yaw`/`--pitch`, `--highstorm`).
  - `apps/roshar-window` — Interactive `winit` + `wgpu` orbital-to-ground explorer.
- **Data Directories**:
  - `world/` — Declarative TOML definitions: `world.toml` (settlements, roads), `terrain/` (controls of the base terrain solver), `regions/*.toml` (22 canonical nations with population density, storm exposure, biome & architectural tints), `spots/*.toml` (authored hero sites and landmarks), `cities/*.toml` (street plans traced from the book maps; `roshar_gen::city` builds them).
  - `world/build/` (git-ignored) — Compiled `roshar.world` pack and survey PNGs produced by `roshar-build`.
  - `references/` (git-ignored) — Map references downloaded by `tools/fetch-references/fetch.py`.
  - `books/` & `illustrations/` (git-ignored) — Your own copies of the epubs and official maps, if you have them. Never needed to build, run or test.
  - `tmp/` (git-ignored) — Local scratch directory for temporary files, captures, and reports.

## Starting on a Task

The plan and its order are in [TODO.md](TODO.md); the design for figures and their movement is in [docs/characters.md](docs/characters.md).

1. Build and look first: `cargo run --release -p roshar-build`, then a `roshar-view` screenshot of the place you will change.
2. Run `python3 tools/fetch-references/fetch.py` if the task needs map references. It fills `references/roshar-map/`:
   - `hq_map.png` (land, coast and rivers without labels), `hq_map_bg.jpg` (painted relief), `hq_map_text.png` (place names), plus Silver Kingdoms, factions and Shadesmar maps.
   - `locations.json` (places with map positions and Coppermind links) and `events.json` (timeline; full of spoilers).
   - Positions in `locations.json` convert to our world roughly as `x_km = 7.02 * x - 1008`, `y_km = 3480 - 7.11 * y`. Fitted over 30 cities this is off by 44 km RMS and up to about 110 km, so use it to find a place, not to position one.
3. Where to change what:
   - A single site or landmark: `world/spots/<name>.toml`. A city with streets: `world/cities/<name>.toml`, see `kholinar.toml` and `roshar_gen::city`.
   - Settlements and roads: `world/world.toml`. Nations: `world/regions/`.
   - Coast, mountains and rivers: `world/terrain/`. `coast.bin`, `mountains.bin` and `rivers.toml` are written by `tools/trace-map/trace.py` from two official maps in `illustrations/`; a better source map means changing that script, not the build.
4. For lore, use the [Coppermind](https://coppermind.net) and the books. Put facts in your own words and name the book and chapter in a comment. Say what is invented.
5. Before a pull request: the checks under Common Commands pass and the screenshots look right.

## Core Architecture

1. **Whole-World Region Grid + 13-Level Quadtree (`LOD 0..=12`)**:
   - Roshar (`5,242.88 km × 3,145.73 km`, right-handed `x` east, `y` north, `z` up in metres) is partitioned into `20 × 12 = 240` Regions (`262,144 m` each).
   - Every region stays resident on the GPU at `LOD 0` using adaptive shared instanced patches (`4×4` open ocean, `16×16` plains, `32×32` mountains/coasts/islands/Shattered Plains) plus a baked world relief map, so the entire continent renders at all times within a mobile-friendly triangle budget.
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

# Run all workspace unit tests
cargo test --workspace
cargo clippy --workspace --all-targets
cargo fmt --check

# Launch interactive explorer (only when explicitly requested by user)
cargo run --release -p roshar-window
```
