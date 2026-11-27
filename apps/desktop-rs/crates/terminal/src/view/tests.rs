use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    Entity, EntityInputHandler, Modifiers, MouseButton, Point, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, point, px,
};

use super::*;
use crate::completion::Words;
use crate::selection::Granularity;

#[gpui::test]
fn completes_a_shell_line_from_history_and_remembers_what_runs(cx: &mut TestAppContext) {
    let (view, cx, sent) = opened(cx, |_| {});

    view.update(cx, |view, cx| {
        view.enable_completion(Words::default(), Default::default());
        view.set_history(vec!["git status".into(), "git stash".into()], cx);
        view.feed(b"$ \x1b]133;B\x07git st", cx);
    });

    let ghost = view.read_with(cx, |view, _| {
        view.completion().map(|state| state.ghost.clone())
    });

    assert_eq!(ghost.as_deref(), Some("atus"));

    cx.simulate_keystrokes("down down enter");

    assert_eq!(inputs(&sent).last(), Some(&b"ash".to_vec()));

    view.update(cx, |view, cx| view.feed(b"ash\x1b]133;C\x07\r\n", cx));

    assert!(
        sent.borrow()
            .contains(&TerminalEvent::Command("git stash".into()))
    );
}

#[gpui::test]
fn types_accents_through_dead_keys_and_the_input_method(cx: &mut TestAppContext) {
    let (view, cx, sent) = opened(cx, |_| {});

    cx.simulate_input("é");

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.replace_and_mark_text_in_range(None, "^", None, window, cx);
        });
    });

    assert_eq!(
        cx.update(|window, cx| view.update(cx, |view, cx| view.marked_text_range(window, cx))),
        Some(0..1)
    );

    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.replace_text_in_range(None, "ê", window, cx)
        });
    });
    cx.simulate_keystrokes("a");

    assert_eq!(
        inputs(&sent),
        [
            "é".as_bytes().to_vec(),
            "ê".as_bytes().to_vec(),
            b"a".to_vec()
        ]
    );
    assert_eq!(
        cx.update(|window, cx| view.update(cx, |view, cx| view.marked_text_range(window, cx))),
        None
    );
}

type Sent = Rc<RefCell<Vec<TerminalEvent>>>;

fn opened(
    cx: &mut TestAppContext,
    prepare: impl FnOnce(&mut Screen),
) -> (Entity<TerminalView>, &mut VisualTestContext, Sent) {
    cx.update(ui::init);

    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut screen = Screen::new(Size { cols: 20, rows: 3 });

        prepare(&mut screen);

        TerminalView::new(screen, TerminalSettings::default(), cx)
    });
    let sent: Sent = Rc::new(RefCell::new(Vec::new()));
    let seen = sent.clone();

    cx.update(|window, cx| {
        cx.subscribe(&view, move |_, event: &TerminalEvent, _| {
            seen.borrow_mut().push(event.clone())
        })
        .detach();

        let focus = view.focus_handle(cx);

        window.focus(&focus, cx);
    });
    cx.run_until_parked();

    (view, cx, sent)
}

fn drawn(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

fn inputs(sent: &Sent) -> Vec<Vec<u8>> {
    sent.borrow()
        .iter()
        .filter_map(|event| match event {
            TerminalEvent::Input(bytes) => Some(bytes.clone()),
            _ => None,
        })
        .collect()
}

/// A point in window coordinates, `column` counting cells from the left edge (2.25 is in the left half of the third).
fn at(
    view: &Entity<TerminalView>,
    cx: &mut VisualTestContext,
    column: f32,
    line: i32,
) -> Point<Pixels> {
    cx.update(|_, cx| {
        let view = view.read(cx);
        let layout = view.layout.get().expect("drawn once");
        let line_height = view.line_height();

        point(
            layout.bounds.origin.x + layout.cell * column,
            layout.bounds.origin.y
                + px(line_height * (line as f32 + 0.5) + view.scrolling.fraction()),
        )
    })
}

fn history(lines: usize) -> impl FnOnce(&mut Screen) {
    move |screen| {
        for index in 0..lines {
            screen.feed(format!("line {index}\r\n").as_bytes());
        }
    }
}

#[gpui::test]
fn types_into_the_program_copies_the_selection_and_fits_its_size(cx: &mut TestAppContext) {
    let (view, cx, sent) = opened(cx, |screen| screen.feed(b"hello world"));

    cx.simulate_keystrokes("ctrl-c");

    assert!(inputs(&sent).contains(&vec![3]));
    assert!(
        sent.borrow()
            .iter()
            .any(|event| matches!(event, TerminalEvent::Resize(size) if size.cols > 20))
    );

    view.update(cx, |view, _| {
        view.screen_mut().select(6, 0, false, Granularity::Word)
    });
    cx.simulate_keystrokes("cmd-c");

    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));

    assert_eq!(copied.as_deref(), Some("world"));
}

#[gpui::test]
fn takes_no_keys_in_a_read_only_console(cx: &mut TestAppContext) {
    let (view, cx, sent) = opened(cx, |_| {});

    view.update(cx, |view, _| view.set_read_only(true));
    cx.simulate_keystrokes("a enter");

    assert!(inputs(&sent).is_empty());
}

#[gpui::test]
fn scrolls_back_by_the_pixel_under_a_trackpad(cx: &mut TestAppContext) {
    let (view, cx, _) = opened(cx, history(200));
    let middle = at(&view, cx, 3.5, 1);

    cx.simulate_event(ScrollEvent {
        position: middle,
        delta: ScrollDelta::Pixels(point(px(0.), px(25.))),
        ..Default::default()
    });
    drawn(cx);

    view.read_with(cx, |view, _| {
        assert_eq!(view.screen.scroll_position().1, 1);
        assert!((view.scrolling.fraction() - 8.).abs() < 0.01);
        assert!(!view.at_bottom());
    });

    view.update(cx, |view, cx| view.scroll_to_bottom(cx));

    assert!(view.read_with(cx, |view, _| view.at_bottom()));
}

#[gpui::test]
fn drags_the_scrollbar_thumb_to_the_top_of_the_history(cx: &mut TestAppContext) {
    let (view, cx, _) = opened(cx, history(500));
    let bounds = view.read_with(cx, |view, _| view.layout.get().expect("drawn once").bounds);
    let edge = bounds.origin.x + bounds.size.width - px(3.);
    let bottom = bounds.origin.y + bounds.size.height - px(10.);
    let top = bounds.origin.y - px(200.);

    cx.simulate_mouse_down(point(edge, bottom), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        point(edge, top),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    cx.simulate_mouse_up(point(edge, top), MouseButton::Left, Modifiers::default());
    drawn(cx);

    view.read_with(cx, |view, _| {
        let (history, offset) = view.screen.scroll_position();

        assert!(history > 0);
        assert_eq!(offset, history);
    });
}

#[gpui::test]
fn reports_the_mouse_to_a_program_that_asked_and_selects_with_shift(cx: &mut TestAppContext) {
    let (view, cx, sent) = opened(cx, |screen| {
        screen.feed(b"\x1b[?1002h\x1b[?1006hhello world")
    });
    let cell = at(&view, cx, 2.25, 0);
    let further = at(&view, cx, 4.75, 0);

    cx.simulate_mouse_down(cell, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(further, Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(further, MouseButton::Left, Modifiers::default());

    assert_eq!(
        inputs(&sent),
        [
            b"\x1b[<0;3;1M".to_vec(),
            b"\x1b[<32;5;1M".to_vec(),
            b"\x1b[<0;5;1m".to_vec(),
        ]
    );

    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };

    cx.simulate_mouse_down(cell, MouseButton::Left, shift);
    cx.simulate_mouse_move(further, Some(MouseButton::Left), shift);
    cx.simulate_mouse_up(further, MouseButton::Left, shift);

    assert_eq!(inputs(&sent).len(), 3);
    assert_eq!(
        view.read_with(cx, |view, _| view.selected_text())
            .as_deref(),
        Some("llo")
    );
}

#[gpui::test]
fn reshapes_only_the_rows_the_program_touched(cx: &mut TestAppContext) {
    let (view, cx, _) = opened(cx, |screen| screen.feed(b"one\r\ntwo"));

    drawn(cx);

    let rows = view.read_with(cx, |view, _| i32::from(view.screen.size().rows));

    // The cursor's row is always redrawn, as alacritty always reports it damaged.
    assert!(view.read_with(cx, |view, _| view.rows_shaped_last_frame()) <= 1);

    view.update(cx, |view, cx| view.feed(b"!", cx));
    drawn(cx);

    let reshaped = view.read_with(cx, |view, _| view.rows_shaped_last_frame());

    assert!((1..=2).contains(&reshaped), "{reshaped} of {rows} rows");
}

#[gpui::test]
fn blinks_a_focused_cursor_and_holds_it_steady_after_a_key(cx: &mut TestAppContext) {
    let (view, cx, _) = opened(cx, |_| {});

    cx.executor().advance_clock(BLINK);
    cx.run_until_parked();

    let blinked = view.read_with(cx, |view, _| {
        (view.blink_running, view.cursor_paint(&[], true).is_none())
    });

    assert_eq!(blinked, (true, true));

    cx.simulate_keystrokes("a");

    assert!(view.read_with(cx, |view, _| view.cursor_paint(&[], true).is_some()));

    view.update(cx, |view, cx| view.feed(b"\x1b[2 q", cx));
    drawn(cx);
    cx.executor().advance_clock(BLINK * 3);
    cx.run_until_parked();

    assert!(view.read_with(cx, |view, _| view.cursor_paint(&[], true).is_some()));
}

#[gpui::test]
fn passes_on_the_bell_the_title_and_the_programs_questions(cx: &mut TestAppContext) {
    let (view, cx, sent) = opened(cx, |_| {});

    view.update(cx, |view, cx| view.feed(b"\x07\x1b]2;build\x07\x1b[6n", cx));

    let events = sent.borrow().clone();

    assert!(events.contains(&TerminalEvent::Bell));
    assert!(events.contains(&TerminalEvent::Title(Some("build".into()))));
    assert!(events.contains(&TerminalEvent::Input(b"\x1b[1;1R".to_vec())));
}

#[gpui::test]
fn opens_an_address_on_click_and_selects_when_dragged(cx: &mut TestAppContext) {
    let (view, cx, sent) = opened(cx, |screen| screen.feed(b"see https://a.test/x ok"));
    let on_link = at(&view, cx, 8.25, 0);
    let past = at(&view, cx, 11.75, 0);

    cx.simulate_mouse_move(on_link, None, Modifiers::default());
    cx.simulate_click(on_link, Modifiers::default());

    assert!(
        sent.borrow()
            .contains(&TerminalEvent::OpenLink("https://a.test/x".into()))
    );

    cx.simulate_mouse_down(on_link, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(past, Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(past, MouseButton::Left, Modifiers::default());

    let opened = sent
        .borrow()
        .iter()
        .filter(|event| matches!(event, TerminalEvent::OpenLink(_)))
        .count();

    assert_eq!(opened, 1);
    assert_eq!(
        view.read_with(cx, |view, _| view.selected_text())
            .as_deref(),
        Some("s://")
    );
}

#[gpui::test]
fn finds_text_and_scrolls_the_match_into_view(cx: &mut TestAppContext) {
    let (view, cx, _) = opened(cx, |screen| {
        screen.feed(b"needle\r\n");
        history(100)(screen);
    });

    view.update(cx, |view, cx| view.set_search("NEEDLE", cx));
    drawn(cx);

    view.read_with(cx, |view, _| {
        assert_eq!(
            (view.search().position(), view.search().count()),
            (Some(1), 1)
        );
        assert!(!view.at_bottom());
    });
}
