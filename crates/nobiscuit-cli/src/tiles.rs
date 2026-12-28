//! Nobiscuit-specific tile IDs layered on top of termray's reserved trio.
//!
//! termray reserves 0..=2 for EMPTY / WALL / VOID. Nobiscuit uses 3..=12 for
//! its Japanese-house props.

pub use termray::{TILE_EMPTY, TILE_VOID, TILE_WALL, TileType};

pub const TILE_GOAL: TileType = 3;
pub const TILE_WINDOW: TileType = 4;
pub const TILE_STAIRS_UP: TileType = 5;
pub const TILE_STAIRS_DOWN: TileType = 6;
pub const TILE_DOOR_FUSUMA: TileType = 7;
pub const TILE_DOOR_KITCHEN: TileType = 8;
pub const TILE_DOOR_TOILET: TileType = 9;
pub const TILE_DOOR_GENKAN: TileType = 10;
pub const TILE_SHOJI: TileType = 11;

/// Permanently open interior window; decoration windows remain solid.
pub const TILE_WINDOW_PASS: TileType = 12;

/// Floor material of a cell, derived from the role of the room it belongs
/// to (Issue #38). The floor renderer only receives world coordinates, so
/// the material travels alongside the map in `World` floors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloorKind {
    Tatami,
    Wood,
    Water,
    Stone,
}
