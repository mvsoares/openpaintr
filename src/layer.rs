//! A layer's blend mode and properties.

/// How a layer combines with those below it. The variants follow Paint.NET's
/// numbering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Additive,
    ColorBurn,
    ColorDodge,
    Reflect,
    Glow,
    Overlay,
    Difference,
    Negation,
    Lighten,
    Darken,
    Screen,
    Xor,
}

impl BlendMode {
    /// Every mode, in Paint.NET's order.
    pub const ALL: [Self; 14] = [
        Self::Normal,
        Self::Multiply,
        Self::Additive,
        Self::ColorBurn,
        Self::ColorDodge,
        Self::Reflect,
        Self::Glow,
        Self::Overlay,
        Self::Difference,
        Self::Negation,
        Self::Lighten,
        Self::Darken,
        Self::Screen,
        Self::Xor,
    ];

    /// The number that Paint.NET documents and the blending kernels use.
    pub fn pdn_id(self) -> u8 {
        self as u8
    }

    pub fn from_pdn_id(id: u8) -> Option<Self> {
        Self::ALL.get(usize::from(id)).copied()
    }

    /// The English name Paint.NET shows.
    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Multiply => "Multiply",
            Self::Additive => "Additive",
            Self::ColorBurn => "Color Burn",
            Self::ColorDodge => "Color Dodge",
            Self::Reflect => "Reflect",
            Self::Glow => "Glow",
            Self::Overlay => "Overlay",
            Self::Difference => "Difference",
            Self::Negation => "Negation",
            Self::Lighten => "Lighten",
            Self::Darken => "Darken",
            Self::Screen => "Screen",
            Self::Xor => "Xor",
        }
    }

    pub fn translation_key(self) -> &'static str {
        match self {
            Self::Normal => "blend.normal",
            Self::Multiply => "blend.multiply",
            Self::Additive => "blend.additive",
            Self::ColorBurn => "blend.color-burn",
            Self::ColorDodge => "blend.color-dodge",
            Self::Reflect => "blend.reflect",
            Self::Glow => "blend.glow",
            Self::Overlay => "blend.overlay",
            Self::Difference => "blend.difference",
            Self::Negation => "blend.negation",
            Self::Lighten => "blend.lighten",
            Self::Darken => "blend.darken",
            Self::Screen => "blend.screen",
            Self::Xor => "blend.xor",
        }
    }
}

/// Whether a layer shows, and how strongly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerProps {
    pub visible: bool,
    pub opacity: u8,
}

/// Everything about a layer but its pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerMeta {
    pub name: String,
    pub visible: bool,
    pub opacity: u8,
    pub blend: BlendMode,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_modes_keep_paint_net_numbers() {
        use img_pdn::*;
        let ids = [
            PDNB_NORMAL,
            PDNB_MULTIPLY,
            PDNB_ADDITIVE,
            PDNB_COLORBURN,
            PDNB_COLORDODGE,
            PDNB_REFLECT,
            PDNB_GLOW,
            PDNB_OVERLAY,
            PDNB_DIFFERENCE,
            PDNB_NEGATION,
            PDNB_LIGHTEN,
            PDNB_DARKEN,
            PDNB_SCREEN,
            PDNB_XOR,
        ];
        assert_eq!(BlendMode::ALL.map(BlendMode::pdn_id), ids);
        for mode in BlendMode::ALL {
            assert_eq!(BlendMode::from_pdn_id(mode.pdn_id()), Some(mode));
        }
        assert_eq!(BlendMode::from_pdn_id(14), None);
    }
}
