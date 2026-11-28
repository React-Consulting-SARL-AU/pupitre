use gpui::{FontWeight, Styled, relative};

use crate::scale::u;
use crate::tokens::{
    EMBEDDED_DATA_FAMILY, EMBEDDED_DISPLAY_FAMILY, FONT_CAPTION_SIZE, FONT_CONTROL_SIZE,
    FONT_DATA_SIZE, FONT_DISPLAY_WEIGHT, FONT_HEADING_SIZE, FONT_LABEL_SIZE, FONT_SMALL_SIZE,
    FONT_TITLE_SIZE, FONT_UI_FAMILY, FONT_UI_LINE_HEIGHT, FONT_UI_SIZE,
};

/// The named text scale of `packages/design`: a component never writes a size by hand.
pub trait TypeExt: Styled + Sized {
    fn font_ui(self) -> Self {
        self.font_family(FONT_UI_FAMILY)
            .text_size(u(FONT_UI_SIZE))
            .line_height(relative(FONT_UI_LINE_HEIGHT))
    }

    fn font_data(self) -> Self {
        self.font_family(EMBEDDED_DATA_FAMILY)
    }

    fn font_display(self) -> Self {
        self.font_family(EMBEDDED_DISPLAY_FAMILY)
            .font_weight(FontWeight(FONT_DISPLAY_WEIGHT))
    }

    fn text_body(self) -> Self {
        self.text_size(u(FONT_UI_SIZE))
    }

    fn text_control(self) -> Self {
        self.text_size(u(FONT_CONTROL_SIZE))
    }

    fn text_small(self) -> Self {
        self.text_size(u(FONT_SMALL_SIZE))
    }

    fn text_caption(self) -> Self {
        self.text_size(u(FONT_CAPTION_SIZE))
    }

    fn text_data(self) -> Self {
        self.text_size(u(FONT_DATA_SIZE))
    }

    fn text_heading(self) -> Self {
        self.text_size(u(FONT_HEADING_SIZE))
    }

    fn text_title(self) -> Self {
        self.text_size(u(FONT_TITLE_SIZE))
    }

    fn text_label(self) -> Self {
        self.text_size(u(FONT_LABEL_SIZE))
    }
}

impl<T: Styled> TypeExt for T {}
