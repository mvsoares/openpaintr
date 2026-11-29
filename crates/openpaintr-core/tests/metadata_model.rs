//! A document's metadata follows it through copies and geometry changes, and
//! what is set is held to limits.

use std::{io, ptr};

use openpaintr_core::{
    Block, BlockFormat, BlockPlace, Document, MAX_BLOCKS, MAX_METADATA_BLOCK, MAX_METADATA_BYTES,
    Metadata, Pixel, Resolution, ResolutionUnit,
};

fn block(bytes: usize) -> Block {
    Block {
        format: BlockFormat::Jpeg,
        kind: 0xfe,
        place: BlockPlace::Before,
        data: vec![6; bytes],
    }
}

fn sample() -> Metadata {
    Metadata {
        resolution: Resolution {
            unit: ResolutionUnit::Centimeter,
            x: 118.0,
            y: 59.0,
        },
        color_profile: vec![1; 600],
        exif: vec![2; 300],
        xmp: vec![3; 200],
        iptc: vec![4; 7],
        photoshop: vec![5; 6],
        blocks: vec![block(13)],
    }
}

#[test]
fn copies_and_geometry_changes_share_the_metadata() -> io::Result<()> {
    let mut document = Document::new(4, 3)?;
    assert_eq!(*document.metadata(), Metadata::default());
    document.set_metadata(sample())?;
    assert_eq!(document.metadata().bytes(), 600 + 300 + 200 + 7 + 6 + 13);
    assert_eq!(document.resolution_dpi(), (118.0 * 2.54, 59.0 * 2.54));

    let layer = document.clone_layer_data(0)?;
    for copy in [
        document.snapshot()?,
        document.flattened()?,
        document.remap(2, 2, |_, _, _| Pixel::default())?,
        document.with_only_layer(layer)?,
    ] {
        assert!(ptr::eq(copy.metadata(), document.metadata()));
    }
    Ok(())
}

#[test]
fn oversized_metadata_is_refused_and_changes_nothing() -> io::Result<()> {
    let mut document = Document::new(1, 1)?;
    document.set_metadata(sample())?;
    let third = vec![0; MAX_METADATA_BYTES / 3 + 1];
    for metadata in [
        Metadata {
            exif: vec![0; MAX_METADATA_BLOCK + 1],
            ..Metadata::default()
        },
        Metadata {
            color_profile: third.clone(),
            exif: third.clone(),
            xmp: third,
            ..Metadata::default()
        },
        Metadata {
            blocks: vec![block(0); MAX_BLOCKS + 1],
            ..Metadata::default()
        },
    ] {
        let error = document.set_metadata(metadata).expect_err("too large");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            error.to_string(),
            "The file's metadata exceeds the size limit."
        );
        assert_eq!(*document.metadata(), sample());
    }
    Ok(())
}

#[test]
fn the_picture_of_a_file_is_known_until_it_changes() -> io::Result<()> {
    let mut document = Document::new(2, 2)?;
    assert!(!document.has_source_picture());
    document.mark_source_picture();
    assert!(document.has_source_picture());
    assert!(document.snapshot()?.has_source_picture());
    assert!(!document.flattened()?.has_source_picture());
    // Naming the layer, or making its pixels writable, changes nothing.
    document.set_layer_name(0, "Photo")?;
    document.make_layer_writable(0)?;
    assert!(document.has_source_picture());

    let mut painted = document.snapshot()?;
    painted.set_pixel(0, 0, 0, Pixel([1, 2, 3, 255]))?;
    assert!(!painted.has_source_picture());
    document.add_layer("Over")?;
    assert!(!document.has_source_picture());
    document.remove_layer(1)?;
    assert!(document.has_source_picture());
    Ok(())
}

#[test]
fn pdn_files_keep_all_of_the_metadata() -> io::Result<()> {
    let mut document = Document::new(3, 2)?;
    let mut metadata = sample();
    // Larger than the pictures that follow phone photographs.
    metadata.blocks.push(Block {
        format: BlockFormat::Png,
        kind: u32::from_be_bytes(*b"prVt"),
        place: BlockPlace::After,
        data: (0..3_000_000u32).map(|value| value as u8).collect(),
    });
    metadata.blocks.push(Block {
        place: BlockPlace::Trailer,
        ..block(0)
    });
    document.set_metadata(metadata.clone())?;
    for source in [true, false] {
        if source {
            document.mark_source_picture();
        } else {
            document.set_pixel(0, 0, 0, Pixel([1, 2, 3, 255]))?;
        }
        let mut file = Vec::new();
        document.write_pdn(&mut file)?;
        let read = Document::read_pdn(&file[..])?;
        assert_eq!(*read.metadata(), metadata);
        assert_eq!(read.has_source_picture(), source);
        assert!(!read.has_unread_pdn_items());
        // Saved again, nothing is added twice: after the first time, which
        // orders the items as read, files stay the same.
        let mut again = Vec::new();
        read.write_pdn(&mut again)?;
        assert_eq!(again.len(), file.len());
        let read = Document::read_pdn(&again[..])?;
        assert_eq!(*read.metadata(), metadata);
        let mut third = Vec::new();
        read.write_pdn(&mut third)?;
        assert_eq!(third, again);
    }
    Ok(())
}
