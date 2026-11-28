use gpui::{
    FontStyle, FontWeight, HighlightStyle, Hsla, StrikethroughStyle, UnderlineStyle, px, rgb,
};
use gpui_base::input::HighlightStyleResolver;
use terminal::cells::{ANSI_DARK, ANSI_LIGHT};
use ui::{Appearance, Theme};

/// Electron's `editorHighlight` groups, read from tree-sitter's capture names instead of Lezer's tags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Keyword,
    Definition,
    Heading,
    Name,
    Attribute,
    Text,
    Literal,
    Comment,
    Meta,
    Punctuation,
    Emphasis,
    Strong,
    Link,
    Strikethrough,
    Invalid,
    Plain,
}

const RED: usize = 1;
const GREEN: usize = 2;
const BLUE: usize = 4;
const MAGENTA: usize = 5;

impl Tone {
    /// The longest known prefix of the dotted name decides; an unknown name stays uncoloured.
    pub fn of(capture: &str) -> Option<Self> {
        let mut name = capture;

        loop {
            if let Some(tone) = Self::exactly(name) {
                return Some(tone);
            }

            name = &name[..name.rfind('.')?];
        }
    }

    fn exactly(name: &str) -> Option<Self> {
        Some(match name {
            "keyword" | "conditional" | "repeat" | "include" | "import" | "exception"
            | "storageclass" | "type.qualifier" | "charset" | "keyframes" | "media"
            | "supports" => Self::Keyword,
            "function" | "method" | "constructor" | "type" | "tag" | "module" | "namespace" => {
                Self::Definition
            }
            "text.title" | "markup.heading" => Self::Heading,
            "variable" | "parameter" | "property" | "field" | "string.special.key" => Self::Name,
            "attribute" | "label" => Self::Attribute,
            "string" | "escape" | "text.uri" | "markup.link.url" => Self::Text,
            "number" | "float" | "boolean" | "constant" => Self::Literal,
            "comment" => Self::Comment,
            "preproc" | "embedded" => Self::Meta,
            "punctuation" | "operator" => Self::Punctuation,
            "text.emphasis" | "markup.italic" => Self::Emphasis,
            "text.strong" | "markup.bold" => Self::Strong,
            "text.reference" | "markup.link" => Self::Link,
            "text.strike" | "markup.strikethrough" => Self::Strikethrough,
            "tag.error" | "error" => Self::Invalid,
            "none" | "spell" => Self::Plain,
            _ => return None,
        })
    }
}

/// The colours of the editor's tokens for one appearance: the theme's inks, and the design's ANSI hues for the few that carry one.
pub struct Tones {
    ink: Hsla,
    ink_2: Hsla,
    ink_3: Hsla,
    ink_4: Hsla,
    warn: Hsla,
    ansi: [u32; 16],
}

impl Tones {
    pub fn new(theme: &Theme) -> Self {
        let colors = theme.colors;

        Self {
            ink: colors.ink,
            ink_2: colors.ink_2,
            ink_3: colors.ink_3,
            ink_4: colors.ink_4,
            warn: colors.warn,
            ansi: match theme.appearance {
                Appearance::Dark => ANSI_DARK,
                Appearance::Light => ANSI_LIGHT,
            },
        }
    }

    fn hue(&self, index: usize) -> Hsla {
        rgb(self.ansi[index]).into()
    }

    fn of(&self, tone: Tone) -> HighlightStyle {
        let colored = |color: Hsla| HighlightStyle {
            color: Some(color),
            ..HighlightStyle::default()
        };

        match tone {
            Tone::Keyword => colored(self.hue(MAGENTA)),
            Tone::Definition => colored(self.hue(BLUE)),
            Tone::Heading => HighlightStyle {
                font_weight: Some(FontWeight::SEMIBOLD),
                ..colored(self.ink)
            },
            Tone::Name => colored(self.ink),
            Tone::Attribute => colored(self.ink_2),
            Tone::Text => colored(self.hue(GREEN)),
            Tone::Literal => colored(self.warn),
            Tone::Comment => HighlightStyle {
                font_style: Some(FontStyle::Italic),
                ..colored(self.ink_3)
            },
            Tone::Meta => colored(self.ink_3),
            Tone::Punctuation => colored(self.ink_4),
            Tone::Emphasis => HighlightStyle {
                font_style: Some(FontStyle::Italic),
                ..HighlightStyle::default()
            },
            Tone::Strong => HighlightStyle {
                font_weight: Some(FontWeight::SEMIBOLD),
                ..HighlightStyle::default()
            },
            Tone::Link => HighlightStyle {
                underline: Some(UnderlineStyle {
                    thickness: px(1.),
                    ..UnderlineStyle::default()
                }),
                ..HighlightStyle::default()
            },
            Tone::Strikethrough => HighlightStyle {
                strikethrough: Some(StrikethroughStyle {
                    thickness: px(1.),
                    ..StrikethroughStyle::default()
                }),
                ..HighlightStyle::default()
            },
            Tone::Invalid => HighlightStyle {
                underline: Some(UnderlineStyle {
                    thickness: px(1.),
                    color: Some(self.hue(RED)),
                    wavy: false,
                }),
                ..colored(self.hue(RED))
            },
            Tone::Plain => HighlightStyle::default(),
        }
    }
}

impl HighlightStyleResolver for Tones {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        Tone::of(name).map(|tone| self.of(tone))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capture_takes_the_tone_of_its_longest_known_prefix() {
        assert_eq!(Tone::of("keyword.control.flow"), Some(Tone::Keyword));
        assert_eq!(Tone::of("function.method.call"), Some(Tone::Definition));
        assert_eq!(Tone::of("string.special.key"), Some(Tone::Name));
        assert_eq!(Tone::of("string.escape"), Some(Tone::Text));
        assert_eq!(Tone::of("punctuation.bracket"), Some(Tone::Punctuation));
        assert_eq!(Tone::of("constant.builtin"), Some(Tone::Literal));
        assert_eq!(Tone::of("text.title"), Some(Tone::Heading));
        assert_eq!(Tone::of("local.definition"), None);
    }

    #[test]
    fn only_state_and_kind_carry_a_hue_the_rest_is_ink() {
        let theme = Theme::new(Appearance::Light);
        let tones = Tones::new(&theme);

        assert_eq!(
            tones.style("variable").and_then(|style| style.color),
            Some(theme.colors.ink)
        );
        assert_eq!(
            tones.style("number").and_then(|style| style.color),
            Some(theme.colors.warn)
        );
        assert_eq!(
            tones.style("comment").and_then(|style| style.font_style),
            Some(FontStyle::Italic)
        );
        assert_eq!(
            tones.style("keyword").and_then(|style| style.color),
            Some(rgb(ANSI_LIGHT[MAGENTA]).into())
        );
    }
}
