use serde_json::{Value, json};

use crate::i18n::Strings;

pub const FONT_SIZE_MIN: u32 = 9;
pub const FONT_SIZE_MAX: u32 = 24;
pub const SCROLLBACK_MIN: u32 = 1000;
pub const SCROLLBACK_MAX: u32 = 100_000;
pub const SCROLLBACK_STEP: u32 = 1000;

/// A closed list: a face the terminal cannot measure draws every cell at the wrong width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontFamily {
    Jetbrains,
    Menlo,
    Consolas,
    System,
}

impl FontFamily {
    pub const ALL: [Self; 4] = [Self::Jetbrains, Self::Menlo, Self::Consolas, Self::System];

    pub fn slug(self) -> &'static str {
        match self {
            Self::Jetbrains => "jetbrains",
            Self::Menlo => "menlo",
            Self::Consolas => "consolas",
            Self::System => "system",
        }
    }

    pub fn parse(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|family| family.slug() == slug)
    }

    pub fn label(self, strings: &Strings) -> &'static str {
        let words = &strings.settings;

        match self {
            Self::Jetbrains => words.terminal_family_jetbrains,
            Self::Menlo => words.terminal_family_menlo,
            Self::Consolas => words.terminal_family_consolas,
            Self::System => words.terminal_family_system,
        }
    }
}

/// Electron's `TerminalSettings`, kept under the same memory key and in the same shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalChoices {
    pub font_size: u32,
    pub font_family: FontFamily,
    pub scrollback: u32,
    pub cursor_blink: bool,
}

pub const DEFAULT: TerminalChoices = TerminalChoices {
    font_size: 13,
    font_family: FontFamily::Jetbrains,
    scrollback: 8000,
    cursor_blink: true,
};

fn bounded(value: &Value, min: u32, max: u32) -> Option<u32> {
    value
        .as_u64()
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| (min..=max).contains(value))
}

impl TerminalChoices {
    /// Another version may have written the memory, so anything invalid falls back to the default.
    pub fn read(raw: Option<&Value>) -> Self {
        let empty = Value::Null;
        let raw = raw.unwrap_or(&empty);

        Self {
            font_size: bounded(&raw["fontSize"], FONT_SIZE_MIN, FONT_SIZE_MAX)
                .unwrap_or(DEFAULT.font_size),
            font_family: raw["fontFamily"]
                .as_str()
                .and_then(FontFamily::parse)
                .unwrap_or(DEFAULT.font_family),
            scrollback: bounded(&raw["scrollback"], SCROLLBACK_MIN, SCROLLBACK_MAX)
                .unwrap_or(DEFAULT.scrollback),
            cursor_blink: raw["cursorBlink"].as_bool().unwrap_or(DEFAULT.cursor_blink),
        }
    }

    pub fn value(&self) -> Value {
        json!({
            "fontSize": self.font_size,
            "fontFamily": self.font_family.slug(),
            "scrollback": self.scrollback,
            "cursorBlink": self.cursor_blink,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_another_version_wrote_wrong_falls_back_field_by_field() {
        let read = TerminalChoices::read(Some(&json!({
            "fontSize": 40,
            "fontFamily": "comic",
            "scrollback": 20000,
            "cursorBlink": false,
        })));

        assert_eq!(read.font_size, DEFAULT.font_size);
        assert_eq!(read.font_family, DEFAULT.font_family);
        assert_eq!(read.scrollback, 20000);
        assert!(!read.cursor_blink);
    }

    #[test]
    fn the_shape_written_is_the_one_read_back() {
        let choices = TerminalChoices {
            font_size: 15,
            font_family: FontFamily::Menlo,
            scrollback: 12000,
            cursor_blink: false,
        };

        assert_eq!(TerminalChoices::read(Some(&choices.value())), choices);
    }
}
