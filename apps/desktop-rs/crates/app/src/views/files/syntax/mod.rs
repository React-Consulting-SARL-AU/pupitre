mod highlighter;
mod languages;
mod tones;

use std::rc::Rc;

use gpui_base::input::{InputHighlighter, InputHighlighterFactory};

pub use highlighter::Highlighter;
pub use languages::Lang;
pub use tones::Tones;

/// What gpui-base's editor calls with the language it carries, once per opened text.
pub fn factory() -> InputHighlighterFactory {
    Rc::new(|name: &str| {
        Lang::named(name).map(|lang| Box::new(Highlighter::new(lang)) as Box<dyn InputHighlighter>)
    })
}
