//! Comic mode (Issue #46): a final-frame post-process that renders
//! the whole frame — 3D view, minimap and HUD — in black & white
//! screentones only, like a manga page.
//!
//! Design: each pixel's luminance is quantised into [`TONE_BANDS`]
//! brightness bands, and each band is drawn as a halftone pattern
//! whose ink density is fixed per band (dense dots for dark bands,
//! sparse dots for bright bands, solid black / pure white at the
//! endpoints). The nominal densities are 1.0 / 0.8 / 0.6 / 0.4 /
//! 0.2 / 0.0; a 4x4 matrix realises them as 16 / 13 / 10 / 6 / 3 / 0
//! ink pixels per period. The pattern is a 4x4 Bayer ordered
//! dither, so the mapping is a pure function of (luminance, x, y)
//! and can be pinned by tests. Textures and generation are
//! untouched; this runs on the finished framebuffer only.

use termray::{Color, Framebuffer};

/// Display mode, toggled in-game with the `T` key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayMode {
    Color,
    Comic,
}

/// Number of brightness bands, including the pure-black and
/// pure-white endpoint bands.
pub const TONE_BANDS: usize = 6;

/// 4x4 Bayer ordered-dither matrix (values 0..16).
const BAYER4: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// Rec.601 luminance of a colour, in 0.0..=1.0.
pub fn luminance(color: Color) -> f64 {
    (0.299 * color.r as f64 + 0.587 * color.g as f64 + 0.114 * color.b as f64) / 255.0
}

/// Brightness band for a luminance: 0 is the darkest band,
/// `TONE_BANDS - 1` the brightest. Monotonic in luminance.
pub fn tone_band(luminance: f64) -> usize {
    let l = luminance.clamp(0.0, 1.0);
    ((l * TONE_BANDS as f64) as usize).min(TONE_BANDS - 1)
}

/// Ink coverage of a band: the fraction of pixels drawn black.
/// Band 0 is solid ink (1.0), the top band is paper white (0.0),
/// and density strictly decreases as bands get brighter.
pub fn band_density(band: usize) -> f64 {
    debug_assert!(band < TONE_BANDS);
    1.0 - band as f64 / (TONE_BANDS - 1) as f64
}

/// Whether the pixel at (x, y) with the given luminance is ink
/// (black) in comic mode. Pure: same inputs, same answer.
pub fn is_ink(luminance: f64, x: usize, y: usize) -> bool {
    let density = band_density(tone_band(luminance));
    let threshold = (BAYER4[y % 4][x % 4] as f64 + 0.5) / 16.0;
    threshold < density
}

/// The comic-mode colour (pure black or pure white) for one pixel.
pub fn tone_color(luminance: f64, x: usize, y: usize) -> Color {
    if is_ink(luminance, x, y) {
        Color::rgb(0, 0, 0)
    } else {
        Color::rgb(255, 255, 255)
    }
}

/// Rewrite every pixel of the framebuffer as a screentone pixel.
pub fn apply_comic(fb: &mut Framebuffer) {
    for y in 0..fb.height() {
        for x in 0..fb.width() {
            let lum = luminance(fb.get_pixel(x, y));
            fb.set_pixel(x, y, tone_color(lum, x, y));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Centre luminance of a band — a representative input that
    /// quantises to that band.
    fn band_centre(band: usize) -> f64 {
        (band as f64 + 0.5) / TONE_BANDS as f64
    }

    /// Number of ink pixels over one full 4x4 Bayer period.
    fn ink_count(luminance: f64) -> usize {
        let mut n = 0;
        for y in 0..4 {
            for x in 0..4 {
                if is_ink(luminance, x, y) {
                    n += 1;
                }
            }
        }
        n
    }

    #[test]
    fn luminance_endpoints() {
        assert_eq!(luminance(Color::rgb(0, 0, 0)), 0.0);
        assert!((luminance(Color::rgb(255, 255, 255)) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn bands_are_monotonic_in_luminance() {
        let mut prev = tone_band(0.0);
        assert_eq!(prev, 0);
        for i in 1..=100 {
            let band = tone_band(i as f64 / 100.0);
            assert!(band >= prev, "band went down at luminance {}", i);
            prev = band;
        }
        assert_eq!(prev, TONE_BANDS - 1);
    }

    #[test]
    fn band_density_strictly_decreases_with_brightness() {
        for band in 1..TONE_BANDS {
            assert!(band_density(band) < band_density(band - 1));
        }
        assert_eq!(band_density(0), 1.0);
        assert_eq!(band_density(TONE_BANDS - 1), 0.0);
    }

    #[test]
    fn headline_numbers_are_pinned_literally() {
        // The docs quote 6 bands with densities 1.0..0.0; pin the
        // numbers themselves, not just their relationships, so a
        // silent change of TONE_BANDS or the density formula fails.
        assert_eq!(TONE_BANDS, 6);
        let expected = [1.0, 0.8, 0.6, 0.4, 0.2, 0.0];
        for (band, &want) in expected.iter().enumerate() {
            let got = band_density(band);
            assert!((got - want).abs() < 1e-9, "band {band}: {got} != {want}");
        }
        // Ink pixels per 4x4 Bayer period, per band.
        let counts: Vec<usize> = (0..TONE_BANDS).map(|b| ink_count(band_centre(b))).collect();
        assert_eq!(counts, vec![16, 13, 10, 6, 3, 0]);
    }

    #[test]
    fn mid_band_pattern_is_pinned() {
        // Golden 4x4 pattern for band 2 (nominal density 0.6: ink
        // where the Bayer value is <= 9). Pins the matrix itself,
        // not just its per-band counts.
        let expected = [
            [true, true, true, false],
            [false, true, false, true],
            [true, false, true, true],
            [false, true, false, true],
        ];
        for (y, row) in expected.iter().enumerate() {
            for (x, &want) in row.iter().enumerate() {
                assert_eq!(is_ink(band_centre(2), x, y), want, "at ({x}, {y})");
            }
        }
    }

    #[test]
    fn endpoint_bands_are_solid() {
        // Darkest band: every pixel ink. Brightest band: none.
        assert_eq!(ink_count(band_centre(0)), 16);
        assert_eq!(ink_count(0.0), 16);
        assert_eq!(ink_count(band_centre(TONE_BANDS - 1)), 0);
        assert_eq!(ink_count(1.0), 0);
    }

    #[test]
    fn realised_density_orders_with_bands() {
        // The Bayer pattern must realise the per-band densities in
        // order: each brighter band inks strictly fewer pixels than
        // the one before.
        let mut prev = usize::MAX;
        for band in 0..TONE_BANDS {
            let n = ink_count(band_centre(band));
            assert!(
                n < prev || band == 0,
                "band {band} inked {n}, previous {prev}"
            );
            prev = n;
        }
    }

    #[test]
    fn pattern_repeats_every_four_pixels() {
        for &(x, y) in &[(0, 0), (1, 2), (5, 7), (13, 3)] {
            assert_eq!(is_ink(0.5, x, y), is_ink(0.5, x + 4, y));
            assert_eq!(is_ink(0.5, x, y), is_ink(0.5, x, y + 4));
        }
    }

    #[test]
    fn apply_comic_outputs_only_black_and_white() {
        let mut fb = Framebuffer::new(16, 16);
        fb.clear(Color::rgb(120, 60, 200));
        apply_comic(&mut fb);
        let mut saw_black = false;
        let mut saw_white = false;
        for y in 0..16 {
            for x in 0..16 {
                let p = fb.get_pixel(x, y);
                assert!(
                    p == Color::rgb(0, 0, 0) || p == Color::rgb(255, 255, 255),
                    "unexpected colour {p:?} at ({x}, {y})"
                );
                saw_black |= p == Color::rgb(0, 0, 0);
                saw_white |= p == Color::rgb(255, 255, 255);
            }
        }
        // A mid-luminance fill must dither into a mix, not a solid.
        assert!(saw_black && saw_white);
    }

    #[test]
    fn apply_comic_keeps_solid_endpoints_solid() {
        let mut fb = Framebuffer::new(8, 8);
        fb.clear(Color::rgb(255, 255, 255));
        apply_comic(&mut fb);
        for y in 0..8 {
            for x in 0..8 {
                assert_eq!(fb.get_pixel(x, y), Color::rgb(255, 255, 255));
            }
        }
        fb.clear(Color::rgb(0, 0, 0));
        apply_comic(&mut fb);
        for y in 0..8 {
            for x in 0..8 {
                assert_eq!(fb.get_pixel(x, y), Color::rgb(0, 0, 0));
            }
        }
    }
}
