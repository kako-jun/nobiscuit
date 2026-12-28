//! Monochrome manga post-processing with luminance-banded screentones (Issue #46).
//!
//! Runs as a final framebuffer pass right before terminal presentation so that
//! 3D walls, floors, sprites, windows, minimap, and HUD are all rendered in a
//! consistent black-and-white manga style without modifying textures or maze
//! generation.

use termray::{Color, Framebuffer};

/// Pure black ink used in comic mode.
pub const INK: Color = Color::rgb(0, 0, 0);
/// Pure white paper used in comic mode.
pub const PAPER: Color = Color::rgb(255, 255, 255);

/// Visual rendering mode toggled during play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenderMode {
    /// Standard 24-bit true-color rendering.
    #[default]
    Color,
    /// Black-and-white manga rendering with luminance-banded screentones.
    Comic,
}

impl RenderMode {
    pub fn toggle(self) -> Self {
        match self {
            RenderMode::Color => RenderMode::Comic,
            RenderMode::Comic => RenderMode::Color,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RenderMode::Color => "COLOR",
            RenderMode::Comic => "COMIC",
        }
    }
}

/// Perceived luminance in `0..=255` (Rec. 601 integer approximation).
pub fn luminance(c: Color) -> u8 {
    ((77 * c.r as u32 + 150 * c.g as u32 + 29 * c.b as u32) >> 8) as u8
}

/// Map a luminance value and framebuffer coordinate to pure `INK` or `PAPER`
/// using six ordered manga screentone bands (strictly increasing paper density:
/// 0%, 12.5%, 33.3%, 50%, 75%, 100%).
pub fn tone_pixel(luma: u8, x: usize, y: usize) -> Color {
    let is_paper = match luma {
        // Band 0: solid ink (deep shadows, dark outlines, void)
        0..=35 => false,
        // Band 1: sparse staggered white dots (12.5% paper)
        36..=72 => y % 2 == 0 && (x + (y / 2) * 2) % 4 == 0,
        // Band 2: diagonal manga hatching (33.3% paper)
        73..=115 => (x + y) % 3 == 0,
        // Band 3: 50% checkerboard halftone (50% paper)
        116..=158 => (x + y) % 2 == 0,
        // Band 4: light black-dot screentone (75% paper)
        159..=204 => !(x % 2 == 0 && y % 2 == 0),
        // Band 5: solid paper (highlights, shoji, crisp HUD text)
        205..=255 => true,
    };
    if is_paper { PAPER } else { INK }
}

/// Convert the entire framebuffer in-place to monochrome manga screentones.
pub fn apply(fb: &mut Framebuffer) {
    let w = fb.width();
    let h = fb.height();
    for y in 0..h {
        for x in 0..w {
            let luma = luminance(fb.get_pixel(x, y));
            fb.set_pixel(x, y, tone_pixel(luma, x, y));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_mode_defaults_to_color_and_toggles() {
        let mode = RenderMode::default();
        assert_eq!(mode, RenderMode::Color);
        assert_eq!(mode.label(), "COLOR");

        let comic = mode.toggle();
        assert_eq!(comic, RenderMode::Comic);
        assert_eq!(comic.label(), "COMIC");
        assert_eq!(comic.toggle(), RenderMode::Color);
    }

    #[test]
    fn apply_outputs_strictly_ink_and_paper() {
        let mut fb = Framebuffer::new(32, 32);
        for y in 0..32 {
            for x in 0..32 {
                fb.set_pixel(
                    x,
                    y,
                    Color::rgb((x * 8) as u8, (y * 8) as u8, ((x + y) * 4) as u8),
                );
            }
        }
        apply(&mut fb);
        for y in 0..32 {
            for x in 0..32 {
                let p = fb.get_pixel(x, y);
                assert!(
                    p == INK || p == PAPER,
                    "pixel ({x},{y}) was neither INK nor PAPER: {p:?}"
                );
            }
        }
    }

    #[test]
    fn tone_bands_have_strictly_increasing_paper_density() {
        // 12x12 is a common multiple of 2, 3, and 4 so every pattern tiles evenly.
        let samples = [10u8, 50, 95, 135, 180, 230];
        let mut prev_ratio = -1.0_f64;
        for luma in samples {
            let mut paper_count = 0usize;
            for y in 0..12 {
                for x in 0..12 {
                    if tone_pixel(luma, x, y) == PAPER {
                        paper_count += 1;
                    }
                }
            }
            let ratio = paper_count as f64 / 144.0;
            assert!(
                ratio > prev_ratio,
                "band luma={luma} ratio={ratio} did not exceed previous {prev_ratio}"
            );
            prev_ratio = ratio;
        }
        assert!((prev_ratio - 1.0).abs() < 1e-9);
    }
}
