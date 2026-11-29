//! The EXIF fields that Paint.NET stores, one in each item of the document:
//! `$exif.tag7[34665]` names the directory, and its value is
//! `<exif id="37500" len="3" type="7" value="TWFu" />`, in little-endian order.

use std::io;

use crate::{
    MAX_METADATA_BLOCK,
    exif::{EXIF_DIRECTORY, Field, GPS_DIRECTORY, INTEROP_DIRECTORY, Tiff, Tree, size_of},
    pdn_metadata::{base64, from_base64, items, push},
};

const PREFIX: &[u8] = b"$exif.tag";
/// The resolution, color profile and space, and the program that wrote the
/// file, which are read or stated anew.
const STATED_ANEW: [u16; 6] = [282, 283, 296, 305, 34675, 40961];
/// Fields that locate data in the block they came from.
const LOCATIONS: [u16; 7] = [273, 279, 324, 325, 513, 514, 330];
/// The orientation and dimensions of the file an EXIF block came with, which the
/// items of a PDN file do not state: Paint.NET would take them for its picture's.
const OF_THE_SOURCE: [u16; 5] = [256, 257, 274, 40962, 40963];

/// What an item of the document is, if it is one of Paint.NET's EXIF fields.
enum Item {
    Field {
        directory: u16,
        field: Field,
    },
    /// Nothing that goes into an EXIF block.
    Ignored,
    /// A field that cannot be read.
    Unread,
}

fn between<'a>(text: &'a [u8], before: &str, after: u8) -> Option<&'a [u8]> {
    let start = text
        .windows(before.len())
        .position(|window| window == before.as_bytes())?
        + before.len();
    let length = text[start..].iter().position(|&byte| byte == after)?;
    Some(&text[start..start + length])
}

fn number(text: &[u8]) -> Option<u32> {
    std::str::from_utf8(text).ok()?.parse().ok()
}

/// `None` for an item that is no EXIF field.
fn parse(name: &[u8], value: &[u8]) -> Option<Item> {
    let name = name.strip_prefix(PREFIX)?;
    let read = || {
        let attribute = |key| number(between(value, key, b'"')?);
        let tag = u16::try_from(attribute(" id=\"")?).ok()?;
        if STATED_ANEW.contains(&tag) || LOCATIONS.contains(&tag) {
            return Some(Item::Ignored);
        }
        let directory = u16::try_from(number(between(name, "[", b']')?)?).ok()?;
        if ![0, EXIF_DIRECTORY, GPS_DIRECTORY, INTEROP_DIRECTORY].contains(&directory) {
            return None;
        }
        // The pointers between directories are made anew.
        if [EXIF_DIRECTORY, GPS_DIRECTORY, INTEROP_DIRECTORY].contains(&tag) {
            return Some(Item::Ignored);
        }
        let kind = u16::try_from(attribute(" type=\"")?).ok()?;
        let bytes = from_base64(between(value, " value=\"", b'"')?)?;
        let size = size_of(kind);
        if size == 0 || bytes.len() % size != 0 || bytes.len() != attribute(" len=\"")? as usize {
            return None;
        }
        Some(Item::Field {
            directory,
            field: Field {
                tag,
                kind,
                count: u32::try_from(bytes.len() / size).ok()?,
                value: bytes,
            },
        })
    };
    Some(read().unwrap_or(Item::Unread))
}

/// The directories of a block: the picture's, the camera's, the place's, and the
/// one for interoperability, which the camera's points to.
const DIRECTORIES: [u16; 4] = [0, EXIF_DIRECTORY, GPS_DIRECTORY, INTEROP_DIRECTORY];

/// The EXIF block of the fields stored in `stored`, the first of each; empty if
/// there is none, or if they pass the limit on a block.
pub(crate) fn block(stored: &[u8]) -> Vec<u8> {
    let mut fields: [Vec<Field>; 4] = Default::default();
    let mut bytes = 0usize;
    for item in items(stored) {
        if let Some(Item::Field { directory, field }) = parse(item.name, item.value)
            && let Some(index) = DIRECTORIES.iter().position(|&other| other == directory)
            && !fields[index].iter().any(|other| other.tag == field.tag)
        {
            // The value, and the entry that holds or points to it.
            bytes = bytes.saturating_add(field.value.len() + 13);
            fields[index].push(field);
        }
    }
    if fields.iter().all(Vec::is_empty) || bytes > MAX_METADATA_BLOCK - 128 {
        return Vec::new();
    }
    let [main, camera, place, interop] = fields;
    let directory = |fields| Tree {
        fields,
        children: Vec::new(),
    };
    let mut camera = directory(camera);
    if !interop.is_empty() {
        camera
            .children
            .push((INTEROP_DIRECTORY, directory(interop)));
    }
    let mut tree = directory(main);
    for (tag, child) in [(EXIF_DIRECTORY, camera), (GPS_DIRECTORY, directory(place))] {
        if !child.is_empty() {
            tree.children.push((tag, child));
        }
    }
    tree.to_block()
}

/// The fields of a directory and of the ones below it.
fn walk<'a>(tree: &'a Tree, directory: u16, each: &mut impl FnMut(u16, &'a Field)) {
    for field in &tree.fields {
        if !STATED_ANEW.contains(&field.tag) && !LOCATIONS.contains(&field.tag) {
            each(directory, field);
        }
    }
    for (tag, child) in &tree.children {
        walk(child, *tag, each);
    }
}

fn read(exif: &[u8]) -> Option<Tree> {
    let tiff = Tiff::new(exif)?;
    Tree::read(tiff, tiff.first()?, &|_| false)
}

/// Adds the fields of `exif` to `all` as Paint.NET stores them, unless it holds
/// such fields already.
pub(crate) fn add(all: &mut Vec<u8>, exif: &[u8]) -> io::Result<()> {
    let held =
        items(all).any(|item| matches!(parse(item.name, item.value), Some(Item::Field { .. })));
    let Some(tree) = read(exif).filter(|_| !held) else {
        return Ok(());
    };
    // The library numbers the items it adds after the largest number.
    let first = items(all)
        .filter_map(|item| {
            let rest = item.name.strip_prefix(PREFIX)?;
            number(&rest[..rest.iter().position(|byte| !byte.is_ascii_digit())?])
        })
        .max()
        .map_or(0, |largest| largest.saturating_add(1));
    let mut fields = Vec::new();
    walk(&tree, 0, &mut |directory, field| {
        if !OF_THE_SOURCE.contains(&field.tag) {
            fields.push((directory, field));
        }
    });
    for (index, (directory, field)) in (first..).zip(fields) {
        let name = format!("$exif.tag{index}[{directory}]");
        let mut value = format!(
            "<exif id=\"{}\" len=\"{}\" type=\"{}\" value=\"",
            field.tag,
            field.value.len(),
            field.kind
        )
        .into_bytes();
        value.extend_from_slice(&base64(&field.value)?);
        value.extend_from_slice(b"\" />");
        push(all, &name, &value);
    }
    Ok(())
}

/// Whether `stored` holds a field that `exif` does not, so that formats given
/// `exif` would not receive it.
pub(crate) fn holds_more(stored: &[u8], exif: &[u8]) -> bool {
    let tree = read(exif).unwrap_or_default();
    let mut known = Vec::new();
    walk(&tree, 0, &mut |directory, field| {
        known.push((directory, field.tag));
    });
    items(stored).any(|item| match parse(item.name, item.value) {
        Some(Item::Field { directory, field }) => !known.contains(&(directory, field.tag)),
        Some(Item::Unread) => true,
        Some(Item::Ignored) | None => false,
    })
}
