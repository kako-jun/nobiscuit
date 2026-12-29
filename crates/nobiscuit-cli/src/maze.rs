use termray::TileMap;

use crate::nobiscuit_map::NobiscuitMap;
use crate::tiles::{
    FloorKind, TILE_DOOR_FUSUMA, TILE_DOOR_GENKAN, TILE_DOOR_KITCHEN, TILE_DOOR_TOILET, TILE_EMPTY,
    TILE_SHOJI, TILE_STAIRS_DOWN, TILE_STAIRS_UP, TILE_WALL, TILE_WINDOW, TILE_WINDOW_PASS,
    TileType,
};
use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

const PLAYER_START: (usize, usize) = (1, 1);
const DIRS4: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

/// Issue #45: anomaly rates. Most floors are ordinary houses; once in
/// a while a floor or boundary breaks the pattern — several staircases
/// on one boundary, a zone where every opening is a door, a partition
/// run of pass-through windows. The rates are per boundary (stairs) and
/// per floor (door zone / window run), so roughly 15% of floors touch
/// some anomaly. Placement is position-independent by construction
/// (uniform random anchors/lines/shaft slack), so an anomaly never
/// reveals where on the floor it happened.
pub const ANOMALY_STAIRS_CHANCE: f64 = 0.04;
pub const ANOMALY_DOOR_ZONE_CHANCE: f64 = 0.05;
pub const ANOMALY_WINDOW_RUN_CHANCE: f64 = 0.05;
/// Most staircases an anomaly boundary can grow (Issue #45).
pub const ANOMALY_STAIRS_MAX: usize = 4;
/// A door zone needs at least this many regions (anchor + neighbours)
/// and this many still-unopened internal pairs to be worth forcing.
const DOOR_ZONE_MIN_REGIONS: usize = 4;
const DOOR_ZONE_MIN_EDGES: usize = 3;
/// A window run needs at least this many window-eligible pairs along
/// one wall line (Issue #45).
const WINDOW_RUN_MIN_OPENINGS: usize = 4;

/// Issue #58: corridor runs. A floor's main corridor normally spans
/// part of its band; occasionally it chains across the whole band —
/// a corridor zone noticeably longer than usual. The metric is the
/// main corridor's interior length in cells: a corridor counts as a
/// LONG corridor run at `CORRIDOR_LONG_MIN_CELLS` or more, a length
/// the ordinary partial span (about two thirds of the band) reaches
/// only on the widest floors, while a full-band span reaches it at
/// every standard width (25 cells wide and up). The full-band event
/// is only rolled where the full span would actually reach the
/// metric (a small floor's whole band is short, not a run), and it
/// is rolled on the band's segment geometry hash
/// (`corridor_run_roll`), so it consumes no rng and its placement
/// carries no positional signal (Issue #45 principle).
pub const CORRIDOR_LONG_MIN_CELLS: usize = 20;
/// Chance (percent, rolled on the corridor band's geometry hash)
/// that the main corridor spans its whole band (Issue #58).
pub const CORRIDOR_RUN_CHANCE_PCT: u64 = 8;

/// The corridor-run roll (Issue #58): FNV-1a over the floor size and
/// the corridor band's segment pitches, salted — the same hash family
/// as `block_jitter`, non-monotonic in every input, so a hit says
/// nothing about where the band sits. Returns true when the corridor
/// chains across the whole band.
fn corridor_run_roll(width: usize, height: usize, seg_pitches: &[usize]) -> bool {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for v in [width, height]
        .iter()
        .copied()
        .chain(seg_pitches.iter().copied())
    {
        h ^= v as u64 + 0x9e37_79b9_7f4a_7c15;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h ^= 58_u64.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    // The splitmix64 finalizer (`mix64`) before the modulo: the
    // segment geometry takes only a few hundred distinct values per
    // floor size, and raw FNV low bits correlate across them (the
    // two generation paths measured 7.5% and 4.2% against the 8%
    // gate before the finalizer). The mixed bits land at the named
    // rate on both.
    (mix64(h) % 100) < CORRIDOR_RUN_CHANCE_PCT
}

/// What the anomaly rolls did to one floor (Issue #45), reported by
/// `connect_regions` so tests can pin the distribution instead of
/// guessing from screenshots.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnomalyReport {
    /// Region ids of the door zone (anchor + its wall neighbours),
    /// sorted. Every opening placed between two zone regions is a door.
    pub door_zone: Option<Vec<usize>>,
    /// The window run placed on this floor, if any.
    pub window_run: Option<WindowRun>,
}

/// A run of pass-through windows along one straight wall line
/// (Issue #45): `line` is the wall row (horizontal) or column
/// (vertical) the windows sit on, `openings` how many pairs were
/// opened as windows along it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowRun {
    pub horizontal: bool,
    pub line: usize,
    pub openings: usize,
}

/// A spatial block of rooms (Issue #47): a role set placed as one
/// adjacent cluster — a composed part of the house — instead of
/// scattering the roles room by room. Inside a block, rooms connect
/// room to room by doors; corridors stay outside the block (a block
/// may still touch corridors at its boundary).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    /// Kitchen + bath + toilet as one contiguous cluster.
    Water,
    /// Living room + an adjacent continuation room (washitsu).
    Living,
    /// Bedroom + a small closet-like room.
    Bedroom,
}

/// One formed block: its kind and the member room ids, sorted.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: BlockKind,
    pub members: Vec<usize>,
}

/// The blocks formed on one floor (Issue #47). Floors form zero to a
/// few blocks; a floor with no block is fine. Block placement is
/// position-independent by construction (see `assign_roles`): a
/// block's kind never reveals where on the floor it sits.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockReport {
    pub blocks: Vec<Block>,
}

impl BlockReport {
    /// Is the region pair (a, b) inside one block?
    pub fn is_block_pair(&self, a: usize, b: usize) -> bool {
        self.blocks
            .iter()
            .any(|bl| bl.members.contains(&a) && bl.members.contains(&b))
    }

    /// The block of the given kind, if the floor formed one.
    /// Kept for tests and tooling; the game itself only needs
    /// `is_block_pair` during generation.
    #[allow(dead_code)]
    pub fn of_kind(&self, kind: BlockKind) -> Option<&Block> {
        self.blocks.iter().find(|bl| bl.kind == kind)
    }

    /// All blocks of the given kind (extra water sets form several).
    #[allow(dead_code)]
    pub fn all_of_kind(&self, kind: BlockKind) -> Vec<&Block> {
        self.blocks.iter().filter(|bl| bl.kind == kind).collect()
    }
}

/// What a room is for. Assigned once per floor after the plan is laid out;
/// door types and floor materials are derived from the roles on both sides
/// of an opening, never from room area (Issue #38, replacing the #35 rule
/// where area was a proxy: every 3x3 room got a toilet door).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomRole {
    Genkan,
    Living,
    Kitchen,
    Bath,
    Toilet,
    Bedroom,
}

impl RoomRole {
    pub fn floor_kind(self) -> FloorKind {
        match self {
            RoomRole::Genkan => FloorKind::Stone,
            RoomRole::Living | RoomRole::Bedroom => FloorKind::Tatami,
            RoomRole::Kitchen => FloorKind::Wood,
            RoomRole::Bath | RoomRole::Toilet => FloorKind::Water,
        }
    }
}

/// Interior bounds of a room (walls are immediately outside the rectangle).
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub role: RoomRole,
    /// Carries the full Nobita furniture set (Issue #58): the room is
    /// dressed as "Nobita's room" — desk, closet and the green carpet.
    /// Set on some spare bedrooms as decoys (fakes); the game also
    /// forces the set onto the start room and the secret goal room,
    /// so the set alone never identifies the real goal room — only
    /// the garagara does (Issue #55). Always false for non-bedrooms.
    pub nobita: bool,
}

/// The floor material a room's cells are laid with: the role's
/// material, except that a Nobita-set bedroom lies on the green
/// carpet instead of bare tatami (Issue #58).
fn room_floor_kind(room: &Room) -> FloorKind {
    if room.nobita {
        FloorKind::Carpet
    } else {
        room.role.floor_kind()
    }
}

impl Room {
    /// Whether the cell lies inside the room's interior. Public for
    /// the game's start/goal/fake-room oracles (Issue #58).
    pub fn contains(self, x: usize, y: usize) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    fn area(self) -> usize {
        self.w * self.h
    }
}

/// Random composition of `total` into parts drawn from `parts`, or `None`
/// when the total cannot be formed. Used to segment a floor axis into
/// room pitches (interior + 1 shared wall) in the Issue #4 size band, so
/// small rooms occur naturally instead of every leaf hitting the cap.
fn compose(total: usize, parts: &[usize], rng: &mut impl Rng) -> Option<Vec<usize>> {
    let min_part = *parts.iter().min()?;
    let mut can = vec![false; total + 1];
    can[0] = true;
    for t in 1..=total {
        can[t] = parts.iter().any(|&p| p <= t && can[t - p]);
    }
    if !can[total] {
        return None;
    }
    let mut out = Vec::new();
    let mut rest = total;
    while rest > 0 {
        let options: Vec<usize> = parts
            .iter()
            .copied()
            .filter(|&p| p <= rest && can[rest - p] && (rest - p == 0 || rest - p >= min_part))
            .collect();
        let p = *options.choose(rng)?;
        out.push(p);
        rest -= p;
    }
    Some(out)
}

/// Choose a run of 1–2 consecutive segments in a neighbouring band to
/// become a second corridor segment (Issue #33). The run must overlap
/// the main corridor's x-range by at least 4 cells (so the shared wall
/// offers junction candidates clear of both jambs), must not cover the
/// whole band (at least one segment stays a room), and — in the spawn
/// band — must not swallow the spawn segment. Returns segment indices.
fn pick_corridor_run(
    segs: &[(usize, usize)],
    cx0: usize,
    cx1: usize,
    protect_first: bool,
    rng: &mut impl Rng,
) -> Option<(usize, usize)> {
    let n = segs.len();
    let mut options = Vec::new();
    for f in 0..n {
        for l in f..=(f + 1).min(n - 1) {
            if f == 0 && l == n - 1 {
                continue; // never the whole band
            }
            if protect_first && f == 0 {
                continue; // keep the spawn segment a room
            }
            let rx0 = segs[f].0;
            let rx1 = segs[l].0 + segs[l].1 - 1;
            let overlap = (rx1.min(cx1) as i64 - rx0.max(cx0) as i64 + 1).max(0) as usize;
            if overlap >= 4 {
                options.push((f, l));
            }
        }
    }
    options.choose(rng).copied()
}

/// Lay out one floor as bands of rooms plus, on floors big enough, one
/// width-2 corridor that spans only part of the floor instead of running
/// wall to wall as a single spine. Where a neighbouring band can host a
/// second corridor segment overlapping the first, both are returned:
/// `connect_regions` joins them directly (Issue #33). Returns the rooms
/// and the corridor rectangles (interior coordinates).
///
/// Scale (owner ruling, 2026-12-28): likeness to the Nobi house outranks
/// Issue #4's original 2x2-4x3 dimensions, so interiors are 3-5 x 3-4
/// cells — big enough for tatami modules and role furniture to structure
/// the space. The only shorter rooms are the ones flanking the corridor
/// in its own band (height 2, water-closet sized). What stays banned is
/// the symptom: large *empty* rooms. Rooms are kept structured by role
/// floors, tatami edging and furniture, and the visual checks across
/// seeds/sizes guard the hall reading.
fn layout(width: usize, height: usize, rng: &mut impl Rng) -> (Vec<Room>, Vec<Room>) {
    // Column segmentation is drawn per band, not shared across the whole
    // floor: a single global lattice reads as a facility grid of identical
    // boxes on the minimap, while real houses stagger their partitions.
    let mut col_pitches_per_band: Vec<Vec<usize>> = Vec::new();
    let want_corridor = width >= 13 && height >= 13;
    let (row_pitches, corridor_band) = if want_corridor {
        match compose(height - 4, &[4, 5], rng) {
            Some(mut rest) if !rest.is_empty() => {
                // Insert the corridor pitch (interior height 2) away from
                // the edge bands so the spawn room stays a room.
                let idx = if rest.len() >= 2 {
                    rng.gen_range(1..rest.len())
                } else {
                    1
                };
                rest.insert(idx, 3);
                let band = idx;
                (rest, Some(band))
            }
            _ => (
                compose(height - 1, &[4, 5], rng).unwrap_or_else(|| vec![height - 1]),
                None,
            ),
        }
    } else {
        (
            compose(height - 1, &[4, 5], rng).unwrap_or_else(|| vec![height - 1]),
            None,
        )
    };

    // Interior start coordinate of each segment along an axis.
    let starts = |pitches: &[usize]| -> Vec<usize> {
        let mut out = Vec::with_capacity(pitches.len());
        let mut cur = 1usize;
        for &p in pitches {
            out.push(cur);
            cur += p;
        }
        out
    };
    let row_y = starts(&row_pitches);
    for _ in &row_pitches {
        col_pitches_per_band
            .push(compose(width - 1, &[4, 5, 6], rng).unwrap_or_else(|| vec![width - 1]));
    }

    // Corridor extent: a contiguous run of segments in the corridor band,
    // at least 3 segments when the floor has that many, but never the
    // whole band when there are segments to spare — except on the
    // corridor-run roll (Issue #58): occasionally the corridor chains
    // across the entire band, a corridor zone longer than any usual
    // span (see `CORRIDOR_RUN_CHANCE_PCT`).
    let corridor_span = corridor_band.map(|band| {
        let col_pitches = &col_pitches_per_band[band];
        let nseg = col_pitches.len();
        if nseg >= 3 {
            let len = (nseg * 2 / 3).max(2).min(nseg - 1);
            let mut start = rng.gen_range(0..=(nseg - len));
            let mut end = start + len - 1;
            // Grow the span until the corridor run is at least 8 cells
            // long, where possible — but never let it cover the whole
            // band: at least one segment must stay a room.
            let span_len = |a: usize, b: usize| col_pitches[a..=b].iter().sum::<usize>() - 1;
            while span_len(start, end) < 8 && end - start + 1 < nseg - 1 {
                if end + 1 < nseg {
                    end += 1;
                } else if start > 0 {
                    start -= 1;
                } else {
                    break;
                }
            }
            if span_len(0, nseg - 1) >= CORRIDOR_LONG_MIN_CELLS
                && corridor_run_roll(width, height, col_pitches)
            {
                start = 0;
                end = nseg - 1;
            }
            (start, end)
        } else {
            (0, nseg - 1)
        }
    });

    // Main corridor rectangle (if a corridor band was reserved).
    let main_corridor: Option<Room> = corridor_band.and_then(|band| {
        corridor_span.map(|(first, last)| {
            let col_pitches = &col_pitches_per_band[band];
            let col_x = starts(col_pitches);
            let w: usize = col_pitches[first..=last].iter().sum::<usize>() - 1;
            Room {
                x: col_x[first],
                y: row_y[band],
                w,
                h: row_pitches[band] - 1,
                role: RoomRole::Bedroom,
                nobita: false,
            }
        })
    });
    // Second corridor segment (Issue #33) in a band beside the corridor
    // band, overlapping the main corridor so the two can join directly.
    let secondary: Option<(usize, usize, usize, Room)> = main_corridor.and_then(|mc| {
        let band = corridor_band.expect("corridor band exists with a corridor");
        let mut cand_bands: Vec<usize> = Vec::new();
        if band > 0 {
            cand_bands.push(band - 1);
        }
        if band + 1 < row_pitches.len() {
            cand_bands.push(band + 1);
        }
        cand_bands.shuffle(rng);
        for b in cand_bands {
            let col_pitches = &col_pitches_per_band[b];
            let col_x = starts(col_pitches);
            let segs: Vec<(usize, usize)> = col_pitches
                .iter()
                .enumerate()
                .map(|(i, &p)| (col_x[i], p - 1))
                .collect();
            if let Some((f, l)) = pick_corridor_run(&segs, mc.x, mc.x + mc.w - 1, b == 0, rng) {
                let w: usize = col_pitches[f..=l].iter().sum::<usize>() - 1;
                return Some((
                    b,
                    f,
                    l,
                    Room {
                        x: col_x[f],
                        y: row_y[b],
                        w,
                        h: row_pitches[b] - 1,
                        role: RoomRole::Bedroom,
                        nobita: false,
                    },
                ));
            }
        }
        None
    });

    let mut rooms = Vec::new();
    let mut corridors: Vec<Room> = Vec::new();
    if let Some(mc) = main_corridor {
        corridors.push(mc);
    }
    if let Some((_, _, _, sc)) = secondary {
        corridors.push(sc);
    }
    for (band, &pitch_h) in row_pitches.iter().enumerate() {
        let col_pitches = &col_pitches_per_band[band];
        let col_x = starts(col_pitches);
        for (seg, &pitch_w) in col_pitches.iter().enumerate() {
            if Some(band) == corridor_band {
                if let Some((first, last)) = corridor_span {
                    if (first..=last).contains(&seg) {
                        continue;
                    }
                }
            }
            if let Some((sb, f, l, _)) = secondary {
                if band == sb && (f..=l).contains(&seg) {
                    continue;
                }
            }
            rooms.push(Room {
                x: col_x[seg],
                y: row_y[band],
                w: pitch_w - 1,
                h: pitch_h - 1,
                role: RoomRole::Bedroom,
                nobita: false,
            });
        }
    }
    (rooms, corridors)
}

/// Do two rooms share an interior wall at least 2 cells long? That is
/// the smallest shared wall that reliably carries a door candidate
/// under the jamb rule in `connect_regions`. Seam adjacency (Issue
/// #44) deliberately does NOT count: a block never depends on a seam
/// crossing, the same rule the spanning tree follows.
fn rooms_share_wall(a: &Room, b: &Room) -> bool {
    let overlap =
        |a0: usize, a1: usize, b0: usize, b1: usize| a1.min(b1).saturating_sub(a0.max(b0));
    // Side by side: one's east wall line is the other's west wall line.
    if (a.x + a.w + 1 == b.x || b.x + b.w + 1 == a.x)
        && overlap(a.y, a.y + a.h, b.y, b.y + b.h) >= 2
    {
        return true;
    }
    // Stacked: one's south wall line is the other's north wall line.
    (a.y + a.h + 1 == b.y || b.y + b.h + 1 == a.y) && overlap(a.x, a.x + a.w, b.x, b.x + b.w) >= 2
}

/// Room adjacency lists over shared interior walls (`rooms_share_wall`).
fn room_adjacency(rooms: &[Room]) -> Vec<Vec<usize>> {
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); rooms.len()];
    for a in 0..rooms.len() {
        for b in a + 1..rooms.len() {
            if rooms_share_wall(&rooms[a], &rooms[b]) {
                adj[a].push(b);
                adj[b].push(a);
            }
        }
    }
    adj
}

/// Deterministic per-layout tie-break hash for block candidates,
/// derived from the member rooms' own geometry and used as the
/// secondary sort key after area. The full 64-bit hash makes exact
/// (area, hash) ties — which would fall back to iteration order —
/// practically impossible, and the hash is non-monotonic in the
/// coordinates, so it carries no positional signal (unlike the room
/// index, which is band-major and would lean toward the top bands).
/// Unlike the rng it consumes nothing from the caller's stream, so
/// block formation itself never shifts downstream generation pins.
fn block_jitter(rooms: &[Room], members: &[usize]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &i in members {
        let r = &rooms[i];
        for v in [r.x, r.y, r.w, r.h] {
            h ^= v as u64 + 0x9e37_79b9_7f4a_7c15;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    }
    h
}

/// Assign roles for one floor and form the spatial blocks (Issue
/// #47): the spawn room is the genkan and the largest room is the
/// living room, as before — but the role sets are then placed as
/// adjacent clusters (blocks), not scattered by area alone:
///
/// - the living room takes an adjacent continuation room (washitsu)
///   as the living block;
/// - each water set (toilet / bath / kitchen) goes to one connected
///   triple of neighbouring rooms, preferring the smallest total
///   area, so the water rooms sit together as one block. Floors with
///   many rooms get additional water sets, like the endless house
///   repeating itself; a set that finds no connected triple left
///   falls back to the old scattered-by-area assignment and forms
///   no block;
/// - a bedroom plus a small adjacent room forms the bedroom block
///   (the small room reads as its closet);
/// - leftover rooms may become extra kitchens (Issue #54): a floor
///   is not limited to one kitchen per water set, and kitchens may
///   line up consecutively — see `assign_extra_kitchens`;
/// - the same consecutive-run treatment applies to the other roles
///   (Issue #58): leftover bedrooms may convert into a run of
///   toilets, baths or living rooms, and leftover bedrooms may carry
///   the Nobita furniture set as decoys — see `assign_role_runs` and
///   `assign_nobita_fakes`.
///
/// Selection is by area with the geometry hash (`block_jitter`) as
/// the tie-break: nothing reads position as a signal, blocks can
/// appear anywhere on the floor, and a block's kind never reveals
/// where it sits (owner principle, Issue #45 — the resulting spread
/// is pinned by the anchor-distribution oracle). Roles are
/// deterministic given the plan.
fn assign_roles(rooms: &mut [Room], rng: &mut impl Rng) -> BlockReport {
    let mut report = BlockReport::default();
    if rooms.is_empty() {
        return report;
    }
    let genkan = rooms
        .iter()
        .position(|r| r.contains(PLAYER_START.0, PLAYER_START.1))
        .unwrap_or(0);
    rooms[genkan].role = RoomRole::Genkan;

    let mut largest: Vec<usize> = (0..rooms.len()).filter(|&i| i != genkan).collect();
    largest.sort_by_key(|&i| rooms[i].area());
    let living = largest.last().copied();
    if let Some(living) = living {
        rooms[living].role = RoomRole::Living;
    }

    let adj = room_adjacency(rooms);
    let free = |rooms: &[Room], i: usize| rooms[i].role == RoomRole::Bedroom;
    let mut in_block = vec![false; rooms.len()];

    // Living block: the continuation room is the largest free room
    // adjacent to the living room (a proper second room, tatami like
    // the living room itself). Formed before the water sets: the
    // living room has only one neighbourhood to draw from, while
    // water triples are plentiful.
    if let Some(living) = living {
        let mut cands: Vec<usize> = adj[living]
            .iter()
            .copied()
            .filter(|&i| free(rooms, i))
            .collect();
        cands.sort_by_key(|&i| (rooms[i].area(), block_jitter(rooms, &[living, i])));
        if let Some(&cont) = cands.last() {
            in_block[living] = true;
            in_block[cont] = true;
            let mut members = vec![living, cont];
            members.sort_unstable();
            report.blocks.push(Block {
                kind: BlockKind::Living,
                members,
            });
        }
    }

    // Water blocks: one connected triple per set.
    let sets = (rooms.len() / 24).max(1);
    for _ in 0..sets {
        // Enumerate connected triples (paths and triangles) among the
        // free rooms: a middle room joined to two of its neighbours,
        // or a pair of neighbours that are also joined to each other.
        let mut triples: Vec<[usize; 3]> = Vec::new();
        for mid in 0..rooms.len() {
            if !free(rooms, mid) || in_block[mid] {
                continue;
            }
            let ns: Vec<usize> = adj[mid]
                .iter()
                .copied()
                .filter(|&i| free(rooms, i) && !in_block[i])
                .collect();
            for x in 0..ns.len() {
                for y in x + 1..ns.len() {
                    let mut t = [mid, ns[x], ns[y]];
                    t.sort_unstable();
                    triples.push(t);
                }
            }
        }
        triples.sort_unstable();
        triples.dedup();
        let best = triples.iter().min_by_key(|t| {
            (
                t.iter().map(|&i| rooms[i].area()).sum::<usize>(),
                block_jitter(rooms, t.as_slice()),
            )
        });
        if let Some(t) = best.copied() {
            // Smallest of the triple is the toilet, then the bath,
            // then the kitchen — the old per-set area order.
            let mut by_area = t;
            by_area.sort_by_key(|&i| rooms[i].area());
            rooms[by_area[0]].role = RoomRole::Toilet;
            rooms[by_area[1]].role = RoomRole::Bath;
            rooms[by_area[2]].role = RoomRole::Kitchen;
            for &i in &t {
                in_block[i] = true;
            }
            report.blocks.push(Block {
                kind: BlockKind::Water,
                members: t.to_vec(),
            });
        } else {
            // No connected triple left: keep the floor supplied with
            // water rooms by the old scattered assignment (no block).
            let mut by_area: Vec<usize> = (0..rooms.len())
                .filter(|&i| free(rooms, i) && !in_block[i])
                .collect();
            by_area.sort_by_key(|&i| rooms[i].area());
            for (role, &idx) in [RoomRole::Toilet, RoomRole::Bath, RoomRole::Kitchen]
                .iter()
                .zip(by_area.iter())
            {
                rooms[idx].role = *role;
            }
        }
    }

    // Bedroom block: a bedroom plus the smallest adjacent free room
    // (its closet). Only when a pair survives the blocks above.
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for a in 0..rooms.len() {
        if !free(rooms, a) || in_block[a] {
            continue;
        }
        for &b in &adj[a] {
            if b > a && free(rooms, b) && !in_block[b] {
                pairs.push((a, b));
            }
        }
    }
    let best_pair = pairs.iter().min_by_key(|&&(a, b)| {
        (
            rooms[a].area().min(rooms[b].area()),
            block_jitter(rooms, &[a, b]),
        )
    });
    if let Some(&(a, b)) = best_pair {
        in_block[a] = true;
        in_block[b] = true;
        report.blocks.push(Block {
            kind: BlockKind::Bedroom,
            members: vec![a, b],
        });
    }

    assign_extra_kitchens(rooms, &adj, &in_block);
    // Issue #58: consecutive runs are not kitchen-only — toilets,
    // baths and living rooms get the same treatment, and leftover
    // bedrooms may dress up as fake Nobita's rooms. Both passes only
    // convert leftover bedrooms outside the blocks, so every block
    // guarantee above survives untouched.
    assign_role_runs(rooms, &adj, &in_block);
    assign_nobita_fakes(rooms, &adj, &in_block);
    let _ = rng; // roles are deterministic given the plan; rng kept for symmetry
    report
}

/// Chance (percent, rolled on the whole-layout hash) that a floor
/// grows a consecutive run of extra kitchens (Issue #54).
const KITCHEN_RUN_CHANCE_PCT: u64 = 10;
/// Per-room chance (per mille, rolled on the room's own geometry
/// hash) that a leftover room becomes a solo extra kitchen
/// (Issue #54).
const EXTRA_KITCHEN_PER_MILLE: u64 = 6;

/// A position-independent roll in `0..100` for role assignment
/// (Issue #54): the geometry hash of the whole layout, salted. Like
/// `block_jitter` it reads no position as a signal and consumes no
/// rng, so extra kitchens never shift downstream generation pins.
fn layout_roll(rooms: &[Room], salt: u64) -> u64 {
    let all: Vec<usize> = (0..rooms.len()).collect();
    (block_jitter(rooms, &all) ^ salt.wrapping_mul(0x9e37_79b9_7f4a_7c15)) % 100
}

/// splitmix64 finalizer: decorrelates a hash's value from its
/// inputs' magnitudes. Raw FNV (`block_jitter`) minima lean
/// measurably against some floor zones when used to SELECT a chain
/// (Issue #58 measurement: the argmin chain landed in the
/// bottom-middle ninth at ~0.6x its candidate-pool share), so the
/// newer selection passes mix the jitter before comparing.
fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Find one chain of spare rooms to convert as a consecutive run
/// (Issues #54/#58): a path of three spare rooms (a middle room
/// joined to two spare neighbours) when one exists, else an adjacent
/// spare pair. The chain is the minimum by `block_jitter` — or by
/// `mix64(block_jitter)` when `mixed_key` is set (Issue #58's passes;
/// the kitchen pass of Issue #54 keeps the raw key so its pinned
/// seeds stay bit-identical) — so the choice is deterministic given
/// the plan, consumes no rng, and carries no positional signal.
fn find_spare_chain(
    rooms: &[Room],
    adj: &[Vec<usize>],
    spare: impl Fn(&[Room], usize) -> bool,
    mixed_key: bool,
) -> Option<Vec<usize>> {
    let key = |rooms: &[Room], members: &[usize]| {
        let j = block_jitter(rooms, members);
        if mixed_key { mix64(j) } else { j }
    };
    let mut chains3: Vec<[usize; 3]> = Vec::new();
    for (mid, neighbours) in adj.iter().enumerate() {
        if !spare(rooms, mid) {
            continue;
        }
        let ns: Vec<usize> = neighbours
            .iter()
            .copied()
            .filter(|&i| spare(rooms, i))
            .collect();
        for x in 0..ns.len() {
            for y in x + 1..ns.len() {
                let mut t = [mid, ns[x], ns[y]];
                t.sort_unstable();
                chains3.push(t);
            }
        }
    }
    chains3.sort_unstable();
    chains3.dedup();
    if !chains3.is_empty() {
        return chains3
            .iter()
            .min_by_key(|t| key(rooms, t.as_slice()))
            .map(|t| t.to_vec());
    }
    let mut pairs: Vec<[usize; 2]> = Vec::new();
    for (a, neighbours) in adj.iter().enumerate() {
        if !spare(rooms, a) {
            continue;
        }
        for &b in neighbours {
            if b > a && spare(rooms, b) {
                pairs.push([a, b]);
            }
        }
    }
    pairs
        .iter()
        .min_by_key(|t| key(rooms, t.as_slice()))
        .map(|t| t.to_vec())
}

/// Extra kitchens (Issue #54, owner ruling 2026-12-29): a floor may
/// hold more kitchens than its water sets provide, and kitchens may
/// line up consecutively. The water-block kitchen stays the anchor —
/// these extras are independent of the water sets and may sit inside
/// or outside a block's neighbourhood (they never join a block
/// themselves). Two shapes, both rolled on geometry hashes so the
/// placement is reproducible and position-independent (Issue #45
/// principle: a bias must not be tied to a place):
///
/// - a consecutive run: with `KITCHEN_RUN_CHANCE_PCT` percent, one
///   chain of two or three leftover rooms (paths of
///   three preferred when they exist) all become kitchens;
/// - solo extras: every remaining leftover room independently
///   becomes a kitchen with `EXTRA_KITCHEN_PER_MILLE` per mille, so
///   the count grows with floor size while ordinary single-kitchen
///   floors stay common on small floors.
///
/// A kitchen next to a kitchen takes the kitchen door by the
/// role-pair rule (`door_for`: kitchen on either side, no toilet /
/// bath / genkan involved, yields the kitchen door tile, symmetric),
/// and the kitchen floor material (wood) as usual.
fn assign_extra_kitchens(rooms: &mut [Room], adj: &[Vec<usize>], in_block: &[bool]) {
    let spare = |rooms: &[Room], i: usize| rooms[i].role == RoomRole::Bedroom && !in_block[i];

    let mut taken: Vec<bool> = vec![false; rooms.len()];
    if layout_roll(rooms, 54) < KITCHEN_RUN_CHANCE_PCT {
        if let Some(run) = find_spare_chain(rooms, adj, spare, false) {
            for i in run {
                rooms[i].role = RoomRole::Kitchen;
                taken[i] = true;
            }
        }
    }

    // Solo extras: an independent hash roll per leftover room.
    for i in 0..rooms.len() {
        if spare(rooms, i)
            && !taken[i]
            && block_jitter(rooms, &[i]) % 1000 < EXTRA_KITCHEN_PER_MILLE
        {
            rooms[i].role = RoomRole::Kitchen;
        }
    }
}

/// Chance (percent, rolled on the whole-layout hash) that a floor
/// grows a consecutive run of extra toilets (Issue #58).
pub const TOILET_RUN_CHANCE_PCT: u64 = 8;
/// Chance (percent, rolled on the whole-layout hash) that a floor
/// grows a consecutive run of extra baths (Issue #58).
pub const BATH_RUN_CHANCE_PCT: u64 = 8;
/// Chance (percent, rolled on the whole-layout hash) that a floor
/// grows a consecutive run of extra living rooms (Issue #58).
pub const LIVING_RUN_CHANCE_PCT: u64 = 6;

/// Same-role runs for the other roles (Issue #58, owner ruling
/// 2026-12-29): running consecutively is not a kitchen-only trick —
/// toilets, baths and living rooms may line up too. Each role rolls
/// its own layout-hash gate and, on a hit, converts one chain of two
/// or three leftover bedrooms (the `find_spare_chain` mechanism of
/// Issue #54) to that role. Like the extra kitchens these are
/// additions outside the blocks: the #47 guarantees (one full water
/// block, the living continuation, the bedroom + closet pair) are
/// formed first and never touched, the start/genkan roles are never
/// converted (only leftover bedrooms are eligible), and every roll
/// is a geometry hash — no rng consumed, no positional signal.
/// Staircases are deliberately not part of this pass: clusters of
/// staircases already exist as the Issue #45 anomaly, and the two
/// mechanisms must not fight.
fn assign_role_runs(rooms: &mut [Room], adj: &[Vec<usize>], in_block: &[bool]) {
    let spare = |rooms: &[Room], i: usize| rooms[i].role == RoomRole::Bedroom && !in_block[i];
    for (role, salt, chance) in [
        (RoomRole::Toilet, 581, TOILET_RUN_CHANCE_PCT),
        (RoomRole::Bath, 582, BATH_RUN_CHANCE_PCT),
        (RoomRole::Living, 583, LIVING_RUN_CHANCE_PCT),
    ] {
        if layout_roll(rooms, salt) >= chance {
            continue;
        }
        if let Some(chain) = find_spare_chain(rooms, adj, spare, true) {
            for i in chain {
                rooms[i].role = role;
            }
        }
    }
}

/// Chance (percent, rolled on the whole-layout hash) that a floor
/// grows a consecutive cluster of fake Nobita's rooms (Issue #58).
pub const NOBITA_CLUSTER_CHANCE_PCT: u64 = 10;
/// Per-room chance (per mille, rolled on the room's own mixed
/// geometry hash) that a leftover bedroom carries the Nobita
/// furniture set on its own (Issue #58). A standard floor holds
/// some twenty spare bedrooms, so even a per-mille rate compounds:
/// at 25 per mille two floors in three grew a fake — too common
/// for a decoy. 8 per mille lands at roughly one floor in three
/// (measured in the tests).
pub const NOBITA_SOLO_PER_MILLE: u64 = 8;

/// Fake Nobita's rooms (Issue #58): the furniture set that dresses a
/// bedroom as "Nobita's room" — desk, closet and the green carpet —
/// is not unique to the real start and goal rooms. Leftover bedrooms
/// outside the blocks may carry the same set, in a consecutive
/// cluster on the cluster roll or one room at a time on the solo
/// roll, so a player who finds a desk, a closet and a green carpet
/// still cannot tell whether the garagara waits there: the ONLY
/// distinction of the real goal room is the garagara itself
/// (Issue #55), and fakes never receive one. Rolled on geometry
/// hashes like everything in this family — no rng consumed, no
/// positional signal. The flag only steers furniture and floor
/// material; roles, doors and blocks are untouched.
fn assign_nobita_fakes(rooms: &mut [Room], adj: &[Vec<usize>], in_block: &[bool]) {
    let spare = |rooms: &[Room], i: usize| rooms[i].role == RoomRole::Bedroom && !in_block[i];

    if layout_roll(rooms, 584) < NOBITA_CLUSTER_CHANCE_PCT {
        if let Some(chain) = find_spare_chain(rooms, adj, spare, true) {
            for i in chain {
                rooms[i].nobita = true;
            }
        }
    }
    for i in 0..rooms.len() {
        if spare(rooms, i)
            && !rooms[i].nobita
            && mix64(block_jitter(rooms, &[i])) % 1000 < NOBITA_SOLO_PER_MILLE
        {
            rooms[i].nobita = true;
        }
    }
}

/// A connection belongs to a pair of regions, not to each wall cell.
struct Connection {
    a: usize,
    b: usize,
    candidates: Vec<(usize, usize)>,
    /// Seam crossings (Issue #44): paired openings on the two border
    /// ring lines, which are adjacent on the torus.
    seam: Vec<SeamOpening>,
}

/// Which map axis a seam opening crosses (Issue #44).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SeamAxis {
    /// East-west crossing: cells (width - 1, y) and (0, y).
    X,
    /// North-south crossing: cells (x, height - 1) and (x, 0).
    Y,
}

/// A paired opening across the map seam (Issue #44). Generated floors
/// are a torus: the west ring column touches the east ring column and
/// the north ring row touches the south ring row, so a crossing writes
/// BOTH ring cells together — a door on each side (door<->door), a
/// window on each side, or open interior when both sides are the same
/// region — and a door never faces a wall or VOID across the seam.
#[derive(Clone, Copy, Debug)]
struct SeamOpening {
    cells: [(usize, usize); 2],
    axis: SeamAxis,
}

fn root(parent: &mut [usize], mut n: usize) -> usize {
    while parent[n] != n {
        parent[n] = parent[parent[n]];
        n = parent[n];
    }
    n
}

/// The role of a region: rooms carry their own role; corridor regions
/// report `None`. Corridor regions are numbered from `rooms.len()`
/// upward — since Issue #33 a floor can hold several corridor segments
/// (a main corridor plus directly joined branch segments), so
/// `corridor_id` is the FIRST corridor region id and every id from
/// there on is a corridor.
fn role_of(rooms: &[Room], corridor_id: Option<usize>, id: usize) -> Option<RoomRole> {
    if corridor_id.is_some_and(|base| id >= base) {
        None
    } else {
        rooms.get(id).map(|r| r.role)
    }
}

/// Door tile for an opening, decided by the roles on BOTH sides.
/// Symmetric in the pair, so a door is the same door from either side
/// (door<->door, never door<->window).
fn door_for(rooms: &[Room], corridor_id: Option<usize>, a: usize, b: usize) -> TileType {
    let roles = [
        role_of(rooms, corridor_id, a),
        role_of(rooms, corridor_id, b),
    ];
    if roles.contains(&Some(RoomRole::Genkan)) {
        TILE_DOOR_GENKAN
    } else if roles
        .iter()
        .any(|r| matches!(r, Some(RoomRole::Toilet) | Some(RoomRole::Bath)))
    {
        TILE_DOOR_TOILET
    } else if roles.contains(&Some(RoomRole::Kitchen)) {
        TILE_DOOR_KITCHEN
    } else {
        TILE_DOOR_FUSUMA
    }
}

/// A pass-through window may only join living/bedroom space (a room or the
/// corridor). Water rooms and the genkan never open through a window, and
/// windows are only ever added as extra loops, so no room's only entrance
/// is a window.
fn window_allowed(rooms: &[Room], corridor_id: Option<usize>, a: usize, b: usize) -> bool {
    let ok = |id: usize| match role_of(rooms, corridor_id, id) {
        None => true, // corridor
        Some(role) => matches!(role, RoomRole::Living | RoomRole::Bedroom),
    };
    ok(a) && ok(b)
}

fn connect_regions(
    map: &mut NobiscuitMap,
    rooms: &[Room],
    owner: &[usize],
    corridor_id: Option<usize>,
    blocks: &BlockReport,
    rng: &mut impl Rng,
) -> AnomalyReport {
    let width = map.width();
    let height = map.height();
    let mut pairs: BTreeMap<(usize, usize), Vec<(usize, usize)>> = BTreeMap::new();
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            if map.get(x as i32, y as i32) != Some(TILE_WALL) {
                continue;
            }
            for (dx, dy) in [(1isize, 0isize), (0, 1)] {
                let at = |ox: isize, oy: isize| {
                    owner[(y as isize + oy) as usize * width + (x as isize + ox) as usize]
                };
                let a = at(-dx, -dy);
                let b = at(dx, dy);
                if a == usize::MAX || b == usize::MAX || a == b {
                    continue;
                }
                // Leave a jamb on either end. The diagonal cells beside the
                // opening must belong to the same region or be wall (a corner
                // post where a perpendicular partition meets). Requiring them
                // to be region floor, as #35 did, would seal every 2-cell-wide
                // room: at Issue #4 sizes a short room side has no middle cell.
                let diag_ok =
                    |owner_v: usize, region: usize| owner_v == region || owner_v == usize::MAX;
                if !diag_ok(at(-dx + dy, -dy + dx), a)
                    || !diag_ok(at(-dx - dy, -dy - dx), a)
                    || !diag_ok(at(dx + dy, dy + dx), b)
                    || !diag_ok(at(dx - dy, dy - dx), b)
                {
                    continue;
                }
                pairs.entry((a.min(b), a.max(b))).or_default().push((x, y));
            }
        }
    }
    // Seam pairs (Issue #44): the two border ring lines are adjacent on
    // the torus — column width-1 touches column 0, row height-1 touches
    // row 0. A crossing joins the region touching one edge with the
    // region touching the opposite edge in the same row/column, through
    // a paired opening written on both ring cells. The jamb rule
    // mirrors the interior one: the diagonal cells beside the opening
    // on each side must belong to the same region or be wall. A pair
    // whose two sides are the same region is kept (a == b): opening it
    // makes that region continuous with itself across the seam.
    let mut seam_pairs: BTreeMap<(usize, usize), Vec<SeamOpening>> = BTreeMap::new();
    let diag_ok = |owner_v: usize, region: usize| owner_v == region || owner_v == usize::MAX;
    for y in 1..height - 1 {
        let a = owner[y * width + (width - 2)];
        let b = owner[y * width + 1];
        if a == usize::MAX || b == usize::MAX {
            continue;
        }
        if !diag_ok(owner[(y - 1) * width + (width - 2)], a)
            || !diag_ok(owner[(y + 1) * width + (width - 2)], a)
            || !diag_ok(owner[(y - 1) * width + 1], b)
            || !diag_ok(owner[(y + 1) * width + 1], b)
        {
            continue;
        }
        seam_pairs
            .entry((a.min(b), a.max(b)))
            .or_default()
            .push(SeamOpening {
                cells: [(width - 1, y), (0, y)],
                axis: SeamAxis::X,
            });
    }
    for x in 1..width - 1 {
        let a = owner[(height - 2) * width + x];
        let b = owner[width + x];
        if a == usize::MAX || b == usize::MAX {
            continue;
        }
        if !diag_ok(owner[(height - 2) * width + (x - 1)], a)
            || !diag_ok(owner[(height - 2) * width + (x + 1)], a)
            || !diag_ok(owner[width + (x - 1)], b)
            || !diag_ok(owner[width + (x + 1)], b)
        {
            continue;
        }
        seam_pairs
            .entry((a.min(b), a.max(b)))
            .or_default()
            .push(SeamOpening {
                cells: [(x, height - 1), (x, 0)],
                axis: SeamAxis::Y,
            });
    }
    let mut edges: Vec<Connection> = pairs
        .into_iter()
        .map(|((a, b), candidates)| Connection {
            a,
            b,
            candidates,
            seam: seam_pairs.remove(&(a, b)).unwrap_or_default(),
        })
        .collect();
    for ((a, b), seam) in seam_pairs {
        edges.push(Connection {
            a,
            b,
            candidates: Vec::new(),
            seam,
        });
    }
    edges.shuffle(rng);
    // Corridor regions are the ids from `corridor_id` upward (Issue #33:
    // a floor may hold several corridor segments).
    let is_corridor = |id: usize| corridor_id.is_some_and(|base| id >= base);
    let is_cc = |e: &Connection| is_corridor(e.a) && is_corridor(e.b);
    // Room pairs inside one spatial block (Issue #47).
    let is_block_pair = |e: &Connection| e.a != e.b && blocks.is_block_pair(e.a, e.b);
    // Region ids run over rooms and every corridor segment; derive the
    // count from the owner grid so multi-corridor floors (Issue #33)
    // size the union-find correctly.
    let region_count = owner
        .iter()
        .copied()
        .filter(|&v| v != usize::MAX)
        .max()
        .map_or(0, |m| m + 1);
    let mut parent: Vec<_> = (0..region_count).collect();
    let mut selected = vec![false; edges.len()];
    let mut is_window = vec![false; edges.len()];
    let mut degree = vec![0usize; region_count];

    // Spanning tree first. Corridor-facing edges go first so every room on
    // the corridor opens onto it; the rest of the tree links room to room.
    // Tree edges are always doors, which is what guarantees every region
    // has a door entrance.
    let mut order: Vec<usize> = (0..edges.len()).collect();
    order.sort_by_key(|&i| {
        let e = &edges[i];
        if e.candidates.is_empty() && !e.seam.is_empty() {
            // Seam-only pairs go last (Issue #44): the interior wall
            // graph already connects every region, so the tree never
            // makes a region depend on a seam crossing — crossings are
            // extra routes (loops / forced guarantees below), and the
            // flat projection of the floor stays connected too.
            3
        } else if is_cc(e) {
            0 // corridor network first: segments join before rooms hang off them
        } else if is_corridor(e.a) || is_corridor(e.b) {
            1
        } else {
            2
        }
    });
    for &i in &order {
        let e = &edges[i];
        let a = root(&mut parent, e.a);
        let b = root(&mut parent, e.b);
        if a != b {
            selected[i] = true;
            parent[a] = b;
            degree[e.a] += 1;
            degree[e.b] += 1;
        }
    }

    // Blocks (Issue #47): every intra-block pair that shares an
    // interior wall is opened as a door, so a block's rooms connect
    // room to room directly — the block reads as one part of the
    // house and never routes its internal traffic through a corridor.
    // Like the tree edges these keep placement phase 0: the pillar
    // repair may relocate a block opening within its pair but never
    // remove it. That pre-selection is also what carries the
    // no-window-inside-a-block invariant (a block pair is never
    // unselected when the window passes run); the window selections
    // below additionally exclude block pairs as defense in depth.
    for (i, e) in edges.iter().enumerate() {
        if !selected[i] && is_block_pair(e) && !e.candidates.is_empty() {
            selected[i] = true;
            degree[e.a] += 1;
            degree[e.b] += 1;
        }
    }

    // Anomalies (Issue #45): rolled per floor, after the tree (so every
    // region keeps its door entrance) and before the loop passes, so
    // they never consume the loop budget. They keep placement phase 0
    // (like tree edges): the pillar repair may relocate an anomaly
    // opening within its pair but never remove it, so a rolled anomaly
    // cannot be repaired away. Anchors and lines are drawn uniformly,
    // never from position, so an anomaly cannot act as a landmark.
    let mut door_zone: HashSet<usize> = HashSet::new();
    let mut door_zone_edges: HashSet<usize> = HashSet::new();
    if rng.gen_bool(ANOMALY_DOOR_ZONE_CHANCE) {
        // ドアだらけ: pick an anchor region uniformly; the zone is the
        // anchor plus every region sharing a wall with it. Every
        // still-unopened pair inside the zone is opened as a door, so
        // the zone's walls carry door after door and no window is ever
        // mixed in. The loop passes refuse edges touching the zone,
        // and the forced window below does too unless no other pair
        // can carry its guarantee.
        let mut anchors: Vec<usize> = (0..region_count).collect();
        anchors.shuffle(rng);
        for anchor in anchors {
            let mut zone: HashSet<usize> = HashSet::from([anchor]);
            for e in &edges {
                if e.a == anchor {
                    zone.insert(e.b);
                }
                if e.b == anchor {
                    zone.insert(e.a);
                }
            }
            if zone.len() < DOOR_ZONE_MIN_REGIONS {
                continue;
            }
            let internal: Vec<usize> = (0..edges.len())
                .filter(|&i| {
                    !selected[i]
                        && edges[i].a != edges[i].b
                        && !is_cc(&edges[i])
                        && zone.contains(&edges[i].a)
                        && zone.contains(&edges[i].b)
                })
                .collect();
            if internal.len() < DOOR_ZONE_MIN_EDGES {
                continue;
            }
            for &i in &internal {
                selected[i] = true;
                is_window[i] = false;
                degree[edges[i].a] += 1;
                degree[edges[i].b] += 1;
                door_zone_edges.insert(i);
            }
            door_zone = zone;
            break;
        }
    }
    let touches_door_zone = |e: &Connection| {
        !door_zone.is_empty() && (door_zone.contains(&e.a) || door_zone.contains(&e.b))
    };
    // 窓だらけ: pick a straight interior wall line (a wall row or
    // column) carrying enough still-unopened window-eligible pairs and
    // open them all as windows along it, so the partition reads as one
    // long run of windows with jambs between them. Placement is
    // restricted to candidates on the line (see the placement phase).
    let mut window_run: Option<WindowRun> = None;
    let mut run_restrict: HashMap<usize, (bool, usize)> = HashMap::new();
    let mut run_line_ban: HashSet<usize> = HashSet::new();
    if rng.gen_bool(ANOMALY_WINDOW_RUN_CHANCE) {
        // A candidate cell sits on a horizontal wall line only when
        // the pair's regions are north/south of it, and on a vertical
        // line only when they are east/west: a pair can border its
        // neighbour along either orientation, and matching on the
        // coordinate alone would mix the two (an east/west pair has
        // candidates at many rows, but only one column is its wall).
        let on_line = |e: &Connection, horizontal: bool, line: usize| {
            e.candidates.iter().any(|&(cx, cy)| {
                if horizontal {
                    cy == line
                        && cy >= 1
                        && cy + 1 < height
                        && owner[(cy - 1) * width + cx] != usize::MAX
                        && owner[(cy + 1) * width + cx] != usize::MAX
                } else {
                    cx == line
                        && cx >= 1
                        && cx + 1 < width
                        && owner[cy * width + cx - 1] != usize::MAX
                        && owner[cy * width + cx + 1] != usize::MAX
                }
            })
        };
        let line_edges = |horizontal: bool, line: usize| -> Vec<usize> {
            (0..edges.len())
                .filter(|&i| {
                    let e = &edges[i];
                    !selected[i]
                        && e.a != e.b
                        && !is_cc(e)
                        && !touches_door_zone(e)
                        && !is_block_pair(e)
                        && window_allowed(rooms, corridor_id, e.a, e.b)
                        && on_line(e, horizontal, line)
                })
                .collect()
        };
        // A run is a contiguous CHAIN of pairs along the line, not
        // necessarily the whole line: consecutive pairs join the
        // chain only while their on-line candidate ranges stay
        // within 9 cells of each other (next pair's farthest
        // candidate minus the previous pair's nearest), which
        // guarantees the placed windows land at most 9 apart no
        // matter which safe candidate placement picks. Anything
        // that interrupts the line — a tree door, a block pair
        // (Issue #47: a block's internal opening is a door), a
        // water pair — simply ends the chain there; the run and the
        // block are both composed parts and neither yields.
        let line_positions = |e: &Connection, horizontal: bool, line: usize| -> Vec<usize> {
            e.candidates
                .iter()
                .copied()
                .filter(|&(cx, cy)| {
                    if horizontal {
                        cy == line
                            && cy >= 1
                            && cy + 1 < height
                            && owner[(cy - 1) * width + cx] != usize::MAX
                            && owner[(cy + 1) * width + cx] != usize::MAX
                    } else {
                        cx == line
                            && cx >= 1
                            && cx + 1 < width
                            && owner[cy * width + cx - 1] != usize::MAX
                            && owner[cy * width + cx + 1] != usize::MAX
                    }
                })
                .map(|(cx, cy)| if horizontal { cx } else { cy })
                .collect()
        };
        let mut lines: Vec<(bool, usize, Vec<usize>)> = Vec::new();
        for (horizontal, line) in (1..height - 1)
            .map(|y| (true, y))
            .chain((1..width - 1).map(|x| (false, x)))
        {
            let es = line_edges(horizontal, line);
            if es.len() < WINDOW_RUN_MIN_OPENINGS {
                continue;
            }
            let mut ranged: Vec<(usize, usize, usize)> = es
                .iter()
                .map(|&i| {
                    let pos = line_positions(&edges[i], horizontal, line);
                    (
                        i,
                        *pos.iter().min().unwrap_or(&0),
                        *pos.iter().max().unwrap_or(&0),
                    )
                })
                .collect();
            ranged.sort_by_key(|&(_, lo, _)| lo);
            let mut chain: Vec<usize> = Vec::new();
            let mut prev_min = 0usize;
            for (i, lo, hi) in ranged {
                if !chain.is_empty() && hi - prev_min > 9 {
                    if chain.len() >= WINDOW_RUN_MIN_OPENINGS {
                        lines.push((horizontal, line, chain.clone()));
                    }
                    chain.clear();
                }
                chain.push(i);
                prev_min = lo;
            }
            if chain.len() >= WINDOW_RUN_MIN_OPENINGS {
                lines.push((horizontal, line, chain));
            }
        }
        if let Some((horizontal, line, es)) = lines.choose(rng).cloned() {
            for &i in &es {
                selected[i] = true;
                is_window[i] = true;
                degree[edges[i].a] += 1;
                degree[edges[i].b] += 1;
                run_restrict.insert(i, (horizontal, line));
            }
            window_run = Some(WindowRun {
                horizontal,
                line,
                openings: es.len(),
            });
            // The line belongs to the run: any OTHER pair with a
            // candidate on the same line is barred from becoming a
            // window in the passes below (it may still open as a
            // door). Since Issue #47 a run is a chain along part of
            // the line, and a stray loop window further down the
            // same wall would read as part of the run while sitting
            // far outside its 9-cell spacing.
            for (j, e) in edges.iter().enumerate() {
                if !es.contains(&j) && e.a != e.b && on_line(e, horizontal, line) {
                    run_line_ban.insert(j);
                }
            }
        }
    }
    let report = AnomalyReport {
        door_zone: if door_zone.is_empty() {
            None
        } else {
            let mut ids: Vec<usize> = door_zone.iter().copied().collect();
            ids.sort_unstable();
            Some(ids)
        },
        window_run,
    };

    // Extra loops: rooms left as dead ends (a single door) get a second
    // opening first; only then are remaining pairs filled in, up to about
    // 30% of the leftover pairs. Loop edges between living/bedroom space
    // may become pass-through windows (window<->window from both sides).
    let remaining: Vec<usize> = (0..edges.len()).filter(|&i| !selected[i]).collect();
    let loop_budget = (remaining.len() * 30).div_ceil(100);
    let mut loops = 0;
    for pass in 0..2 {
        for &i in &remaining {
            if selected[i] || loops >= loop_budget {
                continue;
            }
            let e = &edges[i];
            if pass == 0 && degree[e.a] > 1 && degree[e.b] > 1 {
                continue; // first pass: only rescue dead ends
            }
            selected[i] = true;
            // A corridor<->corridor junction is an open passage, never a
            // window (Issue #33), so cc edges are excluded here.
            // A same-region seam edge (a == b, Issue #44) always opens
            // as plain interior, never as a window, so it must not be
            // flagged as one — the guarantees below count flags.
            is_window[i] = e.a != e.b
                && !is_cc(e)
                && !touches_door_zone(e)
                && !is_block_pair(e)
                && !run_line_ban.contains(&i)
                && window_allowed(rooms, corridor_id, e.a, e.b)
                && rng.gen_bool(0.5);
            degree[e.a] += 1;
            degree[e.b] += 1;
            loops += 1;
        }
    }

    // A same-region seam edge (a == b, Issue #44) is not a room PAIR:
    // its opening is plain interior, so it can neither satisfy nor
    // fulfil the room-to-room door guarantee below.
    let is_room_pair = |e: &Connection| e.a != e.b && e.a < rooms.len() && e.b < rooms.len();
    // The guarantees below count only pairs with an INTERIOR wall: a
    // room pair joined solely across the seam (the westmost and
    // eastmost rooms of one band, say) can satisfy the letter of the
    // guarantee with a seam door while the floor's flat projection has
    // no room-to-room door at all. Interior pairs are preferred at
    // every step; the seam-only forms remain as fallbacks for floors
    // where no interior pair exists.
    let is_interior_pair = |e: &Connection| is_room_pair(e) && !e.candidates.is_empty();
    // Keep at least one direct room-to-room door and, where an eligible
    // pair exists, at least one room-to-room window route.
    let mut forced: Vec<usize> = Vec::new();
    if !edges
        .iter()
        .enumerate()
        .any(|(i, e)| selected[i] && !is_window[i] && is_interior_pair(e))
    {
        if let Some(i) = edges
            .iter()
            .enumerate()
            .find(|(i, e)| !selected[*i] && is_interior_pair(e))
            .map(|(i, _)| i)
            .or_else(|| {
                edges
                    .iter()
                    .enumerate()
                    .find(|(i, e)| !selected[*i] && is_room_pair(e))
                    .map(|(i, _)| i)
            })
        {
            selected[i] = true;
            forced.push(i);
        }
        // If no unopened room pair exists, the selected set already
        // decides the floor's room-pair doors: tree and zone room-pair
        // edges are always doors (a tree room-pair edge may be
        // seam-only, which is why the check above counts interior
        // pairs). A demote-a-window rescue for the residual case was
        // removed in review: instrumented sweeps over thousands of
        // floors never reached it, and untested guarantee code is
        // worse than the empirical result — the interior-door test
        // sweeps pin the outcome instead.
    }
    if !edges
        .iter()
        .enumerate()
        .any(|(i, e)| selected[i] && is_window[i] && !e.candidates.is_empty())
    {
        // Prefer a pair that does not touch the door zone (Issue #45:
        // no window opens into the zone) and shares an interior wall
        // (a seam-only window pair does not make a window route in the
        // flat projection); fall back step by step so the route
        // guarantee still holds on cramped floors.
        let find_window = |allow_zone: bool, interior_only: bool, allow_run_line: bool| {
            edges
                .iter()
                .enumerate()
                .find(|(i, e)| {
                    !selected[*i]
                        && e.a != e.b
                        && !is_cc(e)
                        && (allow_zone || !touches_door_zone(e))
                        && !is_block_pair(e)
                        && (allow_run_line || !run_line_ban.contains(i))
                        && (!interior_only || !e.candidates.is_empty())
                        && window_allowed(rooms, corridor_id, e.a, e.b)
                })
                .map(|(i, _)| i)
        };
        // Fallback order: interior pairs before seam-only pairs at
        // every step (a seam-only window makes no window route in
        // the flat projection), and within each of those tiers the
        // run-line ban (Issue #47, cosmetic) yields before the
        // interior preference does; the door-zone avoidance is the
        // innermost preference.
        if let Some(i) = find_window(false, true, false)
            .or_else(|| find_window(true, true, false))
            .or_else(|| find_window(false, true, true))
            .or_else(|| find_window(true, true, true))
            .or_else(|| find_window(false, false, false))
            .or_else(|| find_window(true, false, false))
            .or_else(|| find_window(false, false, true))
            .or_else(|| find_window(true, false, true))
        {
            selected[i] = true;
            is_window[i] = true;
            forced.push(i);
        }
    }

    // Placement phase per edge: 0 = spanning tree, 1 = loop, 2 = forced
    // guarantee. The pillar repair below may remove loop openings and
    // relocate tree/forced ones, never the reverse.
    let mut phase = vec![0u8; edges.len()];
    for &i in &remaining {
        if selected[i] {
            phase[i] = 1;
        }
    }
    for &i in &forced {
        phase[i] = 2;
    }
    // Opening bookkeeping for the pillar repair (Issue #44): every
    // candidate cell knows its edge, every placed opening knows its
    // phase, and the two cells of a seam opening know each other, so
    // the repair can move or remove a seam pair atomically.
    let mut cell_edge: HashMap<(usize, usize), usize> = HashMap::new();
    for (i, e) in edges.iter().enumerate() {
        for &c in &e.candidates {
            cell_edge.entry(c).or_insert(i);
        }
        for s in &e.seam {
            for &c in &s.cells {
                cell_edge.entry(c).or_insert(i);
            }
        }
    }
    // Tile for a seam opening of edge `e`: open interior when both
    // sides are the same region (the region continues into itself) or
    // a corridor pair, a window pair for window loop edges, otherwise
    // the pair's door on both ring cells (door<->door).
    let seam_tile = |e: &Connection, window: bool| -> TileType {
        if e.a == e.b || is_cc(e) {
            TILE_EMPTY
        } else if window {
            TILE_WINDOW_PASS
        } else {
            door_for(rooms, corridor_id, e.a, e.b)
        }
    };
    let mut partner: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
    let mut opening_phase: HashMap<(usize, usize), u8> = HashMap::new();
    let mut seam_axes: HashSet<SeamAxis> = HashSet::new();
    let mut junction_groups: Vec<Vec<(usize, usize)>> = Vec::new();
    // Door-zone openings already placed (Issue #45): zone edges prefer
    // the candidate nearest the growing cluster, so the zone's doors
    // bunch into runs of neighbouring doors instead of scattering.
    let mut placed_zone_cells: Vec<(usize, usize)> = Vec::new();
    for (i, e) in edges.iter().enumerate() {
        if !selected[i] {
            continue;
        }
        if is_cc(e) {
            // Corridor<->corridor: the shared wall is removed outright
            // (an open passage — not a door, not a window), so the
            // type-consistency rule is untouched (Issue #33).
            junction_groups.push(place_junction(map, e));
            continue;
        }
        // Interior openings are preferred whenever the pair shares an
        // interior wall (Issue #44): a seam opening is an extra route,
        // never a region's only lifeline, so the flat projection of
        // the floor stays connected as well as the torus itself.
        // Window-run edges (Issue #45) are first scoped to candidates
        // on the run's wall line; the pillar-safe filter and the
        // fallbacks then work exactly as for ordinary edges, widening
        // only when the line itself offers nothing safe.
        let restrict = run_restrict.get(&i).copied();
        let in_scope = |c: &(usize, usize)| match restrict {
            Some((true, line)) => {
                c.1 == line
                    && c.1 >= 1
                    && c.1 + 1 < height
                    && owner[(c.1 - 1) * width + c.0] != usize::MAX
                    && owner[(c.1 + 1) * width + c.0] != usize::MAX
            }
            Some((false, line)) => {
                c.0 == line
                    && c.0 >= 1
                    && c.0 + 1 < width
                    && owner[c.1 * width + c.0 - 1] != usize::MAX
                    && owner[c.1 * width + c.0 + 1] != usize::MAX
            }
            None => true,
        };
        let scoped: Vec<(usize, usize)> = e
            .candidates
            .iter()
            .copied()
            .filter(|c| in_scope(c))
            .collect();
        let safe: Vec<(usize, usize)> = scoped
            .iter()
            .copied()
            .filter(|&(x, y)| !would_isolate_pillar(map, x, y))
            .collect();
        let pool = if !safe.is_empty() {
            &safe
        } else if !scoped.is_empty() {
            &scoped
        } else {
            &e.candidates
        };
        // Door-zone edges (Issue #45) pick the pool candidate nearest
        // an already-placed zone opening (ties broken at random), so
        // doors land beside doors along the zone's walls.
        let pick = if door_zone_edges.contains(&i) && !placed_zone_cells.is_empty() {
            let nearest = |c: &(usize, usize)| {
                placed_zone_cells
                    .iter()
                    .map(|&p| c.0.abs_diff(p.0) + c.1.abs_diff(p.1))
                    .min()
                    .unwrap_or(usize::MAX)
            };
            let best = pool.iter().map(&nearest).min().unwrap_or(usize::MAX);
            let tied: Vec<(usize, usize)> = pool
                .iter()
                .copied()
                .filter(|c| nearest(c) == best)
                .collect();
            tied.choose(rng).copied()
        } else {
            pool.choose(rng).copied()
        };
        if let Some((x, y)) = pick {
            map.set(
                x,
                y,
                if is_window[i] {
                    TILE_WINDOW_PASS
                } else {
                    door_for(rooms, corridor_id, e.a, e.b)
                },
            );
            opening_phase.insert((x, y), phase[i]);
            if door_zone_edges.contains(&i) {
                placed_zone_cells.push((x, y));
            }
        } else if let Some(s) = e
            .seam
            .iter()
            .find(|s| !would_isolate_pillar_pair(map, &s.cells))
            .or_else(|| e.seam.first())
        {
            let s = *s;
            place_seam_opening(
                map,
                &s,
                seam_tile(e, is_window[i]),
                phase[i],
                &mut partner,
                &mut opening_phase,
                &mut seam_axes,
            );
            if door_zone_edges.contains(&i) {
                placed_zone_cells.extend(s.cells);
            }
        }
    }
    // Seam guarantees (Issue #44): each axis needs at least one real
    // crossing, or the wrap is theoretical only and the player could
    // never actually leave through that edge. Place a door pair (open
    // interior for a same-region pair) on the first edge offering a
    // seam candidate of that axis whose cells are both still wall.
    for axis in [SeamAxis::X, SeamAxis::Y] {
        if seam_axes.contains(&axis) {
            continue;
        }
        let both_wall = |s: &SeamOpening, map: &NobiscuitMap| {
            s.axis == axis
                && s.cells
                    .iter()
                    .all(|&c| map.get(c.0 as i32, c.1 as i32) == Some(TILE_WALL))
        };
        let found = edges.iter().enumerate().find_map(|(i, e)| {
            e.seam
                .iter()
                .find(|s| both_wall(s, map) && !would_isolate_pillar_pair(map, &s.cells))
                .or_else(|| e.seam.iter().find(|s| both_wall(s, map)))
                .map(|s| (i, *s))
        });
        if let Some((i, s)) = found {
            let tile = seam_tile(&edges[i], false);
            place_seam_opening(
                map,
                &s,
                tile,
                2,
                &mut partner,
                &mut opening_phase,
                &mut seam_axes,
            );
        }
    }
    let interior_room_pair: Vec<bool> = edges
        .iter()
        .map(|e| is_room_pair(e) && !e.candidates.is_empty())
        .collect();
    repair_pillars(
        map,
        &edges,
        &mut opening_phase,
        &mut partner,
        &cell_edge,
        &interior_room_pair,
    );
    repair_junction_pillars(map, &mut junction_groups);
    report
}

/// Write one seam opening (Issue #44): both ring cells get the same
/// tile, and the pairing is recorded for the pillar repair, which must
/// always move or remove the two cells together.
#[allow(clippy::too_many_arguments)]
fn place_seam_opening(
    map: &mut NobiscuitMap,
    opening: &SeamOpening,
    tile: TileType,
    phase: u8,
    partner: &mut HashMap<(usize, usize), (usize, usize)>,
    opening_phase: &mut HashMap<(usize, usize), u8>,
    seam_axes: &mut HashSet<SeamAxis>,
) {
    let [c0, c1] = opening.cells;
    map.set(c0.0, c0.1, tile);
    map.set(c1.0, c1.1, tile);
    partner.insert(c0, c1);
    partner.insert(c1, c0);
    opening_phase.insert(c0, phase);
    opening_phase.insert(c1, phase);
    seam_axes.insert(opening.axis);
}

/// Open a corridor<->corridor junction (Issue #33): remove the shared
/// wall over up to two adjacent cells, so the passage keeps the
/// corridors' width instead of becoming a one-cell choke. A short
/// overlap with no adjacent pair falls back to a single open cell.
/// Returns the opened cells (the junction group).
fn place_junction(map: &mut NobiscuitMap, e: &Connection) -> Vec<(usize, usize)> {
    let mut cands = e.candidates.clone();
    cands.sort_unstable();
    let pair = cands
        .windows(2)
        .find(|w| {
            let (a, b) = (w[0], w[1]);
            (b.0 == a.0 + 1 && b.1 == a.1) || (b.1 == a.1 + 1 && b.0 == a.0)
        })
        .map(|w| (w[0], w[1]));
    let mut opened = Vec::new();
    if let Some((a, b)) = pair {
        for c in [a, b] {
            if !would_isolate_pillar(map, c.0, c.1) {
                map.set(c.0, c.1, TILE_EMPTY);
                opened.push(c);
            }
        }
    }
    if opened.is_empty() {
        // Last resort: if every candidate would isolate a pillar, open
        // the first one anyway — connectivity outranks the pillar, and
        // the resulting length-1 group is one repair_junction_pillars
        // cannot shrink (it must keep one open cell). With the >=4-cell
        // overlap the generators guarantee, a non-isolating candidate
        // exists in practice; this path is purely defensive.
        let pick = cands
            .iter()
            .copied()
            .find(|&(x, y)| !would_isolate_pillar(map, x, y))
            .or_else(|| cands.first().copied());
        if let Some((x, y)) = pick {
            map.set(x, y, TILE_EMPTY);
            opened.push((x, y));
        }
    }
    opened
}

/// Junction counterpart of `repair_pillars`: if opening a junction left
/// a wall cell standing alone as a pillar, close one of the junction's
/// cells back up. A group always keeps at least one open cell, so the
/// two corridor segments stay connected.
fn repair_junction_pillars(map: &mut NobiscuitMap, groups: &mut [Vec<(usize, usize)>]) {
    let width = map.width();
    let height = map.height();
    // Scan ALL pillars per pass: an early pillar that no junction can
    // fix must not stop the pass from reaching a later junction-adjacent
    // one. Repeat until a full pass makes no progress.
    for _ in 0..64 {
        let mut progressed = false;
        let pillars: Vec<(usize, usize)> = (1..height - 1)
            .flat_map(|y| (1..width - 1).map(move |x| (x, y)))
            .filter(|&(x, y)| is_pillar_at(map, x, y))
            .collect();
        for (px, py) in pillars {
            // The snapshot can go stale within a pass: closing a cell
            // for one pillar may give a later snapshot pillar a solid
            // neighbour, so it is no longer a pillar. Re-check before
            // acting, or a junction cell would be closed for nothing.
            if !is_pillar_at(map, px, py) {
                continue;
            }
            for group in groups.iter_mut() {
                if group.len() < 2 {
                    continue;
                }
                if let Some(pos) = group.iter().position(|&(x, y)| {
                    (x as i32 - px as i32).abs() + (y as i32 - py as i32).abs() == 1
                }) {
                    let (x, y) = group.remove(pos);
                    map.set(x, y, TILE_WALL);
                    progressed = true;
                    break;
                }
            }
        }
        if !progressed {
            break;
        }
    }
}

/// A static solid cell: wall-like tiles that stay solid when doors open.
fn is_static_solid(map: &NobiscuitMap, x: i32, y: i32) -> bool {
    matches!(
        map.get(x, y),
        Some(TILE_WALL) | Some(TILE_SHOJI) | Some(TILE_WINDOW)
    )
}

/// Wrap a coordinate onto the torus (Issue #44): generated floors have
/// no border, so neighbour lookups cross the seam.
fn wrap_coord(v: i32, n: usize) -> usize {
    v.rem_euclid(n as i32) as usize
}

/// True when the wall cell at (x, y) has no static-solid neighbour, i.e.
/// it would stand alone as a pillar once the doors around it open.
/// Neighbours are taken on the torus (Issue #44), so ring cells beside
/// the seam are judged by the same rule as interior cells.
fn is_pillar_at(map: &NobiscuitMap, x: usize, y: usize) -> bool {
    let (w, h) = (map.width(), map.height());
    is_static_solid(map, x as i32, y as i32)
        && !DIRS4.iter().any(|&(dx, dy)| {
            is_static_solid(
                map,
                wrap_coord(x as i32 + dx, w) as i32,
                wrap_coord(y as i32 + dy, h) as i32,
            )
        })
}

/// Would placing an opening at (x, y) strand one of its wall neighbours
/// as a pillar? (This can happen at wall crossings when several pairs
/// open beside the same post, in any placement order.) Neighbours are
/// taken on the torus (Issue #44).
fn would_isolate_pillar(map: &NobiscuitMap, x: usize, y: usize) -> bool {
    let (w, h) = (map.width(), map.height());
    DIRS4.iter().any(|&(dx, dy)| {
        let (nx, ny) = (wrap_coord(x as i32 + dx, w), wrap_coord(y as i32 + dy, h));
        if map.get(nx as i32, ny as i32) != Some(TILE_WALL) {
            return false;
        }
        !DIRS4.iter().any(|&(ddx, ddy)| {
            let (mx, my) = (
                wrap_coord(nx as i32 + ddx, w),
                wrap_coord(ny as i32 + ddy, h),
            );
            (mx, my) != (x, y) && is_static_solid(map, mx as i32, my as i32)
        })
    })
}

/// Would placing BOTH cells of a seam opening strand one of their wall
/// neighbours as a pillar (Issue #44)? The two cells are torus-adjacent
/// to each other, so neither counts as the other's support, and a wall
/// neighbour keeps its support only from cells outside the pair.
fn would_isolate_pillar_pair(map: &NobiscuitMap, cells: &[(usize, usize); 2]) -> bool {
    let (w, h) = (map.width(), map.height());
    cells.iter().any(|&(cx, cy)| {
        DIRS4.iter().any(|&(dx, dy)| {
            let n = (wrap_coord(cx as i32 + dx, w), wrap_coord(cy as i32 + dy, h));
            if cells.contains(&n) || map.get(n.0 as i32, n.1 as i32) != Some(TILE_WALL) {
                return false;
            }
            !DIRS4.iter().any(|&(ddx, ddy)| {
                let m = (
                    wrap_coord(n.0 as i32 + ddx, w),
                    wrap_coord(n.1 as i32 + ddy, h),
                );
                !cells.contains(&m) && is_static_solid(map, m.0 as i32, m.1 as i32)
            })
        })
    })
}

fn is_opening_tile(tile: Option<TileType>) -> bool {
    matches!(
        tile,
        Some(
            TILE_DOOR_FUSUMA
                | TILE_DOOR_KITCHEN
                | TILE_DOOR_TOILET
                | TILE_DOOR_GENKAN
                | TILE_WINDOW_PASS
        )
    )
}

/// The cells of the opening that contains `c`: both cells of a seam
/// pair, or just `c` itself for an interior opening (Issue #44).
fn opening_cells(
    partner: &HashMap<(usize, usize), (usize, usize)>,
    c: (usize, usize),
) -> Vec<(usize, usize)> {
    match partner.get(&c) {
        Some(&p) => vec![c, p],
        None => vec![c],
    }
}

/// Post-placement guarantee: no wall cell is left as an isolated pillar.
/// Loop openings beside a pillar are removed (loops are redundant by
/// construction); tree/forced openings are relocated to another candidate
/// of the same region pair. Connectivity is never reduced: tree edges are
/// only ever moved, and loop edges are never load-bearing. Seam openings
/// are handled atomically — the two ring cells of a pair are removed or
/// relocated together, so a door never ends up facing a wall across the
/// seam (Issue #44). The pillar scan itself is torus-aware and covers
/// the ring lines as well as the interior.
#[allow(clippy::too_many_arguments)]
fn repair_pillars(
    map: &mut NobiscuitMap,
    edges: &[Connection],
    opening_phase: &mut HashMap<(usize, usize), u8>,
    partner: &mut HashMap<(usize, usize), (usize, usize)>,
    cell_edge: &HashMap<(usize, usize), usize>,
    interior_room_pair: &[bool],
) {
    let width = map.width();
    let height = map.height();
    // Opening cells belonging to loop edges (removable).
    let mut loop_cells: Vec<(usize, usize)> = opening_phase
        .iter()
        .filter(|(_, p)| **p == 1)
        .map(|(&c, _)| c)
        .collect();
    // Seam crossings per axis (Issue #44): the repair must never take
    // an axis's last crossing — loop removal below skips a pair that
    // is its axis's sole crossing, and relocation keeps a pair on its
    // own axis, so the per-axis guarantee placed before the repair
    // still holds after it.
    let pair_axis = |partner: &HashMap<(usize, usize), (usize, usize)>, c: (usize, usize)| {
        partner
            .get(&c)
            .map(|&p| if c.1 == p.1 { SeamAxis::X } else { SeamAxis::Y })
    };
    let mut seam_axis_count: HashMap<SeamAxis, usize> = HashMap::new();
    {
        let mut counted: HashSet<(usize, usize)> = HashSet::new();
        for &c in partner.keys() {
            if counted.insert(c.min(partner[&c])) {
                if let Some(axis) = pair_axis(partner, c) {
                    *seam_axis_count.entry(axis).or_insert(0) += 1;
                }
            }
        }
    }
    // Live count of interior room-to-room door openings: the door
    // guarantee is evaluated at selection time, but a loop door beside
    // a pillar is removable here — never remove the LAST one, or the
    // guarantee silently dies in the repair (Issue #45). Relocating
    // such a door within its pair is fine and keeps the count.
    let is_door_tile = |t: Option<TileType>| {
        matches!(
            t,
            Some(TILE_DOOR_FUSUMA | TILE_DOOR_KITCHEN | TILE_DOOR_TOILET | TILE_DOOR_GENKAN)
        )
    };
    let mut interior_door_count = {
        let mut counted: HashSet<usize> = HashSet::new();
        let mut n = 0;
        for &c in opening_phase.keys() {
            if let Some(&ei) = cell_edge.get(&c) {
                if interior_room_pair[ei]
                    && is_door_tile(map.get(c.0 as i32, c.1 as i32))
                    && counted.insert(ei)
                {
                    n += 1;
                }
            }
        }
        n
    };
    let is_door_at = |map: &NobiscuitMap, c: (usize, usize)| {
        is_door_tile(map.get(c.0 as i32, c.1 as i32))
            && cell_edge.get(&c).is_some_and(|&ei| interior_room_pair[ei])
    };
    for _ in 0..128 {
        let pillar = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .find(|&(x, y)| is_pillar_at(map, x, y));
        let Some((px, py)) = pillar else { break };
        let neighbours: Vec<(usize, usize)> = DIRS4
            .iter()
            .map(|&(dx, dy)| {
                (
                    wrap_coord(px as i32 + dx, width),
                    wrap_coord(py as i32 + dy, height),
                )
            })
            .filter(|&(x, y)| is_opening_tile(map.get(x as i32, y as i32)))
            .collect();
        // 1) Remove an adjacent loop opening (both cells of a seam
        // pair) — unless the pair is its axis's sole seam crossing,
        // or the opening is the floor's last interior room-to-room
        // door (its pair can still be relocated in step 2).
        if let Some(&(x, y)) = neighbours.iter().find(|c| {
            loop_cells.contains(c)
                && !matches!(
                    pair_axis(partner, **c),
                    Some(axis) if seam_axis_count.get(&axis).copied().unwrap_or(0) <= 1
                )
                && !(interior_door_count <= 1 && is_door_at(map, **c))
        }) {
            let removed_axis = pair_axis(partner, (x, y));
            let was_interior_door = is_door_at(map, (x, y));
            for c in opening_cells(partner, (x, y)) {
                map.set(c.0, c.1, TILE_WALL);
                loop_cells.retain(|&o| o != c);
                opening_phase.remove(&c);
                partner.remove(&c);
            }
            if let Some(axis) = removed_axis {
                *seam_axis_count.entry(axis).or_insert(0) -= 1;
            }
            if was_interior_door {
                interior_door_count -= 1;
            }
            continue;
        }
        // 2) Relocate an adjacent tree/forced opening within its pair.
        let mut fixed = false;
        for &(x, y) in &neighbours {
            let tile = map.get(x as i32, y as i32);
            let Some(&ei) = cell_edge.get(&(x, y)) else {
                continue;
            };
            let e = &edges[ei];
            let cells = opening_cells(partner, (x, y));
            let phase_i = opening_phase.get(&(x, y)).copied().unwrap_or(0);
            for &c in &cells {
                map.set(c.0, c.1, TILE_WALL);
            }
            // Relocation stays within the same kind of opening: a seam
            // pair moving to an interior cell would silently lose that
            // axis' crossing, and an interior opening moving across the
            // seam would leave its pair connected only through the wrap
            // (Issue #44 keeps both properties by construction).
            if cells.len() == 1 {
                // Alternative interior candidate of the same pair.
                let alt = e.candidates.iter().copied().find(|&c| {
                    !cells.contains(&c)
                        && map.get(c.0 as i32, c.1 as i32) == Some(TILE_WALL)
                        && !would_isolate_pillar(map, c.0, c.1)
                });
                if let Some(c) = alt {
                    map.set(c.0, c.1, tile.unwrap());
                    opening_phase.remove(&(x, y));
                    opening_phase.insert(c, phase_i);
                    fixed = true;
                    break;
                }
            } else {
                // Alternative seam opening of the same pair, on the
                // SAME axis: relocating an X pair onto a Y opening
                // would silently take the X axis's crossing away.
                let orig_axis = e
                    .seam
                    .iter()
                    .find(|s| s.cells.contains(&(x, y)))
                    .map(|s| s.axis);
                let alt_seam = e.seam.iter().find(|s| {
                    Some(s.axis) == orig_axis
                        && !cells.contains(&s.cells[0])
                        && s.cells
                            .iter()
                            .all(|&c| map.get(c.0 as i32, c.1 as i32) == Some(TILE_WALL))
                        && !would_isolate_pillar_pair(map, &s.cells)
                });
                if let Some(s) = alt_seam {
                    let s = *s;
                    for &c in &s.cells {
                        map.set(c.0, c.1, tile.unwrap());
                    }
                    for &old in &cells {
                        opening_phase.remove(&old);
                        partner.remove(&old);
                    }
                    partner.insert(s.cells[0], s.cells[1]);
                    partner.insert(s.cells[1], s.cells[0]);
                    opening_phase.insert(s.cells[0], phase_i);
                    opening_phase.insert(s.cells[1], phase_i);
                    fixed = true;
                    break;
                }
            }
            // No alternative: put the opening back where it was.
            for &c in &cells {
                map.set(c.0, c.1, tile.unwrap());
            }
        }
        if !fixed {
            break;
        }
    }
}

/// Decorative shoji are placed as one continuous unit along a wall run,
/// never as per-cell independent rolls (which restarted the frame every
/// cell and read as a row of pillars). Glass windows are not placed on
/// interior partition walls at all: an exterior window on an inside wall
/// was part of why the plan did not read as a house.
fn decorate_walls(map: &mut NobiscuitMap, owner: &[usize], rng: &mut impl Rng) {
    let width = map.width();
    let height = map.height();
    let is_opening = |x: usize, y: usize| {
        matches!(
            map.get(x as i32, y as i32),
            Some(
                TILE_DOOR_FUSUMA
                    | TILE_DOOR_KITCHEN
                    | TILE_DOOR_TOILET
                    | TILE_DOOR_GENKAN
                    | TILE_WINDOW_PASS
            )
        )
    };
    let region_near = |x: i32, y: i32| {
        x >= 0
            && y >= 0
            && (x as usize) < width
            && (y as usize) < height
            && owner[y as usize * width + x as usize] != usize::MAX
    };
    // Eligible: a plain wall cell on a partition (region on at least one
    // side), not touching an opening. `horizontal` walls separate regions
    // above/below; `vertical` walls separate regions left/right. Junction
    // cells that are both are left as wall.
    let eligible = |x: usize, y: usize, horizontal: bool| -> bool {
        if map.get(x as i32, y as i32) != Some(TILE_WALL) {
            return false;
        }
        let (xi, yi) = (x as i32, y as i32);
        let horiz = region_near(xi, yi - 1) || region_near(xi, yi + 1);
        let vert = region_near(xi - 1, yi) || region_near(xi + 1, yi);
        if horizontal != horiz || horiz == vert {
            return false;
        }
        // The opening-adjacency check wraps (Issue #44): a wall cell
        // on the ring is torus-adjacent to the opposite ring line, so
        // a shoji must not touch a seam opening across the seam either.
        !DIRS4
            .iter()
            .any(|&(dx, dy)| is_opening(wrap_coord(xi + dx, width), wrap_coord(yi + dy, height)))
    };

    let mut placements: Vec<(usize, usize)> = Vec::new();
    // Horizontal runs (along x, per row). The scan covers the ring rows
    // too (Issue #44): on the torus the seam wall lines are partitions
    // like any other, and leaving them permanently bare would make the
    // edge identifiable — the seam must not read as a special feature.
    for y in 0..height {
        let mut x = 0;
        while x < width {
            if !eligible(x, y, true) {
                x += 1;
                continue;
            }
            let start = x;
            while x < width && eligible(x, y, true) {
                x += 1;
            }
            let len = x - start;
            if len >= 3 && rng.gen_bool(0.45) {
                let unit = if len >= 4 && rng.gen_bool(0.5) { 3 } else { 2 };
                let off = rng.gen_range(0..=(len - unit));
                for dx in 0..unit {
                    placements.push((start + off + dx, y));
                }
            }
        }
    }
    // Vertical runs (along y, per column), ring columns included.
    for x in 0..width {
        let mut y = 0;
        while y < height {
            if !eligible(x, y, false) {
                y += 1;
                continue;
            }
            let start = y;
            while y < height && eligible(x, y, false) {
                y += 1;
            }
            let len = y - start;
            if len >= 2 && rng.gen_bool(0.45) {
                let unit = 2.min(len);
                let off = rng.gen_range(0..=(len - unit));
                for dy in 0..unit {
                    placements.push((x, start + off + dy));
                }
            }
        }
    }
    for (x, y) in placements {
        map.set(x, y, TILE_SHOJI);
    }
}

/// Full generation: map, rooms (with roles), the corridor segments and
/// the per-cell floor material implied by the roles. Corridor cells are
/// wood; wall and opening cells default to wood as well (a door
/// threshold is flooring, not tatami).
fn generate_maze_full(
    width: usize,
    height: usize,
    rng: &mut impl Rng,
) -> (NobiscuitMap, Vec<Room>, Vec<FloorKind>, Vec<Room>) {
    let (map, rooms, kinds, corridors, _, _) = generate_maze_full_annotated(width, height, rng);
    (map, rooms, kinds, corridors)
}

/// `generate_maze_full` plus the floor's anomaly report (Issue #45)
/// and block report (Issue #47), for tests that pin the anomaly
/// distribution and the block formation.
pub fn generate_maze_full_annotated(
    width: usize,
    height: usize,
    rng: &mut impl Rng,
) -> (
    NobiscuitMap,
    Vec<Room>,
    Vec<FloorKind>,
    Vec<Room>,
    AnomalyReport,
    BlockReport,
) {
    assert!(
        width >= 5 && height >= 5 && width % 2 == 1 && height % 2 == 1,
        "maze dimensions must be odd and at least five"
    );
    let mut map = NobiscuitMap::new(width, height);
    let (mut rooms, corridors) = layout(width, height, rng);
    let blocks = assign_roles(&mut rooms, rng);
    let corridor_id = if corridors.is_empty() {
        None
    } else {
        Some(rooms.len())
    };
    let mut owner = vec![usize::MAX; width * height];
    for (i, r) in rooms.iter().chain(corridors.iter()).enumerate() {
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                debug_assert_eq!(owner[y * width + x], usize::MAX);
                owner[y * width + x] = i;
                map.set(x, y, TILE_EMPTY);
            }
        }
    }
    let report = connect_regions(&mut map, &rooms, &owner, corridor_id, &blocks, rng);
    decorate_walls(&mut map, &owner, rng);

    let mut kinds = vec![FloorKind::Wood; width * height];
    for r in &rooms {
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                kinds[y * width + x] = room_floor_kind(r);
            }
        }
    }
    (map, rooms, kinds, corridors, report, blocks)
}

/// Simple entry point kept for tests and tooling; the game uses
/// `generate_floor_full` so it also gets rooms and floor materials.
#[allow(dead_code)]
pub fn generate_maze(width: usize, height: usize, rng: &mut impl Rng) -> (NobiscuitMap, Vec<Room>) {
    let (map, rooms, _, _) = generate_maze_full(width, height, rng);
    (map, rooms)
}

fn is_passable(tile: Option<TileType>) -> bool {
    matches!(
        tile,
        Some(
            TILE_EMPTY
                | TILE_STAIRS_UP
                | TILE_STAIRS_DOWN
                | TILE_DOOR_FUSUMA
                | TILE_DOOR_KITCHEN
                | TILE_DOOR_TOILET
                | TILE_DOOR_GENKAN
                | TILE_WINDOW_PASS
        )
    )
}

/// A single flood seed prevents disconnected stairs from masking an island.
fn reachable_cells(map: &NobiscuitMap, width: usize, height: usize) -> Vec<bool> {
    let mut visited = vec![false; width * height];
    let start = if is_passable(map.get(1, 1)) {
        Some(PLAYER_START)
    } else {
        (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .find(|&(x, y)| is_passable(map.get(x as i32, y as i32)))
    };
    let mut queue = VecDeque::new();
    if let Some((x, y)) = start {
        visited[y * width + x] = true;
        queue.push_back((x, y));
    }
    while let Some((x, y)) = queue.pop_front() {
        for (dx, dy) in DIRS4 {
            // Generated floors are a torus (Issue #44): the flood fill
            // wraps across the seam.
            let nx = wrap_coord(x as i32 + dx, width);
            let ny = wrap_coord(y as i32 + dy, height);
            let idx = ny * width + nx;
            if !visited[idx] && is_passable(map.get(nx as i32, ny as i32)) {
                visited[idx] = true;
                queue.push_back((nx, ny));
            }
        }
    }
    visited
}

fn verify_connectivity(map: &NobiscuitMap, width: usize, height: usize) -> bool {
    let visited = reachable_cells(map, width, height);
    (0..height).all(|y| {
        (0..width).all(|x| !is_passable(map.get(x as i32, y as i32)) || visited[y * width + x])
    })
}

/// Which end of a floor boundary a floor sits on (Issue #30): the lower
/// floor's staircase rises from its floor level (height 0 → 1); the upper
/// floor holds the same physical staircase descending from its level
/// (height 0 → −1 in its local frame).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StairEnd {
    Lower,
    Upper,
}

/// A real staircase (Issue #30), replacing the old touch-to-teleport stair
/// tiles. The footprint is a straight run two rows high: a foot landing,
/// `len` step columns and a top landing. The SAME rectangle, at the same
/// (x, y) with the same direction, exists on both floors of a boundary —
/// stairs connect only to stairs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shaft {
    /// Westmost column of the footprint.
    pub x: usize,
    /// Northmost row of the footprint (it is two rows high).
    pub y: usize,
    /// Number of step columns between the two landings.
    pub len: usize,
    /// +1 when the staircase ascends toward +x, −1 toward −x.
    pub dir: i32,
}

impl Shaft {
    /// Footprint width in columns: foot landing + steps + top landing.
    pub fn cols(&self) -> usize {
        self.len + 2
    }
    pub fn max_x(&self) -> usize {
        self.x + self.cols() - 1
    }
    pub fn contains(&self, x: usize, y: usize) -> bool {
        x >= self.x && x <= self.max_x() && (y == self.y || y == self.y + 1)
    }
    /// Column of the foot landing (where the climb starts).
    pub fn foot_col(&self) -> usize {
        if self.dir >= 0 { self.x } else { self.max_x() }
    }
    /// Column of the top landing (where the climb arrives).
    pub fn top_col(&self) -> usize {
        if self.dir >= 0 { self.max_x() } else { self.x }
    }
    /// Wall column just beyond the foot landing, on the entry side.
    pub fn foot_wall_col(&self) -> usize {
        (self.foot_col() as i32 - self.dir) as usize
    }
    /// Wall column just beyond the top landing, on the exit side.
    pub fn top_wall_col(&self) -> usize {
        (self.top_col() as i32 + self.dir) as usize
    }
}

/// A boundary staircase as seen from one of its two floors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShaftOnFloor {
    pub shaft: Shaft,
    pub end: StairEnd,
    /// Index of the boundary (between floor `boundary` and `boundary + 1`).
    pub boundary: usize,
}

/// Horizontal band kinds in a world plan. All floors of a world share the
/// same band rows, the way a real house stacks its floor bands; only the
/// column segmentation, roles and corridor span vary per floor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandKind {
    Rooms,
    Corridor,
    /// Band reserved for the staircase of boundaries with `boundary % 2 == slot`.
    ShaftSlot(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct BandPlan {
    /// Interior start row of the band.
    pub y: usize,
    /// Interior height of the band.
    pub h: usize,
    pub kind: BandKind,
}

/// Place the staircase(s) of one boundary in its slot band: normally
/// a single shaft anywhere in the usual start range; on an anomaly
/// boundary (Issue #45), `want` shafts side by side sharing the
/// boundary's direction. Consecutive shafts are spaced so the gap
/// between them holds a real room (interior >= 3) between the two wall
/// columns, and the outer shafts keep the usual margins (an entry room
/// of >= 3 on the foot side, an exit room of >= 3 past the last top
/// landing). The count falls back toward one when the floor is too
/// narrow to hold the requested shafts at that spacing.
fn place_shaft_group(
    width: usize,
    len: usize,
    dir: i32,
    y: usize,
    want: usize,
    rng: &mut impl Rng,
) -> Vec<Shaft> {
    let cols = len + 2;
    // The entry-side segment beside a staircase needs room for a real
    // room (interior >= 3), so a shaft never starts west of x=5, and
    // its top landing keeps the same room east of it: max_x <= width-6.
    let sx_min = 5;
    let sx_max = width.saturating_sub(len + 7).max(sx_min);
    // Minimum x step between consecutive shafts: the shaft itself, the
    // two wall columns, and a >= 3-wide room between them.
    let step = cols + 5;
    let mut k = want;
    while k > 1 && sx_min + (k - 1) * step > sx_max {
        k -= 1;
    }
    if k == 1 {
        return vec![Shaft {
            x: rng.gen_range(sx_min..=sx_max),
            y,
            len,
            dir,
        }];
    }
    // Distribute the slack over the west margin, the inner gaps and
    // the east margin as a uniform random composition, so every gap
    // is exchangeable: drawing sequentially from the remainder would
    // systematically widen the western gaps, tying the cluster's
    // shape to its position (Issue #45's position-independence rule).
    let slack = sx_max - (sx_min + (k - 1) * step);
    let parts = slack_composition(slack, k + 1, rng);
    let mut out = Vec::with_capacity(k);
    let mut x = sx_min + parts[0];
    for i in 0..k {
        out.push(Shaft { x, y, len, dir });
        if i + 1 < k {
            x += step + parts[i + 1];
        }
    }
    out
}

/// Uniform random composition of `total` into `parts` non-negative
/// parts (stars and bars): draw `parts - 1` distinct cut points from
/// `0..total + parts - 1` and take differences, which makes every
/// part exchangeable — no part is favoured by its position.
fn slack_composition(total: usize, parts: usize, rng: &mut impl Rng) -> Vec<usize> {
    if parts <= 1 {
        return vec![total];
    }
    if total == 0 {
        return vec![0; parts];
    }
    let n = total + parts - 1;
    let mut pool: Vec<usize> = (0..n).collect();
    for i in 0..parts - 1 {
        let j = rng.gen_range(i..n);
        pool.swap(i, j);
    }
    let mut cuts: Vec<usize> = pool[..parts - 1].to_vec();
    cuts.sort_unstable();
    let mut out = Vec::with_capacity(parts);
    let mut prev = 0usize;
    for (i, &c) in cuts.iter().enumerate() {
        let cut = c - i;
        out.push(cut - prev);
        prev = cut;
    }
    out.push(total - prev);
    out
}

/// The world-level stair plan (Issue #30): decided before any floor is
/// generated, so adjacent floors agree on where their shared staircase is.
pub struct WorldPlan {
    pub bands: Vec<BandPlan>,
    /// Staircases per floor boundary, indexed by boundary: usually one
    /// shaft, occasionally several side by side in the boundary's slot
    /// band on an anomaly boundary (Issue #45). Every boundary is
    /// treated the same way (Issue #55: there is no goal boundary).
    pub shafts: Vec<Vec<Shaft>>,
    pub num_floors: usize,
}

impl WorldPlan {
    pub fn new(width: usize, height: usize, num_floors: usize, rng: &mut impl Rng) -> Self {
        let bands = compose_bands(width, height, num_floors, rng);
        let len = if width >= 21 { 4 } else { 2 };
        let slot_y = |slot: usize| {
            bands
                .iter()
                .find(|b| b.kind == BandKind::ShaftSlot(slot))
                .map(|b| b.y)
        };
        let mut shafts: Vec<Vec<Shaft>> = Vec::new();
        for b in 0..num_floors.saturating_sub(1) {
            let Some(y) = slot_y(b % 2) else {
                break; // slot band was dropped on a degenerate floor size
            };
            let dir = if rng.gen_bool(0.5) { 1 } else { -1 };
            // 階段だらけ (Issue #45): a few boundaries grow 2-4 shafts
            // side by side instead of one. The roll is per boundary and
            // the placement slack is uniform, so a staircase cluster
            // says nothing about where on the floor it happened.
            let want = if rng.gen_bool(ANOMALY_STAIRS_CHANCE) {
                2 + rng.gen_range(0..ANOMALY_STAIRS_MAX - 1)
            } else {
                1
            };
            shafts.push(place_shaft_group(width, len, dir, y, want, rng));
        }
        Self {
            bands,
            shafts,
            num_floors,
        }
    }

    /// Fixed plan for the standalone `generate_floor` entry point, whose
    /// separate calls cannot share a rng stream. Floors generated this way
    /// are individually valid; cross-floor footprint identity is a property
    /// of worlds built through `World::new`, which uses one shared plan.
    pub fn deterministic(width: usize, height: usize, num_floors: usize) -> Self {
        let mut rng = StdRng::seed_from_u64(0x30);
        Self::new(width, height, num_floors, &mut rng)
    }

    /// The staircases touching `floor`: the one from the floor below
    /// (this floor is its upper end) and the one to the floor above
    /// (this floor is its lower end).
    pub fn shafts_for_floor(&self, floor: usize) -> Vec<ShaftOnFloor> {
        let mut out = Vec::new();
        if floor > 0 {
            if let Some(group) = self.shafts.get(floor - 1) {
                out.extend(group.iter().map(|&shaft| ShaftOnFloor {
                    shaft,
                    end: StairEnd::Upper,
                    boundary: floor - 1,
                }));
            }
        }
        if floor + 1 < self.num_floors {
            if let Some(group) = self.shafts.get(floor) {
                out.extend(group.iter().map(|&shaft| ShaftOnFloor {
                    shaft,
                    end: StairEnd::Lower,
                    boundary: floor,
                }));
            }
        }
        out
    }
}

/// Compose the shared band rows of a world: room bands (pitch 4–5), a
/// width-2 corridor band and up to two staircase bands (pitch 3 each).
/// Band 0 is always a room band so the spawn room stays a room.
fn compose_bands(
    width: usize,
    height: usize,
    num_floors: usize,
    rng: &mut impl Rng,
) -> Vec<BandPlan> {
    let total = height.saturating_sub(1);
    let mut want_corridor = width >= 13 && height >= 13;
    let mut slots = if num_floors >= 2 { 2 } else { 0 };
    // Shrink the special bands until at least one room band fits.
    while slots + usize::from(want_corridor) > 0
        && total < 3 * (slots + usize::from(want_corridor)) + 3
    {
        if want_corridor {
            want_corridor = false;
        } else {
            slots -= 1;
        }
    }
    let specials = slots + usize::from(want_corridor);
    let rem = total.saturating_sub(3 * specials);
    let mut room_pitches = compose(rem, &[4, 5], rng)
        .or_else(|| compose(rem, &[3, 4, 5], rng))
        .unwrap_or_else(|| vec![rem.max(1)]);
    if room_pitches.is_empty() {
        room_pitches.push(rem.max(1));
    }
    let mut kinds: Vec<BandKind> = room_pitches.iter().map(|_| BandKind::Rooms).collect();
    let mut special_kinds: Vec<BandKind> = (0..slots).map(BandKind::ShaftSlot).collect();
    if want_corridor {
        special_kinds.push(BandKind::Corridor);
    }
    for kind in special_kinds {
        let idx = if kinds.len() <= 1 {
            kinds.len()
        } else {
            rng.gen_range(1..=kinds.len())
        };
        kinds.insert(idx, kind);
    }
    let mut bands = Vec::new();
    let mut y = 1usize;
    let mut room_iter = room_pitches.iter();
    for kind in kinds {
        let pitch = match kind {
            BandKind::Rooms => *room_iter.next().unwrap_or(&4),
            _ => 3,
        };
        bands.push(BandPlan {
            y,
            h: pitch - 1,
            kind,
        });
        y += pitch;
    }
    if bands.first().is_some_and(|b| b.kind != BandKind::Rooms) {
        if let Some(pos) = bands.iter().position(|b| b.kind == BandKind::Rooms) {
            bands.swap(0, pos);
            // Interior rows must stay in order after the swap.
            let mut y = 1usize;
            for b in &mut bands {
                let pitch = b.h + 1;
                b.y = y;
                y += pitch;
            }
        }
    }
    bands
}

/// Segment the interior columns `x0..=x1` of one band into the usual
/// width band, returned as `(x, interior width)` pairs. Spans narrower
/// than a normal room (beside a staircase on a small floor) come back
/// as a single narrow segment.
fn band_segments(x0: usize, x1: usize, rng: &mut impl Rng) -> Vec<(usize, usize)> {
    if x1 < x0 {
        return Vec::new();
    }
    let span = x1 - x0 + 1;
    if span < 3 {
        return vec![(x0, span)];
    }
    let pitches = compose(span + 1, &[4, 5, 6], rng).unwrap_or_else(|| vec![span + 1]);
    let mut out = Vec::new();
    let mut cur = x0;
    for p in pitches {
        out.push((cur, p - 1));
        cur += p;
    }
    out
}

/// Fill the interior columns `x0..=x1` of one band with rooms segmented
/// into the usual width band.
fn segment_rooms(
    x0: usize,
    x1: usize,
    y: usize,
    h: usize,
    rooms: &mut Vec<Room>,
    rng: &mut impl Rng,
) {
    for (x, w) in band_segments(x0, x1, rng) {
        rooms.push(Room {
            x,
            y,
            w,
            h,
            role: RoomRole::Bedroom,
            nobita: false,
        });
    }
}

/// The staircase band: the shaft run(s), plus rooms in the gaps. The
/// entry side of each shaft (foot side for the lower floor, top side
/// for the upper floor) holds rooms; a gap that serves no shaft's entry
/// on this floor stays solid wall, sealing the shafts from the side.
/// An anomaly boundary (Issue #45) puts several shafts in one band:
/// the gap between two shafts then serves the entry of whichever
/// neighbour enters through it (the west shaft's top side, the east
/// shaft's foot side, or both when their directions differ), and gets
/// rooms exactly when at least one of them does. Exception: when a
/// neighbouring band is also a staircase band, rooms go in EVERY gap —
/// the plain side of the neighbouring shaft is dead wall fill, so a
/// one-sided segment room facing it could never connect.
fn build_shaft_band(
    width: usize,
    band: &BandPlan,
    sofs: &[ShaftOnFloor],
    rooms: &mut Vec<Room>,
    rng: &mut impl Rng,
    rooms_both_sides: bool,
) {
    debug_assert!(!sofs.is_empty(), "a shaft band always holds a shaft");
    // Foot side is west when ascending +x. The lower floor enters at the
    // foot; the upper floor exits at the top (the opposite side).
    let entry_is_west = |sof: &ShaftOnFloor| {
        matches!(
            (sof.end, sof.shaft.dir >= 0),
            (StairEnd::Lower, true) | (StairEnd::Upper, false)
        )
    };
    let mut order: Vec<usize> = (0..sofs.len()).collect();
    order.sort_by_key(|&i| sofs[i].shaft.x);
    // Gaps as (first interior column, last interior column, gets rooms).
    let first = &sofs[order[0]];
    let last = &sofs[order[order.len() - 1]];
    let mut gaps: Vec<(usize, usize, bool)> = Vec::new();
    gaps.push((1, first.shaft.x.saturating_sub(2), entry_is_west(first)));
    for pair in order.windows(2) {
        let (a, b) = (&sofs[pair[0]], &sofs[pair[1]]);
        gaps.push((
            a.shaft.max_x() + 2,
            b.shaft.x.saturating_sub(2),
            !entry_is_west(a) || entry_is_west(b),
        ));
    }
    gaps.push((last.shaft.max_x() + 2, width - 2, !entry_is_west(last)));
    for (x0, x1, serves_entry) in gaps {
        if serves_entry || rooms_both_sides {
            segment_rooms(x0, x1, band.y, band.h, rooms, rng);
        }
    }
}

/// Generate one ordinary floor from the world plan: shared bands, the
/// floor's staircases stamped as walkable runs, openings only on each
/// staircase's entry side. The staircase cells themselves are left out of
/// the connection graph (owner = none): stairs connect only to stairs,
/// through the open entry at their foot/top — never through a door or
/// window in a side wall.
fn generate_planned_floor(
    width: usize,
    height: usize,
    bands: &[BandPlan],
    floor_shafts: &[ShaftOnFloor],
    rng: &mut impl Rng,
) -> (NobiscuitMap, Vec<Room>, Vec<FloorKind>, Vec<Room>) {
    let (map, rooms, kinds, corridors, _, _) =
        generate_planned_floor_annotated(width, height, bands, floor_shafts, rng);
    (map, rooms, kinds, corridors)
}

/// `generate_planned_floor` plus the floor's anomaly report
/// (Issue #45) and block report (Issue #47), for tests that pin the
/// anomaly distribution and the block formation.
#[allow(clippy::too_many_arguments)]
pub fn generate_planned_floor_annotated(
    width: usize,
    height: usize,
    bands: &[BandPlan],
    floor_shafts: &[ShaftOnFloor],
    rng: &mut impl Rng,
) -> (
    NobiscuitMap,
    Vec<Room>,
    Vec<FloorKind>,
    Vec<Room>,
    AnomalyReport,
    BlockReport,
) {
    let mut map = NobiscuitMap::new(width, height);
    let mut rooms: Vec<Room> = Vec::new();

    // Main corridor span, precomputed so the neighbouring band can be
    // given a second corridor segment that overlaps it (Issue #33).
    // Tuple: (band index, segments, first, last, corridor rectangle).
    let main_span = bands
        .iter()
        .position(|b| b.kind == BandKind::Corridor)
        .map(|bi| {
            let band = &bands[bi];
            let segs = band_segments(1, width - 2, rng);
            let nseg = segs.len();
            let (first, last) = if nseg >= 3 {
                let len = (nseg * 2 / 3).max(2).min(nseg - 1);
                let mut start = rng.gen_range(0..=(nseg - len));
                let mut end = start + len - 1;
                let span_len =
                    |a: usize, b: usize| (a..=b).map(|i| segs[i].1 + 1).sum::<usize>() - 1;
                while span_len(start, end) < 8 && end - start + 1 < nseg - 1 {
                    if end + 1 < nseg {
                        end += 1;
                    } else if start > 0 {
                        start -= 1;
                    } else {
                        break;
                    }
                }
                // Corridor run (Issue #58): occasionally the corridor
                // chains across the whole band instead of stopping
                // short — a corridor zone longer than usual. Only
                // where the full span actually reaches the long-run
                // metric; a short floor's full band is not a run.
                let seg_widths: Vec<usize> = segs.iter().map(|s| s.1).collect();
                let full_len = segs[nseg - 1].0 + segs[nseg - 1].1 - segs[0].0;
                if full_len >= CORRIDOR_LONG_MIN_CELLS
                    && corridor_run_roll(width, height, &seg_widths)
                {
                    start = 0;
                    end = nseg - 1;
                }
                (start, end)
            } else {
                (0, nseg - 1)
            };
            let rect = Room {
                x: segs[first].0,
                y: band.y,
                w: segs[last].0 + segs[last].1 - segs[first].0,
                h: band.h,
                role: RoomRole::Bedroom,
                nobita: false,
            };
            (bi, segs, first, last, rect)
        });
    // Second corridor segment in a Rooms band beside the corridor band.
    // Same tuple shape as `main_span`.
    let secondary = main_span.as_ref().and_then(|(bi, _, _, _, rect)| {
        let mut cand: Vec<usize> = Vec::new();
        if *bi > 0 {
            cand.push(bi - 1);
        }
        if bi + 1 < bands.len() {
            cand.push(bi + 1);
        }
        cand.shuffle(rng);
        for b in cand {
            if bands[b].kind != BandKind::Rooms {
                continue; // staircase bands stay out of the corridor network
            }
            let segs = band_segments(1, width - 2, rng);
            if let Some((f, l)) = pick_corridor_run(&segs, rect.x, rect.x + rect.w - 1, b == 0, rng)
            {
                let srect = Room {
                    x: segs[f].0,
                    y: bands[b].y,
                    w: segs[l].0 + segs[l].1 - segs[f].0,
                    h: bands[b].h,
                    role: RoomRole::Bedroom,
                    nobita: false,
                };
                return Some((b, segs, f, l, srect));
            }
        }
        None
    });
    let mut corridors: Vec<Room> = Vec::new();
    if let Some((_, _, _, _, rect)) = &main_span {
        corridors.push(*rect);
    }
    if let Some((_, _, _, _, srect)) = &secondary {
        corridors.push(*srect);
    }

    for (band_idx, band) in bands.iter().enumerate() {
        match band.kind {
            BandKind::Rooms => match &secondary {
                Some((sb, segs, f, l, _)) if band_idx == *sb => {
                    for (i, &(x, w)) in segs.iter().enumerate() {
                        if (*f..=*l).contains(&i) {
                            continue;
                        }
                        rooms.push(Room {
                            x,
                            y: band.y,
                            w,
                            h: band.h,
                            role: RoomRole::Bedroom,
                            nobita: false,
                        });
                    }
                }
                _ => segment_rooms(1, width - 2, band.y, band.h, &mut rooms, rng),
            },
            BandKind::Corridor => {
                let (_, segs, first, last, _) =
                    main_span.as_ref().expect("corridor band has a span");
                for (i, &(x, w)) in segs.iter().enumerate() {
                    if (*first..=*last).contains(&i) {
                        continue;
                    }
                    rooms.push(Room {
                        x,
                        y: band.y,
                        w,
                        h: band.h,
                        role: RoomRole::Bedroom,
                        nobita: false,
                    });
                }
            }
            BandKind::ShaftSlot(slot) => {
                // Every shaft of this floor whose boundary uses this
                // slot lives in this band (Issue #45: an anomaly
                // boundary contributes several, all of one boundary, so
                // all share this floor's end of their staircases).
                let band_sofs: Vec<ShaftOnFloor> = floor_shafts
                    .iter()
                    .copied()
                    .filter(|sof| sof.boundary % 2 == slot)
                    .collect();
                if band_sofs.is_empty() {
                    segment_rooms(1, width - 2, band.y, band.h, &mut rooms, rng);
                } else {
                    let touches_shaft_band = [band_idx.checked_sub(1), Some(band_idx + 1)]
                        .into_iter()
                        .flatten()
                        .filter_map(|i| bands.get(i))
                        .any(|b| matches!(b.kind, BandKind::ShaftSlot(_)));
                    build_shaft_band(width, band, &band_sofs, &mut rooms, rng, touches_shaft_band);
                }
            }
        }
    }

    let blocks = assign_roles(&mut rooms, rng);
    let corridor_id = if corridors.is_empty() {
        None
    } else {
        Some(rooms.len())
    };
    let mut owner = vec![usize::MAX; width * height];
    for (i, r) in rooms.iter().chain(corridors.iter()).enumerate() {
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                owner[y * width + x] = i;
                map.set(x, y, TILE_EMPTY);
            }
        }
    }
    // Stamp the staircases and their entry openings (north row only; the
    // south row's wall cell keeps the shaft enclosed from the side).
    for sof in floor_shafts {
        let s = &sof.shaft;
        let tile = match sof.end {
            StairEnd::Lower => TILE_STAIRS_UP,
            StairEnd::Upper => TILE_STAIRS_DOWN,
        };
        for cy in s.y..=s.y + 1 {
            for cx in s.x..=s.max_x() {
                map.set(cx, cy, tile);
            }
        }
        let open_x = match sof.end {
            StairEnd::Lower => s.foot_wall_col(),
            StairEnd::Upper => s.top_wall_col(),
        };
        map.set(open_x, s.y, TILE_EMPTY);
    }
    let report = connect_regions(&mut map, &rooms, &owner, corridor_id, &blocks, rng);
    decorate_walls(&mut map, &owner, rng);

    let mut kinds = vec![FloorKind::Wood; width * height];
    for r in &rooms {
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                kinds[y * width + x] = room_floor_kind(r);
            }
        }
    }
    for sof in floor_shafts {
        let s = &sof.shaft;
        for cy in s.y..=s.y + 1 {
            for cx in s.x..=s.max_x() {
                kinds[cy * width + cx] = FloorKind::Wood;
            }
        }
    }
    (map, rooms, kinds, corridors, report, blocks)
}

/// Generate one floor of a world from its shared plan (Issue #30).
/// Every floor — the top one included — is an ordinary planned floor
/// (Issue #55: the fixed goal-floor template is abolished; there are
/// no special rooms). Floors are connected by construction.
/// Connectivity is verified in ALL builds (not just debug): if a
/// generated floor ever fails the flood fill, the rng stream has
/// advanced, so regenerating produces a different layout with the
/// next seed state instead of shipping a broken floor (Issue #38).
/// The plan (bands and staircases) is fixed across retries — only
/// the per-floor layout details are redrawn.
pub fn generate_floor_full(
    width: usize,
    height: usize,
    floor_index: usize,
    total_floors: usize,
    plan: &WorldPlan,
    rng: &mut impl Rng,
) -> (NobiscuitMap, Vec<Room>, Vec<FloorKind>, Vec<ShaftOnFloor>) {
    let _ = total_floors; // kept for call-site symmetry; no floor is special
    let floor_shafts = plan.shafts_for_floor(floor_index);
    for _attempt in 0..100 {
        let (map, rooms, kinds, _) =
            generate_planned_floor(width, height, &plan.bands, &floor_shafts, rng);
        if verify_connectivity(&map, width, height) {
            return (map, rooms, kinds, floor_shafts);
        }
        // Fall through and regenerate: rng state has advanced, so the next
        // attempt is a different layout (seed-advance fallback).
    }
    unreachable!("house plan generation could not produce a connected floor in 100 attempts")
}

/// Simple entry point kept for tests and tooling; see `generate_maze`.
/// Uses a deterministic world plan (see `WorldPlan::deterministic`).
#[allow(dead_code)]
pub fn generate_floor(
    width: usize,
    height: usize,
    floor_index: usize,
    total_floors: usize,
    rng: &mut impl Rng,
) -> NobiscuitMap {
    generate_floor_full(
        width,
        height,
        floor_index,
        total_floors,
        &WorldPlan::deterministic(width, height, total_floors),
        rng,
    )
    .0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tiles::TILE_VOID;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    /// Every walkable cell must be reachable from the spawn/stairs across a wide
    /// range of seeds, sizes, and floors.
    #[test]
    fn all_walkable_cells_reachable_over_many_seeds() {
        for seed in 0..300u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            for &(w, h) in &[(15, 13), (31, 25), (61, 45), (121, 91)] {
                for floor in 0..3 {
                    let map = generate_floor(w, h, floor, 3, &mut rng);
                    assert!(
                        verify_connectivity(&map, w, h),
                        "seed={seed} {w}x{h} floor={floor}"
                    );
                }
            }
        }
    }

    /// The layout is rooms + a width-2 corridor, so 1-cell-wide passages (which
    /// only come from door/window openings) must stay rare.
    #[test]
    fn no_one_wide_dfs_corridors() {
        for seed in 0..40u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            for &(w, h) in &[(31, 25), (61, 45)] {
                // Ground floor uses the generated layout (not the template).
                let map = generate_floor(w, h, 0, 3, &mut rng);
                let mut empties = 0usize;
                let mut one_wide = 0usize;
                for y in 1..h - 1 {
                    for x in 1..w - 1 {
                        if map.get(x as i32, y as i32) != Some(TILE_EMPTY) {
                            continue;
                        }
                        empties += 1;
                        let left = map.get(x as i32 - 1, y as i32) == Some(TILE_EMPTY);
                        let right = map.get(x as i32 + 1, y as i32) == Some(TILE_EMPTY);
                        let up = map.get(x as i32, y as i32 - 1) == Some(TILE_EMPTY);
                        let down = map.get(x as i32, y as i32 + 1) == Some(TILE_EMPTY);
                        let count = [left, right, up, down].iter().filter(|&&b| b).count();
                        // A 1-wide corridor cell: a straight run with empties only
                        // on one axis and <= 2 empty orthogonal neighbors.
                        let straight =
                            (left && right && !up && !down) || (up && down && !left && !right);
                        if count <= 2 && straight {
                            one_wide += 1;
                        }
                    }
                }
                if empties > 0 {
                    let ratio = one_wide as f64 / empties as f64;
                    assert!(
                        ratio < 0.05,
                        "seed={seed} {w}x{h}: 1-wide ratio {ratio} ({one_wide}/{empties})"
                    );
                }
            }
        }
    }

    /// The ground-floor spawn `(1,1)` must always be walkable.
    #[test]
    fn spawn_is_walkable() {
        for seed in 0..300u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            for &(w, h) in &[(15, 13), (31, 25), (61, 45)] {
                let map = generate_floor(w, h, 0, 3, &mut rng);
                assert!(
                    !map.is_solid(1, 1),
                    "seed={seed} {w}x{h}: spawn (1,1) is solid"
                );
            }
        }
    }

    /// The top floor is an ordinary planned floor (Issue #55,
    /// adapted from `top_floor_has_goal_and_template`): no template,
    /// no VOID anywhere, no STAIRS_UP above the top boundary, rooms
    /// like any other floor, and fully connected. The old oracle
    /// pinned the abolished goal template (exactly one GOAL tile);
    /// the GOAL tile itself no longer exists.
    #[test]
    fn top_floor_is_an_ordinary_floor() {
        for seed in 0..50u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            for &(w, h) in &[(15, 13), (31, 25), (61, 45)] {
                let (map, rooms, _, _) =
                    generate_floor_full(w, h, 2, 3, &WorldPlan::deterministic(w, h, 3), &mut rng);
                let mut ups = 0;
                for y in 0..h {
                    for x in 0..w {
                        match map.get(x as i32, y as i32) {
                            Some(TILE_STAIRS_UP) => ups += 1,
                            Some(TILE_VOID) => {
                                panic!("seed={seed} {w}x{h}: VOID on the top floor")
                            }
                            _ => {}
                        }
                    }
                }
                assert_eq!(ups, 0, "seed={seed} {w}x{h}: stairs-up count");
                assert!(!rooms.is_empty(), "seed={seed} {w}x{h}: no rooms");
                assert!(verify_connectivity(&map, w, h));
            }
        }
    }

    /// Room interiors stay in the scale band chosen under the owner's
    /// 2026-12-28 ruling (3-5 wide x 3-4 high, corridor-band side rooms
    /// 2 high: tatami-module sized, furniture fits, no hall-scale rooms),
    /// and the distribution actually produces smaller rooms too.
    #[test]
    fn room_interiors_stay_in_scale_band() {
        let mut saw_small = false;
        let mut areas = std::collections::HashSet::new();
        for seed in 0..60u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            for &(w, h) in &[(15, 13), (31, 25), (61, 45), (121, 91)] {
                let (_, rooms) = generate_maze(w, h, &mut rng);
                assert!(!rooms.is_empty());
                for r in &rooms {
                    assert!(
                        (3..=5).contains(&r.w) && (2..=4).contains(&r.h),
                        "room {}x{} out of band seed={seed} {w}x{h}",
                        r.w,
                        r.h
                    );
                    areas.insert(r.area());
                    if r.area() <= 12 {
                        saw_small = true;
                    }
                }
            }
        }
        assert!(saw_small, "no smaller (<=12 cell) rooms were generated");
        assert!(areas.len() >= 4, "room areas barely vary: {areas:?}");
    }

    /// Every generated floor assigns exactly one genkan (the spawn room),
    /// one living room, and — when the floor has enough rooms — the water
    /// roles. Floor materials follow the roles.
    #[test]
    fn roles_assigned_per_floor() {
        for seed in 0..60u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            for &(w, h) in &[(31, 25), (61, 45)] {
                let (_, rooms, kinds, _) = generate_maze_full(w, h, &mut rng);
                let count = |role: RoomRole| rooms.iter().filter(|r| r.role == role).count();
                assert_eq!(count(RoomRole::Genkan), 1, "seed={seed} {w}x{h}");
                // Issue #58 adaptation: the living room is no longer
                // unique — a same-role run may add more living rooms
                // (the block's living room is still exactly one, see
                // the block oracles). Before #58 this asserted == 1.
                assert!(count(RoomRole::Living) >= 1, "seed={seed} {w}x{h}");
                assert!(count(RoomRole::Toilet) >= 1, "seed={seed} {w}x{h}");
                assert!(count(RoomRole::Bath) >= 1, "seed={seed} {w}x{h}");
                assert!(count(RoomRole::Kitchen) >= 1, "seed={seed} {w}x{h}");
                let genkan = rooms.iter().find(|r| r.role == RoomRole::Genkan).unwrap();
                assert!(genkan.contains(PLAYER_START.0, PLAYER_START.1));
                for r in &rooms {
                    // Issue #58: a Nobita-set bedroom lies on the
                    // green carpet, not bare tatami — the expected
                    // kind goes through `room_floor_kind`.
                    assert_eq!(
                        kinds[r.y * w + r.x],
                        room_floor_kind(r),
                        "floor kind mismatch seed={seed} {w}x{h}"
                    );
                }
            }
        }
    }

    /// Largest connected cluster of kitchen rooms (Issue #54) under
    /// shared-wall adjacency.
    fn kitchen_cluster_max(rooms: &[Room]) -> usize {
        let adj = room_adjacency(rooms);
        let mut seen = vec![false; rooms.len()];
        let mut best = 0;
        for i in 0..rooms.len() {
            if rooms[i].role != RoomRole::Kitchen || seen[i] {
                continue;
            }
            let mut stack = vec![i];
            seen[i] = true;
            let mut size = 0;
            while let Some(n) = stack.pop() {
                size += 1;
                for &j in &adj[n] {
                    if rooms[j].role == RoomRole::Kitchen && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
            best = best.max(size);
        }
        best
    }

    fn kitchen_count(rooms: &[Room]) -> usize {
        rooms.iter().filter(|r| r.role == RoomRole::Kitchen).count()
    }

    /// Issue #54 pinned encounters at 31x25: seed 0 grows a connected
    /// cluster of four kitchens (the water-block kitchen plus a run of
    /// three extras chained onto it); seed 5 holds two kitchens that
    /// are not adjacent (solo extras / separate sets, no run).
    #[test]
    fn multiple_kitchens_pinned_seeds() {
        let mut rng = StdRng::seed_from_u64(0);
        let (_, rooms) = generate_maze(31, 25, &mut rng);
        assert_eq!(kitchen_count(&rooms), 4, "seed 0 kitchen rooms");
        assert_eq!(
            kitchen_cluster_max(&rooms),
            4,
            "seed 0 kitchens form one connected run"
        );

        let mut rng = StdRng::seed_from_u64(5);
        let (_, rooms) = generate_maze(31, 25, &mut rng);
        assert_eq!(kitchen_count(&rooms), 2, "seed 5 kitchen rooms");
        assert_eq!(
            kitchen_cluster_max(&rooms),
            1,
            "seed 5 kitchens are not adjacent"
        );
    }

    /// Issue #54 distribution: multiple kitchens happen, consecutive
    /// runs happen, but ordinary single-kitchen floors stay the most
    /// common outcome at the standard size (measured over seeds
    /// 0..200 at 31x25: single 72.5%, multiple 27.5%, runs 15%).
    #[test]
    fn kitchen_count_distribution_stays_house_like() {
        let (mut single, mut multi, mut runs) = (0usize, 0usize, 0usize);
        let n = 200u64;
        for seed in 0..n {
            let mut rng = StdRng::seed_from_u64(seed);
            let (_, rooms) = generate_maze(31, 25, &mut rng);
            match kitchen_count(&rooms) {
                1 => single += 1,
                k if k >= 2 => multi += 1,
                _ => panic!("seed {seed}: floor without a kitchen"),
            }
            if kitchen_cluster_max(&rooms) >= 2 {
                runs += 1;
            }
        }
        let f = |c: usize| c as f64 / n as f64;
        assert!(
            (0.55..=0.90).contains(&f(single)),
            "single-kitchen share {:.2} (single={single} multi={multi} runs={runs})",
            f(single)
        );
        assert!(
            (0.10..=0.45).contains(&f(multi)),
            "multi-kitchen share {:.2}",
            f(multi)
        );
        assert!(
            (0.05..=0.30).contains(&f(runs)),
            "kitchen-run share {:.2}",
            f(runs)
        );

        // Small floors stay almost always single-kitchen (measured
        // 91.5% over the same seeds at 25x19).
        let mut single_small = 0usize;
        for seed in 0..n {
            let mut rng = StdRng::seed_from_u64(seed);
            let (_, rooms) = generate_maze(25, 19, &mut rng);
            if kitchen_count(&rooms) == 1 {
                single_small += 1;
            }
        }
        assert!(
            f(single_small) >= 0.80,
            "25x19 single-kitchen share {:.2}",
            f(single_small)
        );
    }

    /// Issue #54 position independence (Issue #45 principle): extra
    /// kitchens — kitchens outside every water block — spread over
    /// the whole floor; no ninth of the floor is starved or dominant.
    #[test]
    fn extra_kitchen_positions_spread_over_the_floor() {
        let (w, h) = (121usize, 91usize);
        let mut zones = [0usize; 9];
        let mut total = 0usize;
        for seed in 0..40u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let (_, rooms, _, _, _, blocks) = generate_maze_full_annotated(w, h, &mut rng);
            let water: Vec<usize> = blocks
                .all_of_kind(BlockKind::Water)
                .iter()
                .flat_map(|b| b.members.clone())
                .collect();
            for (i, r) in rooms.iter().enumerate() {
                if r.role == RoomRole::Kitchen && !water.contains(&i) {
                    let cx = r.x + r.w / 2;
                    let cy = r.y + r.h / 2;
                    zones[(cy * 3 / h) * 3 + (cx * 3 / w)] += 1;
                    total += 1;
                }
            }
        }
        assert!(total >= 60, "too few extra kitchens sampled: {total}");
        for (zone, &count) in zones.iter().enumerate() {
            let share = count as f64 / total as f64;
            assert!(
                (0.03..=0.25).contains(&share),
                "zone {zone} holds {share:.2} of extra kitchens (zones: {zones:?})"
            );
        }
    }

    /// Issue #54: extra kitchens never join a block. Every kitchen
    /// outside the water blocks must be a member of NO block at all
    /// (living and bedroom blocks keep their own members' roles).
    #[test]
    fn extra_kitchens_are_never_block_members() {
        for seed in 0..40u64 {
            for &(w, h) in &[(31usize, 25usize), (61, 45)] {
                let mut rng = StdRng::seed_from_u64(seed);
                let (_, rooms, _, _, _, blocks) = generate_maze_full_annotated(w, h, &mut rng);
                let water: Vec<usize> = blocks
                    .all_of_kind(BlockKind::Water)
                    .iter()
                    .flat_map(|b| b.members.clone())
                    .collect();
                for (i, r) in rooms.iter().enumerate() {
                    if r.role == RoomRole::Kitchen && !water.contains(&i) {
                        assert!(
                            !blocks.blocks.iter().any(|b| b.members.contains(&i)),
                            "extra kitchen {i} joined a block seed={seed} {w}x{h}"
                        );
                    }
                }
            }
        }
    }

    /// Issue #54: the run gate itself (the whole-layout hash roll)
    /// fires at roughly its named rate, independently of the clusters
    /// that solo extras and water-kitchen adjacency also produce.
    /// Measured over seeds 0..200 at 31x25: 25 hits (12.5%).
    #[test]
    fn kitchen_run_gate_fires_at_its_named_rate() {
        let mut hits = 0usize;
        let n = 200u64;
        for seed in 0..n {
            let mut rng = StdRng::seed_from_u64(seed);
            let (rooms, _) = layout(31, 25, &mut rng);
            if layout_roll(&rooms, 54) < KITCHEN_RUN_CHANCE_PCT {
                hits += 1;
            }
        }
        let share = hits as f64 / n as f64;
        assert!(
            (0.05..=0.20).contains(&share),
            "run gate share {share:.3} (hits={hits}/{n})"
        );
    }

    /// Largest connected cluster of rooms of one role (Issue #58)
    /// under shared-wall adjacency — `kitchen_cluster_max` generalised.
    fn role_cluster_max(rooms: &[Room], role: RoomRole) -> usize {
        let adj = room_adjacency(rooms);
        let mut seen = vec![false; rooms.len()];
        let mut best = 0;
        for i in 0..rooms.len() {
            if rooms[i].role != role || seen[i] {
                continue;
            }
            let mut stack = vec![i];
            seen[i] = true;
            let mut size = 0;
            while let Some(n) = stack.pop() {
                size += 1;
                for &j in &adj[n] {
                    if rooms[j].role == role && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
            best = best.max(size);
        }
        best
    }

    /// Largest cluster of `role` rooms that includes at least one
    /// room outside every block (Issue #58): the signature of a
    /// same-role run, as opposed to the block's own rooms (a water
    /// block holds one room of each water role, so a same-role
    /// cluster of 2+ reaching outside the blocks is a run — possibly
    /// grown by touching a block room of the same role).
    fn run_cluster_max(rooms: &[Room], blocks: &BlockReport, role: RoomRole) -> usize {
        let in_block: Vec<usize> = blocks
            .blocks
            .iter()
            .flat_map(|b| b.members.clone())
            .collect();
        let adj = room_adjacency(rooms);
        let mut seen = vec![false; rooms.len()];
        let mut best = 0;
        for i in 0..rooms.len() {
            if rooms[i].role != role || seen[i] {
                continue;
            }
            let mut stack = vec![i];
            seen[i] = true;
            let mut members = Vec::new();
            while let Some(n) = stack.pop() {
                members.push(n);
                for &j in &adj[n] {
                    if rooms[j].role == role && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
            if members.iter().any(|m| !in_block.contains(m)) {
                best = best.max(members.len());
            }
        }
        best
    }

    /// Issue #58 pinned encounters at 31x25 (layout path): seed 15
    /// grows a run of three toilets, seed 52 a run of three baths,
    /// seed 7 a run of three living rooms (the block living room
    /// plus a converted pair, or a converted chain — either way
    /// three living rooms share walls), and seed 1 dresses a
    /// consecutive cluster of fake Nobita's rooms.
    #[test]
    fn role_runs_pinned_seeds() {
        let mut rng = StdRng::seed_from_u64(15);
        let (_, rooms, _, _, _, blocks) = generate_maze_full_annotated(31, 25, &mut rng);
        assert_eq!(
            run_cluster_max(&rooms, &blocks, RoomRole::Toilet),
            3,
            "seed 15 toilet run"
        );

        let mut rng = StdRng::seed_from_u64(52);
        let (_, rooms, _, _, _, blocks) = generate_maze_full_annotated(31, 25, &mut rng);
        assert_eq!(
            run_cluster_max(&rooms, &blocks, RoomRole::Bath),
            3,
            "seed 52 bath run"
        );

        let mut rng = StdRng::seed_from_u64(7);
        let (_, rooms) = generate_maze(31, 25, &mut rng);
        assert_eq!(
            role_cluster_max(&rooms, RoomRole::Living),
            3,
            "seed 7 living run"
        );

        let mut rng = StdRng::seed_from_u64(1);
        let (_, rooms) = generate_maze(31, 25, &mut rng);
        let adj = room_adjacency(&rooms);
        let nobita_cluster = (0..rooms.len())
            .filter(|&i| rooms[i].nobita)
            .map(|i| 1 + adj[i].iter().filter(|&&j| rooms[j].nobita).count())
            .max()
            .unwrap_or(0);
        assert!(
            nobita_cluster >= 2,
            "seed 1 has no consecutive fake Nobita cluster"
        );
    }

    /// Issue #58 distribution: same-role runs happen for every role
    /// but stay occasional — ordinary floors (no run of a given role)
    /// remain the large majority. Measured over seeds 0..200 at
    /// 31x25: toilet runs 8.5%, bath runs 5%, living runs 5.5%.
    #[test]
    fn role_run_rates_stay_occasional() {
        let (mut toilet, mut bath, mut living) = (0usize, 0usize, 0usize);
        let n = 200u64;
        for seed in 0..n {
            let mut rng = StdRng::seed_from_u64(seed);
            let (_, rooms, _, _, _, blocks) = generate_maze_full_annotated(31, 25, &mut rng);
            if run_cluster_max(&rooms, &blocks, RoomRole::Toilet) >= 2 {
                toilet += 1;
            }
            if run_cluster_max(&rooms, &blocks, RoomRole::Bath) >= 2 {
                bath += 1;
            }
            if role_cluster_max(&rooms, RoomRole::Living) >= 2 {
                living += 1;
            }
        }
        let f = |c: usize| c as f64 / n as f64;
        assert!(
            (0.04..=0.14).contains(&f(toilet)),
            "toilet run share {:.2}",
            f(toilet)
        );
        assert!(
            (0.02..=0.10).contains(&f(bath)),
            "bath run share {:.2}",
            f(bath)
        );
        assert!(
            (0.02..=0.11).contains(&f(living)),
            "living run share {:.2}",
            f(living)
        );
    }

    /// Issue #58 position independence (Issue #45 principle): the
    /// rooms converted by role runs spread over the whole floor; no
    /// ninth of the floor is starved or dominant.
    #[test]
    fn role_run_positions_spread_over_the_floor() {
        let (w, h) = (121usize, 91usize);
        let mut zones = [0usize; 9];
        let mut total = 0usize;
        // Runs are per-floor events, so samples accumulate slowly
        // (about three run rooms per four floors even at this size);
        // the sweep is wider than the kitchen one for that reason.
        // Measured on this seed set: 225 run rooms, zone shares
        // 6.7%..16% — the raw-jitter chain selection of the first
        // #58 draft leaned to 0% in the bottom-middle ninth, which
        // is why the run passes select by the mixed key (see
        // `find_spare_chain`).
        for seed in 0..300u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let (_, rooms, _, _, _, blocks) = generate_maze_full_annotated(w, h, &mut rng);
            let in_block: Vec<usize> = blocks
                .blocks
                .iter()
                .flat_map(|b| b.members.clone())
                .collect();
            let adj = room_adjacency(&rooms);
            // Members of out-of-block same-role clusters (runs) of
            // the three converted roles.
            let mut counted = vec![false; rooms.len()];
            for i in 0..rooms.len() {
                if counted[i] || in_block.contains(&i) {
                    continue;
                }
                let role = rooms[i].role;
                if !matches!(role, RoomRole::Toilet | RoomRole::Bath | RoomRole::Living) {
                    continue;
                }
                let mut stack = vec![i];
                let mut members = vec![i];
                counted[i] = true;
                while let Some(n) = stack.pop() {
                    for &j in &adj[n] {
                        if rooms[j].role == role && !counted[j] && !in_block.contains(&j) {
                            counted[j] = true;
                            stack.push(j);
                            members.push(j);
                        }
                    }
                }
                if members.len() >= 2 {
                    for &m in &members {
                        let r = &rooms[m];
                        zones[((r.y + r.h / 2) * 3 / h) * 3 + (r.x + r.w / 2) * 3 / w] += 1;
                        total += 1;
                    }
                }
            }
        }
        assert!(total >= 150, "too few run rooms sampled: {total}");
        for (zone, &count) in zones.iter().enumerate() {
            let share = count as f64 / total as f64;
            assert!(
                (0.04..=0.22).contains(&share),
                "zone {zone} holds {share:.2} of run rooms (zones: {zones:?})"
            );
        }
    }

    /// Issue #58: corridor runs. The main corridor occasionally spans
    /// its whole band (rect from x=1 to the band's far edge) — the
    /// structural signature of the run — and such a span always
    /// reaches the long-corridor metric. Measured over seeds 0..200
    /// at 31x25: full-band on 5.5% of layout-path floors and 11.2%
    /// of planned floors (the two paths hash different segment
    /// geometry, so their realised rates differ around the 8% gate).
    /// Pinned: layout seed 35, planned seed 2 floor 2.
    #[test]
    fn corridor_runs_are_long_and_occasional() {
        let full_band = |c: &Room, w: usize| c.x == 1 && c.x + c.w == w - 1;
        // A full-band span has an independent geometric identity: it
        // covers every interior column, so its length is exactly
        // width - 2 — asserted directly instead of re-checking the
        // generator's own length gate against its own constant.
        let mut rng = StdRng::seed_from_u64(35);
        let (_, _, _, corridors, _, _) = generate_maze_full_annotated(31, 25, &mut rng);
        assert!(
            full_band(&corridors[0], 31),
            "seed 35 main corridor is not a full-band run: {:?}",
            corridors[0]
        );
        assert_eq!(corridors[0].w, 31 - 2);
        assert!(corridors[0].w >= CORRIDOR_LONG_MIN_CELLS);

        let mut hits = 0usize;
        let n = 200u64;
        for seed in 0..n {
            let mut rng = StdRng::seed_from_u64(seed);
            let (_, _, _, corridors, _, _) = generate_maze_full_annotated(31, 25, &mut rng);
            if full_band(&corridors[0], 31) {
                assert_eq!(corridors[0].w, 31 - 2);
                hits += 1;
            }
        }
        let share = hits as f64 / n as f64;
        assert!(
            (0.02..=0.11).contains(&share),
            "layout corridor run share {share:.2}"
        );

        // Planned path (the game's floors): the pinned generation
        // runs on its own fresh stream (seed 2, floors in order), so
        // it does not depend on the sweep below leaving the rng in
        // any particular state.
        let mut rng = StdRng::seed_from_u64(2);
        let plan = WorldPlan::new(31, 25, 3, &mut rng);
        let mut planned_hit = false;
        for floor in 0..3 {
            let (_, _, _, corridors, _, _) = generate_planned_floor_annotated(
                31,
                25,
                &plan.bands,
                &plan.shafts_for_floor(floor),
                &mut rng,
            );
            if floor == 2 {
                planned_hit = full_band(&corridors[0], 31);
                assert_eq!(corridors[0].w, 31 - 2);
            }
        }
        assert!(planned_hit, "planned seed 2 floor 2 corridor is not a run");

        let (mut floors, mut planned_hits) = (0usize, 0usize);
        for seed in 0..200u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let plan = WorldPlan::new(31, 25, 3, &mut rng);
            for floor in 0..3 {
                let (_, _, _, corridors, _, _) = generate_planned_floor_annotated(
                    31,
                    25,
                    &plan.bands,
                    &plan.shafts_for_floor(floor),
                    &mut rng,
                );
                floors += 1;
                if full_band(&corridors[0], 31) {
                    planned_hits += 1;
                }
            }
        }
        let share = planned_hits as f64 / floors as f64;
        assert!(
            (0.06..=0.17).contains(&share),
            "planned corridor run share {share:.2}"
        );
    }

    /// Issue #58: fake Nobita's rooms exist on a minority of floors,
    /// sometimes in consecutive clusters, always as spare bedrooms
    /// outside every block, and always lying on the green carpet.
    /// Measured over seeds 0..200 at 31x25: floors with a fake
    /// 42%, floors with a consecutive cluster 10.5%.
    #[test]
    fn nobita_fakes_exist_cluster_and_lie_on_carpet() {
        let (mut any, mut clustered) = (0usize, 0usize);
        let n = 200u64;
        for seed in 0..n {
            let mut rng = StdRng::seed_from_u64(seed);
            let (_, rooms, kinds, _, _, blocks) = generate_maze_full_annotated(31, 25, &mut rng);
            let in_block: Vec<usize> = blocks
                .blocks
                .iter()
                .flat_map(|b| b.members.clone())
                .collect();
            let adj = room_adjacency(&rooms);
            let mut has = false;
            let mut has_cluster = false;
            for (i, r) in rooms.iter().enumerate() {
                if !r.nobita {
                    continue;
                }
                has = true;
                assert_eq!(r.role, RoomRole::Bedroom, "seed={seed}");
                assert!(!in_block.contains(&i), "fake joined a block seed={seed}");
                assert_eq!(
                    kinds[r.y * 31 + r.x],
                    FloorKind::Carpet,
                    "fake not on carpet seed={seed}"
                );
                if adj[i].iter().any(|&j| rooms[j].nobita) {
                    has_cluster = true;
                }
            }
            any += has as usize;
            clustered += has_cluster as usize;
        }
        let f = |c: usize| c as f64 / n as f64;
        assert!(
            (0.30..=0.55).contains(&f(any)),
            "fake-Nobita floor share {:.2}",
            f(any)
        );
        assert!(
            (0.05..=0.18).contains(&f(clustered)),
            "fake-Nobita cluster share {:.2}",
            f(clustered)
        );
    }

    /// Issue #58 position independence (Issue #45 principle): fake
    /// Nobita rooms — cluster and solo alike — spread over the
    /// whole floor; no ninth of the floor is starved or dominant.
    /// Measured over seeds 0..40 at 121x91: 147 fakes, zone shares
    /// 6%..16%.
    #[test]
    fn nobita_positions_spread_over_the_floor() {
        let (w, h) = (121usize, 91usize);
        let mut zones = [0usize; 9];
        let mut total = 0usize;
        for seed in 0..40u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let (_, rooms, _, _, _, _) = generate_maze_full_annotated(w, h, &mut rng);
            for r in &rooms {
                if r.nobita {
                    zones[((r.y + r.h / 2) * 3 / h) * 3 + (r.x + r.w / 2) * 3 / w] += 1;
                    total += 1;
                }
            }
        }
        assert!(total >= 100, "too few fakes sampled: {total}");
        for (zone, &count) in zones.iter().enumerate() {
            let share = count as f64 / total as f64;
            assert!(
                (0.03..=0.25).contains(&share),
                "zone {zone} holds {share:.2} of fakes (zones: {zones:?})"
            );
        }
    }

    /// Door type is a function of the role pair, symmetric by construction.
    #[test]
    fn door_type_follows_role_pair() {
        let mk = |role: RoomRole| Room {
            x: 0,
            y: 0,
            w: 3,
            h: 2,
            role,
            nobita: false,
        };
        let rooms = vec![
            mk(RoomRole::Genkan),
            mk(RoomRole::Living),
            mk(RoomRole::Kitchen),
            mk(RoomRole::Bath),
            mk(RoomRole::Bedroom),
        ];
        assert_eq!(door_for(&rooms, None, 0, 1), TILE_DOOR_GENKAN);
        assert_eq!(door_for(&rooms, None, 1, 0), TILE_DOOR_GENKAN);
        assert_eq!(door_for(&rooms, None, 3, 4), TILE_DOOR_TOILET);
        assert_eq!(door_for(&rooms, None, 4, 3), TILE_DOOR_TOILET);
        assert_eq!(door_for(&rooms, None, 2, 4), TILE_DOOR_KITCHEN);
        assert_eq!(door_for(&rooms, None, 1, 4), TILE_DOOR_FUSUMA);
        // Kitchen<->kitchen (Issue #54: kitchens may be multiple and
        // consecutive) takes the kitchen door from both sides.
        let two_kitchens = vec![mk(RoomRole::Kitchen), mk(RoomRole::Kitchen)];
        assert_eq!(door_for(&two_kitchens, None, 0, 1), TILE_DOOR_KITCHEN);
        assert_eq!(door_for(&two_kitchens, None, 1, 0), TILE_DOOR_KITCHEN);
        // Corridor-facing doors: the corridor contributes no role, so the
        // room side alone decides (region id rooms.len() is the corridor).
        let hall = rooms.len();
        assert_eq!(door_for(&rooms, Some(hall), 0, hall), TILE_DOOR_GENKAN);
        assert_eq!(door_for(&rooms, Some(hall), hall, 3), TILE_DOOR_TOILET);
        assert_eq!(door_for(&rooms, Some(hall), 2, hall), TILE_DOOR_KITCHEN);
        assert_eq!(door_for(&rooms, Some(hall), hall, 4), TILE_DOOR_FUSUMA);
        assert_eq!(door_for(&rooms, Some(hall), 1, hall), TILE_DOOR_FUSUMA);
        // Windows never serve water rooms or the genkan.
        assert!(window_allowed(&rooms, None, 1, 4));
        assert!(!window_allowed(&rooms, None, 2, 4));
        assert!(!window_allowed(&rooms, None, 0, 1));
        assert!(window_allowed(&rooms, Some(hall), 4, hall));
        assert!(!window_allowed(&rooms, Some(hall), 3, hall));
    }

    /// Count corridor<->corridor junction cells (Issue #33): EMPTY cells
    /// on a wall line (owned by no region) with two DIFFERENT corridor
    /// regions on opposite sides. Junction cells are open passages —
    /// never door or window tiles.
    fn count_junction_cells(
        map: &NobiscuitMap,
        rooms: &[Room],
        corridors: &[Room],
        width: usize,
        height: usize,
    ) -> usize {
        let mut owner = vec![usize::MAX; width * height];
        for (i, r) in rooms.iter().chain(corridors.iter()).enumerate() {
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    owner[y * width + x] = i;
                }
            }
        }
        let base = rooms.len();
        let mut count = 0;
        for y in 1..height - 1 {
            for x in 1..width - 1 {
                if map.get(x as i32, y as i32) != Some(TILE_EMPTY) {
                    continue;
                }
                if owner[y * width + x] != usize::MAX {
                    continue; // region interior, not a wall-line cell
                }
                let (n, s) = (owner[(y - 1) * width + x], owner[(y + 1) * width + x]);
                let (e, w) = (owner[y * width + x + 1], owner[y * width + x - 1]);
                let is_corr = |v: usize| v != usize::MAX && v >= base;
                if (is_corr(n) && is_corr(s) && n != s) || (is_corr(e) && is_corr(w) && e != w) {
                    count += 1;
                }
            }
        }
        count
    }

    /// No door or window tile may sit between corridor space on both
    /// sides: corridor segments connect only through open junctions
    /// (Issue #33), and doors/windows keep their own type-consistent
    /// pairings. Deliberately stricter than `count_junction_cells`:
    /// there the two sides must be DIFFERENT segments by definition,
    /// here a typed opening with corridor on both sides is forbidden
    /// even for the same segment.
    fn assert_no_typed_opening_between_corridors(
        map: &NobiscuitMap,
        rooms: &[Room],
        corridors: &[Room],
        width: usize,
        height: usize,
    ) {
        let mut owner = vec![usize::MAX; width * height];
        for (i, r) in rooms.iter().chain(corridors.iter()).enumerate() {
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    owner[y * width + x] = i;
                }
            }
        }
        let base = rooms.len();
        let is_corr = |v: usize| v != usize::MAX && v >= base;
        for y in 1..height - 1 {
            for x in 1..width - 1 {
                if !is_opening_tile(map.get(x as i32, y as i32)) {
                    continue;
                }
                let (n, s) = (owner[(y - 1) * width + x], owner[(y + 1) * width + x]);
                let (e, w) = (owner[y * width + x + 1], owner[y * width + x - 1]);
                assert!(
                    !(is_corr(n) && is_corr(s)) && !(is_corr(e) && is_corr(w)),
                    "typed opening between corridors at {x},{y}"
                );
            }
        }
    }

    /// Issue #44 oracle: seam crossings are always paired — whenever
    /// one ring cell of a seam pair is opened, the other is opened with
    /// the same tile (door<->door, window<->window, or open interior on
    /// both sides), so a door never faces a wall or VOID across the
    /// seam — and every floor has at least one crossing per axis, so
    /// the wrap is actually walkable, not just theoretical.
    #[test]
    fn seam_openings_are_paired_and_cover_both_axes() {
        // A ring cell counts as opened when it is not a solid wall-like
        // tile: ring cells are never region interiors, so EMPTY there
        // can only be a seam opening.
        let opened = |t: Option<TileType>| {
            matches!(
                t,
                Some(
                    TILE_EMPTY
                        | TILE_DOOR_FUSUMA
                        | TILE_DOOR_KITCHEN
                        | TILE_DOOR_TOILET
                        | TILE_DOOR_GENKAN
                        | TILE_WINDOW_PASS
                )
            )
        };
        let check = |map: &NobiscuitMap, w: usize, h: usize, seed: u64| {
            let mut x_crossings = 0;
            let mut y_crossings = 0;
            for y in 0..h {
                let west = map.get(0, y as i32);
                let east = map.get(w as i32 - 1, y as i32);
                assert_ne!(west, Some(TILE_VOID), "seed={seed} {w}x{h}");
                assert_eq!(
                    opened(west),
                    opened(east),
                    "unpaired seam opening at row {y} seed={seed} {w}x{h}: {west:?} vs {east:?}"
                );
                if opened(west) {
                    assert_eq!(
                        west, east,
                        "seam pair tiles differ at row {y} seed={seed} {w}x{h}"
                    );
                    x_crossings += 1;
                }
            }
            for x in 0..w {
                let north = map.get(x as i32, 0);
                let south = map.get(x as i32, h as i32 - 1);
                assert_eq!(
                    opened(north),
                    opened(south),
                    "unpaired seam opening at col {x} seed={seed} {w}x{h}: {north:?} vs {south:?}"
                );
                if opened(north) {
                    assert_eq!(
                        north, south,
                        "seam pair tiles differ at col {x} seed={seed} {w}x{h}"
                    );
                    y_crossings += 1;
                }
            }
            assert!(x_crossings >= 1, "no X crossing seed={seed} {w}x{h}");
            assert!(y_crossings >= 1, "no Y crossing seed={seed} {w}x{h}");
            assert!(
                verify_connectivity(map, w, h),
                "torus connectivity seed={seed} {w}x{h}"
            );
        };
        for seed in 0..60u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            for &(w, h) in &[(15, 13), (25, 19), (31, 25), (61, 45), (121, 91)] {
                let (map, _) = generate_maze(w, h, &mut rng);
                check(&map, w, h, seed);
                let plan = WorldPlan::new(w, h, 3, &mut rng);
                for floor in 0..2 {
                    let (map, _, _, _) = generate_planned_floor(
                        w,
                        h,
                        &plan.bands,
                        &plan.shafts_for_floor(floor),
                        &mut rng,
                    );
                    check(&map, w, h, seed);
                }
            }
        }
    }

    /// Rebuild the owner grid from rooms + corridors (mirrors the
    /// generation fill) for the Issue #45 anomaly oracles.
    fn owner_grid(rooms: &[Room], corridors: &[Room], w: usize, h: usize) -> Vec<usize> {
        let mut owner = vec![usize::MAX; w * h];
        for (i, r) in rooms.iter().chain(corridors.iter()).enumerate() {
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    owner[y * w + x] = i;
                }
            }
        }
        owner
    }

    /// Interior openings between regions `a` and `b` in the finished
    /// map: (cell, tile) for each opening cell whose two sides are
    /// exactly those regions.
    fn openings_between(
        map: &NobiscuitMap,
        owner: &[usize],
        w: usize,
        h: usize,
        a: usize,
        b: usize,
    ) -> Vec<((usize, usize), TileType)> {
        let mut out = Vec::new();
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let Some(t) = map.get(x as i32, y as i32) else {
                    continue;
                };
                if !is_opening_tile(Some(t)) {
                    continue;
                }
                let pair = |o1: usize, o2: usize| {
                    o1 != usize::MAX
                        && o2 != usize::MAX
                        && o1 != o2
                        && o1.min(o2) == a.min(b)
                        && o1.max(o2) == a.max(b)
                };
                let (n, s) = (owner[(y - 1) * w + x], owner[(y + 1) * w + x]);
                let (e, wst) = (owner[y * w + x + 1], owner[y * w + x - 1]);
                if pair(n, s) || pair(e, wst) {
                    out.push(((x, y), t));
                }
            }
        }
        out
    }

    fn is_door_tile(t: TileType) -> bool {
        matches!(
            t,
            TILE_DOOR_FUSUMA | TILE_DOOR_KITCHEN | TILE_DOOR_TOILET | TILE_DOOR_GENKAN
        )
    }

    /// Issue #45: anomaly staircase groups share their slot band row
    /// and direction, keep a >= 3-wide room gap between neighbours and
    /// the usual outer margins. Clusters actually occur across seeds
    /// and sizes. (Issue #55 adaptation: the old "goal boundary always
    /// stays single" assertion is gone — there is no goal boundary;
    /// every boundary, the top one included, rolls the anomaly like
    /// any other.)
    #[test]
    fn anomaly_stair_groups_are_spaced_and_share_a_band() {
        let mut multi = 0;
        for seed in 0..200u64 {
            for &(w, h, nf) in &[(31usize, 25usize, 4usize), (51, 41, 5), (121, 91, 12)] {
                let mut rng = StdRng::seed_from_u64(seed);
                let plan = WorldPlan::new(w, h, nf, &mut rng);
                assert_eq!(plan.shafts.len(), nf - 1, "seed={seed} {w}x{h}");
                for g in &plan.shafts {
                    if g.len() >= 2 {
                        multi += 1;
                    }
                    assert!(g.len() <= ANOMALY_STAIRS_MAX, "seed={seed} {w}x{h}");
                    for s in g {
                        assert!(s.x >= 5, "shaft west margin seed={seed} {w}x{h}");
                        assert!(s.max_x() <= w - 6, "shaft east margin seed={seed} {w}x{h}");
                    }
                    for pair in g.windows(2) {
                        assert_eq!(pair[0].y, pair[1].y, "cluster shares its band");
                        assert_eq!(pair[0].dir, pair[1].dir, "cluster shares its direction");
                        assert!(
                            pair[1].x >= pair[0].max_x() + 6,
                            "gap between cluster shafts holds a room: seed={seed} {w}x{h}"
                        );
                    }
                }
            }
        }
        assert!(multi >= 10, "staircase clusters too rare: {multi}");
    }

    /// Issue #45: on a door-zone floor, every opening placed between
    /// two zone regions is a door (never a window), the zone carries
    /// at least the minimum door count, and the floor stays connected.
    #[test]
    fn door_zone_openings_are_all_doors() {
        let mut found = 0;
        for seed in 0..200u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let (map, rooms, _, corridors, report, _) =
                generate_maze_full_annotated(31, 25, &mut rng);
            let Some(zone) = &report.door_zone else {
                continue;
            };
            found += 1;
            let owner = owner_grid(&rooms, &corridors, 31, 25);
            let mut doors = 0;
            for i in 0..zone.len() {
                for j in i + 1..zone.len() {
                    for (_, t) in openings_between(&map, &owner, 31, 25, zone[i], zone[j]) {
                        assert!(
                            is_door_tile(t),
                            "non-door opening {t:?} inside door zone seed={seed}"
                        );
                        doors += 1;
                    }
                }
            }
            assert!(
                doors >= DOOR_ZONE_MIN_EDGES,
                "door zone with only {doors} doors seed={seed}"
            );
            assert!(verify_connectivity(&map, 31, 25), "seed={seed}");
            if found >= 5 {
                break;
            }
        }
        assert!(found >= 3, "door zones too rare in sweep: {found}");
    }

    /// Issue #45: a window run is a real line of pass-through windows:
    /// at least 3 windows survive on the reported wall line, each with
    /// a region on both sides, strung along the line without big gaps.
    /// (Sample widened for Issue #47: the first 8 runs in 400 seeds,
    /// up from the first 5 in 200.)
    #[test]
    fn window_run_is_a_line_of_windows() {
        let mut found = 0;
        for seed in 0..400u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let (map, rooms, _, corridors, report, _) =
                generate_maze_full_annotated(31, 25, &mut rng);
            let Some(run) = report.window_run else {
                continue;
            };
            found += 1;
            let owner = owner_grid(&rooms, &corridors, 31, 25);
            let mut cells: Vec<usize> = Vec::new();
            if run.horizontal {
                for x in 1..30 {
                    if map.get(x as i32, run.line as i32) == Some(TILE_WINDOW_PASS) {
                        let (n, s) = (
                            owner[(run.line - 1) * 31 + x],
                            owner[(run.line + 1) * 31 + x],
                        );
                        if n != usize::MAX && s != usize::MAX && n != s {
                            cells.push(x);
                        }
                    }
                }
            } else {
                for y in 1..24 {
                    if map.get(run.line as i32, y as i32) == Some(TILE_WINDOW_PASS) {
                        let (e, wst) = (owner[y * 31 + run.line + 1], owner[y * 31 + run.line - 1]);
                        if e != usize::MAX && wst != usize::MAX && e != wst {
                            cells.push(y);
                        }
                    }
                }
            }
            assert!(
                cells.len() >= 3,
                "window run degenerated to {} windows seed={seed}",
                cells.len()
            );
            cells.sort_unstable();
            let max_gap = cells.windows(2).map(|p| p[1] - p[0]).max().unwrap_or(0);
            assert!(
                max_gap <= 9,
                "window run scattered: gap {max_gap} seed={seed} cells={cells:?}"
            );
            assert!(verify_connectivity(&map, 31, 25), "seed={seed}");
            if found >= 8 {
                break;
            }
        }
        assert!(found >= 5, "window runs too rare in sweep: {found}");
    }

    /// Regression (Issue #45 review): the room-to-room door guarantee
    /// must hold in the FINISHED map as an interior-wall door, not
    /// just at selection time — a seam-only pair can satisfy the
    /// selection-time check while the flat projection has no
    /// room-to-room door at all. Mutation-verified: with the
    /// interior-pair preference reverted, seeds 171, 380, 500, 584,
    /// 1209, 1250 and 1471 in this sweep produce floors with no
    /// interior room-to-room door.
    #[test]
    fn door_guarantee_lands_an_interior_door() {
        for seed in 0..1500u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let (map, rooms, _, corridors, _, _) = generate_maze_full_annotated(15, 13, &mut rng);
            if rooms.len() < 2 {
                continue;
            }
            let owner = owner_grid(&rooms, &corridors, 15, 13);
            let mut interior_doors = 0;
            for y in 1..12usize {
                for x in 1..14usize {
                    let Some(t) = map.get(x as i32, y as i32) else {
                        continue;
                    };
                    if !is_door_tile(t) {
                        continue;
                    }
                    for (a, b) in [
                        (owner[(y - 1) * 15 + x], owner[(y + 1) * 15 + x]),
                        (owner[y * 15 + x - 1], owner[y * 15 + x + 1]),
                    ] {
                        if a < rooms.len() && b < rooms.len() && a != b {
                            interior_doors += 1;
                        }
                    }
                }
            }
            assert!(
                interior_doors >= 1,
                "seed {seed}: finished floor has no interior room-to-room door"
            );
        }
    }

    /// Issue #45 distribution: anomalies stay occasional (the rates
    /// below are measured against the ANOMALY_*_CHANCE constants with
    /// wide margins), and their placement is position-independent —
    /// zone centroids and run lines spread over every third of the
    /// floor, and staircase clusters appear in both slots and both
    /// halves of the floor.
    #[test]
    fn anomaly_rates_and_position_independence() {
        let (mut dz, mut wr, mut any) = (0usize, 0usize, 0usize);
        let mut zone_x = [0usize; 3];
        let mut zone_y = [0usize; 3];
        let mut run_pos = [0usize; 3];
        for seed in 0..1000u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let (_, rooms, _, corridors, report, _) =
                generate_maze_full_annotated(31, 25, &mut rng);
            let mut has = false;
            if let Some(zone) = &report.door_zone {
                dz += 1;
                has = true;
                let regions: Vec<&Room> = rooms.iter().chain(corridors.iter()).collect();
                let (mut cx, mut cy) = (0.0f64, 0.0f64);
                for &id in zone {
                    let r = regions[id];
                    cx += r.x as f64 + r.w as f64 / 2.0;
                    cy += r.y as f64 + r.h as f64 / 2.0;
                }
                cx /= zone.len() as f64;
                cy /= zone.len() as f64;
                zone_x[((cx * 3.0 / 31.0) as usize).min(2)] += 1;
                zone_y[((cy * 3.0 / 25.0) as usize).min(2)] += 1;
            }
            if let Some(run) = &report.window_run {
                wr += 1;
                has = true;
                let t = if run.horizontal {
                    run.line * 3 / 25
                } else {
                    run.line * 3 / 31
                };
                run_pos[t.min(2)] += 1;
            }
            if has {
                any += 1;
            }
        }
        // Bands are ~±45% around the measured values on this fixed
        // seed set (door 35, window 42, any 75 per 1000): tight
        // enough that halving a chance constant fails the test.
        assert!(
            (0.022..=0.052).contains(&(dz as f64 / 1000.0)),
            "door zone rate {dz}/1000"
        );
        // Issue #58 adaptation: the window-run rate fell to 26/1000.
        // The role runs convert some bedrooms to toilets/baths —
        // window-ineligible roles — so on those floors fewer
        // window-eligible pairs remain and marginal runs no longer
        // reach the minimum length. The anomaly mechanism itself is
        // unchanged; the band is re-measured around the new value.
        assert!(
            (0.014..=0.040).contains(&(wr as f64 / 1000.0)),
            "window run rate {wr}/1000"
        );
        assert!(
            (0.05..=0.11).contains(&(any as f64 / 1000.0)),
            "any-anomaly rate {any}/1000"
        );
        for (name, thirds) in [
            ("zone x", zone_x),
            ("zone y", zone_y),
            ("run line", run_pos),
        ] {
            let total: usize = thirds.iter().sum();
            assert!(total >= 20, "{name}: too few samples {thirds:?}");
            for (i, &c) in thirds.iter().enumerate() {
                assert!(
                    c * 10 >= total,
                    "{name} third {i} starved (position bias?): {thirds:?}"
                );
                assert!(
                    c * 4 <= total * 3,
                    "{name} third {i} dominates (position bias?): {thirds:?}"
                );
            }
        }
        // Staircase clusters: rate per boundary, both slots, both
        // halves of the floor. (Issue #55 adaptation: the last
        // boundary is no longer skipped as the "goal boundary" — all
        // boundaries are eligible, so the sample covers 3 boundaries
        // per plan instead of 2.)
        let (mut multi, mut bounds, mut west, mut east) = (0usize, 0usize, 0usize, 0usize);
        let mut slots = [0usize; 2];
        for seed in 0..400u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let plan = WorldPlan::new(31, 25, 4, &mut rng);
            for (b, g) in plan.shafts.iter().enumerate() {
                bounds += 1;
                if g.len() >= 2 {
                    multi += 1;
                    slots[b % 2] += 1;
                    for s in g {
                        if s.x + s.cols() / 2 < 31 / 2 {
                            west += 1;
                        } else {
                            east += 1;
                        }
                    }
                }
            }
        }
        let rate = multi as f64 / bounds as f64;
        // Measured 36/1200 on this fixed seed set (all boundaries
        // counted since Issue #55); the band catches a halved or
        // doubled ANOMALY_STAIRS_CHANCE.
        assert!(
            (0.022..=0.06).contains(&rate),
            "multi-shaft boundary rate {multi}/{bounds}"
        );
        assert!(
            west >= 5 && east >= 5,
            "cluster x spread west={west} east={east}"
        );
        assert!(
            slots[0] >= 1 && slots[1] >= 1,
            "clusters in both slots: {slots:?}"
        );
    }

    /// Issue #33 oracle: corridor<->corridor direct junctions actually
    /// occur across seeds and sizes (counted structurally, not by
    /// screenshot), each junction is a 1–2 cell open passage, typed
    /// openings never join corridors, and floors stay connected.
    /// Measured rates when this oracle was written: legacy path 60/60
    /// floors at every size; planned path 50/60 (31x25), 58/60 (61x45),
    /// 60/60 (121x91). Thresholds keep a wide margin under both.
    #[test]
    fn corridor_junctions_form_a_network() {
        for &(w, h) in &[(25usize, 19usize), (31, 25), (61, 45), (121, 91)] {
            let (mut floors, mut with_j, mut cells) = (0, 0, 0);
            for seed in 0..60u64 {
                let mut rng = StdRng::seed_from_u64(seed);
                let (map, rooms, _, corridors) = generate_maze_full(w, h, &mut rng);
                floors += 1;
                let j = count_junction_cells(&map, &rooms, &corridors, w, h);
                assert!(
                    j <= 2,
                    "junction wider than 2 cells: {j} seed={seed} {w}x{h}"
                );
                if j > 0 {
                    with_j += 1;
                }
                cells += j;
                assert_no_typed_opening_between_corridors(&map, &rooms, &corridors, w, h);
                assert!(verify_connectivity(&map, w, h), "seed={seed} {w}x{h}");
            }
            assert!(
                with_j * 10 >= floors * 9,
                "legacy {w}x{h}: junctions on only {with_j}/{floors} floors"
            );
            assert!(
                cells >= with_j,
                "legacy {w}x{h}: junction without open cells"
            );
        }
        for &(w, h) in &[(31usize, 25usize), (61, 45), (121, 91)] {
            let (mut floors, mut with_j) = (0, 0);
            for seed in 0..30u64 {
                let mut rng = StdRng::seed_from_u64(seed);
                let plan = WorldPlan::new(w, h, 3, &mut rng);
                for floor in 0..2 {
                    let (map, rooms, _, corridors) = generate_planned_floor(
                        w,
                        h,
                        &plan.bands,
                        &plan.shafts_for_floor(floor),
                        &mut rng,
                    );
                    floors += 1;
                    let j = count_junction_cells(&map, &rooms, &corridors, w, h);
                    assert!(
                        j <= 2,
                        "junction wider than 2 cells: {j} seed={seed} {w}x{h}"
                    );
                    if j > 0 {
                        with_j += 1;
                    }
                    assert_no_typed_opening_between_corridors(&map, &rooms, &corridors, w, h);
                    assert!(
                        verify_connectivity(&map, w, h),
                        "seed={seed} {w}x{h} floor={floor}"
                    );
                }
            }
            assert!(
                with_j * 4 >= floors * 3,
                "planned {w}x{h}: junctions on only {with_j}/{floors} floors"
            );
        }
    }
    /// The opening tile on the shared wall between two rooms, if the
    /// pair shares a wall and an opening was placed on it (Issue #47
    /// test helper).
    fn shared_wall_opening(
        map: &NobiscuitMap,
        rooms: &[Room],
        a: usize,
        b: usize,
    ) -> Option<TileType> {
        let (ra, rb) = (rooms[a], rooms[b]);
        let mut cells: Vec<(usize, usize)> = Vec::new();
        if rb.x == ra.x + ra.w + 1 || ra.x == rb.x + rb.w + 1 {
            let wx = if rb.x == ra.x + ra.w + 1 {
                ra.x + ra.w
            } else {
                rb.x + rb.w
            };
            let lo = ra.y.max(rb.y);
            let hi = (ra.y + ra.h).min(rb.y + rb.h);
            cells.extend((lo..hi).map(|y| (wx, y)));
        }
        if rb.y == ra.y + ra.h + 1 || ra.y == rb.y + rb.h + 1 {
            let wy = if rb.y == ra.y + ra.h + 1 {
                ra.y + ra.h
            } else {
                rb.y + rb.h
            };
            let lo = ra.x.max(rb.x);
            let hi = (ra.x + ra.w).min(rb.x + rb.w);
            cells.extend((lo..hi).map(|x| (x, wy)));
        }
        cells.iter().find_map(|&(x, y)| {
            let t = map.get(x as i32, y as i32);
            match t {
                Some(
                    TILE_DOOR_FUSUMA | TILE_DOOR_KITCHEN | TILE_DOOR_TOILET | TILE_DOOR_GENKAN
                    | TILE_WINDOW_PASS,
                ) => t,
                _ => None,
            }
        })
    }

    /// Is the member set connected through `links` (an adjacency
    /// predicate over member ids)?
    fn members_connected(members: &[usize], links: impl Fn(usize, usize) -> bool) -> bool {
        let mut seen = vec![members[0]];
        let mut stack = vec![members[0]];
        while let Some(n) = stack.pop() {
            for &m in members {
                if !seen.contains(&m) && links(n, m) {
                    seen.push(m);
                    stack.push(m);
                }
            }
        }
        seen.len() == members.len()
    }

    /// Issue #47: the water roles form one adjacent block per set —
    /// kitchen, bath and toilet as a single connected cluster of
    /// neighbouring rooms, joined room to room by doors of the
    /// role-pair type, never by a window. No water room is left
    /// scattered outside a block at these sizes, and blocks never
    /// share a room.
    #[test]
    fn water_rooms_form_contiguous_blocks() {
        for seed in 0..40u64 {
            for &(w, h) in &[(31usize, 25usize), (61, 45)] {
                let mut rng = StdRng::seed_from_u64(seed);
                let (map, rooms, _, _, _, blocks) = generate_maze_full_annotated(w, h, &mut rng);
                // Blocks are disjoint.
                let mut claimed: Vec<usize> = Vec::new();
                for bl in &blocks.blocks {
                    for &m in &bl.members {
                        assert!(
                            !claimed.contains(&m),
                            "room {m} in two blocks seed={seed} {w}x{h}"
                        );
                        claimed.push(m);
                    }
                }
                let water = blocks.all_of_kind(BlockKind::Water);
                assert!(
                    !water.is_empty(),
                    "no water block formed seed={seed} {w}x{h}"
                );
                let mut in_water_block: Vec<usize> = Vec::new();
                for bl in &water {
                    assert_eq!(bl.members.len(), 3, "seed={seed} {w}x{h}");
                    let mut roles: Vec<RoomRole> =
                        bl.members.iter().map(|&i| rooms[i].role).collect();
                    roles.sort_by_key(|r| format!("{r:?}"));
                    assert_eq!(
                        roles,
                        [RoomRole::Bath, RoomRole::Kitchen, RoomRole::Toilet],
                        "water block roles seed={seed} {w}x{h}"
                    );
                    // One connected cluster via shared walls.
                    assert!(
                        members_connected(&bl.members, |a, b| rooms_share_wall(
                            &rooms[a], &rooms[b]
                        )),
                        "water block not contiguous seed={seed} {w}x{h}: {:?}",
                        bl.members
                    );
                    // Joined room to room by doors: the door graph
                    // over the members is connected, every opening
                    // between members is the pair's door (never a
                    // window), of the role-pair type.
                    assert!(
                        members_connected(&bl.members, |a, b| matches!(
                            shared_wall_opening(&map, &rooms, a, b),
                            Some(
                                TILE_DOOR_FUSUMA
                                    | TILE_DOOR_KITCHEN
                                    | TILE_DOOR_TOILET
                                    | TILE_DOOR_GENKAN
                            )
                        )),
                        "water block not door-connected seed={seed} {w}x{h}: {:?}",
                        bl.members
                    );
                    for x in 0..bl.members.len() {
                        for y in x + 1..bl.members.len() {
                            let (a, b) = (bl.members[x], bl.members[y]);
                            if rooms_share_wall(&rooms[a], &rooms[b]) {
                                let opening = shared_wall_opening(&map, &rooms, a, b);
                                assert!(
                                    matches!(
                                        opening,
                                        Some(
                                            TILE_DOOR_FUSUMA
                                                | TILE_DOOR_KITCHEN
                                                | TILE_DOOR_TOILET
                                                | TILE_DOOR_GENKAN
                                        )
                                    ),
                                    "water block pair ({a},{b}) opening is {opening:?}                                      seed={seed} {w}x{h}"
                                );
                                assert_eq!(
                                    opening,
                                    Some(door_for(&rooms, None, a, b)),
                                    "water block door type seed={seed} {w}x{h}"
                                );
                            }
                        }
                    }
                    in_water_block.extend(&bl.members);
                }
                // Every bath / toilet belongs to a water block.
                // Kitchens are exempt since Issue #54: extra kitchens
                // beyond the water sets are legitimate and sit outside
                // the blocks by design (each water block still holds
                // exactly one kitchen, asserted above).
                // Issue #58 extends the exemption to baths and
                // toilets, but only as members of a same-role run: an
                // out-of-block bath/toilet must sit in a connected
                // cluster of at least two rooms of its own role (the
                // converted chain, possibly grown by touching a block
                // room of the same role). A lone scattered bath or
                // toilet is still a failure — which also makes this
                // oracle assert that the no-triple fallback in
                // `assign_roles` (whose scattered bath/toilet would
                // be out-of-block singletons) stays unreachable at
                // the tested sizes.
                let adj = room_adjacency(&rooms);
                let run_cluster = |start: usize| -> usize {
                    let role = rooms[start].role;
                    let mut seen = vec![false; rooms.len()];
                    let mut stack = vec![start];
                    seen[start] = true;
                    let mut size = 0;
                    while let Some(n) = stack.pop() {
                        size += 1;
                        for &j in &adj[n] {
                            if rooms[j].role == role && !seen[j] {
                                seen[j] = true;
                                stack.push(j);
                            }
                        }
                    }
                    size
                };
                for (i, r) in rooms.iter().enumerate() {
                    if matches!(r.role, RoomRole::Bath | RoomRole::Toilet)
                        && !in_water_block.contains(&i)
                    {
                        assert!(
                            run_cluster(i) >= 2,
                            "scattered water room {i} seed={seed} {w}x{h}"
                        );
                    }
                }
                assert!(verify_connectivity(&map, w, h), "seed={seed} {w}x{h}");
            }
        }
    }

    /// Issue #47: the living block (living room + adjacent
    /// continuation room) and the bedroom block (bedroom + small
    /// adjacent closet room) form on the great majority of floors,
    /// each joined by a door on the shared wall.
    #[test]
    fn living_and_bedroom_blocks_connect_by_doors() {
        let (mut floors, mut living_seen, mut bedroom_seen) = (0usize, 0usize, 0usize);
        for seed in 0..40u64 {
            for &(w, h) in &[(31usize, 25usize), (61, 45)] {
                floors += 1;
                let mut rng = StdRng::seed_from_u64(seed);
                let (map, rooms, kinds, _, _, blocks) =
                    generate_maze_full_annotated(w, h, &mut rng);
                if let Some(bl) = blocks.of_kind(BlockKind::Living) {
                    living_seen += 1;
                    assert_eq!(bl.members.len(), 2, "seed={seed} {w}x{h}");
                    // Issue #58 adaptation: a floor may hold extra
                    // living rooms (same-role runs), so the block's
                    // living room is identified among the members, not
                    // as the first living room on the floor.
                    let living = bl
                        .members
                        .iter()
                        .copied()
                        .find(|&i| rooms[i].role == RoomRole::Living)
                        .expect("living block holds a living room");
                    assert!(bl.members.contains(&living), "seed={seed} {w}x{h}");
                    let cont = bl.members.iter().copied().find(|&i| i != living).unwrap();
                    assert_eq!(rooms[cont].role, RoomRole::Bedroom, "seed={seed} {w}x{h}");
                    assert!(
                        rooms_share_wall(&rooms[living], &rooms[cont]),
                        "continuation room not adjacent seed={seed} {w}x{h}"
                    );
                    assert_eq!(
                        shared_wall_opening(&map, &rooms, living, cont),
                        Some(TILE_DOOR_FUSUMA),
                        "living block door seed={seed} {w}x{h}"
                    );
                    // Both rooms are tatami-floored washitsu space.
                    for &i in &bl.members {
                        assert_eq!(
                            kinds[rooms[i].y * w + rooms[i].x],
                            FloorKind::Tatami,
                            "seed={seed} {w}x{h}"
                        );
                    }
                }
                if let Some(bl) = blocks.of_kind(BlockKind::Bedroom) {
                    bedroom_seen += 1;
                    assert_eq!(bl.members.len(), 2, "seed={seed} {w}x{h}");
                    let (a, b) = (bl.members[0], bl.members[1]);
                    assert_eq!(rooms[a].role, RoomRole::Bedroom, "seed={seed} {w}x{h}");
                    assert_eq!(rooms[b].role, RoomRole::Bedroom, "seed={seed} {w}x{h}");
                    assert!(
                        rooms_share_wall(&rooms[a], &rooms[b]),
                        "bedroom block not adjacent seed={seed} {w}x{h}"
                    );
                    assert!(
                        matches!(
                            shared_wall_opening(&map, &rooms, a, b),
                            Some(TILE_DOOR_FUSUMA)
                        ),
                        "bedroom block door seed={seed} {w}x{h}"
                    );
                    // The closet is the smaller of the pair. The
                    // 12-cell bound is emergent — it follows from
                    // picking the smallest adjacent room, it is not
                    // a construction rule — and is pinned here as a
                    // measured property of the sweep.
                    let small = rooms[a].area().min(rooms[b].area());
                    assert!(small <= 12, "closet too big ({small}) seed={seed} {w}x{h}");
                }
            }
        }
        assert!(
            living_seen * 10 >= floors * 9,
            "living blocks too rare: {living_seen}/{floors}"
        );
        assert!(
            bedroom_seen * 10 >= floors * 9,
            "bedroom blocks too rare: {bedroom_seen}/{floors}"
        );
    }

    /// Issue #47 + the position principle from Issue #45: water block
    /// anchors spread over the whole floor — no zone of the 3x3 grid
    /// is starved or dominant, so a block's presence never reveals
    /// where on the floor the player is. Measured on seed 0..24 at
    /// the largest tier (about 19 water blocks per floor): every zone
    /// held 8-15% of anchors.
    #[test]
    fn block_anchor_positions_spread_over_the_floor() {
        let (w, h) = (121usize, 91usize);
        let mut zones = [0usize; 9];
        let mut total = 0usize;
        for seed in 0..24u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let (_, rooms, _, _, _, blocks) = generate_maze_full_annotated(w, h, &mut rng);
            for bl in blocks.all_of_kind(BlockKind::Water) {
                let cx = bl
                    .members
                    .iter()
                    .map(|&i| rooms[i].x + rooms[i].w / 2)
                    .sum::<usize>()
                    / bl.members.len();
                let cy = bl
                    .members
                    .iter()
                    .map(|&i| rooms[i].y + rooms[i].h / 2)
                    .sum::<usize>()
                    / bl.members.len();
                zones[(cy * 3 / h) * 3 + (cx * 3 / w)] += 1;
                total += 1;
            }
        }
        assert!(total >= 300, "too few water blocks sampled: {total}");
        for (zone, &count) in zones.iter().enumerate() {
            let share = count as f64 / total as f64;
            assert!(
                (0.03..=0.25).contains(&share),
                "zone {zone} holds {share:.2} of water block anchors (zones: {zones:?})"
            );
        }
    }
}
