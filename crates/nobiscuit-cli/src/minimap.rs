use termray::{Color, Framebuffer, TileMap, TileType};

use crate::tiles::{
    TILE_DOOR_FUSUMA, TILE_DOOR_GENKAN, TILE_DOOR_KITCHEN, TILE_DOOR_TOILET, TILE_SHOJI,
    TILE_STAIRS_DOWN, TILE_STAIRS_UP, TILE_VOID, TILE_WALL, TILE_WINDOW, TILE_WINDOW_PASS,
};

const MINIMAP_SCALE: usize = 2;
const MINIMAP_ALPHA: f64 = 0.4;
/// Comic mode uses 3x3 px per cell when the whole map then takes at most
/// half the screen in each direction, so it never buries the view; larger
/// maps fall back to 2x2.
const COMIC_GLYPH_SCALE: usize = 3;
/// Width of the checkered "not explored yet" rim around the comic map.
const COMIC_FOG_RIM: usize = 2;
const INK: Color = Color::rgb(0, 0, 0);
const PAPER: Color = Color::rgb(255, 255, 255);

/// Comic-mode 3x3 glyph of a tile: one bit per pixel, rows top to
/// bottom, MSB = left; set bits are ink.
pub fn comic_glyph(tile: TileType) -> [u8; 3] {
    match tile {
        TILE_WALL => [0b111, 0b111, 0b111],
        TILE_DOOR_FUSUMA => [0b101, 0b101, 0b101], // two sliding panels
        TILE_DOOR_KITCHEN => [0b010, 0b111, 0b010], // cross
        TILE_DOOR_TOILET => [0b000, 0b010, 0b000], // single dot
        TILE_DOOR_GENKAN => [0b111, 0b101, 0b111], // hollow square
        TILE_SHOJI => [0b111, 0b000, 0b111],       // two rails
        TILE_WINDOW => [0b000, 0b111, 0b000],      // one bar
        TILE_WINDOW_PASS => [0b101, 0b000, 0b101], // four corners
        TILE_STAIRS_UP => [0b010, 0b101, 0b000],   // up chevron
        TILE_STAIRS_DOWN => [0b000, 0b101, 0b010], // down chevron
        _ => [0b000, 0b000, 0b000],
    }
}

/// 2x2 fallback glyph: rows top to bottom, bit 1 = left, bit 0 = right.
/// The four doors each get a different shape (bar, corner, dot, diagonal).
/// Stairs cover several cells, so they differ by density over that area:
/// a light dot grid going up, a dark one going down.
pub fn comic_glyph_small(tile: TileType) -> [u8; 2] {
    match tile {
        TILE_WALL => [0b11, 0b11],
        TILE_DOOR_FUSUMA => [0b10, 0b10],  // upright bar
        TILE_DOOR_KITCHEN => [0b11, 0b10], // corner (three pixels)
        TILE_DOOR_TOILET => [0b10, 0b00],  // dot
        TILE_DOOR_GENKAN => [0b10, 0b01],  // diagonal
        TILE_SHOJI => [0b11, 0b00],        // bar along the top
        TILE_WINDOW => [0b00, 0b11],       // bar along the bottom
        TILE_WINDOW_PASS => [0b00, 0b01],  // low dot
        TILE_STAIRS_UP => [0b00, 0b10],    // light area
        TILE_STAIRS_DOWN => [0b01, 0b11],  // dark area
        _ => [0b00, 0b00],
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_minimap(
    fb: &mut Framebuffer,
    map: &dyn TileMap,
    player_x: f64,
    player_y: f64,
    player_angle: f64,
    visited: &[Vec<bool>],
    reveal_all: bool,
    wrap: bool,
    comic: bool,
) {
    // On a wrapping floor the marker position folds back into the map
    // (Issue #44): mid-crossing it can sit a fraction past the edge in
    // the adjacent copy, and it reappears on the opposite side.
    let (player_x, player_y) = if wrap {
        (
            player_x.rem_euclid(map.width() as f64),
            player_y.rem_euclid(map.height() as f64),
        )
    } else {
        (player_x, player_y)
    };
    let scale = if comic
        && map.width() * COMIC_GLYPH_SCALE * 2 <= fb.width()
        && map.height() * COMIC_GLYPH_SCALE * 2 <= fb.height()
    {
        COMIC_GLYPH_SCALE
    } else {
        MINIMAP_SCALE
    };
    let map_pixel_w = map.width() * scale;
    let map_pixel_h = map.height() * scale;

    // Position: flush right, vertically centered
    let offset_x = fb.width().saturating_sub(map_pixel_w);
    let offset_y = fb.height().saturating_sub(map_pixel_h) / 2;

    // Pixels covered by drawn cells, for the comic fog rim.
    let mut drawn = Vec::new();

    // Draw map tiles (semi-transparent; opaque glyphs in comic mode)
    for my in 0..map.height() {
        for mx in 0..map.width() {
            let tile = map.get(mx as i32, my as i32).unwrap_or(TILE_WALL);

            // VOID tiles are not drawn on the minimap. On a wrapping
            // floor (Issue #44) there is no outer boundary — the ring
            // cells are ordinary floor and walls — so they are drawn
            // like any other cell; on a non-wrapping floor (synthetic
            // maps only since Issue #55) the boundary walls stay
            // hidden as before. Sprites are never drawn here, so the
            // minimap carries no clue to the garagara room (Issue #55).
            if tile == TILE_VOID
                || (!wrap
                    && (mx == 0 || mx == map.width() - 1 || my == 0 || my == map.height() - 1))
            {
                continue;
            }

            // Fog of war: skip unvisited tiles unless reveal_all is active.
            // When visited is empty (debug mode passes &[]), bounds checks fail
            // and all tiles pass through — this is intentional.
            if !reveal_all
                && my < visited.len()
                && mx < visited.get(my).map_or(0, |row| row.len())
                && !visited[my][mx]
            {
                continue;
            }

            // Comic mode (Issue #62): opaque black-and-white glyphs, so
            // every tile kind differs by shape.
            if comic {
                let (x0, y0) = (offset_x + mx * scale, offset_y + my * scale);
                for py in 0..scale {
                    for px in 0..scale {
                        let bits = if scale == COMIC_GLYPH_SCALE {
                            comic_glyph(tile)[py]
                        } else {
                            comic_glyph_small(tile)[py]
                        };
                        let ink = bits & (1 << (scale - 1 - px)) != 0;
                        fb.set_pixel(x0 + px, y0 + py, if ink { INK } else { PAPER });
                        drawn.push((x0 + px, y0 + py));
                    }
                }
                continue;
            }

            let color = match tile {
                TILE_WALL => Color::rgb(40, 60, 40),
                TILE_WINDOW => Color::rgb(80, 120, 180),
                TILE_WINDOW_PASS => Color::rgb(80, 225, 200),
                TILE_SHOJI => Color::rgb(240, 235, 220),
                TILE_STAIRS_UP => Color::rgb(200, 150, 50),
                TILE_STAIRS_DOWN => Color::rgb(150, 100, 30),
                TILE_DOOR_FUSUMA => Color::rgb(220, 210, 190),
                TILE_DOOR_KITCHEN => Color::rgb(160, 120, 80),
                TILE_DOOR_TOILET => Color::rgb(140, 110, 70),
                TILE_DOOR_GENKAN => Color::rgb(100, 70, 40),
                _ => Color::rgb(100, 140, 100),
            };

            for py in 0..MINIMAP_SCALE {
                for px in 0..MINIMAP_SCALE {
                    let fx = offset_x + mx * MINIMAP_SCALE + px;
                    let fy = offset_y + my * MINIMAP_SCALE + py;
                    fb.blend_pixel(fx, fy, color, MINIMAP_ALPHA);
                }
            }
        }
    }

    let px = offset_x + (player_x * scale as f64) as usize;
    let py = offset_y + (player_y * scale as f64) as usize;

    if comic {
        draw_fog_rim(fb, &drawn);
        draw_comic_player(fb, px, py, player_angle);
        return;
    }

    // Draw player dot (red, 3x3, slightly more opaque)
    let player_color = Color::rgb(255, 50, 50);
    for dy in 0..3_usize {
        for ddx in 0..3_usize {
            let draw_x = (px + ddx).saturating_sub(1);
            let draw_y = (py + dy).saturating_sub(1);
            fb.blend_pixel(draw_x, draw_y, player_color, 0.8);
        }
    }

    // Draw direction indicator (line from player, 5 pixels long)
    let dir_color = Color::rgb(255, 255, 0);
    for i in 1..=5 {
        let lx = px as f64 + player_angle.cos() * i as f64;
        let ly = py as f64 + player_angle.sin() * i as f64;
        if lx >= 0.0 && ly >= 0.0 {
            fb.blend_pixel(lx as usize, ly as usize, dir_color, 0.8);
        }
    }
}

/// Checker the pixels just outside the drawn cells, so the edge of the
/// explored area cannot be mistaken for the 3D view behind it.
fn draw_fog_rim(fb: &mut Framebuffer, drawn: &[(usize, usize)]) {
    let (w, h) = (fb.width(), fb.height());
    let mut covered = vec![false; w * h];
    for &(x, y) in drawn {
        if x < w && y < h {
            covered[y * w + x] = true;
        }
    }
    for &(x, y) in drawn {
        for ry in y.saturating_sub(COMIC_FOG_RIM)..(y + COMIC_FOG_RIM + 1).min(h) {
            for rx in x.saturating_sub(COMIC_FOG_RIM)..(x + COMIC_FOG_RIM + 1).min(w) {
                if !covered[ry * w + rx] {
                    let ink = (rx + ry) % 2 == 0;
                    fb.set_pixel(rx, ry, if ink { INK } else { PAPER });
                }
            }
        }
    }
}

/// Comic player marker: a black heading line with a white halo, and a
/// 5x5 target (white ring, black ring, white centre).
fn draw_comic_player(fb: &mut Framebuffer, px: usize, py: usize, angle: f64) {
    let (w, h) = (fb.width() as isize, fb.height() as isize);
    let mut put = |x: isize, y: isize, color: Color| {
        if (0..w).contains(&x) && (0..h).contains(&y) {
            fb.set_pixel(x as usize, y as usize, color);
        }
    };
    let line: Vec<(isize, isize)> = (2..=6)
        .map(|i| {
            (
                (px as f64 + angle.cos() * i as f64).floor() as isize,
                (py as f64 + angle.sin() * i as f64).floor() as isize,
            )
        })
        .collect();
    for &(x, y) in &line {
        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            put(x + dx, y + dy, PAPER);
        }
    }
    for &(x, y) in &line {
        put(x, y, INK);
    }
    for dy in -2..=2_isize {
        for dx in -2..=2_isize {
            let ring = dx.abs().max(dy.abs()) == 1;
            put(
                px as isize + dx,
                py as isize + dy,
                if ring { INK } else { PAPER },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [TileType; 11] = [
        termray::TILE_EMPTY,
        TILE_WALL,
        TILE_DOOR_FUSUMA,
        TILE_DOOR_KITCHEN,
        TILE_DOOR_TOILET,
        TILE_DOOR_GENKAN,
        TILE_SHOJI,
        TILE_WINDOW,
        TILE_WINDOW_PASS,
        TILE_STAIRS_UP,
        TILE_STAIRS_DOWN,
    ];

    #[test]
    fn every_tile_kind_has_its_own_comic_glyph() {
        for (i, &a) in KINDS.iter().enumerate() {
            for &b in &KINDS[i + 1..] {
                assert_ne!(comic_glyph(a), comic_glyph(b), "{a} vs {b}");
                assert_ne!(comic_glyph_small(a), comic_glyph_small(b), "{a} vs {b}");
            }
        }
    }
}
