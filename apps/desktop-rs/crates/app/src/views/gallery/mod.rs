mod basics;
mod charts;
mod data;
mod flows;
mod forms;
mod lists;
mod overlays;
mod parity;

use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Render, SharedString, Styled,
    Window, div,
};
use ui::scale::u;
use ui::{
    ActiveTheme, Appearance, IconButton, IconName, Label, ScrollArea, Sort, Theme, TypeExt,
    toast_layer, tooltip_layer,
};

use crate::views::band::window_band;

/// Every primitive in every state, on both themes: a development page, not a screen of the product.
pub struct Gallery {
    tab: usize,
    exposure: SharedString,
    engine: SharedString,
    region: Option<SharedString>,
    dialog: bool,
    removing: bool,
    palette: bool,
    picked: Option<SharedString>,
    sort: Option<Sort>,
    details: bool,
    unit: SharedString,
    mode: SharedString,
    rows: Vec<SharedString>,
}

impl Gallery {
    pub fn new() -> Self {
        Self {
            tab: 0,
            exposure: "gate".into(),
            engine: "db.postgres".into(),
            region: None,
            dialog: false,
            removing: false,
            palette: false,
            picked: None,
            sort: None,
            details: true,
            unit: "gb".into(),
            mode: "gate".into(),
            rows: lists::ROWS.map(SharedString::from).to_vec(),
        }
    }
}

fn id(parts: &[&str]) -> ElementId {
    ElementId::Name(parts.join("-").into())
}

fn row(caption: &str, cx: &mut Context<Gallery>) -> gpui::Div {
    div().flex().items_center().gap_3().child(
        div()
            .w(u(96.))
            .flex_none()
            .font_data()
            .text_caption()
            .text_color(cx.theme().colors.ink_3)
            .child(caption.to_owned()),
    )
}

/// What a row shows beside its caption, free to shrink with the window.
fn slot() -> gpui::Div {
    div().flex_1().min_w_0()
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let dark = cx.theme().appearance == Appearance::Dark;

        let theme_switch = IconButton::new(
            "gallery-theme",
            IconName::Settings,
            if dark {
                "Show the light theme"
            } else {
                "Show the dark theme"
            },
        )
        .toggled(dark)
        .on_click(move |_, _, cx| {
            Theme::apply(
                if dark {
                    Appearance::Light
                } else {
                    Appearance::Dark
                },
                cx,
            );
        });

        let sections: Vec<AnyElement> = vec![
            self.buttons(cx),
            self.icon_buttons(cx),
            self.tabs(cx),
            self.status(cx),
            self.surfaces(cx),
            self.callouts(),
            self.notices(cx),
            self.pages(cx),
            self.text_fields(window, cx),
            self.fields(window, cx),
            self.toggles(cx),
            self.choices(window, cx),
            self.dialogs(cx),
            self.floating(cx),
            self.palette(window, cx),
            self.readings(cx),
            charts::charts(cx),
            self.readers(cx),
            self.flows(cx),
            self.scrolling(cx),
            self.lists(cx),
        ];

        div()
            .flex()
            .flex_col()
            .size_full()
            .font_ui()
            .text_color(colors.ink)
            .bg(colors.base)
            .child(
                window_band()
                    .justify_end()
                    .gap_3()
                    .px_4()
                    .bg(colors.surface)
                    .border_b_1()
                    .border_color(colors.line)
                    .child(Label::new("Gallery"))
                    .child(theme_switch),
            )
            .child(
                div().flex_1().min_h_0().child(
                    ScrollArea::new("gallery-page").child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(u(32.))
                            .px_8()
                            .py_6()
                            .children(sections),
                    ),
                ),
            )
            .child(toast_layer(window, cx))
            .child(tooltip_layer(window, cx))
    }
}
