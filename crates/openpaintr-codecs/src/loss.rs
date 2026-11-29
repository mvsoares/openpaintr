//! What a file cannot keep of a document.

use openpaintr_core::Document;

use crate::{Alpha, Format};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loss {
    LayersMerged,
    TransparencyRemoved,
    TransparencyReduced,
    Lossy,
    Resolution,
    TooLarge,
}

impl Loss {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::LayersMerged => "loss.layers-merged",
            Self::TransparencyRemoved => "loss.transparency-removed",
            Self::TransparencyReduced => "loss.transparency-reduced",
            Self::Lossy => "loss.lossy",
            Self::Resolution => "loss.resolution",
            Self::TooLarge => "loss.too-large",
        }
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
