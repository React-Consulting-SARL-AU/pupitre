use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    Entity, EntityInputHandler, KeyDownEvent, Keystroke, Modifiers, MouseButton, Point,
    ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px, size,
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

        window.activate_window();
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
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-shift-c"
    });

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
fn stops_blinking_while_the_window_is_in_the_background(cx: &mut TestAppContext) {
    let (view, cx, _) = opened(cx, |_| {});

    cx.executor().advance_clock(BLINK);
    cx.run_until_parked();

    assert!(view.read_with(cx, |view, _| view.blink_running));

    cx.deactivate_window();
    drawn(cx);
    cx.executor().advance_clock(BLINK * 3);
    cx.run_until_parked();

    view.read_with(cx, |view, _| {
        assert!(!view.blink_running, "no timer runs at rest");
        assert!(
            view.cursor_paint(&[], true).is_some(),
            "the cursor shows steadily"
        );
    });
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

fn wheel(cx: &mut VisualTestContext, position: Point<Pixels>, notches: Point<f32>) {
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(notches),
        ..Default::default()
    });
}

/// The frames a display would deliver until the glide has landed.
fn glide_to_rest(view: &Entity<TerminalView>, cx: &mut VisualTestContext) {
    for _ in 0..20 {
        if view.read_with(cx, |view, _| view.glide.is_none()) {
            return;
        }

        std::thread::sleep(GLIDE / 4);
        cx.update(|window, cx| window.simulate_next_frame(cx));
        drawn(cx);
    }

    panic!("the glide never landed");
}

fn key_held(cx: &mut VisualTestContext, key: &'static str) {
    cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke::parse(key).unwrap_or_else(|error| panic!("{error}")),
        is_held: true,
        prefer_character_input: false,
    });
}

#[gpui::test]
fn glides_back_through_the_history_under_a_mouse_wheel(cx: &mut TestAppContext) {
    let (view, cx, _) = opened(cx, history(200));
    let middle = at(&view, cx, 3.5, 1);

    wheel(cx, middle, point(0., 2.));
    wheel(cx, middle, point(0., 1.));
    drawn(cx);

    assert!(view.read_with(cx, |view, _| view.glide.is_some()));

    glide_to_rest(&view, cx);

    view.read_with(cx, |view, _| {
        assert_eq!(view.screen.scroll_position().1, 3);
        assert!(view.scrolling.fraction().abs() < 0.01);
    });

    wheel(cx, middle, point(3., 0.));
    drawn(cx);
    glide_to_rest(&view, cx);

    assert_eq!(
        view.read_with(cx, |view, _| view.screen.scroll_position().1),
        3
    );
}

#[gpui::test]
fn turns_wheel_notches_into_arrows_in_a_full_screen_program(cx: &mut TestAppContext) {
    let (view, cx, sent) = opened(cx, |screen| screen.feed(b"\x1b[?1049hless"));
    let middle = at(&view, cx, 3.5, 1);

    wheel(cx, middle, point(0., 2.));

    assert_eq!(inputs(&sent), [b"\x1b[A\x1b[A".to_vec()]);
}

#[gpui::test]
fn reports_wheel_notches_and_the_middle_button_to_a_program_reading_the_mouse(
    cx: &mut TestAppContext,
) {
    let (view, cx, sent) = opened(cx, |screen| screen.feed(b"\x1b[?1000h\x1b[?1006htop"));
    let cell = at(&view, cx, 2.25, 0);

    wheel(cx, cell, point(0., -1.));
    cx.simulate_mouse_down(cell, MouseButton::Middle, Modifiers::default());
    cx.simulate_mouse_up(cell, MouseButton::Middle, Modifiers::default());

    assert_eq!(
        inputs(&sent),
        [
            b"\x1b[<65;3;1M".to_vec(),
            b"\x1b[<1;3;1M".to_vec(),
            b"\x1b[<1;3;1m".to_vec(),
        ]
    );
}

#[gpui::test]
fn a_middle_click_on_a_plain_shell_sends_nothing(cx: &mut TestAppContext) {
    let (view, cx, sent) = opened(cx, |screen| screen.feed(b"$ "));
    let cell = at(&view, cx, 2.25, 0);

    cx.simulate_mouse_down(cell, MouseButton::Middle, Modifiers::default());
    cx.simulate_mouse_up(cell, MouseButton::Middle, Modifiers::default());
    drawn(cx);

    assert!(inputs(&sent).is_empty());
}

#[gpui::test]
fn a_held_key_repeats_into_the_program(cx: &mut TestAppContext) {
    let (_, cx, sent) = opened(cx, |_| {});

    key_held(cx, "backspace");
    key_held(cx, "backspace");
    key_held(cx, "left");

    assert_eq!(
        inputs(&sent),
        [b"\x7f".to_vec(), b"\x7f".to_vec(), b"\x1b[D".to_vec()]
    );
}

#[gpui::test]
fn a_resize_while_scrolled_back_keeps_the_view_inside_the_history(cx: &mut TestAppContext) {
    let (view, cx, sent) = opened(cx, history(200));
    let middle = at(&view, cx, 3.5, 1);

    wheel(cx, middle, point(0., 5.));
    drawn(cx);
    cx.simulate_resize(size(px(300.), px(90.)));
    drawn(cx);
    glide_to_rest(&view, cx);

    let top = view.read_with(cx, |view, _| {
        assert_eq!(view.screen.scroll_position().1, 5);

        view.screen.row_text(view.screen.grid_line(0).0)
    });

    cx.simulate_resize(size(px(900.), px(600.)));
    drawn(cx);

    view.read_with(cx, |view, _| {
        let (history, offset) = view.screen.scroll_position();

        assert!(offset <= history, "{offset} of {history}");
        assert!(
            (0..i32::from(view.screen.size().rows))
                .any(|row| view.screen.row_text(view.screen.grid_line(row).0) == top),
            "the line that was on top is still in view"
        );
    });
    assert!(
        sent.borrow()
            .iter()
            .filter(|event| matches!(event, TerminalEvent::Resize(_)))
            .count()
            >= 2
    );
}

#[gpui::test]
fn a_release_lost_with_the_focus_ends_the_drag(cx: &mut TestAppContext) {
    let (view, cx, sent) = opened(cx, |screen| {
        screen.feed(b"\x1b[?1002h\x1b[?1006hhello world")
    });
    let cell = at(&view, cx, 2.25, 0);
    let further = at(&view, cx, 4.75, 0);
    let furthest = at(&view, cx, 6.75, 0);

    cx.simulate_mouse_down(cell, MouseButton::Left, Modifiers::default());
    cx.update(|window, cx| window.blur(cx));
    cx.simulate_mouse_move(further, None, Modifiers::default());
    cx.simulate_mouse_move(furthest, None, Modifiers::default());

    assert_eq!(
        inputs(&sent),
        [b"\x1b[<0;3;1M".to_vec(), b"\x1b[<0;3;1m".to_vec()]
    );
}

#[gpui::test]
fn a_thumb_whose_release_was_lost_stops_following_the_pointer(cx: &mut TestAppContext) {
    let (view, cx, _) = opened(cx, history(500));
    let bounds = view.read_with(cx, |view, _| view.layout.get().expect("drawn once").bounds);
    let edge = bounds.origin.x + bounds.size.width - px(3.);
    let bottom = bounds.origin.y + bounds.size.height - px(10.);

    cx.simulate_mouse_down(point(edge, bottom), MouseButton::Left, Modifiers::default());
    cx.update(|window, cx| window.blur(cx));
    cx.simulate_mouse_move(
        point(edge, bounds.origin.y - px(200.)),
        None,
        Modifiers::default(),
    );
    drawn(cx);

    assert!(view.read_with(cx, |view, _| view.press.is_none() && view.at_bottom()));
}

#[gpui::test]
fn the_app_zoom_scales_the_cells_on_whole_pixels_and_resizes_once(cx: &mut TestAppContext) {
    let (view, cx, sent) = opened(cx, |_| {});
    let measured = |view: &Entity<TerminalView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            let layout = view.layout.get().expect("drawn once");

            (layout.cell, view.line_height(), view.screen.size())
        })
    };
    let resizes = |sent: &Sent| {
        sent.borrow()
            .iter()
            .filter(|event| matches!(event, TerminalEvent::Resize(_)))
            .count()
    };
    let (cell, line_height, at_one) = measured(&view, cx);

    assert_eq!(f32::from(cell).fract(), 0., "{cell:?}");
    assert_eq!(line_height.fract(), 0.);

    let before = resizes(&sent);

    cx.update(|_, cx| ui::scale::set(1.25, cx));
    drawn(cx);
    drawn(cx);

    let (zoomed_cell, zoomed_line, at_zoom) = measured(&view, cx);

    assert_eq!(f32::from(zoomed_cell).fract(), 0., "{zoomed_cell:?}");
    assert_eq!(zoomed_line.fract(), 0.);
    assert!(zoomed_cell > cell && zoomed_line > line_height);
    assert!(
        at_zoom.cols < at_one.cols && at_zoom.rows <= at_one.rows,
        "{at_one:?} → {at_zoom:?}"
    );
    assert_eq!(resizes(&sent) - before, 1, "one Resize for the zoom");
}
