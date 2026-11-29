//! EXIF blocks, which are TIFF structures: reading their directories, building
//! one anew, and correcting the fields that describe the picture without moving
//! anything else. A block comes from outside, so every offset is checked.

use openpaintr_core::MAX_METADATA_BLOCK;

pub(crate) const IMAGE_WIDTH: u16 = 256;
pub(crate) const IMAGE_HEIGHT: u16 = 257;
const COMPRESSION: u16 = 259;
const STRIP_OFFSETS: u16 = 273;
pub(crate) const ORIENTATION: u16 = 274;
pub(crate) const X_RESOLUTION: u16 = 282;
pub(crate) const Y_RESOLUTION: u16 = 283;
pub(crate) const RESOLUTION_UNIT: u16 = 296;
const THUMBNAIL: u16 = 513;
const THUMBNAIL_LENGTH: u16 = 514;
pub(crate) const EXIF_DIRECTORY: u16 = 34665;
pub(crate) const GPS_DIRECTORY: u16 = 34853;
const PIXEL_WIDTH: u16 = 40962;
const PIXEL_HEIGHT: u16 = 40963;
pub(crate) const INTEROP_DIRECTORY: u16 = 40965;
pub(crate) const MAKER_NOTE: u16 = 37500;

pub(crate) const BYTE: u16 = 1;
const SHORT: u16 = 3;
pub(crate) const LONG: u16 = 4;
const RATIONAL: u16 = 5;
pub(crate) const UNDEFINED: u16 = 7;

/// The value of the compression field of a JPEG thumbnail.
const JPEG_THUMBNAIL: u32 = 6;
/// The most entries read from one directory.
const MAX_ENTRIES: usize = 4096;

/// The bytes that one value of each field type takes; zero for unknown types.
fn size_of(kind: u16) -> usize {
    match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 => 8,
        _ => 0,
    }
}

/// The bytes that are swapped to change the byte order of a field type.
fn word_of(kind: u16) -> usize {
    match kind {
        5 | 10 => 4,
        kind => size_of(kind).max(1),
    }
}

/// A TIFF structure: a header and the directories it leads to.
#[derive(Clone, Copy)]
pub(crate) struct Tiff<'a> {
    pub bytes: &'a [u8],
    pub big_endian: bool,
}

/// One entry of a directory.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    pub tag: u16,
    pub kind: u16,
    pub count: u32,
    /// Where the entry stands, and where its value does, which is within the
    /// entry when it takes four bytes or less.
    pub at: usize,
    pub value: usize,
    pub length: usize,
}

impl<'a> Tiff<'a> {
    pub fn new(bytes: &'a [u8]) -> Option<Self> {
        let big_endian = match bytes.get(..4)? {
            b"II*\0" => false,
            b"MM\0*" => true,
            _ => return None,
        };
        Some(Self { bytes, big_endian })
    }

    fn array<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        self.bytes.get(at..at.checked_add(N)?)?.try_into().ok()
    }

    pub fn u16(&self, at: usize) -> Option<u16> {
        let bytes = self.array(at)?;
        Some(if self.big_endian {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        })
    }

    pub fn u32(&self, at: usize) -> Option<u32> {
        let bytes = self.array(at)?;
        Some(if self.big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    }

    /// The offset of the first directory.
    pub fn first(&self) -> Option<usize> {
        Some(self.u32(4)? as usize)
    }

    /// The entries of the directory at `at` whose values lie within the block,
    /// and the offset of the directory that follows, zero if none.
    pub fn directory(&self, at: usize) -> Option<(Vec<Entry>, usize)> {
        let count = usize::from(self.u16(at)?).min(MAX_ENTRIES);
        let mut entries = Vec::with_capacity(count);
        for index in 0..count {
            let at = at.checked_add(2 + 12 * index)?;
            let (tag, kind, count) = (self.u16(at)?, self.u16(at + 2)?, self.u32(at + 4)?);
            let Some(length) = size_of(kind).checked_mul(count as usize) else {
                continue;
            };
            let value = if length <= 4 {
                at + 8
            } else {
                self.u32(at + 8)? as usize
            };
            if size_of(kind) == 0
                || value
                    .checked_add(length)
                    .is_none_or(|end| end > self.bytes.len())
            {
                continue;
            }
            entries.push(Entry {
                tag,
                kind,
                count,
                at,
                value,
                length,
            });
        }
        let following = self.u32(at.checked_add(2 + 12 * count)?).unwrap_or(0);
        Some((entries, following as usize))
    }

    /// The value of an entry holding one number.
    pub fn number(&self, entry: &Entry) -> Option<u32> {
        match entry.kind {
            SHORT => self.u16(entry.value).map(u32::from),
            LONG | 13 => self.u32(entry.value),
            _ => None,
        }
    }

    pub fn value(&self, entry: &Entry) -> &'a [u8] {
        &self.bytes[entry.value..entry.value + entry.length]
    }
}

fn find(entries: &[Entry], tag: u16) -> Option<&Entry> {
    entries.iter().find(|entry| entry.tag == tag)
}

/// A field of a directory held apart from any file, in little-endian order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Field {
    pub tag: u16,
    pub kind: u16,
    pub count: u32,
    pub value: Vec<u8>,
}

/// A directory and the ones it points to, whose pointers are not fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tree {
    pub fields: Vec<Field>,
    pub children: Vec<(u16, Tree)>,
}

impl Tree {
    /// Reads the directory at `at` and its sub-directories, skipping the tags
    /// that `skip` accepts. Values take at most the limit on a block in all.
    pub fn read(tiff: Tiff, at: usize, skip: &dyn Fn(u16) -> bool) -> Option<Self> {
        let mut budget = MAX_METADATA_BLOCK;
        Self::read_level(tiff, at, skip, 0, &mut budget)
    }

    fn read_level(
        tiff: Tiff,
        at: usize,
        skip: &dyn Fn(u16) -> bool,
        depth: usize,
        budget: &mut usize,
    ) -> Option<Self> {
        let (entries, _) = tiff.directory(at)?;
        let mut tree = Self::default();
        for entry in entries {
            let pointer = matches!(
                entry.tag,
                EXIF_DIRECTORY | GPS_DIRECTORY | INTEROP_DIRECTORY
            );
            if pointer {
                if depth < 2
                    && let Some(at) = tiff.number(&entry)
                    && let Some(child) =
                        Self::read_level(tiff, at as usize, &|_| false, depth + 1, budget)
                {
                    tree.children.push((entry.tag, child));
                }
                continue;
            }
            if depth == 0 && skip(entry.tag) {
                continue;
            }
            *budget = budget.checked_sub(entry.length)?;
            let mut value = tiff.value(&entry).to_vec();
            if tiff.big_endian {
                for word in value.chunks_exact_mut(word_of(entry.kind)) {
                    word.reverse();
                }
            }
            tree.fields.push(Field {
                tag: entry.tag,
                kind: entry.kind,
                count: entry.count,
                value,
            });
        }
        Some(tree)
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.children.iter().all(|(_, child)| child.is_empty())
    }

    /// A little-endian block holding only this tree.
    pub fn to_block(&self) -> Vec<u8> {
        let mut block = b"II*\0\0\0\0\0".to_vec();
        let at = self.append(&mut block);
        block[4..8].copy_from_slice(&at.to_le_bytes());
        block
    }

    /// Appends the directories to a little-endian structure; the offset of this
    /// one.
    pub fn append(&self, block: &mut Vec<u8>) -> u32 {
        let mut fields = self.fields.clone();
        for (tag, child) in &self.children {
            let at = child.append(block);
            fields.push(Field {
                tag: *tag,
                kind: LONG,
                count: 1,
                value: at.to_le_bytes().to_vec(),
            });
        }
        fields.sort_by_key(|field| field.tag);
        // Values that do not fit in their entry come before the directory.
        let mut entries = Vec::with_capacity(fields.len() * 12);
        for field in &fields {
            entries.extend_from_slice(&field.tag.to_le_bytes());
            entries.extend_from_slice(&field.kind.to_le_bytes());
            entries.extend_from_slice(&field.count.to_le_bytes());
            let mut inline = [0; 4];
            if field.value.len() <= 4 {
                inline[..field.value.len()].copy_from_slice(&field.value);
            } else {
                align(block);
                inline = (block.len() as u32).to_le_bytes();
                block.extend_from_slice(&field.value);
            }
            entries.extend_from_slice(&inline);
        }
        align(block);
        let at = block.len() as u32;
        block.extend_from_slice(&(fields.len() as u16).to_le_bytes());
        block.extend_from_slice(&entries);
        block.extend_from_slice(&[0; 4]);
        at
    }
}

/// Offsets of a TIFF structure are even.
pub(crate) fn align(block: &mut Vec<u8>) {
    if !block.len().is_multiple_of(2) {
        block.push(0);
    }
}

/// The directories of a block: the picture's, its sub-directories, and the
/// thumbnail's.
struct Directories {
    main: Vec<Entry>,
    exif: Vec<Entry>,
    thumbnail: Vec<Entry>,
}

fn directories(tiff: Tiff) -> Option<Directories> {
    let (main, following) = tiff.directory(tiff.first()?)?;
    let child = |entries: &[Entry], tag| {
        find(entries, tag)
            .and_then(|entry| tiff.number(entry))
            .and_then(|at| tiff.directory(at as usize))
            .map(|(entries, _)| entries)
            .unwrap_or_default()
    };
    let exif = child(&main, EXIF_DIRECTORY);
    let thumbnail = (following != 0)
        .then(|| tiff.directory(following))
        .flatten()
        .map(|(entries, _)| entries)
        .unwrap_or_default();
    Some(Directories {
        main,
        exif,
        thumbnail,
    })
}

/// The orientation a block states, 1 when it states none.
pub(crate) fn orientation(block: &[u8]) -> u32 {
    let read = || {
        let tiff = Tiff::new(block)?;
        let (main, _) = tiff.directory(tiff.first()?)?;
        tiff.number(find(&main, ORIENTATION)?)
    };
    read().unwrap_or(1)
}

/// Whether a block holds a camera maker's own data, which may depend on where
/// it lies.
pub(crate) fn has_maker_note(block: &[u8]) -> bool {
    Tiff::new(block)
        .and_then(directories)
        .is_some_and(|found| find(&found.exif, MAKER_NOTE).is_some())
}

/// The thumbnail of a block, if it can be replaced.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Thumbnail {
    None,
    /// A JPEG image at these bytes, which no field shares.
    Jpeg {
        at: usize,
        length: usize,
    },
    /// One that cannot be rewritten safely.
    Other,
}

pub(crate) fn thumbnail(block: &[u8]) -> Thumbnail {
    let Some((tiff, found)) = Tiff::new(block).and_then(|tiff| Some((tiff, directories(tiff)?)))
    else {
        return Thumbnail::None;
    };
    let number = |tag| find(&found.thumbnail, tag).and_then(|entry| tiff.number(entry));
    let (Some(at), Some(length)) = (number(THUMBNAIL), number(THUMBNAIL_LENGTH)) else {
        return if find(&found.thumbnail, STRIP_OFFSETS).is_some() {
            Thumbnail::Other
        } else {
            Thumbnail::None
        };
    };
    let (at, length) = (at as usize, length as usize);
    let end = at.checked_add(length);
    let jpeg = number(COMPRESSION).is_none_or(|kind| kind == JPEG_THUMBNAIL)
        && length > 2
        && end.is_some_and(|end| end <= block.len())
        && block[at..].starts_with(&[0xff, 0xd8]);
    // Replacing it overwrites its bytes, which must be no field's.
    let shared = end.is_some_and(|end| {
        [&found.main, &found.exif, &found.thumbnail]
            .into_iter()
            .flatten()
            .any(|entry| entry.value < end && at < entry.value + entry.length)
    });
    if jpeg && !shared {
        Thumbnail::Jpeg { at, length }
    } else {
        Thumbnail::Other
    }
}

/// A block being corrected in place.
struct Editor {
    block: Vec<u8>,
    big_endian: bool,
}

impl Editor {
    fn tiff(&self) -> Tiff<'_> {
        Tiff {
            bytes: &self.block,
            big_endian: self.big_endian,
        }
    }

    fn u32_bytes(&self, value: u32) -> [u8; 4] {
        if self.big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        }
    }

    /// Writes a number into an entry holding one, unless it holds it already.
    fn set(&mut self, entry: &Entry, value: u32) {
        if entry.count != 1 || self.tiff().number(entry).is_none_or(|old| old == value) {
            return;
        }
        match entry.kind {
            SHORT => {
                if let Ok(value) = u16::try_from(value) {
                    let bytes = if self.big_endian {
                        value.to_be_bytes()
                    } else {
                        value.to_le_bytes()
                    };
                    self.block[entry.value..entry.value + 2].copy_from_slice(&bytes);
                } else {
                    // A larger number needs the longer type, which fits in the
                    // entry.
                    let kind = if self.big_endian {
                        LONG.to_be_bytes()
                    } else {
                        LONG.to_le_bytes()
                    };
                    self.block[entry.at + 2..entry.at + 4].copy_from_slice(&kind);
                    let bytes = self.u32_bytes(value);
                    self.block[entry.at + 8..entry.at + 12].copy_from_slice(&bytes);
                }
            }
            _ => {
                let bytes = self.u32_bytes(value);
                self.block[entry.value..entry.value + 4].copy_from_slice(&bytes);
            }
        }
    }

    /// Writes a resolution, unless the entry already states it.
    fn set_rational(&mut self, entry: &Entry, value: f64) {
        if entry.kind != RATIONAL || entry.count != 1 {
            return;
        }
        let tiff = self.tiff();
        let (Some(numerator), Some(denominator)) =
            (tiff.u32(entry.value), tiff.u32(entry.value + 4))
        else {
            return;
        };
        if (f64::from(numerator) / f64::from(denominator.max(1)) - value).abs() < 0.01 {
            return;
        }
        let scale = if value < 400_000.0 { 10_000 } else { 1 };
        let numerator = (value * f64::from(scale)).round() as u32;
        let (numerator, scale) = (self.u32_bytes(numerator), self.u32_bytes(scale));
        self.block[entry.value..entry.value + 4].copy_from_slice(&numerator);
        self.block[entry.value + 4..entry.value + 8].copy_from_slice(&scale);
    }
}

/// What the fields of a block are to say.
pub(crate) struct Picture {
    pub width: u32,
    pub height: u32,
    pub dpi: (f64, f64),
}

/// The block with the orientation normal and the dimensions and resolution of
/// `picture`, changing nothing else. A block that is no TIFF structure is
/// returned as it is.
pub(crate) fn correct(block: &[u8], picture: &Picture) -> Vec<u8> {
    let mut editor = Editor {
        block: block.to_vec(),
        big_endian: block.starts_with(b"MM"),
    };
    let Some(found) = Tiff::new(block).and_then(directories) else {
        return editor.block;
    };
    for (entries, tag, value) in [
        (&found.main, ORIENTATION, 1),
        (&found.main, IMAGE_WIDTH, picture.width),
        (&found.main, IMAGE_HEIGHT, picture.height),
        (&found.exif, PIXEL_WIDTH, picture.width),
        (&found.exif, PIXEL_HEIGHT, picture.height),
    ] {
        if let Some(entry) = find(entries, tag) {
            editor.set(entry, value);
        }
    }
    // In centimeters if the block says so, and otherwise in inches.
    let unit = find(&found.main, RESOLUTION_UNIT).and_then(|entry| editor.tiff().number(entry));
    let per_unit = if unit == Some(3) { 2.54 } else { 1.0 };
    for (tag, dpi) in [(X_RESOLUTION, picture.dpi.0), (Y_RESOLUTION, picture.dpi.1)] {
        if let Some(entry) = find(&found.main, tag)
            && matches!(unit, None | Some(2 | 3))
        {
            editor.set_rational(entry, dpi / per_unit);
        }
    }
    editor.block
}

/// The block with `image`, a JPEG of `size`, as its thumbnail: in place if it
/// fits, and otherwise at the end, with the old bytes cleared. `None` if the
/// block has no thumbnail that can be replaced, or would pass `limit` bytes.
pub(crate) fn replace_thumbnail(
    block: &[u8],
    image: &[u8],
    size: (u32, u32),
    limit: usize,
) -> Option<Vec<u8>> {
    let Thumbnail::Jpeg { at, length } = thumbnail(block) else {
        return None;
    };
    let found = directories(Tiff::new(block)?)?;
    let mut editor = Editor {
        block: block.to_vec(),
        big_endian: block.starts_with(b"MM"),
    };
    let new_at = if image.len() <= length {
        editor.block[at..at + length].fill(0);
        editor.block[at..at + image.len()].copy_from_slice(image);
        at
    } else {
        editor.block[at..at + length].fill(0);
        // At the end already, it can grow where it is.
        if at + length == editor.block.len() {
            editor.block.truncate(at);
        }
        align(&mut editor.block);
        let new_at = editor.block.len();
        if new_at + image.len() > limit {
            return None;
        }
        editor.block.extend_from_slice(image);
        new_at
    };
    for (tag, value) in [
        (THUMBNAIL, u32::try_from(new_at).ok()?),
        (THUMBNAIL_LENGTH, u32::try_from(image.len()).ok()?),
        (ORIENTATION, 1),
        (IMAGE_WIDTH, size.0),
        (IMAGE_HEIGHT, size.1),
    ] {
        if let Some(entry) = find(&found.thumbnail, tag) {
            editor.set(entry, value);
        }
    }
    Some(editor.block)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(tag: u16, kind: u16, value: u32) -> Field {
        let bytes = value.to_le_bytes();
        Field {
            tag,
            kind,
            count: 1,
            value: bytes[..size_of(kind)].to_vec(),
        }
    }

    /// A block with a thumbnail of `length` bytes at its end.
    fn block(length: usize) -> Vec<u8> {
        let tree = Tree {
            fields: vec![
                number(ORIENTATION, SHORT, 6),
                Field {
                    tag: X_RESOLUTION,
                    kind: RATIONAL,
                    count: 1,
                    value: [72u32, 1].iter().flat_map(|v| v.to_le_bytes()).collect(),
                },
                Field {
                    tag: 315,
                    kind: 2,
                    count: 6,
                    value: b"Name!\0".to_vec(),
                },
            ],
            children: vec![(
                EXIF_DIRECTORY,
                Tree {
                    fields: vec![
                        number(PIXEL_WIDTH, SHORT, 40),
                        number(PIXEL_HEIGHT, LONG, 30),
                        Field {
                            tag: MAKER_NOTE,
                            kind: UNDEFINED,
                            count: 8,
                            value: b"maker!!!".to_vec(),
                        },
                    ],
                    children: Vec::new(),
                },
            )],
        };
        let mut block = tree.to_block();
        // The thumbnail directory follows, linked from the first.
        let first = u32::from_le_bytes(block[4..8].try_into().expect("offset")) as usize;
        let count = usize::from(u16::from_le_bytes([block[first], block[first + 1]]));
        let link = first + 2 + 12 * count;
        let thumbnail_at = block.len() + 2 + 12 * 3 + 4;
        let directory = Tree {
            fields: vec![
                number(COMPRESSION, SHORT, JPEG_THUMBNAIL),
                number(THUMBNAIL, LONG, thumbnail_at as u32),
                number(THUMBNAIL_LENGTH, LONG, length as u32),
            ],
            children: Vec::new(),
        };
        let at = directory.append(&mut block);
        block[link..link + 4].copy_from_slice(&at.to_le_bytes());
        assert_eq!(block.len(), thumbnail_at);
        block.extend_from_slice(&[0xff, 0xd8]);
        block.resize(thumbnail_at + length, 7);
        block
    }

    fn picture() -> Picture {
        Picture {
            width: 70_000,
            height: 40,
            dpi: (300.0, 96.0),
        }
    }

    #[test]
    fn trees_survive_building_and_either_byte_order() {
        let block = block(10);
        let tiff = Tiff::new(&block).expect("header");
        let tree = Tree::read(tiff, tiff.first().expect("first"), &|_| false).expect("tree");
        let again = tree.to_block();
        let tiff = Tiff::new(&again).expect("header");
        assert_eq!(
            Tree::read(tiff, tiff.first().expect("first"), &|_| false),
            Some(tree)
        );

        // One big-endian entry of a short, read as little-endian bytes.
        let big = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let tiff = Tiff::new(big).expect("header");
        let tree = Tree::read(tiff, 8, &|_| false).expect("tree");
        assert_eq!(tree.fields[0].value, [6, 0]);
        assert_eq!(orientation(big), 6);
    }

    #[test]
    fn corrections_change_only_what_describes_the_picture() {
        let before = block(10);
        let after = correct(&before, &picture());
        assert_eq!(after.len(), before.len());
        assert_eq!(orientation(&after), 1);
        let tiff = Tiff::new(&after).expect("header");
        let found = directories(tiff).expect("directories");
        for (tag, value) in [(PIXEL_WIDTH, 70_000), (PIXEL_HEIGHT, 40)] {
            let entry = find(&found.exif, tag).expect("entry");
            assert_eq!(tiff.number(entry), Some(value), "{tag}");
        }
        assert!(has_maker_note(&after));
        // Orientation 2 bytes, width 2 + 4, height 4, resolution 8.
        let changed = before.iter().zip(&after).filter(|(a, b)| a != b).count();
        assert!(changed <= 20, "{changed}");
        // Nothing to correct, nothing changed.
        assert_eq!(correct(&after, &picture()), after);
    }

    #[test]
    fn a_thumbnail_is_replaced_in_place_or_at_the_end() {
        let before = block(20);
        let Thumbnail::Jpeg { at, length } = thumbnail(&before) else {
            panic!("thumbnail");
        };
        let small = [0xff, 0xd8, 1, 2, 3];
        let after = replace_thumbnail(&before, &small, (4, 3), 1 << 16).expect("replaced");
        assert_eq!(after.len(), before.len());
        assert_eq!(thumbnail(&after), Thumbnail::Jpeg { at, length: 5 });
        assert_eq!(&after[at..at + 5], small);
        assert!(after[at + 5..at + length].iter().all(|&byte| byte == 0));

        let large = [&[0xff, 0xd8][..], &[9; 40]].concat();
        let after = replace_thumbnail(&before, &large, (4, 3), 1 << 16).expect("replaced");
        assert_eq!(
            thumbnail(&after),
            Thumbnail::Jpeg { at, length: 42 },
            "grown where it was"
        );
        assert_eq!(replace_thumbnail(&before, &large, (4, 3), at + 10), None);
    }

    #[test]
    fn damaged_blocks_are_left_alone() {
        let whole = block(10);
        for length in 0..whole.len() {
            let cut = &whole[..length];
            let corrected = correct(cut, &picture());
            assert_eq!(corrected.len(), cut.len());
            let _ = thumbnail(cut);
            if let Some(tiff) = Tiff::new(cut) {
                let _ = tiff.first().and_then(|at| Tree::read(tiff, at, &|_| false));
            }
        }
        // A directory that points to itself ends.
        let looped = b"II*\0\x08\0\0\0\x01\0\x69\x87\x04\0\x01\0\0\0\x08\0\0\0\0\0\0\0";
        let tiff = Tiff::new(looped).expect("header");
        assert!(Tree::read(tiff, 8, &|_| false).is_some());
    }
}
