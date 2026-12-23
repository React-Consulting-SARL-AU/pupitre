use std::sync::Arc;
use std::time::Duration;

use gpui::{App, Entity, TestAppContext};
use serde_json::json;

use crate::demo;
use crate::i18n::Locale;
use crate::stores::navigation::{Navigation, View};
use crate::stores::snapshot::Snapshot;
use crate::testing;
use crate::views::project::process_card::ProcessForm;
use crate::views::project::processes::Edit;
use crate::views::project_add::ProjectAdd;
use crate::views::project_add::attempts::Attempts;
use crate::views::project_add::scripted::{self, Machine};
use crate::views::project_add::store::{Declaration, PhaseId, Run, SourceKind, Step};

const SOURCE: &str = "https://github.com/me/site.git";

fn go(view: View, cx: &mut App) {
    Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(view, cx));
}

fn current(cx: &mut TestAppContext) -> Entity<ProjectAdd> {
    cx.update(|cx| ProjectAdd::get(cx).unwrap_or_else(|| panic!("no form")))
}

/// The agent answers from a thread of its own: the wait is real time, and bounded.
fn until(cx: &mut TestAppContext, what: &str, mut met: impl FnMut(&mut App) -> bool) {
    for _ in 0..1000 {
        testing::settle(&cx.executor());

        if cx.update(&mut met) {
            return;
        }

        std::thread::sleep(Duration::from_millis(5));
    }

    panic!("never: {what}");
}

fn read(form: &Entity<ProjectAdd>, times: usize, machine: &Machine, cx: &mut TestAppContext) {
    let form = form.clone();

    until(cx, "the projects of the server are read", |cx| {
        machine.called("project.list") >= times && form.read(cx).known.ready().is_some()
    });
}

/// Without an exposure, no name goes on the web and no DNS account is asked for anything.
fn show_unpublished(cx: &mut App) {
    let mut recording = demo::recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));

    recording
        .snapshot
        .services
        .retain(|service| !service.id.starts_with("exposure."));
    Snapshot::get(cx).update(cx, |snapshot, cx| {
        snapshot.show("demo-atelier", recording.snapshot, cx);
    });
}

fn opened(cx: &mut TestAppContext) -> (Arc<Machine>, Entity<ProjectAdd>) {
    let machine = Arc::new(Machine::default());
    let given = machine.clone();

    cx.executor().allow_parking();
    cx.update(|cx| {
        testing::app(Locale::En, cx);
        scripted::install(&given, cx);
        show_unpublished(cx);
        go(View::ProjectAdd, cx);
    });

    let form = current(cx);

    read(&form, 1, &machine, cx);

    (machine, form)
}

fn detected(form: &Entity<ProjectAdd>, cmd: &str, cx: &mut TestAppContext) {
    let answer = json!({ "processes": [{ "id": "web", "dir": ".", "pkgmgr": "bun", "cmd": cmd }] });

    form.update(cx, |form, cx| {
        form.set_kind(SourceKind::Git, cx);
        form.set_source(SOURCE.into(), cx);
        form.show_detection(
            serde_json::from_value(answer).unwrap_or_else(|error| panic!("{error}")),
            cx,
        );
    });
}

fn launched(form: &Entity<ProjectAdd>, cx: &mut TestAppContext) {
    form.update(cx, |form, cx| {
        assert!(form.ready());
        form.launch(cx);
    });
}

fn ended(form: &Entity<ProjectAdd>, cx: &mut TestAppContext) {
    let form = form.clone();

    until(cx, "the run ends", |cx| {
        !matches!(form.read(cx).run, Run::Running)
    });
}

fn failed_at_start(cx: &mut TestAppContext) -> (Arc<Machine>, Entity<ProjectAdd>) {
    let (machine, form) = opened(cx);

    machine.state().dies_on = Some("bun run oops".into());
    detected(&form, "bun run oops", cx);
    launched(&form, cx);
    ended(&form, cx);

    form.update(cx, |form, _| {
        let Run::Failed { phase, error } = &form.run else {
            panic!("the start did not fail");
        };

        assert_eq!(*phase, PhaseId::Up, "{error:?}");
        assert!(form.registered.is_some());
        assert_eq!(form.logs, ["said the process"]);
    });

    (machine, form)
}

#[gpui::test]
fn after_a_finished_creation_the_screen_opens_on_an_empty_form(cx: &mut TestAppContext) {
    let (machine, form) = opened(cx);

    detected(&form, "bun run dev", cx);
    launched(&form, cx);
    ended(&form, cx);

    let taken = form.update(cx, |form, _| {
        assert!(matches!(form.run, Run::Done { .. }));
        form.draft.processes[0].rows[0].port
    });
    let read_before = machine.called("project.list");

    cx.update(|cx| {
        go(View::Dashboard, cx);
        go(View::ProjectAdd, cx);
    });

    let next = current(cx);

    assert_ne!(next, form);
    read(&next, read_before + 1, &machine, cx);
    next.update(cx, |form, _| {
        assert!(!form.touched());
        assert!(matches!(form.run, Run::Idle));
        assert_eq!(form.step, Step::Source);
        assert_ne!(form.draft.processes[0].rows[0].port, taken);
    });
}

#[gpui::test]
fn a_removed_project_gives_its_port_back_to_the_next_form(cx: &mut TestAppContext) {
    let (machine, form) = opened(cx);

    detected(&form, "bun run dev", cx);

    let port = form.update(cx, |form, _| form.draft.processes[0].rows[0].port);

    launched(&form, cx);
    ended(&form, cx);
    machine.state().projects.clear();

    let read_before = machine.called("project.list");

    cx.update(|cx| {
        go(View::Dashboard, cx);
        go(View::ProjectAdd, cx);
    });

    let next = current(cx);

    read(&next, read_before + 1, &machine, cx);
    detected(&next, "bun run dev", cx);
    next.update(cx, |form, _| {
        assert_eq!(form.draft.processes[0].rows[0].port, port);
        assert!(form.declared().is_none());
        assert!(form.ready());
    });
}

#[gpui::test]
fn a_failed_start_is_fixed_on_the_same_project(cx: &mut TestAppContext) {
    let (machine, form) = failed_at_start(cx);

    form.update(cx, |form, cx| {
        form.park(cx);
        assert_eq!(form.step, Step::Config);
        assert!(form.declared().is_none(), "its own project is not a rival");
        assert!(form.row_problems(0).iter().all(Option::is_none));

        let key = form.draft.processes[0].key;

        form.edit(Edit::Cmd(key, "bun run dev".into()), cx);
    });
    launched(&form, cx);
    ended(&form, cx);

    form.update(cx, |form, _| assert!(matches!(form.run, Run::Done { .. })));
    assert_eq!(machine.called("project.add"), 1);
    assert_eq!(machine.called("project.update"), 1);
    assert_eq!(machine.called("project.restart"), 1);
    assert_eq!(machine.state().projects.len(), 1);
}

#[gpui::test]
fn the_failed_step_alone_is_tried_again(cx: &mut TestAppContext) {
    let (machine, form) = failed_at_start(cx);

    machine.state().dies_on = None;
    form.update(cx, |form, cx| form.retry(cx));
    ended(&form, cx);

    form.update(cx, |form, _| assert!(matches!(form.run, Run::Done { .. })));
    assert_eq!(machine.called("project.add"), 1);
    assert_eq!(machine.called("project.pull"), 1);
}

#[gpui::test]
fn another_name_replaces_the_declared_project(cx: &mut TestAppContext) {
    let (machine, form) = failed_at_start(cx);

    machine.state().dies_on = None;
    form.update(cx, |form, cx| {
        form.park(cx);
        form.set_name("storefront".into(), cx);
        assert!(matches!(form.declaration(), Declaration::Replace { .. }));
    });
    machine.state().refuses_add = true;
    launched(&form, cx);
    ended(&form, cx);

    form.update(cx, |form, cx| {
        assert!(matches!(form.run, Run::Failed { .. }));
        assert!(form.registered.is_none(), "the first one already left");
        form.retry(cx);
    });
    ended(&form, cx);

    let state = machine.state();

    assert_eq!(state.projects.len(), 1);
    assert_eq!(state.projects[0]["name"], "storefront");
}

#[gpui::test]
fn a_failed_project_is_removed_and_the_form_stays_filled(cx: &mut TestAppContext) {
    let (machine, form) = failed_at_start(cx);
    let port = form.update(cx, |form, cx| {
        form.withdraw(cx);
        assert!(form.withdrawing());
        form.draft.processes[0].rows[0].port
    });
    let held = form.clone();

    until(cx, "the project leaves", |cx| !held.read(cx).withdrawing());

    assert!(machine.state().projects.is_empty());
    form.update(cx, |form, _| {
        assert!(matches!(form.run, Run::Idle));
        assert!(form.registered.is_none());
        assert_eq!(form.draft.source, SOURCE);
        assert_eq!(form.draft.processes[0].rows[0].port, port);
        assert!(form.ready());
        assert!(matches!(form.declaration(), Declaration::Add(_)));
    });
}

#[gpui::test]
fn a_failed_creation_whose_project_was_removed_elsewhere_leaves_an_empty_form(
    cx: &mut TestAppContext,
) {
    let (machine, form) = failed_at_start(cx);

    cx.update(|cx| go(View::Dashboard, cx));
    machine.state().projects.clear();
    cx.update(|cx| go(View::ProjectAdd, cx));

    let form = {
        let held = form.clone();

        until(cx, "the form is emptied", |cx| !held.read(cx).touched());
        form
    };

    form.update(cx, |form, _| assert!(matches!(form.run, Run::Idle)));
}

#[gpui::test]
fn a_failed_creation_waits_as_it_was_left(cx: &mut TestAppContext) {
    let (machine, form) = failed_at_start(cx);
    let read_before = machine.called("project.list");

    cx.update(|cx| {
        go(View::Settings, cx);
        go(View::ProjectAdd, cx);
    });
    read(&form, read_before + 1, &machine, cx);

    assert_eq!(current(cx), form);
    form.update(cx, |form, _| {
        assert!(matches!(form.run, Run::Failed { .. }));
        assert_eq!(form.draft.source, SOURCE);
    });
}

#[gpui::test]
fn a_running_creation_goes_on_while_another_one_starts(cx: &mut TestAppContext) {
    let (machine, first) = opened(cx);

    machine.state().pull_waits = true;
    detected(&first, "bun run dev", cx);
    launched(&first, cx);

    let held = machine.clone();

    until(cx, "the clone is under way", |_| {
        held.state().projects.len() == 1
    });
    cx.update(|cx| {
        go(View::Dashboard, cx);
        go(View::ProjectAdd, cx);
    });

    let second = current(cx);

    assert_ne!(second, first);
    second.update(cx, |form, cx| {
        assert!(!form.touched());
        form.set_name("other".into(), cx);
    });
    cx.update(|cx| {
        let attempts = Attempts::get(cx).unwrap_or_else(|| panic!("no attempts"));

        assert_eq!(
            attempts.read(cx).others("demo-atelier", cx),
            vec![first.clone()]
        );
        assert!(matches!(first.read(cx).run, Run::Running));
    });

    machine.release_pull();
    ended(&first, cx);

    first.update(cx, |form, _| assert!(matches!(form.run, Run::Done { .. })));
    second.update(cx, |form, _| assert_eq!(form.draft.name, "other"));

    cx.update(|cx| {
        let attempts = Attempts::get(cx).unwrap_or_else(|| panic!("no attempts"));

        attempts.update(cx, |attempts, cx| attempts.resume(&first, cx));
        assert_eq!(attempts.read(cx).current(), first);
        assert_eq!(
            attempts.read(cx).others("demo-atelier", cx),
            vec![second.clone()]
        );
    });
}

#[gpui::test]
fn an_unfinished_form_survives_a_detour_until_the_reader_clears_it(cx: &mut TestAppContext) {
    let (_, form) = opened(cx);

    form.update(cx, |form, cx| {
        form.set_kind(SourceKind::Git, cx);
        form.set_source(SOURCE.into(), cx);
    });
    cx.update(|cx| {
        go(View::Settings, cx);
        go(View::ProjectAdd, cx);
    });

    assert_eq!(current(cx), form);
    form.update(cx, |form, cx| {
        assert_eq!(form.draft.source, SOURCE);
        assert!(form.touched());
        form.reset(cx);
        assert!(!form.touched());
    });
}

#[gpui::test]
fn a_source_with_no_command_creates_a_project_that_starts_nothing(cx: &mut TestAppContext) {
    let (machine, form) = opened(cx);

    detected(&form, "", cx);
    form.update(cx, |form, _| {
        assert!(form.draft.processes.is_empty());
        assert!(form.ready());
    });
    launched(&form, cx);
    ended(&form, cx);

    form.update(cx, |form, _| {
        assert!(matches!(&form.run, Run::Done { url: None, .. }));
        assert_eq!(
            form.phases.iter().map(|phase| phase.id).collect::<Vec<_>>(),
            [PhaseId::Add, PhaseId::Sources]
        );
    });
    assert_eq!(machine.called("project.up"), 0);
    assert_eq!(machine.called("project.install"), 0);
    assert_eq!(machine.state().projects[0]["processes"], json!([]));
}

#[gpui::test]
fn turning_a_start_back_on_gives_the_processes_back(cx: &mut TestAppContext) {
    let (_, form) = opened(cx);

    detected(&form, "bun run dev", cx);
    form.update(cx, |form, cx| {
        form.edit(Edit::StartsNothing(true), cx);
        assert!(form.draft.processes.is_empty());
        form.edit(Edit::StartsNothing(false), cx);
        assert_eq!(form.draft.processes[0].cmd, "bun run dev");
    });
}
