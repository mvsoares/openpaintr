//! Colors painted through coverage masks onto regions of the canvas.

use std::io;

use openpaintr_core::{Pixel, try_vec_with_capacity};

use super::{
    selection::{Bounds, Point, Selection},
    tolerance::{self, StrokeBlend},
    vector_tools::CoverageMask,
};

/// A color painted through a coverage mask.
pub struct Paint<'a> {
    pub coverage: CoverageMask<u8>,
    pub color: Box<dyn Fn(Point) -> Pixel + 'a>,
    pub blend: StrokeBlend,
}

pub fn whole(size: Point) -> Bounds {
    ((0, 0), (size.0 - 1, size.1 - 1))
}

pub fn union(a: Option<Bounds>, b: Option<Bounds>) -> Option<Bounds> {
    match (a, b) {
        (Some((a_min, a_max)), Some((b_min, b_max))) => Some((
            (a_min.0.min(b_min.0), a_min.1.min(b_min.1)),
            (a_max.0.max(b_max.0), a_max.1.max(b_max.1)),
        )),
        (a, b) => a.or(b),
    }
}

/// A copy of `area` of a layer.
pub fn crop(layer: &[Pixel], size: Point, (min, max): Bounds) -> io::Result<Vec<Pixel>> {
    let width = (max.0 - min.0 + 1) as usize;
    let mut out = try_vec_with_capacity(width * (max.1 - min.1 + 1) as usize)?;
    for y in min.1..=max.1 {
        let start = y as usize * size.0 as usize + min.0 as usize;
        out.extend_from_slice(&layer[start..start + width]);
    }
    Ok(out)
}

/// Applies `paints` in order to `pixels`, which hold `area` of the canvas.
pub fn apply(pixels: &mut [Pixel], area: Bounds, selection: Option<&Selection>, paints: &[Paint]) {
    for paint in paints {
        tolerance::blend_coverage_into(
            pixels,
            area,
            selection,
            paint.coverage.pixels(),
            paint.blend,
            &paint.color,
        );
    }
}
