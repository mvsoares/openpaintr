//! What a format is and what survives a save, as plain data.

use openpaintr_core::BlockFormat;

/// The description of a format.
#[derive(Debug)]
pub struct Format {
    /// Stable identifier. `openpaintr.` is reserved for the built-in formats.
    pub id: &'static str,
    /// Translation key of the name the interface shows.
    pub name_key: &'static str,
    /// English name, for the command line.
    pub name: &'static str,
    /// Without dots, in lower case. The first is given to new files.
    pub extensions: &'static [&'static str],
    pub media_type: &'static str,
    pub capabilities: Capabilities,
}

impl Format {
    /// Whether a save keeps the document, so that it can be the project file
    /// that **Save** writes; other formats are exports.
    pub fn keeps_document(&self) -> bool {
        self.capabilities.write && self.capabilities.layers && self.capabilities.blend_modes
    }

    /// Whether `extension` is one of the format's, in any case.
    pub fn has_extension(&self, extension: &str) -> bool {
        self.extensions
            .iter()
            .any(|own| own.eq_ignore_ascii_case(extension))
    }
}

/// What a codec can do with a format, and what a saved file keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    pub read: bool,
    pub write: bool,
    pub layers: bool,
    pub blend_modes: bool,
    pub alpha: Alpha,
    pub animation: bool,
    pub lossy: bool,
    pub metadata: MetadataKinds,
    /// The widest and tallest image the format stores, if below the
    /// application's limit.
    pub max_side: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alpha {
    Full,
    /// Each pixel is fully transparent or opaque.
    Binary,
    None,
}

/// Metadata that a saved file keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MetadataKinds {
    pub resolution: bool,
    pub color_profile: bool,
    pub exif: bool,
    pub xmp: bool,
    /// IPTC records and Photoshop resources.
    pub iptc: bool,
    /// Which format's own blocks are kept.
    pub blocks: Blocks,
}

/// The blocks that belong to one format which a saved file keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Blocks {
    #[default]
    None,
    Of(BlockFormat),
    All,
}
