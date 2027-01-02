# nobiscuit

[![CI](https://github.com/kako-jun/nobiscuit/actions/workflows/ci.yml/badge.svg)](https://github.com/kako-jun/nobiscuit/actions/workflows/ci.yml) [![crates.io](https://img.shields.io/crates/v/nobiscuit-cli.svg)](https://crates.io/crates/nobiscuit-cli) [![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

<p>
  <a href="https://nostalgic.llll-ll.com"><img src="https://api.nostalgic.llll-ll.com/visit?action=increment&id=github-dd2ff686&format=image&theme=github" alt="Visitors" align="middle"></a>
  <a href="https://nostalgic.llll-ll.com/yokoso"><img src="https://api.nostalgic.llll-ll.com/yokoso?action=get&id=github-dd2ff686&format=image" alt="Welcome" align="middle"></a>
</p>

TUI raycasting 3D maze game. DOOM-style first-person perspective rendered entirely in the terminal using half-block characters and 24-bit true color.

Inspired by Doraemon's "Home Maze" episode — wander through an endless house, eat biscuits to survive, and find the garagara: it was in your room for the opening lottery, but once the game starts it has moved to some other bedroom, somewhere in the house, and nobody tells you where.

Site: https://kako-jun.github.io/nobiscuit/

## Features

- Wizardry-style grid movement with smooth animation
- Procedural wall textures (wood grain, nageshi, baseboard)
- Perspective-correct floor and ceiling rendering
- Multi-floor maze (1–12 floors, determined by the opening lottery)
- Random house plans (room interiors 3-5 x 3-4 cells (2-high beside the corridor), sized for tatami modules
  and furniture under the owner's 2026-12-28 likeness-first scale ruling) with
  room roles — genkan, living room, kitchen, bath, toilet, bedrooms — that
  decide door types and floor materials (tatami, boards, wet-area tile, stone)
- A width-2 corridor that spans only part of the floor, with doors on both sides;
  a second corridor segment in a neighbouring band joins it directly through an
  open passage (no door), so corridors bend and branch into a network;
  direct room-to-room doors and living/bedroom window loops create branching routes
- Walk-through windows with visible frames and a view into the next room, alongside
  solid decorative shoji placed as continuous runs along a wall
- Role-based furniture sprites (TV, desk, tansu chest, fridge) and an indoor
  warm off-white ceiling
- Real staircases: a landing-steps-landing run reserved at the same (x, y) on both
  floors of a boundary, with sloped floors via a HeightMap — you walk up and down,
  turning back mid-flight works, on every floor alike
- Wrap-around (torus) floors: the left/right and top/bottom edges connect, so the
  house has no perimeter to navigate by — seam crossings are ordinary paired doors,
  windows or open interiors, and the view, sprites and minimap all continue across
  the seam — every floor wraps, the top one included
- Anomaly floors: occasionally a boundary grows 2–4 staircases side by side, a
  cluster of rooms connects through nothing but doors, or one long wall turns
  into a run of windows — placed uniformly at random, so the anomaly never
  reveals where in the house you are
- Biscuit sprites with hunger system
- No special rooms: every floor is an ordinary generated house floor and you start
  in a top-floor bedroom; the garagara goal hides in a different bedroom each seed
  and never shows on the minimap
- Semi-transparent minimap overlay
- Floor indicator HUD

## Install

```bash
cargo install nobiscuit-cli
```

Or build from source:

```bash
cargo build --release
./target/release/nobiscuit
```

## Controls

| Key | Action |
|---|---|
| W / Up | Move forward |
| S / Down | Move backward |
| A / Left | Turn left |
| D / Right | Turn right |
| M | Toggle minimap |
| C | Toggle control mode (Classic / Modern) |
| T | Toggle render mode (Color / Comic B&W screentone) |
| Q / Esc | Quit |

## Requirements

- Terminal with 24-bit true color support (most modern terminals)
- Recommended size: 80x24 or larger

## Reproducible exploration

```bash
NOBISCUIT_DEBUG=1 NOBISCUIT_SEED=42 NOBISCUIT_SPINS=5 cargo run --release
```

`NOBISCUIT_SEED` accepts an unsigned 64-bit integer. `NOBISCUIT_SPINS` accepts a
positive 32-bit integer and skips the initial lottery; use at least 3 spins to
explore generated floors (1–2 spins select only the fixed final room). Invalid
values fall back to random generation or the normal lottery. The same seed and
spin count reproduce the initial world on each launch; the opening placeholder
uses a separate random stream. Single-floor games start at the final room entrance.
Retry returns to
the lottery and continues the same random stream. Debug mode reveals the minimap;
W/S move, A/D turn, M toggles the map, and Q quits.

## Architecture

nobiscuit is a thin binary on top of [`termray`](https://github.com/kako-jun/termray),
a reusable TUI raycasting engine. termray provides the rendering skeleton
(ray casting, wall / floor / sprite drawing) and nobiscuit supplies the
Japanese-house textures (fusuma, shoji, window, doors) and tatami floor via
`WallTexturer` / `FloorTexturer` / `SpriteArt` trait implementations.

```
termray (external crate)
  └── nobiscuit (this repo)
        ├── maze generation, player, HUD, minimap
        ├── NobiscuitMap (custom is_solid for stairs/windows/doors)
        └── NobiscuitTextures (fusuma, shoji, tatami, biscuit sprites)
```

The engine renders to an abstract framebuffer. The CLI converts it to half-block characters (`▀`) where each terminal cell represents 2 vertical pixels using foreground/background colors.

## Documentation

- [docs/game-design.md](docs/game-design.md)
- [docs/specification.md](docs/specification.md)
- [docs/architecture.md](docs/architecture.md)
- [CHANGELOG.md](CHANGELOG.md)

## Contributing

Bug reports and bug-fix pull requests are welcome. Contributions are under the MIT License.

## Author

kako-jun — <https://llll-ll.com> / <https://github.com/kako-jun>

## License

[MIT](LICENSE)

Third-party materials (code, fonts, images, data) remain under their own licenses.
