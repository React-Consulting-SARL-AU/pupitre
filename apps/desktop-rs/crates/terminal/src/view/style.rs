use gpui::{
    Font, FontFeatures, FontStyle, FontWeight, Hsla, StrikethroughStyle, TextRun, UnderlineStyle,
    font, px, rgb,
};
use ui::tokens::EMBEDDED_DATA_FAMILY;

use crate::cells::Style;
use crate::settings::FontFamily;

const DIM: f32 = 0.6;

pub(super) fn colour(value: u32) -> Hsla {
    rgb(value).into()
}

pub(super) fn hex(value: Hsla) -> u32 {
    let value = value.to_rgb();
    let byte = |channel: f32| (channel.clamp(0., 1.) * 255.).round() as u32;

    (byte(value.r) << 16) | (byte(value.g) << 8) | byte(value.b)
}

fn face(family: FontFamily) -> &'static str {
    match family {
        FontFamily::Jetbrains => EMBEDDED_DATA_FAMILY,
        FontFamily::Menlo => "Menlo",
        FontFamily::Consolas => "Consolas",
        FontFamily::System => "SF Mono",
    }
}

pub(super) fn base_font(family: FontFamily) -> Font {
    let mut font = font(face(family));

    // A ligature would merge cells the program addressed one by one.
    font.features = FontFeatures::disable_ligatures();

    font
}

fn font_of(style: &Style, family: FontFamily) -> Font {
    let mut font = base_font(family);

    if style.bold {
        font.weight = FontWeight::BOLD;
    }

    if style.italic {
        font.style = FontStyle::Italic;
    }

    font
}

pub(super) fn text_run(
    style: &Style,
    len: usize,
    foreground: Option<u32>,
    family: FontFamily,
) -> TextRun {
    let mut colour = colour(foreground.unwrap_or(style.foreground));

    if style.dim {
        colour = colour.opacity(DIM);
    }

    TextRun {
        len,
        font: font_of(style, family),
        color: colour,
        background_color: None,
        underline: style.underline.then(|| UnderlineStyle {
            thickness: px(1.),
            color: Some(colour),
            wavy: false,
        }),
        strikethrough: style.strikeout.then(|| StrikethroughStyle {
            thickness: px(1.),
            color: Some(colour),
        }),
    }
}
