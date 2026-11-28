use std::time::Duration;

use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, Modifiers, MouseButton,
    ParentElement, Render, Styled, TestAppContext, VisualTestContext, Window, div, point, px,
};

use crate::action_bar::{ActionBar, STEP_COLUMN};
use crate::button::{Button, ButtonVariant};
use crate::callout::CalloutTone;
use crate::dialog::{DIALOG, Dialog, DialogWidth};
use crate::fact::{Fact, FactList};
use crate::listbox::LISTBOX;
use crate::markdown::{MARKDOWN, Markdown};
use crate::menu::{ContextMenu, MENU, MenuItem};
use crate::page::{PAGE_ACTIONS, PAGE_HEADER, PAGE_HEADING, PageHeader};
use crate::panel::{ListRow, Panel, ROW_GESTURES, ROW_WORDS};
use crate::scale::{self, u};
use crate::section::{SECTION_ACTIONS, SECTION_HEAD, Section};
use crate::select::{SHOWN, Select};
use crate::table::{Column, TABLE, Table, Width};
use crate::tabs::{PANE, TAB_STRIP, Tab, TabBar, TabbedPane};
use crate::testing::{WIDTHS, assert_apart, assert_inside, at_width, drawn, press, rooted};
use crate::toast::{TOAST, Toast, toast_layer};

const PAGE: &str = "narrow-page";
const LONG: &str =
    "intranet/client on atelier · https://intranet-ppt.react-lab.dev · behind the gate";

type Build = fn(&mut Window, &mut Context<Host>) -> AnyElement;

struct Host {
    build: Build,
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| PAGE.into())
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .px_8()
            .py_6()
            .child((self.build)(window, cx))
            .child(toast_layer(window, cx))
    }
}

/// The zooms the audit draws at: actual size, and the menu's Zoom In twice and a half, where text crowds most.
const ZOOMS: [f32; 2] = [1., 1.25];

/// Draws `build` at every audited width and zoom and hands each layout to `check`. A zoomed window is as wide
/// as the zoom asks, so the same design widths are drawn: whatever does not follow the zoom shows as a difference.
fn at_every_width(
    build: Build,
    cx: &mut TestAppContext,
    check: impl Fn(&mut VisualTestContext, f32),
) {
    let (_, cx) = rooted(cx, move |_, _| Host { build });

    for zoom in ZOOMS {
        cx.update(|_, cx| scale::set(zoom, cx));

        for width in WIDTHS {
            let width = (width * zoom).round();

            at_width(width, cx);
            check(cx, width);
        }
    }
}

/// A design pixel at the zoom in force, for measures the checks compare with.
fn zoomed(design: f32, cx: &mut VisualTestContext) -> gpui::Pixels {
    px(design * cx.update(|_, cx| scale::get(cx)))
}

fn all_inside_and_apart(selectors: &[&'static str], cx: &mut VisualTestContext, width: f32) {
    let page = drawn(PAGE, cx);
    let drawn: Vec<_> = selectors
        .iter()
        .map(|selector| drawn(selector, cx))
        .collect();

    for (selector, bounds) in selectors.iter().zip(&drawn) {
        assert_inside(page, *bounds, &format!("{selector} at {width}"));
    }
    for (index, one) in drawn.iter().enumerate() {
        for (other_index, other) in drawn.iter().enumerate().skip(index + 1) {
            assert_apart(
                *one,
                *other,
                &format!(
                    "{} and {} at {width}",
                    selectors[index], selectors[other_index]
                ),
            );
        }
    }
}

/// Springs and entrances played out: the toast stack measures its cards a frame after drawing them.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn tagged(selector: &'static str, element: impl IntoElement) -> gpui::Div {
    div().debug_selector(move || selector.into()).child(element)
}

#[gpui::test]
fn a_long_row_of_tabs_scrolls_inside_the_page(cx: &mut TestAppContext) {
    at_every_width(
        |_, _| {
            let mut bar = TabBar::new("pages", "Pages").selected(0);

            for (index, page) in [
                "Overview",
                "Console",
                "Diff",
                "Branches",
                "Environment",
                "Addresses",
                "Configuration",
                "Backups",
                "Agents",
            ]
            .into_iter()
            .enumerate()
            {
                bar = bar.child(
                    Tab::new(ElementId::NamedInteger("page".into(), index as u64), page)
                        .selected(index == 0),
                );
            }
            bar.into_any_element()
        },
        cx,
        |cx, width| all_inside_and_apart(&[TAB_STRIP], cx, width),
    );
}

#[gpui::test]
fn an_action_bar_keeps_its_note_and_buttons_apart(cx: &mut TestAppContext) {
    at_every_width(
        |_, _| {
            ActionBar::new()
                .column(false)
                .note(tagged("bar-note", LONG))
                .child(tagged(
                    "bar-0",
                    Button::new("discard", "Discard the changes"),
                ))
                .child(tagged("bar-1", Button::new("test", "Test the connection")))
                .child(tagged(
                    "bar-2",
                    Button::new("apply", "Apply and restart").variant(ButtonVariant::Inverse),
                ))
                .into_any_element()
        },
        cx,
        |cx, width| all_inside_and_apart(&["bar-note", "bar-0", "bar-1", "bar-2"], cx, width),
    );
}

#[gpui::test]
fn facts_stack_without_overlapping(cx: &mut TestAppContext) {
    at_every_width(
        |_, _| {
            FactList::new()
                .child(Fact::new(
                    "Start",
                    "bun run dev --host 127.0.0.1 --port 3000 --strictPort",
                ))
                .child(Fact::new("Install", "bun install --frozen-lockfile"))
                .child(Fact::new("Address", LONG))
                .child(Fact::new("Uptime", "7 h").detail("since the last pull"))
                .into_any_element()
        },
        cx,
        |cx, width| all_inside_and_apart(&["fact-0", "fact-1", "fact-2", "fact-3"], cx, width),
    );
}

#[gpui::test]
fn facts_on_a_narrow_card_wrap_by_the_card_not_by_the_window(cx: &mut TestAppContext) {
    at_every_width(
        |_, _| {
            div()
                .debug_selector(|| "server-card".into())
                .w(u(330.))
                .child(
                    FactList::new()
                        .columns(3)
                        .child(Fact::new("Configuration", "Durcie"))
                        .child(Fact::token("address", "Adresse", "dev@203.0.113.10:22"))
                        .child(Fact::new("Dernière vérification", "il y a 3 minutes")),
                )
                .into_any_element()
        },
        cx,
        |cx, width| {
            let card = drawn("server-card", cx);

            for fact in ["fact-0", "fact-1", "fact-2"] {
                let bounds = drawn(fact, cx);

                assert_inside(card, bounds, &format!("{fact} at {width}"));
                assert!(
                    bounds.size.width >= zoomed(159.5, cx),
                    "{fact} keeps room for its caption at {width}: {bounds:?}"
                );
            }

            let address = drawn("fact-1", cx);

            assert!(
                address.size.height < zoomed(48., cx),
                "the address stays on one line at {width}: {address:?}"
            );
        },
    );
}

#[gpui::test]
fn a_section_head_and_its_rows_keep_their_gestures_in_the_page(cx: &mut TestAppContext) {
    at_every_width(
        |_, _| {
            Section::new("Processes of intranet on the server called atelier")
                .action(Button::new("pull", "Pull and reinstall"))
                .action(Button::new("restart", "Restart every process"))
                .child(
                    Panel::new().list().child(
                        ListRow::new("row", LONG)
                            .detail(LONG)
                            .trailing(Button::new("open", "Open in the browser")),
                    ),
                )
                .into_any_element()
        },
        cx,
        |cx, width| {
            all_inside_and_apart(&[ROW_WORDS, ROW_GESTURES], cx, width);
            all_inside_and_apart(&[SECTION_HEAD], cx, width);
            all_inside_and_apart(&[SECTION_ACTIONS], cx, width);
        },
    );
}

#[gpui::test]
fn table_headings_stay_in_their_table(cx: &mut TestAppContext) {
    at_every_width(
        |_, _| {
            Table::new(
                "images",
                "Images",
                vec![
                    Column::new("name", "Image", Width::Fill),
                    Column::new("size", "Size on disk", Width::Fixed(120.)).end(),
                    Column::new("created", "Created", Width::Fixed(140.)),
                    Column::new("state", "State", Width::Fixed(100.)),
                ],
                2,
                |_, _, _| {
                    ["postgres:17", "431 MB", "3 days ago", "in use"]
                        .map(|value| div().child(value).into_any_element())
                        .into()
                },
            )
            .height(120.)
            .into_any_element()
        },
        cx,
        |cx, width| {
            let headings = [
                "table-heading-0",
                "table-heading-1",
                "table-heading-2",
                "table-heading-3",
            ];
            let table = drawn(TABLE, cx);

            all_inside_and_apart(&headings, cx, width);
            for heading in headings {
                assert_inside(table, drawn(heading, cx), &format!("{heading} at {width}"));
            }
        },
    );
}

#[gpui::test]
fn a_select_at_the_right_edge_opens_its_list_inside_the_window(cx: &mut TestAppContext) {
    at_every_width(
        |_, _| {
            div()
                .flex()
                .justify_end()
                .child(
                    div().w(u(160.)).child(
                        Select::new("zone", "Zone", "fsn1")
                            .option("fsn1", "Falkenstein, Germany, data centre 14")
                            .option("hel1", "Helsinki, Finland, data centre 2")
                            .option("ash", "Ashburn, Virginia"),
                    ),
                )
                .into_any_element()
        },
        cx,
        |cx, width| {
            let field = drawn(SHOWN, cx);

            cx.simulate_click(field.center(), Modifiers::none());
            cx.run_until_parked();

            assert_inside(
                drawn(PAGE, cx),
                drawn(LISTBOX, cx),
                &format!("list at {width}"),
            );
            press("escape", cx);
        },
    );
}

#[gpui::test]
fn a_menu_opened_in_the_corner_stays_in_the_window(cx: &mut TestAppContext) {
    at_every_width(
        |_, _| {
            ContextMenu::new("menu", div().size_full())
                .fill()
                .item(MenuItem::new("open", "Open in the browser"))
                .item(MenuItem::new("copy", "Copy the public address"))
                .item(MenuItem::new("stop", "Stop the process"))
                .into_any_element()
        },
        cx,
        |cx, width| {
            cx.simulate_mouse_down(
                point(px(width - 60.), px(740.)),
                MouseButton::Right,
                Modifiers::none(),
            );
            cx.run_until_parked();

            assert_inside(
                drawn(PAGE, cx),
                drawn(MENU, cx),
                &format!("menu at {width}"),
            );
            press("escape", cx);
        },
    );
}

#[gpui::test]
fn a_toast_stays_in_the_window(cx: &mut TestAppContext) {
    at_every_width(
        |_, _| div().into_any_element(),
        cx,
        |cx, width| {
            cx.update(|window, cx| {
                Toast::new(CalloutTone::Danger, LONG, "Close")
                    .detail(LONG)
                    .show(window, cx)
            });
            settle(cx);

            assert_inside(
                drawn(PAGE, cx),
                drawn(TOAST, cx),
                &format!("toast at {width}"),
            );
        },
    );
}

#[gpui::test]
fn a_large_dialog_keeps_a_margin_at_every_width(cx: &mut TestAppContext) {
    at_every_width(
        |_, _| {
            Dialog::new("remove", "Remove intranet from the server", true)
                .width(DialogWidth::Large)
                .child(div().child(LONG))
                .action(Button::new("cancel", "Cancel"))
                .action(Button::new("remove-now", "Remove").variant(ButtonVariant::Destructive))
                .into_any_element()
        },
        cx,
        |cx, width| {
            let page = drawn(PAGE, cx);
            let dialog = drawn(DIALOG, cx);

            assert_inside(page, dialog, &format!("dialog at {width}"));
            assert!(
                dialog.left() - page.left() >= zoomed(15.5, cx),
                "a margin at {width}"
            );
        },
    );
}

#[gpui::test]
fn a_page_header_sends_four_actions_under_a_long_name_rather_than_crushing_it(
    cx: &mut TestAppContext,
) {
    at_every_width(
        |_, _| {
            PageHeader::new("header", "intranet-client-with-a-very-long-project-name")
                .eyebrow("Project on the server called atelier in Falkenstein")
                .action(Button::new("pull", "Pull and reinstall"))
                .action(Button::new("restart", "Restart"))
                .action(Button::new("stop", "Stop"))
                .action(Button::new("start", "Start every process").variant(ButtonVariant::Inverse))
                .into_any_element()
        },
        cx,
        |cx, width| {
            all_inside_and_apart(&[PAGE_HEADING, PAGE_ACTIONS], cx, width);
            all_inside_and_apart(&[PAGE_HEADER], cx, width);

            assert!(
                drawn(PAGE_HEADING, cx).size.width >= zoomed(279.5, cx),
                "the name keeps its room at {width}"
            );
        },
    );
}

#[gpui::test]
fn a_markdown_table_wraps_between_words_and_stays_in_the_page(cx: &mut TestAppContext) {
    at_every_width(
        |_, _| {
            Markdown::new(
                "readme",
                "| Part | Where | Port |\n| --- | --- | ---: |\n| Back office | `web/` | 3001 |\n| API | `api/` | 8081 |",
            )
            .into_any_element()
        },
        cx,
        |cx, width| {
            let page = drawn(MARKDOWN, cx);

            assert_inside(drawn(PAGE, cx), page, &format!("table at {width}"));
            // Three rows on one line each; a word cut letter by letter would stack them far higher.
            assert!(page.size.height < zoomed(140., cx), "{page:?} at {width}");
        },
    );
}

#[gpui::test]
fn a_plain_column_header_sits_centred_in_the_step_column(cx: &mut TestAppContext) {
    at_every_width(
        |_, _| {
            PageHeader::new("step", "Add a project")
                .eyebrow("Atelier")
                .plain_column()
                .into_any_element()
        },
        cx,
        |cx, width| {
            let page = drawn(PAGE, cx);
            let header = drawn(PAGE_HEADER, cx);
            let left = header.left() - page.left();
            let right = page.right() - header.right();

            assert_inside(page, header, &format!("header at {width}"));
            assert!(
                header.size.width <= zoomed(STEP_COLUMN, cx) + px(0.5),
                "at {width}"
            );
            assert!((left - right).abs() < px(1.), "centred at {width}");
        },
    );
}

#[gpui::test]
fn the_settings_column_gives_way_so_the_page_keeps_its_room(cx: &mut TestAppContext) {
    at_every_width(
        |_, _| {
            let mut tabs = TabBar::new("settings", "Sections").vertical().selected(0);

            for (index, page) in [
                "Serveurs",
                "Compte",
                "Connexions",
                "Apparence",
                "Terminal",
                "Agents d'intelligence artificielle",
                "Notifications et démarrage",
            ]
            .into_iter()
            .enumerate()
            {
                tabs = tabs.child(
                    Tab::new(
                        ElementId::NamedInteger("section".into(), index as u64),
                        page,
                    )
                    .vertical()
                    .selected(index == 0),
                );
            }

            TabbedPane::new(tabs)
                .child(div().debug_selector(|| "settings-content".into()).h(u(80.)))
                .into_any_element()
        },
        cx,
        |cx, width| {
            let page = drawn(PAGE, cx);
            let pane = drawn(PANE, cx);

            assert_inside(page, pane, &format!("pane at {width}"));
            // The page here is the whole window less its 32 px gutters; at 620 px a little more than 380 px stays.
            assert!(
                pane.size.width >= (page.size.width - zoomed(64., cx)) * 0.6,
                "the content keeps most of the row at {width}: {pane:?}"
            );
        },
    );
}
