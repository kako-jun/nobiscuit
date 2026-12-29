//! Monochrome manga post-processing with ink outlines and luminance-banded
//! screentones (Issue #46).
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

/// Minimum luminance drop between a pixel and a brighter 4-neighbor to draw a
/// 1px manga ink outline on the darker side of the boundary.
const EDGE_THRESHOLD: u8 = 28;
/// Minimum chroma difference between a pixel and a more vibrant 4-neighbor to
/// draw a 1px ink outline (keeps golden biscuits and goals outlined against
/// similar-luminance tatami floors).
const CHROMA_EDGE_THRESHOLD: u8 = 40;
/// High-chroma foreground accents (biscuits, goal orbs) get a luminance lift
/// so they read as bright inked objects rather than blending into floor tones.
const ACCENT_CHROMA_MIN: u8 = 70;
const ACCENT_LUMA_MIN: u8 = 85;

/// Visual rendering mode toggled during play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenderMode {
    /// Standard 24-bit true-color rendering.
    #[default]
    Color,
    /// Black-and-white manga rendering with ink outlines and screentones.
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

/// Simple RGB chroma (`max - min`) used to separate vibrant foreground pickups
/// (biscuits, goals) from low-chroma architectural surfaces in monochrome mode.
fn chroma(c: Color) -> u8 {
    let max = c.r.max(c.g).max(c.b);
    let min = c.r.min(c.g).min(c.b);
    max - min
}

/// Map a luminance value and framebuffer coordinate to pure `INK` or `PAPER`
/// using seven ordered manga screentone bands (strictly increasing paper
/// density: 0%, 12.5%, 33.3%, 50%, 75%, 93.75%, 100%).
pub fn tone_pixel(luma: u8, x: usize, y: usize) -> Color {
    let is_paper = match luma {
        // Band 0: solid ink (deep shadows, dark outlines, void)
        0..=35 => false,
        // Band 1: sparse staggered white dots (12.5% paper)
        36..=72 => y % 2 == 0 && (x + (y / 2) * 2) % 4 == 0,
        // Band 2: diagonal manga hatching (33.3% paper)
        73..=110 => (x + y) % 3 == 0,
        // Band 3: 50% checkerboard halftone (50% paper)
        111..=145 => (x + y) % 2 == 0,
        // Band 4: light black-dot screentone (75% paper)
        146..=188 => !(x % 2 == 0 && y % 2 == 0),
        // Band 5: very light manga dot tone (93.75% paper)
        189..=222 => !(x % 4 == 0 && y % 4 == 0),
        // Band 6: solid paper (bright ceiling, shoji, crisp HUD text)
        223..=255 => true,
    };
    if is_paper { PAPER } else { INK }
}

/// Convert the entire framebuffer in-place to monochrome manga ink outlines
/// and screentones.
pub fn apply(fb: &mut Framebuffer) {
    let w = fb.width();
    let h = fb.height();
    let mut luma_buf = vec![0u8; w * h];
    let mut chroma_buf = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let c = fb.get_pixel(x, y);
            luma_buf[y * w + x] = luminance(c);
            chroma_buf[y * w + x] = chroma(c);
        }
    }

    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let luma = luma_buf[idx];
            let chr = chroma_buf[idx];

            let neighbors = [
                (x + 1 < w).then(|| idx + 1),
                (x > 0).then(|| idx - 1),
                (y + 1 < h).then(|| idx + w),
                (y > 0).then(|| idx - w),
            ];

            // Draw a 1px ink outline on the darker (or lower-chroma) side of
            // sharp boundaries without eating white HUD text or bright pickups.
            let is_outline = neighbors.into_iter().flatten().any(|n| {
                luma_buf[n].saturating_sub(luma) >= EDGE_THRESHOLD
                    || chroma_buf[n].saturating_sub(chr) >= CHROMA_EDGE_THRESHOLD
            });

            let out = if is_outline {
                INK
            } else {
                let effective_luma = if chr >= ACCENT_CHROMA_MIN && luma >= ACCENT_LUMA_MIN {
                    luma.saturating_add(chr)
                } else {
                    luma
                };
                tone_pixel(effective_luma, x, y)
            };
            fb.set_pixel(x, y, out);
        }
    }
}

/// For the lottery screen, which is only text on black: every lit pixel
/// becomes paper, so grey glyphs are never broken up by a screentone.
pub fn whiten_text(fb: &mut Framebuffer) {
    for y in 0..fb.height() {
        for x in 0..fb.width() {
            if fb.get_pixel(x, y) != INK {
                fb.set_pixel(x, y, PAPER);
            }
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
    fn whitened_text_survives_the_tone_pass() {
        let mut fb = Framebuffer::new(8, 8);
        fb.set_pixel(3, 3, Color::rgb(160, 160, 160));
        whiten_text(&mut fb);
        apply(&mut fb);
        for y in 0..8 {
            for x in 0..8 {
                let want = if (x, y) == (3, 3) { PAPER } else { INK };
                assert_eq!(fb.get_pixel(x, y), want, "({x},{y})");
            }
        }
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
        let samples = [10u8, 50, 90, 130, 165, 205, 240];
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

    #[test]
    fn sharp_boundary_inks_darker_side_without_erasing_bright_side() {
        let mut fb = Framebuffer::new(8, 4);
        for y in 0..4 {
            for x in 0..8 {
                let c = if x < 4 {
                    Color::rgb(240, 240, 240)
                } else {
                    Color::rgb(170, 170, 170)
                };
                fb.set_pixel(x, y, c);
            }
        }
        apply(&mut fb);
        for y in 0..4 {
            assert_eq!(fb.get_pixel(3, y), PAPER, "bright side must stay paper");
            assert_eq!(fb.get_pixel(4, y), INK, "darker seam must be inked");
        }
    }

    #[test]
    fn biscuit_on_similar_luma_floor_gets_ink_outline_and_bright_fill() {
        // Golden biscuit (220, 180, 80 -> luma 180, chroma 140) on a muted
        // tatami floor of nearly identical luminance (175, 180, 160 -> luma 176, chroma 20).
        let floor = Color::rgb(175, 180, 160);
        let biscuit = Color::rgb(220, 180, 80);
        let mut fb = Framebuffer::new(10, 10);
        for y in 0..10 {
            for x in 0..10 {
                let c = if (3..7).contains(&x) && (3..7).contains(&y) {
                    biscuit
                } else {
                    floor
                };
                fb.set_pixel(x, y, c);
            }
        }
        apply(&mut fb);
        // Biscuit interior renders bright solid PAPER.
        assert_eq!(fb.get_pixel(4, 4), PAPER);
        assert_eq!(fb.get_pixel(5, 5), PAPER);
        // Adjacent floor ring gets a crisp INK outline around the biscuit.
        assert_eq!(fb.get_pixel(2, 4), INK);
        assert_eq!(fb.get_pixel(7, 4), INK);
        assert_eq!(fb.get_pixel(4, 2), INK);
        assert_eq!(fb.get_pixel(4, 7), INK);
    }
}
