//! Cutting with partly covered pixels and pasting the piece back at its place
//! gives the picture from before the cut.

use std::io;

use openpaintr_core::{BlendMode, Document, LayerProps, Pixel};
use openpaintr_engine::{
    editor::Editor,
    geometry::{Affine, Resampling},
    selection::Selection,
};

const SIZE: (u32, u32) = (16, 12);

/// Every coverage from none to full, along the rows.
fn soft() -> io::Result<Selection> {
    Selection::from_coverage(SIZE, |(x, y)| ((x + y * SIZE.0) * 255 / 191) as u8)
}

fn editor(alpha: u8) -> io::Result<Editor> {
    let pixels = (0..SIZE.0 * SIZE.1)
        .map(|i| Pixel([i as u8, 255 - i as u8, 90, alpha]))
        .collect();
    let document = Document::from_pixels(SIZE.0, SIZE.1, pixels, None)?;
    let mut editor = Editor::new(document);
    editor.selection = Some(soft()?);
    Ok(editor)
}

fn identity() -> Affine {
    Affine::centered(SIZE)
}

#[test]
fn a_new_layer_restores_the_picture_in_merge_mode() -> io::Result<()> {
    for alpha in [255, 200, 1] {
        let mut editor = editor(alpha)?;
        let before = editor.document.composite()?;
        assert!(editor.has_soft_selection());
        let piece = editor.copy_image(false)?;
        editor.cut_image()?;
        let cut = editor.document.layer_revision(0);
        let holed = editor.document.composite()?;
        assert_ne!(holed, before);

        assert!(editor.paste_cut_into_new_layer(piece, cut)?, "{alpha}");
        // Under the layer cut from, a hidden one keeps the edge.
        assert_eq!(editor.document.layer_count(), 3);
        assert_eq!(editor.selected, 2);
        assert_eq!(editor.document.layer_blend_mode(2), Some(BlendMode::Merge));
        assert!(!editor.document.layer_meta(0).expect("edge").visible);
        assert_eq!(editor.document.composite()?, before, "{alpha}");
        // Almost transparent pixels round alike in both modes.
        if alpha > 1 {
            shown_in_normal(&editor.document, &before, if alpha == 255 { 0 } else { 2 })?;
        }
        editor.undo()?;
        assert_eq!(editor.document.composite()?, holed);
        editor.redo()?;
        assert_eq!(editor.document.composite()?, before);
        assert_eq!(editor.document.layer_count(), 3);
        editor.merge_layer_down(2)?;
        assert_eq!(editor.document.layer_pixels(1), Some(&before[..]));
    }
    Ok(())
}

/// As a program without the Merge mode shows the document once the edge is
/// shown: within `off` levels of `before`.
fn shown_in_normal(document: &Document, before: &[Pixel], off: u8) -> io::Result<()> {
    let mut other = document.snapshot()?;
    other.set_layer_blend_mode(2, BlendMode::Normal)?;
    assert_ne!(other.composite()?, before, "the halo, with the edge hidden");
    other.set_layer_properties(
        0,
        LayerProps {
            visible: true,
            opacity: 255,
        },
    )?;
    for (found, wanted) in other.composite()?.iter().zip(before) {
        for (a, b) in found.0.iter().zip(wanted.0) {
            assert!(a.abs_diff(b) <= off, "{found:?} {wanted:?}");
        }
    }
    Ok(())
}

#[test]
fn pasting_into_an_empty_layer_or_back_into_the_same_one_restores_it() -> io::Result<()> {
    for same_layer in [false, true] {
        let mut editor = editor(255)?;
        let before = editor.document.composite()?;
        let piece = editor.copy_image(false)?;
        editor.cut_image()?;
        let cut = editor.document.layer_revision(0);
        if !same_layer {
            editor.add_layer()?;
        }
        let holed = editor.document.composite()?;
        editor.restore_cut(&piece, cut);
        let layer = editor.selected;
        let preview = editor.preview_floating(&piece, identity(), Resampling::Bilinear)?;
        let blend = editor.floating_blend(&piece, identity());
        assert_eq!(blend, (!same_layer).then_some(BlendMode::Merge));

        editor.commit_floating(&piece, identity(), Resampling::Bilinear)?;
        // A layer pasted into moves up by the edge added under the source.
        let committed = editor.selected;
        assert_eq!(committed, layer + usize::from(!same_layer));
        assert_eq!(
            editor.document.layer_count(),
            if same_layer { 1 } else { 3 }
        );
        assert_eq!(editor.document.layer_pixels(committed), Some(&preview[..]));
        assert_eq!(editor.document.composite()?, before, "{same_layer}");
        editor.undo()?;
        assert_eq!(editor.document.composite()?, holed);
        assert_eq!(
            editor.document.layer_blend_mode(layer),
            Some(BlendMode::Normal)
        );
        editor.redo()?;
        assert_eq!(editor.document.composite()?, before);
    }
    Ok(())
}

#[test]
fn nothing_changes_where_merge_would_not_restore_the_picture() -> io::Result<()> {
    // Without the mark of a cut, such as after Copy.
    let mut copied = editor(255)?;
    let piece = copied.copy_image(false)?;
    assert!(!copied.paste_cut_into_new_layer(piece, None)?);

    // The layer cut from changed since.
    let mut changed = editor(255)?;
    let piece = changed.copy_image(false)?;
    changed.cut_image()?;
    let cut = changed.document.layer_revision(0);
    changed.document.set_pixel(0, 0, 0, Pixel([1, 2, 3, 255]))?;
    assert!(!changed.paste_cut_into_new_layer(piece, cut)?);

    // Something shows under the hole, or between it and the piece.
    for below in [true, false] {
        let mut layered = editor(255)?;
        if below {
            layered.document.insert_blank_layer(0, "Under")?;
            layered.document.fill_layer(0, Pixel([9, 9, 9, 255]))?;
            layered.selected = 1;
        } else {
            layered.document.add_layer("Between")?;
            layered.document.fill_layer(1, Pixel([9, 9, 9, 255]))?;
        }
        let source = layered.selected;
        let piece = layered.copy_image(false)?;
        layered.cut_image()?;
        let cut = layered.document.layer_revision(source);
        assert!(!layered.paste_cut_into_new_layer(piece, cut)?, "{below}");
    }

    // Moved before it is committed.
    let mut moved = editor(255)?;
    let piece = moved.copy_image(false)?;
    moved.cut_image()?;
    let cut = moved.document.layer_revision(0);
    moved.add_layer()?;
    moved.restore_cut(&piece, cut);
    let mut shifted = identity();
    shifted.shift = (1.0, 0.0);
    assert_eq!(moved.floating_blend(&piece, shifted), None);
    moved.commit_floating(&piece, shifted, Resampling::Bilinear)?;
    assert_eq!(moved.document.layer_blend_mode(1), Some(BlendMode::Normal));
    Ok(())
}

#[test]
fn a_selection_without_partly_covered_pixels_is_not_soft() -> io::Result<()> {
    let mut editor = editor(255)?;
    editor.selection = Some(Selection::from_coverage(
        SIZE,
        |(x, _)| {
            if x < 4 { 255 } else { 0 }
        },
    )?);
    assert!(!editor.has_soft_selection());
    Ok(())
}
