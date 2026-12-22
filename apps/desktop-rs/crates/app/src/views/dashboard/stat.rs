use gpui::{
    AnyElement, App, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, prelude::FluentBuilder, relative, svg,
};
use ui::scale::u;
use ui::{ActiveTheme, Clipped, IconName, Label, Panel, TypeExt};

/// The figure's size while it fits, and the size it shrinks to before it is cut.
const VALUE_LARGE: f32 = 20.;
const VALUE_SMALL: f32 = 15.;

/// Electron's `DashboardStat`: a figure, its detail, its gauge, and what to do when it alerts.
#[derive(IntoElement)]
pub struct Stat {
    icon: IconName,
    title: SharedString,
    value: SharedString,
    detail: SharedString,
    share: Option<f32>,
    alert: bool,
    remedy: Option<AnyElement>,
}

impl Stat {
    pub fn new(
        icon: IconName,
        title: impl Into<SharedString>,
        value: impl Into<SharedString>,
        detail: impl Into<SharedString>,
    ) -> Self {
        Self {
            icon,
            title: title.into(),
            value: value.into(),
            detail: detail.into(),
            share: None,
            alert: false,
            remedy: None,
        }
    }

    pub fn gauge(mut self, share: f32, alert: bool) -> Self {
        self.share = Some(share);
        self.alert = alert;
        self
    }

    pub fn remedy(mut self, remedy: impl IntoElement) -> Self {
        self.remedy = Some(remedy.into_any_element());
        self
    }
}

impl RenderOnce for Stat {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        let alert = self.alert;
        let value_id = ElementId::Name(format!("stat-{}", self.title).into());

        let gauge = self.share.map(|share| {
            let filled = (share * 100.).clamp(2., 100.);

            div()
                .mt(u(10.))
                .h(u(4.))
                .rounded_full()
                .overflow_hidden()
                .bg(colors.sunken)
                .child(
                    div()
                        .h_full()
                        .rounded_full()
                        .w(relative(filled / 100.))
                        .bg(if alert { colors.warn } else { colors.ink_3 }),
                )
        });

        Panel::new()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .text_color(colors.ink_3)
                    .child(
                        svg()
                            .path(self.icon.path())
                            .size(u(12.))
                            .text_color(colors.ink_3),
                    )
                    .child(Label::new(self.title)),
            )
            .child(
                div()
                    .mt(u(6.))
                    .flex()
                    .min_w_0()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(colors.ink)
                    .child(Clipped::new(value_id, self.value).fit(VALUE_LARGE, VALUE_SMALL)),
            )
            .child(
                div()
                    .font_data()
                    .text_small()
                    .text_color(colors.ink_3)
                    .child(self.detail),
            )
            .children(gauge)
            .when(alert, |panel| panel.children(self.remedy))
    }
}

/// What the reader can do about a figure that alerts, under it.
pub fn remedy(text: impl Into<SharedString>, actions: Vec<AnyElement>, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;

    div()
        .mt_3()
        .pt_3()
        .border_t_1()
        .border_color(colors.line)
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_small()
                .line_height(relative(1.6))
                .text_color(colors.ink_2)
                .child(text.into()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .children(actions),
        )
        .into_any_element()
}
