//! Metadata of malformed or unusual files: reading it ends, saving it does not
//! fail, and what a format cannot keep is kept elsewhere or reported.

use std::io::{self, Cursor};

use openpaintr_codecs::{CancelToken, Codec, Decoded, Job, Loss, Options, Registry};
use openpaintr_core::{
    Document, MAX_BLOCKS, MAX_METADATA_BLOCK, MAX_METADATA_BYTES, Metadata, Pixel,
    exif::{EXIF_DIRECTORY, Field, Tiff, Tree},
};

const JPEG: &str = "openpaintr.jpeg";
const PNG: &str = "openpaintr.png";
const TIFF: &str = "openpaintr.tiff";
const PDN: &str = "openpaintr.pdn";

fn codec(id: &str) -> std::sync::Arc<dyn Codec> {
    Registry::builtin().shared(id).expect("built in")
}

fn read(id: &str, bytes: &[u8]) -> io::Result<Decoded> {
    let cancel = CancelToken::new();
    codec(id).decode(&mut Cursor::new(bytes), &Job::new(&cancel))
}

fn write(id: &str, document: &Document) -> io::Result<Vec<u8>> {
    let cancel = CancelToken::new();
    let codec = codec(id);
    let options = Options::defaults(codec.options());
    let mut bytes = Vec::new();
    codec.encode(document, &options, &mut bytes, &Job::new(&cancel))?;
    Ok(bytes)
}

fn losses(id: &str, document: &Document) -> Vec<Loss> {
    let codec = codec(id);
    codec.losses(document, &Options::defaults(codec.options()))
}

fn contains(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|window| window == part)
}

fn with(metadata: Metadata) -> io::Result<Document> {
    let mut document = Document::new(2, 2)?;
    document.set_metadata(metadata)?;
    Ok(document)
}

fn field(tag: u16, kind: u16, value: &[u8]) -> Field {
    Field {
        tag,
        kind,
        count: value.len() as u32,
        value: value.to_vec(),
    }
}

/// A JPEG file with the segments `segments` after its first marker.
fn jpeg(segments: &[(u8, Vec<u8>)]) -> io::Result<Vec<u8>> {
    let plain = write(JPEG, &Document::new(2, 2)?)?;
    let mut file = plain[..2].to_vec();
    for (marker, payload) in segments {
        file.extend_from_slice(&[0xff, *marker]);
        file.extend_from_slice(&(payload.len() as u16 + 2).to_be_bytes());
        file.extend_from_slice(payload);
    }
    file.extend_from_slice(&plain[2..]);
    Ok(file)
}

#[test]
fn directories_that_point_to_themselves_end() {
    // Every entry of the one directory points back to it, as each of the kinds
    // of sub-directory.
    let mut block = b"II*\0\x08\0\0\0\x00\x10".to_vec();
    for index in 0..4096u16 {
        let tag: u16 = [34665, 34853, 40965][usize::from(index) % 3];
        block.extend_from_slice(&tag.to_le_bytes());
        block.extend_from_slice(&[4, 0, 1, 0, 0, 0, 8, 0, 0, 0]);
    }
    block.extend_from_slice(&[0; 4]);
    let tiff = Tiff::new(&block).expect("header");
    let tree = Tree::read(tiff, 8, &|_| false).expect("tree");
    assert_eq!(tree.children.len(), 3);
}

#[test]
fn a_short_table_of_pictures_is_carried_as_it_is() -> io::Result<()> {
    // One entry, of four bytes, where sixteen describe a picture.
    let table = b"MPF\0II*\0\x08\0\0\0\x01\0\x02\xb0\x07\0\x04\0\0\0abcd\0\0\0\0".to_vec();
    let file = jpeg(&[(0xe2, table.clone())])?;
    let document = read(JPEG, &file)?.document;
    assert!(contains(&write(JPEG, &document)?, &table));
    Ok(())
}

#[test]
fn blocks_past_the_limit_are_left_out_and_reported() -> io::Result<()> {
    let segments = vec![(0xe5, b"x".to_vec()); MAX_BLOCKS + 100];
    let read_jpeg = read(JPEG, &jpeg(&segments)?)?;

    let plain = write(PNG, &Document::new(2, 2)?)?;
    // After the signature and the header chunk.
    let mut png = plain[..33].to_vec();
    for _ in 0..MAX_BLOCKS + 100 {
        // An empty chunk that is safe to copy, with its checksum unchecked.
        png.extend_from_slice(b"\0\0\0\0prVt\0\0\0\0");
    }
    png.extend_from_slice(&plain[33..]);
    let read_png = read(PNG, &png)?;

    for found in [read_jpeg, read_png] {
        assert_eq!(found.document.metadata().blocks.len(), MAX_BLOCKS);
        assert!(found.losses.contains(&Loss::MetadataDiscarded));
    }
    Ok(())
}

#[test]
fn packets_inside_an_exif_block_reach_tiff_files() -> io::Result<()> {
    let tree = Tree {
        fields: vec![
            field(700, 1, b"<x:xmpmeta/>"),
            field(33723, 7, b"\x1c\x02\x78\0\x02hi"),
            field(34377, 1, b"8BIM\x04\x0b\0\0\0\0\0\0"),
        ],
        children: Vec::new(),
    };
    let metadata = Metadata {
        exif: tree.to_block(),
        ..Metadata::default()
    };
    let document = with(metadata.clone())?;
    assert!(!losses(TIFF, &document).contains(&Loss::Metadata));
    let read = read(TIFF, &write(TIFF, &document)?)?.document;
    assert_eq!(read.metadata().xmp, b"<x:xmpmeta/>");
    assert_eq!(read.metadata().iptc, tree.fields[1].value);
    assert_eq!(read.metadata().photoshop, tree.fields[2].value);

    // Beside another packet of the same kind, or holding a profile, the block's
    // cannot go in, and that is said.
    let other = with(Metadata {
        xmp: b"<other/>".to_vec(),
        ..metadata
    })?;
    assert!(losses(TIFF, &other).contains(&Loss::Metadata));
    let profile = with(Metadata {
        exif: Tree {
            fields: vec![field(34675, 7, b"profile bytes")],
            children: Vec::new(),
        }
        .to_block(),
        ..Metadata::default()
    })?;
    assert!(losses(TIFF, &profile).contains(&Loss::Metadata));
    Ok(())
}

#[test]
fn iptc_records_beside_photoshop_resources_reach_jpeg_files() -> io::Result<()> {
    let records = b"\x1c\x02\x78\0\x05hello".to_vec();
    // A resource of another number.
    let resources = b"8BIM\x04\x0b\0\0\0\0\0\x02ab".to_vec();
    let document = with(Metadata {
        iptc: records.clone(),
        photoshop: resources.clone(),
        ..Metadata::default()
    })?;
    assert!(!losses(JPEG, &document).contains(&Loss::Metadata));
    let saved = read(JPEG, &write(JPEG, &document)?)?.document;
    assert!(saved.metadata().photoshop.starts_with(&resources));
    assert!(contains(&saved.metadata().photoshop, &records));
    // Held there already, nothing is added or lost.
    assert!(!losses(JPEG, &saved).contains(&Loss::Metadata));
    let both = with(Metadata {
        iptc: records,
        ..saved.metadata().clone()
    })?;
    assert!(!losses(JPEG, &both).contains(&Loss::Metadata));
    assert_eq!(
        read(JPEG, &write(JPEG, &both)?)?
            .document
            .metadata()
            .photoshop,
        saved.metadata().photoshop
    );

    // Resources holding other records leave no place for these.
    let differing = with(Metadata {
        iptc: b"\x1c\x02\x78\0\x03new".to_vec(),
        ..saved.metadata().clone()
    })?;
    assert!(losses(JPEG, &differing).contains(&Loss::Metadata));
    Ok(())
}

#[test]
fn data_after_the_end_of_a_png_is_kept() -> io::Result<()> {
    let mut file = write(PNG, &Document::new(2, 2)?)?;
    file.extend_from_slice(b"after the end");
    let mut document = read(PNG, &file)?.document;
    assert!(!losses(PNG, &document).contains(&Loss::StalePreview));
    assert!(write(PNG, &document)?.ends_with(b"IEND\xae\x42\x60\x82after the end"));
    let kept = read(PDN, &write(PDN, &document)?)?.document;
    assert!(write(PNG, &kept)?.ends_with(b"after the end"));
    assert!(losses(JPEG, &document).contains(&Loss::Metadata));

    document.set_pixel(0, 0, 0, Pixel([1, 2, 3, 255]))?;
    let found = losses(PNG, &document);
    assert!(found.contains(&Loss::StalePreview) && !found.contains(&Loss::Metadata));
    assert!(write(PNG, &document)?.ends_with(b"after the end"));
    Ok(())
}

#[test]
fn maker_data_of_a_rebuilt_block_is_warned_about() -> io::Result<()> {
    let maker = Tree {
        fields: Vec::new(),
        children: vec![(
            EXIF_DIRECTORY,
            Tree {
                fields: vec![field(37500, 7, b"ACME maker note")],
                children: Vec::new(),
            },
        )],
    };
    // Built anew, as from the tags of a TIFF file.
    let rebuilt = with(Metadata {
        exif: maker.to_block(),
        ..Metadata::default()
    })?;
    let from_tiff = read(TIFF, &write(TIFF, &rebuilt)?)?.document;
    for id in [JPEG, PNG, TIFF] {
        assert!(losses(id, &from_tiff).contains(&Loss::MakerNote), "{id}");
    }
    // A camera's own block, laid out otherwise, stays where it was.
    let mut block = maker.to_block();
    block.extend_from_slice(b"more");
    let camera = with(Metadata {
        exif: block,
        ..Metadata::default()
    })?;
    for id in [JPEG, PNG] {
        assert!(!losses(id, &camera).contains(&Loss::MakerNote), "{id}");
    }
    Ok(())
}

#[test]
fn what_fits_is_kept_when_a_file_passes_the_limits() -> io::Result<()> {
    let exif = Tree {
        fields: vec![field(315, 2, b"Name\0")],
        children: Vec::new(),
    }
    .to_block();
    let after = |prefix: &[u8], data: &[u8]| [prefix, data].concat();

    // Photoshop resources of more than one block may hold.
    let mut segments = vec![(0xe1, after(b"Exif\0\0", &exif))];
    let part = after(b"Photoshop 3.0\0", &vec![0; 65_000]);
    segments.extend(vec![(0xed, part); MAX_METADATA_BLOCK / 65_000 + 1]);
    let found = read(JPEG, &jpeg(&segments)?)?;
    assert!(found.losses.contains(&Loss::MetadataDiscarded));
    assert_eq!(found.document.metadata().exif, exif);
    assert!(found.document.metadata().photoshop.is_empty());

    // Chunks that pass the limit on a document's metadata together.
    let plain = write(PNG, &Document::new(2, 2)?)?;
    let size = MAX_METADATA_BYTES / 2 - 1000;
    let mut png = plain[..33].to_vec();
    for kind in [b"prVa", b"prVb", b"prVc"] {
        png.extend_from_slice(&(size as u32).to_be_bytes());
        png.extend_from_slice(kind);
        png.resize(png.len() + size + 4, 0);
    }
    png.extend_from_slice(&(exif.len() as u32).to_be_bytes());
    png.extend_from_slice(b"eXIf");
    png.extend_from_slice(&exif);
    // The reader checks this one's checksum.
    png.extend_from_slice(&crc(b"eXIf", &exif).to_be_bytes());
    png.extend_from_slice(&plain[33..]);
    let found = read(PNG, &png)?;
    assert!(found.losses.contains(&Loss::MetadataDiscarded));
    assert_eq!(found.document.metadata().exif, exif);
    assert_eq!(found.document.metadata().blocks.len(), 2);
    Ok(())
}

fn crc(kind: &[u8], data: &[u8]) -> u32 {
    !kind.iter().chain(data).fold(!0u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

#[test]
fn a_saved_layer_of_cut_edges_is_warned_about() -> io::Result<()> {
    let mut document = Document::new(2, 2)?;
    document.insert_blank_layer(0, "Edge")?;
    document.set_pixel(0, 0, 0, Pixel([1, 2, 3, 255]))?;
    assert!(!losses(PDN, &document).contains(&Loss::CutEdge));
    let hidden = openpaintr_core::LayerProps {
        visible: false,
        opacity: 255,
    };
    document.set_layer_properties(0, hidden)?;
    document.mark_cut_edge(0)?;
    assert!(losses(PDN, &document).contains(&Loss::CutEdge));
    assert!(Loss::CutEdge.is_warning());
    // Other formats hold no hidden layer.
    assert!(!losses(PNG, &document).contains(&Loss::CutEdge));
    Ok(())
}
