use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{AppContext, Focusable, TestAppContext, point, px, size};
use serde_json::Value;
use terminal::run::TabKind;
use terminal::tab::Status;
use terminal::view::TerminalEvent;

use agent_client::{CallError, Refusal};

use terminal::shortcuts::Shortcut;

use super::console::{ConsoleState, ConsoleTarget, Consoles};
use super::store::{RenamedIn, Row, Terminals};
use crate::i18n::Locale;
use crate::memory::recall;
use crate::stores::navigation::{Navigation, View};
use crate::testing;
use crate::views::settings::{SettingsStore, TerminalChoices};

#[gpui::test]
fn answers_the_tab_shortcuts_within_the_group(cx: &mut TestAppContext) {
    demo(cx);

    let store = cx.update(Terminals::get);
    let first = store.update(cx, |store, cx| store.open(None, TabKind::Shell, None, cx));

    store.update(cx, |store, cx| store.shortcut(&first, Shortcut::New, cx));
    settle(cx);

    let front = |cx: &mut TestAppContext| {
        store.read_with(cx, |store, _| {
            store.active_in(None, Row::Shell).map(str::to_owned)
        })
    };
    let second = front(cx).expect("a second tab in front");

    assert_ne!(second, first);

    store.update(cx, |store, cx| store.shortcut(&second, Shortcut::Next, cx));

    assert_eq!(front(cx), Some(first.clone()));

    store.update(cx, |store, cx| store.shortcut(&first, Shortcut::Tab(1), cx));

    assert_eq!(front(cx), Some(second.clone()));

    store.update(cx, |store, cx| {
        store.shortcut(&second, Shortcut::ZoomIn, cx)
    });

    let remembered = cx.update(|cx| recall(cx, "terminalSettings"));

    assert_eq!(
        remembered.and_then(|held| held["fontSize"].as_u64()),
        Some(14)
    );

    store.update(cx, |store, cx| store.rename(&second, "  logs  ", cx));

    let titles: Vec<String> = store.read_with(cx, |store, _| {
        store
            .group(None, Row::Shell)
            .iter()
            .map(|terminal| terminal.title.clone())
            .collect()
    });

    assert_eq!(titles, ["Terminal", "logs"]);
}

#[gpui::test]
fn the_terminal_settings_reach_every_live_session_at_once(cx: &mut TestAppContext) {
    demo(cx);

    let store = cx.update(Terminals::get);
    let id = store.update(cx, |store, cx| store.open(None, TabKind::Shell, None, cx));

    settle(cx);

    let choices = cx.update(SettingsStore::get);

    choices.update(cx, |choices, cx| {
        let terminal = choices.terminal();

        choices.set_terminal(
            TerminalChoices {
                scrollback: 100_000,
                font_size: 16,
                ..terminal
            },
            cx,
        );
    });

    let settings = cx.update(|cx| {
        store
            .read(cx)
            .tab(&id)
            .map(|tab| tab.read(cx).view().read(cx).settings())
    });

    assert_eq!(settings.map(|settings| settings.scrollback), Some(100_000));
    assert_eq!(settings.map(|settings| settings.font_size), Some(16.));
}

/// The fake tmux answers from its own threads, as ssh would.
fn demo(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        testing::app(Locale::En, cx);
        testing::show_recording("demo-atelier", cx);
    });
}

fn settle(cx: &mut TestAppContext) {
    for _ in 0..20 {
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui::test]
fn opens_a_server_shell_on_the_demo_tmux_and_remembers_it(cx: &mut TestAppContext) {
    demo(cx);

    let store = cx.update(Terminals::get);
    let id = store.update(cx, |store, cx| store.open(None, TabKind::Shell, None, cx));

    settle(cx);

    let (status, first_row) = cx.update(|cx| {
        let tab = store.read(cx).tab(&id).cloned().expect("a live tab");
        let tab = tab.read(cx);

        (
            tab.status().clone(),
            tab.view().read(cx).screen().row_text(0),
        )
    });

    assert_eq!(status, Status::Open);
    assert!(first_row.starts_with("dev@demo"), "{first_row}");

    let remembered = cx.update(|cx| recall(cx, "terminals"));
    let entry = remembered
        .as_ref()
        .and_then(Value::as_array)
        .and_then(|entries| entries.first())
        .cloned()
        .expect("one remembered tab");

    assert_eq!(entry["kind"], "shell");
    assert_eq!(entry["title"], "Terminal");
    assert_eq!(entry["session"], format!("shell-server-{id}"));
}

#[gpui::test]
fn restores_the_last_runs_tabs_dormant_and_wakes_one_on_activation(cx: &mut TestAppContext) {
    demo(cx);

    let store = cx.update(Terminals::get);
    let id = store.update(cx, |store, cx| store.open(None, TabKind::Shell, None, cx));

    settle(cx);

    let restored = cx.new(Terminals::recalled);
    let dormant = restored.read_with(cx, |store, _| {
        store
            .group(None, Row::Shell)
            .first()
            .map(|terminal| terminal.dormant)
    });

    assert_eq!(dormant, Some(true));
    assert!(restored.read_with(cx, |store, _| store.tab(&id).is_none()));

    restored.update(cx, |store, cx| store.activate(&id, cx));
    settle(cx);

    assert!(restored.read_with(cx, |store, _| store.tab(&id).is_some()));
}

#[gpui::test]
fn a_restart_lets_go_of_the_open_tabs_then_attaches_those_and_no_other(cx: &mut TestAppContext) {
    demo(cx);

    let store = cx.update(Terminals::get);
    let sleeping = store.update(cx, |store, cx| store.open(None, TabKind::Shell, None, cx));
    let open = store.update(cx, |store, cx| store.open(None, TabKind::Shell, None, cx));

    settle(cx);
    store.update(cx, |store, cx| {
        store.detach_all(cx);
        store.activate(&open, cx);
    });
    settle(cx);
    store.update(cx, |store, cx| store.pause(cx));
    settle(cx);

    assert!(store.read_with(cx, |store, _| store.tab(&open).is_none()));
    assert_eq!(
        store.read_with(cx, |store, _| store.group(None, Row::Shell).len()),
        2
    );

    store.update(cx, |store, cx| store.unpause(cx));
    settle(cx);

    let status = cx.update(|cx| {
        store
            .read(cx)
            .tab(&open)
            .map(|tab| tab.read(cx).status().clone())
    });

    assert_eq!(status, Some(Status::Open));
    assert!(store.read_with(cx, |store, _| store.tab(&sleeping).is_none()));
}

#[gpui::test]
fn closes_an_idle_shell_at_once_and_numbers_the_next_ones(cx: &mut TestAppContext) {
    demo(cx);

    let store = cx.update(Terminals::get);
    let first = store.update(cx, |store, cx| store.open(None, TabKind::Shell, None, cx));
    let second = store.update(cx, |store, cx| store.open(None, TabKind::Shell, None, cx));

    settle(cx);

    let titles: Vec<String> = store.read_with(cx, |store, _| {
        store
            .group(None, Row::Shell)
            .iter()
            .map(|terminal| terminal.title.clone())
            .collect()
    });

    assert_eq!(titles, ["Terminal", "Terminal 2"]);

    store.update(cx, |store, cx| store.ask_close(&second, cx));

    assert!(store.read_with(cx, |store, _| store.closing().is_none()));
    assert_eq!(
        store.read_with(cx, |store, _| store
            .active_in(None, Row::Shell)
            .map(str::to_owned)),
        Some(first)
    );
}

#[gpui::test]
fn a_projects_first_shell_opens_on_arrival_and_stays_closed_once_closed(cx: &mut TestAppContext) {
    demo(cx);

    let store = cx.update(Terminals::get);
    let shells = |store: &gpui::Entity<Terminals>, cx: &mut TestAppContext| {
        store.read_with(cx, |store, _| {
            store
                .group(Some("shop"), Row::Shell)
                .iter()
                .map(|terminal| terminal.id.clone())
                .collect::<Vec<_>>()
        })
    };

    store.update(cx, |store, cx| store.open_on_arrival("shop", cx));
    store.update(cx, |store, cx| store.open_on_arrival("shop", cx));

    let opened = shells(&store, cx);

    assert_eq!(opened.len(), 1);

    store.update(cx, |store, cx| store.close(&opened[0], true, cx));
    store.update(cx, |store, cx| store.open_on_arrival("shop", cx));

    assert!(shells(&store, cx).is_empty());
}

#[gpui::test]
fn refuses_a_project_the_server_never_declared_in_the_screens_words(cx: &mut TestAppContext) {
    demo(cx);

    let store = cx.update(Terminals::get);
    let id = store.update(cx, |store, cx| {
        store.open(Some("jamais-vu".into()), TabKind::Shell, None, cx)
    });

    settle(cx);

    let status = cx.update(|cx| {
        store
            .read(cx)
            .tab(&id)
            .map(|tab| tab.read(cx).status().clone())
    });

    assert_eq!(
        status,
        Some(Status::Failed {
            message: "This server has declared no project named jamais-vu.".into(),
            fix: Some("Refresh the list of projects, then start again.".into()),
        })
    );
}

#[gpui::test]
fn many_tabs_at_every_width_keep_every_gesture_inside_the_window(cx: &mut TestAppContext) {
    cx.executor().allow_parking();

    let window = testing::shell_window(Locale::Fr, cx);
    let store = window.update(|_, cx| Terminals::get(cx));
    let last = window.update(|_, cx| {
        store.update(cx, |store, cx| {
            (0..12)
                .map(|_| store.open(None, TabKind::Shell, None, cx))
                .last()
                .expect("twelve tabs")
        })
    });

    window.update(|_, cx| {
        store.update(cx, |store, cx| {
            store.activate(&last, cx);
            store.shortcut(&last, Shortcut::Search, cx);
        });
    });

    let problems = testing::width_matrix(View::Terminals, window);

    assert!(problems.is_empty(), "{problems:?}");

    for width in testing::WIDTHS {
        let shown = size(px(width), px(560.));

        window.simulate_resize(shown);
        testing::settle(&window.executor());
        window.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        for selector in ["terminal-actions", "terminal-status", "terminal-search-bar"] {
            let bounds = window
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is drawn at {width}"));

            assert!(
                bounds.right() <= shown.width && bounds.bottom() <= shown.height,
                "{selector} leaves the window at {width}: {bounds:?}"
            );
        }

        let strip_end = window
            .debug_bounds("terminal-actions")
            .map(|bounds| bounds.left())
            .expect("actions drawn");
        let front = window
            .debug_bounds("terminal-tab-front")
            .expect("the tab in front is drawn");

        assert!(
            front.right() <= strip_end,
            "the tab in front is in view at {width}: {front:?}"
        );
    }
}

#[gpui::test]
fn the_keyboard_walks_the_strip_and_renames_the_tab_it_is_on(cx: &mut TestAppContext) {
    cx.executor().allow_parking();

    let window = testing::shell_window(Locale::En, cx);
    let store = window.update(|_, cx| Terminals::get(cx));
    let (first, second) = window.update(|_, cx| {
        store.update(cx, |store, cx| {
            let first = store.open(None, TabKind::Shell, None, cx);
            let second = store.open(None, TabKind::Shell, None, cx);

            store.activate(&first, cx);
            (first, second)
        })
    });

    testing::settle(&window.executor());
    window.run_until_parked();
    window.update(|window, cx| {
        let chip = store.update(cx, |store, cx| store.chip_focus(&first, cx));

        window.focus(&chip, cx);
    });

    testing::press("right", window);

    let front = window.update(|_, cx| {
        store
            .read(cx)
            .active_in(None, Row::Shell)
            .map(str::to_owned)
    });

    assert_eq!(front, Some(second.clone()));

    testing::press("f2", window);

    assert!(window.update(|_, cx| store.read(cx).renaming(&second, RenamedIn::Tabs).is_some()));
}

#[gpui::test]
fn tabs_are_dragged_along_the_strip_and_the_sidebar_follows(cx: &mut TestAppContext) {
    cx.executor().allow_parking();

    let window = testing::shell_window(Locale::En, cx);
    let store = window.update(|_, cx| Terminals::get(cx));
    let ids: Vec<String> = window.update(|_, cx| {
        store.update(cx, |store, cx| {
            (0..3)
                .map(|_| store.open(None, TabKind::Shell, None, cx))
                .collect()
        })
    });
    let slot = |id: &str| format!("terminal-tab-slot-{id}");

    testing::draw(window);

    let last = testing::row_bounds(&slot(&ids[2]), window);
    let to = point(last.right() - px(8.), last.center().y);

    testing::hold_over(&slot(&ids[0]), to, window);
    testing::let_go(to, window);

    let order = |window: &mut gpui::VisualTestContext| {
        window.update(|_, cx| {
            store
                .read(cx)
                .group(None, Row::Shell)
                .iter()
                .map(|terminal| terminal.id.clone())
                .collect::<Vec<_>>()
        })
    };

    assert_eq!(order(window), [&ids[1], &ids[2], &ids[0]].map(Clone::clone));

    let sidebar = |id: &str, window: &mut gpui::VisualTestContext| {
        testing::row_bounds(&format!("sidebar-terminal-row-{id}"), window).top()
    };

    assert!(sidebar(&ids[2], window) < sidebar(&ids[0], window));

    window.update(|window, cx| {
        let chip = store.update(cx, |store, cx| store.chip_focus(&ids[0], cx));

        window.focus(&chip, cx);
    });
    testing::press("shift-left", window);
    assert_eq!(order(window), [&ids[1], &ids[0], &ids[2]].map(Clone::clone));

    let recalled = window.update(|_, cx| cx.new(Terminals::recalled));

    assert_eq!(
        window.update(|_, cx| recalled
            .read(cx)
            .group(None, Row::Shell)
            .iter()
            .map(|terminal| terminal.id.clone())
            .collect::<Vec<_>>()),
        order(window)
    );
}

#[gpui::test]
fn a_tab_never_leaves_its_group(cx: &mut TestAppContext) {
    demo(cx);

    let store = cx.update(Terminals::get);
    let (server, other, shop) = store.update(cx, |store, cx| {
        (
            store.open(None, TabKind::Shell, None, cx),
            store.open(None, TabKind::Shell, None, cx),
            store.open(Some("shop".into()), TabKind::Shell, None, cx),
        )
    });

    store.update(cx, |store, cx| {
        store.move_beside(&server, &shop, true, cx);
        assert!(!store.can_step(&shop, 1));
        assert!(!store.can_step(&other, 1));
        assert!(store.can_step(&server, 1));
        assert_eq!(store.group(None, Row::Shell)[0].id, server);
    });
}

#[gpui::test]
fn a_name_survives_a_relaunch_and_an_empty_one_gives_the_automatic_title_back(
    cx: &mut TestAppContext,
) {
    demo(cx);

    let store = cx.update(Terminals::get);
    let id = store.update(cx, |store, cx| store.open(None, TabKind::Shell, None, cx));
    let title = |store: &gpui::Entity<Terminals>, cx: &mut TestAppContext| {
        store.read_with(cx, |store, _| {
            store.group(None, Row::Shell)[0].title.clone()
        })
    };

    store.update(cx, |store, cx| {
        store.rename(&id, "logs", cx);
        store.rename(&id, "api logs", cx);
    });
    settle(cx);
    assert_eq!(title(&store, cx), "api logs");

    let relaunched = cx.new(Terminals::recalled);

    relaunched.update(cx, |store, cx| store.activate(&id, cx));
    settle(cx);
    assert_eq!(title(&relaunched, cx), "api logs");

    relaunched.update(cx, |store, cx| store.rename(&id, "  ", cx));
    assert_eq!(title(&relaunched, cx), "Terminal");
}

#[gpui::test]
fn the_tabs_of_a_server_wait_for_the_reader_to_come_back(cx: &mut TestAppContext) {
    demo(cx);

    let store = cx.update(Terminals::get);
    let (first, second) = store.update(cx, |store, cx| {
        let first = store.open(None, TabKind::Shell, None, cx);
        let second = store.open(None, TabKind::Shell, None, cx);

        store.rename(&first, "logs", cx);
        store.move_beside(&second, &first, false, cx);
        (first, second)
    });

    settle(cx);

    let go = |server: &'static str, cx: &mut TestAppContext| {
        cx.update(|cx| {
            crate::stores::servers::Servers::get(cx)
                .update(cx, |servers, cx| servers.activate(server, cx));
        });
        settle(cx);
    };

    go("demo-labo", cx);
    assert!(store.read_with(cx, |store, _| store.group(None, Row::Shell).is_empty()));

    let other = store.update(cx, |store, cx| store.open(None, TabKind::Shell, None, cx));

    go("demo-atelier", cx);
    store.read_with(cx, |store, _| {
        let group = store.group(None, Row::Shell);

        assert_eq!(group[0].id, second);
        assert_eq!(
            (group[1].id.as_str(), group[1].title.as_str()),
            (first.as_str(), "logs")
        );
        assert_eq!(store.active_in(None, Row::Shell), Some(second.as_str()));
        assert!(group.iter().all(|terminal| terminal.dormant));
    });

    go("demo-labo", cx);
    assert_eq!(
        store.read_with(cx, |store, _| store.group(None, Row::Shell)[0].id.clone()),
        other
    );
}

/// `cargo test -p pupitre-desktop --release frame_cost -- --ignored --nocapture`: what one echoed key costs the
/// whole window, which every notify redraws.
#[gpui::test]
#[ignore]
fn frame_cost_of_an_echo_in_the_app_window(cx: &mut TestAppContext) {
    cx.executor().allow_parking();

    let window = testing::shell_window(Locale::En, cx);

    window.simulate_resize(size(px(1440.), px(900.)));

    let store = window.update(|_, cx| Terminals::get(cx));
    let id = window
        .update(|_, cx| store.update(cx, |store, cx| store.open(None, TabKind::Shell, None, cx)));

    for _ in 0..20 {
        window.executor().advance_clock(Duration::from_millis(20));
        window.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }

    let view = window.update(|_, cx| {
        store
            .read(cx)
            .tab(&id)
            .map(|tab| tab.read(cx).view().clone())
            .expect("a live tab")
    });
    let frames = 200;
    let started = std::time::Instant::now();

    for index in 0..frames {
        window.update(|window, cx| {
            view.update(cx, |view, cx| view.feed(&[b'a' + (index % 26) as u8], cx));
            window.draw(cx).clear(cx);
        });
    }

    let per_frame = started.elapsed() / frames;

    println!("one echoed key, whole window redrawn: {per_frame:?} per frame");

    let navigation = window.update(|_, cx| Navigation::get(cx));
    let started = std::time::Instant::now();

    for _ in 0..frames {
        window.update(|window, cx| {
            navigation.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
    }

    let per_frame = started.elapsed() / frames;

    println!("another view's notify, terminal on screen: {per_frame:?} per frame");
}

#[gpui::test]
fn in_the_app_window_tab_at_the_first_prompt_reaches_the_shell_and_no_outer_key_wins(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();

    let window = testing::shell_window(Locale::En, cx);

    window.update(|_, cx| {
        crate::views::shell::bind_keys(cx);
        terminal::view::bind_keys(cx);
    });

    let store = window.update(|_, cx| Terminals::get(cx));
    let id = window
        .update(|_, cx| store.update(cx, |store, cx| store.open(None, TabKind::Shell, None, cx)));

    for _ in 0..20 {
        window.executor().advance_clock(Duration::from_millis(20));
        window.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }

    let view = window.update(|_, cx| {
        store
            .read(cx)
            .tab(&id)
            .map(|tab| tab.read(cx).view().clone())
            .expect("a live tab")
    });
    let sent: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let seen = sent.clone();

    window.update(|window, cx| {
        cx.subscribe(&view, move |_, event: &TerminalEvent, _| {
            if let TerminalEvent::Input(bytes) = event {
                seen.borrow_mut().push(bytes.clone());
            }
        })
        .detach();
        window.focus(&view.focus_handle(cx), cx);
    });
    window.run_until_parked();
    window.simulate_keystrokes("tab shift-tab escape ctrl-k alt-left");

    assert_eq!(
        *sent.borrow(),
        [
            b"\t".to_vec(),
            b"\x1b[Z".to_vec(),
            b"\x1b".to_vec(),
            vec![0x0b],
            b"\x1b[1;3D".to_vec(),
        ]
    );
    assert!(window.update(|window, cx| view.focus_handle(cx).is_focused(window)));

    let stack = window.update(|window, _| window.context_stack());
    let keymap = window.update(|_, cx| cx.key_bindings());
    let keymap = keymap.borrow();
    let outer: Vec<String> = keymap
        .bindings()
        .filter(|binding| !gpui::is_no_action(binding.action()))
        .filter(|binding| {
            let (won, _) = keymap.bindings_for_input(binding.keystrokes(), &stack);

            won.iter()
                .any(|winner| winner.action().name() == binding.action().name())
        })
        .map(|binding| binding.action().name().to_owned())
        .collect();

    assert!(
        outer.is_empty(),
        "keys an outer layer still takes from the terminal: {outer:?}"
    );
}

#[gpui::test]
fn says_why_a_process_window_could_not_be_attached_and_opens_it_once(cx: &mut TestAppContext) {
    demo(cx);

    let consoles = cx.update(Consoles::get);
    let target = ConsoleTarget {
        server: "demo-atelier".into(),
        project: "atelier".into(),
        process: "web".into(),
    };
    let id = consoles.update(cx, |consoles, cx| consoles.open(target.clone(), cx));
    let again = consoles.update(cx, |consoles, cx| consoles.open(target, cx));

    settle(cx);

    assert_eq!(id, again);
    assert_eq!(
        consoles.read_with(cx, |consoles, _| consoles.state(&id).cloned()),
        Some(ConsoleState::Failed(CallError::Refused(
            Refusal::UnknownServer
        )))
    );
    assert!(consoles.read_with(cx, |consoles, cx| {
        consoles
            .tab(&id)
            .is_some_and(|tab| tab.read(cx).view().read(cx).screen().text().is_empty())
    }));
}
