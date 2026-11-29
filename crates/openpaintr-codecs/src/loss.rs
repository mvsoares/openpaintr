//! What is lost between a file and a document, in either direction.

use openpaintr_core::{Document, Message};

use crate::{Alpha, Format};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loss {
    LayersMerged,
    TransparencyRemoved,
    TransparencyReduced,
    Lossy,
    Resolution,
    TooLarge,
    /// Only the first frame of an animation was opened.
    Animation,
    /// Only the first page of a file was opened.
    Pages,
    /// Samples of more than 8 bits were reduced.
    Depth,
    /// A save keeps at most 256 colors.
    Colors,
}

impl Loss {
    pub const ALL: [Self; 10] = [
        Self::LayersMerged,
        Self::TransparencyRemoved,
        Self::TransparencyReduced,
        Self::Lossy,
        Self::Resolution,
        Self::TooLarge,
        Self::Animation,
        Self::Pages,
        Self::Depth,
        Self::Colors,
    ];

    /// The translation key and the English text.
    pub fn message(self) -> Message {
        let (key, text) = match self {
            Self::LayersMerged => (
                "loss.layers-merged",
                "The visible layers will be merged into one.",
            ),
            Self::TransparencyRemoved => {
                ("loss.transparency-removed", "Transparency will be removed.")
            }
            Self::TransparencyReduced => (
                "loss.transparency-reduced",
                "Partial transparency will become fully transparent or opaque.",
            ),
            Self::Lossy => ("loss.lossy", "Compression will discard image detail."),
            Self::Resolution => ("loss.resolution", "The print resolution will not be saved."),
            Self::TooLarge => ("loss.too-large", "The image is too large for this format."),
            Self::Colors => ("loss.colors", "Colors will be reduced to 256."),
            Self::Animation => ("loss.animation", "Only the first frame was opened."),
            Self::Pages => ("loss.pages", "Only the first page was opened."),
            Self::Depth => ("loss.depth", "Colors were reduced to 8 bits per channel."),
        };
        Message { key, text }
    }
}

/// The resolution of a document that was given none.
const DEFAULT_DPI: (f64, f64) = (96.0, 96.0);

/// What the capabilities of `format` say a save of `document` would not keep.
pub fn losses_of(format: &Format, document: &Document) -> Vec<Loss> {
    let capabilities = format.capabilities;
    let (width, height) = document.dimensions();
    [
        (
            !capabilities.layers && document.layer_count() > 1,
            Loss::LayersMerged,
        ),
        (capabilities.alpha == Alpha::None, Loss::TransparencyRemoved),
        (
            capabilities.alpha == Alpha::Binary,
            Loss::TransparencyReduced,
        ),
        (capabilities.lossy, Loss::Lossy),
        (
            !capabilities.metadata.resolution && document.resolution_dpi() != DEFAULT_DPI,
            Loss::Resolution,
        ),
        (
            capabilities
                .max_side
                .is_some_and(|side| width.max(height) > side),
            Loss::TooLarge,
        ),
    ]
    .into_iter()
    .filter_map(|(lost, loss)| lost.then_some(loss))
    .collect()
}
