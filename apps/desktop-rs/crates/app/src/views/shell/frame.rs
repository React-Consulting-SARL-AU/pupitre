use gpui::{
    AnyElement, App, Context, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, NavigationDirection, ParentElement, Render, Styled,
    Window, div, prelude::FluentBuilder,
};
use gpui_base::{h_resizable, resizable_panel};
use ui::scale::{on, u};
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, GateScreen, IconButton,
    IconName, LiveRegion, TypeExt, WaitingLine, toast_layer, tooltip_layer,
};

use crate::i18n::{fill, t};
use crate::stores::account::AccountArea;
use crate::stores::announcements::Announcements;
use crate::stores::navigation::{Navigation, SettingsSection, View};
use crate::stores::restarts::Restarts;
use crate::stores::servers::Servers;
use crate::stores::snapshot::{Reading, Snapshot};
use crate::views::band::window_band;
use crate::views::files;
use crate::views::onboarding::{self, Onboarding};
use crate::views::project::page as project_page;
use crate::views::router;
use crate::views::scaffold::refused;
use crate::views::settings::account_gate;
use crate::views::shell::mcp_dialog::mcp_dialog;
use crate::views::shell::palette::{Palette, palette};
use crate::views::shell::restarting::restarting;
use crate::views::shell::restricted::restricted_notice;
use crate::views::shell::shortcuts::shortcuts_dialog;
use crate::views::shell::sidebar::sidebar;
use crate::views::shell::{Back, Forward, OpenPalette, chord};
use crate::views::updates::banner::banner;

const SIDEBAR: f32 = 256.;
const SIDEBAR_MIN: f32 = 208.;
/// At Electron's smallest window (940 px) the page keeps 620 px, enough for a header's title and its actions.
const SIDEBAR_MAX: f32 = 320.;
pub const MAIN_PANEL: &str = "shell-main";
/// The window while the account gate is closed: the gate, or the settings alone.
pub const GATED: &str = "shell-gated";

/// The window: the sidebar beside the page, as wide as the reader leaves it.
pub struct Shell {
    focus: FocusHandle,
}

impl Shell {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.observe(&Navigation::get(cx), |_, _, cx| cx.notify())
            .detach();
        cx.observe(&Servers::get(cx), |_, _, cx| cx.notify())
            .detach();
        cx.observe(&Snapshot::get(cx), |_, _, cx| cx.notify())
            .detach();
        let palette = Palette::get(cx);
        let onboarding = Onboarding::get(cx);
        let announcements = Announcements::get(cx);
        let account = AccountArea::get(cx);
        let restarts = Restarts::get(cx);

        cx.observe(&restarts, |_, _, cx| cx.notify()).detach();
        cx.observe(&palette, |_, _, cx| cx.notify()).detach();
        cx.observe(&onboarding, |_, _, cx| cx.notify()).detach();
        cx.observe(&announcements, |_, _, cx| cx.notify()).detach();
        cx.observe(&account, |_, _, cx| cx.notify()).detach();
        onboarding.update(cx, |onboarding, cx| onboarding.resume(cx));

        Self {
            focus: cx.focus_handle(),
        }
    }
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn reread_button(label: &'static str) -> Button {
    Button::new("reading-retry", label)
        .icon(IconName::RotateCw)
        .size(ButtonSize::Sm)
        .on_click(|_, _, cx| Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx)))
}

/// The settings reached from the gate, as Electron's `SettingsScreen` with `onBack`: back leads to the gate.
fn gated_settings(window: &mut Window, cx: &mut App) -> AnyElement {
    let back = Button::new("gated-settings-back", t(cx).shell.settings_back)
        .icon(IconName::ChevronLeft)
        .size(ButtonSize::Sm)
        .variant(ButtonVariant::Discreet)
        .on_click(|_, _, cx| {
            Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::Dashboard, cx));
        });

    div()
        .flex()
        .flex_col()
        .size_full()
        .child(window_band().pl(u(80.)).child(back))
        .child(div().flex_1().min_h_0().child(crate::views::router::screen(
            View::Settings,
            window,
            cx,
        )))
        .into_any_element()
}

fn history_arrows(cx: &App) -> impl IntoElement {
    let strings = t(cx);
    let navigation = Navigation::get(cx).read(cx);

    div()
        .flex()
        .gap(u(2.))
        .child(
            IconButton::new(
                "history-back",
                IconName::ChevronLeft,
                fill(strings.shell.history_back, &[("shortcut", chord(true))]),
            )
            .variant(ButtonVariant::Discreet)
            .glyph(15.)
            .disabled(!navigation.can_go_back())
            .on_click(|_, window, cx| window.dispatch_action(Box::new(Back), cx)),
        )
        .child(
            IconButton::new(
                "history-forward",
                IconName::ChevronRight,
                fill(strings.shell.history_forward, &[("shortcut", chord(false))]),
            )
            .variant(ButtonVariant::Discreet)
            .glyph(15.)
            .disabled(!navigation.can_go_forward())
            .on_click(|_, window, cx| window.dispatch_action(Box::new(Forward), cx)),
        )
}

/// Electron's `NoServerScreen`, before the first reading or when the server never answered: what is happening, and the way out.
fn unready(reading: &Reading, name: &str, cx: &App) -> AnyElement {
    let words = &t(cx).shell;
    let manage = Button::new("unready-manage", words.unready_manage_servers)
        .icon(IconName::Settings)
        .variant(ButtonVariant::Discreet)
        .on_click(|_, _, cx| {
            Navigation::get(cx).update(cx, |navigation, cx| {
                navigation.open_settings(SettingsSection::Servers, cx);
            });
        });

    match reading {
        Reading::Failed(error) => GateScreen::new(
            "unready",
            words.unready_eyebrow,
            fill(words.unready_not_responding_title, &[("name", name)]),
        )
        .action(manage)
        .child(
            refused("unready-refused", error, cx).retry(t(cx).common.retry, |_, cx| {
                Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
            }),
        )
        .into_any_element(),
        Reading::Waiting | Reading::Read { .. } => GateScreen::new(
            "unready",
            words.unready_eyebrow,
            fill(words.unready_reaching_title, &[("name", name)]),
        )
        .action(manage)
        .child(WaitingLine::new(
            "reading",
            fill(words.unready_reaching_title, &[("name", name)]),
        ))
        .into_any_element(),
    }
}

/// What the shell says to assistive readers, mounted once so a screen that swaps whole does not drop it.
fn live_region(cx: &mut App) -> LiveRegion {
    let announcements = Announcements::get(cx);
    let said = announcements.read(cx);

    LiveRegion::new(said.polite.clone(), said.assertive.clone())
}

fn walk(direction: NavigationDirection, cx: &mut App) {
    if files::walk(direction == NavigationDirection::Back, cx) {
        return;
    }

    Navigation::get(cx).update(cx, |navigation, cx| match direction {
        NavigationDirection::Back => navigation.back(cx),
        NavigationDirection::Forward => navigation.forward(cx),
    });
}

impl Shell {
    fn main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let strings = t(cx);
        let colors = cx.theme().colors;
        let active = Servers::get(cx).read(cx).active().map(str::to_owned);
        let name = Servers::get(cx)
            .read(cx)
            .server()
            .map(|server| server.name.clone())
            .unwrap_or_default();
        let view = Navigation::get(cx).read(cx).view();
        let restarts = Restarts::get(cx);
        let snapshot = Snapshot::get(cx).read(cx);
        let reading = snapshot.reading(active.as_deref());

        let stale = match reading {
            Reading::Read { stale: Some(_), .. } => Some(
                Callout::new(
                    CalloutTone::Warn,
                    fill(strings.shell.stale_message, &[("name", &name)]),
                )
                .action(reread_button(strings.shell.stale_retry)),
            ),
            _ => None,
        };

        let read = reading.snapshot().is_some();
        let restart = active
            .as_deref()
            .and_then(|server| Some((server, restarts.read(cx).of(server)?)));
        // The app's own pages need no server.
        let body = if read || matches!(view, View::Settings | View::Help) {
            router::screen(view, window, cx)
        } else if let Some((server, restart)) = restart {
            restarting(server, &name, restart, cx)
        } else {
            unready(reading, &name, cx)
        };
        let update = read.then(|| banner(cx)).flatten();
        let restricted = restricted_notice(cx);

        div()
            .debug_selector(|| MAIN_PANEL.into())
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .bg(colors.surface)
            .child(window_band().px_2().child(history_arrows(cx)))
            .when_some(stale, |main, stale| {
                main.child(div().flex_none().px_4().pb_2().child(stale))
            })
            .when_some(restricted, |main, restricted| {
                main.child(div().flex_none().px_4().pb_2().child(restricted))
            })
            .when_some(update, |main, update| {
                main.child(div().flex_none().px_4().pb_2().child(update))
            })
            .child(div().relative().flex_1().min_h_0().min_w_0().child(body))
            .into_any_element()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let in_settings = Navigation::get(cx).read(cx).view() == View::Settings;

        // Electron's `shellScreen`: behind the gate only the gate, or the settings alone; no sidebar, no palette,
        // no history, so nothing of the fleet is drawn and no navigation leads past it.
        if let Some(gate) = account_gate(cx) {
            let body = if in_settings {
                gated_settings(window, cx)
            } else {
                gate
            };

            return div()
                .debug_selector(|| GATED.into())
                .size_full()
                .font_ui()
                .text_color(colors.ink)
                .bg(colors.base)
                .child(body)
                .children(mcp_dialog(cx))
                .child(live_region(cx))
                .child(toast_layer(window, cx))
                .child(tooltip_layer(window, cx))
                .into_any_element();
        }

        if Onboarding::get(cx).read(cx).is_open() || Servers::get(cx).read(cx).list().is_empty() {
            if !Onboarding::get(cx).read(cx).is_open() {
                Onboarding::get(cx).update(cx, |onboarding, cx| onboarding.open(cx));
            }

            return div()
                .size_full()
                .font_ui()
                .text_color(colors.ink)
                .bg(colors.base)
                .child(onboarding::flow(window, cx))
                .children(mcp_dialog(cx))
                .child(live_region(cx))
                .child(toast_layer(window, cx))
                .child(tooltip_layer(window, cx))
                .into_any_element();
        }

        let side = sidebar(cx);
        let main = self.main(window, cx);

        div()
            .key_context("Shell")
            .track_focus(&self.focus)
            .on_action(|_: &Back, _, cx| walk(NavigationDirection::Back, cx))
            .on_action(|_: &Forward, _, cx| walk(NavigationDirection::Forward, cx))
            // Captured, so a terminal or an editor under the pointer never swallows the side buttons.
            .capture_any_mouse_down(|event: &MouseDownEvent, _, cx| {
                if let MouseButton::Navigate(direction) = event.button {
                    cx.stop_propagation();
                    walk(direction, cx);
                }
            })
            .on_action(|_: &OpenPalette, window, cx| {
                Palette::get(cx).update(cx, |palette, cx| palette.open(window, cx));
            })
            .capture_key_down(|event: &KeyDownEvent, _, cx| {
                let moved = Navigation::get(cx).read(cx).view() == View::Project
                    && project_page(cx).is_some_and(|page| {
                        page.update(cx, |page, cx| page.shortcut(&event.keystroke, cx))
                    });

                if moved {
                    cx.stop_propagation();
                }
            })
            .size_full()
            .font_ui()
            .text_color(colors.ink)
            .bg(colors.base)
            .child(
                h_resizable("shell")
                    .child(
                        resizable_panel()
                            .size(on(SIDEBAR, window))
                            .size_range(on(SIDEBAR_MIN, window)..on(SIDEBAR_MAX, window))
                            .child(side),
                    )
                    .child(resizable_panel().min_w_0().child(main)),
            )
            .child(palette(cx))
            .children(shortcuts_dialog(cx))
            .children(mcp_dialog(cx))
            .child(live_region(cx))
            .child(toast_layer(window, cx))
            .child(tooltip_layer(window, cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext as _, Modifiers, TestAppContext};

    use super::*;
    use crate::i18n::Locale;
    use crate::stores::navigation::View;
    use crate::testing::{press, settle, shell_window};
    use crate::views::shell::sidebar::SERVER_GROUPS;

    #[gpui::test]
    fn a_closed_gate_holds_every_page_but_the_settings(cx: &mut TestAppContext) {
        let cx = shell_window(Locale::En, cx);
        let signed_out = platform::AccountState {
            build: platform::BuildKind::Production,
            console_url: "https://platform.invalid/dashboard".to_owned(),
            view: platform::AccountView::default(),
            usage: platform::UsageRight::Absent {
                console_url: "https://platform.invalid/dashboard".to_owned(),
            },
            refusal: None,
            sealed: true,
        };
        let drawn = |view: View, cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| {
                Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(view, cx));
            });
            settle(&cx.executor());
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });

            cx.debug_bounds(ui::PAGE_HEADING).is_some()
        };

        cx.update(|_, cx| {
            AccountArea::get(cx).update(cx, |area, cx| area.hold_at_gate(signed_out, cx));
        });

        assert!(
            !drawn(View::Dashboard, cx),
            "the gate stands in for the dashboard"
        );
        assert!(drawn(View::Settings, cx), "the settings stay reachable");
    }

    #[gpui::test]
    fn a_restart_takes_every_page_of_its_server_and_no_other(cx: &mut TestAppContext) {
        let cx = shell_window(Locale::En, cx);
        let restarting = |cx: &mut gpui::VisualTestContext| {
            crate::testing::draw(cx);
            cx.debug_bounds(crate::views::shell::restarting::RESTARTING)
                .is_some()
        };
        let go = |view: View, cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| {
                Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(view, cx));
            });
        };

        cx.update(|_, cx| crate::stores::restarts::begin("demo-atelier", None, cx));

        for view in [
            View::Dashboard,
            View::Services,
            View::Files,
            View::Terminals,
        ] {
            go(view, cx);
            assert!(restarting(cx), "{view:?}");
        }

        go(View::Settings, cx);
        assert!(!restarting(cx), "the app's own pages stay");
        assert!(cx.debug_bounds(ui::PAGE_HEADING).is_some());

        go(View::Dashboard, cx);
        cx.update(|_, cx| {
            Servers::get(cx).update(cx, |servers, cx| servers.activate("demo-labo", cx));
            crate::testing::show_recording("demo-labo", cx);
        });
        assert!(!restarting(cx), "another server works meanwhile");

        cx.update(|_, cx| {
            Servers::get(cx).update(cx, |servers, cx| servers.activate("demo-atelier", cx));
        });
        assert!(restarting(cx), "coming back finds the restart");
    }

    #[gpui::test]
    fn the_sidebar_holds_back_the_servers_pages_until_it_answers(cx: &mut TestAppContext) {
        cx.update(|cx| crate::testing::app(Locale::Fr, cx));

        let (_, window) = cx.add_window_view(|window, cx| {
            let shell = cx.new(Shell::new);
            gpui_base::Root::new(shell, window, cx)
        });
        let drawn = |window: &mut gpui::VisualTestContext| {
            settle(&window.executor());
            window.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });

            window.debug_bounds(SERVER_GROUPS).is_some()
        };

        assert!(
            !drawn(window),
            "the server's pages, projects and terminals wait for its snapshot"
        );
        assert!(
            window.debug_bounds(MAIN_PANEL).is_some(),
            "the connection screen is drawn meanwhile"
        );

        window.update(|_, cx| crate::testing::show_recording("demo-atelier", cx));

        assert!(drawn(window), "a server that answered shows its pages");
    }

    #[gpui::test]
    fn the_palette_opens_on_its_chord_and_goes_where_it_is_told(cx: &mut TestAppContext) {
        let cx = shell_window(Locale::En, cx);

        cx.dispatch_action(OpenPalette);
        settle(&cx.executor());

        assert!(cx.update(|_, cx| Palette::get(cx).read(cx).is_open()));

        cx.update(|_, cx| {
            Palette::get(cx).update(cx, |palette, cx| palette.close(cx));
            crate::views::shell::palette::go(
                &crate::views::shell::palette::Target::View(View::Services),
                cx,
            );
        });

        assert!(!cx.update(|_, cx| Palette::get(cx).read(cx).is_open()));
        assert_eq!(
            cx.update(|_, cx| Navigation::get(cx).read(cx).view()),
            View::Services
        );
    }

    #[gpui::test]
    fn tab_walks_the_focus_through_the_window(cx: &mut TestAppContext) {
        let cx = shell_window(Locale::En, cx);
        let first = cx.update(|window, cx| window.focused(cx));

        press("tab", cx);

        let second = cx.update(|window, cx| window.focused(cx));

        press("tab", cx);

        let third = cx.update(|window, cx| window.focused(cx));

        assert!(second.is_some());
        assert_ne!(first, second);
        assert_ne!(second, third);
    }

    #[gpui::test]
    fn the_history_keys_walk_back_and_forward(cx: &mut TestAppContext) {
        let cx = shell_window(Locale::En, cx);

        cx.update(|_, cx| {
            Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::Services, cx));
        });
        cx.dispatch_action(Back);

        assert_eq!(
            cx.update(|_, cx| Navigation::get(cx).read(cx).view()),
            View::Dashboard
        );

        cx.dispatch_action(Forward);

        assert_eq!(
            cx.update(|_, cx| Navigation::get(cx).read(cx).view()),
            View::Services
        );
    }

    #[gpui::test]
    fn the_mouse_side_buttons_walk_back_and_forward(cx: &mut TestAppContext) {
        let cx = shell_window(Locale::En, cx);
        let view = |cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| Navigation::get(cx).read(cx).view())
        };
        let on_the_page = gpui::point(gpui::px(600.), gpui::px(300.));
        let side = |direction| MouseButton::Navigate(direction);

        cx.update(|_, cx| {
            Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::Services, cx));
        });
        cx.simulate_mouse_down(
            on_the_page,
            side(NavigationDirection::Back),
            Modifiers::none(),
        );

        assert_eq!(view(cx), View::Dashboard);

        cx.simulate_mouse_down(
            on_the_page,
            side(NavigationDirection::Forward),
            Modifiers::none(),
        );

        assert_eq!(view(cx), View::Services);
    }
}
