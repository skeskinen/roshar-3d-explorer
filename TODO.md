# To do

The plan for the project, in order. Read [AGENTS.md](AGENTS.md) first.

**How to work through it**

- Take the first open item whose "Needs" are done. Commit straight to `main`, without pull requests
  (the owner's wish), one item at a time and only with the checks passing, and tick it here in the same
  commit. Split an item if it grows large.
- Run `python3 tools/fetch-references/fetch.py` first. Clone other repositories into `references/`.
- Show the result: render before and after pictures, look at them yourself, and show the owner the good ones.
- Without a GPU, render on the CPU with Mesa's software Vulkan driver, at a small size
  (`--width 640 --height 360`) and one preset at a time. Its frame times say nothing about real
  hardware, so list performance as unmeasured and give triangle, instance and draw counts instead.
- If a decision is the owner's to make, pick the sensible option, say so in the commit message, and go on.
- Record what you learned that the next session needs in the item itself.

**What may be committed**

- roshar-map's code and data files (`src/`) are MIT licensed: keep its copyright notice with anything
  taken from them. Its artwork is used there by special permission and is not ours to use.
- Write descriptions in our own words and link to the [Coppermind](https://coppermind.net).
- No book text, official art, screenshots from other works, or meshes made by others.

## 1. Groundwork

- [x] **1.1 Render without a GPU.** Get `roshar-view` working on software Vulkan
  (`apt install mesa-vulkan-drivers libvulkan1`). Time the world build, the tests and three presets
  (`kholinar`, `urithiru`, one from orbit). Write the working commands and times into AGENTS.md.
- [x] **1.2 Interface in screenshots.** The HUD lives inside `apps/roshar-window` and can't be seen
  headlessly. Move it to a crate, `crates/roshar-ui`, that both programs draw. Let `roshar-view` open a
  given interface state, feed it a list of clicks and key presses, and save the picture.
- [x] **1.3 Real text.** Replace the 8 × 8 bitmap font with a proper font under an open licence, drawn
  from an atlas, sharp at every size, with accents and outlines for text over terrain. Include wrapping,
  scrolling and links. *Needs 1.2.*
- [x] **1.4 Checks on GitHub.** Run formatting, clippy, tests and the world build on every pull request.

## 2. The map

Everything the [17th Shard map](https://roshar.17thshard.com) does, on top of our 3D world. Clone
<https://github.com/17thshard/roshar-map> and read how it behaves (`src/components`,
`src/stores/main.js`) before designing. Its data covers 119 places, 178 events and about 20 characters,
up to and including *Rhythm of War*.

- [x] **2.1 Lore data.** Bring places, events and characters into `world/lore/` as TOML: id, date, tags,
  chapter, related entries, Coppermind link, map position, plus a short description of our own. Load it
  into the world pack. Test that every relation and link target exists.
  *Done: 116 places, 178 events, 20 characters, 2 groups in `WorldPack::lore`. Positions are still those
  of their map. Places that are towns of ours name them in `settlement`; Klna is the one city of theirs
  that we don't have. The tests can't see whether a Coppermind page exists; the names are the ones their
  map links to.*
- [x] **2.2 Positions.** Convert their positions to our world. Use our own position wherever the place
  already exists in `world/world.toml`; for the rest, fit a smooth warp through the shared cities, since
  a plain linear fit is off by 44 km RMS. No land place may end up in the sea, or the reverse.
  *Needs 2.1.*
  *Done with a grid fitted to the coastlines (`tools/fit-map`), since the fit through the cities showed
  that the towns are what is off: the coasts agree within about 10 km, but our Hearthstone is about
  300 km from theirs, Kholinar 124, Shulin 95, Narak 77. Moving those towns to where the book map has
  them would be a job of its own. `Place::pos` and `Event::pos` are world metres; events near a town that
  is off move along with it. Shadesmar uses the same frame, so its places lie at the points of the
  physical world they correspond to.*
- [x] **2.3 Place names.** Above a certain height the view becomes a map: names of nations, seas, regions
  and cities, city dots and Oathgate marks. Size and fade them by height and importance, let nation
  names follow their territory, and avoid overlaps. On the way down they fade into the landscape.
  *Needs 1.3, 2.2.*
  *Done in `roshar_ui::labels`. The line a name follows is `label` in `world/lore/places.toml`.
  `Labels::hits` says which entry is where in the picture, for clicking.*
- [x] **2.4 Place panel.** Clicking a name highlights it, moves the camera there and opens a panel: a
  picture, the description, related entries, "Fly there" and a Coppermind link that opens in the browser.
  The picture is our own render of the place. Panel for characters too. *Needs 2.3.*
  *Done in `ExplorerHud::entry_panel`, for events and groups as well: `HudAction::Select(entry)` opens any
  of them. `flight.rs` moves the camera, `places.rs` has the views. After changing how a place looks, run
  `roshar-view --pictures world/pictures --only <id>`. People have no picture until 6. Events have no mark
  of their own on the map yet (3.1).*
- [x] **2.5 Search** over places, events and characters, forgiving about spelling. *Needs 2.4.*
  *Done in `search.rs`; F3 opens it. In scripts for `roshar-view --input`, `type:some_words` types.*
- [x] **2.6 Layers** that can be switched on and off: Silver Kingdoms borders, Oathgates and their links,
  who controls what (coalition, Odium, neutral), and the coordinate grid. Draw our own borders.
  *Needs 2.3.* `L` or the Layers button. Outlines are our own, coarse, in `world/lore/layers.toml` and
  roughened by `roshar_ui::areas`; no book gives exact borders, so a reader who knows them should look.
  Only one moment of the war is there (early 1175); 3.x can add more. `roshar_ui::geo` turns world
  positions into Rosharan degrees and back, for 2.7.
- [x] **2.7 Measuring.** Click points to get distances in kilometres and miles, and positions in Rosharan
  degrees (the scale runs from 0 to 200). *Needs 2.3.* `R`, or at the end of the Layers panel. Our world is
  2.4 times smaller than the planet of the books (radius 5,663 km), so long ways show both lengths.
- [x] **2.8 Shadesmar.** A second world shown by a transition: the land becomes a sea of glass beads, seas
  and rivers become obsidian ground. The map view with its 32 places, and flying over it. *Needs 2.4.*
  *Done with key X or `--shadesmar`. Nothing is stored: `roshar_gen::shadesmar` turns the physical terrain
  into the other one and writes the same function as WGSL for `terrain.wgsl`, so the camera and the picture
  agree. `Realm` in `roshar-ui` says which world it is and how far the change has gone. Buildings turn
  into the flames of souls in `solid.wgsl`. The shapes of the obsidian and the colours are our own.*
- [x] **2.8b Things to find in Shadesmar.** Glass plants on the shores, the far side of the Oathgates,
  Celebrant's harbour, Lasting Integrity (a tower whose inside is walked on all four walls), the ten
  pillars of Nohadon's Stairways and Riino's lighthouse. *Needs 2.8.*
  *Done in `roshar_gen::beyond`. The places stand where `world/lore/places.toml` has them, so there is no
  list of their own in the pack; three have a `pos` there because the map's point lay on beads. Object cells
  have four more tiers for Shadesmar (`THERE`), wanted only on the way there; `solid.wgsl` draws them there
  alone (128 is added to the material). `Material::Prism`, `Shape::Fronds` and `Shape::Coral` are for the
  plants. Plans and sizes are invented. Left out: the giant spren on the platforms, spren in the sky and the
  creatures that draw ships, for the reason under 6.2; ships lie at the piers. Nobody can walk on the
  platforms or the inner walls yet: the camera's ground is still the bare obsidian.*
- [x] **2.9 Better coastline.** Retrace coast, islands and rivers from roshar-map's `hq_map.png`, warped
  onto our world so that cities, roads and presets stay where they are.
  *Done by `tools/trace-map/coast.py`. That map turned out to have the same islands as ours, give or take
  18; what it adds is the fjords of Herdaz, 12 rivers and a cleaner outline. Within 20 km of towns, sites
  and roads the old shore stays to the metre, because harbours are built on it. A changed coast shifts
  the solved terrain everywhere by some metres, so presets that search for a site can find another one.*
- [x] **2.10 Borders.** The blue channel of `hq_map.png` holds the borders of nations where no river marks
  them. With the rivers they close into the outlines of today's nations: a map layer like the ones of 2.6,
  and a check on `world/regions/`. *Needs 2.6.*
  *Done by `tools/trace-map/borders.py`, which writes `world/lore/nations.toml`. Through the mountains that map
  leaves the borders open; the lines there are ours, as are the ends of the Frostlands and Kharbranth's land. The
  check found a fifth of Jah Keved counted as Herdaz and Shinovar's meadows in Alm, so the regions now follow these
  borders (`roshar_lore::Territories`); only mountain ranges and the Purelake go across them.*

## 3. The timeline

- [x] **3.1 Timeline bar.** All events along the bottom, to drag and scroll, spaced as roshar-map does it:
  centuries squeezed together, busy weeks spread out. Next, previous, first, last and go to date.
  Selecting an event flies there and opens its panel. *Needs 2.4.* Key T, `roshar_ui::timeline` for the
  distances and dates, `timeline_bar` in `hud.rs` for the drawing. The open event, and the one the pointer
  is at, have their mark and name on the map too (`event` in `labels.rs`).
- [x] **3.2 Calendar.** Rosharan dates (year.month.week.day; 5-day weeks, 10-week months, 10-month years),
  "about" for uncertain ones, and a short explanation of how to read them. *Needs 3.1.* Key K or the date
  on the timeline; `hud/calendar.rs`. It also gives the days their names, such as Palahakev for 5.8.4.
- [x] **3.3 Filters.** Hide or show events by book, character and group; give a filter its own separate
  timeline; lock next and previous to one of them. *Needs 3.1.* Filter on the timeline; `hud/filter.rs`.
  Hidden events are also gone from the calendar, the search and the lists in the panels, so that 3.4 can use
  this for spoilers. The main line keeps the events that a filter has on its own line, at the same place.
- [x] **3.4 Welcome and links.** A spoiler warning and short tour on first start, a help page, credits, and
  a way to copy a link or command that opens the same place or event. *Needs 3.1.* `hud/welcome.rs`; Copy
  link in the panels and key P; `--open ID` and `--welcome` for both programs. `roshar-window` remembers the
  welcome and what is hidden in `settings.toml` in the user's folder for settings. In the browser (7) the
  link would be an address.
- [ ] **3.5 Languages.** Make all interface text translatable. Last, and only once the texts have settled.

## 4. Scenes from the timeline

Arriving at a place through an event shows the place as it was then.

- [x] **4.1 Scene system.** One file per event, `world/scenes/<event-id>.toml`, that changes only the area
  around it: hide or replace buildings and landmarks, add its own, and set weather, light, smoke, fire
  and groups of figures, plus a camera to arrive at. Load and unload it without a stall, show which
  scene is active, and offer "Back to normal". Leaving the area or picking another event ends it. The
  ordinary world must stay exactly the same when no scene is active; test that. *Needs 3.1.* Areas to hide
  (`[[hide]]`), ground (`[[paint]]`), `[[flatten]]`, `[[solids]]`, `[light]` and `[camera]` work; "See it"
  in the panel of an event and `--scene ID` show it. Groups of figures come with 6.2.
- [x] **4.2 Effects.** Smoke, fire, dust, embers, glowing Stormlight and Voidlight, the red lightning of the
  Everstorm, all within the renderer's limits (no compute shaders or storage buffers). *Needs 4.1.*
  `[[effects]]` in a spot or a scene, see `EffectDef` in `roshar-lore`; `blaze` is fire, smoke and embers.
  Flames and Light also light what is around them. `sky = "everstorm"`, `--everstorm` or H for the storm.
- [x] **4.3 Battle of Kholinar** (`battle-of-kholinar`), the first full scene and the model for the rest:
  the besieging camps outside, the breached wall and gates, burning districts, barricades, the changed
  palace, a dark sky. *Needs 4.2.* Figures are missing until section 6 (assault in the breach and on the
  ladders, Wall Guard, prisoners, Fused in the air). For the next scenes: `[[camps]]`, `[[rubble]]`,
  `[[barricades]]` and `[[ladders]]` in `roshar_lore::props` fill an area from one entry, `[[ruin]]` burns
  a share of the houses of a planned city, and `clouds` in `[light]` closes the sky.
- [x] **4.4 More scenes**, one at a time. *Needs 4.3.*
  - [x] `battle-of-narak-and-the-everstorm`: two storms meeting over the central plateau. Left for
    figures: the singing listeners and the army. New for all scenes: `sky = "clash"` and the effect
    `lightning`, whose `tint` is its colour.
  - [x] `the-battle-of-thaylen-field`: the broken wall, the fleet, the red mist, two thunderclasts, the pillar
    of light. Left for figures: Dalinar, the Radiants, the armies. New: `[[ships]]` in scenes, and `tint`
    also colours `stormlight`.
  - [x] `battle-of-the-tower`: the plateau, the chrysalis, the bridges that left and the one that came back.
    The Tower is a real plateau now that rises 88 m to its point (`TOWER_*` in `roshar_gen::geology`). Left
    for figures: three armies and Bridge Four. New: `[[bridges]]` from rim to rim, and `[[litter]]` for the
    weapons and banners that a battle leaves.
  - [x] `return-to-the-rift`: Rathalas burning, with the city as it stood before (`unburnt = true`). Left for
    figures: the archers on the rim and the people
  - [x] `gavilars-assassination`: the palace in Kholinar at night, during the feast. New: `sky = "night"` with stars, the
    three moons and lamps behind the windows of facades, also in the app (H) and as `roshar-view --night`
  - [x] `kaladin-strung-up`: the bridge crew barracks as a highstorm arrives (the figure is a few plain shapes until 6.x)
  - [x] `chasmfiend-hunt-disaster`: the hunt on the plateau; the beast is built by hand out of simple solids
  - [x] `urithiru-rediscovered`, `urithiru-captured`, `urithiru-liberated`: dark, in violet, and blazing.
    New: `tower = "dormant"`, `"settled"`, `"held"`, `"waking"` or `"awake"` in a scene. Left for figures:
    the armies on the plaza, the Fused, Kaladin's leap
- [x] **4.5 Lasting changes.** `roshar_pack::Era` has what differs between dates, `WorldPack::era_of` which
  events change it: Rathalas before it burned, and Urithiru awake, abandoned, settled and occupied. The open
  timeline decides, without it the world is that of the end; `roshar-view --date 1160` shows a date without
  the interface. Worth adding later: the warcamps before the war, the wall of Thaylen City

## 5. Places

- [x] **5.1 Urithiru**, after the proportions of
  [Urithiru at Dusk](https://github.com/tsubasawolfy/urithiru-at-dusk), which has **no licence**: don't copy
  its meshes, textures or code. The tower is in `roshar_gen::tower` (masses that are drawn from any
  distance, and details in cells), its shelf and ridges in `roshar_gen::tower_ground`. New for all places:
  the shapes `Arch`, `Quarter`, `Pane` (can be seen through from behind) and `Balustrade`, and the
  materials `Glass`, `Crop` and `Cloister`. No road leads there any more. Still open: rooms behind the
  galleries, the pillar and the docks for the Fourth Bridge, and people.
- [x] **5.2 City plans** like Kholinar's, one at a time. All that were on the list are built.
  A plan without a traced map lists `[[wards]]`, which `roshar_gen::city` cuts into blocks and streets, and
  has a `[style]` for its houses; `wall_ends`, `[[terraces]]`, `[[stairs]]`, `[[piers]]` and `[[grounds]]`
  do the rest, see `world/cities/thaylen_city.toml`. Landmarks go into the spot, ships are `[[spots.ships]]`.
  - [x] Thaylen City: tiers around the harbour, docks, wall, temple square, palace, mountain behind it
  - [x] Azimir: eight avenues around the Bronze Palace, the dome over the Oathgate with a hall to walk into, and the
    Grand Market (`city::azimir`; parts for the next cities in `city::parts`). New: shapes `Bulb` and `Cupola`,
    material `Lattice`, and `front`, `plot_m`, `depth_m`, `bronze_domes` and `cloth` in a `[style]`
  - [x] Kharbranth: a wedge with 42 terraces (`kharbranth_ground`), a winding road, streets of stairs, bell towers, the
    harbour and the Conclave (`city::kharbranth`)
  - [x] Vedenar: a six-sided city on grand terraces over the sea (`vedenar_ground`), with garden terraces, the Oathgate on
    one of them, a palace and a harbour (`city::vedenar`). Half burnt since the war of 1173 (`burnt`, and `BURNT` in
    `era.rs` for the date); `burnt` below 0.9 spares palaces and what is made of wood
  - [x] Rathalas: rows of houses on the ledges of a cleft (`roshar_gen::rift` is its shape, for the terrain and for
    `city::rift`), now on the real shore of the Sea of Spears. In ruins today through `burnt` in its style
  - [x] Yeddaw: slots in a plain of fields (`yeddaw_ground`), house fronts along all their walls, bridges, squares and
    the Grand Indicium in the pit in the middle (`city::yeddaw`)
  - [x] Rall Elorim: a floor under a roof of rock in the lee of a mountain (`rall_ground`; the roof is the shape
    `Overhang`), falls over its edge into a round reservoir with the temple over the Oathgate, five canals, the palace
    of the Triumvirate and houses against the rock (`city::rall`). It moved 26 km, into the mountains
  - [x] Kasitor: a round bay between two horns (`kasitor_ground`) and around it a city in three tiers of brick houses,
    with stands on the quay to watch the four pedestals in the water, a hall and a tower of the hour
    (`city::kasitor`). Not on the list at first
  - [x] The Shallow Crypts: vaulted houses along lanes cut into a shelf of rock (`crypts_ground`), the yard where slaves
    are sold, a quay and a mole with a light (`city::crypts`). Not on the list either; Akinah is still crude
  - [x] All 28 other towns: `roshar_gen::town_plan` makes a plan for each when the world is packed, as large as its
    people need, on dry and level ground, with streets to its roads, a square with a cistern and stalls, a temple, the
    house of the citylord, jetties by the sea and an Oathgate where there is one (`[[civics]]`, `city::town`), and a
    `[style]` for each people. New: roofs that slope to the east (`lee` in a style, the shape `LeeRoof`). New Natanan
    moved 700 m, off a spit
  - [x] The villages and huts of the country: houses of the same kinds, facing two lanes that meet at a small square,
    with gardens behind (`roshar_gen::village` knows what lies where, for the ground and for the houses). The generic
    city of before (`emit_city`) is gone
  - [x] The streets at eye level: steps up to doors, hoods, signs, lamps, benches (people sit on them), barrels, crates,
    plants in pots and creepers (`city::fronts`), paving without the bumps of open ground (`City::paved`), and jetties
    that reach the shore, with boats and a ship (`Builder::moor`). Doors in the side of a corner house have no steps
  - [x] Gardens in the planned towns (`city::gardens`): one block in thirteen, with shalebark hedges, moss, trees and a
    basin with benches; lawns in Shinovar
  - [x] Akinah: ten petals of rock with ruins on them around a broken drum (`roshar_gen::akinah_ground`,
    `city::akinah`), spikes in the sea, and a storm that stands around it (new effect `storm`)
  - [x] Narak: four plateaus with chasms between instead of a pit (`roshar_gen::narak_ground`), ruins under crem, the
    old tower, barracks, a wall and bridges (`city::narak`)
  - [x] The monastery in Shinovar on a hill of rock (`monastery_ground`, `city::shin`), the village on Relu-na
    (`city::relu`), houses like rockbuds in all villages of the Purelake (`purelake.rs`) with people wading between them, tents in the staging camps
- [x] **5.3 Kholinar**: the four gates that had no road lead to the villages around the city, one of them over the
  river, and each windblade is one smooth solid (`city::blade`, shapes `Blade0` to `Blade3`).
- [x] **5.4 The warcamps**: ten camps in craters whose rims are part of the terrain (`crater_rim` in `geology.rs`),
  listed with their gates, colours, order and bridge crews in `world/warcamps.toml` and built by
  `roshar_gen::city::camp`. The palace of the king has its own hill, the dueling arena its own small crater.
  Which camp lies where, their sizes and most colours are ours. Still missing: the feast basin and the
  outer market.
- [x] **5.5 Inside the chasms**: plants, debris, pools and remains on the floor, for a walk along the bottom.
  *Done by `roshar_gen::chasm_floor`: murky pools, vines and fungus on mossy walls, trunks jammed between
  them, driftwood, pieces of bridges, soldiers' bones and shed carapace. Preset `chasm_floor` and a
  destination of the same name. Not there yet: the flood that a highstorm sends through, and animals.*
- [x] **5.6 The Valley** of the Nightwatcher is a real hollow in the mountains since 2.9, but the forest
  covers little of it and the way in is not a gorge.
  *Done by `roshar_gen::valley`: cliffs with a ledge all around, closed woods, a fall, pool and creek, and a
  gorge from the north with the trail. New effect kind `spren`, here for lifespren. Presets
  `nightwatcher_valley` and `valley_trail`. The Nightwatcher herself waits for section 6.*
- [x] **5.7 River banks**: saw-toothed shadows along the edge from close by, and straight corners where
  rivers meet (presets `river_valley_lait` and `river_confluence`).
  Seen from about a kilometre, the feet of steep cliffs have black teeth of shadow too (the scene of
  `battle-of-narak-and-the-everstorm` from [-250, -820, 150]); they are gone from nearby.
  *Done: banks slope into the water, waterlines wander a little, corners between rivers are rounded, and tiles
  with cliffs cast far shadows with their full mesh. Rims of cliffs that turn away from the sun can still look
  ragged from about half a kilometre, where the light just grazes them.*
- [x] **5.8 Seen from afar**: cities, Urithiru, camps and villages should look from any distance like they do from
  nearby, and nothing should pop up on the way.
  *Done: houses are drawn until they are about a pixel, 16 km away (it was 3 to 7), in a tier of cells of their
  own, and shrink over the last eighth of their range. Beyond, terrain tiles are painted with the colours of all
  that is built on them (`built_colours` in `objects.rs`, levels 3 to 9), so a city can be made out from about 250
  km. Rivers narrower than a texel are painted as well (`streams.rs`); they used to break up at 100 km and vanish.
  The green of farmed country fades in over four levels instead of at one. Compare a place at several distances
  after changes there. Mid-range views of a city now hold up to 35,000 solids where it was some hundreds, about as
  many as from within; unmeasured on real hardware.*

## 6. Characters

Where characters will appear and what they will do is still open, apart from scenes. Build them so they
can be put anywhere. The design of the skeleton and animation is in
[docs/characters.md](docs/characters.md).

The look follows the VR game *The Way of Kings: Escape the Shattered Plains* (Arcturus, 2018, no longer
sold): realistic and weathered, not cartoonish. Six pictures come with the fetch script, in
`references/way-of-kings-vr/`. Take the direction from them, not the designs line by line.

- [x] **6.1 Skeleton and movement.** A new crate, `crates/roshar-figure`, with no rendering in it: the
  skeleton, pose solving, standing, walking, jogging and sprinting on uneven ground, and smooth changes
  between them. Include the measured tests from docs/characters.md.
  *Done.* `State::advance` goes on in time, `pose` gives the joints of a state, a `Follower` keeps the feet
  of a near figure planted. The gait cycles are drawn by hand and could be replaced by the open recordings
  named in docs/characters.md, whose sites were blocked. Known: running up or down steps, or turning round
  at a run, still jolts the body by up to 15 cm in a frame, because the legs run out of reach.
- [x] **6.2 Drawing figures.** One skinned mesh per kind of body, instanced, with levels of detail and
  shadows. Aim for a few near figures in full detail and hundreds far away. Add a `lineup` preset with
  every character side by side, and strips of pictures through each movement. *Needs 6.1.*
  *Done.* `crates/roshar-render/src/figures`: bodies and clothes are solid shapes on the joints that flow into
  each other (`people.rs`), meshed at load in four levels of detail (`sculpt.rs`). `Renderer::set_figures` takes
  the figures. So far one kind, a townsman, with hair, beards, colours and builds from a seed. `--preset lineup`,
  `--strip walk run turn ...` and `--strip crowd` show them: 600 figures are 2.9 million triangles, 8 near ones
  0.5 million at 1920x1080. Speed on real hardware is unmeasured. The strips showed walkers lifting the leading
  foot 13 cm just before it lands; that is fixed and tested. The start of a quick walk passes its test of
  calmness only narrowly.
- [x] **6.3 to 6.5 Characters of the books.** *Not made, by decision: well-known characters and creatures belong to
  their author. Soldiers of no name, townsfolk, guards and animals of our own fill the world instead, and one walks
  through it as a traveller of no name.*
- [x] **6.6 A giant animal**, in place of the one of the books. *Needs 6.2.*
  *Done: the tarnback, invented: a grazer 7 m tall on eight stilts, with rain and a garden in its bowl of a shell.
  `roshar_figure::tarnback` has its bones and walk, `tread.rs` the stepping that it shares with the bandback,
  `figures/giants.rs` its body. `wild.rs` puts groups of two to four in level open country, away from people; in a
  highstorm they let themselves down. Their steps are heard. `--strip tarnbacks`, `--preset tarnbacks`. Flocks
  of sheetwings, flat gliders with long tails, go round over the coasts and call (`roshar_figure::sheetwing`,
  `figures/flyers.rs`, `flocks.rs`, `--strip sheetwings`); they flee from storms. Left: a hunter in the chasms.*
- [x] **6.7 More people**: Alethi soldiers and bridge crews, townsfolk dressed by nation, Shardbearers in
  Plate, Fused, and chulls pulling carts.
  *Done: men, women, children and town guards (`figures::Kind`), with pieces of clothing they may have or lack and
  the colours of four regions (`figures::Folk`), all invented. Skirts are `Layer::draped`: they follow both legs by
  height and side. Carts and travellers go on the roads between towns (`traffic.rs`), pulled by the bandback, a
  six-legged banded animal of our own (`roshar_figure::beast`, `figures/beasts.rs`; `--strip beast carts`). Herds
  graze in the pens of the warcamps and beside shepherds' huts (`herd.rs`). The
  world build looks for the streets of walled towns on a raster of everything that stands there and keeps them in the
  pack (`roshar_gen::streets`, 68 ways in 35 towns); carts come in from the roads and go on through the gates along
  them, and people step aside. Kharbranth, Yeddaw, Eila, the Shallow Crypts and the monastery have none: too steep or
  too narrow. Shardbearers and Fused are not made, by decision (6.3-6.5).*
- [x] **6.8 Actions**: spear drill, fighting, carrying a bridge as a crew, sitting, talking, flying by
  Lashing.
  *Done: `roshar_figure::Act` (talking, handling wares, carrying a basket or a sack, holding a spear, a spear drill
  for two hands). An action only sets targets; `Follower` makes the way between any two of them. Hands close on what
  they hold and turn along it. Towns use them, and squads drill in the warcamps. People sit on benches, beside walls
  and in rings on the ground (`State::sat` and `seat`), and crews of fifteen run with a bridge on the road between
  the warcamps (`traffic.rs`). In battles pairs fight (`Act::Duel`): one strikes high, from above or low, the other
  parries, the shafts meet and are heard, and both step to and fro together (`--strip duel`). Whoever goes on foot
  can fly: Space in the air, then up with Space, down with C, F to let go. Long falls spread the arms and end deep in
  the knees (`roshar_figure::aloft`, `--strip fly fall land`). Clothes and hair do not blow in the wind yet, and nobody
  but the user flies.*
- [x] **6.9 Populate a place.** As a trial, people going about their day in Kholinar's market, and figures
  in the Battle of Kholinar. *Needs 6.7, 4.3.*
  *Done: `roshar_render::crowd` puts people in all towns, villages and camps within 230 m of the camera. They walk
  between the loaded houses, pass one another, stand at market stalls, stay in during highstorms and mostly at night.
  Nobody lives in Rathalas after the fire or on Akinah. Scenes
  have `[[people]]`: groups that stand about, stand in ranks or fight with spears. Soldiers of no name are in five
  scenes, among them a new one of the last battle before Vedenar. People also use stairs, quays and bridges:
  `roshar_render::footways` finds what can be reached from the ground step by step, one height for each square metre,
  so nobody passes under a bridge that others cross. Left: upper floors; the attackers in the Battle of Kholinar, who have no figures.*

## 7. Later

- [x] **7.1 In the browser.** The renderer already keeps to WebGPU and WebGL2 limits. A web build would let
  people open a place or event from a link.
  *Done: `roshar-window` itself builds for wasm, `tools/web/build.py` makes the page (11 MB program, 2 MB world) and
  `tools/web/check.js` opens it in a headless browser. What differs from the desktop is in `native.rs` and `web.rs`.
  Web workers bake tiles and build objects through `roshar_render::remote`, since threads need special headers.
  On 4 cores with software drawing it starts in 12-15 s and a tile takes a worker 40 ms; real graphics and phones are
  unmeasured. Not published anywhere: that is the owner's to decide. Left: people's
  surroundings are still worked out between two pictures.*
  *Phones: held upright they get a layout of their own (one row of buttons and a menu, a short card, sheets in two
  columns), and fingers a stick, Up, Down and Jump, lists that scroll and words without keys. A field that nobody sees
  brings up the keyboard. `roshar-view --ui --touch --width 390 --height 844` shows it, `tools/web/check.js --phone` tries
  it in a browser; `explorer/touch.rs`, `hud/thumbs.rs`. Not tried on a real phone.*
- [x] **7.2 Walking**: explore on foot, with collisions, using a character from section 6.
  *Done: V, or Walk among the buttons, sets a traveller in the dress of the land where one looks. WASD or a click on the
  ground walks, Shift runs, Space jumps, the wheel brings the camera from 16 m behind into their eyes. They run into and
  stand on the very triangles that are drawn (`roshar_render::obstacles`), so stairs, bridges, terraces, roofs and the
  platforms of Shadesmar carry them; the Purelake is waded through, deeper water stops them. `roshar-ui/src/walk.rs`
  moves them and the camera, its tests wander through nine places and climb stairs. A step costs about 15 µs. People go
  around them. Left: houses have no inside, other people and beasts can be walked through, and the townspeople still
  keep to the terrain; `obstacles` could carry them too. The desktop window itself has not been tried by hand.*
- [x] **7.3 Sound**: wind, storms, water, cities.
  *Done: everything is made from noise and sines at the start (`crates/roshar-sound`, 12 voices that go on and 9 sorts of
  sounds heard once), so there are no recordings and no licences. `roshar-ui/src/hearing.rs` decides what is heard
  where: wind, howling chasms and peaks, storm, rain and thunder, surf, rivers, waterfalls, leaves, people, fires, the
  beads and stillness of Shadesmar, and steps on eight kinds of ground. N or the word under the small map turns it low, off and on;
  that is remembered. A page starts it with the first click. `roshar-view --input ... --sound file.wav` writes down
  what would be heard. Nobody has listened to it yet: it was checked by its spectra, loudness and tests only, so the
  first thing to do is to listen and say what sounds wrong. Left: steps of other people, animals, bells, music.*
