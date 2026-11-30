//! OpenPaintR's own adjustments, the first provider of the registry.

use std::{io, sync::Arc};

use openpaintr_core::Pixel;

use super::{
    host::{OperationContext, TileView},
    registry::{
        DefaultShortcuts, DialogKind, Operation, OperationDescriptor, OperationId, OperationKind,
        OperationProvider,
    },
    schema::{ParamBag, UiSchema},
};

/// The native adjustments, in Paint.NET 5.2's menu order.
pub struct Adjustments;

impl OperationProvider for Adjustments {
    fn entries(&self) -> Vec<Arc<dyn Operation>> {
        vec![
            Arc::new(PixelMap::new(
                "openpaintr.invert_alpha",
                "invert-alpha",
                "adjustments.invert_alpha",
                (&["Ctrl+Alt+I"], &[]),
                invert_alpha,
            )),
            Arc::new(PixelMap::new(
                "openpaintr.invert_colors",
                "invert-colors",
                "adjustments.invert_colors",
                (&["Ctrl+Shift+I"], &["Ctrl+I"]),
                invert_colors,
            )),
        ]
    }
}

/// Inverts red, green, and blue, keeping alpha.
pub fn invert_colors(Pixel([r, g, b, a]): Pixel) -> Pixel {
    Pixel([255 - r, 255 - g, 255 - b, a])
}

/// Inverts alpha, keeping the color.
pub fn invert_alpha(Pixel([r, g, b, a]): Pixel) -> Pixel {
    Pixel([r, g, b, 255 - a])
}

/// An adjustment without parameters that maps each pixel on its own. Generic,
/// so that the map is inlined into the loop over the tile.
struct PixelMap<M> {
    descriptor: OperationDescriptor,
    schema: UiSchema,
    map: M,
}

impl<M: Fn(Pixel) -> Pixel + Send + Sync> PixelMap<M> {
    fn new(
        id: &'static str,
        label_key: &'static str,
        action: &'static str,
        (paint_net, adobe): (&[&'static str], &[&'static str]),
        map: M,
    ) -> Self {
        Self {
            descriptor: OperationDescriptor {
                id: OperationId::native(id),
                label_key,
                kind: OperationKind::Adjustment,
                category_key: None,
                shortcut_action: Some(action.into()),
                shortcuts: DefaultShortcuts {
                    paint_net: paint_net.iter().map(|&key| key.into()).collect(),
                    adobe: adobe.iter().map(|&key| key.into()).collect(),
                },
                dialog: DialogKind::None,
                supports_repeat: true,
            },
            schema: UiSchema::default(),
            map,
        }
    }
}

impl<M: Fn(Pixel) -> Pixel + Send + Sync> Operation for PixelMap<M> {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn schema(&self) -> &UiSchema {
        &self.schema
    }

    fn render_tile(
        &self,
        _: &OperationContext,
        _: &ParamBag,
        _: Option<&[u8]>,
        src: &TileView<'_>,
        out: &mut [Pixel],
    ) -> io::Result<()> {
        for (out, &pixel) in out.iter_mut().zip(src.pixels) {
            *out = (self.map)(pixel);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use openpaintr_core::{CancelToken, Document};

    use super::*;
    use crate::{
        editor::Editor,
        operations::{host::apply_to_editor, registry::Registry},
        selection::{Selection, Shape},
    };

    #[test]
    fn inversions_change_only_their_channels_and_undo_themselves() {
        let pixel = Pixel([10, 200, 77, 128]);
        assert_eq!(invert_colors(pixel), Pixel([245, 55, 178, 128]));
        assert_eq!(invert_alpha(pixel), Pixel([10, 200, 77, 127]));
        assert_eq!(invert_colors(invert_colors(pixel)), pixel);
        assert_eq!(invert_alpha(invert_alpha(pixel)), pixel);
    }

    #[test]
    fn invert_colors_applies_inside_the_selection_as_one_undoable_entry() -> io::Result<()> {
        let mut document = Document::new(8, 8)?;
        let red = Pixel([255, 0, 0, 255]);
        document.layer_pixels_mut(0)?.fill(red);
        let mut editor = Editor::new(document);
        editor.selection = Some(Selection::new(Shape::Rectangle, (2, 2), (4, 4)));
        let registry = Registry::builtin();
        let entry = registry
            .get("openpaintr.invert_colors")
            .expect("registered");
        apply_to_editor(
            &mut editor,
            entry.as_ref(),
            (red, red, 0),
            &ParamBag::new(),
            &CancelToken::default(),
        )?;
        let pixels = editor.active_pixels()?;
        assert_eq!(pixels[3 * 8 + 3], Pixel([0, 255, 255, 255]));
        assert_eq!(pixels[0], red);
        assert_eq!(editor.history().collect::<Vec<_>>(), ["invert-colors"]);
        editor.undo()?;
        assert!(editor.active_pixels()?.iter().all(|&pixel| pixel == red));
        Ok(())
    }

    #[test]
    fn invert_alpha_twice_restores_the_color_of_transparent_pixels() -> io::Result<()> {
        let mut document = Document::new(3, 2)?;
        let pixels = [Pixel([9, 80, 200, 255]), Pixel([30, 40, 50, 0])];
        document.layer_pixels_mut(0)?[..2].copy_from_slice(&pixels);
        let mut editor = Editor::new(document);
        let registry = Registry::builtin();
        let entry = registry.get("openpaintr.invert_alpha").expect("registered");
        for _ in 0..2 {
            apply_to_editor(
                &mut editor,
                entry.as_ref(),
                (Pixel::default(), Pixel::default(), 0),
                &ParamBag::new(),
                &CancelToken::default(),
            )?;
        }
        assert_eq!(editor.active_pixels()?[..2], pixels);
        Ok(())
    }
}
