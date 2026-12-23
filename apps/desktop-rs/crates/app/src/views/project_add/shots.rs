//! `cargo test -p pupitre-desktop attempt_shots -- --ignored` draws the creations and the projects that start nothing.

use std::sync::Arc;

use contract::{AgentError, Project, ProjectState};
use gpui::{App, AppContext, Entity, HeadlessAppContext};
use serde_json::json;

use agent_client::CallError;

use crate::demo;
use crate::i18n::Locale;
use crate::screenshots::{both_themes, open, shell_on};
use crate::stores::navigation::{Navigation, ProjectTab, View};
use crate::stores::snapshot::Snapshot;
use crate::testing;
use crate::views::project::config::Part;
use crate::views::project::page;
use crate::views::project_add::ProjectAdd;
use crate::views::project_add::attempts::Attempts;
use crate::views::project_add::store::{PhaseId, PhaseStatus, Run, SourceKind};
use crate::views::shell::Shell;

const WHY: &str = "error: Script not found \"dev\"";

fn headless() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    )
}

fn recorded(name: &str) -> Project {
    demo::recording("demo-atelier")
        .and_then(|recording| {
            recording
                .snapshot
                .projects
                .into_iter()
                .find(|project| project.name == name)
        })
        .unwrap_or_else(|| panic!("no project {name}"))
}

fn form(cx: &mut App) -> Entity<ProjectAdd> {
    let form = ProjectAdd::get(cx).unwrap_or_else(|| panic!("no form"));

    form.update(cx, |form, cx| {
        let projects = Snapshot::get(cx)
            .read(cx)
            .projects(Some("demo-atelier"))
            .to_vec();

        form.show_known(projects, true, cx);
    });
    form
}

fn filled(form: &Entity<ProjectAdd>, source: &str, cmd: &str, cx: &mut App) {
    let answer = json!({ "processes": [{ "id": "web", "dir": ".", "pkgmgr": "bun", "cmd": cmd }] });

    form.update(cx, |form, cx| {
        form.set_kind(SourceKind::Git, cx);
        form.set_source(source.into(), cx);
        form.show_detection(
            serde_json::from_value(answer).unwrap_or_else(|error| panic!("{error}")),
            cx,
        );
    });
}

fn failed(form: &Entity<ProjectAdd>, cx: &mut App) {
    form.update(cx, |form, cx| {
        form.registered = Some(Project {
            name: form.draft.name.clone(),
            ..recorded("vite-starter")
        });

        for phase in &mut form.phases {
            phase.status = match phase.id {
                PhaseId::Up => PhaseStatus::Fail,
                PhaseId::Logs => PhaseStatus::Pending,
                _ => PhaseStatus::Ok,
            };
        }

        form.logs = vec!["$ bun run dev".into(), WHY.into()];
        form.run = Run::Failed {
            phase: PhaseId::Up,
            error: CallError::Agent(Box::new(AgentError {
                code: "internal".into(),
                message: "site is not running: the agent reports it as failed.".into(),
                fix: Some("Read the journal below, fix the start command, then try again.".into()),
                remedy: None,
            })),
        };
        cx.notify();
    });
}

fn walk(cx: &mut HeadlessAppContext, window: gpui::AnyWindowHandle, suffix: &str) {
    let first = cx.update(|cx| {
        let form = form(cx);

        filled(
            &form,
            "https://github.com/flyleaf/site.git",
            "bun run dev",
            cx,
        );
        failed(&form, cx);
        form
    });

    both_themes(cx, window, &format!("attempt-failed{suffix}"));

    cx.update(|cx| {
        first.update(cx, |form, cx| form.park(cx));
    });
    both_themes(cx, window, &format!("attempt-fixing{suffix}"));

    let second = cx.update(|cx| {
        failed(&first, cx);

        let attempts = Attempts::get(cx).unwrap_or_else(|| panic!("no attempts"));

        attempts.update(cx, |attempts, cx| attempts.another(cx));

        let second = form(cx);

        filled(
            &second,
            "https://github.com/flyleaf/component-kit.git",
            "",
            cx,
        );
        second
    });

    both_themes(cx, window, &format!("attempt-bare-config{suffix}"));

    cx.update(|cx| {
        second.update(cx, |form, cx| {
            form.phases
                .retain(|phase| matches!(phase.id, PhaseId::Add | PhaseId::Sources));

            for phase in &mut form.phases {
                phase.status = PhaseStatus::Ok;
            }

            form.run = Run::Done {
                name: "component-kit".into(),
                state: ProjectState::Stopped,
                url: None,
            };
            cx.notify();
        });
    });
    both_themes(cx, window, &format!("attempt-bare-done{suffix}"));
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn attempt_shots() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::ProjectAdd);

    walk(&mut cx, window, "");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn attempt_shots_narrow() {
    let mut cx = headless();

    cx.update(|cx| {
        testing::app(Locale::Fr, cx);
        testing::show_recording("demo-atelier", cx);
        Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::ProjectAdd, cx));
    });

    let window = open(&mut cx, 940., 840., |_, cx| cx.new(Shell::new));

    walk(&mut cx, window, "-940");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn attempt_shots_bare_project() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::Dashboard);

    cx.update(|cx| {
        let mut snapshot = demo::recording("demo-atelier")
            .unwrap_or_else(|| panic!("no recording"))
            .snapshot;

        snapshot.projects.insert(
            1,
            Project {
                name: "component-kit".into(),
                dir: "flyleaf/component-kit".into(),
                path: "/home/dev/projects/flyleaf/component-kit".into(),
                processes: Vec::new(),
                state: ProjectState::Stopped,
                ..recorded("vite-starter")
            },
        );
        Snapshot::get(cx).update(cx, |held, cx| held.show("demo-atelier", snapshot, cx));
    });
    both_themes(&mut cx, window, "bare-dashboard");

    let page = cx.update(|cx| {
        Navigation::get(cx).update(cx, |navigation, cx| navigation.select("component-kit", cx));

        page(cx).unwrap_or_else(|| panic!("no page"))
    });

    cx.run_until_parked();
    both_themes(&mut cx, window, "bare-overview");

    cx.update(|cx| {
        page.update(cx, |page, cx| {
            page.open_tab(ProjectTab::Configuration, Part::Processes, cx);

            if let Some(config) = page.config(cx) {
                config.update(cx, |config, _| config.bare = true);
            }
        })
    });
    both_themes(&mut cx, window, "bare-config");
}
