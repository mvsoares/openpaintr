//! The algorithms of the native adjustments, as pixel maps. Each was derived
//! from and is tested against files that Paint.NET 5.2 wrote
//! (`tests/fixtures/adjustments`); `docs/adjustments-design.md` records how.

use openpaintr_core::Pixel;

/// Rec. 601 luma, from 0 to 255, unrounded.
pub fn luma(Pixel([r, g, b, _]): Pixel) -> f64 {
    0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b)
}

/// Rounds as Paint.NET does: a tie goes to the even value.
fn byte(value: f64) -> u8 {
    value.round_ties_even().clamp(0.0, 255.0) as u8
}

/// Inverts red, green, and blue, keeping alpha.
pub fn invert_colors(Pixel([r, g, b, a]): Pixel) -> Pixel {
    Pixel([255 - r, 255 - g, 255 - b, a])
}

/// Inverts alpha, keeping the color.
pub fn invert_alpha(Pixel([r, g, b, a]): Pixel) -> Pixel {
    Pixel([r, g, b, 255 - a])
}

/// The pixel's luma as gray, keeping alpha and the color of transparent
/// pixels.
pub fn black_and_white(pixel: Pixel) -> Pixel {
    let y = byte(luma(pixel));
    Pixel([y, y, y, pixel.0[3]])
}

/// Gray toned toward brown: green is the luma, and red and blue are the luma
/// raised to `1 ∓ 0.4 × intensity`, `intensity` from 0 (gray) to 1.
pub fn sepia(pixel: Pixel, intensity: f64) -> Pixel {
    let l = luma(pixel) / 255.0;
    let red = l.powf(1.0 - 0.4 * intensity);
    let blue = l.powf(1.0 + 0.4 * intensity);
    Pixel([
        byte(red * 255.0),
        byte(l * 255.0),
        byte(blue * 255.0),
        pixel.0[3],
    ])
}

/// The table that reduces one channel to `levels` evenly spaced values, from 2
/// to 256.
pub fn posterize_table(levels: u32) -> [u8; 256] {
    let levels = levels.clamp(2, 256);
    let mut table = [0; 256];
    for (value, out) in table.iter_mut().enumerate() {
        let step = value as u32 * levels / 256;
        *out = (255 * step / (levels - 1)) as u8;
    }
    table
}

/// Brightness and contrast, each from -100 to 100. The same shift moves the
/// three channels, from the pixel's luma; contrast 100 leaves black or white.
pub fn brightness_contrast(pixel: Pixel, brightness: i32, contrast: i32) -> Pixel {
    let Pixel([r, g, b, a]) = pixel;
    let l = luma(pixel);
    if contrast >= 100 {
        let v = if l.round_ties_even() as i32 + brightness < 128 {
            0
        } else {
            255
        };
        return Pixel([v, v, v, a]);
    }
    let brightness_f = f64::from(brightness);
    let shift = if contrast > 0 {
        let k = 100.0 / f64::from(100 - contrast);
        ((l - 128.0 + brightness_f) * k + 128.0 - l).ceil() as i32
    } else if contrast < 0 {
        let k = f64::from(contrast + 100) / 100.0;
        let i = l.round_ties_even();
        ((i - 128.0) * k + 128.0 - 0.5).ceil() as i32 - i as i32 + brightness
    } else {
        brightness
    };
    let shifted = |channel: u8| (i32::from(channel) + shift).clamp(0, 255) as u8;
    Pixel([shifted(r), shifted(g), shifted(b), a])
}

fn to_linear(channel: u8) -> f64 {
    let c = f64::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(value: f64) -> u8 {
    let l = value.clamp(0.0, 1.0);
    let c = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    byte(c * 255.0)
}

/// The table of an exposure change of `stops` (from -2 to 2): each channel is
/// scaled by `2^stops` in linear light.
pub fn exposure_table(stops: f64) -> [u8; 256] {
    let gain = stops.exp2();
    let mut table = [0; 256];
    for (value, out) in table.iter_mut().enumerate() {
        *out = from_linear(to_linear(value as u8) * gain);
    }
    table
}

/// Applies an exposure table. A fully transparent pixel becomes transparent
/// black, as Paint.NET's premultiplied pipeline leaves it.
pub fn exposure(Pixel([r, g, b, a]): Pixel, table: &[u8; 256]) -> Pixel {
    if a == 0 {
        return Pixel::default();
    }
    Pixel([
        table[usize::from(r)],
        table[usize::from(g)],
        table[usize::from(b)],
        a,
    ])
}

#[cfg(test)]
mod tests {
    use std::{fs::File, io::BufReader, path::Path};

    use openpaintr_core::decode_png_rgba;

    use super::*;

    fn fixture(name: &str) -> Vec<Pixel> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/adjustments")
            .join(name);
        let file = File::open(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
        decode_png_rgba(BufReader::new(file)).expect("png").pixels
    }

    /// Compares `map` of the source with what Paint.NET 5.2 wrote: no channel
    /// may differ by more than `tolerance`, and at most `share` of the pixels
    /// may differ at all. Paint.NET computes in floating point on the graphics
    /// pipeline, so some results land one level apart; the shares are those
    /// measured, with a little room.
    fn matches_paint_net(name: &str, tolerance: u8, share: f64, map: impl Fn(Pixel) -> Pixel) {
        let source = fixture("source.png");
        let expected = fixture(name);
        assert_eq!(expected.len(), source.len(), "{name}: size");
        let mut differing = 0;
        for (index, (&pixel, &want)) in source.iter().zip(&expected).enumerate() {
            let got = map(pixel);
            let worst = (0..4)
                .map(|c| got.0[c].abs_diff(want.0[c]))
                .max()
                .unwrap_or(0);
            assert!(
                worst <= tolerance,
                "{name}: pixel {index} {pixel:?} gave {got:?}, Paint.NET {want:?}"
            );
            differing += usize::from(worst > 0);
        }
        let measured = differing as f64 / source.len() as f64;
        assert!(measured <= share, "{name}: {differing} pixels differ");
    }

    #[test]
    fn inversions_change_only_their_channels_and_undo_themselves() {
        let pixel = Pixel([10, 200, 77, 128]);
        assert_eq!(invert_colors(pixel), Pixel([245, 55, 178, 128]));
        assert_eq!(invert_alpha(pixel), Pixel([10, 200, 77, 127]));
        assert_eq!(invert_colors(invert_colors(pixel)), pixel);
        assert_eq!(invert_alpha(invert_alpha(pixel)), pixel);
    }

    #[test]
    fn black_and_white_matches_paint_net() {
        matches_paint_net("bw-pdn52.png", 1, 0.0025, black_and_white);
    }

    #[test]
    fn sepia_matches_paint_net() {
        matches_paint_net("sepia-0-pdn52.png", 1, 0.0025, |p| sepia(p, 0.0));
        matches_paint_net("sepia-50-pdn52.png", 1, 0.008, |p| sepia(p, 0.5));
        matches_paint_net("sepia-100-pdn52.png", 1, 0.007, |p| sepia(p, 1.0));
    }

    #[test]
    fn posterize_matches_paint_net_exactly() {
        let all = |levels| {
            let table = posterize_table(levels);
            move |Pixel(c): Pixel| Pixel(c.map(|v| table[usize::from(v)]))
        };
        matches_paint_net("posterize-2-pdn52.png", 0, 0.0, all(2));
        matches_paint_net("posterize-16-pdn52.png", 0, 0.0, all(16));
        let tables = [2, 8, 32, 64].map(posterize_table);
        matches_paint_net("posterize-mixed-pdn52.png", 0, 0.0, |Pixel(c)| {
            Pixel(std::array::from_fn(|i| tables[i][usize::from(c[i])]))
        });
        let four = posterize_table(4);
        matches_paint_net(
            "posterize-noalpha-pdn52.png",
            0,
            0.0,
            |Pixel([r, g, b, a])| {
                Pixel([
                    four[usize::from(r)],
                    four[usize::from(g)],
                    four[usize::from(b)],
                    a,
                ])
            },
        );
    }

    #[test]
    fn brightness_contrast_matches_paint_net() {
        let cases = [
            ("bc-b50-pdn52.png", 50, 0, 0, 0.0),
            ("bc-bm50-pdn52.png", -50, 0, 0, 0.0),
            ("bc-b100-c100-pdn52.png", 100, 100, 0, 0.0),
            ("bc-c50-pdn52.png", 0, 50, 1, 0.0025),
            ("bc-cm50-pdn52.png", 0, -50, 1, 0.004),
        ];
        for (name, brightness, contrast, tolerance, share) in cases {
            matches_paint_net(name, tolerance, share, |p| {
                brightness_contrast(p, brightness, contrast)
            });
        }
    }

    #[test]
    fn exposure_matches_paint_net() {
        for (name, value, tolerance, share) in [
            ("exp-m200-pdn52.png", -200.0, 1, 0.012),
            ("exp-m100-pdn52.png", -100.0, 1, 0.0065),
            ("exp-100-pdn52.png", 100.0, 1, 0.005),
            ("exp-200-pdn52.png", 200.0, 0, 0.0),
        ] {
            let table = exposure_table(value / 100.0);
            matches_paint_net(name, tolerance, share, |p| exposure(p, &table));
        }
    }
}
