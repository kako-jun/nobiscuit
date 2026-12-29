//! Black-box geometry oracles deliberately do not use the generator's flood fill.
#![allow(dead_code)]
#[path = "../src/comic.rs"]
mod comic;
#[path = "../src/game.rs"]
mod game;
#[path = "../src/heights.rs"]
mod heights;
#[path = "../src/maze.rs"]
mod maze;
#[path = "../src/minimap.rs"]
mod minimap;
#[path = "../src/nobiscuit_map.rs"]
mod nobiscuit_map;
#[path = "../src/player.rs"]
mod player;
#[path = "../src/textures.rs"]
mod textures;
#[path = "../src/tiles.rs"]
mod tiles;
#[path = "../src/ui.rs"]
mod ui;
#[path = "../src/windows.rs"]
mod windows;
use nobiscuit_map::NobiscuitMap;
use rand::{SeedableRng, rngs::StdRng};
use std::collections::{HashSet, VecDeque};
use termray::{Camera, Color, Framebuffer, TileMap};
use tiles::*;
const SIZES: &[(usize, usize)] = &[
    (15, 13),
    (25, 19),
    (31, 25),
    (51, 41),
    (61, 45),
    (81, 61),
    (121, 91),
    (19, 25),
    (25, 31),
];
fn door(t: u8) -> bool {
    (TILE_DOOR_FUSUMA..=TILE_DOOR_GENKAN).contains(&t)
}
fn opening(t: u8) -> bool {
    door(t) || t == TILE_WINDOW_PASS
}
fn cells(m: &NobiscuitMap) -> Vec<u8> {
    (0..m.height())
        .flat_map(|y| (0..m.width()).map(move |x| m.get(x as i32, y as i32).unwrap()))
        .collect()
}
fn labels(m: &NobiscuitMap, open: bool) -> Vec<usize> {
    let w = m.width();
    let h = m.height();
    let mut labels = vec![usize::MAX; w * h];
    let mut id = 0;
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let pass = |x: usize, y: usize| {
                let t = m.get(x as i32, y as i32).unwrap();
                t == TILE_EMPTY
                    || t == TILE_STAIRS_UP
                    || t == TILE_STAIRS_DOWN
                    || (open && opening(t))
            };
            if labels[i] != usize::MAX || !pass(x, y) {
                continue;
            }
            labels[i] = id;
            let mut q = VecDeque::from([(x, y)]);
            while let Some((x, y)) = q.pop_front() {
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                        continue;
                    }
                    let (nx, ny) = (nx as usize, ny as usize);
                    if labels[ny * w + nx] == usize::MAX && pass(nx, ny) {
                        labels[ny * w + nx] = id;
                        q.push_back((nx, ny));
                    }
                }
            }
            id += 1;
        }
    }
    labels
}
fn samples(mut f: impl FnMut(&NobiscuitMap, &[maze::Room], u64, usize, usize)) {
    for seed in 0..40 {
        for &(w, h) in SIZES {
            let (m, r) = maze::generate_maze(w, h, &mut StdRng::seed_from_u64(seed));
            f(&m, &r, seed, w, h);
        }
    }
}
#[test]
fn rooms_remain_separate_after_closing_openings() {
    samples(|m, rooms, seed, w, h| {
        let l = labels(m, false);
        let mut occupied = HashSet::new();
        let mut regions = HashSet::new();
        for r in rooms {
            assert!((3..=5).contains(&r.w) && (2..=4).contains(&r.h));
            let id = l[r.y * w + r.x];
            assert!(regions.insert(id), "merged rooms seed={seed} {w}x{h}");
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    assert!(occupied.insert((x, y)), "overlapping rooms");
                    assert_eq!(l[y * w + x], id);
                }
            }
        }
    });
}
fn links(m: &NobiscuitMap) -> Vec<(usize, usize, u8, usize, usize)> {
    let l = labels(m, false);
    let w = m.width();
    let mut out = vec![];
    for y in 1..m.height() - 1 {
        for x in 1..w - 1 {
            let t = m.get(x as i32, y as i32).unwrap();
            if !opening(t) {
                continue;
            }
            let mut pairs = vec![];
            for (a, b, j, k) in [
                (y * w + x - 1, y * w + x + 1, (x, y - 1), (x, y + 1)),
                ((y - 1) * w + x, (y + 1) * w + x, (x - 1, y), (x + 1, y)),
            ] {
                if l[a] != usize::MAX && l[b] != usize::MAX && l[a] != l[b] {
                    assert!(
                        m.is_solid(j.0 as i32, j.1 as i32) && m.is_solid(k.0 as i32, k.1 as i32),
                        "opening missing jamb"
                    );
                    pairs.push((l[a].min(l[b]), l[a].max(l[b])));
                }
            }
            assert_eq!(pairs.len(), 1);
            out.push((pairs[0].0, pairs[0].1, t, x, y));
        }
    }
    out
}
#[test]
fn shared_wall_has_at_most_one_opening() {
    samples(|m, _, seed, w, h| {
        let l = labels(m, false);
        let mut seen = HashSet::new();
        for (a, b, _, x, y) in links(m) {
            // Issue #33: a room may open onto two different corridor
            // segments of the same hall network through two different
            // walls (the segments share one label once joined). The
            // invariant is per shared wall line, not per label pair.
            let north_south = l[(y - 1) * w + x] != usize::MAX
                && l[(y + 1) * w + x] != usize::MAX
                && l[(y - 1) * w + x] != l[(y + 1) * w + x];
            let line = if north_south { (0, y) } else { (1, x) };
            assert!(
                seen.insert((a, b, line)),
                "duplicate opening on one wall seed={seed} {w}x{h}"
            );
        }
    });
}
#[test]
fn no_isolated_pillars_after_doors_open() {
    samples(|m, _, seed, w, h| {
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let t = m.get(x as i32, y as i32).unwrap();
                if !m.is_solid(x as i32, y as i32) || door(t) {
                    continue;
                }
                assert!(
                    [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dy)| {
                        let t = m.get(x as i32 + dx, y as i32 + dy).unwrap();
                        m.is_solid(x as i32 + dx, y as i32 + dy) && !door(t)
                    }),
                    "pillar {x},{y} seed={seed} {w}x{h}"
                );
            }
        }
    });
}
#[test]
fn room_to_room_routes_include_door() {
    samples(|m, r, seed, w, h| {
        let l = labels(m, false);
        let ids: HashSet<_> = r.iter().map(|r| l[r.y * w + r.x]).collect();
        assert!(
            links(m)
                .iter()
                .any(|&(a, b, t, _, _)| ids.contains(&a) && ids.contains(&b) && door(t)),
            "missing room route seed={seed} {w}x{h}"
        );
    });
}
#[test]
fn window_routes_exist_across_seeds() {
    // Windows are extra loops between living/bedroom space only, so they
    // are not guaranteed on every single floor — but across seeds at the
    // standard size they must be a regular feature, not a rarity.
    let mut with_window = 0;
    for seed in 0..40 {
        let (m, r) = maze::generate_maze(31, 25, &mut StdRng::seed_from_u64(seed));
        let l = labels(&m, false);
        let ids: HashSet<_> = r.iter().map(|r| l[r.y * 31 + r.x]).collect();
        if links(&m)
            .iter()
            .any(|&(a, b, t, _, _)| ids.contains(&a) && ids.contains(&b) && t == TILE_WINDOW_PASS)
        {
            with_window += 1;
        }
    }
    assert!(
        with_window >= 30,
        "only {with_window}/40 floors had a window route"
    );
}
#[test]
fn main_corridor_is_width_two_with_network_entrances_each_side() {
    samples(|m, r, seed, w, h| {
        if w.min(h) < 13 || w.max(h) < 15 {
            return;
        }
        let l = labels(m, false);
        let ids: HashSet<_> = r.iter().map(|r| l[r.y * w + r.x]).collect();
        let hall: Vec<_> = l
            .iter()
            .enumerate()
            .filter(|(_, id)| **id != usize::MAX && !ids.contains(id))
            .map(|(i, _)| (i % w, i / w))
            .collect();
        assert!(!hall.is_empty(), "no corridor seed={seed} {w}x{h}");
        let hall_id = l[hall[0].1 * w + hall[0].0];
        // Issue #33: the hall label is the whole corridor NETWORK (the
        // main corridor plus any directly joined branch segments), so
        // locate the main corridor inside it: the longest run of cells
        // that is hall on two adjacent rows over the same x-interval.
        let hall_set: HashSet<(usize, usize)> = hall.iter().copied().collect();
        let mut main_run: Option<(usize, usize, usize)> = None; // (y0, x0, x1)
        for y in 0..h - 1 {
            let mut x = 0;
            while x < w {
                if hall_set.contains(&(x, y)) && hall_set.contains(&(x, y + 1)) {
                    let start = x;
                    while x < w && hall_set.contains(&(x, y)) && hall_set.contains(&(x, y + 1)) {
                        x += 1;
                    }
                    // The main corridor is exactly 2 rows high: the wall
                    // rows just outside the run hold at most the 2
                    // junction cells where a branch segment joins
                    // (Issue #33). A branch segment's own rows are 3-4
                    // high, so its sub-runs fail this check.
                    let outside = |yy: usize, a: usize, b: usize| {
                        (a..=b).filter(|&xx| hall_set.contains(&(xx, yy))).count()
                    };
                    let above_ok = y == 0 || outside(y - 1, start, x - 1) <= 2;
                    let below_ok = y + 2 >= h || outside(y + 2, start, x - 1) <= 2;
                    let cand = (y, start, x - 1);
                    if above_ok
                        && below_ok
                        && main_run.is_none_or(|(_, a, b)| cand.2 - cand.1 > b - a)
                    {
                        main_run = Some(cand);
                    }
                } else {
                    x += 1;
                }
            }
        }
        let (y0, x0, x1) = main_run.expect("no 2-high corridor run");
        let y1 = y0 + 1;
        // Issue #4 corridor width is 1-2: the reserved band is 2 cells
        // high and a long run, but it no longer spans wall to wall.
        let min_len = if w >= 19 { 8 } else { 7 };
        assert!(
            x1 - x0 + 1 >= min_len,
            "corridor too short seed={seed} {w}x{h}"
        );
        // Issue #58 adaptation: a full-band span is legitimate as a
        // corridor run — by construction it only happens when the
        // span reaches CORRIDOR_LONG_MIN_CELLS, so a wall-to-wall
        // corridor shorter than that is still a failure.
        assert!(
            x0 > 1 || x1 < w - 2 || x1 - x0 + 1 >= maze::CORRIDOR_LONG_MIN_CELLS,
            "corridor still spans wall to wall seed={seed} {w}x{h}"
        );
        // Entrances per side: rooms on that side of the main corridor
        // holding a door anywhere onto the corridor network, plus the
        // open junction itself when a branch segment joins through that
        // side's wall (Issue #33: rooms beyond the junction reach the
        // main corridor through the branch, so a side's doors are no
        // longer all on the main corridor's own wall).
        let mut sides = [HashSet::new(), HashSet::new()];
        for (a, b, t, _, _) in links(m) {
            if !door(t) || (a != hall_id && b != hall_id) {
                continue;
            }
            let room = if a == hall_id { b } else { a };
            if !ids.contains(&room) {
                continue;
            }
            let rect = r.iter().find(|rr| l[rr.y * w + rr.x] == room).unwrap();
            if rect.y + rect.h - 1 < y0 {
                sides[0].insert(room);
            } else if rect.y > y1 {
                sides[1].insert(room);
            }
        }
        for x in x0..=x1 {
            if y0 >= 1 && l[(y0 - 1) * w + x] == hall_id {
                sides[0].insert(usize::MAX); // north junction
            }
            if l[(y1 + 1) * w + x] == hall_id {
                sides[1].insert(usize::MAX); // south junction
            }
        }
        assert!(
            sides.iter().all(|s| s.len() >= 2),
            "corridor doors seed={seed} {w}x{h}: {sides:?}"
        );
    });
}
#[test]
fn world_items_and_stairs_reachable() {
    for seed in 0..10 {
        for &(w, h) in SIZES {
            let world = game::World::new(3, w, h, &mut StdRng::seed_from_u64(seed));
            for (i, f) in world.floors.iter().enumerate() {
                let l = labels(&f.map, true);
                let all = cells(&f.map);
                let start = if i == 0 {
                    w + 1
                } else {
                    all.iter()
                        .position(|&t| t == TILE_STAIRS_DOWN)
                        .expect("down stair missing")
                };
                assert_ne!(l[start], usize::MAX);
                for s in &f.sprites {
                    assert_eq!(
                        l[s.y as usize * w + s.x as usize],
                        l[start],
                        "item unreachable seed={seed} {w}x{h} floor={i}"
                    );
                }
                // Staircases are footprints now (Issue #30): the stair
                // tiles on a floor are exactly the cells of its shafts —
                // an up-run for each boundary below the top floor, a
                // down-run for each boundary above the ground floor.
                let shaft_area = |end: maze::StairEnd| {
                    f.shafts
                        .iter()
                        .filter(|s| s.end == end)
                        .map(|s| s.shaft.cols() * 2)
                        .sum::<usize>()
                };
                // (Issue #55 adaptation: the TILE_GOAL row is gone —
                // there is no goal tile or goal floor; the garagara is
                // a sprite, pinned by `garagara_sits_in_a_secret_bedroom`.)
                for (t, count) in [
                    (TILE_STAIRS_UP, shaft_area(maze::StairEnd::Lower)),
                    (TILE_STAIRS_DOWN, shaft_area(maze::StairEnd::Upper)),
                ] {
                    assert_eq!(
                        all.iter().filter(|&&v| v == t).count(),
                        count,
                        "stair footprint mismatch seed={seed} {w}x{h} floor={i}"
                    );
                }
                if i < 2 {
                    assert!(
                        shaft_area(maze::StairEnd::Lower) > 0,
                        "no up staircase floor={i}"
                    );
                }
                if i > 0 {
                    assert!(
                        shaft_area(maze::StairEnd::Upper) > 0,
                        "no down staircase floor={i}"
                    );
                }
                assert!(
                    l.iter()
                        .filter(|&&id| id != usize::MAX)
                        .all(|&id| id == l[start])
                );
            }
        }
    }
}
fn same_floor(a: &NobiscuitMap, b: &NobiscuitMap) -> bool {
    a.width() == b.width()
        && a.height() == b.height()
        && (0..a.height())
            .all(|y| (0..a.width()).all(|x| a.get(x as i32, y as i32) == b.get(x as i32, y as i32)))
}

/// Issue #45 pinned encounter: seed 3 at 31x25 grows TWO staircases
/// on boundary 0. Every shaft of the cluster has an identical
/// footprint on the upper floor and is traversable both ways through
/// the real movement resolution.
#[test]
fn anomaly_multi_shaft_boundary_round_trips() {
    let mut world = game::World::new(3, 31, 25, &mut StdRng::seed_from_u64(3));
    let lower: Vec<maze::Shaft> = world.floors[0]
        .shafts
        .iter()
        .filter(|s| s.end == maze::StairEnd::Lower)
        .map(|s| s.shaft)
        .collect();
    assert!(
        lower.len() >= 2,
        "seed 3 boundary 0 should carry a staircase cluster: {lower:?}"
    );
    let upper: Vec<maze::Shaft> = world.floors[1]
        .shafts
        .iter()
        .filter(|s| s.end == maze::StairEnd::Upper)
        .map(|s| s.shaft)
        .collect();
    assert_eq!(lower, upper, "cluster footprints differ across floors");
    for s in &lower {
        // Same walk as `stair_round_trip_via_resolve_move`, per shaft:
        // entry room cell -> foot opening -> steps -> top opening ->
        // exit room cell on the upper floor, and straight back.
        let d = s.dir;
        let y = s.y as i32;
        let entry = (s.foot_col() as i32 - 2 * d, y);
        let exit = (s.top_col() as i32 + 2 * d, y);
        let mut pos = (0usize, entry.0, entry.1);
        let mut transitions = 0;
        for _ in 0..s.len + 8 {
            if pos == (1, exit.0, exit.1) {
                break;
            }
            world.current_floor = pos.0;
            let next = world
                .resolve_move(pos.1, pos.2, d, 0)
                .expect("ascent blocked on a cluster staircase");
            if next.0 != pos.0 {
                transitions += 1;
            }
            pos = next;
        }
        assert_eq!(
            pos,
            (1, exit.0, exit.1),
            "shaft {s:?} did not arrive at the upper exit"
        );
        for _ in 0..s.len + 8 {
            if pos == (0, entry.0, entry.1) {
                break;
            }
            world.current_floor = pos.0;
            let next = world
                .resolve_move(pos.1, pos.2, -d, 0)
                .expect("descent blocked on a cluster staircase");
            if next.0 != pos.0 {
                transitions += 1;
            }
            pos = next;
        }
        assert_eq!(
            pos,
            (0, entry.0, entry.1),
            "shaft {s:?} round trip did not return to start"
        );
        assert_eq!(
            transitions, 2,
            "shaft {s:?} round trip must cross floors exactly twice"
        );
    }
}

/// Issue #45 pinned encounters on the game's own generation path:
/// seed 1 floor 0 grows a door zone, seed 46 floor 0 a window run.
/// (History: the window-run seed was 46 under #45, moved to 63 by
/// Issue #47's block formation, and Issue #55's stream shift — the
/// goal-boundary plan draws are gone and World::new generates all
/// floors before placing items — restored 46, on the same wall
/// line, 16. The door zone stayed on seed 1 but its regions moved
/// to [3, 4, 5, 28, 29, 31]: rooms 3/4/5 at the north edge and
/// 28/29 at the south edge, joined across the seam, plus region 31,
/// the corridor.)
/// The annotated replication consumes the rng exactly as `World::new`
/// does for floor 0, so its map must equal the real World floor cell
/// for cell — the anomalies verified here are the ones in the game.
#[test]
fn anomaly_pinned_encounters_match_world_floors() {
    let owner_of = |rooms: &[maze::Room], corridors: &[maze::Room]| {
        let mut owner = vec![usize::MAX; 31 * 25];
        for (i, r) in rooms.iter().chain(corridors.iter()).enumerate() {
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    owner[y * 31 + x] = i;
                }
            }
        }
        owner
    };
    let is_door = |t: Option<TileType>| {
        matches!(
            t,
            Some(TILE_DOOR_FUSUMA)
                | Some(TILE_DOOR_KITCHEN)
                | Some(TILE_DOOR_TOILET)
                | Some(TILE_DOOR_GENKAN)
        )
    };
    // Door zone, seed 1.
    let world = game::World::new(3, 31, 25, &mut StdRng::seed_from_u64(1));
    let mut rng = StdRng::seed_from_u64(1);
    let plan = maze::WorldPlan::new(31, 25, 3, &mut rng);
    let (map, rooms, _, corridors, report, _) = maze::generate_planned_floor_annotated(
        31,
        25,
        &plan.bands,
        &plan.shafts_for_floor(0),
        &mut rng,
    );
    assert!(
        same_floor(&map, &world.floors[0].map),
        "seed 1 replication diverged from World::new"
    );
    let zone = report.door_zone.expect("seed 1 floor 0 grows a door zone");
    assert_eq!(
        zone,
        vec![3, 4, 5, 28, 29, 31],
        "seed 1 door zone regions moved (the zone straddles the seam: \
         regions 3/4/5 at the north edge, 28/29 at the south, 31 the corridor)"
    );
    let owner = owner_of(&rooms, &corridors);
    let mut zone_doors = 0;
    for y in 1..24usize {
        for x in 1..30usize {
            let t = world.floors[0].map.get(x as i32, y as i32);
            if !is_door(t) && t != Some(TILE_WINDOW_PASS) {
                continue;
            }
            for (a, b) in [
                (owner[(y - 1) * 31 + x], owner[(y + 1) * 31 + x]),
                (owner[y * 31 + x - 1], owner[y * 31 + x + 1]),
            ] {
                if a != usize::MAX
                    && b != usize::MAX
                    && a != b
                    && zone.contains(&a)
                    && zone.contains(&b)
                {
                    assert!(
                        is_door(t),
                        "non-door opening inside the door zone at ({x},{y}): {t:?}"
                    );
                    zone_doors += 1;
                }
            }
        }
    }
    assert!(
        zone_doors >= 3,
        "door zone carries only {zone_doors} doors in the real World floor"
    );
    // Window run, seed 46.
    let world = game::World::new(3, 31, 25, &mut StdRng::seed_from_u64(46));
    let mut rng = StdRng::seed_from_u64(46);
    let plan = maze::WorldPlan::new(31, 25, 3, &mut rng);
    let (map, rooms, _, corridors, report, _) = maze::generate_planned_floor_annotated(
        31,
        25,
        &plan.bands,
        &plan.shafts_for_floor(0),
        &mut rng,
    );
    assert!(
        same_floor(&map, &world.floors[0].map),
        "seed 46 replication diverged from World::new"
    );
    let run = report
        .window_run
        .expect("seed 46 floor 0 grows a window run");
    assert!(
        run.horizontal && run.line == 16,
        "pinned window run moved: {run:?}"
    );
    let owner = owner_of(&rooms, &corridors);
    let mut windows = 0;
    for x in 1..30usize {
        if world.floors[0].map.get(x as i32, 16) == Some(TILE_WINDOW_PASS) {
            let (n, s) = (owner[15 * 31 + x], owner[17 * 31 + x]);
            if n != usize::MAX && s != usize::MAX && n != s {
                windows += 1;
            }
        }
    }
    assert!(
        windows >= 3,
        "only {windows} windows survive on the run line in the real World floor"
    );
}

#[test]
fn seam_pairs_are_consistent_and_each_axis_crosses() {
    // Issue #44 replaces `outer_ring_is_sealed`: generated floors no
    // longer have a sealed border ring. The two ring lines are
    // torus-adjacent instead, and every seam pair must agree — both
    // cells wall, or both opened with the same tile (door<->door,
    // window<->window, open interior on both sides) — so a door never
    // faces a wall or VOID across the seam. Each axis must also have
    // at least one crossing, or the wrap would be theoretical only.
    // (This oracle covers the legacy full-floor path via `samples`;
    // the planned path is covered by the generator's own unit oracle
    // and by `generated_worlds_wrap_and_stay_connected_on_the_torus`.)
    let opened = |t: Option<u8>| {
        matches!(t, Some(TILE_EMPTY) | Some(TILE_WINDOW_PASS)) || t.is_some_and(door)
    };
    samples(|m, _, seed, w, h| {
        let mut x_crossings = 0;
        let mut y_crossings = 0;
        for y in 0..h {
            let west = m.get(0, y as i32);
            let east = m.get(w as i32 - 1, y as i32);
            assert_ne!(west, Some(TILE_VOID), "seed={seed} {w}x{h}");
            assert_eq!(
                opened(west),
                opened(east),
                "unpaired seam opening at row {y} seed={seed} {w}x{h}: {west:?} vs {east:?}"
            );
            if opened(west) {
                assert_eq!(west, east, "seam pair tiles differ at row {y} seed={seed}");
                x_crossings += 1;
            }
        }
        for x in 0..w {
            let north = m.get(x as i32, 0);
            let south = m.get(x as i32, h as i32 - 1);
            assert_eq!(
                opened(north),
                opened(south),
                "unpaired seam opening at col {x} seed={seed} {w}x{h}: {north:?} vs {south:?}"
            );
            if opened(north) {
                assert_eq!(
                    north, south,
                    "seam pair tiles differ at col {x} seed={seed}"
                );
                y_crossings += 1;
            }
        }
        assert!(x_crossings >= 1, "no X crossing seed={seed} {w}x{h}");
        assert!(y_crossings >= 1, "no Y crossing seed={seed} {w}x{h}");
    });
}
#[test]
fn same_seed_reproduces_world() {
    for seed in [0, 42, u64::MAX] {
        let a = game::World::new(3, 31, 25, &mut StdRng::seed_from_u64(seed));
        let b = game::World::new(3, 31, 25, &mut StdRng::seed_from_u64(seed));
        for (a, b) in a.floors.iter().zip(&b.floors) {
            assert_eq!(cells(&a.map), cells(&b.map));
            assert_eq!(
                a.sprites
                    .iter()
                    .map(|s| (s.x, s.y, s.sprite_type))
                    .collect::<Vec<_>>(),
                b.sprites
                    .iter()
                    .map(|s| (s.x, s.y, s.sprite_type))
                    .collect::<Vec<_>>()
            );
        }
    }
}
#[test]
fn seeds_change_room_shapes() {
    let shapes: HashSet<_> = (0..20)
        .map(|seed| {
            let (_, r) = maze::generate_maze(31, 25, &mut StdRng::seed_from_u64(seed));
            r.iter().map(|r| (r.x, r.y, r.w, r.h)).collect::<Vec<_>>()
        })
        .collect();
    assert!(shapes.len() > 1);
}
#[test]
fn invalid_dimensions_rejected() {
    for (w, h) in [
        (0, 13),
        (1, 13),
        (4, 13),
        (6, 13),
        (14, 13),
        (15, 12),
        (15, 0),
    ] {
        assert!(
            std::panic::catch_unwind(|| maze::generate_maze(w, h, &mut StdRng::seed_from_u64(1)))
                .is_err()
        );
    }
    for (w, h) in [
        (5, 5),
        (7, 5),
        (11, 13),
        (13, 13),
        (23, 19),
        (25, 17),
        (25, 19),
        (27, 21),
    ] {
        maze::generate_maze(w, h, &mut StdRng::seed_from_u64(1));
    }
}
fn scene(windows_at: &[usize], blocked: bool) -> NobiscuitMap {
    let mut m = NobiscuitMap::new(13, 9);
    for y in 1..8 {
        for x in 1..12 {
            m.set(x, y, TILE_EMPTY);
        }
    }
    for &x in windows_at {
        for y in 1..8 {
            m.set(x, y, TILE_WALL);
        }
        m.set(x, 4, TILE_WINDOW_PASS);
    }
    if blocked {
        for y in 1..8 {
            m.set(2, y, TILE_WALL);
        }
    }
    m
}
const BG: Color = Color::rgb(3, 7, 11);
fn frame(m: &NobiscuitMap, c: &Camera) -> Vec<Color> {
    let mut fb = Framebuffer::new(160, 100);
    fb.clear(BG);
    let rays = c.cast_all_rays(m, 160, 20.0);
    windows::render_windows(&mut fb, m, c, &rays, &[], 20.0);
    pixels(&fb)
}
fn pixels(f: &Framebuffer) -> Vec<Color> {
    (0..f.height())
        .flat_map(|y| (0..f.width()).map(move |x| f.get_pixel(x, y)))
        .collect()
}
#[test]
fn window_frame_visible_both_sides_and_axes() {
    let original = scene(&[4], false);
    for transpose in [false, true] {
        let mut m = NobiscuitMap::new(
            if transpose { 9 } else { 13 },
            if transpose { 13 } else { 9 },
        );
        for y in 0..9 {
            for x in 0..13 {
                let (a, b) = if transpose { (y, x) } else { (x, y) };
                m.set(a, b, original.get(x as i32, y as i32).unwrap());
            }
        }
        for rear in [false, true] {
            let x = if rear { 7.5 } else { 1.5 };
            let (cx, cy, angle) = if transpose {
                (
                    4.5,
                    x,
                    if rear {
                        -std::f64::consts::FRAC_PI_2
                    } else {
                        std::f64::consts::FRAC_PI_2
                    },
                )
            } else {
                (x, 4.5, if rear { std::f64::consts::PI } else { 0.0 })
            };
            let p = frame(&m, &Camera::new(cx, cy, angle, 1.0));
            assert!(p.iter().any(|&v| v != BG));
            assert_eq!(p[50 * 160 + 80], BG, "central opening obscured");
        }
    }
}
#[test]
fn foreground_wall_hides_window() {
    let m = scene(&[4], true);
    let p = frame(&m, &Camera::new(1.5, 4.5, 0.0, 1.0));
    assert!(p.iter().all(|&p| p == BG));
}
#[test]
fn two_window_layers_preserve_nearest_frame() {
    for rear in [false, true] {
        let c = Camera::new(
            if rear { 10.5 } else { 1.5 },
            4.5,
            if rear { std::f64::consts::PI } else { 0.0 },
            1.0,
        );
        let near = if rear { 8 } else { 4 };
        let far = if rear { 4 } else { 8 };
        let a = frame(&scene(&[near], false), &c);
        let b = frame(&scene(&[far], false), &c);
        let both = frame(&scene(&[4, 8], false), &c);
        assert!(
            a.iter().zip(&b).any(|(&a, &b)| a == BG && b != BG),
            "fixture must see far frame through near opening"
        );
        for i in 0..both.len() {
            assert_eq!(
                both[i],
                if a[i] != BG { a[i] } else { b[i] },
                "depth ordering pixel {i}"
            );
        }
    }
}
#[test]
fn sprite_pixels_occlude_frame_but_transparent_holes_do_not() {
    let m = scene(&[4], false);
    let c = Camera::new(1.5, 4.5, 0.0, 1.0);
    let rays = c.cast_all_rays(&m, 160, 20.0);
    let only_frame = frame(&m, &c);
    let mut checked_opaque = 0;
    let mut checked_holes = 0;
    // Sweep the actual art across the frame; use the engine raster output as oracle.
    for sx in [55, 65, 80, 95, 105] {
        let s = termray::SpriteRenderResult {
            screen_x: sx,
            screen_height: 160.0,
            distance: 1.0,
            sprite_type: game::SPRITE_BISCUIT,
            screen_y_feet: 75.0,
        };
        let mut fb = Framebuffer::new(160, 100);
        fb.clear(BG);
        termray::render_sprites(
            &mut fb,
            std::slice::from_ref(&s),
            &rays,
            &textures::NobiscuitTextures::default(),
            20.0,
        );
        let before = pixels(&fb);
        windows::render_windows(&mut fb, &m, &c, &rays, &[s], 20.0);
        let after = pixels(&fb);
        for i in 0..after.len() {
            if before[i] != BG {
                assert_eq!(after[i], before[i]);
                if only_frame[i] != BG {
                    checked_opaque += 1;
                }
            } else if only_frame[i] != BG {
                assert_eq!(after[i], only_frame[i]);
                checked_holes += 1;
            }
        }
    }
    assert!(checked_opaque > 0 && checked_holes > 0);
}
#[test]
fn open_window_is_walkable_and_rays_hit_back_wall() {
    let m = scene(&[4], false);
    assert!(!m.is_solid(4, 4));
    for t in [TILE_WINDOW, TILE_SHOJI] {
        let mut m = scene(&[], false);
        m.set(4, 4, t);
        assert!(m.is_solid(4, 4));
    }
    let c = Camera::new(1.5, 4.5, 0.0, 1.0);
    let rays = c.cast_all_rays(&m, 160, 20.0);
    assert!(rays[80].as_ref().unwrap().distance > 9.0);
}
#[test]
fn spin_tier_boundaries() {
    for (spins, w, h, floors) in [
        (0, 15, 13, 1),
        (1, 15, 13, 1),
        (2, 15, 13, 1),
        (3, 25, 19, 2),
        (4, 25, 19, 2),
        (5, 31, 25, 3),
        (6, 31, 25, 3),
        (7, 31, 25, 3),
        (8, 51, 41, 5),
        (9, 51, 41, 5),
        (10, 51, 41, 5),
        (11, 81, 61, 8),
        (12, 81, 61, 8),
        (15, 81, 61, 8),
        (16, 121, 91, 12),
        (17, 121, 91, 12),
        (u32::MAX, 121, 91, 12),
    ] {
        let p = game::maze_params_from_spins(spins);
        assert_eq!((p.width, p.height, p.num_floors), (w, h, floors));
    }
}
#[test]
fn frames_cover_background_sprites_only_outside_opening() {
    let m = scene(&[4], false);
    let c = Camera::new(1.5, 4.5, 0.0, 1.0);
    let rays = c.cast_all_rays(&m, 160, 20.0);
    let only_frame = frame(&m, &c);
    let sprite = termray::SpriteRenderResult {
        screen_x: 80,
        screen_height: 160.0,
        distance: 4.0,
        sprite_type: game::SPRITE_BISCUIT,
        screen_y_feet: 75.0,
    };
    let mut fb = Framebuffer::new(160, 100);
    fb.clear(BG);
    termray::render_sprites(
        &mut fb,
        std::slice::from_ref(&sprite),
        &rays,
        &textures::NobiscuitTextures::default(),
        20.0,
    );
    let before = pixels(&fb);
    windows::render_windows(&mut fb, &m, &c, &rays, &[sprite], 20.0);
    let after = pixels(&fb);
    let mut covered = 0;
    let mut visible = 0;
    for i in 0..after.len() {
        if only_frame[i] != BG {
            assert_eq!(after[i], only_frame[i]);
            if before[i] != BG {
                covered += 1;
            }
        } else {
            assert_eq!(after[i], before[i]);
            if before[i] != BG {
                visible += 1;
            }
        }
    }
    assert!(covered > 0 && visible > 0);
}
#[test]
fn doors_close_at_distance_three_while_windows_remain_open() {
    let mut m = scene(&[4], false);
    m.set(4, 3, TILE_DOOR_FUSUMA);
    let mut world = game::World {
        floors: vec![game::Floor {
            map: m,
            sprites: vec![],
            floor_kinds: std::rc::Rc::new(vec![tiles::FloorKind::Tatami; 13 * 9]),
            rooms: vec![],
            torus: false,
            shafts: vec![],
        }],
        current_floor: 0,
        spawn: (1, 1),
    };
    let mut state = game::GameState::new();
    state.update(&mut world, 3.5, 3.5, 0.0);
    assert_eq!(world.current_map().get(4, 3), Some(TILE_EMPTY));
    for (x, expected) in [
        (2.5, TILE_EMPTY),
        (1.5, TILE_DOOR_FUSUMA),
        (0.5, TILE_DOOR_FUSUMA),
    ] {
        state.update(&mut world, x, 3.5, 0.0);
        assert_eq!(world.current_map().get(4, 3), Some(expected));
        assert_eq!(world.current_map().get(4, 4), Some(TILE_WINDOW_PASS));
    }
}
/// Issue #30 oracles, replacing the old teleport-landing test: stairs are
/// shared footprints, floor movement is position-driven through
/// `World::resolve_move`, and a walk up a staircase and back down returns
/// to the exact start cell and floor.
#[test]
fn stairwell_footprints_match_across_floors() {
    for seed in [0, 7, 42] {
        let world = game::World::new(4, 31, 25, &mut StdRng::seed_from_u64(seed));
        for f in 0..3 {
            let lower = world.floors[f]
                .shafts
                .iter()
                .find(|s| s.end == maze::StairEnd::Lower)
                .unwrap_or_else(|| panic!("floor {f} has no up staircase seed={seed}"));
            let upper = world.floors[f + 1]
                .shafts
                .iter()
                .find(|s| s.end == maze::StairEnd::Upper)
                .unwrap_or_else(|| panic!("floor {} has no down staircase seed={seed}", f + 1));
            assert_eq!(
                lower.shaft, upper.shaft,
                "boundary {f} footprint differs across floors seed={seed}"
            );
            assert_eq!(lower.boundary, f);
            assert_eq!(upper.boundary, f);
        }
        // Heights are continuous across the boundary: the top landing is
        // height 1 on the lower floor and height 0 on the upper floor,
        // the foot landing 0 and -1.
        for f in 0..3 {
            let s = world.floors[f]
                .shafts
                .iter()
                .find(|s| s.end == maze::StairEnd::Lower)
                .unwrap()
                .shaft;
            let below = world.height_map(f);
            let above = world.height_map(f + 1);
            let (fx, tx) = (s.foot_col() as f64 + 0.5, s.top_col() as f64 + 0.5);
            let y = s.y as f64 + 0.5;
            assert_eq!(below.floor_height_at(fx, y), 0.0, "seed={seed} floor={f}");
            assert_eq!(below.floor_height_at(tx, y), 1.0, "seed={seed} floor={f}");
            assert_eq!(above.floor_height_at(fx, y), -1.0, "seed={seed} floor={f}");
            assert_eq!(above.floor_height_at(tx, y), 0.0, "seed={seed} floor={f}");
        }
    }
}

#[test]
fn stair_round_trip_via_resolve_move() {
    let mut world = game::World::new(3, 31, 25, &mut StdRng::seed_from_u64(42));
    let s = world.floors[0]
        .shafts
        .iter()
        .find(|s| s.end == maze::StairEnd::Lower)
        .unwrap()
        .shaft;
    let d = s.dir;
    let y = s.y as i32;
    // Entry room cell -> foot opening -> foot landing -> steps -> top
    // landing -> (cross) top opening -> exit room cell, and back.
    let entry = (s.foot_col() as i32 - 2 * d, y);
    let exit = (s.top_col() as i32 + 2 * d, y);
    let mut pos = (0usize, entry.0, entry.1);
    let mut transitions = 0;
    for _ in 0..s.len + 8 {
        if pos == (1, exit.0, exit.1) {
            break;
        }
        world.current_floor = pos.0;
        let next = world
            .resolve_move(pos.1, pos.2, d, 0)
            .expect("ascent blocked on the staircase");
        if next.0 != pos.0 {
            transitions += 1;
        }
        pos = next;
    }
    assert_eq!(pos, (1, exit.0, exit.1), "did not arrive at the upper exit");
    assert_eq!(transitions, 1, "ascent must cross floors exactly once");
    for _ in 0..s.len + 8 {
        if pos == (0, entry.0, entry.1) {
            break;
        }
        world.current_floor = pos.0;
        let next = world
            .resolve_move(pos.1, pos.2, -d, 0)
            .expect("descent blocked on the staircase");
        if next.0 != pos.0 {
            transitions += 1;
        }
        pos = next;
    }
    assert_eq!(
        pos,
        (0, entry.0, entry.1),
        "round trip did not return to start"
    );
    assert_eq!(transitions, 2, "round trip must cross floors exactly twice");
}

/// Issue #12 oracle: a closed door planted on the upper floor's shaft
/// exit cell blocks the modern-mode crossing exactly as it blocks a
/// classic step — `resolve_move` only crosses when the target is
/// walkable on the neighbour floor, so the World wrapper cannot route
/// around the door. Removing the door restores the crossing (control).
#[test]
fn modern_mode_cannot_cross_through_a_door_planted_at_a_shaft_exit() {
    let mut world = game::World::new(2, 25, 19, &mut StdRng::seed_from_u64(42));
    // Issue #55: World::new now starts on the top floor; this oracle
    // drives the ground floor's staircase, so pin the floor.
    world.current_floor = 0;
    let s = world.floors[0]
        .shafts
        .iter()
        .find(|s| s.end == maze::StairEnd::Lower)
        .unwrap()
        .shaft;
    let exit = (s.top_col() as i32 + s.dir, s.y as i32);
    world.floors[1]
        .map
        .set(exit.0 as usize, exit.1 as usize, TILE_DOOR_FUSUMA);
    let step = 3.5 / 30.0;
    let mut player = player::Player::new(s.foot_col() as f64 + 0.5, s.y as f64 + 0.5);
    player.set_mode(player::PlayerMode::Modern);
    for _ in 0..300 {
        world.free_move_axis(&mut player, s.dir as f64 * step, 0.0);
    }
    assert_eq!(
        world.current_floor, 0,
        "modern mode crossed through a closed door at the shaft exit"
    );
    assert!(
        (player.camera.x - (s.top_col() as f64 + 0.5)) * s.dir as f64 <= 1.0,
        "player should be stopped at the top landing: x={}",
        player.camera.x
    );
    // Control: with the door removed, the same drive crosses.
    world.floors[1]
        .map
        .set(exit.0 as usize, exit.1 as usize, TILE_EMPTY);
    for _ in 0..300 {
        if world.current_floor == 1 {
            break;
        }
        world.free_move_axis(&mut player, s.dir as f64 * step, 0.0);
    }
    assert_eq!(
        world.current_floor, 1,
        "crossing should work once the exit is open"
    );
}

/// Issue #12 oracle: the staircase crossing is vetted with
/// `Player::can_stand_at` before the floor switch commits. Driving up
/// the shaft hugging the south edge of the north row (centre 0.1 from
/// the row boundary), the clamped destination just inside the exit
/// tile is NOT standable on the upper floor — the exit's perpendicular
/// neighbour tile there is a wall — so the crossing must be refused
/// outright. Without the vet, the retry's creep fractions could edge
/// the player through diagonally and keep the switched floor with the
/// centre still inside the landing tile.
#[test]
fn modern_mode_crossing_is_vetted_when_the_exit_is_edge_blocked() {
    let mut world = game::World::new(2, 25, 19, &mut StdRng::seed_from_u64(42));
    world.current_floor = 0; // ground-floor oracle (Issue #55 note above)

    let s = world.floors[0]
        .shafts
        .iter()
        .find(|s| s.end == maze::StairEnd::Lower)
        .unwrap()
        .shaft;
    let step = 3.5 / 30.0;
    let mut player = player::Player::new(s.foot_col() as f64 + 0.5, s.y as f64 + 0.5);
    player.set_mode(player::PlayerMode::Modern);
    player.camera.y = s.y as f64 + 0.9;
    for _ in 0..300 {
        world.free_move_axis(&mut player, s.dir as f64 * step, 0.0);
    }
    assert!(
        player.camera.x > s.top_col() as f64,
        "player should have reached the top landing: x={}",
        player.camera.x
    );
    assert_eq!(
        world.current_floor, 0,
        "crossing must be refused when the clamped destination is not standable"
    );
    assert!(
        player.camera.x < s.top_col() as f64 + 1.0,
        "player centre must stay inside the landing tile: x={}",
        player.camera.x
    );
}

/// Issue #12 oracle: the crossing clamp's Y branches. Generated
/// staircases only run along X, so this builds a synthetic two-floor
/// world whose shaft exit is reached by a vertical step (a geometry
/// `resolve_move` approves even though the generator never emits it)
/// and asserts the floor switch coincides with the player's centre
/// entering the exit tile, in both vertical directions.
#[test]
fn modern_mode_vertical_crossing_switches_at_the_centre_boundary() {
    fn vertical_exit_world(north: bool) -> (game::World, player::Player, f64) {
        let shaft_y = if north { 2 } else { 3 };
        let shaft = maze::Shaft {
            x: 2,
            y: shaft_y,
            len: 1,
            dir: 1,
        };
        let mut lower = nobiscuit_map::NobiscuitMap::new(7, 7);
        let mut upper = nobiscuit_map::NobiscuitMap::new(7, 7);
        for cy in shaft_y..=shaft_y + 1 {
            for cx in 2..=4 {
                lower.set(cx, cy, TILE_STAIRS_UP);
                upper.set(cx, cy, TILE_STAIRS_DOWN);
            }
        }
        let exit = if north { (3, 1) } else { (3, 5) };
        upper.set(exit.0, exit.1, TILE_EMPTY);
        let kinds = || std::rc::Rc::new(vec![tiles::FloorKind::Wood; 49]);
        let world = game::World {
            floors: vec![
                game::Floor {
                    map: lower,
                    sprites: vec![],
                    floor_kinds: kinds(),
                    rooms: vec![],
                    torus: false,
                    shafts: vec![maze::ShaftOnFloor {
                        shaft,
                        end: maze::StairEnd::Lower,
                        boundary: 0,
                    }],
                },
                game::Floor {
                    map: upper,
                    sprites: vec![],
                    floor_kinds: kinds(),
                    rooms: vec![],
                    torus: false,
                    shafts: vec![maze::ShaftOnFloor {
                        shaft,
                        end: maze::StairEnd::Upper,
                        boundary: 0,
                    }],
                },
            ],
            current_floor: 0,
            spawn: (1, 1),
        };
        let start_y = if north { 2.5 } else { 4.5 };
        let mut player = player::Player::new(3.5, start_y);
        player.set_mode(player::PlayerMode::Modern);
        (world, player, if north { -1.0 } else { 1.0 })
    }

    for north in [true, false] {
        let (mut world, mut player, d) = vertical_exit_world(north);
        let step = 3.5 / 30.0;
        for _ in 0..60 {
            if world.current_floor == 1 {
                break;
            }
            world.free_move_axis(&mut player, 0.0, d * step);
        }
        assert_eq!(
            world.current_floor, 1,
            "vertical crossing did not happen (north={north})"
        );
        let exit = if north { (3, 1) } else { (3, 5) };
        assert_eq!(
            player.grid_pos(),
            exit,
            "floor switched before the player's centre entered the exit tile (north={north})"
        );
        if north {
            assert!(
                player.camera.y < 2.0 && player.camera.y > 1.9,
                "centre should sit just inside the exit tile: y={}",
                player.camera.y
            );
        } else {
            assert!(
                player.camera.y > 5.0 && player.camera.y < 5.1,
                "centre should sit just inside the exit tile: y={}",
                player.camera.y
            );
        }
    }
}

/// Issue #12 oracle: modern (free) movement climbs a real staircase and
/// comes back down through `World::free_move_axis` — the same
/// position-driven floor rule as classic grid steps, driven here in
/// small continuous frames from the foot landing to the upper exit and
/// back. Sideways pressure inside the shaft must not leak through the
/// shaft's side wall onto the other floor.
#[test]
fn modern_mode_climbs_staircase_and_comes_back() {
    let mut world = game::World::new(2, 25, 19, &mut StdRng::seed_from_u64(42));
    world.current_floor = 0; // ground-floor oracle (Issue #55 note above)

    let s = world.floors[0]
        .shafts
        .iter()
        .find(|s| s.end == maze::StairEnd::Lower)
        .unwrap()
        .shaft;
    let d = s.dir as f64;
    // One frame of free movement at 30 fps.
    let step = 3.5 / 30.0;
    let mut player = player::Player::new(s.foot_col() as f64 + 0.5, s.y as f64 + 0.5);
    player.set_mode(player::PlayerMode::Modern);
    player.camera.angle = if s.dir >= 0 {
        0.0
    } else {
        std::f64::consts::PI
    };

    // Sideways inside the shaft: the inter-band wall row blocks on both
    // floors — no crossing, no penetration.
    for _ in 0..10 {
        world.free_move_axis(&mut player, 0.0, -step);
    }
    assert_eq!(
        world.current_floor, 0,
        "side wall inside shaft leaked floors"
    );
    assert!(
        player.camera.y >= s.y as f64 + 0.25 - step,
        "player penetrated the shaft side wall: y={}",
        player.camera.y
    );

    // Climb: drive along the ascent until the floor switches, then a
    // little further into the upper exit room.
    for _ in 0..300 {
        if world.current_floor == 1 {
            break;
        }
        world.free_move_axis(&mut player, d * step, 0.0);
    }
    assert_eq!(
        world.current_floor, 1,
        "modern mode did not climb the staircase"
    );
    // The floor switch must coincide with the player's centre entering
    // the exit tile, as a classic step does — not while the centre is
    // still inside the top landing tile.
    assert_eq!(
        player.grid_pos(),
        (s.top_col() as i32 + s.dir, s.y as i32),
        "floor switched before the player's centre entered the exit tile"
    );
    for _ in 0..10 {
        world.free_move_axis(&mut player, d * step, 0.0);
    }
    assert!(
        (player.camera.x - (s.top_col() as f64 + 0.5)) * d > 0.5,
        "player should be past the top landing after crossing: x={}",
        player.camera.x
    );

    // Turn around and descend the same staircase.
    player.camera.angle += std::f64::consts::PI;
    for _ in 0..300 {
        if world.current_floor == 0 {
            break;
        }
        world.free_move_axis(&mut player, -d * step, 0.0);
    }
    assert_eq!(
        world.current_floor, 0,
        "modern mode did not descend the staircase"
    );
    assert_eq!(
        player.grid_pos(),
        (s.foot_col() as i32 - s.dir, s.y as i32),
        "floor switched before the player's centre entered the entry tile"
    );
    for _ in 0..10 {
        world.free_move_axis(&mut player, -d * step, 0.0);
    }
    assert!(
        (player.camera.x - (s.foot_col() as f64 + 0.5)) * d < -0.5,
        "player should be back past the foot landing after descending: x={}",
        player.camera.x
    );
}

#[test]
fn resolve_move_never_crosses_a_plain_wall() {
    // No first-match landing, no EMPTY fallback: a step into a wall away
    // from any staircase is simply blocked, even with a floor above.
    // (Issue #55: World::new starts on the top floor now; this oracle
    // resolves moves on the ground floor, so pin the floor.)
    let mut world = game::World::new(3, 31, 25, &mut StdRng::seed_from_u64(42));
    world.current_floor = 0;
    assert_eq!(world.resolve_move(1, 1, 0, -1), None);
    assert_eq!(world.resolve_move(1, 1, -1, 0), None);
    // Beside a staircase: stepping sideways out of the shaft's north row
    // hits the inter-band wall row on BOTH floors, so it must block too
    // (no leak through the shaft's side wall).
    let s = world.floors[0]
        .shafts
        .iter()
        .find(|s| s.end == maze::StairEnd::Lower)
        .unwrap()
        .shaft;
    let mid_x = s.foot_col() as i32 + s.dir * 2;
    assert_eq!(world.resolve_move(mid_x, s.y as i32, 0, -1), None);
    // ...while stepping along the south row inside the shaft is a plain
    // same-floor move, not a crossing.
    assert_eq!(
        world.resolve_move(mid_x, s.y as i32, 0, 1),
        Some((0, mid_x, s.y as i32 + 1))
    );
    // One-floor worlds have no staircase at all (Issue #55
    // adaptation: the old guard leaned on the abolished goal
    // template's virtual shaft). Every step off the single floor is
    // either a torus wrap or a wall — never a crossing to floor -1.
    let one = game::World::new(1, 15, 13, &mut StdRng::seed_from_u64(42));
    assert!(one.floors[0].shafts.is_empty());
    let (sx, sy) = one.spawn;
    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        if let Some((f, _, _)) = one.resolve_move(sx as i32, sy as i32, dx, dy) {
            assert_eq!(f, 0, "one-floor world crossed floors");
        }
    }
}

#[test]
fn whole_world_is_one_connected_space_via_staircases() {
    // BFS over (floor, x, y) driven by the REAL World::resolve_move —
    // not a re-implementation of its rule — so a divergence in the game
    // code fails here. Doors are pre-opened in the maps because they
    // auto-open when the player is adjacent in the real game, and
    // resolve_move (correctly) treats a closed door as solid. Every
    // walkable cell of every floor must be reached from the ground-floor
    // spawn; the staircases are the only way between floors, so this
    // fails if any shaft is sealed or any plan shape disconnects.
    let tiers: &[(&[u64], usize, usize, usize)] = &[
        (&[0, 3, 42], 25, 19, 2),
        (&[0, 3, 42], 31, 25, 3),
        (&[0, 42], 51, 41, 5),
        (&[42], 121, 91, 12),
    ];
    for &(seeds, w, h, floors) in tiers {
        for &seed in seeds {
            let mut world = game::World::new(floors, w, h, &mut StdRng::seed_from_u64(seed));
            for floor in &mut world.floors {
                for yy in 0..floor.map.height() {
                    for xx in 0..floor.map.width() {
                        if floor.map.get(xx as i32, yy as i32).is_some_and(door) {
                            floor.map.set(xx, yy, TILE_EMPTY);
                        }
                    }
                }
            }
            let mut seen: HashSet<(usize, i32, i32)> = HashSet::new();
            let mut q = VecDeque::from([(0usize, 1i32, 1i32)]);
            seen.insert((0, 1, 1));
            while let Some((f, x, y)) = q.pop_front() {
                world.current_floor = f;
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    if let Some(n) = world.resolve_move(x, y, dx, dy) {
                        if seen.insert(n) {
                            q.push_back(n);
                        }
                    }
                }
            }
            for (f, floor) in world.floors.iter().enumerate() {
                for yy in 0..floor.map.height() {
                    for xx in 0..floor.map.width() {
                        if !floor.map.is_solid(xx as i32, yy as i32) {
                            assert!(
                                seen.contains(&(f, xx as i32, yy as i32)),
                                "unreachable cell floor={f} ({xx},{yy}) seed={seed} {w}x{h}x{floors}"
                            );
                        }
                    }
                }
            }
        }
    }
}

/// Issue #55, one-floor world (adapted from
/// `one_floor_start_reaches_goal_without_crossing_void`): there is
/// no goal floor and no VOID — the single floor is an ordinary
/// house, the player spawns in its start bedroom, and the garagara
/// sprite is reachable from the spawn within the same floor.
#[test]
fn one_floor_world_start_and_garagara_share_the_house() {
    let world = game::World::new(1, 15, 13, &mut StdRng::seed_from_u64(42));
    assert_eq!(world.current_floor, 0);
    let (x, y) = world.start_position();
    let map = world.current_map();
    assert!(!map.is_solid(x as i32, y as i32));
    assert!(
        !cells(map).contains(&TILE_VOID),
        "VOID leaked into a generated floor"
    );
    let regions = labels(map, true);
    let start = regions[y as usize * 15 + x as usize];
    assert_ne!(start, usize::MAX);
    let garagara = world
        .current_sprites()
        .iter()
        .find(|s| s.sprite_type == game::SPRITE_GARAGARA)
        .expect("one-floor world has no garagara");
    assert_eq!(
        regions[garagara.y as usize * 15 + garagara.x as usize],
        start,
        "garagara not reachable from the spawn"
    );
    for sprite in world.current_sprites() {
        assert_eq!(regions[sprite.y as usize * 15 + sprite.x as usize], start);
    }
}

#[test]
fn every_region_has_a_door_entrance() {
    // Absolute rule (kako, 2026-12-28): openings are type-consistent and
    // no room's only entrance is a window. Windows may only appear as
    // extra connections on top of a door.
    samples(|m, _, seed, w, h| {
        let l = labels(m, false);
        let mut regions: HashSet<usize> =
            l.iter().copied().filter(|&id| id != usize::MAX).collect();
        let mut with_door: HashSet<usize> = HashSet::new();
        for (a, b, t, _, _) in links(m) {
            regions.insert(a);
            regions.insert(b);
            if door(t) {
                with_door.insert(a);
                with_door.insert(b);
            }
        }
        for id in regions {
            assert!(
                with_door.contains(&id),
                "region {id} has no door seed={seed} {w}x{h}"
            );
        }
    });
}

#[test]
fn roles_present_and_doors_follow_roles() {
    use maze::RoomRole;
    for seed in 0..40 {
        for &(w, h) in &[(31, 25), (61, 45)] {
            let (m, rooms) = maze::generate_maze(w, h, &mut StdRng::seed_from_u64(seed));
            let count = |role: RoomRole| rooms.iter().filter(|r| r.role == role).count();
            assert_eq!(count(RoomRole::Genkan), 1, "seed={seed} {w}x{h}");
            // Issue #58: living rooms may multiply (same-role runs),
            // so this is >= 1 since #58; it asserted == 1 before.
            assert!(count(RoomRole::Living) >= 1, "seed={seed} {w}x{h}");
            assert!(count(RoomRole::Toilet) >= 1, "seed={seed} {w}x{h}");
            assert!(count(RoomRole::Bath) >= 1, "seed={seed} {w}x{h}");
            assert!(count(RoomRole::Kitchen) >= 1, "seed={seed} {w}x{h}");
            // A genkan door must appear (spawn room opens through it), and
            // toilet doors must serve the water rooms: check via links and
            // the closed-opening region labels.
            let l = labels(&m, false);
            let role_at = |label: usize| {
                rooms
                    .iter()
                    .find(|r| l[r.y * w + r.x] == label)
                    .map(|r| r.role)
            };
            let mut saw_genkan_door = false;
            for (a, b, t, _, _) in links(&m) {
                let roles = [role_at(a), role_at(b)];
                let expected = if roles.contains(&Some(RoomRole::Genkan)) {
                    TILE_DOOR_GENKAN
                } else if roles
                    .iter()
                    .any(|r| matches!(r, Some(RoomRole::Toilet) | Some(RoomRole::Bath)))
                {
                    TILE_DOOR_TOILET
                } else if roles.contains(&Some(RoomRole::Kitchen)) {
                    TILE_DOOR_KITCHEN
                } else {
                    // Includes corridor-facing doors: the corridor side
                    // contributes no role (role_at is None), so the room
                    // side's role alone decides — bedroom/living/corridor
                    // pairs fall through to fusuma here.
                    TILE_DOOR_FUSUMA
                };
                if door(t) {
                    assert_eq!(
                        t, expected,
                        "door type mismatch seed={seed} {w}x{h} roles={roles:?}"
                    );
                }
                if t == TILE_DOOR_GENKAN {
                    saw_genkan_door = true;
                }
                if t == TILE_WINDOW_PASS {
                    // Windows only between living/bedroom space (or corridor).
                    for r in roles.iter().flatten() {
                        assert!(
                            matches!(r, RoomRole::Living | RoomRole::Bedroom),
                            "window into {r:?} seed={seed} {w}x{h}"
                        );
                    }
                }
            }
            assert!(saw_genkan_door, "no genkan door seed={seed} {w}x{h}");
        }
    }
}

#[test]
fn release_mode_connectivity_over_many_seeds() {
    // Run under `cargo test --release`, this exercises the generator
    // compiled without debug assertions — the same code path release
    // builds ship. The oracle is the independent label flood fill above,
    // not the generator's own connectivity check. generate_floor itself
    // verifies connectivity in all build modes and regenerates on
    // failure (#38).
    for seed in 0..60 {
        for &(w, h) in &[(15, 13), (31, 25), (61, 45), (121, 91)] {
            for floor in 0..3 {
                let m = maze::generate_floor(w, h, floor, 3, &mut StdRng::seed_from_u64(seed));
                let l = labels(&m, true);
                // Every floor is an ordinary floor (Issue #55
                // adaptation: the top floor is no longer the goal
                // template entered by its down-stair), so (1,1) is a
                // valid flood seed on all of them.
                let start = l[w + 1];
                assert_ne!(start, usize::MAX, "spawn sealed seed={seed} {w}x{h}");
                assert!(
                    l.iter()
                        .filter(|&&id| id != usize::MAX)
                        .all(|&id| id == start),
                    "disconnected floor seed={seed} {w}x{h} floor={floor}"
                );
            }
        }
    }
}

#[test]
fn decorative_shoji_form_runs_not_scatter() {
    // Decorative shoji must appear as runs of >= 2 along a wall (one
    // continuous unit), never as isolated single cells, and decorative
    // glass windows must not appear on interior walls at all.
    samples(|m, _, seed, w, h| {
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let t = m.get(x as i32, y as i32).unwrap();
                assert_ne!(t, TILE_WINDOW, "interior glass window seed={seed} {w}x{h}");
                if t == TILE_SHOJI {
                    let run = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                        .iter()
                        .any(|&(dx, dy)| m.get(x as i32 + dx, y as i32 + dy) == Some(TILE_SHOJI));
                    assert!(run, "isolated shoji at {x},{y} seed={seed} {w}x{h}");
                }
            }
        }
    });
}

/// Issue #42: biscuit totals taper with world size. The per-floor count
/// is BISCUIT_COUNT_FACTOR * sqrt(empty cells), capped at the old flat
/// 1/3 density, so seed-42 totals land near the guidelines (re-based
/// by Issue #55 to 140 / 270 / 750 / 1,900 / 4,300 — see the table
/// comment) instead of growing linearly. Exact totals are pinned for
/// seed 42 (generation is deterministic); each must also sit within
/// 15% of its guideline, and the biscuit share of empty cells must
/// strictly shrink from tier to tier.
#[test]
fn biscuit_totals_taper_with_world_size() {
    // (spins, guideline total, exact seed-42 total).
    // The guidelines were Issue #42's (85 / 200 / 600 / 1,600 /
    // 3,700) until Issue #55 re-based them: the top floor used to be
    // the goal template — a corridor and one room with the minimum
    // biscuit clamp — and is now a full generated floor, so every
    // multi-floor tier gains roughly one floor's worth of biscuits
    // and the single-floor tier is a whole house (103 empty cells,
    // exercising the 1/3 cap rather than the minimum clamp). The
    // per-floor formula is unchanged, and the guard that matters —
    // the biscuit share of empty cells strictly shrinking from tier
    // to tier — is asserted below exactly as before. Earlier
    // re-measurements: #44 (+1/+1/+2 on the largest tiers; seam
    // openings and stream shift), #45 (spins=5 −2, largest tiers
    // +28/+10; anomaly rolls), #47 (block formation stream shift),
    // #54 (spins=11 +1, spins=16 −1; extra kitchens never open
    // through a window). The exact totals below were measured on
    // the merged #54 + #55 stream (on the #55-only stream spins=16
    // read 4,335; the merged stream's extra kitchens move it +1).
    // Issue #58 moves only spins=16, by +1: a role-run conversion
    // on one of seed 42's twelve floors changes an opening there,
    // adding an empty tile (and with it one biscuit). The other
    // tiers are unchanged on the shipped stream.
    let tiers: [(u32, usize, usize); 6] = [
        (1, 35, 34),
        (3, 140, 139),
        (5, 270, 270),
        (8, 750, 758),
        (11, 1900, 1913),
        (16, 4300, 4337),
    ];
    let mut densities: Vec<f64> = Vec::new();
    for (spins, guideline, exact) in tiers {
        let p = game::maze_params_from_spins(spins);
        let world = game::World::new(
            p.num_floors,
            p.width,
            p.height,
            &mut StdRng::seed_from_u64(42),
        );
        let mut biscuits = 0usize;
        let mut empties = 0usize;
        for f in &world.floors {
            biscuits += f
                .sprites
                .iter()
                .filter(|s| s.sprite_type == game::SPRITE_BISCUIT)
                .count();
            for y in 0..f.map.height() {
                for x in 0..f.map.width() {
                    if f.map.get(x as i32, y as i32) == Some(TILE_EMPTY) {
                        empties += 1;
                    }
                }
            }
        }
        assert_eq!(
            biscuits, exact,
            "spins={spins} seed-42 biscuit total changed (guideline {guideline})"
        );
        let guideline = guideline as f64;
        assert!(
            (biscuits as f64 - guideline).abs() <= guideline * 0.15,
            "spins={spins} total {biscuits} is more than 15% off guideline {guideline}"
        );
        densities.push(biscuits as f64 / empties as f64);
    }
    for pair in densities.windows(2) {
        assert!(
            pair[0] > pair[1],
            "density must taper monotonically across tiers: {densities:?}"
        );
    }
}

/// Issue #42: the reveal flash fires only on every 5th pickup and
/// lasts 0.75 s; each biscuit restores 0.30 hunger; the paid M-key
/// minimap keeps its old behaviour (3 s, 0.03 hunger cost). The values
/// are asserted as literals on purpose: comparing against the
/// BISCUIT_* constants themselves would let a constant edit (e.g.
/// restore back to the old 0.15) pass the suite silently.
#[test]
fn biscuit_pickup_reveal_cadence_and_hunger_restore() {
    let m = scene(&[], false);
    let sprites: Vec<termray::Sprite> = (2..=7)
        .map(|x| termray::Sprite {
            x: x as f64 + 0.5,
            y: 4.5,
            sprite_type: game::SPRITE_BISCUIT,
        })
        .collect();
    let mut world = game::World {
        floors: vec![game::Floor {
            map: m,
            sprites,
            floor_kinds: std::rc::Rc::new(vec![tiles::FloorKind::Tatami; 13 * 9]),
            rooms: vec![],
            torus: false,
            shafts: vec![],
        }],
        current_floor: 0,
        spawn: (1, 1),
    };
    let mut state = game::GameState::new();
    assert!(!state.debug_mode, "test requires normal (non-debug) mode");
    for n in 1..=6u32 {
        state.hunger = 0.1;
        state.update(&mut world, n as f64 + 1.5, 4.5, 0.0);
        assert_eq!(state.biscuits_eaten, n, "pickup {n} not registered");
        assert!(
            (state.hunger - (0.1 + 0.30)).abs() < 1e-9,
            "pickup {n} restored {}, expected 0.30",
            state.hunger - 0.1
        );
        if n == 5 {
            assert!(
                state.minimap_reveal_all,
                "pickup {n} must flash the full map"
            );
            assert!(state.show_minimap);
            assert!(
                (state.minimap_timer - 0.75).abs() < 1e-9,
                "flash lasts {}, expected 0.75",
                state.minimap_timer
            );
            // Let the flash expire before the next pickup.
            state.update(&mut world, 11.5, 1.5, 1.0);
            assert!(!state.minimap_reveal_all && !state.show_minimap);
        } else {
            assert!(
                !state.minimap_reveal_all && !state.show_minimap,
                "pickup {n} must not reveal the map"
            );
        }
    }
    // M-key minimap is unchanged: 3 s display at a 0.03 hunger cost.
    state.hunger = 0.5;
    state.activate_minimap();
    assert!(state.show_minimap && !state.minimap_reveal_all);
    assert!((state.minimap_timer - 3.0).abs() < 1e-9);
    assert!((state.hunger - 0.47).abs() < 1e-9);
}

/// Issue #42: the reveal flash must never shorten a longer display
/// already running. With the paid M-key minimap up (3 s), the 5th
/// biscuit still turns the full-map reveal on, but the timer stays at
/// 3 s — the flash takes the max, it does not overwrite.
#[test]
fn biscuit_flash_never_shortens_m_key_minimap() {
    let m = scene(&[], false);
    let sprites: Vec<termray::Sprite> = (2..=6)
        .map(|x| termray::Sprite {
            x: x as f64 + 0.5,
            y: 4.5,
            sprite_type: game::SPRITE_BISCUIT,
        })
        .collect();
    let mut world = game::World {
        floors: vec![game::Floor {
            map: m,
            sprites,
            floor_kinds: std::rc::Rc::new(vec![tiles::FloorKind::Tatami; 13 * 9]),
            rooms: vec![],
            torus: false,
            shafts: vec![],
        }],
        current_floor: 0,
        spawn: (1, 1),
    };
    let mut state = game::GameState::new();
    assert!(!state.debug_mode, "test requires normal (non-debug) mode");
    // Eat 4 biscuits: no flash yet.
    for n in 1..=4u32 {
        state.update(&mut world, n as f64 + 1.5, 4.5, 0.0);
        assert_eq!(state.biscuits_eaten, n);
        assert!(!state.minimap_reveal_all && !state.show_minimap);
    }
    // Bring up the M-key minimap, then eat the 5th biscuit.
    state.hunger = 0.5;
    state.activate_minimap();
    assert!(state.show_minimap && !state.minimap_reveal_all);
    assert!((state.minimap_timer - 3.0).abs() < 1e-9);
    state.update(&mut world, 6.5, 4.5, 0.0);
    assert_eq!(state.biscuits_eaten, 5);
    assert!(
        state.minimap_reveal_all,
        "5th pickup must turn the full-map reveal on"
    );
    assert!(
        (state.minimap_timer - 3.0).abs() < 1e-9,
        "flash must not shorten the M-key display: timer is {}",
        state.minimap_timer
    );
}

/// Issue #42: the reveal rule's expected duty cycle. At the maximum
/// biscuit density (1/3 of empty cells — the formula's cap on normal
/// floors) and the classic move speed of 4 tiles/s, pickups average
/// one per (3 tiles / 4 tiles/s) = 0.75 s of walking, so the expected
/// revealed share of walking time stays below the 25% ceiling the
/// issue sets.
#[test]
fn biscuit_reveal_duty_cycle_stays_below_ceiling() {
    let flash_seconds_per_pickup =
        game::MINIMAP_BISCUIT_DURATION / game::BISCUIT_REVEAL_EVERY as f64;
    // Seconds of walking between pickups at the cap density: one
    // biscuit per 3 tiles, covered at the classic 4 tiles/s. (This
    // 0.75 is the pickup interval; it is numerically equal to the
    // flash duration by coincidence, not by definition.)
    let min_seconds_per_pickup = 3.0 / 4.0;
    let expected_duty = flash_seconds_per_pickup / min_seconds_per_pickup;
    assert!(
        expected_duty < 0.25,
        "expected revealed share of walking time is {expected_duty:.2}"
    );
}

#[test]
fn resolve_move_wraps_on_torus_floors() {
    // Issue #44: a classic grid step off one edge of a torus floor
    // lands on the opposite edge cell; a wall there still blocks, and
    // a non-torus floor keeps the old hard edge.
    let mut m = NobiscuitMap::new(9, 7);
    for y in 0..7 {
        for x in 0..9 {
            m.set(x, y, TILE_EMPTY);
        }
    }
    let kinds = || std::rc::Rc::new(vec![tiles::FloorKind::Tatami; 9 * 7]);
    let world = game::World {
        floors: vec![game::Floor {
            map: m,
            sprites: vec![],
            floor_kinds: kinds(),
            rooms: vec![],
            shafts: vec![],
            torus: true,
        }],
        current_floor: 0,
        spawn: (1, 1),
    };
    assert_eq!(world.resolve_move(8, 3, 1, 0), Some((0, 0, 3)), "east wrap");
    assert_eq!(
        world.resolve_move(0, 3, -1, 0),
        Some((0, 8, 3)),
        "west wrap"
    );
    assert_eq!(
        world.resolve_move(3, 0, 0, -1),
        Some((0, 3, 6)),
        "north wrap"
    );
    assert_eq!(
        world.resolve_move(3, 6, 0, 1),
        Some((0, 3, 0)),
        "south wrap"
    );

    // A wall on the far side of the seam blocks the wrapped step.
    let mut walled = NobiscuitMap::new(9, 7);
    for y in 0..7 {
        for x in 0..9 {
            walled.set(x, y, TILE_EMPTY);
        }
    }
    walled.set(0, 3, TILE_WALL);
    let world = game::World {
        floors: vec![game::Floor {
            map: walled,
            sprites: vec![],
            floor_kinds: kinds(),
            rooms: vec![],
            shafts: vec![],
            torus: true,
        }],
        current_floor: 0,
        spawn: (1, 1),
    };
    assert_eq!(world.resolve_move(8, 3, 1, 0), None, "wall across the seam");

    // The same open map without the torus flag: edges are hard.
    let mut m = NobiscuitMap::new(9, 7);
    for y in 0..7 {
        for x in 0..9 {
            m.set(x, y, TILE_EMPTY);
        }
    }
    let world = game::World {
        floors: vec![game::Floor {
            map: m,
            sprites: vec![],
            floor_kinds: kinds(),
            rooms: vec![],
            shafts: vec![],
            torus: false,
        }],
        current_floor: 0,
        spawn: (1, 1),
    };
    assert_eq!(world.resolve_move(8, 3, 1, 0), None);
    assert_eq!(world.resolve_move(0, 3, -1, 0), None);
    assert_eq!(world.resolve_move(3, 0, 0, -1), None);
}

#[test]
fn generated_worlds_wrap_and_stay_connected_on_the_torus() {
    // Issue #44 + #55: in a generated world EVERY floor is flagged
    // torus (the goal floor's exemption was abolished with the
    // template), and an independent wrap-aware flood fill (not the
    // generator's own) reaches every passable cell of each floor.
    let passable =
        |t: u8| t == TILE_EMPTY || t == TILE_STAIRS_UP || t == TILE_STAIRS_DOWN || opening(t);
    for seed in [0u64, 1, 42] {
        for spins in [3u32, 5, 8] {
            let p = game::maze_params_from_spins(spins);
            let world = game::World::new(
                p.num_floors,
                p.width,
                p.height,
                &mut StdRng::seed_from_u64(seed),
            );
            let (w, h) = (p.width, p.height);
            for (i, f) in world.floors.iter().enumerate() {
                assert!(f.torus, "floor {i} torus flag seed={seed} spins={spins}");
                // Wrap-aware flood fill from the spawn cell.
                let mut seen = vec![false; w * h];
                let mut q = VecDeque::from([(1usize, 1usize)]);
                seen[w + 1] = true;
                while let Some((x, y)) = q.pop_front() {
                    for (dx, dy) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
                        let nx = (x as i32 + dx).rem_euclid(w as i32) as usize;
                        let ny = (y as i32 + dy).rem_euclid(h as i32) as usize;
                        if !seen[ny * w + nx] && passable(f.map.get(nx as i32, ny as i32).unwrap())
                        {
                            seen[ny * w + nx] = true;
                            q.push_back((nx, ny));
                        }
                    }
                }
                for y in 0..h {
                    for x in 0..w {
                        let t = f.map.get(x as i32, y as i32).unwrap();
                        assert!(
                            !passable(t) || seen[y * w + x],
                            "unreached passable cell ({x},{y}) tile={t} floor={i} seed={seed} spins={spins}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn minimap_marker_wraps_to_the_opposite_edge() {
    // Issue #44: with wrapping on, a player position one map width
    // past the east edge renders exactly like the position at the
    // west edge — the marker reappears on the opposite side.
    let mut m = NobiscuitMap::new(9, 7);
    for y in 0..7 {
        for x in 0..9 {
            m.set(x, y, TILE_EMPTY);
        }
    }
    let render = |px: f64| {
        let mut fb = Framebuffer::new(60, 30);
        minimap::render_minimap(&mut fb, &m, px, 3.5, 0.0, &[], true, true, false);
        fb
    };
    let at_west = render(0.5);
    let past_east = render(9.5);
    for y in 0..30 {
        for x in 0..60 {
            let a = at_west.get_pixel(x, y);
            let b = past_east.get_pixel(x, y);
            assert_eq!(
                (a.r, a.g, a.b),
                (b.r, b.g, b.b),
                "minimap differs at pixel ({x},{y})"
            );
        }
    }
}

#[test]
fn modern_free_movement_wraps_across_the_seam() {
    // Issue #44: modern free movement crosses the seam through the
    // wrapped collision view, and the position canonicalises to the
    // opposite edge (the player loop in main.rs sets wrap_dims from
    // the world each frame; advance() does the folding).
    let mut m = NobiscuitMap::new(9, 7);
    for y in 0..7 {
        for x in 0..9 {
            m.set(x, y, TILE_EMPTY);
        }
    }
    let mut world = game::World {
        floors: vec![game::Floor {
            map: m,
            sprites: vec![],
            floor_kinds: std::rc::Rc::new(vec![tiles::FloorKind::Tatami; 9 * 7]),
            rooms: vec![],
            shafts: vec![],
            torus: true,
        }],
        current_floor: 0,
        spawn: (1, 1),
    };
    let heights = heights::NobiscuitHeightMap::new(vec![], 9, 7);
    let mut p = player::Player::new(1.5, 3.5);
    p.set_mode(player::PlayerMode::Modern);
    p.wrap_dims = world.torus_dims();
    p.camera.angle = std::f64::consts::PI; // face west
    // Walk west across the seam: 1.5 -> 0.5 (inside cell 0) -> wrap.
    for _ in 0..8 {
        world.free_move_axis(&mut p, -0.3, 0.0);
        p.advance(0.016, &heights);
    }
    assert!(
        p.camera.x > 7.0 && p.camera.x < 9.0,
        "expected the position to wrap to the east edge, got x={}",
        p.camera.x
    );
    assert_eq!(p.grid_pos().0, p.camera.x.floor() as i32);
    // And back east across the same seam.
    p.camera.angle = 0.0;
    for _ in 0..8 {
        world.free_move_axis(&mut p, 0.3, 0.0);
        p.advance(0.016, &heights);
    }
    assert!(
        p.camera.x > 0.0 && p.camera.x < 2.0,
        "expected the position to wrap back to the west edge, got x={}",
        p.camera.x
    );
}

/// Issue #55: exactly one garagara exists in a generated world. It
/// stands in a bedroom-role room that is NOT the start room, while
/// the player spawns in a bedroom on the top floor (current_floor
/// starts there, start_position is that room's centre). The start
/// room itself holds no garagara — returning there does nothing.
#[test]
fn garagara_sits_in_a_secret_bedroom() {
    use maze::RoomRole;
    for seed in [0u64, 1, 3, 7, 42, 99] {
        for spins in [1u32, 3, 5, 8] {
            let p = game::maze_params_from_spins(spins);
            let world = game::World::new(
                p.num_floors,
                p.width,
                p.height,
                &mut StdRng::seed_from_u64(seed),
            );
            let top = world.floors.len() - 1;
            assert_eq!(world.current_floor, top, "seed={seed} spins={spins}");
            // The start room: the room containing the spawn cell on
            // the top floor. It is a bedroom and holds no garagara.
            let (sx, sy) = world.spawn;
            let start_room = world.floors[top]
                .rooms
                .iter()
                .find(|r| sx >= r.x && sx < r.x + r.w && sy >= r.y && sy < r.y + r.h)
                .expect("spawn cell is not inside any room");
            assert_eq!(
                start_room.role,
                RoomRole::Bedroom,
                "start room not a bedroom seed={seed} spins={spins}"
            );
            assert_eq!(
                world.start_position(),
                (sx as f64 + 0.5, sy as f64 + 0.5),
                "start_position disagrees with the spawn cell"
            );
            assert!(
                !world.floors[top]
                    .sprites
                    .iter()
                    .any(|s| s.sprite_type == game::SPRITE_GARAGARA
                        && (s.x as usize) >= start_room.x
                        && (s.x as usize) < start_room.x + start_room.w
                        && (s.y as usize) >= start_room.y
                        && (s.y as usize) < start_room.y + start_room.h),
                "garagara in the start room seed={seed} spins={spins}"
            );
            // Exactly one garagara in the whole world, never in the
            // start room. Its room is a bedroom whenever another
            // bedroom exists anywhere; at the smallest tier a floor
            // can hold a single bedroom (seed 0 spins=1: genkan,
            // the start bedroom, living, bath, toilet), and then the
            // documented Issue #55 fallback puts the garagara in a
            // non-bedroom room instead.
            let mut found = Vec::new();
            for (f, floor) in world.floors.iter().enumerate() {
                for s in &floor.sprites {
                    if s.sprite_type == game::SPRITE_GARAGARA {
                        found.push((f, s.x as usize, s.y as usize));
                    }
                }
            }
            assert_eq!(
                found.len(),
                1,
                "garagara count seed={seed} spins={spins}: {found:?}"
            );
            let (gf, gx, gy) = found[0];
            let goal_room = world.floors[gf]
                .rooms
                .iter()
                .find(|r| gx >= r.x && gx < r.x + r.w && gy >= r.y && gy < r.y + r.h)
                .expect("garagara is not inside any room");
            assert!(
                !(gf == top && std::ptr::eq(goal_room, start_room)),
                "garagara room is the start room seed={seed} spins={spins}"
            );
            let another_bedroom_exists = world.floors.iter().enumerate().any(|(f, floor)| {
                floor.rooms.iter().any(|r| {
                    r.role == RoomRole::Bedroom && !(f == top && std::ptr::eq(r, start_room))
                })
            });
            if another_bedroom_exists {
                assert_eq!(
                    goal_room.role,
                    RoomRole::Bedroom,
                    "garagara room not a bedroom seed={seed} spins={spins}"
                );
            }

            // The garagara cell is reachable from the spawn: flood
            // each floor with wrap-aware labels (openings count as
            // passable, as in `labels`), then walk the (floor,
            // label) graph linked by the stair shafts.
            let floor_labels: Vec<Vec<usize>> = world
                .floors
                .iter()
                .map(|floor| {
                    let m = &floor.map;
                    let (w, h) = (m.width(), m.height());
                    let pass = |x: usize, y: usize| {
                        let t = m.get(x as i32, y as i32).unwrap();
                        t == TILE_EMPTY
                            || t == TILE_STAIRS_UP
                            || t == TILE_STAIRS_DOWN
                            || opening(t)
                    };
                    let mut lab = vec![usize::MAX; w * h];
                    let mut id = 0usize;
                    for y in 0..h {
                        for x in 0..w {
                            if lab[y * w + x] != usize::MAX || !pass(x, y) {
                                continue;
                            }
                            lab[y * w + x] = id;
                            let mut q = VecDeque::from([(x, y)]);
                            while let Some((cx, cy)) = q.pop_front() {
                                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                                    let nx = (cx as i32 + dx).rem_euclid(w as i32) as usize;
                                    let ny = (cy as i32 + dy).rem_euclid(h as i32) as usize;
                                    if lab[ny * w + nx] == usize::MAX && pass(nx, ny) {
                                        lab[ny * w + nx] = id;
                                        q.push_back((nx, ny));
                                    }
                                }
                            }
                            id += 1;
                        }
                    }
                    lab
                })
                .collect();
            let label_at =
                |f: usize, x: usize, y: usize| floor_labels[f][y * world.floors[f].map.width() + x];
            let mut visited: HashSet<(usize, usize)> = HashSet::new();
            let mut q = VecDeque::from([(top, label_at(top, sx, sy))]);
            visited.insert((top, label_at(top, sx, sy)));
            while let Some((f, lab)) = q.pop_front() {
                for sof in &world.floors[f].shafts {
                    let (sx2, sy2) = (sof.shaft.x, sof.shaft.y);
                    if label_at(f, sx2, sy2) != lab {
                        continue;
                    }
                    let other = match sof.end {
                        maze::StairEnd::Lower => f + 1,
                        maze::StairEnd::Upper => f.wrapping_sub(1),
                    };
                    if other >= world.floors.len() {
                        continue;
                    }
                    let node = (other, label_at(other, sx2, sy2));
                    if visited.insert(node) {
                        q.push_back(node);
                    }
                }
            }
            assert!(
                visited.contains(&(gf, label_at(gf, gx, gy))),
                "garagara unreachable from spawn seed={seed} spins={spins}"
            );
        }
    }
}

/// Issue #55: the garagara room is not always the same place — over
/// seeds it lands on different floors and in different rooms, so its
/// choice carries no fixed positional tell.
#[test]
fn garagara_room_varies_across_seeds() {
    let mut spots: HashSet<(usize, usize, usize)> = HashSet::new();
    for seed in 0..30u64 {
        let world = game::World::new(3, 31, 25, &mut StdRng::seed_from_u64(seed));
        for (f, floor) in world.floors.iter().enumerate() {
            for s in &floor.sprites {
                if s.sprite_type == game::SPRITE_GARAGARA {
                    spots.insert((f, s.x as usize, s.y as usize));
                }
            }
        }
    }
    assert!(
        spots.len() >= 10,
        "garagara barely moves across seeds: {spots:?}"
    );
    let floors_seen: HashSet<usize> = spots.iter().map(|s| s.0).collect();
    assert!(
        floors_seen.len() >= 2,
        "garagara confined to one floor: {floors_seen:?}"
    );
}

/// Issue #55: stepping onto the garagara clears the game (fade-out
/// begins); standing anywhere else — including in the start room —
/// does not. There is no biscuit-count gate: the clear fires with
/// zero biscuits eaten.
#[test]
fn reaching_the_garagara_clears_and_nothing_else_does() {
    let mut m = NobiscuitMap::new(13, 9);
    for y in 1..8 {
        for x in 1..12 {
            m.set(x, y, TILE_EMPTY);
        }
    }
    let sprites = vec![
        termray::Sprite {
            x: 9.5,
            y: 4.5,
            sprite_type: game::SPRITE_GARAGARA,
        },
        termray::Sprite {
            x: 3.5,
            y: 4.5,
            sprite_type: game::SPRITE_BISCUIT,
        },
    ];
    let mut world = game::World {
        floors: vec![game::Floor {
            map: m,
            sprites,
            floor_kinds: std::rc::Rc::new(vec![tiles::FloorKind::Tatami; 13 * 9]),
            rooms: vec![],
            torus: false,
            shafts: vec![],
        }],
        current_floor: 0,
        spawn: (1, 1),
    };
    let mut state = game::GameState::new();
    // Wandering the room (and eating a biscuit) clears nothing.
    state.update(&mut world, 2.5, 4.5, 0.0);
    assert!(!state.cleared);
    state.update(&mut world, 3.5, 4.5, 0.0);
    assert_eq!(state.biscuits_eaten, 1);
    assert!(!state.cleared);
    state.update(&mut world, 6.5, 2.5, 0.0);
    assert!(!state.cleared);
    // Reaching the garagara clears, with the fade-out ending.
    state.update(&mut world, 9.5, 4.5, 0.0);
    assert!(state.cleared, "garagara reach did not clear");
    assert!(matches!(state.ending_phase, game::EndingPhase::FadeOut(_)));
}

/// Issue #55: in a generated world, standing at the spawn (inside
/// the start room) at the start of play never clears — the garagara
/// is somewhere else.
#[test]
fn standing_at_spawn_does_not_clear() {
    for seed in [0u64, 42] {
        for spins in [1u32, 3, 5] {
            let p = game::maze_params_from_spins(spins);
            let mut world = game::World::new(
                p.num_floors,
                p.width,
                p.height,
                &mut StdRng::seed_from_u64(seed),
            );
            let (x, y) = world.start_position();
            let mut state = game::GameState::new();
            state.update(&mut world, x, y, 0.0);
            assert!(!state.cleared, "cleared at spawn seed={seed} spins={spins}");
        }
    }
}

/// Issue #47: on the game's own generation path (WorldPlan + planned
/// floors, replicated exactly as in the Issue #45 pinned-encounter
/// test), every water set forms one block whose members are joined
/// room to room by doors read off the finished map.
#[test]
fn room_blocks_form_on_planned_floors() {
    for seed in [1u64, 7, 42, 3, 15, 23, 30, 58] {
        let world = game::World::new(3, 31, 25, &mut StdRng::seed_from_u64(seed));
        let mut rng = StdRng::seed_from_u64(seed);
        let plan = maze::WorldPlan::new(31, 25, 3, &mut rng);
        // Floor 0 only: between floors World::new also consumes rng
        // on sprite placement, which this replication does not model
        // (the Issue #45 pinned-encounter test replicates floor 0 for
        // the same reason).
        for floor in [0usize] {
            let (map, rooms, _, corridors, _, blocks) = maze::generate_planned_floor_annotated(
                31,
                25,
                &plan.bands,
                &plan.shafts_for_floor(floor),
                &mut rng,
            );
            assert!(
                same_floor(&map, &world.floors[floor].map),
                "seed {seed} floor {floor} replication diverged from World::new"
            );
            let mut owner = vec![usize::MAX; 31 * 25];
            for (i, r) in rooms.iter().chain(corridors.iter()).enumerate() {
                for y in r.y..r.y + r.h {
                    for x in r.x..r.x + r.w {
                        owner[y * 31 + x] = i;
                    }
                }
            }
            // Door graph between rooms, read off the finished map.
            let mut door_links: HashSet<(usize, usize)> = HashSet::new();
            for y in 1..24usize {
                for x in 1..30usize {
                    if !door(map.get(x as i32, y as i32).unwrap()) {
                        continue;
                    }
                    for (a, b) in [
                        (owner[(y - 1) * 31 + x], owner[(y + 1) * 31 + x]),
                        (owner[y * 31 + x - 1], owner[y * 31 + x + 1]),
                    ] {
                        if a != usize::MAX
                            && b != usize::MAX
                            && a != b
                            && a < rooms.len()
                            && b < rooms.len()
                        {
                            door_links.insert((a.min(b), a.max(b)));
                        }
                    }
                }
            }
            let water = blocks.all_of_kind(maze::BlockKind::Water);
            assert!(
                !water.is_empty(),
                "seed {seed} floor {floor}: no water block formed"
            );
            for bl in &water {
                assert_eq!(bl.members.len(), 3, "seed {seed} floor {floor}");
                let mut seen = vec![bl.members[0]];
                let mut stack = vec![bl.members[0]];
                while let Some(n) = stack.pop() {
                    for &m in &bl.members {
                        if !seen.contains(&m) && door_links.contains(&(n.min(m), n.max(m))) {
                            seen.push(m);
                            stack.push(m);
                        }
                    }
                }
                assert_eq!(
                    seen.len(),
                    bl.members.len(),
                    "seed {seed} floor {floor}: water block {:?} not door-connected",
                    bl.members
                );
            }
        }
    }
}

/// Issue #46: comic mode renders an entire 3D scene (floor/ceiling, walls,
/// sprites, windows, minimap, and HUD) into strictly `INK` and `PAPER` pixels
/// with both black and white structure preserved, and displays the low-hunger
/// `!` shape indicator independently of color.
#[test]
fn comic_mode_postprocess_converts_full_scene_and_preserves_ui_cues() {
    let mut rng = StdRng::seed_from_u64(42);
    let params = game::maze_params_from_spins(5);
    let world = game::World::new(params.num_floors, params.width, params.height, &mut rng);
    let (sx, sy) = world.start_position();
    let player = player::Player::new(sx, sy);

    let mut fb = Framebuffer::new(120, 72);
    let map = world.current_map();
    let hmap = world.current_height_map();
    let rays = player.camera.cast_all_rays(map, fb.width(), 20.0);
    let tex =
        textures::NobiscuitTextures::with_floor_kinds(world.current_floor_kinds(), map.width(), 0);

    termray::render_floor_ceiling(&mut fb, &rays, &tex, &hmap, &player.camera, 20.0);
    termray::render_walls(&mut fb, &rays, &tex, &hmap, &player.camera, 20.0);
    let projected = termray::project_sprites(
        world.current_sprites(),
        &player.camera,
        &hmap,
        fb.width(),
        fb.height(),
    );
    termray::render_sprites(&mut fb, &projected, &rays, &tex, 20.0);
    windows::render_windows(&mut fb, map, &player.camera, &rays, &projected, 20.0);
    minimap::render_minimap(
        &mut fb,
        map,
        player.camera.x,
        player.camera.y,
        player.camera.angle,
        &[],
        true,
        false,
        true,
    );
    ui::render_hunger_bar(&mut fb, 0.2, true);
    ui::render_floor_indicator(&mut fb, 1, world.floors.len(), true);

    comic::apply(&mut fb);

    let mut ink_count = 0usize;
    let mut paper_count = 0usize;
    for y in 0..fb.height() {
        for x in 0..fb.width() {
            let p = fb.get_pixel(x, y);
            if p == comic::INK {
                ink_count += 1;
            } else if p == comic::PAPER {
                paper_count += 1;
            } else {
                panic!("non-monochrome pixel at ({x},{y}): {p:?}");
            }
        }
    }
    assert!(ink_count > 0 && paper_count > 0);

    // Low-hunger `!` shape indicator sits at x = 4 + 20 + 2 = 26, center col = 27, rows 4..=8.
    let mut fb_ok = Framebuffer::new(80, 24);
    ui::render_hunger_bar(&mut fb_ok, 0.8, true);
    comic::apply(&mut fb_ok);

    let mut fb_low = Framebuffer::new(80, 24);
    ui::render_hunger_bar(&mut fb_low, 0.2, true);
    comic::apply(&mut fb_low);

    // The `!` glyph sets white pixels at (27, 4), (27, 5), (27, 6), (27, 8) only when hunger <= 0.3.
    for y in [4usize, 5, 6, 8] {
        assert_eq!(fb_low.get_pixel(27, y), comic::PAPER);
        assert_eq!(fb_ok.get_pixel(27, y), comic::INK);
    }
}

/// Issue #62: every floor dot survives the comic tone pass.
#[test]
fn comic_floor_dots_all_survive_the_tone_pass() {
    let mut fb = Framebuffer::new(80, 48);
    fb.clear(Color::rgb(255, 255, 255));
    ui::render_floor_indicator(&mut fb, 1, 3, true);
    comic::apply(&mut fb);
    // Dots sit at x = 4 + "1F" (8 px) + 2 = 14, rows 10, 13 and 16.
    for y in [10, 13, 16] {
        assert_eq!(fb.get_pixel(14, y), comic::PAPER, "dot at row {y}");
    }
}

/// Issue #62: the fill keeps its width after the ink pass at any hunger.
#[test]
fn comic_hunger_fill_survives_the_tone_pass() {
    for (hunger, filled) in [(1.0, 20), (0.5, 10), (0.3, 6), (0.1, 2), (0.0, 0)] {
        let mut fb = Framebuffer::new(80, 48);
        fb.clear(Color::rgb(230, 225, 210));
        ui::render_hunger_bar(&mut fb, hunger, true);
        comic::apply(&mut fb);
        // Interior of the bar at (4, 4) 20x4, inside its 1 px border.
        for y in [5, 6] {
            for x in 1..19 {
                let want = if x < filled { comic::PAPER } else { comic::INK };
                assert_eq!(fb.get_pixel(4 + x, y), want, "hunger {hunger} ({x},{y})");
            }
        }
    }
}

#[test]
fn comic_result_screens_keep_their_text_through_the_tone_pass() {
    let screens: [fn(&mut Framebuffer); 2] = [
        |fb| ui::render_game_over_screen(fb, 7.0, true),
        |fb| ui::render_clear_screen(fb, 7.0, 3, 75.0, 2, true),
    ];
    for draw in screens {
        let mut fb = Framebuffer::new(160, 100);
        draw(&mut fb);
        let before: Vec<Color> = (0..100)
            .flat_map(|y| (0..160).map(move |x| (x, y)))
            .map(|(x, y)| fb.get_pixel(x, y))
            .collect();
        assert!(before.contains(&comic::PAPER));
        assert!(before.iter().all(|&c| c == comic::INK || c == comic::PAPER));
        comic::apply(&mut fb);
        for (i, &c) in before.iter().enumerate() {
            assert_eq!(fb.get_pixel(i % 160, i / 160), c, "pixel {i}");
        }
    }
}

/// A 15x13 open floor with one fusuma, drawn as a comic minimap.
fn comic_minimap(w: usize, h: usize, visited: &[Vec<bool>], reveal: bool) -> Framebuffer {
    let mut m = NobiscuitMap::new(15, 13);
    for y in 0..13 {
        for x in 0..15 {
            m.set(x, y, TILE_EMPTY);
        }
    }
    m.set(1, 1, TILE_DOOR_FUSUMA);
    let mut fb = Framebuffer::new(w, h);
    fb.clear(Color::rgb(100, 100, 100));
    minimap::render_minimap(&mut fb, &m, 7.5, 6.5, 0.0, visited, reveal, true, true);
    fb
}

#[test]
fn comic_minimap_uses_3px_cells_only_within_half_the_screen() {
    let grey = Color::rgb(100, 100, 100);
    // 45x39 px is at most half of 90x78: 3 px cells, flush right.
    let big = comic_minimap(90, 78, &[], true);
    let (ox, oy) = (90 - 45, (78 - 39) / 2);
    for (px, want) in [(0, comic::INK), (1, comic::PAPER), (2, comic::INK)] {
        assert_eq!(big.get_pixel(ox + 3 + px, oy + 3), want, "3 px fusuma");
    }
    // One pixel narrower and it falls back to 2 px cells (30x26).
    let small = comic_minimap(89, 78, &[], true);
    let (ox, oy) = (89 - 30, (78 - 26) / 2);
    assert_eq!(small.get_pixel(ox + 2, oy + 2), comic::INK);
    assert_eq!(small.get_pixel(ox + 3, oy + 2), comic::PAPER);
    assert_eq!(small.get_pixel(ox - 3, oy + 2), grey);
}

#[test]
fn comic_minimap_has_a_checkered_fog_rim_and_a_ringed_player() {
    let mut visited = vec![vec![false; 15]; 13];
    for row in &mut visited[5..8] {
        row[6..9].fill(true);
    }
    let fb = comic_minimap(90, 78, &visited, false);
    let (ox, oy) = (90 - 45, (78 - 39) / 2);
    let (left, top) = (ox + 6 * 3, oy + 5 * 3);
    for (dx, dy) in [(1, 0), (2, 0), (1, 1), (2, 3)] {
        let (x, y) = (left - dx, top + dy);
        let want = if (x + y) % 2 == 0 {
            comic::INK
        } else {
            comic::PAPER
        };
        assert_eq!(fb.get_pixel(x, y), want, "rim ({x},{y})");
    }
    assert_eq!(fb.get_pixel(left - 3, top), Color::rgb(100, 100, 100));
    // Player at cell (7.5, 6.5): paper centre, ink ring, paper ring, and
    // an ink heading line pointing east.
    let (px, py) = (ox + 22, oy + 19);
    assert_eq!(fb.get_pixel(px, py), comic::PAPER);
    assert_eq!(fb.get_pixel(px - 1, py), comic::INK);
    assert_eq!(fb.get_pixel(px, py - 1), comic::INK);
    assert_eq!(fb.get_pixel(px - 2, py), comic::PAPER);
    assert_eq!(fb.get_pixel(px + 5, py), comic::INK);
}
