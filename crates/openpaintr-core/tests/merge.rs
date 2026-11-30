//! The Merge mode, which adds opacities, over every opacity there is; and that
//! every way of compositing applies it alike.

use std::io;

use openpaintr_core::{BlendMode, CompositeCache, Document, LayerProps, Pixel, mul_u8};

/// Colors whose channels reach both ends and differ between the two sides.
const COLORS: [([u8; 3], [u8; 3]); 4] = [
    ([0, 0, 0], [255, 255, 255]),
    ([255, 255, 255], [0, 0, 0]),
    ([17, 128, 250], [201, 3, 90]),
    ([77, 77, 77], [77, 77, 77]),
];

fn pixel(color: [u8; 3], alpha: u8) -> Pixel {
    Pixel([color[0], color[1], color[2], alpha])
}

#[test]
fn every_pair_of_opacities_follows_the_formula() {
    for opacity in [255u8, 254, 128, 1, 0] {
        for front_alpha in 0..=255u8 {
            for back_alpha in 0..=255u8 {
                for (front, back) in COLORS {
                    let (top, under) = (pixel(front, front_alpha), pixel(back, back_alpha));
                    let found = top.merge(under, opacity);
                    let t = f64::from(mul_u8(front_alpha, opacity));
                    if t == 0.0 {
                        assert_eq!(found, under);
                        continue;
                    }
                    // The background gives only what the top leaves free.
                    let b = f64::from(back_alpha).min(255.0 - t);
                    assert_eq!(f64::from(found.0[3]), t + b);
                    for channel in 0..3 {
                        let exact = (f64::from(front[channel]) * t + f64::from(back[channel]) * b)
                            / (t + b);
                        let error = (f64::from(found.0[channel]) - exact).abs();
                        assert!(error <= 0.5 + 1e-9, "{top:?} {under:?} {opacity}");
                    }
                }
            }
        }
    }
}

#[test]
fn the_two_parts_of_every_cut_merge_into_the_pixel_there_was() {
    let color = [17, 128, 250];
    for alpha in 0..=255u8 {
        for coverage in 0..=255u8 {
            let whole = pixel(color, alpha);
            // As Cut leaves the layer, and as the piece holds the rest.
            let left = whole.scale_alpha(255 - coverage);
            let taken = whole.scale_alpha(coverage);
            let found = taken.merge(left, 255);
            assert_eq!(found.0[3], alpha, "{alpha} {coverage}");
            if alpha > 0 {
                assert_eq!(found, whole, "{alpha} {coverage}");
            }
        }
    }
}

#[test]
fn over_an_opaque_background_it_is_normal() -> io::Result<()> {
    for (front, back) in COLORS {
        let mut document = Document::new(256, 1)?;
        document.fill_layer(0, pixel(back, 255))?;
        document.add_layer("Top")?;
        for x in 0..256 {
            document.set_pixel(1, x, 0, pixel(front, x as u8))?;
        }
        let normal = document.composite()?;
        document.set_layer_blend_mode(1, BlendMode::Merge)?;
        for (a, b) in document.composite()?.iter().zip(&normal) {
            for (a, b) in a.0.iter().zip(b.0) {
                assert!(a.abs_diff(b) <= 1, "{front:?} {back:?}");
            }
        }
    }
    Ok(())
}

#[test]
fn every_way_of_compositing_applies_it_alike() -> io::Result<()> {
    let (width, height) = (32, 24);
    let mut document = Document::new(width, height)?;
    document.add_layer("Middle")?;
    document.add_layer("Top")?;
    for layer in 0..3 {
        for y in 0..height {
            for x in 0..width {
                let seed = x * 7 + y * 13 + layer as u32 * 101;
                let value = Pixel([seed as u8, (seed * 3) as u8, y as u8, (seed * 5) as u8]);
                document.set_pixel(layer, x, y, value)?;
            }
        }
    }
    document.set_layer_blend_mode(1, BlendMode::Merge)?;
    document.set_layer_properties(
        2,
        LayerProps {
            visible: true,
            opacity: 200,
        },
    )?;
    document.set_layer_blend_mode(2, BlendMode::Merge)?;

    // One layer after another, as the formula says.
    let mut expected = vec![Pixel::default(); (width * height) as usize];
    for (layer, opacity) in [(0, 255), (1, 255), (2, 200)] {
        let pixels = document.layer_pixels(layer).expect("layer");
        for (under, over) in expected.iter_mut().zip(pixels) {
            *under = if layer == 0 {
                over.over(*under, opacity)
            } else {
                over.merge(*under, opacity)
            };
        }
    }
    let composite = document.composite()?;
    for (a, b) in composite.iter().zip(&expected) {
        for (a, b) in a.0.iter().zip(b.0) {
            // The library blends the Normal layer at the bottom.
            assert!(a.abs_diff(b) <= 1);
        }
    }
    assert_eq!(document.composite_pixel(5, 7)?, composite[7 * 32 + 5]);
    let part = document.composite_rect((3, 2), (9, 4))?;
    assert_eq!(part[0], composite[2 * 32 + 3]);
    assert_eq!(document.flattened()?.composite()?, composite);
    let (_, _, thumbnail) = document.composite_thumbnail(64)?;
    assert_eq!(thumbnail, composite);
    // With a layer's pixels given aside, with and without what is kept of the
    // layers below.
    let mut cache = CompositeCache::default();
    for layer in [1, 2, 2, 0] {
        let pixels = document.layer_pixels(layer).expect("layer").to_vec();
        let found = document.composite_with_override(
            (0, 0),
            (width - 1, height - 1),
            layer,
            &pixels,
            &mut cache,
        )?;
        assert_eq!(found, composite, "{layer}");
    }
    // A mode given for the layer stands for its own.
    let mut plain = document.snapshot()?;
    plain.set_layer_blend_mode(2, BlendMode::Normal)?;
    let pixels = plain.layer_pixels(2).expect("layer").to_vec();
    let found = plain.composite_with_override_as(
        (0, 0),
        (width - 1, height - 1),
        2,
        &pixels,
        Some(BlendMode::Merge),
        &mut cache,
    )?;
    assert_eq!(found, composite);

    // Merged from the bottom up, as the layers are composited.
    let mut merged = document.snapshot()?;
    merged.merge_layer_down(1)?;
    merged.merge_layer_down(1)?;
    for (a, b) in merged.composite()?.iter().zip(&composite) {
        for (a, b) in a.0.iter().zip(b.0) {
            assert!(a.abs_diff(b) <= 1);
        }
    }
    Ok(())
}

#[test]
fn parts_of_one_picture_merge_in_any_order() -> io::Result<()> {
    // Three parts that add to no more than full, as cuts of one layer leave.
    let color = [17, 128, 250];
    let mut document = Document::new(256, 1)?;
    document.add_layer("Second")?;
    document.add_layer("Third")?;
    for x in 0..256 {
        let whole = pixel(color, 255);
        let rest = whole.scale_alpha(255 - x as u8);
        let first = rest.scale_alpha(90);
        document.set_pixel(0, x, 0, pixel(color, rest.0[3] - first.0[3]))?;
        document.set_pixel(1, x, 0, first)?;
        document.set_pixel(2, x, 0, whole.scale_alpha(x as u8))?;
    }
    document.set_layer_blend_mode(1, BlendMode::Merge)?;
    document.set_layer_blend_mode(2, BlendMode::Merge)?;
    let expected = vec![pixel(color, 255); 256];
    for order in [[2, 1], [1, 1]] {
        let mut merged = document.snapshot()?;
        assert_eq!(merged.composite()?, expected);
        for layer in order {
            merged.merge_layer_down(layer)?;
        }
        assert_eq!(merged.composite()?, expected, "{order:?}");
    }
    Ok(())
}
