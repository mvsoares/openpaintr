//! Text in scripts egui cannot handle alone: fallback fonts and right-to-left
//! order.

use epaint::text::{FontData, FontDefinitions};
use std::borrow::Cow;
use unicode_bidi::BidiInfo;

/// egui 0.33 lays glyphs out in storage order. Shape and reorder a copy for display.
pub fn display(input: &str) -> Cow<'_, str> {
    let has_arabic = input.chars().any(|c| matches!(c, '\u{0600}'..='\u{08FF}'));
    if !has_arabic && !input.chars().any(|c| matches!(c, '\u{0590}'..='\u{05FF}')) {
        return Cow::Borrowed(input);
    }
    let logical = if has_arabic {
        Cow::Owned(arabic_reshaper::arabic_reshape(input))
    } else {
        Cow::Borrowed(input)
    };
    let mut visual = String::with_capacity(input.len());
    for (index, line) in logical.split('\n').enumerate() {
        if index > 0 {
            visual.push('\n');
        }
        let bidi = BidiInfo::new(line, None);
        for paragraph in &bidi.paragraphs {
            let (levels, runs) = bidi.visual_runs(paragraph, paragraph.range.clone());
            for run in runs {
                if levels[run.start].is_rtl() {
                    visual.extend(line[run].chars().rev().map(mirror_bracket));
                } else {
                    visual.push_str(&line[run]);
                }
            }
        }
    }
    Cow::Owned(visual)
}

fn mirror_bracket(character: char) -> char {
    match character {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        other => other,
    }
}

#[cfg_attr(test, allow(dead_code))]
/// egui's fonts followed by the bundled ones for Arabic, Chinese, and Japanese,
/// which share many characters: `simplified_chinese` picks whose forms win.
pub fn fonts(simplified_chinese: bool) -> FontDefinitions {
    const ARABIC: (&str, &[u8]) = (
        "noto-sans-arabic",
        include_bytes!("../../../assets/fonts/NotoSansArabic-Regular.ttf"),
    );
    const CHINESE: (&str, &[u8]) = (
        "noto-sans-sc",
        include_bytes!("../../../assets/fonts/NotoSansSC-Regular.ttf"),
    );
    const JAPANESE: (&str, &[u8]) = (
        "noto-sans-jp",
        include_bytes!("../../../assets/fonts/NotoSansJP-Regular.ttf"),
    );
    let mut definitions = FontDefinitions::default();
    let ordered = if simplified_chinese {
        [ARABIC, CHINESE, JAPANESE]
    } else {
        [ARABIC, JAPANESE, CHINESE]
    };
    for (name, data) in ordered {
        definitions
            .font_data
            .insert(name.to_owned(), FontData::from_static(data).into());
        for family in definitions.families.values_mut() {
            family.push(name.to_owned());
        }
    }
    definitions
}
