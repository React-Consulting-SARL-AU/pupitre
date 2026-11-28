use gpui::{
    AppContext, Bounds, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement,
    Pixels, Render, SharedString, Styled, TestAppContext, VisualTestContext, Window, div, point,
    px,
};
use gpui_base::input::InputState;

use crate::combobox::Combobox;
use crate::icon::IconName;
use crate::listbox::{CHECK, LISTBOX};
use crate::menu::{ContextMenu, MENU, Menu, MenuItem, MenuTrigger};
use crate::palette::{Command, CommandPalette, PALETTE};
use crate::scale::{self, u};
use crate::select::{SHOWN, Select};
use crate::testing::rooted;

const NAMES: [(&str, &str); 3] = [
    ("a", "A"),
    ("fsn", "Falkenstein, Germany, data centre 14"),
    ("hel", "Helsinki"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    Select,
    Combobox,
    Menu,
    ContextMenu,
    Palette,
}

struct Host {
    scene: Scene,
    query: Entity<InputState>,
    picked: Option<SharedString>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let host = cx.entity().downgrade();
        let pick = move |value: &SharedString, cx: &mut gpui::App| {
            let value = value.clone();

            host.update(cx, |host, cx| {
                host.picked = Some(value);
                cx.notify();
            })
            .ok();
        };

        let scene = match self.scene {
            Scene::Select => NAMES
                .iter()
                .fold(
                    Select::new("zone", "Zone", "hel"),
                    |select, (value, label)| select.option(*value, *label),
                )
                .on_change(move |value, _, cx| pick(value, cx))
                .into_any_element(),
            Scene::Combobox => NAMES
                .iter()
                .fold(
                    Combobox::new("zone", "Zone", &self.query, Some("hel".into())),
                    |combobox, (value, label)| combobox.option(*value, *label),
                )
                .into_any_element(),
            Scene::Menu => NAMES
                .iter()
                .fold(
                    Menu::new("zone", "Zone", MenuTrigger::Button(IconName::ExternalLink)),
                    |menu, (value, label)| menu.item(MenuItem::new(*value, *label)),
                )
                .open(true)
                .into_any_element(),
            Scene::ContextMenu => NAMES
                .iter()
                .fold(
                    ContextMenu::new("zone", div().size_full()).fill(),
                    |menu, (value, label)| menu.item(MenuItem::new(*value, *label)),
                )
                .into_any_element(),
            Scene::Palette => NAMES
                .iter()
                .fold(
                    CommandPalette::new("zone", "Zone", true, &self.query),
                    |palette, (value, label)| palette.command(Command::new(*value, *label)),
                )
                .into_any_element(),
        };

        div()
            .size_full()
            .p(u(48.))
            .child(div().w(u(240.)).h(u(400.)).child(scene))
    }
}

fn opened(scene: Scene, cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
    let (host, cx) = rooted(cx, move |window, cx| Host {
        scene,
        query: cx.new(|cx| InputState::new(window, cx)),
        picked: None,
    });

    cx.update(|_, cx| scale::set(1.25, cx));
    cx.run_until_parked();

    match scene {
        Scene::Select => {
            let field = cx.debug_bounds(SHOWN).expect("the field shows");

            cx.simulate_click(field.center(), Modifiers::none());
        }
        Scene::Combobox => {
            host.update_in(cx, |host, window, cx| {
                host.query.update(cx, |query, cx| query.focus(window, cx));
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("down");
        }
        Scene::ContextMenu => {
            cx.simulate_mouse_down(
                point(px(120.), px(120.)),
                MouseButton::Right,
                Modifiers::none(),
            );
        }
        Scene::Menu | Scene::Palette => {}
    }
    cx.run_until_parked();

    (host, cx)
}

/// The list's bounds less the frame around its rows: the card's border, if it is the list's own, and its padding.
fn inner(scene: Scene, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let (selector, border) = match scene {
        Scene::Select | Scene::Combobox => (LISTBOX, px(1.)),
        Scene::Menu | Scene::ContextMenu => (MENU, px(0.)),
        Scene::Palette => (PALETTE, px(1.)),
    };
    let list = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{scene:?} opens"));
    let inset = border + cx.update(|window, _| scale::on(4., window));

    Bounds::from_corners(
        list.origin + point(inset, inset),
        list.bottom_right() - point(inset, inset),
    )
}

fn row(scene: Scene, index: usize, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let prefix = match scene {
        Scene::Select | Scene::Combobox => LISTBOX,
        Scene::Menu | Scene::ContextMenu => MENU,
        Scene::Palette => PALETTE,
    };
    let selector = match scene {
        Scene::Menu | Scene::ContextMenu => format!("{prefix}-line-{index}"),
        _ => format!("{prefix}-row-{index}"),
    };

    cx.debug_bounds(Box::leak(selector.into_boxed_str()))
        .unwrap_or_else(|| panic!("{scene:?} draws row {index}"))
}

fn assert_full_width(scene: Scene, cx: &mut TestAppContext) {
    let (_, cx) = opened(scene, cx);
    let inner = inner(scene, cx);

    for index in 0..NAMES.len() {
        let row = row(scene, index, cx);

        assert!(
            (row.left() - inner.left()).abs() < px(1.)
                && (row.right() - inner.right()).abs() < px(1.),
            "{scene:?} row {index} spans the list: row {row:?}, inside {inner:?}"
        );
    }
}

#[gpui::test]
fn select_options_take_the_list_width(cx: &mut TestAppContext) {
    assert_full_width(Scene::Select, cx);
}

#[gpui::test]
fn combobox_options_take_the_list_width(cx: &mut TestAppContext) {
    assert_full_width(Scene::Combobox, cx);
}

#[gpui::test]
fn menu_lines_take_the_menu_width(cx: &mut TestAppContext) {
    assert_full_width(Scene::Menu, cx);
}

#[gpui::test]
fn context_menu_lines_take_the_menu_width(cx: &mut TestAppContext) {
    assert_full_width(Scene::ContextMenu, cx);
}

#[gpui::test]
fn palette_rows_take_the_palette_width(cx: &mut TestAppContext) {
    assert_full_width(Scene::Palette, cx);
}

#[gpui::test]
fn a_select_option_picks_from_its_far_end(cx: &mut TestAppContext) {
    let (host, cx) = opened(Scene::Select, cx);
    let short = row(Scene::Select, 0, cx);
    let list = inner(Scene::Select, cx);

    cx.simulate_click(
        point(list.right() - px(4.), short.center().y),
        Modifiers::none(),
    );
    cx.run_until_parked();

    let picked = host.read_with(cx, |host, _| host.picked.clone());

    assert_eq!(picked.as_deref(), Some("a"));
}

#[gpui::test]
fn the_check_sits_at_the_far_end_of_the_chosen_option(cx: &mut TestAppContext) {
    let (_, cx) = opened(Scene::Select, cx);
    let chosen = row(Scene::Select, 2, cx);
    let check = cx
        .debug_bounds(CHECK)
        .expect("the chosen option carries its check");

    assert!(
        chosen.right() - check.right() < cx.update(|window, _| scale::on(12., window)),
        "check {check:?} at the end of {chosen:?}"
    );
}
