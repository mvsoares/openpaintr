//! Pasting back what was cut with partly covered pixels, without the halo.
//!
//! Cut leaves part of such a pixel behind and takes the rest. The two add to the
//! opacity it had, which Normal does not restore and Merge does. Merge is used
//! only where that gives the picture from before the cut: at the place of the
//! cut, with the layer cut from unchanged.

use openpaintr_core::{BlendMode, Document};

use super::{floating::Image, selection::Point, selection::Selection};

/// Whether `selection` covers some pixels in part.
pub(crate) fn is_soft(selection: &Selection, size: Point) -> bool {
    let bounds = if selection.inverted {
        Some(((0, 0), (size.0 - 1, size.1 - 1)))
    } else {
        selection.bounds(size)
    };
    bounds.is_some_and(|(min, max)| {
        (min.1..=max.1)
            .any(|y| (min.0..=max.0).any(|x| !matches!(selection.coverage_u8((x, y)), 0 | 255)))
    })
}

/// Whether `layer` shows nothing where `image` has something.
fn clear_under(document: &Document, layer: usize, image: &Image) -> bool {
    let Some(meta) = document.layer_meta(layer) else {
        return false;
    };
    if !meta.visible || meta.opacity == 0 {
        return true;
    }
    let width = image.size.0 as usize;
    image.pixels.iter().enumerate().all(|(index, pixel)| {
        let x = image.origin.0 + (index % width) as u32;
        let y = image.origin.1 + (index / width) as u32;
        pixel.0[3] == 0
            || document
                .pixel(layer, x, y)
                .is_none_or(|under| under.0[3] == 0)
    })
}

/// The layer whose state is the one `stamp` names, as the cut left it.
pub(crate) fn source(document: &Document, stamp: u64) -> Option<usize> {
    (0..document.layer_count()).find(|&index| document.layer_revision(index) == Some(stamp))
}

/// Whether `image`, cut from the layer `stamp` names, restores the picture as a
/// Merge layer at `target`, which is empty or about to be added. Nothing may
/// show under the hole, nor between it and the piece.
pub(crate) fn merges_at(document: &Document, stamp: u64, image: &Image, target: usize) -> bool {
    let Some(source) = source(document, stamp).filter(|&source| source < target) else {
        return false;
    };
    let plain = |layer| {
        document.layer_meta(layer).is_some_and(|meta| {
            meta.visible && meta.opacity == 255 && meta.blend == BlendMode::Normal
        })
    };
    plain(source)
        && (target == document.layer_count() || plain(target))
        && (0..target)
            .filter(|&layer| layer != source)
            .all(|layer| clear_under(document, layer, image))
}
