use termray::{Camera, TileMap};

use crate::heights::NobiscuitHeightMap;

/// Cardinal direction (90-degree increments)
#[derive(Debug, Clone, Copy, PartialEq)]
enum Dir {
    East,  // angle = 0
    South, // angle = π/2
    West,  // angle = π
    North, // angle = 3π/2
}

impl Dir {
    fn angle(self) -> f64 {
        match self {
            Dir::East => 0.0,
            Dir::South => std::f64::consts::FRAC_PI_2,
            Dir::West => std::f64::consts::PI,
            Dir::North => std::f64::consts::FRAC_PI_2 * 3.0,
        }
    }

    fn dx(self) -> i32 {
        match self {
            Dir::East => 1,
            Dir::West => -1,
            _ => 0,
        }
    }

    fn dy(self) -> i32 {
        match self {
            Dir::South => 1,
            Dir::North => -1,
            _ => 0,
        }
    }

    fn turn_left(self) -> Dir {
        match self {
            Dir::East => Dir::North,
            Dir::North => Dir::West,
            Dir::West => Dir::South,
            Dir::South => Dir::East,
        }
    }

    fn turn_right(self) -> Dir {
        match self {
            Dir::East => Dir::South,
            Dir::South => Dir::West,
            Dir::West => Dir::North,
            Dir::North => Dir::East,
        }
    }

    /// Nearest cardinal direction to a continuous angle (used when
    /// snapping back to Classic mode).
    fn nearest(angle: f64) -> Dir {
        let norm = angle.rem_euclid(std::f64::consts::TAU);
        let quadrant =
            ((norm + std::f64::consts::FRAC_PI_4) / std::f64::consts::FRAC_PI_2) as u32 % 4;
        match quadrant {
            0 => Dir::East,
            1 => Dir::South,
            2 => Dir::West,
            _ => Dir::North,
        }
    }
}

/// Control mode for player movement and turning (Issue #12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayerMode {
    /// Grid-based movement with 90-degree turns (Wizardry style).
    #[default]
    Classic,
    /// Free continuous movement with smooth rotation and wall sliding
    /// (DOOM / Exit 8 style).
    Modern,
}

/// Interpolation state for smooth grid movement / turning
#[derive(Debug, Clone)]
enum Motion {
    Idle,
    Moving {
        from_x: f64,
        from_y: f64,
        to_x: f64,
        to_y: f64,
        progress: f64,
    },
    Turning {
        from_angle: f64,
        to_angle: f64,
        progress: f64,
    },
}

/// Animation speed (fraction of move completed per second).
/// 1.0 / MOVE_SPEED = seconds per tile.
const MOVE_SPEED: f64 = 4.0;
const TURN_SPEED: f64 = 6.0;
/// Free-movement speed in tiles per second (modern mode).
const FREE_MOVE_SPEED: f64 = 3.5;
/// Free-turning speed in radians per second (modern mode).
const FREE_TURN_SPEED: f64 = 2.2;
/// Player collision radius in tile units (modern mode).
const COLLISION_RADIUS: f64 = 0.25;

/// The player: a grid position, a facing, and an eased camera. Movement
/// decisions (which cell, which floor) belong to `World::resolve_move`;
/// the player only animates toward a target the world approved, and its
/// eye height follows the floor height under the camera so walking up a
/// staircase raises the view smoothly (Issue #30).
pub struct Player {
    pub camera: Camera,
    /// Grid position (tile coordinates)
    grid_x: i32,
    grid_y: i32,
    facing: Dir,
    motion: Motion,
    mode: PlayerMode,
    /// (width, height) of the current floor when it wraps around
    /// (Issue #44), set by the main loop each frame. While set, the
    /// camera position is canonicalised modulo the map size whenever
    /// no grid step is in flight, and a classic step whose target lies
    /// across the seam animates toward the adjacent copy's cell centre,
    /// so the crossing is one continuous motion.
    pub wrap_dims: Option<(i32, i32)>,
}

impl Player {
    pub fn new(x: f64, y: f64) -> Self {
        let gx = x as i32;
        let gy = y as i32;
        let facing = Dir::East;
        Self {
            camera: Camera::new(
                gx as f64 + 0.5,
                gy as f64 + 0.5,
                facing.angle(),
                std::f64::consts::FRAC_PI_3,
            ),
            grid_x: gx,
            grid_y: gy,
            facing,
            motion: Motion::Idle,
            mode: PlayerMode::default(),
            wrap_dims: None,
        }
    }

    pub fn mode(&self) -> PlayerMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: PlayerMode) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.motion = Motion::Idle;
        if mode == PlayerMode::Modern {
            // Entering Modern mid-animation: the grid must name the tile
            // the camera is actually in, not a step target it has not
            // reached yet — `World::free_move_axis` feeds `grid_pos` to
            // `resolve_move`, whose shaft test trusts the source cell.
            self.grid_x = self.camera.x.floor() as i32;
            self.grid_y = self.camera.y.floor() as i32;
        }
        if mode == PlayerMode::Classic {
            // Snap continuous camera coordinates back to tile center and
            // cardinal angle.
            self.grid_x = self.camera.x.floor() as i32;
            self.grid_y = self.camera.y.floor() as i32;
            self.camera.x = self.grid_x as f64 + 0.5;
            self.camera.y = self.grid_y as f64 + 0.5;
            self.facing = Dir::nearest(self.camera.angle);
            self.camera.angle = self.facing.angle();
        }
    }

    pub fn is_idle(&self) -> bool {
        matches!(self.motion, Motion::Idle)
    }

    pub fn grid_pos(&self) -> (i32, i32) {
        (self.grid_x, self.grid_y)
    }

    pub fn forward_delta(&self) -> (i32, i32) {
        (self.facing.dx(), self.facing.dy())
    }

    pub fn backward_delta(&self) -> (i32, i32) {
        let reverse = self.facing.turn_left().turn_left();
        (reverse.dx(), reverse.dy())
    }

    pub fn start_turn(&mut self, left: bool) {
        if !self.is_idle() {
            return;
        }
        let old_angle = self.facing.angle();
        self.facing = if left {
            self.facing.turn_left()
        } else {
            self.facing.turn_right()
        };
        self.motion = Motion::Turning {
            from_angle: old_angle,
            to_angle: self.facing.angle(),
            progress: 0.0,
        };
    }

    /// Begin an eased slide into the target cell (already approved by
    /// `World::resolve_move`, possibly on another floor — the position
    /// and facing are continuous either way).
    pub fn start_move(&mut self, nx: i32, ny: i32) {
        if !self.is_idle() {
            return;
        }
        let from_x = self.camera.x;
        let from_y = self.camera.y;
        self.grid_x = nx;
        self.grid_y = ny;
        let (mut to_x, mut to_y) = (nx as f64 + 0.5, ny as f64 + 0.5);
        if let Some((mw, mh)) = self.wrap_dims {
            // Seam crossing (Issue #44): (nx, ny) is the canonical cell
            // on the opposite edge; animate toward the adjacent copy's
            // centre — the nearest representative — so the step moves
            // one cell, not the whole map width. `advance` folds the
            // position back once the step completes.
            let (mw, mh) = (mw as f64, mh as f64);
            if to_x - from_x < -mw / 2.0 {
                to_x += mw;
            } else if to_x - from_x > mw / 2.0 {
                to_x -= mw;
            }
            if to_y - from_y < -mh / 2.0 {
                to_y += mh;
            } else if to_y - from_y > mh / 2.0 {
                to_y -= mh;
            }
        }
        self.motion = Motion::Moving {
            from_x,
            from_y,
            to_x,
            to_y,
            progress: 0.0,
        };
    }

    /// Advance any in-progress animation and settle the eye height on the
    /// floor surface under the camera.
    pub fn advance(&mut self, dt: f64, heights: &NobiscuitHeightMap) {
        match &mut self.motion {
            Motion::Moving {
                from_x,
                from_y,
                to_x,
                to_y,
                progress,
            } => {
                *progress += MOVE_SPEED * dt;
                if *progress >= 1.0 {
                    self.camera.x = *to_x;
                    self.camera.y = *to_y;
                    self.motion = Motion::Idle;
                } else {
                    let t = ease_in_out(*progress);
                    self.camera.x = *from_x + (*to_x - *from_x) * t;
                    self.camera.y = *from_y + (*to_y - *from_y) * t;
                }
            }
            Motion::Turning {
                from_angle,
                to_angle,
                progress,
            } => {
                *progress += TURN_SPEED * dt;
                if *progress >= 1.0 {
                    self.camera.angle = *to_angle;
                    self.motion = Motion::Idle;
                } else {
                    let t = ease_in_out(*progress);
                    self.camera.angle = lerp_angle(*from_angle, *to_angle, t);
                }
            }
            Motion::Idle => {}
        }
        // Canonicalise the position on a torus floor (Issue #44): once
        // no grid step is in flight, fold the camera back into
        // [0, w) × [0, h) and resync the grid position. A step in
        // flight may legitimately sit in the adjacent copy (at most one
        // cell past the edge) and reaches its target exactly at
        // completion, so this never snaps the camera mid-step; running
        // every frame covers modern free movement too.
        if !matches!(self.motion, Motion::Moving { .. }) {
            if let Some((mw, mh)) = self.wrap_dims {
                self.camera.x = self.camera.x.rem_euclid(mw as f64);
                self.camera.y = self.camera.y.rem_euclid(mh as f64);
                self.grid_x = self.camera.x.floor() as i32;
                self.grid_y = self.camera.y.floor() as i32;
            }
        }
        self.camera.z = heights.floor_height_at(self.camera.x, self.camera.y) + 0.5;
    }

    /// Rotate the camera by a continuous angle (modern mode, Issue #12).
    pub fn free_turn(&mut self, left: bool, dt: f64) {
        let delta = FREE_TURN_SPEED * dt;
        let delta = if left { -delta } else { delta };
        self.camera.angle = (self.camera.angle + delta).rem_euclid(std::f64::consts::TAU);
    }

    /// Continuous displacement for one frame of forward/backward input
    /// (modern mode, Issue #12).
    pub fn free_displacement(&self, backward: bool, dt: f64) -> (f64, f64) {
        let sign = if backward { -1.0 } else { 1.0 };
        let step = FREE_MOVE_SPEED * dt * sign;
        (
            self.camera.angle.cos() * step,
            self.camera.angle.sin() * step,
        )
    }

    /// Whether the player's collision circle fits at `(x, y)` on `map`
    /// (modern mode). Used by `World::free_move_axis` to vet a staircase
    /// crossing destination before committing to the floor switch.
    pub fn can_stand_at(&self, x: f64, y: f64, map: &dyn TileMap) -> bool {
        !collides_with_wall(x, y, COLLISION_RADIUS, map)
    }

    /// Attempt a free move along a single axis against `map` (modern
    /// mode): each axis is attempted independently, so combining the two
    /// axes slides along walls. When the full step is blocked, bisected
    /// fractions are tried, so the player creeps up to the wall instead
    /// of stopping a whole frame-step short; if even the smallest
    /// fraction is blocked the position is unchanged and false is
    /// returned. Returns true when the position changed.
    /// Floor switching is NOT decided here — when a wall blocks the move,
    /// `World::free_move_axis` retries through `resolve_move`, so a
    /// staircase exit is honoured exactly like a classic grid step
    /// (Issue #30).
    ///
    /// Steps must stay below one tile: only the destination circle is
    /// collision-checked, so a step of a tile or more could tunnel
    /// through a 1-tile wall. Callers cap `dt` accordingly (the game
    /// loop caps it at 0.1 s, i.e. a 0.35-tile step at full speed).
    pub fn free_move_axis(&mut self, dx: f64, dy: f64, map: &dyn TileMap) -> bool {
        debug_assert!(
            dx == 0.0 || dy == 0.0,
            "free_move_axis moves along one axis"
        );
        debug_assert!(
            dx.abs() < 1.0 && dy.abs() < 1.0,
            "free moves are sub-tile steps; a larger step could tunnel through a wall"
        );
        let mut scale = 1.0;
        loop {
            if self.try_free_axis(dx * scale, dy * scale, map) {
                return true;
            }
            if scale <= 0.0625 {
                return false;
            }
            scale /= 2.0;
        }
    }

    /// One all-or-nothing single-axis move attempt against `map`.
    fn try_free_axis(&mut self, dx: f64, dy: f64, map: &dyn TileMap) -> bool {
        if dx != 0.0 {
            let next_x = self.camera.x + dx;
            if collides_with_wall(next_x, self.camera.y, COLLISION_RADIUS, map) {
                return false;
            }
            self.camera.x = next_x;
            self.grid_x = self.camera.x.floor() as i32;
            true
        } else if dy != 0.0 {
            let next_y = self.camera.y + dy;
            if collides_with_wall(self.camera.x, next_y, COLLISION_RADIUS, map) {
                return false;
            }
            self.camera.y = next_y;
            self.grid_y = self.camera.y.floor() as i32;
            true
        } else {
            false
        }
    }
}

/// Smooth ease-in-out curve (cubic)
fn ease_in_out(t: f64) -> f64 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Linearly interpolate between two angles, taking the shortest arc.
fn lerp_angle(from: f64, to: f64, t: f64) -> f64 {
    let mut diff = to - from;
    // Normalize to [-π, π]
    while diff > std::f64::consts::PI {
        diff -= std::f64::consts::TAU;
    }
    while diff < -std::f64::consts::PI {
        diff += std::f64::consts::TAU;
    }
    from + diff * t
}

/// Circle-vs-tile collision check against solid map cells (modern mode).
fn collides_with_wall(x: f64, y: f64, radius: f64, map: &dyn TileMap) -> bool {
    let min_x = (x - radius).floor() as i32;
    let max_x = (x + radius).floor() as i32;
    let min_y = (y - radius).floor() as i32;
    let max_y = (y + radius).floor() as i32;
    let r_sq = radius * radius;
    for ty in min_y..=max_y {
        for tx in min_x..=max_x {
            if !map.is_solid(tx, ty) {
                continue;
            }
            let closest_x = x.clamp(tx as f64, (tx + 1) as f64);
            let closest_y = y.clamp(ty as f64, (ty + 1) as f64);
            let dx = x - closest_x;
            let dy = y - closest_y;
            if dx * dx + dy * dy < r_sq {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nobiscuit_map::NobiscuitMap;
    use crate::tiles::{TILE_DOOR_FUSUMA, TILE_EMPTY};

    fn open_room(w: usize, h: usize) -> NobiscuitMap {
        let mut map = NobiscuitMap::new(w, h);
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                map.set(x, y, TILE_EMPTY);
            }
        }
        map
    }

    #[test]
    fn defaults_to_classic_mode() {
        let player = Player::new(1.5, 1.5);
        assert_eq!(player.mode(), PlayerMode::Classic);
    }

    #[test]
    fn modern_mode_rotates_and_moves_continuously() {
        let map = open_room(7, 7);
        let mut player = Player::new(3.5, 3.5);
        player.set_mode(PlayerMode::Modern);

        player.free_turn(false, 0.1);
        assert!(
            player.camera.angle > 0.0 && player.camera.angle < std::f64::consts::FRAC_PI_4,
            "expected small continuous rotation, got {}",
            player.camera.angle
        );

        let start_x = player.camera.x;
        let start_y = player.camera.y;
        let (dx, dy) = player.free_displacement(false, 0.1);
        player.free_move_axis(dx, 0.0, &map);
        player.free_move_axis(0.0, dy, &map);
        let moved =
            ((player.camera.x - start_x).powi(2) + (player.camera.y - start_y).powi(2)).sqrt();
        assert!((moved - FREE_MOVE_SPEED * 0.1).abs() < 1e-6);
    }

    #[test]
    fn modern_mode_slides_along_wall_without_clipping() {
        // Wall at x = 4 (open_room(5, 6) has empty x in 1..=3); player faces diagonally toward (+x, +y).
        let map = open_room(5, 6);
        let mut player = Player::new(3.5, 2.5);
        player.set_mode(PlayerMode::Modern);
        player.camera.x = 4.0 - COLLISION_RADIUS - 0.01;
        player.camera.y = 2.5;
        player.camera.angle = std::f64::consts::FRAC_PI_4;

        let (dx, dy) = player.free_displacement(false, 0.1);
        player.free_move_axis(dx, 0.0, &map);
        player.free_move_axis(0.0, dy, &map);

        assert!(
            player.camera.x <= 4.0 - COLLISION_RADIUS,
            "player clipped into wall: x={}",
            player.camera.x
        );
        assert!(
            player.camera.y > 2.5,
            "player should slide along the wall on y axis: y={}",
            player.camera.y
        );
    }

    #[test]
    fn modern_mode_creeps_up_to_a_wall_when_the_full_step_is_blocked() {
        // Pins the bisected-fraction creep: the full 0.35 step into the
        // wall at x = 4 collides, but the 1/2 fraction (0.175) fits, so
        // the player still advances instead of stopping a frame-step
        // short. All-or-nothing movement would leave x at 3.5.
        let map = open_room(5, 6);
        let mut player = Player::new(3.5, 2.5);
        player.set_mode(PlayerMode::Modern);

        let (dx, dy) = player.free_displacement(false, 0.1);
        player.free_move_axis(dx, 0.0, &map);
        player.free_move_axis(0.0, dy, &map);

        assert!(
            player.camera.x > 3.5 && player.camera.x <= 4.0 - COLLISION_RADIUS,
            "player should creep toward the wall but not into it: x={}",
            player.camera.x
        );
    }

    #[test]
    fn modern_mode_is_blocked_by_a_closed_door() {
        // A closed door tile is solid until the game state opens it, in
        // both control modes.
        let mut map = open_room(7, 7);
        map.set(4, 3, TILE_DOOR_FUSUMA);
        let mut player = Player::new(3.5, 3.5);
        player.set_mode(PlayerMode::Modern);

        let (dx, dy) = player.free_displacement(false, 0.1);
        player.free_move_axis(dx, 0.0, &map);
        player.free_move_axis(0.0, dy, &map);

        assert!(
            player.camera.x <= 4.0 - COLLISION_RADIUS,
            "player clipped into closed door: x={}",
            player.camera.x
        );
    }

    #[test]
    fn switching_to_modern_mid_step_keeps_grid_on_the_camera_tile() {
        // Regression: `start_move` publishes the target cell as the grid
        // position immediately, while the camera is still sliding. If
        // the player toggles to Modern mid-slide, the grid must fall
        // back to the tile the camera is actually in — otherwise
        // `World::free_move_axis` would feed the unreached target cell
        // to `resolve_move` as the crossing source.
        let heights = NobiscuitHeightMap::new(Vec::new(), 0, 0);
        let mut player = Player::new(1.5, 1.5);
        player.start_move(2, 1);
        player.advance(0.05, &heights);
        assert!(
            player.camera.x < 2.0,
            "camera should still be in tile 1 mid-slide, got {}",
            player.camera.x
        );
        player.set_mode(PlayerMode::Modern);
        assert_eq!(player.grid_pos(), (1, 1));
    }

    #[test]
    fn switching_modern_to_classic_snaps_to_grid_and_cardinal_angle() {
        let mut player = Player::new(2.5, 2.5);
        player.set_mode(PlayerMode::Modern);
        player.camera.x = 3.2;
        player.camera.y = 2.8;
        player.camera.angle = std::f64::consts::FRAC_PI_2 + 0.1;

        player.set_mode(PlayerMode::Classic);

        assert_eq!(player.mode(), PlayerMode::Classic);
        assert_eq!(player.camera.x, 3.5);
        assert_eq!(player.camera.y, 2.5);
        assert_eq!(player.grid_x, 3);
        assert_eq!(player.grid_y, 2);
        assert_eq!(player.facing, Dir::South);
        assert!((player.camera.angle - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
    }
}
