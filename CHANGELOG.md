# Changelog

All notable changes to nobiscuit are documented in this file. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed
- Start / garagara / goal presentation audit (Issue #59). Two
  display defects fixed: the garagara screen's combined prompt
  ("Press any key to spin / Enter to start", 38 characters at 4 px
  each = 152 px) ran off the right edge of the framebuffer even at
  120 columns and lost its ending — the prompts are now "Any key
  to spin" before the first spin and "Enter to start" after, each
  within the documented 80-column minimum; and the garagara
  sprite, which had kept the abolished GOAL marker's ball art —
  the biscuit's exact silhouette at the biscuit's height, differing
  only in colour, so the goal read as a green biscuit — is now a
  box-bodied machine with a drum window, at machine height (the
  green identity colour is unchanged). Also removed stale text
  that still described the abolished goal premise (a test comment
  calling the top floor "the goal template"; CLAUDE.md's goal
  template / GOAL tile mentions). The rest of the audited area
  (spawn, proximity trigger, clear screen, retry flow) was checked
  and needed no changes.

### Changed
- Consecutive runs are no longer a kitchen-only trick (#58, owner
  ruling 2026-12-29): toilets, baths and living rooms line up too.
  Each role rolls its own layout-hash gate (toilets 8%, baths 8%,
  living rooms 6%) and converts one chain of 2–3 leftover bedrooms,
  as additions outside the #47 blocks, so the block guarantees
  (water set, living continuation, bedroom + closet) survive and
  the start/genkan roles are never converted; measured at 31x25
  over seeds 0..200, runs appear on 8.5% (toilet), 5% (bath) and
  5.5% (living) of floors, spread over the whole floor. Corridors
  run too: on an 8% geometry-hash roll the main corridor spans its
  whole band — a corridor counts as long at 20+ interior cells, and
  the full-band event only fires where the full span reaches that
  metric (realised on 5.5% of layout-path and 11.2% of planned
  floors at 31x25). And Nobita's room has fakes: bedrooms other
  than the start and goal rooms may carry the full Nobita
  furniture set — a new closet (oshiire) sprite, a desk and the new
  green-carpet floor material — singly (8 per mille per room) or
  in a consecutive cluster (10% roll); the start and goal rooms are
  forced to the identical set, so the ONLY distinction of the real
  goal room remains the garagara, and fakes never hold one (a
  furniture-signature test pins start = goal = fake). The new
  passes (role runs, nobita clusters, the corridor roll) select
  chains by a mixed (splitmix64) geometry hash — the raw hash
  minimum leaned measurably against one ninth of the floor —
  while the #54 kitchen pass keeps the raw key, so its pinned
  seeds stay bit-identical.
  Adapted oracles, each with its reason: the living room is no
  longer unique (role counts assert >= 1); out-of-block baths and
  toilets are legitimate only as members of a same-role run (the
  water-block oracle, extending the #54 kitchen exemption); the
  wall-to-wall corridor ban now exempts a full-band span that
  reaches the long-corridor metric; the window-run rate band is
  re-measured at 26/1000 (role runs convert bedrooms to
  window-ineligible water roles, so marginal runs fall short);
  the seed-42 biscuit total at spins=16 shifts by +1 (a role-run
  conversion changes an opening on one of its twelve floors).
- Kitchens are no longer unique per floor (#54): beyond the water
  sets, leftover rooms may become extra kitchens — solo extras at
  6 per mille per room, and on a 10% layout-hash roll one consecutive run of
  two or three adjacent kitchens — rolled on geometry hashes, so
  the placement is reproducible and position-independent and no rng
  is consumed. Ordinary single-kitchen floors stay the majority at
  the standard size (measured 72.5% of seeds 0..200 at 31x25;
  multiple kitchens 27.5%, consecutive runs 15%). A kitchen next to
  a kitchen takes the kitchen door by the role-pair rule, symmetric
  from both sides. The water-block oracle now exempts kitchens from
  its "every water room is in a block" clause (baths and toilets
  are still always blocked); seed-42 biscuit totals shift by +1
  (spins=11) / -1 (spins=16) because kitchens never open through a
  window.
- The goal is the garagara, not an exit (Issue #55, following the
  original manga): there are no unique or special rooms — Nobita's
  room included. The fixed top-floor "goal floor" template and the
  GOAL tile are abolished; every floor is an ordinary generated
  floor and wraps as a torus (the goal floor's #44 exemption is
  gone), and every stair boundary is treated alike (the #45
  "goal boundary always single" exception is gone). The player now
  spawns in a bedroom on the top floor, where the garagara lottery
  happens; when play begins the garagara vanishes from the start
  room and stands in a secret goal room — a bedroom other than the
  start room, chosen uniformly from the world rng (seed
  reproducible, no position bias; fallback: a non-bedroom room,
  then the start room itself). Reaching it clears the game — the
  clear screen still shows elapsed time, biscuits eaten as score,
  and the "no biscuit = Nobisuke" payoff — while returning to the
  start room does nothing and no biscuit count gates the clear.
  Biscuits remain hunger + score only. The minimap shows no goal
  or home marker: sprites were never drawn on it, and the GOAL
  tile's gold marker is gone with the tile.
- Textures reproduced from the anime Nobi house interiors (#10):
  the procedural textures were refined per surface instead of
  switching to image files — at this renderer's half-block
  resolution, pattern scale in code reproduces the materials more
  cleanly than sampled images. Walls gain a fine sunakabe (sand
  plaster) speckle; tatami keeps its dark-green heri cloth on the
  two long edges only (the short edges are plain seams) over an
  igusa weave, instead of a four-sided tile grid; corridor boards
  are four wide boards per cell, continuous across cell borders,
  with grain streaks and one staggered cross joint per board; the
  genkan sanwado is large two-cell mortar slabs with speckle and
  stone flecks; wet-area floors are two smaller tiles per cell; the
  ceiling is a pale board ceiling (half-cell boards, faint seams).
  Board seam lines run continuously across cell borders (board
  tone, grain phase and cross joints are per-cell).
  Fusuma gain a full dark-wood frame and a dark-bronze hikite pull
  near the meeting stile (the centred gold plaque is gone); the
  kitchen door gains two moulded panels and a round knob; the
  toilet door's frosted window gains a frame and centre mullion
  over a moulded panel and knob; the genkan door is four planks
  with an iron pull handle; shoji gain a koshi-ita wooden board at
  the bottom; window glass grades from pale sky to a hint of
  garden green.

### Added
- Comic display mode (#46): `T` toggles between colour and a
  black & white screentone rendering. The finished framebuffer is
  post-processed — luminance is quantised into 6 brightness bands,
  each drawn at a fixed ink density with a 4x4 Bayer halftone, so
  the 3D view, minimap and HUD all become manga tones at once.
  In the 3D view, walls, floors and doors stay distinguishable by
  tone band, and colour-coded UI remains readable: the hunger bar
  by length and
  band, and the minimap via a comic-mode grayscale palette whose
  wall/floor gap still separates after the blend, with the other
  tile kinds brightness-ordered and the markers at the extremes.
- Room blocks (#47): role sets are placed as spatial blocks —
  composed parts of the house — instead of being scattered room by
  room. The water set (toilet / bath / kitchen) goes to one
  connected triple of neighbouring rooms (smallest total area;
  extra sets on large floors repeat the pattern, and a set that
  finds no triple left falls back to the old scattered assignment
  without forming a block). The living room takes its largest
  adjacent free room as a continuation room (washitsu), and a
  bedroom plus its smallest adjacent free room form a bedroom
  block (the small room reads as the closet). Inside a block,
  rooms connect room to room by doors only: every intra-block
  pair sharing an interior wall is force-opened as a door after
  the spanning tree, and block pairs are excluded from all window
  selections. Corridors stay outside the blocks. Selection is by
  area with a geometry-hash tie-break and consumes no rng;
  placement is position-independent — measured on 24 seeds at
  121x91, every ninth of the floor held 8–15% of water-block
  anchors. Floors form zero to a few blocks; the goal floor
  template is unchanged. Side effects on earlier pins, re-measured
  and recorded in the tests (the shifts come from the changed
  selected-opening set in connect_regions, not from rng use in
  role assignment): the Issue #45 window-run pinned
  encounter moved from seed 46 to seed 63 (same wall line, 16; the
  door-zone pin at seed 1 is unchanged), window runs are now built
  from contiguous chains of pairs along a line so the run's own
  placed windows are structurally at most 9 cells apart (the run
  rate
  settles slightly lower: about 2.5% of planned floors at 31x25,
  from 3.5%), and the Issue #42 seed-42 biscuit totals shift by
  +1 / +1 / −2 / +4 on the spins=5 / 8 / 11 / 16 tiers.
- Anomaly floors (#45): the house occasionally breaks its own
  uniformity, in three ways. A non-goal floor boundary rolls 4% to
  carry a cluster of 2–4 staircases instead of one — same slot band
  and direction, a real room in every gap, each shaft an ordinary
  #30 staircase with an identical footprint on both floors (measured
  on 3.9% of eligible boundaries at 31x25; the goal boundary always
  stays single). Each floor independently rolls 5% for a door zone —
  a region plus its wall neighbours whose shared openings are all
  doors, placed nearest-first so doors land beside doors in runs
  (measured on 3.5% of floors) — and 5% for a window run, one
  straight interior wall line whose window-eligible pairs all open
  as pass-through windows (measured on 4.2% of floors). About 14% of
  floors show some anomaly. Placement is uniform-random — anchor
  region, wall line and shaft slack are never derived from position —
  so an anomaly never tells the player where in the house they are;
  tests pin the rates and the spread across floor thirds. All
  invariants hold on anomaly floors (type consistency, no
  window-only-entrance room, pillar rules, torus/seam rules).
  Pinned encounters at 31x25, 3 floors: seed 3 has two staircases on
  boundary 0, seed 1 a door zone on floor 0, seed 46 a window run on
  floor 0. Two latent guarantee flaws surfaced while pinning these:
  the room-to-room door guarantee could be satisfied by a seam-only
  pair (no interior door in the flat projection) or by a door the
  pillar repair later removed — guarantees now prefer interior-wall
  pairs and the repair never removes a floor's last interior
  room-to-room door. Review hardened three more points: the cluster
  slack is spread as a uniform random composition over all gaps
  (sequential draws from the remainder favoured the west gaps —
  measured gap means are now equal), anomaly edges count toward the
  dead-end rescue's degree table, and a never-reached
  demote-a-window rescue in the door guarantee was removed in
  favour of a sweep test that pins the interior-door outcome
  (mutation-verified: 15x13 seeds 171/380/500/584/1209/1250/1471
  fail without the interior-pair preference). Seed-42 biscuit totals shift again with the new
  rng draws (189 -> 187, 1,688 -> 1,716, 4,029 -> 4,039); the
  density taper is unchanged.

### Added
- Torus floors (#44): generated floors no longer have a perimeter.
  The left/right and top/bottom edges connect — walk off one edge and
  you arrive at the opposite edge — so the house has no identifiable
  outside and no dead border to navigate by. Generation treats the
  two border ring lines as torus-adjacent: region pairs that touch
  across the seam get paired openings written on both ring cells with
  the same tile (door<->door, window<->window, or open interior when
  both sides are the same region), interior openings are always
  preferred so no region depends on the seam for connectivity, and at
  least one crossing per axis is guaranteed. Movement wraps in both
  Classic steps (`World::resolve_move`) and Modern free movement;
  rendering draws the floor tiled (a `TorusView` centred on the
  player), so walls, floor patterns, sprites and window light
  continue across the seam, and the minimap draws the ring cells and
  folds the player marker back to the opposite edge. The goal floor
  is exempt: its fixed template sits in VOID and keeps hard edges.
  Connectivity is now verified with a wrap-aware flood fill. Seed-42
  biscuit totals shift slightly on the largest tiers (622 -> 623,
  1,687 -> 1,688, 4,027 -> 4,029): seam openings add a few empty
  cells there, and the rng stream itself shifts (the decoration
  scans now cover the ring lines and draw from it), which also moves
  item/furniture placement and later floors' layouts. The smaller
  tiers' totals are unchanged (74 / 189); their maps are not
  bit-identical either — only the totals coincide.

### Added
- Comic (monochrome manga) render mode (#46): press `T` during play to
  toggle between **Color** (default) and **Comic** (pure black-and-white
  with six luminance-banded screentones — solid ink, sparse dots, diagonal
  hatching, 50% halftone, light dots, and solid paper) applied as a final
  framebuffer post-processing pass (`comic.rs`) without altering textures
  or maze generation. The active render mode is shown in the HUD, and
  color-dependent UI cues remain legible by shape and contrast in comic
  mode (a `!` warning glyph beside the hunger bar at low hunger, wider
  active floor marker, high-contrast player marker on the minimap, and
  un-dithered bitmap text).
- Player control modes (#12, PR #37 by @xingmangzxy, rebased onto the
  #38/#30/#33 world): press `C` during play to toggle between **Classic**
  (grid steps, 90-degree turns — the default) and **Modern** (continuous
  movement along the camera angle, smooth free-angle turning, circle
  collision with wall sliding). Switching back to Classic snaps the
  player to the current tile centre and nearest cardinal direction.
  Modern movement is resolved by the world (`World::free_move_axis`):
  an axis move blocked by a wall is retried through `resolve_move`, so
  modern mode climbs and descends the real staircases (#30) under
  exactly the classic rule — no teleport and no bypass around closed
  doors or walls — and the eye height follows the staircase slope the
  same way. Mode is toggled in-game only; it is not persisted.

### Changed
- Biscuit density tapers with world size (#42): the per-floor count is
  now 4.5 × √(empty tiles), capped at the old flat density of 1/3 of
  empty tiles and floored at 5, instead of a flat 1/3 everywhere.
  Seed-42 world totals drop from 85 / 274 / 1,531 / 6,637 / 23,734 to
  74 / 189 / 622 / 1,687 / 4,027 across the 25x19x2F – 121x91x12F
  tiers, so clearing the largest world is no longer a ~5-hour walk.
  To compensate, each biscuit restores 0.30 hunger instead of 0.15
  (drain unchanged at 0.02/s): exploration stays sustainable at the
  sparser densities while long backtracks through eaten areas still
  pressure the player. The pickup minimap reveal is also throttled:
  only every 5th biscuit flashes the full map, for 0.75 s instead of
  2 s on every pickup, so the revealed share of walking time falls
  from ~100% to an expected ~20% at the densest normal-floor density
  (the paid M-key minimap is unchanged).
- Corridors now form a network instead of a single straight strip (#33):
  a floor can reserve a second corridor segment in a band beside the main
  corridor, overlapping its x-range, and the two segments join DIRECTLY
  through their shared wall — the wall is removed over up to two cells as
  an open passage, with no door and no window, so the type-consistency
  rule (door<->door, window<->window, stairs<->stairs) is untouched.
  Corridors bend and branch instead of only meeting through rooms.
  Junctions occur on at least 90% of floors on the tooling generation
  path and at least 75% of planned floors at 31x25 and up (structurally
  counted in tests, not by screenshot). Staircase bands stay out of the
  corridor network except for their entry openings.
- Stairs are real staircases, not touch-to-teleport tiles (#30): each floor
  boundary gets one stairwell — a straight run of landing + steps + landing,
  two rows wide — reserved at the identical (x, y, direction) on both floors.
  The world plan (band layout + stairwells) is decided before any floor is
  generated, and the stairwell sits outside the room connection graph: stairs
  connect only to stairs, entered through a single opening on the entry side.
  A new `NobiscuitHeightMap` (termray `HeightMap`) raises floor and ceiling
  linearly across the run, the player's eye height follows the slope during
  the grid-slide animation, and floor switching is position-driven in
  `World::resolve_move` — walking off the top step onto the next floor (or
  turning around and walking back down) just works. The teleport landing,
  first-match stair search and empty-cell fallback landing are deleted, as
  are the stair arrow sprites. The goal floor is now generated procedurally
  around its shared stairwell instead of using a fixed template, and
  single-floor worlds start on the stairwell's top landing.
- Door open state is now keyed per floor ((floor, x, y)); the old (x, y)-only
  key let a door's state leak onto the same coordinates of another floor.
- House plans returned to the Nobi house room composition (#38): room interiors
  are now 3-5 x 3-4 cells (2-high beside the corridor) (was up to 9x9), laid out as bands of rooms with a
  width-2 corridor that spans only part of the floor (was a width-3 wall-to-wall
  hallway). Per the owner's 2026-12-28 ruling, the scale is deliberately larger
  than Issue #4's original 2x2-4x3 dimensions — likeness to the Nobi house takes
  priority — with rooms structured by tatami modules, role floors and furniture
  so the larger scale does not read as empty halls. Rooms carry roles (genkan /
  living / kitchen / bath / toilet / bedroom) assigned per floor; door types and
  floor materials (tatami, boards, wet-area tile, genkan stone) are decided by
  the roles on both sides of an opening instead of by room area.
- Openings are type-consistent: spanning-tree connections are always doors, and
  pass-through windows appear only as extra loops between living/bedroom space,
  so no room's only entrance is a window. The "first room-to-room link is always
  a window" rule is removed. Dead-end rooms get a second opening first in loop
  selection (~30% of remaining pairs).
- Interior palette follows the 2005 anime approximations: cream walls (#F2EAD8),
  dark-wood members (#6B4A2F), and a warm off-white ceiling (#EFE9DC) instead of
  sky blue. Wall grooves and per-tile variation are weakened (a strong pillar
  line only every third tile) so flat walls no longer read as pillar rows.
- Decorative shoji are placed as one continuous run along a wall instead of
  per-cell rolls; decorative glass windows are no longer placed on interior
  walls. Rooms are dressed by role with furniture sprites (TV and desk in the
  living room, desk or tansu in bedrooms, fridge in the kitchen).
- Connectivity is verified in release builds too; a failed floor regenerates
  with the advanced seed stream instead of relying on debug assertions.

### Changed (earlier in this cycle)
- Rebuilt ordinary floors as one non-overlapping BSP house plan with bounded rooms,
  a long hallway lined with doors on both sides, and at most one opening per shared
  region pair. Removed duplicate wall openings and regeneration/wall-off repairs (#35).

### Added
- Walk-through windows with visible depth-composited frames, direct room-to-room
  routes, and a distinct minimap color; decorative windows remain solid (#34, #35).
- `NOBISCUIT_SEED` and `NOBISCUIT_SPINS` for reproducible exploration (#35).

## [0.3.0] - 2026-07-16

### Changed
- Maze generation rewritten from mask-based per-island DFS to BSP space partition
  (家の間取り化, #31). Each island's bounding box is recursively split (even-coordinate
  split lines) into rectangular rooms; adjacent rooms are joined by fusuma doors via a
  spanning tree plus ~15% loop doors, and up to two straight width-3 corridors are carved
  per island. Removed `generate_corridors`, `carve_island`, and `place_rooms`; added
  `bsp_layout`/`bsp_split`, `connect_rooms`, `verify_connectivity`, and `generate_goal_floor`.
- The top floor now uses a fixed template (descend-stairs → vertical corridor → fusuma →
  Nobita's room with the GOAL centered) instead of a generated maze.
- `generate_floor` verifies reachability with a flood fill and regenerates (up to 10 tries)
  when a walkable cell is unreachable, walling off any stragglers as a last resort. The spawn
  corner `(1,1)` is always made walkable and wired into the layout.

## [0.2.1] - 2026-04-19

### Changed
- `termray` dependency bumped from 0.1 to 0.3 (#28).
- `render_walls`, `render_floor_ceiling`, `project_sprites` call sites updated
  to pass `&FlatHeightMap` + `&Camera` (and `screen_height` for sprites).
  Visual output is unchanged since nobiscuit remains a tile-flat world.
- `rust-version` bumped to 1.85.0 and workspace edition to 2024 to align with
  termray 0.3.

### Notes
- `NobiscuitMap` stays a pure `TileMap` implementation. Corner-interpolated
  heights and `Camera.pitch` are available via termray 0.3 if we ever want
  to introduce uneven floors (tatami undulation, sunken genkan), but they
  are not used in this release.

## [0.2.0] - 2026-04-18

### Changed
- Migrated the raycasting core to the external
  [`termray`](https://github.com/kako-jun/termray) crate (#27), extracting
  the generic engine layer out of the former `nobiscuit-engine`. nobiscuit
  now keeps only game-specific code (maze generation, Japanese-house
  textures, HUD, minimap, player state).
- Tile IDs renumbered: termray reserves `0=EMPTY` / `1=WALL` / `2=VOID`, so
  nobiscuit's props moved into the `3..=11` range.

## [0.1.x]

- Early iterations of the TUI raycasting maze game. See git history for
  detail.
