//! Pins that layers and snapshots are independent before architecture plan item
//! 6.1 lets them share memory: writing one never changes another.

use std::io;

use openpaintr_core::{BlendMode, Document, LayerData, Pixel};

const SIZE: (u32, u32) = (7, 5);

/// A deterministic generator.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit.max(1) as u64) as usize
    }

    fn color(&mut self) -> Pixel {
        // Transparent often, so that layers become empty again.
        let value = self.below(4) as u8;
        Pixel([value * 60, value * 20, value, value.saturating_mul(85)])
    }
}

/// What a document should hold: each layer's name, opacity, and pixels.
type Model = Vec<(String, u8, Vec<Pixel>)>;

fn observe(document: &Document) -> Model {
    (0..document.layer_count())
        .map(|layer| {
            let meta = document.layer_meta(layer).expect("layer");
            let pixels = document.layer_pixels(layer).expect("layer").to_vec();
            (meta.name, meta.opacity, pixels)
        })
        .collect()
}

#[test]
fn writing_a_layer_or_a_snapshot_changes_nothing_else() -> io::Result<()> {
    let blank = || vec![Pixel::default(); (SIZE.0 * SIZE.1) as usize];
    for seed in 1..=40 {
        let mut random = Random(seed * 0x9e37_79b9);
        let mut document = Document::new(SIZE.0, SIZE.1)?;
        let mut model: Model = vec![("Background".into(), 255, blank())];
        // Snapshots and removed layers, with what each should keep holding.
        let mut snapshots: Vec<(Document, Model)> = Vec::new();
        let mut removed: Vec<(LayerData, Vec<Pixel>)> = Vec::new();
        for step in 0..150 {
            let layer = random.below(model.len());
            match random.below(12) {
                0 => {
                    let at = random.below(model.len() + 1);
                    document.insert_blank_layer(at, format!("Layer {step}"))?;
                    model.insert(at, (format!("Layer {step}"), 255, blank()));
                }
                1 => {
                    let at = document.duplicate_layer_with_name(layer, |name| name.into())?;
                    let copy = model[layer].clone();
                    model.insert(at, copy);
                }
                2 if model.len() > 1 => {
                    let data = document.remove_layer(layer)?;
                    removed.push((data, model.remove(layer).2));
                }
                3 if !removed.is_empty() => {
                    let (data, pixels) = removed.swap_remove(random.below(removed.len()));
                    let entry = (data.name.clone(), data.opacity, pixels);
                    let at = random.below(model.len() + 1);
                    document.insert_layer_data(at, data)?;
                    model.insert(at, entry);
                }
                4 => snapshots.push((document.snapshot()?, model.clone())),
                5 if !snapshots.is_empty() => {
                    // Editing a snapshot leaves the document alone.
                    let index = random.below(snapshots.len());
                    let (snapshot, kept) = &mut snapshots[index];
                    let layer = random.below(kept.len());
                    let color = random.color();
                    snapshot.set_pixel(layer, 2, 3, color)?;
                    kept[layer].2[(3 * SIZE.0 + 2) as usize] = color;
                }
                6 => {
                    let color = random.color();
                    document.fill_layer(layer, color)?;
                    model[layer].2.fill(color);
                }
                7 if model.len() > 1 => {
                    let upper = 1 + random.below(model.len() - 1);
                    let (top, bottom) = document.merge_layer_down(upper)?;
                    assert_eq!(&top.pixels[..], &model[upper].2[..]);
                    assert_eq!(&bottom.pixels[..], &model[upper - 1].2[..]);
                    model = observe(&document);
                    let kept = bottom.pixels.to_vec();
                    removed.push((bottom, kept));
                }
                8 => {
                    let data = document.clone_layer_data(layer)?;
                    removed.push((data, model[layer].2.clone()));
                }
                9 => {
                    let data = document.clone_layer_data(layer)?;
                    let target = random.below(model.len());
                    document.replace_layer_data(target, data)?;
                    let copy = model[layer].clone();
                    model[target] = copy;
                }
                10 => {
                    document.set_layer_blend_mode(layer, BlendMode::Normal)?;
                    let to = random.below(model.len());
                    document.move_layer(layer, to)?;
                    let entry = model.remove(layer);
                    model.insert(to, entry);
                }
                _ => {
                    let (x, y) = (random.below(SIZE.0 as usize), random.below(SIZE.1 as usize));
                    let color = random.color();
                    document.set_pixel(layer, x as u32, y as u32, color)?;
                    model[layer].2[y * SIZE.0 as usize + x] = color;
                }
            }
            assert_eq!(observe(&document), model, "seed {seed} step {step}");
        }
        for (snapshot, kept) in &snapshots {
            assert_eq!(&observe(snapshot), kept, "seed {seed}");
        }
        for (data, kept) in &removed {
            assert_eq!(&data.pixels[..], &kept[..], "seed {seed}");
        }
    }
    Ok(())
}
