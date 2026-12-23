use std::cell::RefCell;
use std::io;
use std::rc::Rc;

use agent_client::CallError;
use contract::AgentError;
use contract::schema::FsStatResultKind as Kind;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{AppContext, HeadlessAppContext};

use crate::i18n::Locale;
use crate::screenshots::{both_themes, open};
use crate::stores::navigation::{Navigation, View};
use crate::testing;
use crate::views::files::browser;
use crate::views::files::fake::{Agent, entry};
use crate::views::files::problem::Problem;
use crate::views::files::removals::{Removal, Removals, Stage};
use crate::views::files::store::Files;
use crate::views::shell::Shell;
use crate::views::transfers::process::{Output, Running, Spawner};
use crate::views::transfers::queue::{Deps, Transfers};
use crate::views::transfers::tools::Reach;

const APP: &str = include_str!("../../../demo/files/web/src/App.tsx");
const README: &str = include_str!("../../../demo/files/README.md");
const SSH: &str = "ssh";

fn headless_for_area() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
        std::sync::Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    )
}

/// rsync that never ends: each transfer stays where the shot left it.
#[derive(Default)]
struct Still(RefCell<Vec<UnboundedSender<Output>>>);

impl Spawner for Still {
    fn spawn(&self, command: &str, args: &[String]) -> io::Result<Running> {
        let (sender, output) = unbounded();

        if command == "rsync" && args.iter().any(|arg| arg == "--version") {
            let _ = sender.unbounded_send(Output::Out("rsync  version 3.4.1".to_owned()));
            let _ = sender.unbounded_send(Output::Exit(Some(0)));
        } else if command == SSH {
            let _ = sender.unbounded_send(Output::Exit(Some(0)));
        }

        self.0.borrow_mut().push(sender.clone());

        Ok(Running {
            output,
            kill: Box::new(move || {
                let _ = sender.unbounded_send(Output::Exit(None));
            }),
        })
    }
}

fn files_on(
    cx: &mut HeadlessAppContext,
    locale: Locale,
    width: f32,
) -> (gpui::AnyWindowHandle, gpui::Entity<Files>) {
    let agent = Agent::new();

    agent.add("projects/atlas/src", entry("App.tsx", Kind::File));
    agent.add("projects/atlas", entry("README.md", Kind::File));
    agent.texts.borrow_mut().extend([
        ("projects/atlas/src/App.tsx".to_owned(), APP.to_owned()),
        ("projects/atlas/README.md".to_owned(), README.to_owned()),
    ]);

    let spawner = Rc::new(Still::default());
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let paths: Vec<_> = [("shop.sql", 48_000_000usize), ("logo.png", 2_400)]
        .iter()
        .map(|(name, size)| {
            let path = folder.path().join(name);

            std::fs::write(&path, vec![0; *size]).unwrap_or_else(|error| panic!("{error}"));
            path
        })
        .collect();

    let files = cx.update(|cx| {
        testing::app(locale, cx);
        testing::show_recording("demo-atelier", cx);

        let remote = agent.shared();
        let files = Files::get(cx, move |_| remote);
        let queue = Transfers::get(cx, |_| Deps {
            spawner: spawner.clone(),
            remote: agent.shared(),
            resolve: Rc::new(|_, _| {
                Some(Reach {
                    program: SSH.to_owned(),
                    args: vec!["pupitre-demo".to_owned()],
                })
            }),
            rsync_candidates: vec!["rsync".to_owned()],
            store: None,
        });

        queue.update(cx, |queue, cx| {
            queue.upload("demo-atelier", "dumps", &paths, cx)
        });
        Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::Files, cx));
        files
    });

    let window = open(cx, width, 840., |_, cx| cx.new(Shell::new));

    testing::settle(cx.background_executor());

    for sender in spawner.0.borrow().iter() {
        let _ = sender.unbounded_send(Output::Out(
            "     19,200,000  40%   12.34MB/s    0:00:07  ".to_owned(),
        ));
    }

    files.update(cx, |files, cx| {
        files.browse("projects/atlas".to_owned(), cx)
    });
    testing::settle(cx.background_executor());
    files.update(cx, |files, cx| {
        files.show("projects/atlas/.env".to_owned(), cx)
    });
    testing::settle(cx.background_executor());

    (window, files)
}

fn shown(cx: &mut HeadlessAppContext, files: &gpui::Entity<Files>, path: &str) {
    files.update(cx, |files, cx| files.show(path.to_owned(), cx));
    testing::settle(cx.background_executor());
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_files() {
    let mut cx = headless_for_area();
    let (window, _) = files_on(&mut cx, Locale::En, 1280.);

    both_themes(&mut cx, window, "files");
}

/// Two folders on their way out, one of them on screen, and one the server refused to delete.
#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_files_removals() {
    for (locale, width, name) in [
        (Locale::En, 1280., "files-removals"),
        (Locale::Fr, 940., "files-removals-fr"),
    ] {
        let mut cx = headless_for_area();
        let (window, _) = files_on(&mut cx, locale, width);

        cx.update(|cx| {
            let removals = Removals::get(|_| Agent::new().shared(), cx);
            let since = cx.background_executor().now();

            removals.update(cx, |removals, cx| {
                for (id, path, stage) in [
                    (101, "projects/atlas/src", Stage::Running),
                    (
                        102,
                        "projects/a-rather-long-folder-name/node_modules",
                        Stage::Waiting,
                    ),
                    (
                        103,
                        "projects/shop/.cache",
                        Stage::Failed(Problem::Call(CallError::Agent(Box::new(AgentError::new(
                            "internal",
                            "removing projects/shop/.cache: permission denied",
                        ))))),
                    ),
                ] {
                    removals.list.push(Removal {
                        id,
                        server: "demo-atelier".to_owned(),
                        path: path.to_owned(),
                        folder: true,
                        since,
                        stage,
                        seen: true,
                    });
                }

                cx.notify();
            });
        });
        both_themes(&mut cx, window, name);
    }
}

/// The narrowest window, a coloured TypeScript file and the search panel finding a word.
#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_files_code() {
    let mut cx = headless_for_area();
    let (window, files) = files_on(&mut cx, Locale::En, 940.);

    shown(&mut cx, &files, "projects/atlas/src/App.tsx");
    both_themes(&mut cx, window, "files-code");

    let editor = cx.update(|cx| browser("demo-atelier", cx).read(cx).editor.clone());
    let editor = editor.unwrap_or_else(|| panic!("the file opened on its editor"));

    cx.update_window(window, |_, window, cx| {
        editor.update(cx, |editor, cx| {
            editor.open_search(window, cx);

            if let Some(search) = editor.search.as_ref() {
                search
                    .find
                    .update(cx, |find, cx| find.set_value("order", window, cx));
            }

            editor.set(|query| query.text = "order".to_owned(), cx);
        });
    })
    .unwrap_or_else(|error| panic!("{error}"));
    both_themes(&mut cx, window, "files-search");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_files_markdown() {
    let mut cx = headless_for_area();
    let (window, files) = files_on(&mut cx, Locale::En, 1280.);

    shown(&mut cx, &files, "projects/atlas/README.md");
    both_themes(&mut cx, window, "files-markdown");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_files_unreadable_fr() {
    let mut cx = headless_for_area();
    let (window, files) = files_on(&mut cx, Locale::Fr, 1280.);

    files.update(&mut cx, |files, cx| {
        files.show("projects/atlas/archive.zip".to_owned(), cx);
    });
    both_themes(&mut cx, window, "files-unreadable-fr");
}
