use termray::{Color, Framebuffer, TileMap};

use crate::tiles::{
    TILE_DOOR_FUSUMA, TILE_DOOR_GENKAN, TILE_DOOR_KITCHEN, TILE_DOOR_TOILET, TILE_SHOJI,
    TILE_STAIRS_DOWN, TILE_STAIRS_UP, TILE_VOID, TILE_WALL, TILE_WINDOW, TILE_WINDOW_PASS,
};

const MINIMAP_SCALE: usize = 2;
const MINIMAP_ALPHA: f64 = 0.4;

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
    let map_pixel_w = map.width() * MINIMAP_SCALE;
    let map_pixel_h = map.height() * MINIMAP_SCALE;

    // Position: flush right, vertically centered
    let offset_x = fb.width().saturating_sub(map_pixel_w);
    let offset_y = fb.height().saturating_sub(map_pixel_h) / 2;

    // Draw map tiles (semi-transparent)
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

            // In comic mode (Issue #46) the minimap switches to a
            // grayscale palette whose values are spaced far apart.
            // Blending at MINIMAP_ALPHA shrinks any palette gap to
            // 0.4x, so only the widest gap is *guaranteed* to cross a
            // tone band over any common background — wall (30) vs floor
            // (175) — which keeps the map's structure readable. The
            // remaining kinds are ordered by brightness (shoji /
            // window-pass / fusuma brightest, stairs between wall and
            // floor) and the markers sit at the extremes, so they
            // separate from their surroundings in relative terms even
            // where no band crossing is promised.
            // (The colour palette's wall/floor luminance gap, once
            // blended, is smaller than one band, which is why the
            // colour palette cannot be reused here.)
            let gray = |v: u8| Color::rgb(v, v, v);
            let color = if comic {
                match tile {
                    TILE_WALL => gray(30),
                    TILE_WINDOW => gray(100),
                    TILE_WINDOW_PASS => gray(215),
                    TILE_SHOJI => gray(235),
                    TILE_STAIRS_UP => gray(135),
                    TILE_STAIRS_DOWN => gray(80),
                    TILE_DOOR_FUSUMA => gray(200),
                    TILE_DOOR_KITCHEN => gray(150),
                    TILE_DOOR_TOILET => gray(120),
                    TILE_DOOR_GENKAN => gray(55),
                    _ => gray(175),
                }
            } else {
                match tile {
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
                }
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

    // Draw player dot (red 3x3 in color mode; high-contrast black ring with white
    // center in comic mode so position stays unmistakable without color)
    let px = offset_x + (player_x * MINIMAP_SCALE as f64) as usize;
    let py = offset_y + (player_y * MINIMAP_SCALE as f64) as usize;
    if comic {
        for dy in 0..3_usize {
            for ddx in 0..3_usize {
                let draw_x = (px + ddx).saturating_sub(1);
                let draw_y = (py + dy).saturating_sub(1);
                let c = if ddx == 1 && dy == 1 {
                    Color::rgb(255, 255, 255)
                } else {
                    Color::rgb(0, 0, 0)
                };
                fb.set_pixel(draw_x, draw_y, c);
            }
        }
    } else {
        let player_color = Color::rgb(255, 50, 50);
        for dy in 0..3_usize {
            for ddx in 0..3_usize {
                let draw_x = (px + ddx).saturating_sub(1);
                let draw_y = (py + dy).saturating_sub(1);
                fb.blend_pixel(draw_x, draw_y, player_color, 0.8);
            }
        }
    }

    // Draw direction indicator (line from player, 5 pixels long)
    let dir_color = if comic {
        Color::rgb(255, 255, 255)
    } else {
        Color::rgb(255, 255, 0)
    };
    for i in 1..=5 {
        let lx = px as f64 + player_angle.cos() * i as f64;
        let ly = py as f64 + player_angle.sin() * i as f64;
        if lx >= 0.0 && ly >= 0.0 {
            if comic {
                fb.set_pixel(lx as usize, ly as usize, dir_color);
            } else {
                fb.blend_pixel(lx as usize, ly as usize, dir_color, 0.8);
            }
        }
    }
}
