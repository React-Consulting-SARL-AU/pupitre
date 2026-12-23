use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use agent_client::{CallError, Refusal};
use contract::schema::FsStatResultKind as Kind;
use gpui::{AppContext, Entity, TestAppContext};
use serde_json::json;

use crate::i18n::Locale;
use crate::stores::announcements::Announcements;
use crate::testing;
use crate::views::files::bytes::{base64_of, fingerprint};
use crate::views::files::fake::{Agent, ENV, SERVER, entry, refused};
use crate::views::files::problem::Problem;
use crate::views::files::removals::Stage;
use crate::views::files::store::{Files, Leave, Listing, Preview, View, Write};
use crate::views::files::trail::root_label;

const ATLAS: &str = "/home/dev/projects/atlas";

fn opened(cx: &mut TestAppContext) -> (Rc<Agent>, Entity<Files>) {
    opened_with(Agent::new(), cx)
}

fn opened_with(agent: Rc<Agent>, cx: &mut TestAppContext) -> (Rc<Agent>, Entity<Files>) {
    cx.update(|cx| testing::app(Locale::En, cx));

    let remote = agent.shared();
    let files = cx.new(|cx| Files::new(remote, cx));

    open(&files, SERVER, Some(ATLAS), cx);
    (agent, files)
}

fn open(files: &Entity<Files>, server: &str, root: Option<&str>, cx: &mut TestAppContext) {
    files.update(cx, |files, cx| {
        files.open(server.to_owned(), root.map(str::to_owned), cx);
    });
    testing::settle(&cx.executor());
}

fn show(files: &Entity<Files>, path: &str, cx: &mut TestAppContext) {
    files.update(cx, |files, cx| files.show(path.to_owned(), cx));
    testing::settle(&cx.executor());
}

fn browse(files: &Entity<Files>, path: &str, cx: &mut TestAppContext) {
    files.update(cx, |files, cx| files.browse(path.to_owned(), cx));
    testing::settle(&cx.executor());
}

fn edit(files: &Entity<Files>, text: &str, cx: &mut TestAppContext) {
    files.update(cx, |files, cx| files.edit(text.to_owned(), cx));
}

fn save(files: &Entity<Files>, cx: &mut TestAppContext) {
    files.update(cx, |files, cx| files.save(cx));
    testing::settle(&cx.executor());
}

fn listed(files: &Entity<Files>, cx: &TestAppContext) -> Option<String> {
    files.read_with(cx, |files, _| match &files.listing {
        Listing::Read { path, .. } => Some(path.clone()),
        _ => None,
    })
}

fn shown_text(files: &Entity<Files>, cx: &TestAppContext) -> Option<(String, String)> {
    files.read_with(cx, |files, _| match &files.preview {
        Preview::Text { path, text, .. } => Some((path.clone(), text.to_string())),
        _ => None,
    })
}

fn draft(files: &Entity<Files>, cx: &TestAppContext) -> Option<String> {
    files.read_with(cx, |files, _| files.draft.clone())
}

fn message(problem: &Problem) -> String {
    match problem {
        Problem::Call(error) => error.to_string(),
        other => format!("{other:?}"),
    }
}

#[gpui::test]
fn a_project_root_attaches_under_the_one_the_agent_names(cx: &mut TestAppContext) {
    let (agent, files) = opened(cx);

    files.read_with(cx, |files, _| {
        assert_eq!(files.work_root.as_deref(), Some("/home/dev"));
        assert_eq!(files.root.as_deref(), Some("projects/atlas"));
        assert_eq!(
            files.asked,
            Some((SERVER.to_owned(), Some(ATLAS.to_owned())))
        );
    });
    cx.update(|cx| {
        assert_eq!(root_label("projects/atlas", cx).as_ref(), "atlas");
        assert_eq!(root_label("", cx).as_ref(), "Server");
    });
    assert_eq!(listed(&files, cx).as_deref(), Some("projects/atlas"));
    assert_eq!(
        agent.asked("fs.list"),
        [json!({ "path": "projects/atlas" })]
    );
}

#[gpui::test]
fn a_root_outside_the_working_tree_is_refused_without_guessing(cx: &mut TestAppContext) {
    cx.update(|cx| testing::app(Locale::En, cx));

    let remote = Agent::new().shared();
    let files = cx.new(|cx| Files::new(remote, cx));

    open(&files, SERVER, Some("/srv/elsewhere"), cx);

    files.read_with(cx, |files, _| {
        assert_eq!(files.root, None);
        assert!(matches!(
            &files.listing,
            Listing::Failed {
                problem: Problem::Outside,
                ..
            }
        ));
    });
}

#[gpui::test]
fn a_listing_lands_only_on_the_folder_still_asked_for(cx: &mut TestAppContext) {
    let (agent, files) = opened(cx);
    let release = agent.hold("fs.list");

    browse(&files, "projects/atlas/src", cx);
    browse(&files, "projects", cx);

    assert_eq!(listed(&files, cx).as_deref(), Some("projects"));

    let _ = release.send(());
    testing::settle(&cx.executor());

    assert_eq!(listed(&files, cx).as_deref(), Some("projects"));
}

#[gpui::test]
fn a_missing_folder_keeps_its_refusal_and_fix(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    browse(&files, "projects/nowhere", cx);

    files.read_with(cx, |files, _| {
        let Listing::Failed {
            path,
            problem: Problem::Call(error),
        } = &files.listing
        else {
            panic!("not refused");
        };

        assert_eq!(path, "projects/nowhere");
        assert_eq!(error.to_string(), "missing: projects/nowhere");
        assert!(matches!(error, agent_client::CallError::Agent(agent) if agent.fix.as_deref() == Some("List it with fs.list.")));
    });
}

#[gpui::test]
fn the_chunks_are_checked_then_decoded_as_text(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    show(&files, "projects/atlas/.env", cx);

    files.read_with(cx, |files, _| {
        let Preview::Text { text, sha256, .. } = &files.preview else {
            panic!("not text");
        };

        assert_eq!(text, ENV);
        assert_eq!(*sha256, fingerprint(ENV.as_bytes()));
    });
}

#[gpui::test]
fn an_svg_is_read_as_text_to_edit_as_well_as_to_draw(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    show(&files, "projects/atlas/logo.svg", cx);

    assert_eq!(
        shown_text(&files, cx),
        Some(("projects/atlas/logo.svg".to_owned(), ENV.to_owned()))
    );
}

#[gpui::test]
fn each_file_opens_on_its_rendered_form(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    show(&files, "projects/atlas/README.md", cx);
    files.update(cx, |files, cx| files.set_view(View::Source, cx));
    assert_eq!(files.read_with(cx, |files, _| files.view), View::Source);

    show(&files, "projects/atlas/logo.svg", cx);
    assert_eq!(files.read_with(cx, |files, _| files.view), View::Rendered);
}

#[gpui::test]
fn a_file_whose_digest_is_not_the_receipt_is_refused(cx: &mut TestAppContext) {
    let agent = Agent::new();

    agent.answer("fs.read", |params| {
        Some(Ok(json!({
            "chunks": 1, "media_type": "text/plain", "path": params["path"],
            "sha256": "0".repeat(64), "size_bytes": ENV.len(),
        })))
    });

    let (_, files) = opened_with(agent, cx);

    show(&files, "projects/atlas/.env", cx);

    files.read_with(cx, |files, _| {
        assert!(matches!(
            &files.preview,
            Preview::Failed {
                problem: Problem::Broken,
                ..
            }
        ));
    });
}

#[gpui::test]
fn a_type_the_agent_does_not_carry_shows_its_card_without_a_read(cx: &mut TestAppContext) {
    let (agent, files) = opened(cx);

    show(&files, "projects/atlas/archive.zip", cx);

    files.read_with(cx, |files, _| {
        let Preview::Unreadable { stat, problem, .. } = &files.preview else {
            panic!("not unreadable");
        };

        assert_eq!(stat.size_bytes, 10);
        assert!(problem.is_none());
    });
    assert!(agent.asked("fs.read").is_empty());
}

#[gpui::test]
fn a_read_refused_by_the_agent_keeps_its_words_on_the_card(cx: &mut TestAppContext) {
    let agent = Agent::new();

    agent.answer("fs.read", |_| {
        Some(Err(refused(
            "bad_request",
            "the file is too heavy: 2000000 bytes",
            Some("Download it."),
        )))
    });

    let (_, files) = opened_with(agent, cx);

    show(&files, "projects/atlas/big.log", cx);

    files.read_with(cx, |files, _| {
        let Preview::Unreadable {
            problem: Some(problem),
            ..
        } = &files.preview
        else {
            panic!("not unreadable");
        };

        assert_eq!(message(problem), "the file is too heavy: 2000000 bytes");
    });
}

#[gpui::test]
fn a_folder_is_entered_rather_than_opened_beside(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    show(&files, "projects/atlas/src", cx);

    assert!(files.read_with(cx, |files, _| matches!(files.preview, Preview::Idle)));
    assert_eq!(listed(&files, cx).as_deref(), Some("projects/atlas/src"));
}

#[gpui::test]
fn a_write_carries_the_digest_read_and_keeps_the_one_returned(cx: &mut TestAppContext) {
    let (agent, files) = opened(cx);

    show(&files, "projects/atlas/.env", cx);
    edit(&files, "PORT=3100\n", cx);
    assert_eq!(draft(&files, cx).as_deref(), Some("PORT=3100\n"));

    save(&files, cx);

    assert_eq!(
        agent.asked("fs.write"),
        [json!({
            "content": base64_of(b"PORT=3100\n"),
            "path": "projects/atlas/.env",
            "sha256": fingerprint(ENV.as_bytes()),
        })]
    );
    files.read_with(cx, |files, _| {
        let Preview::Text { text, sha256, .. } = &files.preview else {
            panic!("not text");
        };

        assert_eq!(text, "PORT=3100\n");
        assert_eq!(*sha256, "b".repeat(64));
        assert_eq!(files.draft, None);
        assert!(matches!(files.write, Write::Written { .. }));
    });
}

#[gpui::test]
fn a_refused_write_on_a_changed_file_says_it_changed(cx: &mut TestAppContext) {
    let agent = Agent::new();

    agent.on_server.replace("c".repeat(64));
    agent.answer("fs.write", |_| {
        Some(Err(refused(
            "conflict",
            "projects/atlas/.env has changed since it was read",
            Some("Read the file again with fs.read."),
        )))
    });

    let (agent, files) = opened_with(agent, cx);

    show(&files, "projects/atlas/.env", cx);
    edit(&files, "PORT=3100\n", cx);
    save(&files, cx);

    assert!(files.read_with(cx, |files, _| matches!(files.write, Write::Stale(_))));
    assert_eq!(draft(&files, cx).as_deref(), Some("PORT=3100\n"));
    assert_eq!(
        agent.asked("fs.stat").last(),
        Some(&json!({ "hash": true, "path": "projects/atlas/.env" }))
    );
}

#[gpui::test]
fn an_ordinary_refusal_is_a_failure_not_a_changed_file(cx: &mut TestAppContext) {
    let agent = Agent::new();

    agent.on_server.replace(fingerprint(ENV.as_bytes()));
    agent.answer("fs.write", |_| {
        Some(Err(refused(
            "internal",
            "the machine refused the write: disk full",
            None,
        )))
    });

    let (_, files) = opened_with(agent, cx);

    show(&files, "projects/atlas/.env", cx);
    edit(&files, "x", cx);
    save(&files, cx);

    assert!(files.read_with(cx, |files, _| matches!(files.write, Write::Failed(_))));
}

#[gpui::test]
fn rereading_drops_the_buffer_for_the_server_text(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    show(&files, "projects/atlas/.env", cx);
    edit(&files, "PORT=3100\n", cx);
    files.update(cx, |files, cx| files.reread(cx));
    testing::settle(&cx.executor());

    assert_eq!(draft(&files, cx), None);
    assert_eq!(
        shown_text(&files, cx).map(|(_, text)| text).as_deref(),
        Some(ENV)
    );
}

#[gpui::test]
fn a_gesture_leaving_an_edited_buffer_waits_for_the_reader(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    show(&files, "projects/atlas/.env", cx);
    edit(&files, "PORT=3100\n", cx);
    browse(&files, "projects/atlas/src", cx);

    assert_eq!(listed(&files, cx).as_deref(), Some("projects/atlas"));
    assert_eq!(
        files.read_with(cx, |files, _| files.leaving.clone()),
        Some(Leave::Browse("projects/atlas/src".to_owned()))
    );

    files.update(cx, |files, cx| files.stay(cx));

    assert_eq!(files.read_with(cx, |files, _| files.leaving.clone()), None);
    assert_eq!(draft(&files, cx).as_deref(), Some("PORT=3100\n"));

    browse(&files, "projects/atlas/src", cx);
    files.update(cx, |files, cx| files.confirm_leave(cx));
    testing::settle(&cx.executor());

    assert_eq!(draft(&files, cx), None);
    assert_eq!(listed(&files, cx).as_deref(), Some("projects/atlas/src"));
}

#[gpui::test]
fn a_root_keeps_its_edited_buffer_until_the_reader_returns(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    show(&files, "projects/atlas/.env", cx);
    edit(&files, "PORT=3100\n", cx);
    open(&files, SERVER, None, cx);

    files.read_with(cx, |files, _| {
        assert_eq!(files.root.as_deref(), Some(""));
        assert_eq!(files.draft, None);
        assert!(matches!(files.preview, Preview::Idle));
        assert_eq!(files.leaving, None);
    });

    open(&files, SERVER, Some(ATLAS), cx);

    assert_eq!(draft(&files, cx).as_deref(), Some("PORT=3100\n"));
    assert_eq!(
        shown_text(&files, cx).map(|(path, _)| path).as_deref(),
        Some("projects/atlas/.env")
    );
    assert_eq!(listed(&files, cx).as_deref(), Some("projects/atlas"));
    assert_eq!(files.read_with(cx, |files, _| files.leaving.clone()), None);
}

#[gpui::test]
fn a_server_keeps_its_edited_buffer_and_never_writes_it_to_another(cx: &mut TestAppContext) {
    let (agent, files) = opened(cx);

    show(&files, "projects/atlas/.env", cx);
    edit(&files, "PORT=3100\n", cx);
    open(&files, "srv-2", Some(ATLAS), cx);

    assert_eq!(
        files
            .read_with(cx, |files, _| files.server.clone())
            .as_deref(),
        Some("srv-2")
    );
    assert_eq!(draft(&files, cx), None);

    save(&files, cx);
    assert!(agent.asked("fs.write").is_empty());

    open(&files, SERVER, Some(ATLAS), cx);
    assert_eq!(draft(&files, cx).as_deref(), Some("PORT=3100\n"));
}

#[gpui::test]
fn the_same_root_returns_without_asking_to_drop_the_buffer(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    show(&files, "projects/atlas/.env", cx);
    edit(&files, "PORT=3100\n", cx);
    open(&files, SERVER, Some(ATLAS), cx);

    assert_eq!(files.read_with(cx, |files, _| files.leaving.clone()), None);
    assert_eq!(draft(&files, cx).as_deref(), Some("PORT=3100\n"));
}

fn rename(
    files: &Entity<Files>,
    path: &str,
    name: &str,
    cx: &mut TestAppContext,
) -> Option<String> {
    let task = files.update(cx, |files, cx| files.rename(path.to_owned(), name, cx));
    let refusal = cx.foreground_executor().block_test(async {
        let refusal = task.await;
        refusal.map(|problem| message(&problem))
    });

    testing::settle(&cx.executor());
    refusal
}

#[gpui::test]
fn a_rename_stays_in_its_folder_then_rereads_it(cx: &mut TestAppContext) {
    let (agent, files) = opened(cx);

    assert_eq!(
        rename(&files, "projects/atlas/.env", ".env.local", cx),
        None
    );
    assert_eq!(
        agent.asked("fs.rename"),
        [json!({ "path": "projects/atlas/.env", "to": "projects/atlas/.env.local" })]
    );
    assert_eq!(agent.asked("fs.list").len(), 2);
}

#[gpui::test]
fn a_rename_refusal_goes_back_to_the_field_without_a_reread(cx: &mut TestAppContext) {
    let agent = Agent::new();

    agent.answer("fs.rename", |params| {
        (params["to"] == "projects/atlas/src").then(|| {
            Err(refused(
                "conflict",
                "entrée déjà présente : projects/atlas/src",
                None,
            ))
        })
    });

    let (agent, files) = opened_with(agent, cx);

    assert_eq!(
        rename(&files, "projects/atlas/.env", "src", cx).as_deref(),
        Some("entrée déjà présente : projects/atlas/src")
    );
    assert!(files.read_with(cx, |files, _| files.problem.is_none()));
    assert_eq!(agent.asked("fs.list").len(), 1);
    assert_eq!(rename(&files, "projects/atlas/.env", "env", cx), None);
}

#[gpui::test]
fn an_open_file_follows_its_rename(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    show(&files, "projects/atlas/.env", cx);
    rename(&files, "projects/atlas/.env", "env", cx);

    assert_eq!(
        shown_text(&files, cx).map(|(path, _)| path).as_deref(),
        Some("projects/atlas/env")
    );
}

fn remove(files: &Entity<Files>, path: &str, recursive: bool, cx: &mut TestAppContext) {
    files.update(cx, |files, cx| files.remove(path.to_owned(), recursive, cx));
    testing::settle(&cx.executor());
}

#[gpui::test]
fn a_refused_removal_shows_the_agent_s_words(cx: &mut TestAppContext) {
    let agent = Agent::new();

    agent.answer("fs.remove", |_| {
        Some(Err(refused(
            "forbidden",
            "permission denied: projects/atlas/src",
            None,
        )))
    });

    let (agent, files) = opened_with(agent, cx);

    remove(&files, "projects/atlas/src", true, cx);

    assert_eq!(
        agent.asked("fs.remove"),
        [json!({ "path": "projects/atlas/src", "recursive": true })]
    );
    files.read_with(cx, |files, cx| {
        let removals = files.removals.read(cx);

        assert!(!removals.going(SERVER, "projects/atlas/src"));

        let Stage::Failed(problem) = &removals.list[0].stage else {
            panic!("{:?}", removals.list[0].stage);
        };

        assert_eq!(message(problem), "permission denied: projects/atlas/src");
    });
}

fn stages(files: &Entity<Files>, cx: &TestAppContext) -> Vec<String> {
    files.read_with(cx, |files, cx| {
        files
            .removals
            .read(cx)
            .list
            .iter()
            .map(|removal| format!("{} {:?}", removal.path, removal.stage))
            .collect()
    })
}

#[gpui::test]
fn a_folder_on_its_way_out_leaves_the_browser_usable_and_outlives_the_server_switch(
    cx: &mut TestAppContext,
) {
    let (agent, files) = opened(cx);
    let release = agent.hold("fs.remove");

    remove(&files, "projects/atlas/src", true, cx);
    files.read_with(cx, |files, cx| {
        let removals = files.removals.read(cx);

        assert!(removals.going(SERVER, "projects/atlas/src"));
        assert!(removals.going(SERVER, "projects/atlas/src/index.ts"));
        assert!(!removals.going(SERVER, "projects/atlas/srcs"));
        assert!(!removals.going("srv-2", "projects/atlas/src"));
    });

    remove(&files, "projects/atlas/src", true, cx);
    assert_eq!(agent.asked("fs.remove").len(), 1, "asked for only once");

    show(&files, "projects/atlas/.env", cx);
    assert!(shown_text(&files, cx).is_some());

    open(&files, "srv-2", None, cx);
    cx.executor().advance_clock(Duration::from_secs(2));
    let _ = release.send(());
    testing::settle(&cx.executor());

    assert_eq!(
        stages(&files, cx),
        ["projects/atlas/src Done { removed: 1 }"]
    );
    assert_eq!(
        cx.update(|cx| Announcements::get(cx).read(cx).polite.to_string()),
        format!("src is deleted from {SERVER}.")
    );

    cx.executor().advance_clock(Duration::from_secs(10));
    testing::settle(&cx.executor());
    assert!(stages(&files, cx).is_empty(), "the word leaves by itself");
}

#[gpui::test]
fn folders_past_the_client_s_sessions_wait_their_turn(cx: &mut TestAppContext) {
    let (agent, files) = opened(cx);
    let held: Vec<_> = (0..4).map(|_| agent.hold("fs.remove")).collect();

    for name in ["a", "b", "c", "d"] {
        remove(&files, name, true, cx);
    }

    assert_eq!(
        stages(&files, cx),
        ["a Running", "b Running", "c Running", "d Waiting"]
    );

    let mut held = held.into_iter();
    let _ = held.next().map(|first| first.send(()));
    testing::settle(&cx.executor());

    assert_eq!(stages(&files, cx), ["b Running", "c Running", "d Running"]);
}

#[gpui::test]
fn a_deletion_cut_midway_is_checked_never_asked_twice(cx: &mut TestAppContext) {
    let agent = Agent::new();
    let cut = |detail: &str| {
        Err(CallError::from(Refusal::Dropped {
            detail: detail.to_owned(),
        }))
    };
    let there = Rc::new(Cell::new(true));
    let seen = there.clone();

    agent.answer("fs.remove", move |_| Some(cut("reset by peer")));
    agent.answer("fs.stat", move |_| {
        (!seen.get()).then(|| Err(refused("bad_request", "nothing at src", None)))
    });

    let (agent, files) = opened_with(agent, cx);

    remove(&files, "projects/atlas/src", true, cx);
    assert_eq!(stages(&files, cx), ["projects/atlas/src Cut"]);

    cx.executor().advance_clock(Duration::from_secs(6));
    testing::settle(&cx.executor());
    assert_eq!(
        stages(&files, cx),
        ["projects/atlas/src Cut"],
        "still at it"
    );

    there.set(false);
    cx.executor().advance_clock(Duration::from_secs(6));
    testing::settle(&cx.executor());

    assert_eq!(
        stages(&files, cx),
        ["projects/atlas/src Done { removed: 0 }"]
    );
    assert_eq!(agent.asked("fs.remove").len(), 1);
}

#[gpui::test]
fn the_reader_inside_a_folder_that_goes_is_led_to_its_parent(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    browse(&files, "projects/atlas/src", cx);
    remove(&files, "projects/atlas/src", true, cx);

    assert_eq!(listed(&files, cx).as_deref(), Some("projects/atlas"));
}

fn walk(files: &Entity<Files>, back: bool, cx: &mut TestAppContext) -> bool {
    let walked = files.update(cx, |files, cx| {
        if back {
            files.back(cx)
        } else {
            files.forward(cx)
        }
    });

    testing::settle(&cx.executor());
    walked
}

#[gpui::test]
fn back_and_forward_walk_the_folders_browsed(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    assert!(!walk(&files, true, cx));

    browse(&files, "projects/atlas/src", cx);

    assert!(walk(&files, true, cx));
    assert_eq!(listed(&files, cx).as_deref(), Some("projects/atlas"));
    assert!(!walk(&files, true, cx));

    assert!(walk(&files, false, cx));
    assert_eq!(listed(&files, cx).as_deref(), Some("projects/atlas/src"));
    assert!(!walk(&files, false, cx));
}

#[gpui::test]
fn a_new_folder_browsed_drops_what_was_ahead(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    browse(&files, "projects/atlas/src", cx);
    walk(&files, true, cx);
    browse(&files, "projects/atlas/src", cx);

    assert!(!walk(&files, false, cx));
    assert!(walk(&files, true, cx));
    assert_eq!(listed(&files, cx).as_deref(), Some("projects/atlas"));
}

#[gpui::test]
fn walking_back_from_an_edited_buffer_waits_for_the_reader(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    browse(&files, "projects/atlas/src", cx);
    show(&files, "projects/atlas/src/index.ts", cx);
    edit(&files, "export {};\n", cx);

    assert!(walk(&files, true, cx));
    assert_eq!(listed(&files, cx).as_deref(), Some("projects/atlas/src"));
    assert_eq!(
        files.read_with(cx, |files, _| files.leaving.clone()),
        Some(Leave::Back)
    );

    files.update(cx, |files, cx| files.confirm_leave(cx));
    testing::settle(&cx.executor());

    assert_eq!(listed(&files, cx).as_deref(), Some("projects/atlas"));
    assert!(walk(&files, false, cx));
    assert_eq!(listed(&files, cx).as_deref(), Some("projects/atlas/src"));
}

#[gpui::test]
fn another_root_starts_a_fresh_history(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    browse(&files, "projects/atlas/src", cx);
    open(&files, SERVER, None, cx);

    assert!(!walk(&files, true, cx));
}

#[gpui::test]
fn the_open_file_closes_when_its_folder_goes(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    show(&files, "projects/atlas/src/index.ts", cx);
    browse(&files, "projects/atlas", cx);
    remove(&files, "projects/atlas/src", true, cx);

    assert!(files.read_with(cx, |files, _| matches!(files.preview, Preview::Idle)));
}

fn make(files: &Entity<Files>, name: &str, file: bool, cx: &mut TestAppContext) -> Option<String> {
    let task = files.update(cx, |files, cx| {
        if file {
            files.make_file(name, cx)
        } else {
            files.make_folder(name, cx)
        }
    });
    let refusal = cx.foreground_executor().block_test(async {
        let refusal = task.await;
        refusal.map(|problem| message(&problem))
    });

    testing::settle(&cx.executor());
    refusal
}

#[gpui::test]
fn a_folder_is_made_in_the_one_on_screen_then_reread(cx: &mut TestAppContext) {
    let (agent, files) = opened(cx);

    assert_eq!(make(&files, "docs", false, cx), None);
    assert_eq!(
        agent.asked("fs.mkdir"),
        [json!({ "path": "projects/atlas/docs" })]
    );
    assert_eq!(agent.asked("fs.list").len(), 2);
}

#[gpui::test]
fn an_empty_file_is_made_without_digest_then_opened_on_its_code(cx: &mut TestAppContext) {
    let (agent, files) = opened(cx);

    agent.add("projects/atlas", entry("notes.md", Kind::File));
    assert_eq!(make(&files, "notes.md", true, cx), None);

    assert_eq!(
        agent.asked("fs.write"),
        [json!({ "content": "", "path": "projects/atlas/notes.md" })]
    );
    assert_eq!(agent.asked("fs.list").len(), 2);
    assert_eq!(
        shown_text(&files, cx).map(|(path, _)| path).as_deref(),
        Some("projects/atlas/notes.md")
    );
    files.read_with(cx, |files, _| {
        assert_eq!(files.view, View::Source);
        assert!(files.problem.is_none());
    });
}

#[gpui::test]
fn a_file_that_exists_is_refused_and_what_is_open_stays(cx: &mut TestAppContext) {
    let agent = Agent::new();

    agent.answer("fs.write", |params| {
        (params["content"] == "").then(|| {
            Err(refused(
                "conflict",
                "projects/atlas/.env existe déjà",
                Some("Choisissez un autre nom."),
            ))
        })
    });

    let (agent, files) = opened_with(agent, cx);

    show(&files, "projects/atlas/.env", cx);

    assert_eq!(
        make(&files, ".env", true, cx).as_deref(),
        Some("projects/atlas/.env existe déjà")
    );
    assert!(files.read_with(cx, |files, _| files.problem.is_none()));
    assert_eq!(
        shown_text(&files, cx).map(|(path, _)| path).as_deref(),
        Some("projects/atlas/.env")
    );
    assert_eq!(agent.asked("fs.list").len(), 1);
}

#[gpui::test]
fn a_new_file_leaves_the_edited_buffer_on_screen(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    show(&files, "projects/atlas/.env", cx);
    edit(&files, "PORT=3100\n", cx);
    make(&files, "notes.md", true, cx);

    assert_eq!(
        shown_text(&files, cx).map(|(path, _)| path).as_deref(),
        Some("projects/atlas/.env")
    );
    assert_eq!(draft(&files, cx).as_deref(), Some("PORT=3100\n"));
    assert_eq!(files.read_with(cx, |files, _| files.leaving.clone()), None);
}

#[gpui::test]
fn the_sort_and_the_hidden_switch_are_remembered(cx: &mut TestAppContext) {
    let (_, files) = opened(cx);

    files.update(cx, |files, cx| {
        files.set_sort(crate::views::files::paths::Sort::Date, cx);
        files.set_hidden(true, cx);
    });

    let remote = Agent::new().shared();
    let again = cx.new(|cx| Files::new(remote, cx));

    again.read_with(cx, |files, _| {
        assert_eq!(files.sort, crate::views::files::paths::Sort::Date);
        assert!(files.hidden);
    });
}
