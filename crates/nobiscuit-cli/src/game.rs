use termray::{Sprite, TileMap};

use crate::heights::NobiscuitHeightMap;
use crate::maze::{RoomRole, ShaftOnFloor, StairEnd, WorldPlan};
use crate::nobiscuit_map::NobiscuitMap;
use crate::player::Player;
use crate::tiles::{
    FloorKind, TILE_DOOR_FUSUMA, TILE_DOOR_GENKAN, TILE_DOOR_KITCHEN, TILE_DOOR_TOILET, TILE_EMPTY,
};
use rand::Rng;
use rand::seq::SliceRandom;
use std::collections::HashMap;
use std::collections::HashSet;
use std::rc::Rc;

use crate::maze;

#[derive(Debug)]
pub enum GamePhase {
    GaragaraStart { spins: u32, shake_timer: f64 },
    Playing,
}

pub struct MazeParams {
    pub width: usize,
    pub height: usize,
    pub num_floors: usize,
}

pub fn maze_params_from_spins(spins: u32) -> MazeParams {
    match spins {
        // 0 spins should not happen (confirm at 0 increments instead),
        // but handled defensively as the smallest maze
        0..=2 => MazeParams {
            width: 15,
            height: 13,
            num_floors: 1,
        },
        3..=4 => MazeParams {
            width: 25,
            height: 19,
            num_floors: 2,
        },
        5..=7 => MazeParams {
            width: 31,
            height: 25,
            num_floors: 3,
        },
        8..=10 => MazeParams {
            width: 51,
            height: 41,
            num_floors: 5,
        },
        11..=15 => MazeParams {
            width: 81,
            height: 61,
            num_floors: 8,
        },
        _ => MazeParams {
            width: 121,
            height: 91,
            num_floors: 12,
        },
    }
}

const MINIMAP_M_KEY_DURATION: f64 = 3.0;
/// Biscuit reveal flash duration (Issue #42, was 2.0 s on every pickup).
pub const MINIMAP_BISCUIT_DURATION: f64 = 0.75;
/// Only every BISCUIT_REVEAL_EVERY-th biscuit triggers the reveal flash
/// (Issue #42). On normal floors biscuits are at most 1 per 3 empty
/// cells (the MIN_BISCUITS_PER_FLOOR minimum can exceed that cap on
/// very small floors) and classic movement covers 4 tiles/s, so at the
/// cap density a pickup occurs on average once per ~0.75 s of walking
/// and the expected revealed share of walking time is about
/// (0.75 / 5) / 0.75 = 20%, and far less on larger, sparser floors.
/// That 20% is an expectation under even spacing, not a hard bound:
/// placement is shuffled, so clustered pickups can flash back-to-back.
pub const BISCUIT_REVEAL_EVERY: u32 = 5;
/// Hunger restored per biscuit (Issue #42: raised from 0.15 to offset
/// the sparser biscuit density on large floors; the 0.02/s drain is
/// unchanged, so long backtracks through eaten areas still pressure
/// the player).
pub const BISCUIT_HUNGER_RESTORE: f64 = 0.30;
/// Biscuits per floor = BISCUIT_COUNT_FACTOR * sqrt(empty cells),
/// capped at the old flat density of 1/3 of empty cells (Issue #42).
/// The square root makes the world total taper as worlds grow: seed 42
/// totals go from 85 / 274 / 1,531 / 6,637 / 23,734 (flat 1/3) to
/// 74 / 187 / 623 / 1,716 / 4,039 across the spins tiers, while small
/// floors keep nearly their old liveliness.
pub const BISCUIT_COUNT_FACTOR: f64 = 4.5;
/// A floor always holds at least this many biscuits (Issue #42).
pub const MIN_BISCUITS_PER_FLOOR: usize = 5;
const MINIMAP_HUNGER_COST: f64 = 0.03;
pub const FADE_DURATION: f64 = 3.0;

pub const SPRITE_BISCUIT: u8 = 1;
/// The garagara lottery machine (Issue #55): it stands in the start
/// room only for the opening draw, then "moves" to a secret goal room
/// chosen at world generation. Reaching it clears the game. It is a
/// sprite, never a tile, and sprites are not drawn on the minimap —
/// its location stays unknown to the player.
pub const SPRITE_GARAGARA: u8 = 2;
pub const SPRITE_DESK: u8 = 5;
pub const SPRITE_TANSU: u8 = 6;
pub const SPRITE_TV: u8 = 7;
pub const SPRITE_FRIDGE: u8 = 8;
/// The closet (oshiire) of the Nobita furniture set (Issue #58):
/// desk + closet + green carpet dress a bedroom as "Nobita's room".
/// The start room, the secret goal room and the fake Nobita rooms
/// all carry the identical set, so furniture never identifies the
/// real goal room — only the garagara does.
pub const SPRITE_CLOSET: u8 = 9;

/// A floor in the world: its map, its sprites, the per-cell floor
/// materials implied by the room roles (Issue #38), the rooms the
/// generator laid out (kept so the start/goal room choice of
/// Issue #55 stays inspectable), and the staircases touching it
/// (Issue #30).
pub struct Floor {
    pub map: NobiscuitMap,
    pub sprites: Vec<Sprite>,
    pub floor_kinds: Rc<Vec<FloorKind>>,
    pub shafts: Vec<ShaftOnFloor>,
    /// Kept for tests and tooling (the start/goal room oracles of
    /// Issue #55 read the roles back); the game loop itself only
    /// needs the map and sprites.
    #[allow(dead_code)]
    pub rooms: Vec<maze::Room>,
    /// True when this floor wraps around on both axes (Issue #44).
    /// Every generated floor wraps (Issue #55: the goal floor's
    /// exemption is gone with the template); only synthetic floors
    /// built by tests opt out.
    pub torus: bool,
}

/// Multiple floors connected by stairs
pub struct World {
    pub floors: Vec<Floor>,
    pub current_floor: usize,
    /// The spawn cell (x, y) on the top floor: the centre of the
    /// start room (Issue #55).
    pub spawn: (usize, usize),
}

impl World {
    /// Generate a world with multiple floors. The stair plan is decided
    /// first (Issue #30), so every pair of adjacent floors shares the same
    /// staircase footprint at the same (x, y).
    pub fn new(num_floors: usize, maze_w: usize, maze_h: usize, rng: &mut impl Rng) -> Self {
        // Floor generation verifies connectivity per floor and gives up
        // (panics) if one plan cannot produce a connected floor in 100
        // attempts. That is a plan-level failure, so catch it and retry
        // with a fresh plan drawn from the advanced stream — a new plan
        // changes band rows and shaft positions, which per-attempt layout
        // redraws cannot — before giving up entirely.
        // Caught panics would still be printed by the default panic
        // hook, so silence it for the retry loop and restore it after;
        // the final panic below (all plans exhausted) uses the restored
        // hook and reports normally. World::new runs on the main thread
        // during startup, so swapping the global hook here is safe.
        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let mut last_panic = String::new();
        let mut built_world = None;
        for _plan_attempt in 0..8 {
            let plan = WorldPlan::new(maze_w, maze_h, num_floors, rng);
            let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // Generate every floor's layout first: the start room
                // (a bedroom on the top floor) and the secret goal
                // room (Issue #55) are chosen from the whole world's
                // rooms, so item placement waits until all floors
                // exist.
                let mut layouts = Vec::new();
                for i in 0..num_floors {
                    let (map, rooms, floor_kinds, shafts) =
                        maze::generate_floor_full(maze_w, maze_h, i, num_floors, &plan, rng);
                    layouts.push((map, rooms, floor_kinds, shafts));
                }
                let start_floor = num_floors - 1;
                let start_idx = choose_start_room(&layouts[start_floor].1, rng);
                let start_room = layouts[start_floor].1.get(start_idx).copied();
                let spawn = start_room
                    .map(|r| (r.x + r.w / 2, r.y + r.h / 2))
                    .unwrap_or((1, 1));
                let rooms_view: Vec<&[maze::Room]> =
                    layouts.iter().map(|l| l.1.as_slice()).collect();
                let goal = choose_goal_room(&rooms_view, (start_floor, start_idx), rng);
                let mut floors = Vec::new();
                for (i, (map, rooms, floor_kinds, shafts)) in layouts.into_iter().enumerate() {
                    let spawn_here = if i == start_floor { Some(spawn) } else { None };
                    let mut sprites = place_floor_items(&map, spawn_here, rng);
                    if goal.0 == i {
                        if let Some(goal_room) = rooms.get(goal.1) {
                            place_garagara(&map, goal_room, spawn_here, &mut sprites);
                        }
                    }
                    // The start room and the goal room carry the
                    // Nobita furniture set for real (Issue #58): the
                    // generator flags decoy bedrooms, and these two
                    // are forced to the identical set — green carpet
                    // included — so the set never identifies them.
                    // Only bedrooms are forced: the tiny-world
                    // fallbacks can put the goal in another role,
                    // which keeps its own dressing.
                    let mut floor_kinds = floor_kinds;
                    let mut forced: Vec<usize> = Vec::new();
                    if i == start_floor {
                        forced.push(start_idx);
                    }
                    if goal.0 == i && !forced.contains(&goal.1) {
                        forced.push(goal.1);
                    }
                    forced
                        .retain(|&idx| rooms.get(idx).is_some_and(|r| r.role == RoomRole::Bedroom));
                    for &idx in &forced {
                        let room = &rooms[idx];
                        for y in room.y..room.y + room.h {
                            for x in room.x..room.x + room.w {
                                floor_kinds[y * map.width() + x] = FloorKind::Carpet;
                            }
                        }
                    }
                    place_furniture(&map, &rooms, &mut sprites, spawn_here, &forced, rng);
                    floors.push(Floor {
                        map,
                        sprites,
                        floor_kinds: Rc::new(floor_kinds),
                        shafts,
                        rooms,
                        // Every generated floor wraps (Issue #55:
                        // the goal floor's #44 exemption is gone).
                        torus: true,
                    });
                }
                (floors, spawn)
            }));
            match built {
                Ok((floors, spawn)) => {
                    // The clear condition is reaching the garagara
                    // sprite; place_garagara's two tiers make a miss
                    // structurally impossible, and this pins it in
                    // debug/test builds (Issue #55).
                    debug_assert_eq!(
                        floors
                            .iter()
                            .flat_map(|f| &f.sprites)
                            .filter(|s| s.sprite_type == SPRITE_GARAGARA)
                            .count(),
                        1,
                        "world must contain exactly one garagara"
                    );
                    built_world = Some(World {
                        floors,
                        current_floor: num_floors - 1,
                        spawn,
                    });
                    break;
                }
                Err(payload) => {
                    last_panic = payload
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_else(|| "unknown generation failure".to_string());
                }
            }
        }
        std::panic::set_hook(prev_hook);
        match built_world {
            Some(world) => world,
            None => {
                panic!(
                    "could not generate a connected {num_floors}-floor world in 8 plans: {last_panic}"
                );
            }
        }
    }

    /// The player starts in the start room — a bedroom on the top
    /// floor, where the garagara draw happened (Issue #55) — at the
    /// centre of that room. `current_floor` is initialised to the
    /// top floor alongside it.
    pub fn start_position(&self) -> (f64, f64) {
        (self.spawn.0 as f64 + 0.5, self.spawn.1 as f64 + 0.5)
    }

    pub fn current_map(&self) -> &NobiscuitMap {
        &self.floors[self.current_floor].map
    }

    pub fn current_map_mut(&mut self) -> &mut NobiscuitMap {
        &mut self.floors[self.current_floor].map
    }

    pub fn current_floor_kinds(&self) -> Rc<Vec<FloorKind>> {
        self.floors[self.current_floor].floor_kinds.clone()
    }

    pub fn current_sprites(&self) -> &[Sprite] {
        &self.floors[self.current_floor].sprites
    }

    pub fn current_sprites_mut(&mut self) -> &mut Vec<Sprite> {
        &mut self.floors[self.current_floor].sprites
    }

    /// Height map of the given floor (its staircases as slopes).
    /// Torus floors get wrapping dimensions (Issue #44); a synthetic
    /// non-torus floor keeps the unwrapped behaviour.
    pub fn height_map(&self, floor: usize) -> NobiscuitHeightMap {
        let f = &self.floors[floor];
        let (w, h) = if f.torus {
            (f.map.width(), f.map.height())
        } else {
            (0, 0)
        };
        NobiscuitHeightMap::new(f.shafts.clone(), w, h)
    }

    /// (width, height) of the current floor when it wraps around
    /// (Issue #44) — every generated floor since Issue #55; None only
    /// on synthetic non-torus floors. The main loop hands this to
    /// the player so free movement canonicalises across the seam.
    pub fn torus_dims(&self) -> Option<(i32, i32)> {
        let f = &self.floors[self.current_floor];
        f.torus
            .then(|| (f.map.width() as i32, f.map.height() as i32))
    }

    pub fn current_height_map(&self) -> NobiscuitHeightMap {
        self.height_map(self.current_floor)
    }

    /// Resolve one grid step from (x, y) in direction (dx, dy) to
    /// (floor, x, y) — position-driven floor movement (Issue #30).
    ///
    /// A step within the current floor is used whenever the target cell is
    /// walkable there. Only when it is solid may the step cross to the
    /// adjacent floor, and only through a staircase: the current cell or
    /// the target cell must belong to that boundary's shaft footprint, and
    /// the target must be walkable on the other floor. There is no
    /// trigger, no first-match landing search and no fallback — a wall
    /// that is not a staircase exit simply blocks the step. Turning around
    /// anywhere on a staircase and walking back works through the same
    /// rule in reverse.
    ///
    /// The rule is deliberately permissive about WHICH shaft cell the
    /// crossing happens at; it is safe because of generation invariants:
    /// the rows just outside a footprint are inter-band wall rows with no
    /// openings at footprint columns, and the only same-column opening on
    /// either floor is the entry column (foot on the lower floor, top on
    /// the upper). A generator change that breaks those invariants could
    /// turn this into a leak, so keep them in mind when touching maze.rs.
    pub fn resolve_move(&self, x: i32, y: i32, dx: i32, dy: i32) -> Option<(usize, i32, i32)> {
        // On a torus floor (Issue #44) the source and target wrap modulo
        // the map size, so stepping off one edge lands on the opposite
        // edge cell. Staircase shafts never touch the seam, so the
        // crossing rule below is unaffected by wrapping.
        let wrap = self.floors[self.current_floor].torus;
        let (mw, mh) = (
            self.current_map().width() as i32,
            self.current_map().height() as i32,
        );
        let (x, y) = if wrap {
            (x.rem_euclid(mw), y.rem_euclid(mh))
        } else {
            (x, y)
        };
        let (tx, ty) = if wrap {
            ((x + dx).rem_euclid(mw), (y + dy).rem_euclid(mh))
        } else {
            (x + dx, y + dy)
        };
        if !self.current_map().is_solid(tx, ty) {
            return Some((self.current_floor, tx, ty));
        }
        for sof in &self.floors[self.current_floor].shafts {
            let neighbor = match sof.end {
                StairEnd::Lower => self.current_floor + 1,
                StairEnd::Upper => match self.current_floor.checked_sub(1) {
                    Some(n) => n,
                    None => continue,
                },
            };
            if neighbor >= self.floors.len() {
                continue;
            }
            let in_shaft = |cx: i32, cy: i32| {
                cx >= 0 && cy >= 0 && sof.shaft.contains(cx as usize, cy as usize)
            };
            if (in_shaft(x, y) || in_shaft(tx, ty)) && !self.floors[neighbor].map.is_solid(tx, ty) {
                return Some((neighbor, tx, ty));
            }
        }
        None
    }

    /// One axis of modern-mode free movement (Issue #12): try the
    /// continuous move against the current floor first. When a wall
    /// blocks it, ask `resolve_move` whether the same step crosses a
    /// staircase; if it does, switch floors and complete the move
    /// there, keeping the new floor only when the destination is
    /// standable on it. The destination is clamped so the player's
    /// centre actually enters the target cell before the floor switch
    /// takes effect — the same point at which a classic grid step
    /// changes floors — rather than switching while the centre is
    /// still up to a collision radius inside the landing tile.
    /// Modern mode therefore climbs and descends real staircases under
    /// exactly the classic rule — no teleport, no first-match landing,
    /// no bypass around closed doors or walls.
    pub fn free_move_axis(&mut self, player: &mut Player, dx: f64, dy: f64) -> bool {
        debug_assert!(
            dx == 0.0 || dy == 0.0,
            "free_move_axis moves along one axis"
        );
        // On a torus floor (Issue #44) collision sees through the seam
        // via the wrapped view; the player canonicalises its position
        // modulo the map size every frame, so the destination after a
        // crossing is an ordinary in-bounds cell.
        let wrap_view;
        let collision_map: &dyn TileMap = if self.floors[self.current_floor].torus {
            wrap_view = crate::nobiscuit_map::WrapView::new(self.current_map());
            &wrap_view
        } else {
            self.current_map()
        };
        if player.free_move_axis(dx, dy, collision_map) {
            return true;
        }
        let (gx, gy) = player.grid_pos();
        // NB: f64::signum(0.0) is 1.0, so derive the cardinal direction
        // from comparisons instead.
        let (ddx, ddy) = (
            if dx > 0.0 {
                1
            } else if dx < 0.0 {
                -1
            } else {
                0
            },
            if dy > 0.0 {
                1
            } else if dy < 0.0 {
                -1
            } else {
                0
            },
        );
        if let Some((neighbor, tx, ty)) = self.resolve_move(gx, gy, ddx, ddy) {
            if neighbor != self.current_floor {
                // Clamp the destination so the player's centre ends up
                // inside the target cell (tx, ty): the plain candidate
                // can stop up to a collision radius short of the cell
                // boundary, and the floor must not switch before the
                // centre crosses it.
                let (cur_x, cur_y) = (player.camera.x, player.camera.y);
                let (mut want_x, mut want_y) = (cur_x + dx, cur_y + dy);
                if ddx > 0 && (want_x.floor() as i32) < tx {
                    want_x = tx as f64 + 0.001;
                } else if ddx < 0 && (want_x.floor() as i32) > tx {
                    want_x = (tx + 1) as f64 - 0.001;
                }
                if ddy > 0 && (want_y.floor() as i32) < ty {
                    want_y = ty as f64 + 0.001;
                } else if ddy < 0 && (want_y.floor() as i32) > ty {
                    want_y = (ty + 1) as f64 - 0.001;
                }
                let previous = self.current_floor;
                self.current_floor = neighbor;
                if player.can_stand_at(want_x, want_y, self.current_map())
                    && player.free_move_axis(want_x - cur_x, want_y - cur_y, self.current_map())
                {
                    return true;
                }
                self.current_floor = previous;
            }
        }
        false
    }
}

/// Shortest distance between two cell coordinates along a wrapping
/// axis of length `n` (Issue #44).
fn torus_cell_delta(a: i32, b: i32, n: i32) -> u32 {
    let d = (a - b).abs();
    d.min(n - d).max(0) as u32
}

/// Choose the start room on the top floor (Issue #55): uniformly at
/// random among the floor's bedroom-role rooms — Nobita's room is an
/// ordinary bedroom, not a unique template, so any bedroom can host
/// the garagara draw. Falls back to any room when the floor has no
/// bedroom left (degenerate tiny floors), and to index 0 when the
/// floor has no rooms at all. Returns the room index.
pub fn choose_start_room(rooms: &[maze::Room], rng: &mut impl Rng) -> usize {
    let bedrooms: Vec<usize> = rooms
        .iter()
        .enumerate()
        .filter(|(_, r)| r.role == RoomRole::Bedroom)
        .map(|(i, _)| i)
        .collect();
    if !bedrooms.is_empty() {
        return bedrooms[rng.gen_range(0..bedrooms.len())];
    }
    if rooms.is_empty() {
        0
    } else {
        rng.gen_range(0..rooms.len())
    }
}

/// Choose the secret goal room (Issue #55): the room the garagara
/// "moved" to after the draw. Uniformly at random — from the world
/// rng, so a seed reproduces it — among the bedroom-role rooms of
/// every floor other than the start room. The candidate list is
/// built in floor/room order and picked by index, so the choice
/// carries no position-revealing bias: a bedroom is as likely to be
/// the goal wherever in the house it sits.
///
/// Fallback order for tiny worlds with no other bedroom (documented
/// in docs/specification.md): first any non-bedroom room other than
/// the start room, then — when the start room is the only room in
/// the world — the start room itself. Returns (floor, room index).
pub fn choose_goal_room(
    rooms_per_floor: &[&[maze::Room]],
    start: (usize, usize),
    rng: &mut impl Rng,
) -> (usize, usize) {
    let mut bedrooms: Vec<(usize, usize)> = Vec::new();
    let mut others: Vec<(usize, usize)> = Vec::new();
    for (f, rooms) in rooms_per_floor.iter().enumerate() {
        for (i, r) in rooms.iter().enumerate() {
            if (f, i) == start {
                continue;
            }
            if r.role == RoomRole::Bedroom {
                bedrooms.push((f, i));
            } else {
                others.push((f, i));
            }
        }
    }
    if !bedrooms.is_empty() {
        return bedrooms[rng.gen_range(0..bedrooms.len())];
    }
    if !others.is_empty() {
        return others[rng.gen_range(0..others.len())];
    }
    start
}

/// Place the garagara in the goal room (Issue #55), the way role
/// furniture is placed: a free corner/edge cell of the room, never on
/// top of a biscuit and never on the spawn cell (the degenerate
/// fallback can make the goal room the start room itself).
fn place_garagara(
    map: &NobiscuitMap,
    room: &maze::Room,
    avoid: Option<(usize, usize)>,
    sprites: &mut Vec<Sprite>,
) {
    let mut cells: Vec<(usize, usize)> = Vec::new();
    for y in room.y..room.y + room.h {
        for x in room.x..room.x + room.w {
            cells.push((x, y));
        }
    }
    cells.sort_by_key(|&(x, y)| {
        let corner = (x == room.x || x == room.x + room.w - 1) as usize
            + (y == room.y || y == room.y + room.h - 1) as usize;
        std::cmp::Reverse(corner)
    });
    let occupied = |sprites: &[Sprite], x: usize, y: usize| {
        sprites
            .iter()
            .any(|s| s.x == x as f64 + 0.5 && s.y == y as f64 + 0.5)
    };
    if let Some(&(x, y)) = cells.iter().find(|&&(x, y)| {
        avoid != Some((x, y))
            && map.get(x as i32, y as i32) == Some(TILE_EMPTY)
            && !occupied(sprites, x, y)
    }) {
        sprites.push(Sprite {
            x: x as f64 + 0.5,
            y: y as f64 + 0.5,
            sprite_type: SPRITE_GARAGARA,
        });
        return;
    }
    // The clear condition depends on this sprite existing, so a
    // placement miss must never pass silently: if every free cell of
    // the goal room already drew a biscuit (biscuits are placed
    // first), evict one biscuit and put the garagara in its cell.
    // Room interiors are all TILE_EMPTY at this point (furniture is
    // placed later), so one of the two tiers always succeeds;
    // World::new debug-asserts the result.
    if let Some(&(x, y)) = cells.iter().find(|&&(x, y)| {
        avoid != Some((x, y))
            && map.get(x as i32, y as i32) == Some(TILE_EMPTY)
            && sprites.iter().any(|s| {
                s.sprite_type == SPRITE_BISCUIT && s.x == x as f64 + 0.5 && s.y == y as f64 + 0.5
            })
    }) {
        sprites.retain(|s| !(s.x == x as f64 + 0.5 && s.y == y as f64 + 0.5));
        sprites.push(Sprite {
            x: x as f64 + 0.5,
            y: y as f64 + 0.5,
            sprite_type: SPRITE_GARAGARA,
        });
    }
}

/// Place biscuits on a floor. `spawn` is the player's spawn cell
/// when this is the start floor (Issue #55): no biscuit lands on it.
fn place_floor_items(
    map: &dyn TileMap,
    spawn: Option<(usize, usize)>,
    rng: &mut impl Rng,
) -> Vec<Sprite> {
    let mut sprites = Vec::new();
    let mut empties: Vec<(usize, usize)> = Vec::new();

    for y in 0..map.height() {
        for x in 0..map.width() {
            let tile = map.get(x as i32, y as i32).unwrap_or(1);
            // Staircase cells get no sprites (Issue #30): the
            // staircase is real geometry now, not a marker.
            if tile == TILE_EMPTY && spawn != Some((x, y)) {
                empties.push((x, y));
            }
        }
    }

    // Place biscuits: BISCUIT_COUNT_FACTOR * sqrt(empty cells) per
    // floor, capped at the old flat 1/3 density and floored at
    // MIN_BISCUITS_PER_FLOOR, so totals taper with world size (#42).
    empties.shuffle(rng);
    let biscuit_count = ((BISCUIT_COUNT_FACTOR * (empties.len() as f64).sqrt()) as usize)
        .min(empties.len() / 3)
        .max(MIN_BISCUITS_PER_FLOOR)
        .min(empties.len());
    for &(x, y) in empties.iter().take(biscuit_count) {
        sprites.push(Sprite {
            x: x as f64 + 0.5,
            y: y as f64 + 0.5,
            sprite_type: SPRITE_BISCUIT,
        });
    }

    sprites
}

/// Dress rooms according to their role (Issue #38): a television and a
/// desk in the living room, a desk or a tansu chest in bedrooms, a fridge
/// in the kitchen. Furniture is a sprite on a free corner/edge cell of the
/// room; it never replaces a biscuit, the garagara, a stair or — on the
/// start floor — the spawn cell (`avoid`).
///
/// Nobita-set bedrooms (Issue #58) — the ones the generator flagged as
/// fakes plus the start and goal rooms passed in `forced_nobita` —
/// instead take the full Nobita set, a desk and a closet, over the
/// green carpet laid by the generator (fakes) or by `World::new` (the
/// forced two). The set is guaranteed: if biscuits crowd out a set
/// piece, one biscuit in the room is evicted for it, the same
/// two-tier approach as `place_garagara` — a fake missing its closet
/// would be tellable from the real rooms, which defeats the decoy.
fn place_furniture(
    map: &NobiscuitMap,
    rooms: &[maze::Room],
    sprites: &mut Vec<Sprite>,
    avoid: Option<(usize, usize)>,
    forced_nobita: &[usize],
    rng: &mut impl Rng,
) {
    let occupied = |sprites: &[Sprite], x: usize, y: usize| {
        sprites
            .iter()
            .any(|s| s.x == x as f64 + 0.5 && s.y == y as f64 + 0.5)
    };
    for (idx, room) in rooms.iter().enumerate() {
        let nobita_set = room.nobita || forced_nobita.contains(&idx);
        let kinds: &[u8] = if nobita_set {
            &[SPRITE_DESK, SPRITE_CLOSET]
        } else {
            match room.role {
                RoomRole::Living => &[SPRITE_TV, SPRITE_DESK],
                RoomRole::Bedroom => &[SPRITE_DESK, SPRITE_TANSU],
                RoomRole::Kitchen => &[SPRITE_FRIDGE],
                _ => &[],
            }
        };
        let count = if nobita_set {
            kinds.len()
        } else {
            match room.role {
                RoomRole::Living => 2.min(kinds.len()),
                // A larger bedroom takes both a desk and a tansu; a small one
                // takes one of them.
                RoomRole::Bedroom => {
                    if room.w * room.h >= 15 {
                        2
                    } else {
                        1
                    }
                }
                RoomRole::Kitchen => 1,
                _ => 0,
            }
        };
        if count == 0 {
            continue;
        }
        // Candidate cells: corners first, then the rest of the room.
        let mut cells: Vec<(usize, usize)> = Vec::new();
        for y in room.y..room.y + room.h {
            for x in room.x..room.x + room.w {
                cells.push((x, y));
            }
        }
        cells.sort_by_key(|&(x, y)| {
            let corner = (x == room.x || x == room.x + room.w - 1) as usize
                + (y == room.y || y == room.y + room.h - 1) as usize;
            std::cmp::Reverse(corner)
        });
        let mut kinds: Vec<u8> = kinds.to_vec();
        if room.role == RoomRole::Bedroom && !nobita_set {
            kinds.shuffle(rng);
        }
        let mut placed = 0;
        for &kind in &kinds {
            if placed >= count {
                break;
            }
            if let Some(&(x, y)) = cells.iter().find(|&&(x, y)| {
                avoid != Some((x, y))
                    && map.get(x as i32, y as i32) == Some(TILE_EMPTY)
                    && !occupied(sprites, x, y)
            }) {
                sprites.push(Sprite {
                    x: x as f64 + 0.5,
                    y: y as f64 + 0.5,
                    sprite_type: kind,
                });
                placed += 1;
            } else if nobita_set {
                // Complete the set even in a biscuit-crowded room:
                // evict one biscuit inside this room for the piece.
                if let Some(&(x, y)) = cells.iter().find(|&&(x, y)| {
                    avoid != Some((x, y))
                        && map.get(x as i32, y as i32) == Some(TILE_EMPTY)
                        && sprites.iter().any(|s| {
                            s.sprite_type == SPRITE_BISCUIT
                                && s.x == x as f64 + 0.5
                                && s.y == y as f64 + 0.5
                        })
                }) {
                    sprites.retain(|s| !(s.x == x as f64 + 0.5 && s.y == y as f64 + 0.5));
                    sprites.push(Sprite {
                        x: x as f64 + 0.5,
                        y: y as f64 + 0.5,
                        sprite_type: kind,
                    });
                    placed += 1;
                }
            }
        }
    }
}

#[derive(Debug)]
pub enum EndingPhase {
    None,
    FadeOut(f64), // remaining fade time (3.0 → 0.0)
    Result(f64),  // elapsed time on result screen (0.0 → ∞)
}

pub struct GameState {
    pub phase: GamePhase,
    pub show_minimap: bool,
    pub hunger: f64,       // 1.0 = full, 0.0 = dead
    pub hunger_drain: f64, // per second
    pub biscuits_eaten: u32,
    pub is_alive: bool,
    /// Set when the player reaches the garagara in its secret room
    /// (Issue #55) — the clear condition. (Named `escaped` before
    /// Issue #55, when stepping on the GOAL tile was the escape.)
    pub cleared: bool,
    pub message: Option<(String, f64)>, // (text, remaining seconds)
    /// Doors that are currently open, keyed by (floor, x, y) so a door's
    /// state belongs to its own floor (Issue #30: the old (x, y) key let
    /// one floor's open doors corrupt another floor's map).
    open_doors: HashMap<(usize, usize, usize), u8>,
    /// Remaining seconds for timed minimap display. <= 0 means hidden.
    pub minimap_timer: f64,
    /// True during biscuit reveal-all flash (fog of war ignored)
    pub minimap_reveal_all: bool,
    /// Fog of war: visited[floor][y][x]
    pub visited: Vec<Vec<Vec<bool>>>,
    /// Debug mode (NOBISCUIT_DEBUG=1): constant minimap toggle, no fog of war
    pub debug_mode: bool,
    /// Current ending phase (fade out → result screen)
    pub ending_phase: EndingPhase,
    /// Elapsed game time in seconds
    pub elapsed_time: f64,
    /// Set of floor indices the player has visited
    pub floors_visited: HashSet<usize>,
}

impl GameState {
    pub fn new() -> Self {
        let debug_mode = std::env::var("NOBISCUIT_DEBUG").is_ok_and(|v| v == "1");
        Self {
            phase: GamePhase::Playing,
            show_minimap: debug_mode, // visible by default only in debug
            hunger: 1.0,
            hunger_drain: 0.02, // ~50 seconds to starve
            biscuits_eaten: 0,
            is_alive: true,
            cleared: false,
            message: None,
            open_doors: HashMap::new(),
            minimap_timer: 0.0,
            minimap_reveal_all: false,
            visited: Vec::new(),
            debug_mode,
            ending_phase: EndingPhase::None,
            elapsed_time: 0.0,
            floors_visited: HashSet::new(),
        }
    }

    /// Initialize fog of war grid from world dimensions.
    /// Must be called once after World creation. The grid is pre-allocated for all floors
    /// and persists across floor changes (floors are static after generation).
    pub fn init_visited(&mut self, world: &World) {
        self.visited = world
            .floors
            .iter()
            .map(|floor| vec![vec![false; floor.map.width()]; floor.map.height()])
            .collect();
    }

    /// Mark tiles around the player position as visited (±1 range).
    /// On a torus floor the neighbourhood wraps across the seam
    /// (Issue #44); otherwise it is clipped at the map edge.
    pub fn update_visited(
        &mut self,
        floor: usize,
        px: usize,
        py: usize,
        map_w: usize,
        map_h: usize,
        wrap: bool,
    ) {
        if floor >= self.visited.len() {
            return;
        }
        let visited_floor = &mut self.visited[floor];
        for dy in 0..=2_usize {
            for dx in 0..=2_usize {
                if wrap {
                    let vx = (px + dx + map_w - 1) % map_w;
                    let vy = (py + dy + map_h - 1) % map_h;
                    visited_floor[vy][vx] = true;
                } else {
                    let vx = (px + dx).saturating_sub(1);
                    let vy = (py + dy).saturating_sub(1);
                    if vx < map_w && vy < map_h {
                        visited_floor[vy][vx] = true;
                    }
                }
            }
        }
    }

    /// Activate minimap on M key press.
    /// Debug mode: classic toggle (no cost, no timer).
    /// Normal mode: timed display with hunger cost.
    /// - During biscuit reveal flash: ignored (don't downgrade full reveal)
    /// - During active M-key timer: extend timer without extra cost
    pub fn activate_minimap(&mut self) {
        if self.debug_mode {
            self.show_minimap = !self.show_minimap;
        } else if self.minimap_reveal_all {
            // Don't interrupt biscuit full-reveal flash
        } else if self.minimap_timer > 0.0 {
            // Already showing from M-key: extend timer, no extra cost
            self.minimap_timer = MINIMAP_M_KEY_DURATION;
        } else {
            self.hunger = (self.hunger - MINIMAP_HUNGER_COST).max(0.0);
            self.minimap_timer = MINIMAP_M_KEY_DURATION;
            self.minimap_reveal_all = false;
            self.show_minimap = true;
        }
    }

    /// Update hunger, check biscuit pickup, check the garagara,
    /// update doors
    pub fn update(&mut self, world: &mut World, player_x: f64, player_y: f64, dt: f64) {
        if !self.is_alive || self.cleared {
            return;
        }

        // Track elapsed time and visited floors
        self.elapsed_time += dt;
        self.floors_visited.insert(world.current_floor);

        // Drain hunger
        self.hunger -= self.hunger_drain * dt;
        if self.hunger <= 0.0 {
            self.hunger = 0.0;
            self.is_alive = false;
            self.ending_phase = EndingPhase::FadeOut(FADE_DURATION);
            self.message = None;
            return;
        }

        // Minimap timer (normal mode only)
        if !self.debug_mode && self.minimap_timer > 0.0 {
            self.minimap_timer -= dt;
            if self.minimap_timer <= 0.0 {
                self.minimap_timer = 0.0;
                self.show_minimap = false;
                self.minimap_reveal_all = false;
            }
        }

        // On a torus floor (Issue #44) the player position is
        // canonicalised and neighbour/distance checks wrap, so doors
        // open across the seam and biscuits just across it are in
        // reach.
        let torus = world.torus_dims();
        let (player_x, player_y) = match torus {
            Some((mw, mh)) => (
                player_x.rem_euclid(mw as f64),
                player_y.rem_euclid(mh as f64),
            ),
            None => (player_x, player_y),
        };
        let sprite_axis_delta = |a: f64, b: f64, n: Option<i32>| -> f64 {
            let d = a - b;
            match n {
                Some(n) => {
                    let n = n as f64;
                    let d = d.rem_euclid(n);
                    if d > n / 2.0 { d - n } else { d }
                }
                None => d,
            }
        };

        // Auto-open doors adjacent to player (on the player's floor)
        let px_i = player_x as usize;
        let py_i = player_y as usize;
        let floor = world.current_floor;
        let door_tiles = [
            TILE_DOOR_FUSUMA,
            TILE_DOOR_KITCHEN,
            TILE_DOOR_TOILET,
            TILE_DOOR_GENKAN,
        ];
        for &(dx, dy) in &[(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = match torus {
                Some((mw, mh)) => (
                    (px_i as i32 + dx).rem_euclid(mw),
                    (py_i as i32 + dy).rem_euclid(mh),
                ),
                None => (px_i as i32 + dx, py_i as i32 + dy),
            };
            if let Some(tile) = world.current_map().get(nx, ny) {
                if door_tiles.contains(&tile) {
                    let pos = (nx as usize, ny as usize);
                    self.open_doors.insert((floor, pos.0, pos.1), tile);
                    world.current_map_mut().set(pos.0, pos.1, TILE_EMPTY);
                }
            }
        }

        // Auto-close doors that are far from player (manhattan distance >= 3).
        // Only the current floor's doors are touched; other floors keep
        // their own door state until the player returns.
        let close_list: Vec<(usize, usize, usize)> = self
            .open_doors
            .keys()
            .filter(|&&(df, dx, dy)| {
                if df != floor {
                    return false;
                }
                let (ddx, ddy) = match torus {
                    Some((mw, mh)) => (
                        torus_cell_delta(dx as i32, px_i as i32, mw),
                        torus_cell_delta(dy as i32, py_i as i32, mh),
                    ),
                    None => (
                        (dx as i32 - px_i as i32).unsigned_abs(),
                        (dy as i32 - py_i as i32).unsigned_abs(),
                    ),
                };
                ddx + ddy >= 3
            })
            .copied()
            .collect();
        for key in close_list {
            if let Some(original_tile) = self.open_doors.remove(&key) {
                let (_, x, y) = key;
                // Only restore if the cell is still empty (no sprite/item placed there)
                if world.current_map().get(x as i32, y as i32) == Some(TILE_EMPTY) {
                    world.current_map_mut().set(x, y, original_tile);
                }
            }
        }

        // Check biscuit pickup (within 0.5 units)
        let pickup_dist = 0.5;
        let sprites = world.current_sprites_mut();
        let mut i = 0;
        while i < sprites.len() {
            let s = &sprites[i];
            let dx = sprite_axis_delta(s.x, player_x, torus.map(|t| t.0));
            let dy = sprite_axis_delta(s.y, player_y, torus.map(|t| t.1));
            let dist = (dx * dx + dy * dy).sqrt();

            if dist < pickup_dist && s.sprite_type == SPRITE_BISCUIT {
                sprites.swap_remove(i);
                self.biscuits_eaten += 1;
                self.hunger = (self.hunger + BISCUIT_HUNGER_RESTORE).min(1.0);
                self.message = Some(("*crunch*".to_string(), 1.0));
                // Biscuit reveal flash (Issue #42): only every
                // BISCUIT_REVEAL_EVERY-th biscuit flashes the full map,
                // so walking no longer keeps the map revealed. The
                // flash never shortens a longer display already
                // running (e.g. the paid M-key minimap).
                if !self.debug_mode && self.biscuits_eaten % BISCUIT_REVEAL_EVERY == 0 {
                    self.minimap_timer = self.minimap_timer.max(MINIMAP_BISCUIT_DURATION);
                    self.minimap_reveal_all = true;
                    self.show_minimap = true;
                }
            } else if dist < pickup_dist && s.sprite_type == SPRITE_GARAGARA {
                // Found the garagara in its secret room (Issue #55):
                // clear. The start room holds no garagara once play
                // begins, so returning there does nothing — only this
                // sprite ends the game, with no biscuit-count gate.
                self.cleared = true;
                self.ending_phase = EndingPhase::FadeOut(FADE_DURATION);
                self.message = None;
                return;
            } else {
                i += 1;
            }
        }

        // Decay message timer
        if let Some((_, ref mut timer)) = self.message {
            *timer -= dt;
            if *timer <= 0.0 {
                self.message = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    fn room(role: RoomRole) -> maze::Room {
        maze::Room {
            x: 1,
            y: 1,
            w: 3,
            h: 3,
            role,
            nobita: false,
        }
    }

    /// Issue #55: the start room is a bedroom whenever the top floor
    /// has one; the choice varies with the rng (no fixed room).
    #[test]
    fn start_room_is_a_bedroom_when_one_exists() {
        let rooms = vec![
            room(RoomRole::Genkan),
            room(RoomRole::Bedroom),
            room(RoomRole::Living),
            room(RoomRole::Bedroom),
        ];
        let mut seen = HashSet::new();
        for seed in 0..40u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let idx = choose_start_room(&rooms, &mut rng);
            assert_eq!(rooms[idx].role, RoomRole::Bedroom, "seed={seed}");
            seen.insert(idx);
        }
        assert!(seen.len() >= 2, "start room never varied: {seen:?}");
        // No bedroom at all: fall back to some room rather than fail.
        let rooms = vec![room(RoomRole::Genkan), room(RoomRole::Living)];
        let mut rng = StdRng::seed_from_u64(0);
        assert!(choose_start_room(&rooms, &mut rng) < rooms.len());
    }

    /// Issue #55: the goal room is a bedroom other than the start
    /// room whenever one exists, on any floor.
    #[test]
    fn goal_room_is_another_bedroom_when_one_exists() {
        let floor0 = vec![
            room(RoomRole::Bedroom),
            room(RoomRole::Bedroom),
            room(RoomRole::Kitchen),
        ];
        let floor1 = vec![room(RoomRole::Living), room(RoomRole::Bedroom)];
        let view: Vec<&[maze::Room]> = vec![&floor0, &floor1];
        let mut seen = HashSet::new();
        for seed in 0..40u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let goal = choose_goal_room(&view, (0, 0), &mut rng);
            assert_ne!(goal, (0, 0), "goal is the start room seed={seed}");
            assert_eq!(
                view[goal.0][goal.1].role,
                RoomRole::Bedroom,
                "goal not a bedroom seed={seed}"
            );
            seen.insert(goal);
        }
        assert!(seen.len() >= 2, "goal room never varied: {seen:?}");
    }

    /// Issue #55 fallback order: no other bedroom -> a non-bedroom
    /// room; no other room at all -> the start room itself.
    #[test]
    fn goal_room_fallback_order() {
        // The only bedroom is the start room; other rooms exist.
        let floor0 = vec![
            room(RoomRole::Bedroom),
            room(RoomRole::Kitchen),
            room(RoomRole::Toilet),
        ];
        let view: Vec<&[maze::Room]> = vec![&floor0];
        for seed in 0..20u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let goal = choose_goal_room(&view, (0, 0), &mut rng);
            assert_ne!(goal, (0, 0), "seed={seed}");
            assert_ne!(view[goal.0][goal.1].role, RoomRole::Bedroom, "seed={seed}");
        }
        // Degenerate: the start room is the only room in the world.
        let floor0 = vec![room(RoomRole::Bedroom)];
        let view: Vec<&[maze::Room]> = vec![&floor0];
        let mut rng = StdRng::seed_from_u64(0);
        assert_eq!(choose_goal_room(&view, (0, 0), &mut rng), (0, 0));
    }

    /// Issue #58: the Nobita furniture set — desk, closet, green
    /// carpet — is identical on the start room, the secret goal room
    /// and every fake Nobita room, so furniture can never identify
    /// the real goal room. The only distinction is the garagara:
    /// exactly one exists in the world, it sits in the goal room,
    /// and no fake ever holds one.
    #[test]
    fn nobita_set_is_identical_for_real_and_fake_rooms() {
        // The furniture signature of a room: (desk inside, closet
        // inside, every floor cell carpeted).
        let signature = |floor: &Floor, room: &maze::Room, width: usize| {
            let inside = |s: &Sprite| {
                let (x, y) = (s.x as usize, s.y as usize);
                room.contains(x, y)
            };
            let desk = floor
                .sprites
                .iter()
                .any(|s| s.sprite_type == SPRITE_DESK && inside(s));
            let closet = floor
                .sprites
                .iter()
                .any(|s| s.sprite_type == SPRITE_CLOSET && inside(s));
            let carpet = (room.y..room.y + room.h).all(|y| {
                (room.x..room.x + room.w)
                    .all(|x| floor.floor_kinds[y * width + x] == FloorKind::Carpet)
            });
            (desk, closet, carpet)
        };
        let mut fakes_seen = 0usize;
        for seed in 0..30u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let world = World::new(3, 31, 25, &mut rng);
            // The garagara: exactly one, in the goal room.
            let garagara: Vec<(usize, &Sprite)> = world
                .floors
                .iter()
                .enumerate()
                .flat_map(|(f, floor)| {
                    floor
                        .sprites
                        .iter()
                        .filter(|s| s.sprite_type == SPRITE_GARAGARA)
                        .map(move |s| (f, s))
                })
                .collect();
            assert_eq!(garagara.len(), 1, "seed={seed}");
            let (goal_floor, g) = garagara[0];
            let goal_room = world.floors[goal_floor]
                .rooms
                .iter()
                .find(|r| r.contains(g.x as usize, g.y as usize))
                .copied()
                .expect("garagara stands in a room");
            assert_eq!(goal_room.role, RoomRole::Bedroom, "seed={seed}");
            assert_eq!(
                signature(&world.floors[goal_floor], &goal_room, 31),
                (true, true, true),
                "goal room lacks the full Nobita set seed={seed}"
            );
            // The start room: the top-floor room holding the spawn.
            let top = &world.floors[world.floors.len() - 1];
            let start_room = top
                .rooms
                .iter()
                .find(|r| r.contains(world.spawn.0, world.spawn.1))
                .copied()
                .expect("spawn stands in a room");
            assert_eq!(
                signature(top, &start_room, 31),
                (true, true, true),
                "start room lacks the full Nobita set seed={seed}"
            );
            // Every fake: the identical signature, and no garagara.
            // A generator-flagged room can be CHOSEN as the goal
            // room — then it is the real one, garagara and all — so
            // the goal room itself is excluded here (it was asserted
            // above). A flagged START room is not excluded: it is
            // asserted too (same forced signature, and it never
            // holds the garagara), which only strengthens the check.
            for (f, floor) in world.floors.iter().enumerate() {
                for room in &floor.rooms {
                    let is_goal_room = f == goal_floor
                        && (room.x, room.y, room.w, room.h)
                            == (goal_room.x, goal_room.y, goal_room.w, goal_room.h);
                    if !room.nobita || is_goal_room {
                        continue;
                    }
                    fakes_seen += 1;
                    assert_eq!(
                        signature(floor, room, 31),
                        (true, true, true),
                        "fake Nobita room tellable by furniture seed={seed} floor={f}"
                    );
                    assert!(
                        !floor.sprites.iter().any(|s| {
                            s.sprite_type == SPRITE_GARAGARA
                                && room.contains(s.x as usize, s.y as usize)
                        }),
                        "fake holds the garagara seed={seed} floor={f}"
                    );
                }
            }
        }
        assert!(fakes_seen > 0, "no fake Nobita room in the whole sweep");
    }
}
