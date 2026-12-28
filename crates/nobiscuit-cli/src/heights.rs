//! Per-floor surface heights (Issue #30): the termray `HeightMap` that
//! turns staircase footprints into real, walkable slopes.
//!
//! Every cell is flat (floor 0, ceiling 1) except staircase cells. Inside
//! a shaft, the floor rises linearly from the foot landing to the top
//! landing along the run direction — corners are shared between adjacent
//! cells, so the bilinear sampling in termray makes the slope continuous.
//! The ceiling rises by the same amount, keeping one unit of headroom.
//!
//! The lower floor of a boundary sees the staircase at base 0 (foot) → 1
//! (top). The upper floor sees the same physical staircase at base −1
//! (foot) → 0 (top): standing on the upper floor's top landing is the
//! same place as standing on the lower floor's top landing, one floor up.

use termray::{CornerHeights, HeightMap};

use crate::maze::{ShaftOnFloor, StairEnd};

#[derive(Clone, Default)]
pub struct NobiscuitHeightMap {
    shafts: Vec<ShaftOnFloor>,
    /// Floor dimensions for torus wrapping (Issue #44): the renderer
    /// queries copies of the floor shifted by whole map widths, so cell
    /// and corner coordinates are taken modulo the real size. Shafts
    /// never touch the seam, so wrapping only ever lands on flat cells.
    width: i32,
    height: i32,
}

impl NobiscuitHeightMap {
    pub fn new(shafts: Vec<ShaftOnFloor>, width: usize, height: usize) -> Self {
        Self {
            shafts,
            width: width as i32,
            height: height as i32,
        }
    }

    fn wrap_cell(&self, x: i32, y: i32) -> (i32, i32) {
        if self.width > 0 && self.height > 0 {
            (x.rem_euclid(self.width), y.rem_euclid(self.height))
        } else {
            (x, y)
        }
    }

    /// Sampled floor height at a continuous position on this floor.
    pub fn floor_height_at(&self, x: f64, y: f64) -> f64 {
        let cx = x.floor() as i32;
        let cy = y.floor() as i32;
        self.cell_heights(cx, cy)
            .sample_floor(x - cx as f64, y - cy as f64)
    }
}

impl NobiscuitHeightMap {
    /// Height of one world corner. Corners are shared between cells, so
    /// this is a pure function of the corner position: inside a shaft's
    /// corner range the height follows the staircase rise; everywhere
    /// else it is the flat floor level 0. Because the wall cells ringing
    /// the shaft share corners with it, their shaft-side faces follow the
    /// slope (no gap under a sunken wall, no see-over at the top) while
    /// their room-side faces stay flat.
    fn corner_height(&self, cx: i32, cy: i32) -> f64 {
        let (cx, cy) = self.wrap_cell(cx, cy);
        for sof in &self.shafts {
            let s = &sof.shaft;
            let top_cy = s.y as i32 + 2;
            if cy < s.y as i32 || cy > top_cy {
                continue;
            }
            if cx < s.x as i32 || cx > s.max_x() as i32 + 1 {
                continue;
            }
            let base = match sof.end {
                StairEnd::Lower => 0.0,
                StairEnd::Upper => -1.0,
            };
            // Rise at a world corner: 0 across the foot landing, linear
            // across the step columns, 1 across the top landing.
            let sv = if s.dir >= 0 {
                cx - s.x as i32
            } else {
                (s.max_x() + 1) as i32 - cx
            };
            return base + ((sv as f64 - 1.0) / s.len as f64).clamp(0.0, 1.0);
        }
        0.0
    }
}

impl HeightMap for NobiscuitHeightMap {
    fn cell_heights(&self, x: i32, y: i32) -> CornerHeights {
        let (x, y) = self.wrap_cell(x, y);
        let nw = self.corner_height(x, y);
        let ne = self.corner_height(x + 1, y);
        let sw = self.corner_height(x, y + 1);
        let se = self.corner_height(x + 1, y + 1);
        CornerHeights {
            floor: [nw, ne, sw, se],
            ceil: [nw + 1.0, ne + 1.0, sw + 1.0, se + 1.0],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maze::{Shaft, ShaftOnFloor, StairEnd};

    fn shaft(dir: i32) -> Shaft {
        Shaft {
            x: 5,
            y: 4,
            len: 4,
            dir,
        }
    }

    #[test]
    fn lower_end_rises_foot_to_top() {
        let hm = NobiscuitHeightMap::new(
            vec![ShaftOnFloor {
                shaft: shaft(1),
                end: StairEnd::Lower,
                boundary: 0,
            }],
            20,
            20,
        );
        // Foot landing (x=5) flat 0, top landing (x=10) flat 1.
        assert_eq!(hm.floor_height_at(5.5, 4.5), 0.0);
        assert_eq!(hm.floor_height_at(10.5, 4.5), 1.0);
        // Middle step cell spans 0.5..0.75; its center samples 0.625.
        assert!((hm.floor_height_at(8.5, 4.5) - 0.625).abs() < 1e-9);
        // Outside the shaft everything is flat.
        assert_eq!(hm.floor_height_at(2.5, 2.5), 0.0);
        // Ceiling keeps exactly one unit of headroom mid-slope.
        let ch = hm.cell_heights(8, 4);
        for i in 0..4 {
            assert!((ch.ceil[i] - ch.floor[i] - 1.0).abs() < 1e-9);
        }
    }

    #[test]
    fn upper_end_is_the_same_staircase_one_floor_up() {
        let hm = NobiscuitHeightMap::new(
            vec![ShaftOnFloor {
                shaft: shaft(1),
                end: StairEnd::Upper,
                boundary: 0,
            }],
            20,
            20,
        );
        assert_eq!(hm.floor_height_at(5.5, 4.5), -1.0);
        assert_eq!(hm.floor_height_at(10.5, 4.5), 0.0);
    }

    #[test]
    fn ring_walls_follow_the_slope_on_the_shaft_side_only() {
        let hm = NobiscuitHeightMap::new(
            vec![ShaftOnFloor {
                shaft: shaft(1),
                end: StairEnd::Lower,
                boundary: 0,
            }],
            20,
            20,
        );
        // North wall row cell above a middle step (x=8, y=3): its south
        // corners (shared with the shaft) sit on the slope, its north
        // corners stay flat for the room behind it.
        let ch = hm.cell_heights(8, 3);
        assert_eq!(ch.floor, [0.0, 0.0, 0.5, 0.75]);
        // The same wall one row further north is fully flat.
        assert_eq!(hm.cell_heights(8, 2).floor, [0.0; 4]);
    }

    #[test]
    fn foot_wall_on_the_upper_floor_spans_the_sunken_face() {
        let hm = NobiscuitHeightMap::new(
            vec![ShaftOnFloor {
                shaft: shaft(1),
                end: StairEnd::Upper,
                boundary: 0,
            }],
            20,
            20,
        );
        // Foot wall column cell (x=4): east corners are the foot landing's
        // corners at -1, west corners flat 0 (never seen from the shaft).
        let ch = hm.cell_heights(4, 4);
        assert_eq!(ch.floor, [0.0, -1.0, 0.0, -1.0]);
        assert_eq!(ch.ceil, [1.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn two_shafts_on_one_floor_do_not_leak_into_each_other() {
        // A middle floor carries two staircases in disjoint bands; each
        // one's corner range must leave the other's cells flat, and the
        // flat floor between them must stay flat.
        let hm = NobiscuitHeightMap::new(
            vec![
                ShaftOnFloor {
                    shaft: Shaft {
                        x: 5,
                        y: 4,
                        len: 4,
                        dir: 1,
                    },
                    end: StairEnd::Upper,
                    boundary: 0,
                },
                ShaftOnFloor {
                    shaft: Shaft {
                        x: 8,
                        y: 12,
                        len: 4,
                        dir: -1,
                    },
                    end: StairEnd::Lower,
                    boundary: 1,
                },
            ],
            20,
            20,
        );
        // Between the two shafts: fully flat.
        assert_eq!(hm.cell_heights(7, 8).floor, [0.0; 4]);
        assert_eq!(hm.cell_heights(7, 8).ceil, [1.0; 4]);
        // Second shaft (dir=-1) foot is its eastmost column (x=13).
        assert_eq!(hm.floor_height_at(13.5, 12.5), 0.0);
        assert_eq!(hm.floor_height_at(8.5, 12.5), 1.0);
        // Headroom is exactly 1 everywhere on both shafts.
        for (x, y) in [(6, 4), (9, 5), (9, 12), (12, 13)] {
            let ch = hm.cell_heights(x, y);
            for i in 0..4 {
                assert!(
                    (ch.ceil[i] - ch.floor[i] - 1.0).abs() < 1e-9,
                    "cell ({x},{y})"
                );
            }
        }
    }

    #[test]
    fn mirrored_shaft_rises_toward_negative_x() {
        let hm = NobiscuitHeightMap::new(
            vec![ShaftOnFloor {
                shaft: shaft(-1),
                end: StairEnd::Lower,
                boundary: 0,
            }],
            20,
            20,
        );
        // Foot landing is the eastmost column now.
        assert_eq!(hm.floor_height_at(10.5, 4.5), 0.0);
        assert_eq!(hm.floor_height_at(5.5, 4.5), 1.0);
    }
}
