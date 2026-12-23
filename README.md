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
- Every texture, plant, rock and building is made by code when the program starts. There are no
  asset files, and the built world is under 2 MB.
- Highstorms.
- A renderer limited to what WebGPU and WebGL2 can do, with no compute shaders.

## Run it

You need [Rust](https://rustup.rs) and a graphics driver with Vulkan, Metal or DirectX 12.

```bash
cargo run --release -p roshar-build    # build the world, once and after every change in world/
cargo run --release -p roshar-window   # explore it
```

Everything needed is in this repository; textures and models are generated when the program starts.

## Contributing

Contributions are welcome. Pick a place or feature, build it, and open a pull request with before and
after pictures. [AGENTS.md](AGENTS.md) explains the code, the data files and the checks.

`python3 tools/fetch-references/fetch.py` downloads map references to work from (13 MB, not
committed).

Ideas that need doing:

- Trace the coastline and islands again from the more detailed
  [17th Shard map](https://github.com/17thshard/roshar-map).
- Give more cities a real street plan. Kholinar is the only one so far
  (`world/cities/kholinar.toml`); Azimir, Kharbranth and Thaylen City are still scattered houses.
- Rebuild Urithiru closer to its description.
- Show names and short descriptions of places in the explorer.

Please don't commit book text, official maps or other people's artwork.

## Thanks

To Brandon Sanderson and Isaac Stewart for the world and its maps, and to the
[17th Shard](https://www.17thshard.com) for theirs.

## License

The code is under the [MIT License](LICENSE). That does not cover Roshar itself: the world, its names
and its maps belong to Brandon Sanderson and Dragonsteel.
