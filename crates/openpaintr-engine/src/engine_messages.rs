//! The errors of the editing engine, which the interface translates by key.

use std::io;

use openpaintr_core::{Diagnostic, Message};

macro_rules! messages {
    ($($name:ident = $key:literal => $text:literal;)*) => {
        $(pub const $name: Message = Message { key: $key, text: $text };)*

        #[cfg(test)]
        const ALL: &[Message] = &[$($name),*];
    };
}

messages! {
    EMPTY_SELECTION = "empty-selection" => "Empty selection";
    INVALID_MASK_SIZE = "invalid-mask-size" => "Invalid mask size";
    INVALID_PREVIEW_SIZE = "invalid-preview-size" => "Invalid preview size";
    MISSING_ACTIVE_LAYER = "missing-active-layer" => "No active layer";
}

pub fn invalid_input(message: Message) -> io::Error {
    Diagnostic::io(io::ErrorKind::InvalidInput, message)
}

pub fn failed(message: Message) -> io::Error {
    Diagnostic::io(io::ErrorKind::Other, message)
}

#[cfg(test)]
mod tests {
    #[test]
    fn fallback_messages_match_the_english_catalog() {
        let catalog: std::collections::BTreeMap<String, String> =
            serde_json::from_str(include_str!("../../../translations/en-us.json"))
                .expect("valid catalog");
        for message in super::ALL {
            assert_eq!(
                catalog.get(message.key).map(String::as_str),
                Some(message.text),
                "{}",
                message.key
            );
        }
    }
}
