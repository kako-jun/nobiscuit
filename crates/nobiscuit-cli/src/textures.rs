//! Nobiscuit-specific wall / floor / sprite texturing.
//!
//! Plugs into termray via the [`WallTexturer`], [`FloorTexturer`] and
//! [`SpriteArt`] traits.

use std::rc::Rc;

use termray::{Color, FloorTexturer, HitSide, SpriteArt, SpriteDef, TileType, WallTexturer};

use crate::game::{
    SPRITE_BISCUIT, SPRITE_CLOSET, SPRITE_DESK, SPRITE_FRIDGE, SPRITE_GARAGARA, SPRITE_TANSU,
    SPRITE_TV,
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
    /// clamped lookup of a non-wrapping (synthetic) floor.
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
    // Sunakabe (sand-finished plaster) grain, Issue #10: the anime
    // washitsu walls are matte sand plaster, not flat paint. A fine
    // deterministic speckle at ~40 grains per tile reads as that sandy
    // tooth at this renderer's resolution without turning into noise.
    let sgx = (wall_x * 40.0) as u32;
    let sgy = (wall_y * 40.0) as u32;
    let speckle_hash = sgx
        .wrapping_mul(374761393)
        .wrapping_add(sgy.wrapping_mul(668265263))
        .wrapping_add(tile_hash.wrapping_mul(974634211));
    let speckle = 0.9875 + 0.025 * ((speckle_hash % 100) as f64 / 100.0);
    // Coarser patchiness so large wall areas are not perfectly uniform.
    let patch =
        0.995 + 0.01 * (((tile_hash / 7) % 5) as f64 - 2.0) * (wall_x * std::f64::consts::PI).sin();

    let detail = groove * nageshi * baseboard * grain * plank * speckle * patch;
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
        // Vertical gradient (Issue #10): pale sky at the top of the
        // pane, a hint of garden green at the bottom — the view out of
        // the Nobi house windows is rooftops and the empty lot.
        let grad = wy.clamp(0.0, 1.0);
        let gr = base_r + hue_shift - 26.0 * grad;
        let gg = base_g + hue_shift * 0.3 + 6.0 * grad;
        let gb = base_b - hue_shift * 0.2 - 52.0 * grad;
        let r = (gr * brightness * center_glow).clamp(0.0, 255.0) as u8;
        let g = (gg * brightness * center_glow).clamp(0.0, 255.0) as u8;
        let b = (gb * brightness * center_glow).clamp(0.0, 255.0) as u8;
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
    // Koshi-ita (Issue #10): real shoji — and the ones in the anime
    // interiors — end in a solid wooden board at the bottom instead of
    // paper all the way down.
    if sy > 0.82 {
        let (br, bg, bb) = match side {
            HitSide::Vertical => (168.0, 128.0, 84.0),
            HitSide::Horizontal => (148.0, 112.0, 72.0),
        };
        let seam = if (sy - 0.82).abs() < 0.02 { 0.7 } else { 1.0 };
        let r = (br * brightness * seam).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * seam).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * seam).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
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
    tile_hash: u32,
) -> Color {
    let side_factor = match side {
        HitSide::Vertical => 1.0,
        HitSide::Horizontal => 0.85,
    };
    // Dark-wood frame on all four edges (Issue #10): a real fusuma —
    // including the Nobita's-room closet pair — is paper stretched over
    // a wooden frame, with rails top and bottom, not bare side stiles.
    if !(0.06..=0.94).contains(&wall_x) || !(0.05..=0.95).contains(&wall_y) {
        let (br, bg, bb) = (100.0, 70.0, 40.0);
        let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
    // Hikite pull (Issue #10): a small dark-bronze recessed pull near
    // a stile at mid height — not a gold plaque floating in the
    // centre of the paper. Which side varies per tile with the tile
    // hash (sample_wall receives no coordinates, so true alternation
    // between neighbouring panels is not expressible here).
    let (pull_lo, pull_hi, inner_lo, inner_hi) = if tile_hash % 2 == 0 {
        (0.86, 0.94, 0.878, 0.922)
    } else {
        (0.06, 0.14, 0.078, 0.122)
    };
    let in_pull_x = (pull_lo..=pull_hi).contains(&wall_x);
    let in_pull_y = (0.455..=0.555).contains(&wall_y);
    if in_pull_x && in_pull_y {
        let inner = (inner_lo..=inner_hi).contains(&wall_x) && (0.475..=0.535).contains(&wall_y);
        let (br, bg, bb) = if inner {
            (122.0, 98.0, 58.0)
        } else {
            (58.0, 46.0, 30.0)
        };
        let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
    // Paper: warm off-white with a whisper of fibre noise.
    let fibre = 0.995
        + 0.01
            * ((((wall_x * 32.0) as u32)
                .wrapping_mul(374761393)
                .wrapping_add(((wall_y * 32.0) as u32).wrapping_mul(668265263))
                .wrapping_add(tile_hash % 97))
                % 100) as f64
            / 100.0;
    let (br, bg, bb) = (233.0, 224.0, 203.0);
    let r = (br * brightness * side_factor * fibre).clamp(0.0, 255.0) as u8;
    let g = (bg * brightness * side_factor * fibre).clamp(0.0, 255.0) as u8;
    let b = (bb * brightness * side_factor * fibre).clamp(0.0, 255.0) as u8;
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
    // Round knob near the opening edge (Issue #10).
    let kdx = wall_x - 0.865;
    let kdy = (wall_y - 0.50) * 0.6;
    let kdist = kdx * kdx + kdy * kdy;
    if kdist < 0.0016 {
        let (br, bg, bb) = (196.0, 196.0, 188.0);
        let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
    if kdist < 0.0032 {
        let (br, bg, bb) = (90.0, 88.0, 82.0);
        let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
    // Two recessed panels (Issue #10): a plain flat slab reads as a
    // brown rectangle; the moulded panels are what make it a door.
    let mut panel = 1.0;
    for (py0, py1) in [(0.13, 0.44), (0.57, 0.87)] {
        if (0.18..=0.82).contains(&wall_x) && (py0..=py1).contains(&wall_y) {
            let near_edge =
                wall_x < 0.215 || wall_x > 0.785 || wall_y < py0 + 0.035 || wall_y > py1 - 0.035;
            panel = if near_edge { 0.74 } else { 1.05 };
        }
    }
    let (base_r, base_g, base_b) = (165.0, 124.0, 82.0);
    let grain_freq = 6.0 + (tile_hash % 3) as f64;
    let grain = 0.96 + 0.04 * (wall_x * grain_freq * std::f64::consts::PI).sin();
    let r = (base_r * brightness * side_factor * grain * panel).clamp(0.0, 255.0) as u8;
    let g = (base_g * brightness * side_factor * grain * panel).clamp(0.0, 255.0) as u8;
    let b = (base_b * brightness * side_factor * grain * panel).clamp(0.0, 255.0) as u8;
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
    // Small frosted window near the top (Issue #10): wooden frame and
    // a centre mullion around pale frosted glass, the classic toilet /
    // washroom door light.
    if (0.33..=0.67).contains(&wall_x) && (0.14..=0.31).contains(&wall_y) {
        let on_frame = wall_x < 0.365
            || wall_x > 0.635
            || wall_y < 0.165
            || wall_y > 0.285
            || (wall_x - 0.5).abs() < 0.012;
        let (br, bg, bb) = if on_frame {
            (96.0, 72.0, 44.0)
        } else {
            (206.0, 216.0, 224.0)
        };
        let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
    // Small dark knob.
    let kdx = wall_x - 0.865;
    let kdy = (wall_y - 0.52) * 0.6;
    if kdx * kdx + kdy * kdy < 0.0016 {
        let (br, bg, bb) = (70.0, 62.0, 54.0);
        let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
    // One recessed panel below the window.
    let mut panel = 1.0;
    if (0.18..=0.82).contains(&wall_x) && (0.45..=0.87).contains(&wall_y) {
        let near_edge = wall_x < 0.215 || wall_x > 0.785 || wall_y < 0.485 || wall_y > 0.835;
        panel = if near_edge { 0.76 } else { 1.05 };
    }
    let (base_r, base_g, base_b) = (145.0, 112.0, 72.0);
    let grain_freq = 6.0 + (tile_hash % 3) as f64;
    let grain = 0.97 + 0.03 * (wall_x * grain_freq * std::f64::consts::PI).sin();
    let r = (base_r * brightness * side_factor * grain * panel).clamp(0.0, 255.0) as u8;
    let g = (base_g * brightness * side_factor * grain * panel).clamp(0.0, 255.0) as u8;
    let b = (base_b * brightness * side_factor * grain * panel).clamp(0.0, 255.0) as u8;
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
    // Vertical iron pull handle (Issue #10): the heavy entrance door
    // reads by its handle long before its grain does.
    if (0.795..=0.845).contains(&wall_x) && (0.34..=0.66).contains(&wall_y) {
        let (br, bg, bb) = (52.0, 48.0, 44.0);
        let r = (br * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let g = (bg * brightness * side_factor).clamp(0.0, 255.0) as u8;
        let b = (bb * brightness * side_factor).clamp(0.0, 255.0) as u8;
        return Color::rgb(r, g, b);
    }
    // Four vertical planks with real grooves between them.
    let groove = if (wall_x - 0.25).abs() < 0.014
        || (wall_x - 0.50).abs() < 0.014
        || (wall_x - 0.75).abs() < 0.014
    {
        0.55
    } else {
        1.0
    };
    let (base_r, base_g, base_b) = (100.0, 70.0, 40.0);
    // Adjacent planks differ slightly in tone, like real boards.
    let plank_tone = 0.93 + 0.07 * (((wall_x * 4.0) as u32 % 3) as f64) / 2.0;
    let r = (base_r * brightness * side_factor * groove * plank_tone).clamp(0.0, 255.0) as u8;
    let g = (base_g * brightness * side_factor * groove * plank_tone).clamp(0.0, 255.0) as u8;
    let b = (base_b * brightness * side_factor * groove * plank_tone).clamp(0.0, 255.0) as u8;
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
    // Cast through i64 so negative coordinates (the torus renderer
    // samples shifted copies, Issue #44) wrap instead of saturating
    // to 0 — positive coordinates hash exactly as before.
    let tile_ix = wx.floor() as i64 as u32;
    let tile_iy = wy.floor() as i64 as u32;
    tile_ix.wrapping_mul(2654435761) ^ tile_iy.wrapping_mul(2246822519)
}

/// Fine deterministic 2D grain hash in [0, 1) for plaster / mortar
/// speckle (Issue #10). Indices go through `floor` + i64 so negative
/// coordinates (torus shifted copies) wrap instead of collapsing to
/// the zero row/column.
fn fine_grain(x: f64, y: f64, scale: f64, seed: u32) -> f64 {
    let gx = (x * scale).floor() as i64 as u32;
    let gy = (y * scale).floor() as i64 as u32;
    let h = gx
        .wrapping_mul(374761393)
        .wrapping_add(gy.wrapping_mul(668265263))
        .wrapping_add(seed.wrapping_mul(974634211));
    ((h % 1000) as f64) / 1000.0
}

/// Per-material floor colouring (Issue #38; material detail refined
/// against the anime interiors in Issue #10). Bases are anime-2005
/// palette approximations: tatami #C6BE7E with dark-green heri cloth
/// #2F4A3A, corridor/kitchen boards #9A6B42, wet areas pale tile,
/// genkan sanwado stone #9B968C.
fn floor_kind_color(kind: FloorKind, wx: f64, wy: f64, brightness: f64) -> Color {
    let base = match kind {
        FloorKind::Tatami => Color::rgb(198, 190, 126),
        FloorKind::Wood => Color::rgb(154, 107, 66),
        FloorKind::Water => Color::rgb(176, 196, 200),
        FloorKind::Stone => Color::rgb(155, 150, 140),
        // The green carpet of Nobita's room (Issue #58): the anime
        // palette approximation #77A869 from the Issue #38 research.
        FloorKind::Carpet => Color::rgb(119, 168, 105),
    };
    let tx = wx.fract().abs();
    let ty = wy.fract().abs();
    let hash = cell_hash(wx, wy);
    let variation = 0.95 + 0.05 * ((hash % 100) as f64 / 100.0);
    match kind {
        FloorKind::Tatami => {
            // Heri edging (Issue #10): the cloth band runs along the
            // mat's two long edges only — a full four-sided dark grid
            // reads as tiles, not tatami. The short edges keep just a
            // seam line.
            if ty < 0.07 || ty > 0.93 {
                let heri = Color::rgb(47, 74, 58);
                return heri.darken(brightness * variation);
            }
            if tx < 0.03 || tx > 0.97 {
                return base.darken(brightness * variation * 0.78);
            }
            // Igusa weave: fine striations across the mat. The stripe
            // parity goes through floor/rem_euclid so it survives
            // negative coordinates on torus shifted copies.
            let weave = 0.965 + 0.035 * (((wy * 56.0).floor() as i64).rem_euclid(2) as f64);
            // A whisper of lengthwise fibre variation.
            let fibre = 0.98 + 0.02 * fine_grain(wx, wy, 9.0, 11);
            base.darken(brightness * variation * weave * fibre)
        }
        FloorKind::Wood => {
            // Corridor boards (Issue #10): four wide boards per cell
            // running along x, continuous across cell borders (no
            // per-cell grid), with long grain streaks and one staggered
            // cross joint per board.
            let plank = (ty * 4.0) as u32;
            let seam = (ty * 4.0).fract() < 0.07;
            let joint_seed = hash ^ plank.wrapping_mul(40503);
            let joint_x = ((joint_seed % 80) as f64) / 80.0;
            let on_joint = (tx - joint_x).abs() < 0.012;
            let grain = 0.95
                + 0.05
                    * (wx * 3.0 + (joint_seed % 17) as f64).sin()
                    * (0.5 + 0.5 * (wy * 44.0).sin());
            let plank_tone = 0.92 + 0.08 * (((hash >> 3) + plank) % 10) as f64 / 10.0;
            let mut factor = variation * grain * plank_tone;
            if seam {
                factor *= 0.68;
            }
            if on_joint {
                factor *= 0.72;
            }
            base.darken(brightness * factor)
        }
        FloorKind::Water => {
            // Wet-area tiles (Issue #10): two smaller tiles per cell
            // with grout lines, in two close pale tones.
            let sub_x = (tx * 2.0) as u32;
            let sub_y = (ty * 2.0) as u32;
            let grout = (tx * 2.0).fract() < 0.06 || (ty * 2.0).fract() < 0.06;
            let checker = if (sub_x + sub_y) % 2 == 0 { 0.94 } else { 1.0 };
            if grout {
                base.darken(brightness * 0.66)
            } else {
                base.darken(brightness * checker * variation)
            }
        }
        FloorKind::Carpet => {
            // Carpet pile (Issue #58): a flat green with fine fibre
            // grain — no weave bands and no edging, so it reads as a
            // rug laid over the room, not as another floor material.
            let fibre = 0.96 + 0.04 * fine_grain(wx, wy, 16.0, 31);
            let nap = 0.98 + 0.02 * (((wx * 40.0).floor() as i64).rem_euclid(2) as f64);
            base.darken(brightness * variation * fibre * nap)
        }
        FloorKind::Stone => {
            // Sanwado (Issue #10): big mortar slabs — joints every two
            // cells, not a per-cell grid — with fine speckle and the
            // occasional dark stone fleck.
            let on_joint = (wx * 0.5).fract().abs() < 0.03
                || (wx * 0.5).fract().abs() > 0.97
                || (wy * 0.5).fract().abs() < 0.03
                || (wy * 0.5).fract().abs() > 0.97;
            let speckle = 0.93 + 0.07 * fine_grain(wx, wy, 14.0, 29);
            let fleck = fine_grain(wx, wy, 5.0, 47);
            let mut factor = variation * speckle;
            if fleck > 0.93 {
                factor *= 0.78;
            }
            if on_joint {
                factor *= 0.74;
            }
            base.darken(brightness * factor)
        }
    }
}

fn ceiling_tile_color(_wx: f64, wy: f64, base: Color, brightness: f64) -> Color {
    // Washitsu board ceiling (Issue #10): pale boards half a cell wide
    // running along x, with thin seams between boards and a faint
    // per-board tone step — the board ceiling of the anime interiors,
    // kept in the warm off-white family. Cross battens were tried and
    // dropped: at this renderer's ceiling projection a batten straight
    // ahead smears into a grey stripe hanging over the view.
    // The seam darkening must stay faint: a seam straight ahead is
    // magnified by the ceiling projection into a wide band, so a
    // strong seam reads as a stain rather than a board joint.
    // rem_euclid/floor keep the pattern continuous for the negative
    // coordinates of torus shifted copies.
    let board = ((wy * 2.0).floor() as i64).rem_euclid(4);
    let seam_fract = (wy * 2.0).rem_euclid(1.0);
    let seam = seam_fract < 0.025 || seam_fract > 0.985;
    if seam {
        return base.darken(brightness * 0.95);
    }
    let tone = 0.97 + 0.03 * (board as f64) / 3.0;
    base.darken(brightness * tone)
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

/// The garagara lottery machine (Issue #55): a box-bodied machine
/// with the drum window on its front, sitting on the floor
/// of its secret room. Until Issue #59 this art was the old GOAL
/// marker's ball — the biscuit's exact silhouette at the biscuit's
/// height (0.25), differing only in colour — so the goal read as a
/// green biscuit in play. The box silhouette gives it a machine's
/// shape at a machine's height; the green stays, as the goal's
/// identity colour.
static GARAGARA_DEF: SpriteDef = SpriteDef {
    pattern: &[
        "##########",
        "##########",
        "###++++###",
        "##+####+##",
        "##+####+##",
        "###++++###",
        "##########",
        "##########",
    ],
    height_scale: 0.55,
    float_offset_scale: 0.0,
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

/// The closet (oshiire) of the Nobita furniture set (Issue #58): a
/// pair of fusuma fronts with a centre stile and a top rail — the
/// storage Doraemon sleeps in, drawn as one tall furniture piece.
static CLOSET_DEF: SpriteDef = SpriteDef {
    pattern: &[
        "########", "#..##..#", "#..##..#", "#..##..#", "########", "#..##..#", "########",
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
            SPRITE_GARAGARA => &GARAGARA_DEF,
            SPRITE_DESK => &DESK_DEF,
            SPRITE_TANSU => &TANSU_DEF,
            SPRITE_TV => &TV_DEF,
            SPRITE_FRIDGE => &FRIDGE_DEF,
            SPRITE_CLOSET => &CLOSET_DEF,
            _ => &FALLBACK_DEF,
        })
    }

    fn color(&self, sprite_type: u8) -> Color {
        match sprite_type {
            SPRITE_BISCUIT => Color::rgb(220, 180, 80),
            SPRITE_GARAGARA => Color::rgb(50, 220, 50),
            SPRITE_DESK => Color::rgb(140, 100, 60),
            SPRITE_TANSU => Color::rgb(110, 75, 45),
            SPRITE_TV => Color::rgb(60, 60, 70),
            SPRITE_FRIDGE => Color::rgb(225, 228, 230),
            // Fusuma paper cream for the closet fronts (Issue #58).
            SPRITE_CLOSET => Color::rgb(228, 219, 196),
            _ => Color::rgb(255, 255, 255),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use termray::{FloorTexturer, HitSide, WallTexturer};

    /// Issue #59: the garagara must not read as a biscuit. Until
    /// the fix it shared the biscuit's silhouette at the biscuit's
    /// height and differed only in colour; now its pattern (a box
    /// body with a drum window) and height are its own, and its
    /// identity colour stays the established green.
    #[test]
    fn garagara_art_is_not_a_biscuit() {
        assert_ne!(GARAGARA_DEF.pattern, BISCUIT_DEF.pattern);
        assert!(
            GARAGARA_DEF.height_scale > BISCUIT_DEF.height_scale,
            "garagara height {} should exceed the biscuit's {}",
            GARAGARA_DEF.height_scale,
            BISCUIT_DEF.height_scale
        );
        // Pin the machine's actual dimensions and height so a
        // future art pass cannot silently shrink it back toward
        // the biscuit.
        assert_eq!(GARAGARA_DEF.height_scale, 0.55);
        assert_eq!(GARAGARA_DEF.pattern.len(), 8);
        assert!(GARAGARA_DEF.pattern.iter().all(|row| row.len() == 10));
        // The '+' drum-window ring is part of the machine read:
        // pin its frame rows, not just any stray '+'.
        assert_eq!(GARAGARA_DEF.pattern[2], "###++++###");
        assert_eq!(GARAGARA_DEF.pattern[5], "###++++###");
        assert!(GARAGARA_DEF.pattern[3].contains("+####+"));
        assert!(GARAGARA_DEF.pattern[4].contains("+####+"));
        // Both stand on the floor (no floating).
        assert_eq!(GARAGARA_DEF.float_offset_scale, 0.0);
        assert_eq!(BISCUIT_DEF.float_offset_scale, 0.0);
        // The goal's identity colour is unchanged.
        let tex = NobiscuitTextures::default();
        assert_eq!(tex.color(SPRITE_GARAGARA), Color::rgb(50, 220, 50));
    }

    #[test]
    fn ceiling_is_warm_indoor_off_white() {
        let tex = NobiscuitTextures::default();
        // (2.5, 2.25) is mid-board: away from the board seams (which
        // sit at half-cell boundaries since Issue #10). The ceiling
        // stays in the warm off-white family —
        // r >= g >= b, bright, never sky blue.
        let c = tex.sample_ceiling(2.5, 2.25, 1.0);
        assert!(
            c.r >= 225 && c.r >= c.g && c.g >= c.b && c.r - c.b >= 10,
            "ceiling not warm off-white: {c:?}"
        );
        // A board seam is darker than the board face.
        let seam = tex.sample_ceiling(2.5, 2.5, 1.0);
        assert!(seam.r < c.r, "board seam not darker: {seam:?} vs {c:?}");
    }

    #[test]
    fn tatami_heri_only_on_long_edges() {
        let kinds = Rc::new(vec![FloorKind::Tatami]);
        let tex = NobiscuitTextures::with_floor_kinds(kinds, 1, 0);
        // Centre of the mat: straw colour.
        let centre = tex.sample_floor(0.5, 0.5, 1.0);
        assert!(
            centre.r > centre.b && centre.r > 150,
            "not straw: {centre:?}"
        );
        // Long edge (y near 0): the dark-green heri cloth.
        let heri = tex.sample_floor(0.5, 0.03, 1.0);
        assert!(
            heri.g > heri.r && heri.r < 80,
            "heri not dark green: {heri:?}"
        );
        // Short edge: only a seam, still straw-family, not heri green.
        let short = tex.sample_floor(0.01, 0.5, 1.0);
        assert!(short.r > short.g, "short edge should stay straw: {short:?}");
    }

    #[test]
    fn fusuma_pull_is_dark_bronze_near_the_stile() {
        let tex = NobiscuitTextures::default();
        // Even tile hash: pull on the right side.
        let pull = tex.sample_wall(TILE_DOOR_FUSUMA, 0.90, 0.505, HitSide::Vertical, 1.0, 2);
        assert!(
            pull.r < 140 && pull.r > pull.b,
            "pull not dark bronze: {pull:?}"
        );
        let paper = tex.sample_wall(TILE_DOOR_FUSUMA, 0.5, 0.5, HitSide::Vertical, 1.0, 2);
        assert!(paper.r > 200, "fusuma paper too dark: {paper:?}");
    }

    #[test]
    fn patterns_survive_negative_coordinates() {
        // Torus floors are sampled as shifted copies (Issue #44), so
        // pattern functions receive negative coordinates; the pattern
        // must stay continuous there, not collapse to a constant.
        let tex = NobiscuitTextures::default();
        // Ceiling: a seam point and a mid-board point exist at
        // negative wy too, with the seam darker.
        let seam = tex.sample_ceiling(-1.5, -2.5, 1.0);
        let mid = tex.sample_ceiling(-1.5, -2.25, 1.0);
        assert!(seam.r < mid.r, "negative ceiling seam: {seam:?} vs {mid:?}");
        // Tatami weave stripes still alternate at negative wy.
        let kinds = Rc::new(vec![FloorKind::Tatami; 4]);
        let tex = NobiscuitTextures::with_floor_kinds(kinds, 2, 2);
        let a = tex.sample_floor(-0.5, -0.51, 1.0);
        let b = tex.sample_floor(-0.5, -0.49, 1.0);
        assert_ne!(a, b, "weave vanished at negative wy: {a:?} vs {b:?}");
        // Stone speckle varies with x at negative coordinates.
        let kinds = Rc::new(vec![FloorKind::Stone; 64]);
        let tex = NobiscuitTextures::with_floor_kinds(kinds, 8, 8);
        let samples: Vec<Color> = (0..8)
            .map(|i| tex.sample_floor(-3.0 + i as f64 * 0.37, 0.5, 1.0))
            .collect();
        let distinct = samples.iter().filter(|c| **c != samples[0]).count();
        assert!(distinct >= 3, "stone speckle collapsed: {samples:?}");
    }

    #[test]
    fn shoji_has_koshi_ita_board_at_the_bottom() {
        let tex = NobiscuitTextures::default();
        // sy = (0.66 - 0.20) / 0.50 = 0.92: the wooden board.
        let board = tex.sample_wall(TILE_SHOJI, 0.38, 0.66, HitSide::Vertical, 1.0, 1);
        assert!(
            board.r > board.b + 40 && board.r < 190,
            "koshi board not light wood: {board:?}"
        );
        // sy = 0.3 at x=0.38 clears every lattice bar: washi paper.
        let paper = tex.sample_wall(TILE_SHOJI, 0.38, 0.35, HitSide::Vertical, 1.0, 1);
        assert!(paper.r > 200, "shoji paper too dark: {paper:?}");
    }

    #[test]
    fn window_glass_grades_sky_to_garden() {
        let tex = NobiscuitTextures::default();
        let top = tex.sample_wall(TILE_WINDOW, 0.3, 0.25, HitSide::Vertical, 1.0, 5);
        let bottom = tex.sample_wall(TILE_WINDOW, 0.3, 0.72, HitSide::Vertical, 1.0, 5);
        assert!(
            top.b > bottom.b + 15,
            "no sky-to-garden gradient: {top:?} vs {bottom:?}"
        );
    }

    #[test]
    fn corridor_floor_has_four_boards_per_cell() {
        let kinds = Rc::new(vec![FloorKind::Wood; 4]);
        let tex = NobiscuitTextures::with_floor_kinds(kinds, 2, 0);
        // Walk ty across one cell and count the dark seam bands.
        let mut bands = 0;
        let mut in_band = false;
        for i in 0..200 {
            let ty = i as f64 / 200.0;
            let c = tex.sample_floor(0.5, ty, 1.0);
            let dark = (c.r as u32) < 120;
            if dark && !in_band {
                bands += 1;
            }
            in_band = dark;
        }
        assert_eq!(bands, 4, "expected 4 board seams per cell, got {bands}");
    }

    #[test]
    fn stone_joints_are_two_cell_slabs() {
        let kinds = Rc::new(vec![FloorKind::Stone; 64]);
        let tex = NobiscuitTextures::with_floor_kinds(kinds, 8, 0);
        let mean = |x0: f64, x1: f64| {
            let n = 24;
            (0..n)
                .map(|i| {
                    let x = x0 + (x1 - x0) * i as f64 / (n - 1) as f64;
                    tex.sample_floor(x, 0.5, 1.0).r as u32
                })
                .sum::<u32>() as f64
                / n as f64
        };
        // Around the x=2 joint the mean drops; mid-slab (1.2..1.8,
        // which a per-cell joint layout would also cut at x=1..2
        // boundaries... the x=1 line is NOT a joint in the 2-cell
        // layout) it does not.
        let joint = mean(1.93, 2.07);
        let mid = mean(1.25, 1.75);
        assert!(
            joint < mid - 4.0,
            "no 2-cell slab joint at x=2: joint {joint:.1} vs mid {mid:.1}"
        );
    }

    #[test]
    fn water_floor_grout_is_darker_than_tile() {
        let kinds = Rc::new(vec![FloorKind::Water; 4]);
        let tex = NobiscuitTextures::with_floor_kinds(kinds, 2, 0);
        let grout = tex.sample_floor(0.02, 0.25, 1.0);
        let tile = tex.sample_floor(0.25, 0.25, 1.0);
        assert!(
            (grout.r as u32) < (tile.r as u32) * 85 / 100,
            "grout not darker: {grout:?} vs {tile:?}"
        );
    }

    #[test]
    fn genkan_door_has_iron_pull_and_plank_grooves() {
        let tex = NobiscuitTextures::default();
        let pull = tex.sample_wall(TILE_DOOR_GENKAN, 0.82, 0.50, HitSide::Vertical, 1.0, 1);
        assert!(pull.r < 70 && pull.g < 70, "pull not dark iron: {pull:?}");
        let groove = tex.sample_wall(TILE_DOOR_GENKAN, 0.25, 0.50, HitSide::Vertical, 1.0, 1);
        let face = tex.sample_wall(TILE_DOOR_GENKAN, 0.35, 0.50, HitSide::Vertical, 1.0, 1);
        assert!(
            (groove.r as u32) < (face.r as u32) * 75 / 100,
            "groove not darker than plank face: {groove:?} vs {face:?}"
        );
    }

    #[test]
    fn toilet_door_window_is_frosted_pale() {
        let tex = NobiscuitTextures::default();
        let glass = tex.sample_wall(TILE_DOOR_TOILET, 0.44, 0.225, HitSide::Vertical, 1.0, 1);
        assert!(glass.b > 180, "toilet window not pale frosted: {glass:?}");
        let wood = tex.sample_wall(TILE_DOOR_TOILET, 0.5, 0.6, HitSide::Vertical, 1.0, 1);
        assert!(
            glass.b > wood.b + 60,
            "window should stand out from the door wood: {glass:?} vs {wood:?}"
        );
    }

    #[test]
    fn fusuma_pull_side_varies_with_tile_hash() {
        let tex = NobiscuitTextures::default();
        // Odd hash: pull on the left side.
        let pull = tex.sample_wall(TILE_DOOR_FUSUMA, 0.10, 0.505, HitSide::Vertical, 1.0, 3);
        assert!(pull.r < 140, "odd-hash pull missing on the left: {pull:?}");
        // ... and the right side is plain paper for that hash.
        let paper = tex.sample_wall(TILE_DOOR_FUSUMA, 0.90, 0.505, HitSide::Vertical, 1.0, 3);
        assert!(
            paper.r > 200,
            "odd-hash right side should be paper: {paper:?}"
        );
    }

    #[test]
    fn wall_speckle_varies_at_fine_scale() {
        let tex = NobiscuitTextures::default();
        // At fixed wall_x every other wall factor (grain, patch,
        // members) is constant, so stepping wall_y across speckle
        // rows (scale 40 per tile) isolates the speckle: neighbouring
        // rows must differ somewhere along a short run.
        let mut differs = false;
        let mut prev = tex.sample_wall(1, 0.5, 0.45, HitSide::Vertical, 1.0, 1);
        for i in 1..7 {
            let y = 0.45 + i as f64 * 0.026;
            let c = tex.sample_wall(1, 0.5, y, HitSide::Vertical, 1.0, 1);
            if (c.r as i32 - prev.r as i32).abs() >= 2 {
                differs = true;
            }
            prev = c;
        }
        assert!(differs, "wall reads perfectly flat — speckle missing");
    }

    #[test]
    fn kitchen_door_panels_are_moulded() {
        let tex = NobiscuitTextures::default();
        let edge = tex.sample_wall(TILE_DOOR_KITCHEN, 0.5, 0.145, HitSide::Vertical, 1.0, 1);
        let centre = tex.sample_wall(TILE_DOOR_KITCHEN, 0.5, 0.28, HitSide::Vertical, 1.0, 1);
        assert!(
            centre.r > edge.r + 20,
            "panel centre should read lighter than its moulding edge: {centre:?} vs {edge:?}"
        );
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
