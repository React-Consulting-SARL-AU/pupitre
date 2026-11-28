//! `cargo test -p pupitre-desktop zoom_shots -- --ignored`: the screens and the overlays drawn with Metal at the
//! interface zooms, into `target/screenshots`.

use std::time::Duration;

use gpui::{
    AppContext, Context, ElementId, InteractiveElement, IntoElement, Modifiers, MouseMoveEvent,
    ParentElement, PlatformInput, Render, Styled, Window, div, point, px,
};
use terminal::run::TabKind;
use ui::scale::u;
use ui::{
    Button, ConfirmDialog, IconName, Menu, MenuItem, MenuTrigger, Popover, tooltip_layer,
    with_pointer_tooltip,
};

use crate::i18n::Locale;
use crate::screenshots::{capture, headless, open};
use crate::stores::navigation::{Navigation, ProjectTab, SettingsSection, View};
use crate::testing;
use crate::views::project::harsh::{harsh, harsh_git};
use crate::views::shell::Shell;
use crate::views::terminals::Terminals;

const ZOOMS: [f32; 4] = [0.8, 1., 1.25, 1.5];
/// The design width of the window, widened by each zoom so the page keeps the same room.
const WIDTH: f32 = 1180.;
const HEIGHT: f32 = 840.;

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn zoom_shots_screens() {
    for zoom in ZOOMS {
        let mut cx = headless();

        cx.update(|cx| {
            testing::app(Locale::Fr, cx);
            testing::show_recording("demo-atelier", cx);
        });

        let window = open(&mut cx, WIDTH * zoom, HEIGHT * zoom, |_, cx| {
            cx.new(Shell::new)
        });
        let page = cx.update(|cx| {
            ui::scale::set(zoom, cx);
            harsh(cx)
        });

        cx.run_until_parked();
        cx.update(|cx| harsh_git(&page, cx));
        capture(&mut cx, window, &format!("zoom-{zoom}-project"));

        cx.update(|cx| {
            Navigation::get(cx).update(cx, |navigation, cx| {
                navigation.go_to(View::Settings, cx);
                navigation.set_settings_section(SettingsSection::Servers, cx);
            });
        });
        capture(&mut cx, window, &format!("zoom-{zoom}-settings"));

        cx.update(|cx| {
            Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::Dashboard, cx))
        });
        capture(&mut cx, window, &format!("zoom-{zoom}-dashboard"));

        cx.update(|cx| {
            Terminals::get(cx).update(cx, |terminals, cx| {
                terminals.open(None, TabKind::Shell, None, cx);
            });
        });
        cx.advance_clock(Duration::from_millis(500));
        capture(&mut cx, window, &format!("zoom-{zoom}-terminal"));

        cx.update(|cx| page.update(cx, |page, cx| page.set_tab(ProjectTab::Overview, cx)));
    }
}

/// A menu, a popover and a dialog held open, and a bubble under the pointer, at 125 %: each must sit by its
/// trigger, not where it would at 100 %.
struct Overlays;

const TOOLTIP_TRIGGER: f32 = 48.;

impl Render for Overlays {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = ElementId::Name("zoom-tooltip".into());
        let trigger = with_pointer_tooltip(
            div()
                .id(id.clone())
                .absolute()
                .top(u(TOOLTIP_TRIGGER))
                .left(u(TOOLTIP_TRIGGER))
                .child(Button::new("zoom-tooltip-button", "Retirer").icon(IconName::Trash2)),
            &id,
            "Retirer du registre".into(),
            window,
            cx,
        );

        div()
            .size_full()
            .relative()
            .child(trigger)
            .child(
                div().absolute().top(u(48.)).left(u(360.)).child(
                    Menu::new(
                        "zoom-menu",
                        "Ouvrir dans",
                        MenuTrigger::Button(IconName::ExternalLink),
                    )
                    .item(MenuItem::new("code", "VS Code"))
                    .item(MenuItem::new("cursor", "Cursor"))
                    .item(MenuItem::new("zed", "Zed"))
                    .open(true),
                ),
            )
            .child(
                div().absolute().top(u(48.)).left(u(640.)).child(
                    Popover::new(
                        "zoom-popover",
                        Button::new("zoom-popover-button", "Détails"),
                    )
                    .content(|_, _, _| div().p_4().child("Le port 3000 est pris par vite."))
                    .open(true),
                ),
            )
            .child(ConfirmDialog::new(
                "zoom-dialog",
                "Retirer le projet",
                "Le dossier reste sur le serveur.",
                "Retirer",
                "Annuler",
                true,
            ))
            .child(tooltip_layer(window, cx))
    }
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn zoom_shots_overlays() {
    for zoom in [1., 1.25] {
        let mut cx = headless();

        cx.update(|cx| testing::app(Locale::Fr, cx));

        let window = open(&mut cx, WIDTH * zoom, HEIGHT * zoom, |_, cx| {
            cx.new(|_| Overlays)
        });

        cx.update(|cx| ui::scale::set(zoom, cx));
        cx.run_until_parked();

        let over = (TOOLTIP_TRIGGER + 12.) * zoom;

        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: point(px(over), px(over)),
                    pressed_button: None,
                    modifiers: Modifiers::none(),
                }),
                cx,
            );
        })
        .unwrap_or_else(|error| panic!("{error}"));
        cx.advance_clock(Duration::from_millis(400));
        capture(&mut cx, window, &format!("zoom-{zoom}-overlays"));
    }
}
