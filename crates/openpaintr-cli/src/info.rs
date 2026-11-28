//! What `info` reports about a document.

use std::fmt::Write as _;

use openpaintr_core::Document;
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    width: u32,
    height: u32,
    dpi_x: f64,
    dpi_y: f64,
    /// From the bottom of the stack to the top.
    layers: Vec<LayerInfo>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LayerInfo {
    index: usize,
    name: String,
    visible: bool,
    /// From 0 to 255.
    opacity: u8,
    blend_mode: &'static str,
}

impl Info {
    pub fn new(document: &Document) -> Self {
        let (width, height) = document.dimensions();
        let (dpi_x, dpi_y) = document.resolution_dpi();
        let layers = (0..document.layer_count())
            .filter_map(|index| Some((index, document.layer_meta(index)?)))
            .map(|(index, layer)| LayerInfo {
                index,
                name: layer.name,
                visible: layer.visible,
                opacity: layer.opacity,
                blend_mode: layer.blend.name(),
            })
            .collect();
        Self {
            width,
            height,
            dpi_x,
            dpi_y,
            layers,
        }
    }

    /// The report as text. Layer names come from the file, so their control
    /// characters are escaped.
    pub fn text(&self) -> String {
        let mut text = format!(
            "Size: {} x {}\nResolution: {} x {} DPI\nLayers: {} (bottom to top)",
            self.width,
            self.height,
            self.dpi_x,
            self.dpi_y,
            self.layers.len()
        );
        for layer in &self.layers {
            let name: String = layer
                .name
                .chars()
                .flat_map(|character| {
                    let escaped = character.is_control().then(|| character.escape_default());
                    let plain = escaped.is_none().then_some(character);
                    escaped.into_iter().flatten().chain(plain)
                })
                .collect();
            let _ = write!(
                text,
                "\n  {}: {name} | {} | opacity {} | {}",
                layer.index,
                if layer.visible { "visible" } else { "hidden" },
                layer.opacity,
                layer.blend_mode
            );
        }
        text
    }
}
