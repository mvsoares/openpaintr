//! The canvas while a session previews a change to the active layer: only the
//! region that can differ from the previous frame is rendered, composited, and
//! uploaded.

use super::engine_messages::{MISSING_ACTIVE_LAYER, failed};
use std::io;

use openpaintr_core::{CompositeCache, Pixel, try_vec_with_capacity};

use super::{
    app_settings::GlobalSettings,
    editor::Editor,
    geometry::Area,
    selection::{Bounds, Point, Selection},
    session::ActiveSession,
    text_tool::FontCatalog,
    tolerance::{self, StrokeBlend},
    transform::TransformTarget,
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

/// What a previewed layer holds outside the content of the preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backdrop {
    /// The layer as it is.
    Layer,
    Transparent,
}

/// What the texture shows.
struct Shown {
    size: Point,
    layer: usize,
    /// The stamps of all layers.
    revisions: Vec<u64>,
    backdrop: Backdrop,
    content: Option<Bounds>,
}

/// A region of the canvas ready to upload; `pixels` are its composite.
pub struct Frame {
    pub region: Bounds,
    pub pixels: Vec<Pixel>,
}

#[derive(Default)]
pub struct PreviewState {
    cache: CompositeCache,
    shown: Option<Shown>,
}

impl PreviewState {
    /// Forgets the previous frame and releases the cached layers.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Renders what changed since the previous frame, or the whole canvas if
    /// the texture holds no preview frame of this document state. `None` means
    /// the texture is already up to date.
    pub fn render(
        &mut self,
        editor: &Editor,
        session: &mut ActiveSession,
        fonts: &mut FontCatalog,
        settings: GlobalSettings,
    ) -> io::Result<Option<Frame>> {
        let size = editor.document.dimensions();
        let layer = editor.selected;
        let source = editor
            .document
            .layer_pixels(layer)
            .ok_or_else(|| failed(MISSING_ACTIVE_LAYER))?;
        let selection = editor.selection.as_ref();
        let revisions: Vec<u64> = (0..editor.document.layer_count())
            .filter_map(|index| editor.document.layer_revision(index))
            .collect();
        let previous = self.shown.take().filter(|shown| {
            shown.size == size && shown.layer == layer && shown.revisions == revisions
        });
        // The region to render: the content now and in the previous frame.
        let region_of = |backdrop: Backdrop, content: Option<Bounds>| match &previous {
            Some(shown) if shown.backdrop == backdrop => union(shown.content, content),
            _ => Some(whole(size)),
        };

        let (backdrop, content, region, pixels) = match session {
            ActiveSession::Transform(transform) => {
                let selected = transform.target == TransformTarget::Pixels;
                let plan = match &transform.floating {
                    Some(floating) => {
                        let area = Area::new(floating.origin, floating.size);
                        let content = editor.destination_bounds(transform.affine, area);
                        (Backdrop::Layer, content)
                    }
                    None => match selection.filter(|_| selected) {
                        Some(selection) => {
                            // The moved pixels and the hole they leave.
                            let source = selection.coverage_area(size);
                            let moved = source.and_then(|(min, max)| {
                                let area = Area::new(min, (max.0 - min.0 + 1, max.1 - min.1 + 1));
                                editor.destination_bounds(transform.affine, area)
                            });
                            (Backdrop::Layer, union(source, moved))
                        }
                        None => {
                            let area = Area::new((0, 0), size);
                            let content = editor.destination_bounds(transform.affine, area);
                            (Backdrop::Transparent, content)
                        }
                    },
                };
                let (backdrop, content) = plan;
                let region = region_of(backdrop, content);
                let pixels = match region {
                    Some(region) => Some(match &transform.floating {
                        Some(floating) => editor.preview_floating_region(
                            floating,
                            transform.affine,
                            transform.method,
                            region,
                        )?,
                        None => editor.transform_region(
                            transform.affine,
                            transform.method,
                            selected,
                            transform.clone_source,
                            region,
                        )?,
                    }),
                    None => None,
                };
                (backdrop, content, region, pixels)
            }
            // A gradient covers the whole canvas, or the whole selection.
            ActiveSession::Gradient(gradient) => {
                let content = Some(whole(size));
                let pixels = gradient.render_preview(source, size, selection);
                (Backdrop::Layer, content, content, Some(pixels))
            }
            session => {
                let paints = session.paints(fonts, size, settings);
                let content = paints
                    .iter()
                    .fold(None, |all, paint| union(all, paint.coverage.bounds()));
                let region = region_of(Backdrop::Layer, content);
                let pixels = match region {
                    Some(region) => {
                        let mut pixels = crop(source, size, region)?;
                        apply(&mut pixels, region, selection, &paints);
                        Some(pixels)
                    }
                    None => None,
                };
                (Backdrop::Layer, content, region, pixels)
            }
        };

        let frame = match (region, pixels) {
            (Some(region), Some(pixels)) => Some(Frame {
                region,
                pixels: editor.document.composite_with_override(
                    region.0,
                    region.1,
                    layer,
                    &pixels,
                    &mut self.cache,
                )?,
            }),
            _ => None,
        };
        self.shown = Some(Shown {
            size,
            layer,
            revisions,
            backdrop,
            content,
        });
        Ok(frame)
    }
}
