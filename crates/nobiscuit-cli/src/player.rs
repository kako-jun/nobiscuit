use termray::Camera;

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
        self.motion = Motion::Moving {
            from_x,
            from_y,
            to_x: nx as f64 + 0.5,
            to_y: ny as f64 + 0.5,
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
        self.camera.z = heights.floor_height_at(self.camera.x, self.camera.y) + 0.5;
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
