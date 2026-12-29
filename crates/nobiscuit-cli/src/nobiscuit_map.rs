//! Nobiscuit map: dense grid with nobiscuit-aware `is_solid`.
//!
//! termray's bundled `GridMap` treats any non-EMPTY tile as solid, which is
//! the right default but not what nobiscuit needs: stairs are
//! walkable along with open interior windows; decorative windows, shoji and
//! closed doors are solid.

use termray::{TileMap, TileType};

use crate::tiles::{
    TILE_DOOR_FUSUMA, TILE_DOOR_GENKAN, TILE_DOOR_KITCHEN, TILE_DOOR_TOILET, TILE_EMPTY,
    TILE_STAIRS_DOWN, TILE_STAIRS_UP, TILE_WALL, TILE_WINDOW_PASS,
};

pub struct NobiscuitMap {
    width: usize,
    height: usize,
    tiles: Vec<TileType>,
}

impl NobiscuitMap {
    /// Create a new map filled with walls (matches the old engine default).
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            tiles: vec![TILE_WALL; width * height],
        }
    }

    pub fn set(&mut self, x: usize, y: usize, tile: TileType) {
        if x < self.width && y < self.height {
            self.tiles[y * self.width + x] = tile;
        }
    }
}

impl TileMap for NobiscuitMap {
    fn width(&self) -> usize {
        self.width
    }

    fn height(&self) -> usize {
        self.height
    }

    fn get(&self, x: i32, y: i32) -> Option<TileType> {
        if x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height {
            Some(self.tiles[y as usize * self.width + x as usize])
        } else {
            None
        }
    }

    fn is_solid(&self, x: i32, y: i32) -> bool {
        // Doors are kept as an explicit arm (instead of falling through to `_ => true`)
        // so the intent — "doors are solid while closed" — stays visible in the source.
        match self.get(x, y) {
            Some(TILE_EMPTY)
            | Some(TILE_STAIRS_UP)
            | Some(TILE_STAIRS_DOWN)
            | Some(TILE_WINDOW_PASS) => false,
            Some(TILE_DOOR_FUSUMA)
            | Some(TILE_DOOR_KITCHEN)
            | Some(TILE_DOOR_TOILET)
            | Some(TILE_DOOR_GENKAN) => true,
            _ => true,
        }
    }
}

/// A view of a generated floor whose edges wrap (Issue #44): tile
/// lookups are taken modulo the real map size, so collision checks see
/// the cell on the opposite edge. The reported size stays the real one.
pub struct WrapView<'a> {
    map: &'a NobiscuitMap,
}

impl<'a> WrapView<'a> {
    pub fn new(map: &'a NobiscuitMap) -> Self {
        Self { map }
    }

    fn wrapped(&self, x: i32, y: i32) -> (i32, i32) {
        (
            x.rem_euclid(self.map.width() as i32),
            y.rem_euclid(self.map.height() as i32),
        )
    }
}

impl TileMap for WrapView<'_> {
    fn width(&self) -> usize {
        self.map.width()
    }

    fn height(&self) -> usize {
        self.map.height()
    }

    fn get(&self, x: i32, y: i32) -> Option<TileType> {
        let (x, y) = self.wrapped(x, y);
        self.map.get(x, y)
    }

    fn is_solid(&self, x: i32, y: i32) -> bool {
        let (x, y) = self.wrapped(x, y);
        self.map.is_solid(x, y)
    }
}

/// The rendering view of a torus floor (Issue #44): the map repeated
/// `copies_x` × `copies_y` times, so a camera placed in the centre copy
/// sees the neighbouring copies across every seam within the render
/// distance. Tile lookups wrap modulo the real map size; the reported
/// size is the tiled size, which is what termray's raycaster needs to
/// keep marching instead of bailing out at the map edge.
pub struct TorusView<'a> {
    map: &'a NobiscuitMap,
    copies_x: usize,
    copies_y: usize,
}

impl<'a> TorusView<'a> {
    /// Copies per axis: enough that half the tiled span covers the
    /// renderer's maximum ray depth from the centre copy.
    pub fn new(map: &'a NobiscuitMap, max_depth: f64) -> Self {
        let copies = |dim: usize| {
            let need = (max_depth / dim as f64).ceil() as usize;
            2 * need + 1
        };
        Self {
            map,
            copies_x: copies(map.width()),
            copies_y: copies(map.height()),
        }
    }

    /// Offset of the centre copy, in cells: the render camera is
    /// shifted by this much so the player stands in the middle of the
    /// tiling, with a full copy of the floor on every side.
    pub fn origin(&self) -> (i32, i32) {
        (
            (self.copies_x / 2 * self.map.width()) as i32,
            (self.copies_y / 2 * self.map.height()) as i32,
        )
    }

    pub fn copies(&self) -> (usize, usize) {
        (self.copies_x, self.copies_y)
    }
}

impl TileMap for TorusView<'_> {
    fn width(&self) -> usize {
        self.map.width() * self.copies_x
    }

    fn height(&self) -> usize {
        self.map.height() * self.copies_y
    }

    fn get(&self, x: i32, y: i32) -> Option<TileType> {
        let (w, h) = (self.map.width() as i32, self.map.height() as i32);
        self.map.get(x.rem_euclid(w), y.rem_euclid(h))
    }

    fn is_solid(&self, x: i32, y: i32) -> bool {
        let (w, h) = (self.map.width() as i32, self.map.height() as i32);
        self.map.is_solid(x.rem_euclid(w), y.rem_euclid(h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tiles::{TILE_SHOJI, TILE_VOID, TILE_WINDOW};

    #[test]
    fn defaults_to_walls_and_walls_are_solid() {
        let m = NobiscuitMap::new(3, 3);
        assert_eq!(m.get(0, 0), Some(TILE_WALL));
        assert!(m.is_solid(0, 0));
    }

    #[test]
    fn walkable_tiles() {
        // (Adapted for Issue #55: the TILE_GOAL cell is gone with the
        // goal tile; the walkable set is EMPTY / stairs / window-pass.)
        let mut m = NobiscuitMap::new(4, 4);
        m.set(0, 0, TILE_EMPTY);
        m.set(1, 0, TILE_WINDOW_PASS);
        m.set(2, 0, TILE_STAIRS_UP);
        m.set(3, 0, TILE_STAIRS_DOWN);
        for x in 0..4 {
            assert!(!m.is_solid(x, 0), "tile at x={x} should be walkable");
        }
    }

    #[test]
    fn solid_tiles() {
        let mut m = NobiscuitMap::new(7, 1);
        m.set(0, 0, TILE_WALL);
        m.set(1, 0, TILE_VOID);
        m.set(2, 0, TILE_WINDOW);
        m.set(3, 0, TILE_SHOJI);
        m.set(4, 0, TILE_DOOR_FUSUMA);
        m.set(5, 0, TILE_DOOR_KITCHEN);
        m.set(6, 0, TILE_DOOR_GENKAN);
        for x in 0..7 {
            assert!(m.is_solid(x, 0), "tile at x={x} should be solid");
        }
    }

    #[test]
    fn out_of_bounds_is_none_and_solid() {
        let m = NobiscuitMap::new(2, 2);
        assert_eq!(m.get(-1, 0), None);
        assert_eq!(m.get(5, 5), None);
        assert!(m.is_solid(-1, 0));
        assert!(m.is_solid(5, 5));
    }

    #[test]
    fn wrap_view_looks_across_the_seam() {
        let mut m = NobiscuitMap::new(4, 3);
        m.set(0, 1, TILE_EMPTY);
        m.set(3, 1, TILE_DOOR_FUSUMA);
        let v = WrapView::new(&m);
        // West of x=0 is x=3 (a closed door: solid); east of x=3 is x=0.
        assert_eq!(v.get(-1, 1), Some(TILE_DOOR_FUSUMA));
        assert!(v.is_solid(-1, 1));
        assert_eq!(v.get(4, 1), Some(TILE_EMPTY));
        assert!(!v.is_solid(4, 1));
        // North of y=0 is y=2.
        assert_eq!(v.get(1, -1), m.get(1, 2));
        assert_eq!((v.width(), v.height()), (4, 3));
    }

    #[test]
    fn torus_view_tiles_the_map_for_the_raycaster() {
        let mut m = NobiscuitMap::new(25, 19);
        m.set(2, 3, TILE_EMPTY);
        let v = TorusView::new(&m, 20.0);
        // 25x19 with depth 20: one extra copy per side is not enough
        // vertically (19 < 20), so 5 copies; horizontally 3.
        assert_eq!(v.copies(), (3, 5));
        assert_eq!((v.width(), v.height()), (75, 95));
        assert_eq!(v.origin(), (25, 38));
        // The centre copy's (2,3) is the real (2,3); so is every copy's.
        let (ox, oy) = v.origin();
        assert_eq!(v.get(ox + 2, oy + 3), Some(TILE_EMPTY));
        assert_eq!(v.get(2, 3), Some(TILE_EMPTY));
        assert_eq!(v.get(ox + 2 - 25, oy + 3 + 19), Some(TILE_EMPTY));
        // Large maps need only 3 copies per axis.
        let big = NobiscuitMap::new(121, 91);
        let v = TorusView::new(&big, 20.0);
        assert_eq!(v.copies(), (3, 3));
    }
}
