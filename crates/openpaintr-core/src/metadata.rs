//! What a file holds about a picture besides its pixels and layers, in a form
//! of its own, independent of any format. It comes from outside the program:
//! readers keep it as they found it, and changes are checked against limits.

use std::io;

use crate::{Diagnostic, diagnostic::msg};

/// The most bytes of one block: the profile, the EXIF block, the XMP packet, or
/// one text entry.
pub const MAX_METADATA_BLOCK: usize = 32 * 1024 * 1024;
/// The most bytes of all the metadata of a document.
pub const MAX_METADATA_BYTES: usize = 64 * 1024 * 1024;
/// The most text entries of a document.
pub const MAX_TEXT_ENTRIES: usize = 4096;

/// The resolution given to documents whose file states none.
const DEFAULT_DPI: f64 = 96.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolutionUnit {
    Inch,
    Centimeter,
    /// Any other unit of a file, by its EXIF number: 1 states only the shape
    /// of the pixels.
    Other(u32),
}

impl ResolutionUnit {
    /// From the number EXIF and PDN give the unit.
    pub(crate) fn from_exif(unit: u32) -> Self {
        match unit {
            2 => Self::Inch,
            3 => Self::Centimeter,
            other => Self::Other(other),
        }
    }

    pub(crate) fn exif(self) -> u32 {
        match self {
            Self::Inch => 2,
            Self::Centimeter => 3,
            Self::Other(other) => other,
        }
    }
}

/// The print resolution, as the file states it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resolution {
    pub unit: ResolutionUnit,
    /// Pixels per unit, across and down.
    pub x: f64,
    pub y: f64,
}

impl Resolution {
    pub fn per_inch(x: f64, y: f64) -> Self {
        Self {
            unit: ResolutionUnit::Inch,
            x,
            y,
        }
    }

    /// Dots per inch, with 96 where the file states no usable value.
    pub fn dpi(&self) -> (f64, f64) {
        let factor = match self.unit {
            ResolutionUnit::Centimeter => 2.54,
            ResolutionUnit::Inch => 1.0,
            ResolutionUnit::Other(_) => return (DEFAULT_DPI, DEFAULT_DPI),
        };
        let resolution = |value: f64| {
            let value = value * factor;
            if value.is_finite() && value > 0.0 {
                value
            } else {
                DEFAULT_DPI
            }
        };
        (resolution(self.x), resolution(self.y))
    }
}

impl Default for Resolution {
    fn default() -> Self {
        Self::per_inch(DEFAULT_DPI, DEFAULT_DPI)
    }
}

/// A keyword and its text, as PNG files hold them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEntry {
    pub keyword: String,
    pub text: String,
}

/// The metadata of a document. Empty blocks are absent ones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metadata {
    pub resolution: Resolution,
    /// An ICC profile; without one the pixels are sRGB.
    pub color_profile: Vec<u8>,
    /// An EXIF block, starting at its TIFF header.
    pub exif: Vec<u8>,
    /// An XMP packet.
    pub xmp: Vec<u8>,
    pub text: Vec<TextEntry>,
}

impl Metadata {
    /// The bytes its blocks occupy.
    pub fn bytes(&self) -> usize {
        self.blocks().fold(0, usize::saturating_add)
    }

    fn blocks(&self) -> impl Iterator<Item = usize> {
        [&self.color_profile, &self.exif, &self.xmp]
            .map(Vec::len)
            .into_iter()
            .chain(
                self.text
                    .iter()
                    .map(|entry| entry.keyword.len().saturating_add(entry.text.len())),
            )
    }

    pub(crate) fn check(&self) -> io::Result<()> {
        if self.text.len() > MAX_TEXT_ENTRIES
            || self.blocks().any(|bytes| bytes > MAX_METADATA_BLOCK)
            || self.bytes() > MAX_METADATA_BYTES
        {
            return Err(Diagnostic::io(
                io::ErrorKind::InvalidData,
                msg::METADATA_TOO_LARGE,
            ));
        }
        Ok(())
    }
}
