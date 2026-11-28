use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div};
use gpui_base::input::InputState;
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, CalloutTone, Command, CommandPalette,
    ConfirmButton, ContextMenu, Dialog, DialogWidth, Hint, IconName, Inset, Menu, MenuItem,
    MenuTrigger, Panel, Popover, Section, StatusDot, StatusShape, Toast, Tone, TypeExt,
};

use super::{Gallery, row};

/// A handler that writes into the gallery and draws it again.
fn update(
    cx: &mut Context<Gallery>,
    write: impl Fn(&mut Gallery) + 'static,
) -> impl Fn(&mut Window, &mut gpui::App) + 'static {
    let gallery = cx.entity().downgrade();

    move |_, cx| {
        gallery
            .update(cx, |gallery, cx| {
                write(gallery);
                cx.notify();
            })
            .ok();
    }
}

impl Gallery {
    pub(super) fn dialogs(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = update(cx, |gallery| gallery.dialog = true);
        let close = update(cx, |gallery| gallery.dialog = false);
        let done = update(cx, |gallery| gallery.dialog = false);
        let start = update(cx, |gallery| gallery.removing = true);

        let dialog = Dialog::new("gallery-dialog", "Rename the server", self.dialog)
            .width(DialogWidth::Narrow)
            .on_close(close)
            .action(
                Button::new("gallery-dialog-done", "Rename")
                    .variant(ButtonVariant::Inverse)
                    .on_click(move |_, window, cx| done(window, cx)),
            )
            .child(
                div()
                    .text_control()
                    .child("The name shows in the sidebar and in the menu that switches servers."),
            );

        let panel = Panel::new()
            .inset(Inset::Lg)
            .gap_3()
            .child(
                row("dialog", cx).child(
                    Button::new("gallery-dialog-open", "Rename")
                        .on_click(move |_, window, cx| open(window, cx)),
                ),
            )
            .child(
                row("confirm", cx).child(
                    ConfirmButton::new(
                        "gallery-confirm",
                        "Remove the project",
                        "The folder stays on the server; only Pupitre forgets it.",
                        "Remove",
                        "Cancel",
                    )
                    .working(self.removing)
                    .on_confirm(move |window, cx| start(window, cx)),
                ),
            )
            .child(
                row("confirm off", cx).child(
                    ConfirmButton::new(
                        "gallery-confirm-off",
                        "Remove the project",
                        "",
                        "Remove",
                        "Cancel",
                    )
                    .disabled(true),
                ),
            )
            .child(dialog);

        Section::new("Dialog · ConfirmButton")
            .child(panel)
            .into_any_element()
    }

    pub(super) fn floating(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let pick = |cx: &mut Context<Self>| {
            let gallery = cx.entity().downgrade();

            move |value: &SharedString, _: &mut Window, cx: &mut gpui::App| {
                let value = value.clone();

                gallery
                    .update(cx, |gallery, cx| {
                        gallery.picked = Some(value);
                        cx.notify();
                    })
                    .ok();
            }
        };
        let items = || {
            [
                MenuItem::new("restart", "Restart").icon(IconName::RotateCw),
                MenuItem::new("pull", "Pull")
                    .icon(IconName::Download)
                    .disabled(true),
                MenuItem::new("logs", "Clear the logs").icon(IconName::Eraser),
                MenuItem::new("remove", "Remove")
                    .icon(IconName::X)
                    .parted(true),
            ]
        };

        let mut icon_menu = Menu::new(
            "gallery-menu-icon",
            "Project actions",
            MenuTrigger::Icon(IconName::Ellipsis),
        )
        .on_pick(pick(cx));
        let mut button_menu = Menu::new(
            "gallery-menu-button",
            "Open in",
            MenuTrigger::Button(IconName::ExternalLink),
        )
        .on_pick(pick(cx));
        let mut context = ContextMenu::new(
            "gallery-context",
            div()
                .w(u(320.))
                .px_4()
                .py_3()
                .rounded(u(ui::tokens::RADIUS_MD))
                .border_1()
                .border_color(colors.line)
                .text_small()
                .text_color(colors.ink_3)
                .child("A secondary press here opens the same lines"),
        )
        .on_pick(pick(cx));

        for item in items() {
            icon_menu = icon_menu.item(item);
        }
        for item in items() {
            button_menu = button_menu.item(item);
        }
        for item in items() {
            context = context.item(item);
        }

        let servers = Menu::new(
            "gallery-menu-servers",
            "Servers",
            MenuTrigger::Button(IconName::Boxes),
        )
        .heading("Servers")
        .item(
            MenuItem::new("atelier", "Atelier")
                .leading(StatusDot::new(StatusShape::Filled, Tone::Ok).size(9.))
                .detail("203.0.113.10")
                .current(true),
        )
        .item(
            MenuItem::new("labo", "Laboratoire")
                .leading(StatusDot::new(StatusShape::Empty, Tone::Neutral).size(9.))
                .detail("198.51.100.7"),
        )
        .on_pick(pick(cx));

        let popover = Popover::new(
            "gallery-popover",
            Button::new("gallery-popover-trigger", "Show the card").size(ButtonSize::Sm),
        )
        .content(|_, _, _| {
            div()
                .p(u(14.))
                .max_w(u(280.))
                .text_small()
                .child("A card that takes the focus; Escape or a press outside puts it away.")
        });

        let panel = Panel::new()
            .inset(Inset::Lg)
            .gap_3()
            .child(
                row("menu", cx)
                    .child(icon_menu)
                    .child(button_menu)
                    .child(servers),
            )
            .child(row("context", cx).child(context))
            .child(
                row("picked", cx).child(
                    div()
                        .font_data()
                        .text_small()
                        .child(self.picked.clone().unwrap_or_else(|| "—".into())),
                ),
            )
            .child(row("popover", cx).child(popover))
            .child(
                row("hint", cx).child("Port").child(
                    Hint::new(
                        "gallery-hint",
                        "About the port",
                        "The port the dev server listens on.",
                    )
                    .link("Read the guide", |_, _| {}),
                ),
            )
            .child(
                row("toast", cx)
                    .child(
                        Button::new("gallery-toast-ok", "Say it worked")
                            .size(ButtonSize::Sm)
                            .on_click(|_, window, cx| {
                                Toast::new(CalloutTone::Ok, "The project restarted", "Close")
                                    .detail("api answered on 127.0.0.1:3000")
                                    .show(window, cx);
                            }),
                    )
                    .child(
                        Button::new("gallery-toast-action", "Offer a gesture")
                            .size(ButtonSize::Sm)
                            .on_click(|_, window, cx| {
                                Toast::new(CalloutTone::Warn, "The tunnel dropped", "Close")
                                    .action("Reconnect", |_, _| {})
                                    .show(window, cx);
                            }),
                    ),
            );

        Section::new("Menu · Popover · Toast")
            .child(panel)
            .into_any_element()
    }

    pub(super) fn palette(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let query = window.use_keyed_state("gallery-palette-query", cx, |window, cx| {
            InputState::new(window, cx).placeholder("Type a command")
        });
        let open = update(cx, |gallery| gallery.palette = true);
        let close = update(cx, |gallery| gallery.palette = false);
        let gallery = cx.entity().downgrade();

        let palette = CommandPalette::new("gallery-palette", "Commands", self.palette, &query)
            .command(
                Command::new("restart", "Restart the project")
                    .icon(IconName::RotateCw)
                    .shortcut("⌘R"),
            )
            .command(Command::new("pull", "Pull the latest commits").icon(IconName::Download))
            .command(
                Command::new("terminal", "Open a terminal")
                    .icon(IconName::SquareTerminal)
                    .shortcut("⌘T"),
            )
            .command(Command::new("logs", "Clear the logs").icon(IconName::Eraser))
            .command(
                Command::new("settings", "Open the settings")
                    .icon(IconName::Settings)
                    .shortcut("⌘,"),
            )
            .on_pick(move |value, _, cx| {
                let value = value.clone();

                gallery
                    .update(cx, |gallery, cx| {
                        gallery.picked = Some(value);
                        cx.notify();
                    })
                    .ok();
            })
            .on_close(close);

        Section::new("CommandPalette")
            .child(
                Panel::new().inset(Inset::Lg).child(
                    row("palette", cx).child(
                        Button::new("gallery-palette-open", "Open the palette")
                            .on_click(move |_, window, cx| open(window, cx)),
                    ),
                ),
            )
            .child(palette)
            .into_any_element()
    }
}
