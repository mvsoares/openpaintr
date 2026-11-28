//! Snapshots, duplicated layers, and empty layers share pixel buffers until one
//! of them is written.

use std::io;

use openpaintr_core::{Document, Pixel};

/// Where each layer's pixels are, to tell buffers apart.
fn buffers(document: &Document) -> Vec<*const Pixel> {
    (0..document.layer_count())
        .map(|layer| document.layer_pixels(layer).expect("layer").as_ptr())
        .collect()
}

fn distinct(document: &Document) -> usize {
    let mut found = buffers(document);
    found.sort();
    found.dedup();
    found.len()
}

const RED: Pixel = Pixel([200, 0, 0, 255]);

#[test]
fn empty_layers_share_one_buffer_until_painted() -> io::Result<()> {
    let mut document = Document::new(40, 30)?;
    for _ in 0..6 {
        document.add_layer("Empty")?;
    }
    assert_eq!(distinct(&document), 1);
    document.set_pixel(3, 1, 1, RED)?;
    assert_eq!(distinct(&document), 2);
    document.add_layer("After")?;
    assert_eq!(distinct(&document), 2);
    assert_eq!(document.pixel(0, 1, 1), Some(Pixel::default()));

    // They stay shared through a change of size.
    let resized = document.remap(50, 20, |_, _, _| Pixel::default())?;
    // The painted layer is no longer known to be empty.
    assert_eq!(distinct(&resized), 2);
    Ok(())
}

#[test]
fn duplicates_and_snapshots_share_until_written() -> io::Result<()> {
    let mut document = Document::new(40, 30)?;
    document.set_pixel(0, 2, 2, RED)?;
    let copy = document.duplicate_layer(0)?;
    assert_eq!(distinct(&document), 1);

    let snapshot = document.snapshot()?;
    assert_eq!(buffers(&snapshot), buffers(&document));

    // Preparing to write copies the buffer, keeping contents and revision.
    let revision = document.layer_revision(copy);
    document.make_layer_writable(copy)?;
    assert_eq!(distinct(&document), 2);
    assert_eq!(document.layer_revision(copy), revision);
    assert_eq!(document.layer_pixels(copy), snapshot.layer_pixels(copy));

    // The original still shares with the snapshot, and is copied when written.
    assert_eq!(buffers(&document)[0], buffers(&snapshot)[0]);
    document.set_pixel(0, 5, 5, RED)?;
    assert_ne!(buffers(&document)[0], buffers(&snapshot)[0]);
    assert_eq!(snapshot.pixel(0, 5, 5), Some(Pixel::default()));

    // A buffer of one's own is written in place.
    let own = buffers(&document)[0];
    document.set_pixel(0, 6, 6, RED)?;
    assert_eq!(buffers(&document)[0], own);
    Ok(())
}
