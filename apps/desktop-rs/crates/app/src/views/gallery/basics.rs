use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, Fact, FactList,
    IconButton, IconName, Inset, Look, Panel, ScrollArea, Section, Spinner, StatePill, StatusDot,
    StatusShape, Tab, TabBar, TabbedPane, Tone, TypeExt, VirtualList, WaitingLine,
};

use super::{Gallery, id, row, slot};

const LOOKS: [(&str, Look, bool, bool); 6] = [
    ("rest", Look::Live, false, false),
    ("hover", Look::Hover, false, false),
    ("pressed", Look::Pressed, false, false),
    ("focused", Look::Focused, false, false),
    ("disabled", Look::Live, true, false),
    ("loading", Look::Live, false, true),
];

const VARIANTS: [(&str, ButtonVariant); 5] = [
    ("default", ButtonVariant::Default),
    ("inverse", ButtonVariant::Inverse),
    ("discreet", ButtonVariant::Discreet),
    ("danger", ButtonVariant::Danger),
    ("destructive", ButtonVariant::Destructive),
];

impl Gallery {
    pub(super) fn buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut panel = Panel::new().inset(Inset::Lg).gap_3();

        for (variant_name, variant) in VARIANTS {
            let mut line = row(variant_name, cx);

            for (look_name, look, disabled, loading) in LOOKS {
                line = line.child(
                    Button::new(id(&["button", variant_name, look_name]), look_name)
                        .icon(IconName::Play)
                        .variant(variant)
                        .look(look)
                        .disabled(disabled)
                        .loading(loading),
                );
            }

            panel = panel.child(line);
        }

        panel = panel.child(
            row("small", cx)
                .child(
                    Button::new("button-small", "Restart")
                        .icon(IconName::RotateCw)
                        .size(ButtonSize::Sm),
                )
                .child(
                    Button::new("button-small-inverse", "Pull and reinstall")
                        .icon(IconName::Download)
                        .size(ButtonSize::Sm)
                        .variant(ButtonVariant::Inverse),
                )
                .child(
                    Button::new("button-hint", "Clear the logs")
                        .icon(IconName::Eraser)
                        .size(ButtonSize::Sm)
                        .hint("A button whose words need more carries a bubble"),
                ),
        );

        Section::new("Button").child(panel).into_any_element()
    }

    pub(super) fn icon_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut panel = Panel::new().inset(Inset::Lg).gap_3();

        for (variant_name, variant) in VARIANTS.into_iter().take(4) {
            let mut line = row(variant_name, cx);

            for (look_name, look, disabled, loading) in LOOKS {
                line = line.child(
                    IconButton::new(
                        id(&["icon", variant_name, look_name]),
                        IconName::Copy,
                        format!("{variant_name}, {look_name}"),
                    )
                    .variant(variant)
                    .look(look)
                    .disabled(disabled)
                    .loading(loading),
                );
            }

            panel = panel.child(line);
        }

        panel = panel
            .child(row("toggled", cx).child(
                IconButton::new("icon-toggled", IconName::Lock, "Toggled on").toggled(true),
            ));

        Section::new("IconButton + Tooltip")
            .child(panel)
            .into_any_element()
    }

    pub(super) fn tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let names = [
            ("Overview", IconName::LayoutGrid, 0),
            ("Console", IconName::ScrollText, 0),
            ("Diff", IconName::GitBranch, 3),
        ];
        let mut bar = TabBar::new("gallery-tabs", "Gallery tabs");

        for (index, (name, icon, count)) in names.into_iter().enumerate() {
            let entity = cx.entity();

            bar = bar.child(
                Tab::new(id(&["tab", name]), name)
                    .icon(icon)
                    .count(count)
                    .selected(self.tab == index)
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |gallery, cx| {
                            gallery.tab = index;
                            cx.notify();
                        });
                    }),
            );
        }

        let forced = TabBar::new("gallery-tab-looks", "Tab looks")
            .child(Tab::new("tab-rest", "rest"))
            .child(Tab::new("tab-hover", "hover").look(Look::Hover))
            .child(Tab::new("tab-focused", "focused").look(Look::Focused))
            .child(Tab::new("tab-selected", "selected").selected(true));

        let pages = [
            "Servers",
            "Account",
            "Connections",
            "Appearance",
            "Terminal",
            "SSH",
            "AI agents",
            "Notifications",
            "Start-up",
        ];
        let mut long = TabBar::new("gallery-tab-long", "Settings")
            .selected(8)
            .backdrop(cx.theme().colors.surface)
            .arrow_labels("Onglets précédents", "Onglets suivants");

        for (index, page) in pages.iter().enumerate() {
            long = long.child(Tab::new(id(&["tab-long", page]), *page).selected(index == 8));
        }

        let column = TabbedPane::new(
            TabBar::new("gallery-tab-column", "Settings")
                .child(Tab::new("column-rest", "Servers").vertical())
                .child(
                    Tab::new("column-hover", "Account")
                        .vertical()
                        .look(Look::Hover),
                )
                .child(
                    Tab::new("column-focused", "Connections")
                        .vertical()
                        .look(Look::Focused),
                )
                .child(
                    Tab::new("column-selected", "Appearance")
                        .vertical()
                        .selected(true),
                )
                .child(
                    Tab::new("column-long", "Notifications and start-up behaviour")
                        .vertical()
                        .count(2),
                ),
        )
        .child(
            div()
                .text_small()
                .text_color(cx.theme().colors.ink_3)
                .child("The selected page sits here, no wider than a reading line."),
        );

        Section::new("Tabs")
            .child(
                Panel::new()
                    .inset(Inset::Lg)
                    .gap_4()
                    .child(bar)
                    .child(forced)
                    .child(row("too long", cx).child(slot().max_w(u(420.)).child(long)))
                    .child(column),
            )
            .into_any_element()
    }

    pub(super) fn status(&self, cx: &mut Context<Self>) -> AnyElement {
        let shapes = [
            ("filled", StatusShape::Filled, Tone::Ok),
            ("empty", StatusShape::Empty, Tone::Neutral),
            ("struck", StatusShape::Struck, Tone::Danger),
            ("breathing", StatusShape::Breathing, Tone::Warn),
            ("ringed", StatusShape::Ringed, Tone::Warn),
        ];
        let mut dots = row("dots", cx);
        let mut pills = row("pills", cx).flex_wrap();

        for (name, shape, tone) in shapes {
            dots = dots.child(StatusDot::new(shape, tone).size(12.).id(id(&["dot", name])));
            pills = pills.child(StatePill::new(id(&["pill", name]), shape, tone, name));
        }

        Section::new("Status")
            .child(
                Panel::new()
                    .inset(Inset::Lg)
                    .gap_3()
                    .child(dots)
                    .child(pills)
                    .child(
                        row("spinner", cx).child(Spinner::new("spinner", cx.theme().colors.ink_3)),
                    )
                    .child(
                        row("waiting", cx)
                            .child(WaitingLine::new("waiting", "We are looking at the machine")),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn surfaces(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;

        Section::new("Section · Panel · Fact")
            .aside(
                div()
                    .font_data()
                    .text_small()
                    .text_color(colors.ink_3)
                    .child("flyleaf/api · github.com/flyleaf/api"),
            )
            .action(Button::new("section-action", "Publish another port").size(ButtonSize::Sm))
            .child(
                Panel::new().child(
                    FactList::new()
                        .child(Fact::new("start", "bun run dev"))
                        .child(Fact::new("install", "bun install"))
                        .child(Fact::new("port", "127.0.0.1:3000"))
                        .child(Fact::new("uptime", "7 h")),
                ),
            )
            .child(
                Panel::new()
                    .list()
                    .child(div().p_4().child("A row of a list panel"))
                    .child(div().p_4().child("Rows are parted by a line, edge to edge")),
            )
            .into_any_element()
    }

    pub(super) fn callouts(&self) -> AnyElement {
        Section::new("Callout")
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(Callout::new(
                        CalloutTone::Info,
                        "Information that decides nothing",
                    ))
                    .child(Callout::new(CalloutTone::Ok, "The connection came back"))
                    .child(
                        Callout::new(CalloutTone::Warn, "Port 3010 is held by intranet/client")
                            .fix(Some(
                                "Stop intranet/client, or give vite-starter another port.",
                            )),
                    )
                    .child(
                        Callout::new(
                            CalloutTone::Danger,
                            "The configuration is not the shape this agent reads.",
                        )
                        .fix(Some("sudo -n pupitred migrate"))
                        .action(
                            Button::new("callout-retry", "Retry")
                                .icon(IconName::RotateCw)
                                .size(ButtonSize::Sm),
                        ),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn scrolling(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let lines = (1..=80).map(|index| {
            div()
                .px_4()
                .py_1()
                .font_data()
                .text_small()
                .text_color(colors.ink_2)
                .child(format!(
                    "{index:>3}  GET /api/invoices/{} 200 {}ms",
                    1000 + index * 7,
                    3 + index % 40
                ))
        });

        let virtual_rows = VirtualList::new("gallery-virtual", 10_000, move |range, _, cx| {
            let colors = cx.theme().colors;

            range
                .map(|index| {
                    div()
                        .h(u(28.))
                        .px_4()
                        .flex()
                        .items_center()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink_2)
                        .child(format!("row {index:>5} of 10 000"))
                        .into_any_element()
                })
                .collect()
        });

        Section::new("ScrollArea · VirtualList")
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .h(u(240.))
                            .rounded(u(ui::tokens::RADIUS_MD))
                            .border_1()
                            .border_color(colors.line)
                            .bg(colors.sunken)
                            .overflow_hidden()
                            .child(ScrollArea::new("gallery-scroll").child(div().children(lines))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h(u(240.))
                            .rounded(u(ui::tokens::RADIUS_MD))
                            .border_1()
                            .border_color(colors.line)
                            .bg(colors.sunken)
                            .overflow_hidden()
                            .child(virtual_rows),
                    ),
            )
            .into_any_element()
    }
}
