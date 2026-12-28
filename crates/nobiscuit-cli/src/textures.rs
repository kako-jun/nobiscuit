//! Nobiscuit-specific wall / floor / sprite texturing.
//!
//! Plugs into termray via the [`WallTexturer`], [`FloorTexturer`] and
//! [`SpriteArt`] traits.

use std::rc::Rc;

use termray::{Color, FloorTexturer, HitSide, SpriteArt, SpriteDef, TileType, WallTexturer};

use crate::game::{
    SPRITE_BISCUIT, SPRITE_DESK, SPRITE_FRIDGE, SPRITE_GOAL, SPRITE_TANSU, SPRITE_TV,
};
use crate::tiles::{
    FloorKind, TILE_DOOR_FUSUMA, TILE_DOOR_GENKAN, TILE_DOOR_KITCHEN, TILE_DOOR_TOILET, TILE_SHOJI,
    TILE_WINDOW,
};

/// Texture provider. Carries the current floor's per-cell floor materials
/// (Issue #38): termray's `FloorTexturer` only receives world coordinates,
/// so the role-derived materials are handed over alongside the map.
#[derive(Default)]
pub struct NobiscuitTextures {
    floor_kinds: Option<Rc<Vec<FloorKind>>>,
    floor_width: usize,
    /// Floor height when the floor wraps (Issue #44); 0 keeps the
    /// clamped lookup of the non-wrapping goal floor.
    floor_height: usize,
}

impl NobiscuitTextures {
    pub fn with_floor_kinds(kinds: Rc<Vec<FloorKind>>, width: usize, height: usize) -> Self {
        Self {
            floor_kinds: Some(kinds),
            floor_width: width,
            floor_height: height,
        }
    }

    fn floor_kind_at(&self, world_x: f64, world_y: f64) -> FloorKind {
        let (Some(kinds), true) = (&self.floor_kinds, self.floor_width > 0) else {
            return FloorKind::Tatami;
        };
        let x = world_x.floor() as i32;
        let y = world_y.floor() as i32;
        if self.floor_height > 0 {
            // Torus floor (Issue #44): the renderer samples copies of
            // the floor shifted by whole map sizes, so the material
            // lookup wraps — the pattern functions keep the raw
            // coordinates, which keeps the pattern itself continuous.
            let x = x.rem_euclid(self.floor_width as i32) as usize;
            let y = y.rem_euclid(self.floor_height as i32) as usize;
            return kinds
                .get(y * self.floor_width + x)
                .copied()
                .unwrap_or(FloorKind::Tatami);
        }
        if x < 0 || y < 0 || (x as usize) >= self.floor_width {
            return FloorKind::Tatami;
        }
        kinds
            .get(y as usize * self.floor_width + x as usize)
            .copied()
            .unwrap_or(FloorKind::Tatami)
    }
}

// ---------------- Wall texturing ----------------

fn wall_texture(wall_x: f64, wall_y: f64, side: HitSide, brightness: f64, tile_hash: u32) -> Color {
    // Anime-2005 palette approximations (Issue #38): cream walls
    // (#F2EAD8); the wooden members (nageshi rail, baseboard, pillar
    // lines) are drawn in the actual dark-wood colour #6B4A2F below.
    let (base_r, base_g, base_b) = match side {
        HitSide::Vertical => (242.0, 234.0, 216.0),
        HitSide::Horizontal => (233.0, 223.0, 201.0),
    };
    // Per-tile variation is kept faint: a strong per-cell rhythm was what
    // made flat walls read as a row of pillars.
    let hue_shift = ((tile_hash % 10) as f64 - 5.0) * 0.3;

    // Wooden members — the nageshi rail core, the baseboard and the
    // every-third-tile pillar line — are drawn in the actual dark-wood
    // colour (#6B4A2F), not as darkened cream, so they read as wood.
    let grain_freq = 6.0 + (tile_hash % 3) as f64;
    let grain = 0.97 + 0.03 * (wall_x * grain_freq * std::f64::consts::PI).sin();
    let on_pillar_line = !(0.04..=0.96).contains(&wall_x) && tile_hash % 3 == 0;
    if on_pillar_line || (wall_y - 0.35).abs() < 0.02 || wall_y > 0.92 {
        let (wr, wg, wb) = match side {
            HitSide::Vertical => (107.0, 74.0, 47.0),
            HitSide::Horizontal => (94.0, 64.0, 40.0),
        };
        let r = (wr * brightness * grain).clamp(0.0, 255.0) as u8;
        let g = (wg * brightness * grain).clamp(0.0, 255.0) as u8;
        let b = (wb * brightness * grain).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
    // A real pillar line only on every third tile; ordinary tile edges
    // are nearly invisible so walls read as continuous surfaces.
    let groove = if !(0.04..=0.96).contains(&wall_x) {
        0.93
    } else if !(0.08..=0.92).contains(&wall_x) {
        0.97
    } else {
        1.0
    };
    let nageshi = if (wall_y - 0.35).abs() < 0.035 {
        0.8
    } else {
        1.0
    };
    let baseboard = if wall_y > 0.88 { 0.8 } else { 1.0 };
    let plank = if (wall_y * 3.0).fract() < 0.02 && wall_y > 0.05 && wall_y < 0.85 {
        0.92
    } else {
        1.0
    };

    let detail = groove * nageshi * baseboard * grain * plank;
    let r = ((base_r + hue_shift) * brightness * detail).clamp(0.0, 255.0) as u8;
    let g = ((base_g + hue_shift * 0.5) * brightness * detail).clamp(0.0, 255.0) as u8;
    let b = ((base_b - hue_shift * 0.3) * brightness * detail).clamp(0.0, 255.0) as u8;
    Color::rgb(r, g, b)
}

fn window_texture(
    wall_x: f64,
    wall_y: f64,
    side: HitSide,
    brightness: f64,
    tile_hash: u32,
) -> Color {
    if !(0.15..=0.85).contains(&wall_y) {
        return wall_texture(wall_x, wall_y, side, brightness, tile_hash);
    }
    let wy = (wall_y - 0.15) / 0.70;
    let frame_thickness = 0.12;
    let mullion_half = 0.02;

    let in_frame = wall_x < frame_thickness
        || wall_x > 1.0 - frame_thickness
        || wy < frame_thickness
        || wy > 1.0 - frame_thickness;
    let on_mullion = (wall_x - 0.5).abs() < mullion_half || (wy - 0.5).abs() < mullion_half;

    if in_frame || on_mullion {
        let base = match side {
            HitSide::Vertical => (107.0, 74.0, 47.0),
            HitSide::Horizontal => (94.0, 64.0, 40.0),
        };
        let r = (base.0 * brightness).clamp(0.0, 255.0) as u8;
        let g = (base.1 * brightness).clamp(0.0, 255.0) as u8;
        let b = (base.2 * brightness).clamp(0.0, 255.0) as u8;
        Color::rgb(r, g, b)
    } else {
        let hue_shift = ((tile_hash % 20) as f64 - 10.0) * 0.2;
        let (base_r, base_g, base_b) = (140.0, 180.0, 220.0);
        let cx = if wall_x < 0.5 {
            (wall_x - frame_thickness) / (0.5 - frame_thickness - mullion_half)
        } else {
            (1.0 - frame_thickness - wall_x) / (0.5 - frame_thickness - mullion_half)
        };
        let cy = if wy < 0.5 {
            (wy - frame_thickness) / (0.5 - frame_thickness - mullion_half)
        } else {
            (1.0 - frame_thickness - wy) / (0.5 - frame_thickness - mullion_half)
        };
        let center_glow = 1.0 + (cx.clamp(0.0, 1.0) * cy.clamp(0.0, 1.0)) * 0.15;
        let r = ((base_r + hue_shift) * brightness * center_glow).clamp(0.0, 255.0) as u8;
        let g = ((base_g + hue_shift * 0.3) * brightness * center_glow).clamp(0.0, 255.0) as u8;
        let b = ((base_b - hue_shift * 0.2) * brightness * center_glow).clamp(0.0, 255.0) as u8;
        Color::rgb(r, g, b)
    }
}

fn shoji_texture(
    wall_x: f64,
    wall_y: f64,
    side: HitSide,
    brightness: f64,
    tile_hash: u32,
) -> Color {
    if !(0.20..=0.70).contains(&wall_y) {
        return wall_texture(wall_x, wall_y, side, brightness, tile_hash);
    }
    let side_factor = match side {
        HitSide::Vertical => 1.0,
        HitSide::Horizontal => 0.88,
    };
    let sy = (wall_y - 0.20) / 0.50;
    let san_half = 0.015;
    let on_vertical_san = (wall_x - 0.25).abs() < san_half
        || (wall_x - 0.50).abs() < san_half
        || (wall_x - 0.75).abs() < san_half;
    let on_horizontal_san = (sy - 0.20).abs() < san_half * 1.5
        || (sy - 0.40).abs() < san_half * 1.5
        || (sy - 0.60).abs() < san_half * 1.5
        || (sy - 0.80).abs() < san_half * 1.5;
    let on_frame = !(0.04..=0.96).contains(&wall_x) || !(0.04..=0.96).contains(&sy);

    if on_frame || on_vertical_san || on_horizontal_san {
        let hue = ((tile_hash % 10) as f64 - 5.0) * 0.5;
        let (br, bg, bb) = (90.0 + hue, 60.0 + hue * 0.3, 35.0);
        let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
        Color::rgb(r, g, b)
    } else {
        let (base_r, base_g, base_b) = (240.0, 235.0, 220.0);
        let warmth = ((tile_hash % 15) as f64 - 7.0) * 0.4;
        let glow = 0.95 + 0.05 * ((wall_x * 3.0 + sy * 2.0) * std::f64::consts::PI).sin();
        let r = ((base_r + warmth) * brightness * side_factor * glow).clamp(0.0, 255.0) as u8;
        let g = ((base_g + warmth * 0.5) * brightness * side_factor * glow).clamp(0.0, 255.0) as u8;
        let b = ((base_b - warmth * 0.3) * brightness * side_factor * glow).clamp(0.0, 255.0) as u8;
        Color::rgb(r, g, b)
    }
}

fn fusuma_texture(
    wall_x: f64,
    wall_y: f64,
    side: HitSide,
    brightness: f64,
    _tile_hash: u32,
) -> Color {
    let side_factor = match side {
        HitSide::Vertical => 1.0,
        HitSide::Horizontal => 0.85,
    };
    if !(0.06..=0.94).contains(&wall_x) {
        let (br, bg, bb) = (100.0, 70.0, 40.0);
        let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
    if (0.47..=0.53).contains(&wall_x) && (0.45..=0.55).contains(&wall_y) {
        let (br, bg, bb) = (180.0, 150.0, 50.0);
        let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
    let (br, bg, bb) = (230.0, 220.0, 200.0);
    let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
    let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
    let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
    Color::rgb(r, g, b)
}

fn kitchen_door_texture(
    wall_x: f64,
    wall_y: f64,
    side: HitSide,
    brightness: f64,
    tile_hash: u32,
) -> Color {
    let side_factor = match side {
        HitSide::Vertical => 1.0,
        HitSide::Horizontal => 0.85,
    };
    if !(0.05..=0.95).contains(&wall_y) {
        let (br, bg, bb) = (110.0, 80.0, 50.0);
        let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
    if (0.78..=0.85).contains(&wall_x) && (0.43..=0.50).contains(&wall_y) {
        let (br, bg, bb) = (180.0, 180.0, 170.0);
        let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
    let (base_r, base_g, base_b) = (160.0, 120.0, 80.0);
    let grain_freq = 6.0 + (tile_hash % 3) as f64;
    let grain = 0.97 + 0.03 * (wall_x * grain_freq * std::f64::consts::PI).sin();
    let r = (base_r * brightness * side_factor * grain).clamp(0.0, 255.0) as u8;
    let g = (base_g * brightness * side_factor * grain).clamp(0.0, 255.0) as u8;
    let b = (base_b * brightness * side_factor * grain).clamp(0.0, 255.0) as u8;
    Color::rgb(r, g, b)
}

fn toilet_door_texture(
    wall_x: f64,
    wall_y: f64,
    side: HitSide,
    brightness: f64,
    tile_hash: u32,
) -> Color {
    let side_factor = match side {
        HitSide::Vertical => 1.0,
        HitSide::Horizontal => 0.85,
    };
    if !(0.05..=0.95).contains(&wall_y) {
        let (br, bg, bb) = (90.0, 65.0, 35.0);
        let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
    if (0.35..=0.65).contains(&wall_x) && (0.15..=0.30).contains(&wall_y) {
        let (br, bg, bb) = (200.0, 210.0, 220.0);
        let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
    let (base_r, base_g, base_b) = (140.0, 110.0, 70.0);
    let grain_freq = 6.0 + (tile_hash % 3) as f64;
    let grain = 0.97 + 0.03 * (wall_x * grain_freq * std::f64::consts::PI).sin();
    let r = (base_r * brightness * side_factor * grain).clamp(0.0, 255.0) as u8;
    let g = (base_g * brightness * side_factor * grain).clamp(0.0, 255.0) as u8;
    let b = (base_b * brightness * side_factor * grain).clamp(0.0, 255.0) as u8;
    Color::rgb(r, g, b)
}

fn genkan_door_texture(
    wall_x: f64,
    wall_y: f64,
    side: HitSide,
    brightness: f64,
    _tile_hash: u32,
) -> Color {
    let side_factor = match side {
        HitSide::Vertical => 1.0,
        HitSide::Horizontal => 0.85,
    };
    if !(0.07..=0.93).contains(&wall_y) {
        let (br, bg, bb) = (60.0, 40.0, 20.0);
        let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
    let groove = if (wall_x - 0.33).abs() < 0.015 || (wall_x - 0.66).abs() < 0.015 {
        0.6
    } else {
        1.0
    };
    let (base_r, base_g, base_b) = (100.0, 70.0, 40.0);
    let r = (base_r * brightness * side_factor * groove).clamp(0.0, 255.0) as u8;
    let g = (base_g * brightness * side_factor * groove).clamp(0.0, 255.0) as u8;
    let b = (base_b * brightness * side_factor * groove).clamp(0.0, 255.0) as u8;
    Color::rgb(r, g, b)
}

impl WallTexturer for NobiscuitTextures {
    fn sample_wall(
        &self,
        tile: TileType,
        wall_x: f64,
        wall_y: f64,
        side: HitSide,
        brightness: f64,
        tile_hash: u32,
    ) -> Color {
        match tile {
            TILE_WINDOW => window_texture(wall_x, wall_y, side, brightness, tile_hash),
            TILE_SHOJI => shoji_texture(wall_x, wall_y, side, brightness, tile_hash),
            TILE_DOOR_FUSUMA => fusuma_texture(wall_x, wall_y, side, brightness, tile_hash),
            TILE_DOOR_KITCHEN => kitchen_door_texture(wall_x, wall_y, side, brightness, tile_hash),
            TILE_DOOR_TOILET => toilet_door_texture(wall_x, wall_y, side, brightness, tile_hash),
            TILE_DOOR_GENKAN => genkan_door_texture(wall_x, wall_y, side, brightness, tile_hash),
            _ => wall_texture(wall_x, wall_y, side, brightness, tile_hash),
        }
    }
}

// ---------------- Floor / ceiling texturing ----------------

fn cell_hash(wx: f64, wy: f64) -> u32 {
    let tile_ix = wx.floor() as u32;
    let tile_iy = wy.floor() as u32;
    tile_ix.wrapping_mul(2654435761) ^ tile_iy.wrapping_mul(2246822519)
}

/// Per-material floor colouring (Issue #38). Bases are anime-2005 palette
/// approximations: tatami #C6BE7E, corridor/kitchen boards #9A6B42, wet
/// areas pale tile, genkan stone #9B968C.
fn floor_kind_color(kind: FloorKind, wx: f64, wy: f64, brightness: f64) -> Color {
    let base = match kind {
        FloorKind::Tatami => Color::rgb(198, 190, 126),
        FloorKind::Wood => Color::rgb(154, 107, 66),
        FloorKind::Water => Color::rgb(176, 196, 200),
        FloorKind::Stone => Color::rgb(155, 150, 140),
    };
    let tx = wx.fract().abs();
    let ty = wy.fract().abs();
    let on_grid = tx < 0.045 || tx > 0.955 || ty < 0.045 || ty > 0.955;
    let hash = cell_hash(wx, wy);
    let variation = 0.95 + 0.05 * ((hash % 100) as f64 / 100.0);
    let factor = match kind {
        // Tatami edging is dark (deep green-brown): strong cell borders.
        FloorKind::Tatami => {
            if on_grid {
                0.45
            } else {
                variation
            }
        }
        FloorKind::Wood => {
            let plank_line = (ty * 6.0).fract() < 0.08;
            if plank_line {
                variation * 0.75
            } else if on_grid {
                variation * 0.88
            } else {
                variation
            }
        }
        FloorKind::Water => {
            let checker = if (wx.floor() + wy.floor()) as i32 % 2 == 0 {
                0.96
            } else {
                1.0
            };
            if on_grid {
                checker * 0.7
            } else {
                checker * variation
            }
        }
        FloorKind::Stone => {
            let rough = 0.88 + 0.12 * ((hash % 100) as f64 / 100.0);
            if on_grid { rough * 0.8 } else { rough }
        }
    };
    base.darken(brightness * factor)
}

fn ceiling_tile_color(wx: f64, wy: f64, base: Color, brightness: f64) -> Color {
    // Panels span 4 cells; the seams are thin dark-wood trim lines
    // (#6B4A2F blended into the off-white), not a grid of separate tiles.
    let tx = (wx * 0.25).fract().abs();
    let ty = (wy * 0.25).fract().abs();
    let on_grid = !(0.03..=0.97).contains(&tx) || !(0.03..=0.97).contains(&ty);
    if on_grid {
        let mix = |c: u8, wood: f64| ((c as f64 * 0.55 + wood * 0.45) * brightness) as u8;
        Color::rgb(mix(base.r, 107.0), mix(base.g, 74.0), mix(base.b, 47.0))
    } else {
        base.darken(brightness)
    }
}

/// Warm off-white indoor ceiling (#EFE9DC). The previous sky blue
/// (135, 206, 235) read as open sky and was a major reason the interior
/// did not read as a house (Issue #38).
const CEILING_BASE: Color = Color {
    r: 239,
    g: 233,
    b: 220,
};

impl FloorTexturer for NobiscuitTextures {
    fn sample_floor(&self, world_x: f64, world_y: f64, brightness: f64) -> Color {
        let kind = self.floor_kind_at(world_x, world_y);
        floor_kind_color(kind, world_x, world_y, brightness)
    }

    fn sample_ceiling(&self, world_x: f64, world_y: f64, brightness: f64) -> Color {
        ceiling_tile_color(world_x, world_y, CEILING_BASE, brightness)
    }
}

// ---------------- Sprite art ----------------

static BISCUIT_DEF: SpriteDef = SpriteDef {
    pattern: &[
        "..####..", ".######.", "########", "##.##.##", "########", ".######.", "..####..",
    ],
    height_scale: 0.25,
    float_offset_scale: 0.0,
};

static GOAL_DEF: SpriteDef = SpriteDef {
    pattern: &[
        "..####..", ".######.", "###++###", "###+.###", "########", ".######.", "..####..",
    ],
    height_scale: 0.25,
    float_offset_scale: 1.0 / 3.0,
};

static DESK_DEF: SpriteDef = SpriteDef {
    pattern: &[
        "..####..", ".######.", "########", "#......#", "#.####.#", "#.#..#.#", "#.#..#.#",
    ],
    height_scale: 0.45,
    float_offset_scale: 0.0,
};

static TANSU_DEF: SpriteDef = SpriteDef {
    pattern: &[
        "########", "#.####.#", "########", "#.####.#", "########", "#.####.#", "########",
    ],
    height_scale: 0.8,
    float_offset_scale: 0.0,
};

static TV_DEF: SpriteDef = SpriteDef {
    pattern: &[
        "########", "#++++++#", "#++++++#", "########", "...##...", "..####..", "........",
    ],
    height_scale: 0.5,
    float_offset_scale: 0.0,
};

static FRIDGE_DEF: SpriteDef = SpriteDef {
    pattern: &[
        "########", "##....##", "########", "##....##", "##....##", "##....##", "########",
    ],
    height_scale: 0.85,
    float_offset_scale: 0.0,
};

static FALLBACK_DEF: SpriteDef = SpriteDef {
    pattern: &["..##..", ".####.", "######", ".####.", "..##.."],
    height_scale: 0.25,
    float_offset_scale: 0.0,
};

impl SpriteArt for NobiscuitTextures {
    fn art(&self, sprite_type: u8) -> Option<&SpriteDef> {
        Some(match sprite_type {
            SPRITE_BISCUIT => &BISCUIT_DEF,
            SPRITE_GOAL => &GOAL_DEF,
            SPRITE_DESK => &DESK_DEF,
            SPRITE_TANSU => &TANSU_DEF,
            SPRITE_TV => &TV_DEF,
            SPRITE_FRIDGE => &FRIDGE_DEF,
            _ => &FALLBACK_DEF,
        })
    }

    fn color(&self, sprite_type: u8) -> Color {
        match sprite_type {
            SPRITE_BISCUIT => Color::rgb(220, 180, 80),
            SPRITE_GOAL => Color::rgb(50, 220, 50),
            SPRITE_DESK => Color::rgb(140, 100, 60),
            SPRITE_TANSU => Color::rgb(110, 75, 45),
            SPRITE_TV => Color::rgb(60, 60, 70),
            SPRITE_FRIDGE => Color::rgb(225, 228, 230),
            _ => Color::rgb(255, 255, 255),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use termray::{FloorTexturer, HitSide, WallTexturer};

    #[test]
    fn ceiling_is_warm_indoor_off_white() {
        let tex = NobiscuitTextures::default();
        // (2.5, 2.5) is away from the 4-cell panel seams.
        assert_eq!(tex.sample_ceiling(2.5, 2.5, 1.0), Color::rgb(239, 233, 220));
    }

    #[test]
    fn wall_base_is_cream_not_brown() {
        let tex = NobiscuitTextures::default();
        let c = tex.sample_wall(1, 0.5, 0.5, HitSide::Vertical, 1.0, 1);
        assert!(c.r > 200 && c.g > 190 && c.b > 170, "wall too dark: {c:?}");
    }

    #[test]
    fn wall_members_are_dark_wood() {
        // The nageshi rail (wall_y = 0.35) is drawn in #6B4A2F itself.
        let c = wall_texture(0.5, 0.35, HitSide::Vertical, 1.0, 1);
        assert!(
            (100..=114).contains(&c.r) && (68..=80).contains(&c.g) && (42..=52).contains(&c.b),
            "nageshi not dark wood: {c:?}"
        );
    }

    #[test]
    fn floor_materials_differ_by_kind() {
        let kinds = Rc::new(vec![
            FloorKind::Tatami,
            FloorKind::Wood,
            FloorKind::Water,
            FloorKind::Stone,
        ]);
        let tex = NobiscuitTextures::with_floor_kinds(kinds, 4, 0);
        let tatami = tex.sample_floor(0.5, 0.5, 1.0);
        let wood = tex.sample_floor(1.5, 0.5, 1.0);
        let water = tex.sample_floor(2.5, 0.5, 1.0);
        let stone = tex.sample_floor(3.5, 0.5, 1.0);
        let all = [tatami, wood, water, stone];
        for i in 0..all.len() {
            for j in i + 1..all.len() {
                assert_ne!(all[i], all[j], "floor kinds {i} and {j} look identical");
            }
        }
        // Tatami is the straw colour, water tiles are pale blue-grey.
        assert!(tatami.r > tatami.b && water.b >= water.r);
    }
}
