use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, div, prelude::FluentBuilder, svg,
};
use ui::scale::u;
use ui::{
    ActiveTheme, IconName, Menu, MenuItem, MenuTrigger, StatusDot, StatusShape, Tone, TypeExt,
};

use crate::fleet::Server;
use crate::i18n::{fill, t};
use crate::stores::navigation::{Navigation, SettingsSection};
use crate::stores::servers::Servers;

const MANAGE: &str = "manage";
const SERVER: &str = "server:";

/// The server being driven, and the menu that drives another; the menu floats over the page.
pub fn server_switch(cx: &mut App) -> AnyElement {
    let strings = t(cx);
    let held = Servers::get(cx).read(cx);
    let server = held.server().cloned();
    let active = held.active().map(str::to_owned);
    let open = held.switching();
    let label = server.as_ref().map_or_else(
        || strings.shell.sidebar_no_server.to_owned(),
        |server| fill(strings.shell.switch_label, &[("name", &server.name)]),
    );

    let mut menu = Menu::new(
        "server-switch",
        label.clone(),
        MenuTrigger::Custom(card(server.as_ref(), &label, open, cx)),
    )
    .heading(strings.shell.switch_menu)
    .open(open)
    .on_open_change(|open, _, cx| {
        Servers::get(cx).update(cx, |servers, cx| {
            servers.set_switching(open, cx);
        });
    })
    .on_pick(|value, _, cx| pick(value, cx));

    for server in held.list() {
        let current = active.as_deref() == Some(server.id.as_str());
        let (shape, tone) = if current {
            (StatusShape::Filled, Tone::Ok)
        } else {
            (StatusShape::Empty, Tone::Neutral)
        };

        menu = menu.item(
            MenuItem::new(format!("{SERVER}{}", server.id), server.name.clone())
                .leading(StatusDot::new(shape, tone).size(9.))
                .detail(server.host.clone())
                .current(current),
        );
    }

    div()
        .mx_2()
        .mb_1()
        .child(
            menu.item(
                MenuItem::new(MANAGE, strings.shell.switch_manage)
                    .icon(IconName::Settings)
                    .parted(true),
            ),
        )
        .into_any_element()
}

fn pick(value: &SharedString, cx: &mut App) {
    if let Some(id) = value.strip_prefix(SERVER) {
        Servers::get(cx).update(cx, |servers, cx| servers.activate(id, cx));
        return;
    }

    Navigation::get(cx).update(cx, |navigation, cx| {
        navigation.open_settings(SettingsSection::Servers, cx);
    });
}

fn card(server: Option<&Server>, label: &str, open: bool, cx: &App) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;

    let detail = div()
        .flex()
        .min_w_0()
        .items_baseline()
        .gap(u(6.))
        .text_caption()
        .text_color(colors.ink_3)
        .child(
            div()
                .flex_none()
                .font_data()
                .child(server.map_or("—".to_owned(), |server| server.host.clone())),
        )
        .when_some(
            server.and_then(Server::organization),
            |detail, organization| {
                detail
                    .child(div().flex_none().text_color(colors.ink_4).child("·"))
                    .child(div().min_w_0().truncate().child(organization.to_owned()))
            },
        );

    gpui_base::Button::new("server-switch-card")
        .accessibility_label(label.to_owned())
        .debug_selector(|| "server-switch".into())
        .w_full()
        .flex()
        .items_center()
        .justify_start()
        .gap(u(10.))
        .rounded(u(ui::tokens::RADIUS_MD))
        .border_1()
        .border_color(if open {
            colors.line_strong
        } else {
            colors.line
        })
        .bg(if open { colors.raised } else { colors.base })
        .px(u(10.))
        .py_2()
        .line_height(gpui::relative(1.25))
        .hover(|style| style.border_color(colors.line_strong).bg(colors.raised))
        .focus_visible(|style| style.border_color(colors.ink))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(u(2.))
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_control()
                        .text_color(colors.ink)
                        .child(server.map_or_else(
                            || strings.shell.sidebar_no_server.to_owned(),
                            |server| server.name.clone(),
                        )),
                )
                .child(detail),
        )
        .child(
            svg()
                .path(IconName::ChevronsUpDown.path())
                .size(u(13.))
                .flex_none()
                .text_color(colors.ink_4),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use super::*;
    use crate::i18n::Locale;
    use crate::testing::{press, shell_window};

    fn opened(cx: &mut TestAppContext) -> &mut VisualTestContext {
        let cx = shell_window(Locale::En, cx);
        let card = cx
            .debug_bounds("server-switch")
            .unwrap_or_else(|| panic!("the sidebar shows the server card"));

        cx.simulate_click(card.center(), Modifiers::none());
        cx.run_until_parked();

        assert!(cx.debug_bounds("menu").is_some(), "a press opens the menu");
        cx
    }

    fn active(cx: &mut VisualTestContext) -> Option<String> {
        cx.update(|_, cx| Servers::get(cx).read(cx).active().map(str::to_owned))
    }

    #[gpui::test]
    fn escape_closes_the_server_menu(cx: &mut TestAppContext) {
        let cx = opened(cx);

        press("escape", cx);

        assert!(cx.debug_bounds("menu").is_none());
        assert!(!cx.update(|_, cx| Servers::get(cx).read(cx).switching()));
    }

    #[gpui::test]
    fn the_arrows_reach_another_server_and_enter_drives_it(cx: &mut TestAppContext) {
        let cx = opened(cx);

        press("down", cx);
        press("enter", cx);

        assert_eq!(active(cx).as_deref(), Some("demo-labo"));
        assert!(cx.debug_bounds("menu").is_none());
    }
}
