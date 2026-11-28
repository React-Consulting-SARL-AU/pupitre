//! Keys through the real dispatch, as in the app: the terminal sits under gpui-base's `Root` and a "Shell"
//! context that binds back, forward and the palette, as the app's shell does.

use std::cell::RefCell;
use std::rc::Rc;

use contract::schema::{CompletionsResult, CompletionsResultSubItem};
use gpui::{
    AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyBinding, KeyDownEvent, KeyUpEvent, Keystroke, ParentElement, Render, Styled, TestAppContext,
    VisualTestContext, Window, actions, div,
};

use super::*;
use crate::completion::Words;

actions!(host, [Palette, Back]);

type Sent = Rc<RefCell<Vec<TerminalEvent>>>;
type Asked = Rc<RefCell<Vec<&'static str>>>;

struct Host {
    terminal: Entity<TerminalView>,
    button: FocusHandle,
    asked: Asked,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let palette = self.asked.clone();
        let back = self.asked.clone();

        div()
            .key_context("Shell")
            .on_action(move |_: &Palette, _, _| palette.borrow_mut().push("palette"))
            .on_action(move |_: &Back, _, _| back.borrow_mut().push("back"))
            .size_full()
            .child(div().track_focus(&self.button).child("button"))
            .child(self.terminal.clone())
    }
}

struct Rooted<'a> {
    terminal: Entity<TerminalView>,
    cx: &'a mut VisualTestContext,
    sent: Sent,
    asked: Asked,
}

fn rooted(cx: &mut TestAppContext, prepare: impl FnOnce(&mut TerminalView)) -> Rooted<'_> {
    cx.update(|cx| {
        ui::init(cx);
        cx.bind_keys([
            KeyBinding::new("cmd-k", Palette, Some("Shell")),
            KeyBinding::new("ctrl-k", Palette, Some("Shell")),
            KeyBinding::new("cmd-[", Back, Some("Shell")),
            KeyBinding::new("alt-left", Back, Some("Shell")),
        ]);
        bind_keys(cx);
    });

    let held: Rc<RefCell<Option<Entity<TerminalView>>>> = Rc::default();
    let asked: Asked = Rc::default();
    let keep = held.clone();
    let told = asked.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let terminal = cx.new(|cx| {
            let mut view = TerminalView::new(
                Screen::new(Size { cols: 40, rows: 5 }),
                TerminalSettings::default(),
                cx,
            );

            prepare(&mut view);
            view
        });
        let host = cx.new(|cx| Host {
            terminal: terminal.clone(),
            button: cx.focus_handle().tab_stop(true),
            asked: told,
        });

        keep.replace(Some(terminal));
        gpui_base::Root::new(host, window, cx)
    });
    let terminal = held.take().expect("the terminal");
    let sent: Sent = Rc::default();
    let seen = sent.clone();

    cx.update(|window, cx| {
        cx.subscribe(&terminal, move |_, event: &TerminalEvent, _| {
            seen.borrow_mut().push(event.clone())
        })
        .detach();
        window.focus(&terminal.focus_handle(cx), cx);
    });
    cx.run_until_parked();

    Rooted {
        terminal,
        cx,
        sent,
        asked,
    }
}

impl Rooted<'_> {
    /// One key pressed and released, through the window's dispatch.
    fn press(&mut self, key: &'static str) {
        self.cx.simulate_keystrokes(key);
    }

    fn hold(&mut self, key: &'static str, repeats: usize) {
        let keystroke = Keystroke::parse(key).unwrap_or_else(|error| panic!("{error}"));

        for at in 0..repeats {
            self.cx.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: at > 0,
                prefer_character_input: false,
            });
        }

        self.cx.simulate_event(KeyUpEvent { keystroke });
        self.cx.run_until_parked();
    }

    fn feed(&mut self, bytes: &[u8]) {
        self.terminal
            .update(self.cx, |view, cx| view.feed(bytes, cx));
        self.cx.run_until_parked();
    }

    fn inputs(&self) -> Vec<Vec<u8>> {
        self.sent
            .borrow()
            .iter()
            .filter_map(|event| match event {
                TerminalEvent::Input(bytes) => Some(bytes.clone()),
                _ => None,
            })
            .collect()
    }

    fn shortcuts(&self) -> Vec<Shortcut> {
        self.sent
            .borrow()
            .iter()
            .filter_map(|event| match event {
                TerminalEvent::Shortcut(shortcut) => Some(*shortcut),
                _ => None,
            })
            .collect()
    }

    fn clear(&self) {
        self.sent.borrow_mut().clear();
    }

    fn focused(&mut self) -> bool {
        let terminal = self.terminal.clone();

        self.cx
            .update(|window, cx| terminal.focus_handle(cx).is_focused(window))
    }

    /// Each key alone, and what it must send.
    fn sends(&mut self, cases: &[(&'static str, &[u8])]) {
        for (key, expected) in cases {
            self.clear();
            self.press(key);

            assert_eq!(self.inputs(), [expected.to_vec()], "{key}");
            assert!(self.focused(), "{key} left the terminal");
        }

        assert!(self.asked.borrow().is_empty(), "{:?}", self.asked.borrow());
    }
}

fn shell(view: &mut TerminalView) {
    view.enable_completion(Words::default(), Default::default());
}

#[gpui::test]
fn tab_shift_tab_and_escape_reach_the_program_and_keep_the_focus(cx: &mut TestAppContext) {
    let mut terminal = rooted(cx, |_| {});

    terminal.sends(&[
        ("tab", b"\t"),
        ("shift-tab", b"\x1b[Z"),
        ("escape", b"\x1b"),
        ("alt-escape", b"\x1b\x1b"),
    ]);
}

#[gpui::test]
fn control_keys_reach_the_program_even_where_the_app_binds_them(cx: &mut TestAppContext) {
    let mut terminal = rooted(cx, |_| {});
    let cases: Vec<(&'static str, Vec<u8>)> = "abcdefklnpruwz"
        .chars()
        .map(|letter| {
            let key: &'static str = format!("ctrl-{letter}").leak();

            (key, vec![letter as u8 - b'a' + 1])
        })
        .chain([("ctrl-space", vec![0])])
        .collect();
    let cases: Vec<(&'static str, &[u8])> = cases
        .iter()
        .map(|(key, bytes)| (*key, bytes.as_slice()))
        .collect();

    terminal.sends(&cases);
}

#[gpui::test]
fn motion_and_editing_keys_send_what_xterm_js_sends(cx: &mut TestAppContext) {
    let mut terminal = rooted(cx, |_| {});

    terminal.sends(&[
        ("left", b"\x1b[D"),
        ("ctrl-left", b"\x1b[1;5D"),
        ("ctrl-right", b"\x1b[1;5C"),
        ("alt-left", b"\x1b[1;3D"),
        ("alt-right", b"\x1b[1;3C"),
        ("alt-backspace", b"\x1b\x7f"),
        ("backspace", b"\x7f"),
        ("home", b"\x1b[H"),
        ("end", b"\x1b[F"),
        ("pageup", b"\x1b[5~"),
        ("pagedown", b"\x1b[6~"),
        ("insert", b"\x1b[2~"),
        ("delete", b"\x1b[3~"),
        ("enter", b"\r"),
        ("shift-enter", b"\r"),
        ("alt-enter", b"\x1b\r"),
    ]);

    terminal.feed(b"\x1b[?1h");
    terminal.sends(&[("up", b"\x1bOA"), ("home", b"\x1bOH")]);
}

#[gpui::test]
fn function_keys_send_their_xterm_sequences(cx: &mut TestAppContext) {
    let mut terminal = rooted(cx, |_| {});

    terminal.sends(&[
        ("f1", b"\x1bOP"),
        ("f2", b"\x1bOQ"),
        ("f3", b"\x1bOR"),
        ("f4", b"\x1bOS"),
        ("f5", b"\x1b[15~"),
        ("f6", b"\x1b[17~"),
        ("f7", b"\x1b[18~"),
        ("f8", b"\x1b[19~"),
        ("f9", b"\x1b[20~"),
        ("f10", b"\x1b[21~"),
        ("f11", b"\x1b[23~"),
        ("f12", b"\x1b[24~"),
    ]);
}

#[gpui::test]
fn a_held_key_repeats_every_time(cx: &mut TestAppContext) {
    let mut terminal = rooted(cx, |_| {});

    terminal.hold("tab", 3);
    terminal.hold("ctrl-w", 2);
    terminal.hold("backspace", 2);

    assert_eq!(
        terminal.inputs(),
        [
            b"\t".to_vec(),
            b"\t".to_vec(),
            b"\t".to_vec(),
            vec![0x17],
            vec![0x17],
            vec![0x7f],
            vec![0x7f],
        ]
    );
    assert!(terminal.focused());
}

#[gpui::test]
fn the_app_shortcuts_are_the_only_keys_the_app_takes(cx: &mut TestAppContext) {
    let mut terminal = rooted(cx, |view| view.screen_mut().feed(b"hello"));
    let chord = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl-shift"
    };
    let key = |key: &str| -> &'static str { format!("{chord}-{key}").leak() };

    for (pressed, shortcut) in [
        ("t", Shortcut::New),
        ("w", Shortcut::Close),
        ("f", Shortcut::Search),
        ("k", Shortcut::Clear),
        ("1", Shortcut::Tab(0)),
        ("9", Shortcut::Tab(8)),
        ("[", Shortcut::Previous),
        ("]", Shortcut::Next),
    ] {
        terminal.clear();
        terminal.press(key(pressed));

        assert_eq!(terminal.shortcuts(), [shortcut], "{pressed}");
        assert!(terminal.inputs().is_empty(), "{pressed}");
    }

    assert!(
        terminal.asked.borrow().is_empty(),
        "{:?}",
        terminal.asked.borrow()
    );

    terminal
        .terminal
        .update(terminal.cx, |view, _| view.screen_mut().select_all());
    terminal.press(key("c"));

    let copied = terminal
        .cx
        .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));

    assert!(copied.is_some_and(|text| text.starts_with("hello")));

    terminal.clear();
    terminal.press(key("v"));

    assert_eq!(terminal.inputs().len(), 1);
    assert!(terminal.focused());
}

#[gpui::test]
fn tab_goes_to_the_shell_until_the_overlay_shows_something(cx: &mut TestAppContext) {
    let mut terminal = rooted(cx, shell);

    terminal.feed(b"dev@demo:~$ ");
    terminal.sends(&[("tab", b"\t")]);

    terminal.feed(b"\x1b]7;file://demo/home/dev\x07\x1b]133;B\x07");
    terminal.sends(&[("tab", b"\t"), ("down", b"\x1b[B"), ("up", b"\x1b[A")]);

    terminal.terminal.update(terminal.cx, |view, cx| {
        view.set_history(vec!["git status".into()], cx)
    });
    terminal.feed(b"git st");

    assert!(terminal.terminal.read_with(terminal.cx, |view, _| {
        view.completion().is_some_and(|state| state.ghost == "atus")
    }));

    terminal.clear();
    terminal.press("escape");

    assert!(
        terminal.inputs().is_empty(),
        "Escape closes the overlay first"
    );

    terminal.sends(&[("tab", b"\t"), ("escape", b"\x1b")]);

    terminal.feed(b"\x08\x1b[K");
    terminal.sends(&[("tab", b"tatus")]);

    terminal.feed(b"tatus");
    terminal.sends(&[("tab", b"\t"), ("escape", b"\x1b")]);
}

#[gpui::test]
fn the_shells_own_menu_completion_keeps_tab_and_the_arrows(cx: &mut TestAppContext) {
    let mut terminal = rooted(cx, shell);

    terminal.feed(b"\x1b]7;file://demo/home/dev\x07$ \x1b]133;B\x07zzq");
    terminal.sends(&[
        ("tab", b"\t"),
        ("tab", b"\t"),
        ("down", b"\x1b[B"),
        ("right", b"\x1b[C"),
        ("enter", b"\r"),
    ]);
}

#[gpui::test]
fn a_full_screen_program_gets_every_key_even_from_a_shell_tab(cx: &mut TestAppContext) {
    let mut terminal = rooted(cx, shell);

    terminal.feed(b"$ \x1b]133;B\x07git st\x1b[?1049h");
    terminal.terminal.update(terminal.cx, |view, cx| {
        view.set_history(vec!["git status".into()], cx)
    });
    terminal.sends(&[
        ("tab", b"\t"),
        ("shift-tab", b"\x1b[Z"),
        ("escape", b"\x1b"),
        ("down", b"\x1b[B"),
    ]);
}

fn catalog() -> CompletionsResult {
    CompletionsResult {
        command: "pupitred".into(),
        sub: vec![CompletionsResultSubItem {
            args: vec![vec!["$project".into()]],
            help: "starts a project".into(),
            name: "up".into(),
        }],
        projects: vec!["flyleaf".into()],
        root: "/home/dev/projects".into(),
        path: String::new(),
        paths: Vec::new(),
    }
}

fn with_catalog(cx: &mut TestAppContext) -> Rooted<'_> {
    let terminal = rooted(cx, shell);

    terminal.terminal.update(terminal.cx, |view, cx| {
        view.set_completion_sources(Some(catalog()), Vec::new(), Default::default(), cx)
    });
    terminal
}

#[gpui::test]
fn at_the_work_root_tab_stays_the_shells(cx: &mut TestAppContext) {
    let mut terminal = with_catalog(cx);

    terminal.feed(b"\x1b]7;file://demo/home/dev\x07$ \x1b]133;B\x07");

    for typed in ["ls ", "./", "~/", "ls pro", "cd pro"] {
        terminal.feed(typed.as_bytes());
        terminal.sends(&[("tab", b"\t")]);
        terminal.feed(b"\x1b[2K\r$ \x1b]133;B\x07");
    }

    let asked: Vec<String> = terminal
        .sent
        .borrow()
        .iter()
        .filter_map(|event| match event {
            TerminalEvent::Paths(asked) => Some(asked.clone()),
            _ => None,
        })
        .collect();

    assert!(
        asked.is_empty(),
        "nothing above the projects root is listed: {asked:?}"
    );
}

#[gpui::test]
fn inside_the_projects_a_listed_folder_offers_its_entries_after_a_cd(cx: &mut TestAppContext) {
    let mut terminal = with_catalog(cx);

    terminal.feed(b"\x1b]7;file://demo/home/dev\x07$ \x1b]133;B\x07cd ");
    terminal.sends(&[("tab", b"\t")]);

    terminal
        .feed(b"\r\n\x1b]133;C\x07\x1b]7;file://demo/home/dev/projects\x07$ \x1b]133;B\x07ls fl");

    let asked = terminal
        .sent
        .borrow()
        .iter()
        .rev()
        .find_map(|event| match event {
            TerminalEvent::Paths(asked) => Some(asked.clone()),
            _ => None,
        });

    assert_eq!(asked.as_deref(), Some(""));

    terminal.terminal.update(terminal.cx, |view, cx| {
        view.set_paths("", vec!["flyleaf/".into(), "atlas/".into()], cx)
    });
    terminal.cx.run_until_parked();
    terminal.sends(&[("tab", b"yleaf/")]);
}
