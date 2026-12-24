# Roshar 3D Explorer

Explore all of Roshar, the world of Brandon Sanderson's *Stormlight Archive*, in 3D: from an orbital
view of the whole continent down to street level, without loading screens. Built in Rust and `wgpu`.

![Roshar from orbit, Kholinar, the Shattered Plains and a forest in Shinovar](docs/overview.jpg)

**This is an unofficial, non-commercial fan project.** It is not made, endorsed or approved by
Brandon Sanderson or Dragonsteel. The world, its names and its maps belong to them. The place notes
contain spoilers for the books.

## What it is based on

The continent, cities and landmarks follow the books and their official maps: coastlines, rivers and
Kholinar's streets are traced from the maps, and sites are built from their descriptions. Where the
books say nothing, the world is generated to fit its surroundings.

For the lore itself, go to the 17th Shard's
**[interactive map and timeline of Roshar](https://roshar.17thshard.com)**
([source](https://github.com/17thshard/roshar-map)). It covers places, characters and events; this
project is about seeing the land itself.

## What is inside

- The whole continent, 5,243 × 3,146 km, streamed in 13 levels of detail down to 64 m tiles.
- Eroded terrain with rivers, lakes, waterfalls and the chasms of the Shattered Plains.
- Every texture, plant, rock and building is made by code when the program starts. The only
  asset files are two fonts and small pictures of the places, rendered by the program itself. The
  built world is under 2 MB.
- A map with names from high up. Click a name to read about the place and fly there.
- A timeline of 178 events with the Rosharan calendar. Say how far you have read, and the rest stays
  hidden.
- Shadesmar, the other world, where land is a sea of glass beads.
- Highstorms.
- A renderer limited to what WebGPU and WebGL2 can do, with no compute shaders.

## Run it

You need [Rust](https://rustup.rs) and a graphics driver with Vulkan, Metal or DirectX 12.

```bash
cargo run --release -p roshar-build    # build the world, once and after every change in world/
cargo run --release -p roshar-window   # explore it
cargo run --release -p roshar-window -- --open places/kholinar   # start there
```

Everything needed is in this repository; textures and models are generated when the program starts.

It also runs in a browser, with WebGPU or WebGL2:

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130
python3 tools/web/build.py --serve     # http://localhost:8080
```

`world/build/web` is then a page that any web server can offer. P copies a link to the view, and the options
of the program work in the address too: `#open=places/kholinar` or `#scene=battle-of-kholinar`.

## Contributing

Contributions are welcome. Pick a place or feature, build it, and open a pull request with before and
after pictures. [AGENTS.md](AGENTS.md) explains the code, the data files and the checks.

`python3 tools/fetch-references/fetch.py` downloads map references to work from (15 MB, not
committed).

[TODO.md](TODO.md) lists what is planned, from more scenes and cities to characters.

Please don't commit book text, official maps or other people's artwork.

## Thanks

To Brandon Sanderson and Isaac Stewart for the world and its maps, and to the
[17th Shard](https://www.17thshard.com) for theirs. Our Urithiru follows the arrangement and the
proportions of [Urithiru at Dusk](https://github.com/tsubasawolfy/urithiru-at-dusk) by tsubasawolfy, a
study of the tower in Blender; the model itself is our own.

## License

The code is under the [MIT License](LICENSE). That does not cover Roshar itself: the world, its names
and its maps belong to Brandon Sanderson and Dragonsteel.

The fonts in `crates/roshar-ui/fonts`, Source Sans 3 and EB Garamond, are under the SIL Open Font
License.

The dates, relations, chapters and map positions in `world/lore` come from the 17th Shard's
[interactive map](https://github.com/17thshard/roshar-map), under
[its MIT License](world/lore/LICENSE-roshar-map).
