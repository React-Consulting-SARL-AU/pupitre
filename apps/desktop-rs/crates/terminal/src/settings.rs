/// A closed list: a face the terminal cannot measure draws every cell at the wrong width.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FontFamily {
    #[default]
    Jetbrains,
    Menlo,
    Consolas,
    System,
}

impl FontFamily {
    pub const ALL: [Self; 4] = [Self::Jetbrains, Self::Menlo, Self::Consolas, Self::System];

    /// The Electron app's names, as its settings file holds them.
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
}

/// The reader's terminal preferences, defaulting to what the Electron app ships.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerminalSettings {
    pub font_size: f32,
    pub font_family: FontFamily,
    pub scrollback: usize,
    pub cursor_blink: bool,
}

pub const FONT_SIZE_MIN: f32 = 9.;
pub const FONT_SIZE_MAX: f32 = 24.;
const FONT_SIZE_DEFAULT: f32 = 13.;
const LINE_SPACING: f32 = 1.3;

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            font_size: FONT_SIZE_DEFAULT,
            font_family: FontFamily::default(),
            scrollback: 8000,
            cursor_blink: true,
        }
    }
}

impl TerminalSettings {
    /// Whole pixels, so rows never land between two device pixels.
    pub fn line_height(&self) -> f32 {
        (self.font_size * LINE_SPACING).round()
    }

    /// One point at a time within bounds; `None` goes back to the default size.
    pub fn zoomed(self, step: Option<f32>) -> Self {
        let font_size = step.map_or(FONT_SIZE_DEFAULT, |step| {
            (self.font_size + step).clamp(FONT_SIZE_MIN, FONT_SIZE_MAX)
        });

        Self { font_size, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_lines_as_the_electron_terminal_does() {
        assert_eq!(TerminalSettings::default().line_height(), 17.);
    }

    #[test]
    fn zooms_within_bounds_and_back() {
        let settings = TerminalSettings::default();

        assert_eq!(settings.zoomed(Some(1.)).font_size, 14.);
        assert_eq!(settings.zoomed(Some(-20.)).font_size, FONT_SIZE_MIN);
        assert_eq!(settings.zoomed(Some(1.)).zoomed(None).font_size, 13.);
        assert_eq!(FontFamily::parse("menlo"), Some(FontFamily::Menlo));
        assert_eq!(FontFamily::parse("comic"), None);
    }
}
