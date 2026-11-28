//! The settings that decide how shapes, strokes, and text are rasterized.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AaMode {
    #[default]
    Analytical,
    Ssaa4x4,
}

impl AaMode {
    pub const ALL: [Self; 2] = [Self::Analytical, Self::Ssaa4x4];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Analytical => "aa-analytical",
            Self::Ssaa4x4 => "aa-ssaa-4x4",
        }
    }

    pub fn path_scale(self) -> f32 {
        match self {
            Self::Analytical => 1.0,
            Self::Ssaa4x4 => 4.0,
        }
    }
}

/// How the Text tool draws glyphs. Both follow the antialiasing mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextStyle {
    /// Heavier edges, baselines on pixel rows, and the font's bold file.
    #[default]
    Sharp,
    /// Lighter edges at the exact position, with simulated bold.
    Smooth,
}

impl TextStyle {
    pub const ALL: [Self; 2] = [Self::Sharp, Self::Smooth];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Sharp => "text-style-sharp",
            Self::Smooth => "text-style-smooth",
        }
    }
}
