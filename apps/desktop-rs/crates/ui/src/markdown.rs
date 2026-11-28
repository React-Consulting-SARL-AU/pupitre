use std::sync::Arc;

use gpui::{
    App, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement, Overflow, ParentElement,
    RenderOnce, SharedString, StyleRefinement, Styled, Window, div, rems, transparent_black,
};
use gpui_base::{TextView, TextViewStyle};

use crate::scale::u;
use crate::theme::{ActiveTheme, Appearance, Theme};
use crate::tokens::{
    FONT_CONTROL_SIZE, FONT_HEADING_SIZE, FONT_SMALL_SIZE, FONT_TITLE_SIZE, FONT_UI_SIZE,
    RADIUS_MD, RADIUS_SM,
};
use crate::typography::TypeExt;

type Open = Arc<dyn Fn(&str, &mut Window, &mut App) + Send + Sync>;

/// A table wider than the page scrolls sideways instead of cutting its words.
fn table_frame(line: Hsla) -> StyleRefinement {
    let mut frame = StyleRefinement::default()
        .bg(transparent_black())
        .border_color(line);

    frame.overflow.x = Some(Overflow::Scroll);
    frame
}

/// The design's reading of a markdown page: Electron's `Markdown` classes on gpui-base's text view.
fn style(theme: &Theme) -> TextViewStyle {
    let colors = theme.colors;

    TextViewStyle::default()
        .with_dark(theme.appearance == Appearance::Dark)
        .with_foreground(colors.ink_2)
        .with_muted_foreground(colors.ink_3)
        .with_link(colors.ink)
        .with_selection(colors.frost_soft)
        .with_code_background(colors.raised)
        .with_border(colors.line)
        .with_paragraph_gap(rems(0.75))
        .with_heading(move |level| {
            let size = match level {
                1 => FONT_TITLE_SIZE,
                2 => FONT_HEADING_SIZE,
                3 => FONT_UI_SIZE,
                _ => FONT_CONTROL_SIZE,
            };

            StyleRefinement::default()
                .text_size(u(size))
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.ink)
        })
        .with_code_block(
            StyleRefinement::default()
                .rounded(u(RADIUS_MD))
                .bg(colors.sunken)
                .p_3()
                .font_data()
                .text_size(u(FONT_SMALL_SIZE))
                .text_color(colors.ink),
        )
        .with_inline_code_style(
            StyleRefinement::default()
                .rounded(u(RADIUS_SM))
                .bg(colors.raised)
                .px_1()
                .font_data()
                .text_size(u(FONT_SMALL_SIZE))
                .text_color(colors.ink),
        )
        .with_blockquote_style(
            StyleRefinement::default()
                .border_l_2()
                .border_color(colors.line_strong)
                .pl_3()
                .text_color(colors.ink_3),
        )
        .with_list_style(StyleRefinement::default().text_color(colors.ink_2))
        // The frame is transparent as Electron's table is; the base would paint its own theme's white surface.
        .with_table(table_frame(colors.line))
        .with_table_head(
            StyleRefinement::default()
                .bg(transparent_black())
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.ink),
        )
        // No border here: the base measures columns without one and draws the dividers itself.
        .with_table_cell(
            StyleRefinement::default()
                .px_2()
                .py_1()
                .text_color(colors.ink_2),
        )
}

/// A markdown page rendered, never its raw HTML; links open outside the app through `on_open`.
#[derive(IntoElement)]
pub struct Markdown {
    id: ElementId,
    source: SharedString,
    on_open: Option<Open>,
}

impl Markdown {
    pub fn new(id: impl Into<ElementId>, source: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            source: source.into(),
            on_open: None,
        }
    }

    pub fn on_open(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + Send + Sync + 'static,
    ) -> Self {
        self.on_open = Some(Arc::new(handler));
        self
    }
}

impl RenderOnce for Markdown {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut view = TextView::markdown(self.id, self.source)
            .style(style(&theme))
            .selectable(true)
            .markdown_raw_html(false);

        if let Some(open) = self.on_open {
            view = view.on_link_click(move |url, _, window, cx| open(url, window, cx));
        }

        div()
            .debug_selector(|| MARKDOWN.into())
            .font_ui()
            .text_control()
            .text_color(theme.colors.ink_2)
            .child(view)
    }
}

pub(crate) const MARKDOWN: &str = "markdown";

#[cfg(test)]
mod tests {
    use gpui::{Context, Render, TestAppContext, px};

    use super::*;
    use crate::testing::rooted;

    struct Host;

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(u(480.)).child(Markdown::new(
                "readme",
                "# Pupitre\n\nA **server** you own.\n\n- one\n- two\n\n```sh\npupitred status\n```\n\n<b>raw</b>",
            ))
        }
    }

    #[gpui::test]
    fn a_page_is_laid_out_within_its_column(cx: &mut TestAppContext) {
        let (_, cx) = rooted(cx, |_, _| Host);
        let page = cx.debug_bounds(MARKDOWN).expect("the page renders");

        assert!(page.size.height > px(100.), "every block takes its line");
        assert!(page.size.width <= px(480.));
    }
}
