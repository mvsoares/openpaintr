//! The options of a save, declared as data, so that one dialog, the command
//! line, and later other front ends offer them for any format. The kinds follow
//! the controls of the plugin interface description.

use std::{collections::BTreeMap, io};

use crate::invalid_option;

#[derive(Debug)]
pub struct OptionSpec {
    /// Stable name, as the command line takes it.
    pub key: &'static str,
    pub label_key: &'static str,
    /// A line above the control, where its label alone says too little.
    pub heading_key: Option<&'static str>,
    pub kind: OptionKind,
}

#[derive(Debug)]
pub enum OptionKind {
    Integer {
        min: i64,
        max: i64,
        default: i64,
    },
    Choice {
        choices: &'static [Choice],
        default: &'static str,
    },
    Toggle {
        default: bool,
    },
    /// An opaque color, such as the one behind removed transparency.
    Color {
        default: [u8; 3],
    },
}

#[derive(Debug)]
pub struct Choice {
    pub value: &'static str,
    pub label_key: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Integer(i64),
    Choice(&'static str),
    Toggle(bool),
    Color([u8; 3]),
}

impl OptionSpec {
    pub fn default_value(&self) -> Value {
        match self.kind {
            OptionKind::Integer { default, .. } => Value::Integer(default),
            OptionKind::Choice { default, .. } => Value::Choice(default),
            OptionKind::Toggle { default } => Value::Toggle(default),
            OptionKind::Color { default } => Value::Color(default),
        }
    }

    /// Whether the option takes `value`.
    pub fn accepts(&self, value: &Value) -> bool {
        match (&self.kind, value) {
            (OptionKind::Integer { min, max, .. }, Value::Integer(number)) => {
                (*min..=*max).contains(number)
            }
            (OptionKind::Choice { choices, .. }, Value::Choice(chosen)) => {
                choices.iter().any(|choice| choice.value == *chosen)
            }
            (OptionKind::Toggle { .. }, Value::Toggle(_))
            | (OptionKind::Color { .. }, Value::Color(_)) => true,
            _ => false,
        }
    }

    /// The value written as `text`: a number, a choice, `true` or `false`, or a
    /// color as `#rrggbb`.
    pub fn parse(&self, text: &str) -> io::Result<Value> {
        let value = match &self.kind {
            OptionKind::Integer { .. } => text.parse().ok().map(Value::Integer),
            OptionKind::Choice { choices, .. } => choices
                .iter()
                .find(|choice| choice.value == text)
                .map(|choice| Value::Choice(choice.value)),
            OptionKind::Toggle { .. } => text.parse().ok().map(Value::Toggle),
            OptionKind::Color { .. } => text
                .strip_prefix('#')
                .filter(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
                .and_then(|digits| u32::from_str_radix(digits, 16).ok())
                .map(|number| {
                    let [_, red, green, blue] = number.to_be_bytes();
                    Value::Color([red, green, blue])
                }),
        };
        value
            .filter(|value| self.accepts(value))
            .ok_or_else(invalid_option)
    }
}

/// A value for each option of a format.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options(BTreeMap<&'static str, Value>);

impl Options {
    /// Each option at its default.
    pub fn defaults(specs: &[OptionSpec]) -> Self {
        Self(
            specs
                .iter()
                .map(|spec| (spec.key, spec.default_value()))
                .collect(),
        )
    }

    /// Sets the option `key` of `specs`, if it takes the value.
    pub fn set(&mut self, specs: &[OptionSpec], key: &str, value: Value) -> io::Result<()> {
        let spec = specs
            .iter()
            .find(|spec| spec.key == key && spec.accepts(&value))
            .ok_or_else(invalid_option)?;
        self.0.insert(spec.key, value);
        Ok(())
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    /// The number set for `key`, as a codec reads it.
    pub fn integer(&self, key: &str) -> io::Result<i64> {
        match self.get(key) {
            Some(Value::Integer(number)) => Ok(*number),
            _ => Err(invalid_option()),
        }
    }

    /// Whether the option `key` is on.
    pub fn toggle(&self, key: &str) -> io::Result<bool> {
        match self.get(key) {
            Some(Value::Toggle(on)) => Ok(*on),
            _ => Err(invalid_option()),
        }
    }

    /// The color set for `key`.
    pub fn color(&self, key: &str) -> io::Result<[u8; 3]> {
        match self.get(key) {
            Some(Value::Color(color)) => Ok(*color),
            _ => Err(invalid_option()),
        }
    }

    /// The choice set for `key`.
    pub fn choice(&self, key: &str) -> io::Result<&'static str> {
        match self.get(key) {
            Some(Value::Choice(choice)) => Ok(choice),
            _ => Err(invalid_option()),
        }
    }
}
