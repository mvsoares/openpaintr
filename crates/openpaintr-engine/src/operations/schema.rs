//! Declarative parameters of an operation: what the interface renders without
//! knowing the provider, and the values it collects. Plain data only.

use std::{borrow::Cow, collections::BTreeMap, io};

use crate::engine_messages::{INVALID_OPERATION, INVALID_PARAMETER, invalid_input};

/// A translation key or identifier: borrowed for native entries, owned for
/// entries that a package describes.
pub type Text = Cow<'static, str>;

/// One parameter value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParamValue {
    Float(f32),
    Int(i32),
    Bool(bool),
    Rgba([u8; 4]),
    Choice(u32),
    Seed(u64),
}

/// The values of an operation's parameters, by control key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParamBag(BTreeMap<Text, ParamValue>);

impl ParamBag {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, key: impl Into<Text>, value: ParamValue) -> Self {
        self.set(key, value);
        self
    }

    pub fn set(&mut self, key: impl Into<Text>, value: ParamValue) {
        self.0.insert(key.into(), value);
    }

    pub fn get(&self, key: &str) -> Option<ParamValue> {
        self.0.get(key).copied()
    }

    pub fn float(&self, key: &str) -> Option<f32> {
        match self.get(key)? {
            ParamValue::Float(value) => Some(value),
            _ => None,
        }
    }

    pub fn int(&self, key: &str) -> Option<i32> {
        match self.get(key)? {
            ParamValue::Int(value) => Some(value),
            _ => None,
        }
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        match self.get(key)? {
            ParamValue::Bool(value) => Some(value),
            _ => None,
        }
    }

    pub fn choice(&self, key: &str) -> Option<u32> {
        match self.get(key)? {
            ParamValue::Choice(value) => Some(value),
            _ => None,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, ParamValue)> {
        self.0.iter().map(|(key, value)| (key.as_ref(), *value))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The parameter dialog of an operation. An empty schema has no parameters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiSchema {
    pub nodes: Vec<UiNode>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiNode {
    Section {
        title_key: Text,
        children: Vec<UiNode>,
    },
    Row(Vec<UiNode>),
    Separator,
    Info {
        text_key: Text,
    },
    Control(ControlSpec),
    /// Controls that move together while the checkbox `toggle` is on: the
    /// dialog gives every number control among `children` the value just set
    /// on one of them. Each keeps its own parameter.
    Linked {
        toggle: ControlSpec,
        children: Vec<UiNode>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ControlSpec {
    /// The parameter's key in the [`ParamBag`].
    pub key: Text,
    /// Translation key of the label; empty for an unlabeled control.
    pub label_key: Text,
    /// The control is enabled only while another parameter has this value.
    pub enabled_if: Option<(Text, ParamValue)>,
    pub kind: ControlKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ControlKind {
    Float {
        min: f32,
        max: f32,
        default: f32,
        decimals: u8,
    },
    Int {
        min: i32,
        max: i32,
        default: i32,
    },
    Checkbox {
        default: bool,
    },
    Choice {
        default: u32,
        option_keys: Vec<Text>,
    },
    Color {
        default: [u8; 4],
        alpha: bool,
    },
    Seed {
        default: u64,
    },
}

impl ControlKind {
    pub fn default_value(&self) -> ParamValue {
        match self {
            Self::Float { default, .. } => ParamValue::Float(*default),
            Self::Int { default, .. } => ParamValue::Int(*default),
            Self::Checkbox { default } => ParamValue::Bool(*default),
            Self::Choice { default, .. } => ParamValue::Choice(*default),
            Self::Color { default, .. } => ParamValue::Rgba(*default),
            Self::Seed { default } => ParamValue::Seed(*default),
        }
    }

    /// `text` as a value of this control, as a command line writes it, or
    /// `None` when it is not one or lies outside the range: a number, `true` or
    /// `false`, an option's index or key, `#rrggbb` (or `#rrggbbaa` where alpha
    /// is allowed), or a seed.
    pub fn parse(&self, text: &str) -> Option<ParamValue> {
        let text = text.trim();
        match self {
            Self::Float { min, max, .. } => {
                let value: f32 = text.parse().ok()?;
                (value.is_finite() && (*min..=*max).contains(&value))
                    .then_some(ParamValue::Float(value))
            }
            Self::Int { min, max, .. } => {
                let value: i32 = text.parse().ok()?;
                (*min..=*max)
                    .contains(&value)
                    .then_some(ParamValue::Int(value))
            }
            Self::Checkbox { .. } => match text {
                "true" => Some(ParamValue::Bool(true)),
                "false" => Some(ParamValue::Bool(false)),
                _ => None,
            },
            Self::Choice { option_keys, .. } => {
                let index = match text.parse::<usize>() {
                    Ok(index) => index,
                    Err(_) => option_keys.iter().position(|key| key == text)?,
                };
                (index < option_keys.len()).then_some(ParamValue::Choice(index as u32))
            }
            Self::Color { alpha, .. } => {
                let hex = text.strip_prefix('#')?;
                let channels = match hex.len() {
                    6 => 3,
                    8 if *alpha => 4,
                    _ => return None,
                };
                let mut rgba = [0, 0, 0, 255];
                for (index, channel) in rgba.iter_mut().take(channels).enumerate() {
                    *channel = u8::from_str_radix(hex.get(index * 2..index * 2 + 2)?, 16).ok()?;
                }
                Some(ParamValue::Rgba(rgba))
            }
            Self::Seed { .. } => text.parse().ok().map(ParamValue::Seed),
        }
    }

    /// `value` brought into this control's range, or `None` when it has another
    /// type, is not a number, or names no option.
    fn accept(&self, value: ParamValue) -> Option<ParamValue> {
        match (self, value) {
            (Self::Float { min, max, .. }, ParamValue::Float(value)) if value.is_finite() => {
                Some(ParamValue::Float(value.clamp(*min, *max)))
            }
            (Self::Int { min, max, .. }, ParamValue::Int(value)) => {
                Some(ParamValue::Int(value.clamp(*min, *max)))
            }
            (Self::Checkbox { .. }, ParamValue::Bool(_))
            | (Self::Seed { .. }, ParamValue::Seed(_)) => Some(value),
            (Self::Choice { option_keys, .. }, ParamValue::Choice(index))
                if (index as usize) < option_keys.len() =>
            {
                Some(value)
            }
            (Self::Color { alpha, .. }, ParamValue::Rgba([r, g, b, a])) => {
                Some(ParamValue::Rgba([r, g, b, if *alpha { a } else { 255 }]))
            }
            _ => None,
        }
    }
}

impl UiSchema {
    pub fn is_empty(&self) -> bool {
        self.controls().next().is_none()
    }

    /// Every control, in the order the dialog shows them.
    pub fn controls(&self) -> impl Iterator<Item = &ControlSpec> {
        fn collect<'a>(nodes: &'a [UiNode], out: &mut Vec<&'a ControlSpec>) {
            for node in nodes {
                match node {
                    UiNode::Control(control) => out.push(control),
                    UiNode::Section { children, .. } | UiNode::Row(children) => {
                        collect(children, out);
                    }
                    // The toggle comes after the controls it links.
                    UiNode::Linked { toggle, children } => {
                        collect(children, out);
                        out.push(toggle);
                    }
                    UiNode::Separator | UiNode::Info { .. } => {}
                }
            }
        }
        let mut controls = Vec::new();
        collect(&self.nodes, &mut controls);
        controls.into_iter()
    }

    /// Checks the schema itself, which a package may describe wrongly: keys are
    /// unique, ranges are ordered and finite, and defaults lie within them.
    pub fn check(&self) -> io::Result<()> {
        if !linked_groups_sound(&self.nodes) {
            return Err(invalid_input(INVALID_OPERATION));
        }
        let mut keys = std::collections::BTreeSet::new();
        for control in self.controls() {
            let sound = keys.insert(control.key.clone())
                && match &control.kind {
                    ControlKind::Float {
                        min,
                        max,
                        default,
                        decimals,
                    } => {
                        min.is_finite()
                            && max.is_finite()
                            && min <= max
                            && (min..=max).contains(&default)
                            && *decimals <= 6
                    }
                    ControlKind::Int { min, max, default } => {
                        min <= max && (min..=max).contains(&default)
                    }
                    ControlKind::Choice {
                        default,
                        option_keys,
                    } => (*default as usize) < option_keys.len(),
                    ControlKind::Checkbox { .. }
                    | ControlKind::Color { .. }
                    | ControlKind::Seed { .. } => true,
                };
            if !sound {
                return Err(invalid_input(INVALID_OPERATION));
            }
        }
        Ok(())
    }

    pub fn defaults(&self) -> ParamBag {
        let mut params = ParamBag::new();
        for control in self.controls() {
            params.set(control.key.clone(), control.kind.default_value());
        }
        params
    }

    /// A complete set of parameters: missing ones take their default, numbers are
    /// clamped to their range, and unknown keys or wrong types are refused.
    pub fn validate(&self, params: &ParamBag) -> io::Result<ParamBag> {
        let mut valid = ParamBag::new();
        for control in self.controls() {
            let value = match params.get(&control.key) {
                Some(value) => control
                    .kind
                    .accept(value)
                    .ok_or_else(|| invalid_input(INVALID_PARAMETER))?,
                None => control.kind.default_value(),
            };
            valid.set(control.key.clone(), value);
        }
        if params.iter().any(|(key, _)| valid.get(key).is_none()) {
            return Err(invalid_input(INVALID_PARAMETER));
        }
        Ok(valid)
    }
}

/// Every linked group has a checkbox toggle, and its number controls are all
/// whole numbers or all decimals, so that one value fits them all.
fn linked_groups_sound(nodes: &[UiNode]) -> bool {
    nodes.iter().all(|node| match node {
        UiNode::Linked { toggle, children } => {
            let numbers: Vec<bool> = UiSchema {
                nodes: children.clone(),
            }
            .controls()
            .filter_map(|control| match control.kind {
                ControlKind::Int { .. } => Some(true),
                ControlKind::Float { .. } => Some(false),
                _ => None,
            })
            .collect();
            matches!(toggle.kind, ControlKind::Checkbox { .. })
                && numbers.windows(2).all(|pair| pair[0] == pair[1])
                && linked_groups_sound(children)
        }
        UiNode::Section { children, .. } | UiNode::Row(children) => linked_groups_sound(children),
        UiNode::Control(_) | UiNode::Separator | UiNode::Info { .. } => true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema() -> UiSchema {
        UiSchema {
            nodes: vec![
                UiNode::Control(ControlSpec {
                    key: "amount".into(),
                    label_key: "amount".into(),
                    enabled_if: None,
                    kind: ControlKind::Float {
                        min: -1.0,
                        max: 1.0,
                        default: 0.5,
                        decimals: 2,
                    },
                }),
                UiNode::Section {
                    title_key: "more".into(),
                    children: vec![
                        UiNode::Separator,
                        UiNode::Control(ControlSpec {
                            key: "mode".into(),
                            label_key: "mode".into(),
                            enabled_if: Some(("amount".into(), ParamValue::Float(1.0))),
                            kind: ControlKind::Choice {
                                default: 1,
                                option_keys: vec!["a".into(), "b".into()],
                            },
                        }),
                    ],
                },
            ],
        }
    }

    #[test]
    fn controls_are_listed_in_dialog_order_through_sections() {
        let keys: Vec<_> = schema()
            .controls()
            .map(|control| control.key.clone())
            .collect();
        assert_eq!(keys, ["amount", "mode"]);
        assert!(UiSchema::default().is_empty());
    }

    #[test]
    fn schemas_with_disordered_ranges_or_repeated_keys_are_refused() {
        assert!(schema().check().is_ok());
        let control = |key: &'static str, kind| {
            UiNode::Control(ControlSpec {
                key: key.into(),
                label_key: "".into(),
                enabled_if: None,
                kind,
            })
        };
        for nodes in [
            vec![control(
                "a",
                ControlKind::Float {
                    min: 1.0,
                    max: 0.0,
                    default: 0.5,
                    decimals: 0,
                },
            )],
            vec![control(
                "a",
                ControlKind::Float {
                    min: 0.0,
                    max: f32::NAN,
                    default: 0.0,
                    decimals: 0,
                },
            )],
            vec![control(
                "a",
                ControlKind::Int {
                    min: 0,
                    max: 10,
                    default: 11,
                },
            )],
            vec![control(
                "a",
                ControlKind::Choice {
                    default: 0,
                    option_keys: Vec::new(),
                },
            )],
            vec![
                control("a", ControlKind::Checkbox { default: true }),
                control("a", ControlKind::Checkbox { default: true }),
            ],
        ] {
            assert!(UiSchema { nodes }.check().is_err());
        }
    }

    #[test]
    fn text_parses_only_to_values_within_the_control() {
        let float = ControlKind::Float {
            min: -1.0,
            max: 1.0,
            default: 0.0,
            decimals: 2,
        };
        assert_eq!(float.parse(" 0.25 "), Some(ParamValue::Float(0.25)));
        assert_eq!(float.parse("2"), None);
        assert_eq!(float.parse("NaN"), None);
        let int = ControlKind::Int {
            min: 2,
            max: 64,
            default: 16,
        };
        assert_eq!(int.parse("64"), Some(ParamValue::Int(64)));
        assert_eq!(int.parse("1"), None);
        assert_eq!(int.parse("1.5"), None);
        let checkbox = ControlKind::Checkbox { default: true };
        assert_eq!(checkbox.parse("false"), Some(ParamValue::Bool(false)));
        assert_eq!(checkbox.parse("yes"), None);
        let choice = ControlKind::Choice {
            default: 0,
            option_keys: vec!["luminosity".into(), "rgb".into()],
        };
        assert_eq!(choice.parse("rgb"), Some(ParamValue::Choice(1)));
        assert_eq!(choice.parse("0"), Some(ParamValue::Choice(0)));
        assert_eq!(choice.parse("2"), None);
        let opaque = ControlKind::Color {
            default: [0; 4],
            alpha: false,
        };
        assert_eq!(
            opaque.parse("#ff8000"),
            Some(ParamValue::Rgba([255, 128, 0, 255]))
        );
        assert_eq!(opaque.parse("#ff800080"), None);
        let translucent = ControlKind::Color {
            default: [0; 4],
            alpha: true,
        };
        assert_eq!(
            translucent.parse("#ff800080"),
            Some(ParamValue::Rgba([255, 128, 0, 128]))
        );
        assert_eq!(translucent.parse("ff8000"), None);
        assert_eq!(
            ControlKind::Seed { default: 0 }.parse("42"),
            Some(ParamValue::Seed(42))
        );
    }

    #[test]
    fn linked_groups_need_a_checkbox_and_one_kind_of_number() {
        let number = |key: &'static str, kind| {
            UiNode::Control(ControlSpec {
                key: key.into(),
                label_key: "".into(),
                enabled_if: None,
                kind,
            })
        };
        let toggle = |kind| ControlSpec {
            key: "linked".into(),
            label_key: "".into(),
            enabled_if: None,
            kind,
        };
        let int = ControlKind::Int {
            min: 0,
            max: 9,
            default: 1,
        };
        let float = ControlKind::Float {
            min: 0.0,
            max: 9.0,
            default: 1.0,
            decimals: 1,
        };
        let sound = UiSchema {
            nodes: vec![UiNode::Linked {
                toggle: toggle(ControlKind::Checkbox { default: true }),
                children: vec![number("a", int.clone()), number("b", int.clone())],
            }],
        };
        assert!(sound.check().is_ok());
        for nodes in [
            vec![UiNode::Linked {
                toggle: toggle(int.clone()),
                children: vec![number("a", int.clone())],
            }],
            vec![UiNode::Linked {
                toggle: toggle(ControlKind::Checkbox { default: true }),
                children: vec![number("a", int.clone()), number("b", float.clone())],
            }],
        ] {
            assert!(UiSchema { nodes }.check().is_err());
        }
    }

    #[test]
    fn validation_fills_defaults_and_clamps_numbers() -> io::Result<()> {
        let schema = schema();
        assert_eq!(schema.validate(&ParamBag::new())?, schema.defaults());
        let params = ParamBag::new().with("amount", ParamValue::Float(7.0));
        assert_eq!(schema.validate(&params)?.float("amount"), Some(1.0));
        Ok(())
    }

    #[test]
    fn validation_refuses_unknown_keys_wrong_types_and_missing_options() {
        let schema = schema();
        for params in [
            ParamBag::new().with("other", ParamValue::Int(1)),
            ParamBag::new().with("amount", ParamValue::Int(1)),
            ParamBag::new().with("amount", ParamValue::Float(f32::NAN)),
            ParamBag::new().with("mode", ParamValue::Choice(2)),
        ] {
            let error = schema.validate(&params).expect_err("refused");
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }
    }
}
