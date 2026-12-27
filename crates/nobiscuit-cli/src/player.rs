use termray::{Camera, TileMap};

use crate::input::GameInput;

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

    fn nearest(angle: f64) -> Dir {
        let norm = angle.rem_euclid(std::f64::consts::TAU);
        let quadrant = ((norm + std::f64::consts::FRAC_PI_4) / std::f64::consts::FRAC_PI_2) as u32 % 4;
        match quadrant {
            0 => Dir::East,
            1 => Dir::South,
            2 => Dir::West,
            _ => Dir::North,
        }
    }
}

/// Control mode for player movement and turning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayerMode {
    /// Grid-based movement with 90-degree turns (Wizardry style).
    #[default]
    Classic,
    /// Free continuous movement with smooth rotation and wall sliding (DOOM / Exit 8 style).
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

pub struct Player {
    pub camera: Camera,
    /// Grid position (tile coordinates)
    grid_x: i32,
    grid_y: i32,
    facing: Dir,
    motion: Motion,
    mode: PlayerMode,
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
        if mode == PlayerMode::Classic {
            // Snap continuous camera coordinates back to tile center and cardinal angle.
            self.grid_x = self.camera.x.floor() as i32;
            self.grid_y = self.camera.y.floor() as i32;
            self.camera.x = self.grid_x as f64 + 0.5;
            self.camera.y = self.grid_y as f64 + 0.5;
            self.facing = Dir::nearest(self.camera.angle);
            self.camera.angle = self.facing.angle();
        }
    }

    /// Teleport player to a new position (used for floor transitions)
    pub fn teleport(&mut self, x: f64, y: f64) {
        self.grid_x = x as i32;
        self.grid_y = y as i32;
        self.camera.x = x;
        self.camera.y = y;
        self.motion = Motion::Idle;
    }

    pub fn update(&mut self, input: Option<&GameInput>, map: &dyn TileMap, dt: f64) {
        match self.mode {
            PlayerMode::Classic => self.update_classic(input, map, dt),
            PlayerMode::Modern => self.update_modern(input, map, dt),
        }
    }

    fn update_classic(&mut self, input: Option<&GameInput>, map: &dyn TileMap, dt: f64) {
        // Advance any in-progress animation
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

        // Accept new input only when idle
        if !matches!(self.motion, Motion::Idle) {
            return;
        }

        let Some(input) = input else { return };

        match input {
            GameInput::TurnLeft => {
                let old_angle = self.facing.angle();
                self.facing = self.facing.turn_left();
                self.motion = Motion::Turning {
                    from_angle: old_angle,
                    to_angle: self.facing.angle(),
                    progress: 0.0,
                };
            }
            GameInput::TurnRight => {
                let old_angle = self.facing.angle();
                self.facing = self.facing.turn_right();
                self.motion = Motion::Turning {
                    from_angle: old_angle,
                    to_angle: self.facing.angle(),
                    progress: 0.0,
                };
            }
            GameInput::MoveForward => {
                self.try_grid_move(self.facing, map);
            }
            GameInput::MoveBackward => {
                // Move in reverse direction (no turning)
                let reverse = self.facing.turn_left().turn_left();
                self.try_grid_move(reverse, map);
            }
            _ => {}
        }
    }

    fn update_modern(&mut self, input: Option<&GameInput>, map: &dyn TileMap, dt: f64) {
        let Some(input) = input else { return };
        match input {
            GameInput::TurnLeft => {
                self.camera.angle =
                    (self.camera.angle - FREE_TURN_SPEED * dt).rem_euclid(std::f64::consts::TAU);
            }
            GameInput::TurnRight => {
                self.camera.angle =
                    (self.camera.angle + FREE_TURN_SPEED * dt).rem_euclid(std::f64::consts::TAU);
            }
            GameInput::MoveForward | GameInput::MoveBackward => {
                let sign = if matches!(input, GameInput::MoveForward) {
                    1.0
                } else {
                    -1.0
                };
                let step = FREE_MOVE_SPEED * dt * sign;
                let move_x = self.camera.angle.cos() * step;
                let move_y = self.camera.angle.sin() * step;

                let next_x = self.camera.x + move_x;
                if !collides_with_wall(next_x, self.camera.y, COLLISION_RADIUS, map) {
                    self.camera.x = next_x;
                }
                let next_y = self.camera.y + move_y;
                if !collides_with_wall(self.camera.x, next_y, COLLISION_RADIUS, map) {
                    self.camera.y = next_y;
                }
                self.grid_x = self.camera.x.floor() as i32;
                self.grid_y = self.camera.y.floor() as i32;
            }
            _ => {}
        }
    }

    fn try_grid_move(&mut self, dir: Dir, map: &dyn TileMap) {
        let nx = self.grid_x + dir.dx();
        let ny = self.grid_y + dir.dy();

        if !map.is_solid(nx, ny) {
            let from_x = self.camera.x;
            let from_y = self.camera.y;
            self.grid_x = nx;
            self.grid_y = ny;
            self.motion = Motion::Moving {
                from_x,
                from_y,
                to_x: nx as f64 + 0.5,
                to_y: ny as f64 + 0.5,
                progress: 0.0,
            };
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

/// Circle-vs-tile collision check against solid map cells.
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
    use crate::tiles::TILE_EMPTY;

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

        player.update(Some(&GameInput::TurnRight), &map, 0.1);
        assert!(
            player.camera.angle > 0.0 && player.camera.angle < std::f64::consts::FRAC_PI_4,
            "expected small continuous rotation, got {}",
            player.camera.angle
        );

        let start_x = player.camera.x;
        let start_y = player.camera.y;
        player.update(Some(&GameInput::MoveForward), &map, 0.1);
        let moved = ((player.camera.x - start_x).powi(2) + (player.camera.y - start_y).powi(2))
            .sqrt();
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

        player.update(Some(&GameInput::MoveForward), &map, 0.1);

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
