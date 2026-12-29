# nobiscuit - Specification

## Overview

nobiscuit は TUI レイキャスティング 3D 迷路ゲーム。Rust + crossterm で実装。
ハーフブロック文字（`▀`）と 24bit True Color でターミナル内に DOOM 風の一人称 3D を描画する。

## Requirements

- Terminal with 24-bit true color support (iTerm2, WezTerm, Alacritty, Windows Terminal, etc.)
- Recommended size: 80x24 or larger

## Install

```bash
# From source
cargo build --release
./target/release/nobiscuit

# Or install to PATH
cargo install --path crates/nobiscuit-cli
```

## Crate Structure

Single-crate workspace; raycasting primitives come from the external `termray` crate.

| Crate | Type | Dependencies | Purpose |
|---|---|---|---|
| termray (external) | lib | none | Generic raycasting engine, framebuffer, sprite system |
| nobiscuit-cli | bin | termray, crossterm, rand | Game binary (maze, HUD, Japanese-house textures) |

## Engine API (from termray)

### Framebuffer

```rust
Framebuffer::new(width, height) -> Framebuffer
fb.clear(color)
fb.set_pixel(x, y, color)
fb.get_pixel(x, y) -> Color
fb.blend_pixel(x, y, color, alpha)  // alpha blending
```

### Raycasting

```rust
cast_ray(map, origin, angle, max_depth) -> Option<RayHit>
camera.cast_all_rays(map, num_rays, max_depth) -> Vec<Option<RayHit>>
```

### Rendering

termray rendering functions take pluggable `WallTexturer` / `FloorTexturer` / `SpriteArt`
trait objects instead of hard-coded styling. nobiscuit implements them on its
`NobiscuitTextures` struct in `src/textures.rs`.

```rust
// termray 0.3: wall/floor renderers take a HeightMap + Camera.
// nobiscuit passes the current floor's NobiscuitHeightMap (flat except on
// staircase runs, where floor and ceiling rise together — #30).
render_walls(fb, rays, &wall_texturer, &heights, camera, max_depth)
render_floor_ceiling(fb, rays, &floor_texturer, &heights, camera, max_depth)
project_sprites(sprites, camera, &heights, screen_width, screen_height) -> Vec<SpriteRenderResult>
render_sprites(fb, projected, rays, &sprite_art, max_depth)
```

### Map

termray reserves three tile IDs (0 EMPTY / 1 WALL / 2 VOID). Anything else is
user-defined; nobiscuit uses 3..=12 for its Japanese-house tiles
(see `crates/nobiscuit-cli/src/tiles.rs`).

```rust
trait TileMap {
    fn width(&self) -> usize;
    fn height(&self) -> usize;
    fn get(&self, x: i32, y: i32) -> Option<TileType>;
    fn is_solid(&self, x: i32, y: i32) -> bool;
}

// termray-reserved
const TILE_EMPTY: u8 = 0;
const TILE_WALL:  u8 = 1;
const TILE_VOID:  u8 = 2;
// nobiscuit-specific (src/tiles.rs)
const TILE_WINDOW:       u8 = 4; // id 3 was TILE_GOAL, retired in Issue #55
const TILE_STAIRS_UP:    u8 = 5;
const TILE_STAIRS_DOWN:  u8 = 6;
const TILE_DOOR_FUSUMA:  u8 = 7;
const TILE_DOOR_KITCHEN: u8 = 8;
const TILE_DOOR_TOILET:  u8 = 9;
const TILE_DOOR_GENKAN:  u8 = 10;
const TILE_SHOJI:        u8 = 11;
const TILE_WINDOW_PASS:  u8 = 12;
```

## Game Parameters

| Parameter | Value | Description |
|---|---|---|
| Target FPS | 30 | Frame rate |
| Max depth | 20.0 | Maximum ray distance |
| Maze size | 15x13 ~ 121x91 | Determined by galagala spins |
| Num floors | 1 ~ 12 | Determined by galagala spins |
| FOV | 60° (π/3) | Field of view |
| Move speed | 4.0 | Grid moves per second (animation) |
| Turn speed | 6.0 | 90° turns per second (animation) |
| Control modes | Classic (default) / Modern, toggled with C | Modern: continuous movement at 3.5 tiles/sec, free-angle turning at 2.2 rad/sec, circle collision radius 0.25 with wall sliding; floor switching still goes through `World::resolve_move` per blocked axis (`World::free_move_axis`), so staircases, closed doors and walls behave exactly as in Classic (Issue #12) |
| Display modes | Color (default) / Comic, toggled with T | Comic is a final-frame post-process (Issue #46): luminance (Rec.601) is quantised into 6 bands and each band is drawn with a fixed nominal ink density (1.0, 0.8, 0.6, 0.4, 0.2, 0.0; the 4x4 Bayer matrix realises 16/13/10/6/3/0 ink pixels per period) via a 4x4 Bayer ordered dither, so output pixels are pure black or white only. Applied to the finished framebuffer, so the 3D view, minimap and HUD are toned together; no element is colour-only (hunger reads by bar length and tone band; in comic mode the minimap switches to a widely spaced grayscale palette whose wall/floor gap still exceeds one tone band after the 0.4 alpha blend — guaranteeing the map structure separates — while other tile kinds are brightness-ordered (shoji / window-pass / fusuma brightest), and the player dot / direction line are drawn in pure black / pure white so they remain the darkest / brightest marks in their neighbourhood after their 0.8 blend. The colour palette cannot be reused: its blended wall/floor gap is smaller than one band) |
| Hunger drain | 0.02/sec | ~50 seconds to starve |
| Biscuit restore | 0.30 | Hunger restored per biscuit (raised from 0.15 in Issue #42 to offset sparser density) |
| Biscuit count | 4.5 × √(empty tiles) per floor, capped at 1/3 of empty tiles, min 5 (the minimum wins on very small floors, where the count can exceed the 1/3 cap) | Tapering count so world totals grow sublinearly with size (Issue #42): seed-42 totals 139 / 270 / 758 / 1,913 / 4,337 across the 25x19x2F – 121x91x12F tiers, vs 85 / 274 / 1,531 / 6,637 / 23,734 under the old flat 1/3 density. The three largest tiers rose by 1–2 in Issue #44 (seam openings add a few empty tiles, and the rng stream shifts because decoration scans now cover the ring lines); Issue #45 shifted the stream again with its anomaly rolls (spins=5 −2, the two largest tiers +28/+10); Issue #47 shifted it with block formation (spins=5 +1, spins=8 +1, spins=11 −2, spins=16 +4), Issue #54 by +1 (spins=11) / −1 (spins=16) because kitchens never open through a window, and Issue #55 raised every tier by roughly one floor's worth, because the top floor is a full generated floor now instead of the old goal template, and re-based the test guidelines accordingly (the per-floor formula and the tapering density are unchanged). Issue #58 shifted only the largest tier by +1 (4,336 → 4,337 in the enumeration above: a role-run conversion on one of seed 42's twelve floors changes an opening, adding an empty tile) |
| Biscuit reveal flash | 0.75 s, every 5th biscuit | Full-map reveal on pickup (Issue #42); expected revealed share of walking time ≈ 20% at the cap density on normal floors (an expectation under even spacing, not a hard bound — shuffled placement can cluster pickups). The M-key minimap (3 s, 0.03 hunger cost) is unchanged |
| Pickup distance | 0.5 | World units to pick up item |
| Minimap scale | 2 | Pixels per map tile |
| Minimap alpha | 0.4 | Overlay transparency |
| Room interior | Width 3–5, height 3–4 cells (2 for corridor-band side rooms; at the API-only 15x13 minimum, room bands also squeeze to height 2 — game tiers start at 25x19 for multi-floor plans) | Scale set by the owner's 2026-12-28 ruling (Nobi-house likeness over Issue #4's original dimensions); axes segmented by random compositions of pitches 4–6 (width) / 4–5 (height) so smaller rooms occur; rooms are structured with tatami modules and role furniture so they do not read as empty halls |
| Room roles | 1 genkan, 1+ living, water set (toilet/bath/kitchen), rest bedrooms | Assigned per floor; extra water sets every 24 rooms. Roles decide door type and floor material. Extra kitchens (Issue #54): kitchens are not unique per floor — beyond the water sets, leftover rooms may become kitchens (solo extras at 6 per mille per room, and on a 10% layout-hash roll one consecutive run of 2–3 adjacent kitchens), rolled on geometry hashes (position-independent, no rng consumed). A kitchen↔kitchen opening takes the kitchen door, symmetric, by the role-pair rule. Same-role runs (Issue #58): the run mechanism is generic — toilets (8% layout-hash roll), baths (8%) and living rooms (6%) may each convert one chain of 2–3 leftover bedrooms, as additions outside the blocks, so the block guarantees survive; measured at 31x25 over seeds 0..200: toilet runs on 8.5% of floors, bath runs 5%, living runs 5.5%. Chains are selected by a mixed geometry hash (the raw hash minimum leaned measurably against one floor ninth). Staircase runs stay with the Issue #45 anomaly and are not duplicated here |
| Room blocks (Issue #47) | Water block = one adjacent kitchen+bath+toilet cluster; living block = living + adjacent continuation room; bedroom block = bedroom + small adjacent closet room | Role sets are placed as spatial blocks, not scattered: each water set goes to a connected triple of neighbouring rooms (smallest total area; fallback to scattered assignment only when no triple remains), the living room takes its largest adjacent free room as the continuation room, and a bedroom pairs with its smallest adjacent free room as its closet. Inside a block, rooms connect room to room by doors only (intra-block pairs are force-opened as doors and excluded from window selections); corridors stay outside blocks. Placement is by area plus a geometry-hash jitter — position-independent, no rng consumed. Floors form zero to a few blocks |
| Main corridor | Width 2, partial span | Reserved band covering part of the floor (not wall to wall); at least two room entrances on each side on standard maps. Corridor runs (Issue #58): on an 8% geometry-hash roll the main corridor instead spans its whole band — a corridor zone longer than usual. A corridor counts as long at an interior length of CORRIDOR_LONG_MIN_CELLS (20) or more; the full-band event is only rolled where the full span reaches that metric, and realises on 5.5% of layout-path floors and 11.2% of planned floors at 31x25 (the two paths hash different segment geometry) |
| Corridor junctions | Open passage, up to 2 cells wide | A second corridor segment in a band beside the main corridor, overlapping its x-range by at least 4 cells, joins it directly through the shared wall (wall removed — no door, no window, so opening-type consistency is untouched). Present on >=90% of floors on the tooling generation path and >=75% of planned floors at 31x25 and up, counted structurally in tests (Issue #33) |
| Shared-wall openings | 1 per region pair | Jambs preserved; opening type is consistent (door<->door, window<->window, stairs<->stairs, never mixed) |
| Staircases | Straight run: landing + 4 steps + landing (2 steps on small maps), 2 rows wide | One per floor boundary (but see Anomaly floors), footprint identical (x, y, direction) on both floors; planned world-wide before floor generation (WorldPlan) and reserved as a band; floor height rises 0→1 across the run via HeightMap, ceiling follows; floor switching is position-driven while walking the run — no teleport trigger |
| Anomaly floors (Issue #45) | Occasional, position-independent | With probability 0.04 a floor boundary carries a cluster of 2–4 staircases instead of one (same band row and direction, a room in every gap; every boundary is eligible since Issue #55 abolished the goal boundary's exemption). Independently, each floor rolls 0.05 for a door zone — a region plus its wall neighbours whose shared openings are all doors, placed to cluster into runs of adjacent doors (measured on 3.5% of floors) — and 0.05 for a window run — a contiguous chain of window-eligible pairs along one straight interior wall line, all opening as pass-through windows, the run's placed windows structurally at most 9 cells apart (measured on 4.2% of floors before Issue #47's chain construction; about 2.5% of planned floors at 31x25 since). About 14% of floors show some anomaly. Placement is uniform-random (anchor region, wall line, shaft slack), never derived from position, so an anomaly reveals nothing about where in the house it sits; tests pin the rates and the spread across floor thirds. All invariants hold on anomaly floors: type consistency (door<->door, window<->window), no window-only-entrance room, pillar rules, torus/seam rules. Pinned encounters at 31x25, 3 floors: seed 3 boundary 0 = two staircases, seed 1 floor 0 = door zone, seed 46 floor 0 = window run (moved to seed 63 by Issue #47, restored by Issue #55's stream shift) |
| Extra loop connections | ~30% | Dead-end regions get a second opening first; loops between living/bedroom space may be windows |
| Connectivity | Verified in all builds | On failure, regenerate with the advanced rng stream (seed-advance fallback), up to 100 attempts |
| Floor topology | Torus on every generated floor (Issue #44) | Left/right and top/bottom edges connect. Seam crossings are paired openings with the same tile on both ring cells (door<->door, window<->window, open interior for same-region pairs) — never a door facing a wall or VOID. Interior openings are preferred, so no region depends on the seam, and at least one crossing per axis is guaranteed. Movement wraps in Classic and Modern; rendering tiles the floor around the player so the view continues across the seam; the minimap draws the ring cells and wraps the marker. Since Issue #55 the top floor wraps too — no floor is exempt |
| Goal (Issue #55) | The garagara room | No room is unique or special, Nobita's included. The player spawns in a bedroom on the top floor (chosen uniformly from that floor's bedrooms; spawn = the room's centre), where the garagara draw happens; when play begins the garagara is gone from there and stands in a secret goal room instead. The goal room is chosen uniformly at random from the world rng (seed-reproducible, no position bias) among all bedroom-role rooms other than the start room, on any floor. Fallback for tiny worlds with no other bedroom: a non-bedroom room other than the start room, then the start room itself. Reaching the garagara clears the game (clear screen: elapsed time, biscuits eaten as score, the "no biscuit = Nobisuke" payoff); returning to the start room does nothing, and there is no biscuit-count gate. The garagara is a sprite, and sprites are not drawn on the minimap, so the minimap gives no clue to its location |
| Floor materials | Tatami / Wood / Water / Stone / Carpet | Derived from room roles; carried per floor alongside the map. Carpet (the green carpet of Nobita's room, Issue #58) replaces tatami in Nobita-set bedrooms |
| Fake Nobita's rooms (Issue #58) | Decoys with the full furniture set | A bedroom carrying the full Nobita set — desk + closet (SPRITE_CLOSET) + green carpet — is not necessarily the start or goal room: leftover bedrooms outside the blocks are flagged as fakes on a 10% cluster roll (one chain of 2–3 adjacent bedrooms) or an 8-per-mille per-room solo roll, both on mixed geometry hashes (measured at 31x25: a fake on 42% of floors, a consecutive fake cluster on 10.5%). The start room and the goal room are forced to the identical set (carpet repainted, set pieces guaranteed — a biscuit is evicted if a piece would not fit), so furniture never distinguishes real from fake; only the garagara does, and fakes never hold one. Tests pin the identical furniture signature of start, goal and fake rooms |

## Tile Types

| Value | Constant | Solid | Description |
|---|---|---|---|
| 0 | TILE_EMPTY | No | Walkable floor (termray-reserved) |
| 1 | TILE_WALL | Yes | Solid wall (termray-reserved) |
| 2 | TILE_VOID | Yes* | Non-existent cell (not wall, not floor). Rays return `Some(RayHit{tile: TILE_VOID})` — no wall, floor, or ceiling drawn (column stays black). termray-reserved |
| 3 | — | — | Retired in Issue #55 (was TILE_GOAL, the exit marker; the garagara is a sprite now, not a tile) |
| 4 | TILE_WINDOW | Yes | Glass pane with wooden frame. Upper/lower 15% are wall texture. No longer placed decoratively on interior walls (#38); pass-through windows use TILE_WINDOW_PASS |
| 5 | TILE_STAIRS_UP | No | One cell of an up-staircase run (footprint shared with the floor above, #30) |
| 6 | TILE_STAIRS_DOWN | No | One cell of a down-staircase run (footprint shared with the floor below, #30) |
| 7 | TILE_DOOR_FUSUMA | Yes** | Fusuma (sliding paper door). White washi + metal pull |
| 8 | TILE_DOOR_KITCHEN | Yes** | Kitchen door. Wood grain + doorknob |
| 9 | TILE_DOOR_TOILET | Yes** | Toilet door. Dark wood + frosted glass window |
| 10 | TILE_DOOR_GENKAN | Yes** | Entrance door. Heavy dark wood + panel grooves |
| 11 | TILE_SHOJI | Yes | Shoji screen. Wooden lattice + white washi paper. Upper 20% and lower 30% are wall texture |
| 12 | TILE_WINDOW_PASS | No | Open shared-wall window with cyan frame; visible from both rooms and directly walkable |

\* VOID is solid for movement (impassable). Raycasting returns a special hit that suppresses all rendering for that column.

\*\* Doors are solid when closed. Auto-open when player is adjacent, auto-close when player moves away (manhattan distance >= 3).

## Sprite Types

| Value | Constant | Art | Height Scale | Placement |
|---|---|---|---|---|
| 1 | SPRITE_BISCUIT | Round cookie (8x7 AA) | 0.25 | Floor level |
| 2 | SPRITE_GARAGARA | Box machine with drum window (10x8 AA) | 0.55 | Floor level; exactly one per world, in the secret goal room (Issue #55). Stepping onto it clears the game. (Art replaced in Issue #59: until then it was the abolished GOAL marker's sphere at biscuit size) |
| 3 | — | Removed in #30 (stair arrow sprites; staircases are real geometry now) | — | — |
| 4 | — | Removed in #30 | — | — |
| 5 | SPRITE_DESK | Desk (8x7 AA) | 0.45 | Living rooms and bedrooms (role furniture, #38) |
| 6 | SPRITE_TANSU | Chest of drawers (8x7 AA) | 0.8 | Bedrooms (role furniture, #38) |
| 7 | SPRITE_TV | Television (8x7 AA) | 0.5 | Living room (role furniture, #38) |
| 8 | SPRITE_FRIDGE | Refrigerator (8x7 AA) | 0.85 | Kitchen (role furniture, #38) |
| 9 | SPRITE_CLOSET | Closet / oshiire: fusuma pair with centre stile (8x7 AA) | 0.85 | Nobita-set bedrooms: start room, goal room and fakes (Issue #58) |

## Wall Texture Features

| Feature | Position | Effect |
|---|---|---|
| Panel grooves | wall_x < 0.04 or > 0.96 | Brightness x 0.55 |
| Groove transition | wall_x < 0.08 or > 0.92 | Brightness x 0.75 |
| Nageshi (長押) | wall_y ≈ 0.35 | Horizontal dark rail |
| Baseboard (幅木) | wall_y > 0.88 | Dark band at bottom |
| Wood grain | Varies by tile hash | Sinusoidal vertical stripes |
| Plank lines | wall_y thirds | Faint horizontal divisions |
| Hue variation | Per tile hash | ±4.5 color shift |

## Reproducible Start

- `NOBISCUIT_SEED`: u64 seed for the random stream. Unset/invalid selects a random seed. The same seed/spins reproduce the first world each launch; placeholder generation uses a separate stream.
- Initial spawn: the centre of the start room — a bedroom on the top floor (Issue #55) — with the current floor set to the top floor. Both lottery and direct entry use the same selection.
- `NOBISCUIT_SPINS`: positive u32; skip the initial lottery at this spin count. Unset/invalid/zero retains the lottery.
- Every spin tier produces ordinary generated house floors; 1–2 spins give a single-floor house.
- Retry keeps the random stream and returns to the lottery.
