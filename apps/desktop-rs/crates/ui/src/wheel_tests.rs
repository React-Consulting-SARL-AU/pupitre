use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, InteractiveElement, IntoElement, Modifiers, ParentElement, Pixels,
    Render, Styled, TestAppContext, VisualTestContext, Window, div, px,
};

use crate::journal_pane::{JOURNAL, JournalContent, JournalPane, JournalPiece, JournalRow};
use crate::listbox::LISTBOX;
use crate::scroll::ScrollArea;
use crate::select::{SHOWN, Select};
use crate::table::{Column, TABLE, Table, Width};
use crate::testing::{rooted, wheel};
use crate::virtual_list::VirtualList;

const FRAME: &str = "wheel-frame";
const FIRST: &str = "wheel-first";

type Build = fn(&mut Window, &mut Context<Host>) -> AnyElement;

struct Host {
    build: Build,
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().p_4().child(
            div()
                .debug_selector(|| FRAME.into())
                .w(px(320.))
                .h(px(200.))
                .child((self.build)(window, cx)),
        )
    }
}

fn line(index: usize) -> AnyElement {
    let row = div().h(px(32.)).child(format!("line {index}"));

    if index == 0 {
        row.debug_selector(|| FIRST.into()).into_any_element()
    } else {
        row.into_any_element()
    }
}

/// After the notches the first line has gone up from `before`, or out of a virtualised list.
fn moved_up(before: Bounds<Pixels>, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(FIRST)
        .is_none_or(|after| after.top() < before.top() - px(1.))
}

fn three_notches_move_the_first_line(build: Build, over: &'static str, cx: &mut TestAppContext) {
    let (_, cx) = rooted(cx, move |_, _| Host { build });
    let before = cx.debug_bounds(FIRST).expect("the first line shows");
    let at = cx.debug_bounds(over).expect("the scroller shows").center();

    wheel(at, 3., cx);

    assert!(
        moved_up(before, cx),
        "three wheel notches over {over} scroll it"
    );
}

#[gpui::test]
fn a_scroll_area_follows_the_wheel(cx: &mut TestAppContext) {
    three_notches_move_the_first_line(
        |_, _| {
            ScrollArea::new("area")
                .child(div().children((0..60).map(line)))
                .into_any_element()
        },
        FRAME,
        cx,
    );
}

#[gpui::test]
fn a_virtual_list_follows_the_wheel(cx: &mut TestAppContext) {
    three_notches_move_the_first_line(
        |_, _| {
            VirtualList::new("list", 500, |range, _, _| range.map(line).collect())
                .into_any_element()
        },
        FRAME,
        cx,
    );
}

#[gpui::test]
fn a_table_follows_the_wheel(cx: &mut TestAppContext) {
    three_notches_move_the_first_line(
        |_, _| {
            Table::new(
                "table",
                "Requests",
                vec![Column::new("path", "Path", Width::Fill)],
                500,
                |index, _, _| vec![line(index)],
            )
            .height(160.)
            .into_any_element()
        },
        TABLE,
        cx,
    );
}

struct Zones;

impl Render for Zones {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut select = Select::new("zone", "Zone", "z0");

        for index in 0..40 {
            select = select.option(format!("z{index}"), format!("Zone {index}"));
        }

        div().p_4().w(px(240.)).child(select)
    }
}

#[gpui::test]
fn an_open_select_list_follows_the_wheel(cx: &mut TestAppContext) {
    let (_, cx) = rooted(cx, |_, _| Zones);
    let field = cx.debug_bounds(SHOWN).expect("the field shows");

    cx.simulate_click(field.center(), Modifiers::none());
    cx.run_until_parked();

    let list = cx.debug_bounds(LISTBOX).expect("the list opens");
    let before = cx
        .debug_bounds("listbox-row-0")
        .expect("the first zone shows");

    wheel(list.center(), 3., cx);

    let after = cx.debug_bounds("listbox-row-0");

    assert!(
        cx.debug_bounds(LISTBOX).is_some(),
        "the wheel leaves the list open"
    );
    assert!(after.is_none_or(|after| after.top() < before.top() - px(1.)));
}

struct Journal {
    following: Rc<Cell<bool>>,
}

impl Render for Journal {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let rows = Rc::new(
            (0..300)
                .map(|id| JournalRow {
                    id,
                    content: JournalContent::Line(vec![JournalPiece::Text(
                        format!("line {id}").into(),
                    )]),
                })
                .collect::<Vec<_>>(),
        );
        let following = self.following.clone();

        div().w(px(480.)).h(px(240.)).child(
            JournalPane::new("journal", "Journal of web", rows)
                .on_follow_change(move |follow, _, _| following.set(follow)),
        )
    }
}

#[gpui::test]
fn a_wheel_up_lets_a_journal_go_of_its_tail(cx: &mut TestAppContext) {
    let following = Rc::new(Cell::new(true));
    let watched = following.clone();
    let (_, cx) = rooted(cx, move |_, _| Journal { following: watched });
    let pane = cx.debug_bounds(JOURNAL).expect("the journal shows");

    wheel(pane.center(), -3., cx);

    assert!(!following.get(), "scrolling up stops following the tail");
}

/// A press, a drag in small steps as a hand makes, and the release.
fn drag(from: gpui::Point<Pixels>, by: gpui::Point<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_down(from, gpui::MouseButton::Left, Modifiers::none());
    cx.run_until_parked();

    for step in 1..=10 {
        let at = from + by * (step as f32 / 10.);

        cx.simulate_mouse_move(at, Some(gpui::MouseButton::Left), Modifiers::none());
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    cx.simulate_mouse_up(from + by, gpui::MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

fn frames(cx: &mut VisualTestContext, millis: u64) {
    for _ in 0..(millis / 50) {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn dragging_a_scrollbar_thumb_scrolls_and_lets_its_bar_fade(cx: &mut TestAppContext) {
    let (_, cx) = rooted(cx, |_, _| Host {
        build: |_, _| {
            ScrollArea::new("area")
                .child(div().children((0..60).map(line)))
                .into_any_element()
        },
    });
    let frame = cx.debug_bounds(FRAME).expect("drawn");

    // The bar shows once the content moves, as a scroller's bar does on macOS.
    wheel(frame.center(), 1., cx);

    let before = cx.debug_bounds(FIRST).expect("drawn");
    let thumb = gpui::point(frame.right() - px(6.), frame.top() + px(16.));

    cx.simulate_mouse_move(thumb, None, Modifiers::none());
    frames(cx, 300);
    drag(thumb, gpui::point(px(0.), px(60.)), cx);
    frames(cx, 2000);

    assert!(moved_up(before, cx), "the drag moved the content");
}

#[gpui::test]
fn a_held_arrow_key_walks_an_open_select_list(cx: &mut TestAppContext) {
    let (_, cx) = rooted(cx, |_, _| Zones);
    let field = cx.debug_bounds(SHOWN).expect("the field shows");

    cx.simulate_click(field.center(), Modifiers::none());
    cx.run_until_parked();

    let down = gpui::Keystroke::parse("down").unwrap_or_else(|error| panic!("{error}"));

    for _ in 0..30 {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: down.clone(),
            is_held: true,
            prefer_character_input: false,
        });
        frames(cx, 50);
    }
    cx.simulate_event(gpui::KeyUpEvent { keystroke: down });
    cx.run_until_parked();

    assert!(cx.debug_bounds(LISTBOX).is_some(), "the list stays open");
    assert!(
        cx.debug_bounds("listbox-row-0").is_none(),
        "thirty repeats walk the highlight past the first rows, the list following it"
    );
}

struct Typing {
    name: gpui::Entity<gpui_base::input::InputState>,
}

impl Render for Typing {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .p_4()
            .w(px(320.))
            .child(crate::text_field::TextField::line(&self.name))
    }
}

#[gpui::test]
fn a_composed_character_lands_and_the_caret_blinks_on(cx: &mut TestAppContext) {
    let (typing, cx) = rooted(cx, |window, cx| Typing {
        name: gpui::AppContext::new(cx, |cx| gpui_base::input::InputState::new(window, cx)),
    });

    typing.update_in(cx, |typing, window, cx| {
        let focus = gpui::Focusable::focus_handle(typing.name.read(cx), cx);

        window.focus(&focus, cx);
    });
    cx.run_until_parked();
    cx.simulate_input("é");
    frames(cx, 2000);

    let value = typing.read_with(cx, |typing, cx| typing.name.read(cx).value().to_string());

    assert_eq!(value, "é");
}

struct Panes;

impl Render for Panes {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            gpui_base::h_resizable("panes")
                .child(
                    gpui_base::resizable_panel()
                        .size(px(200.))
                        .child(div().debug_selector(|| "left-pane".into()).size_full()),
                )
                .child(gpui_base::resizable_panel().child(div().size_full())),
        )
    }
}

#[gpui::test]
fn dragging_a_resizable_handle_moves_the_split(cx: &mut TestAppContext) {
    let (_, cx) = rooted(cx, |_, _| Panes);
    let before = cx.debug_bounds("left-pane").expect("drawn");
    let handle = gpui::point(before.right(), before.center().y);

    cx.simulate_mouse_move(handle, None, Modifiers::none());
    frames(cx, 100);
    drag(handle, gpui::point(px(80.), px(0.)), cx);
    frames(cx, 300);

    let after = cx.debug_bounds("left-pane").expect("drawn");

    assert!(
        after.size.width > before.size.width + px(20.),
        "{before:?} → {after:?}"
    );
}
