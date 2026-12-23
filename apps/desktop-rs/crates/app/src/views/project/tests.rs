use contract::ProjectBranchesResult;
use gpui::{Entity, TestAppContext};
use system::ForwardRefusal;

use crate::demo;
use crate::i18n::Locale;
use crate::stores::load::Load;
use crate::stores::navigation::{Navigation, ProjectTab};
use crate::testing;
use crate::views::forwards::store::{Forwards, Refused};
use crate::views::project::config::Part;
use crate::views::project::dns;
use crate::views::project::editors::EditorId;
use crate::views::project::processes::{Edit, SpanProblem};
use crate::views::project::store::GitReading;
use crate::views::project::{ProjectPage, page};

fn opened(project: &str, cx: &mut TestAppContext) -> Entity<ProjectPage> {
    cx.update(|cx| {
        testing::app(Locale::En, cx);
        testing::show_recording("demo-atelier", cx);
        Navigation::get(cx).update(cx, |navigation, cx| navigation.select(project, cx));

        page(cx).unwrap_or_else(|| panic!("no page for {project}"))
    })
}

fn branches(repo: bool) -> ProjectBranchesResult {
    ProjectBranchesResult {
        current: "main".into(),
        dirty: false,
        local: vec!["main".into()],
        remote: Vec::new(),
        repo,
        root: "/home/dev/projects/intranet".into(),
    }
}

#[gpui::test]
fn reading_the_git_state_again_keeps_the_last_one_on_screen(cx: &mut TestAppContext) {
    let page = opened("intranet", cx);
    testing::settle(&cx.executor());

    let git = demo::recording("demo-atelier")
        .and_then(|recording| recording.git.get("intranet").cloned())
        .unwrap_or_else(|| panic!("no git for intranet"));

    page.update(cx, |page, cx| {
        page.show_git(git, cx);
        assert!(!page.is_reading("git"));

        page.read_git(cx);

        assert!(page.is_reading("git"));
        assert!(matches!(page.git, GitReading::Read { .. }));
    });
    testing::settle(&cx.executor());

    page.update(cx, |page, _| assert!(!page.is_reading("git")));
}

#[gpui::test]
fn the_configuration_opens_on_the_project_as_it_is_and_saves_only_a_change(
    cx: &mut TestAppContext,
) {
    let page = opened("intranet", cx);

    cx.update(|cx| {
        page.update(cx, |page, cx| {
            page.open_tab(ProjectTab::Configuration, Part::Processes, cx)
        });

        let config = page
            .update(cx, |page, cx| page.config(cx))
            .unwrap_or_else(|| panic!("no configuration"));

        assert_eq!(config.read(cx).part, Part::Processes);
        assert!(!config.read(cx).ready());
        assert!(config.read(cx).gated());

        let (key, row) = {
            let draft = &config.read(cx).draft.processes[1];

            (draft.key, draft.rows[0].key)
        };

        config.update(cx, |config, cx| {
            config.edit(Edit::RowPort(key, row, 3005), cx)
        });

        assert_eq!(
            config.read(cx).span_problem(1),
            Some(SpanProblem::SpanTaken),
            "3005–3010 runs into vite-starter's 3010"
        );
        assert!(!config.read(cx).ready());

        config.update(cx, |config, cx| {
            config.edit(Edit::RowPort(key, row, 3300), cx)
        });

        assert!(config.read(cx).ready());
        assert_eq!(page.read(cx).tab(cx), ProjectTab::Configuration);
    });
}

#[gpui::test]
fn leaving_the_configuration_lets_its_draft_go(cx: &mut TestAppContext) {
    let page = opened("intranet", cx);

    cx.update(|cx| {
        page.update(cx, |page, cx| page.set_tab(ProjectTab::Configuration, cx));

        let first = page.update(cx, |page, cx| page.config(cx));

        page.update(cx, |page, cx| page.set_tab(ProjectTab::Overview, cx));
        page.update(cx, |page, cx| page.set_tab(ProjectTab::Configuration, cx));

        let second = page.update(cx, |page, cx| page.config(cx));

        assert_ne!(
            first.map(|entity| entity.entity_id()),
            second.map(|entity| entity.entity_id())
        );
    });
}

#[gpui::test]
fn a_remembered_diff_falls_back_once_the_folder_is_no_repository(cx: &mut TestAppContext) {
    let page = opened("vite-starter", cx);

    cx.update(|cx| {
        page.update(cx, |page, cx| page.set_tab(ProjectTab::Diff, cx));
        assert_eq!(page.read(cx).tab(cx), ProjectTab::Diff);

        page.update(cx, |page, _| page.branches = Load::Ready(branches(false)));
        assert_eq!(page.read(cx).tab(cx), ProjectTab::Overview);

        page.update(cx, |page, _| page.branches = Load::Ready(branches(true)));
        assert_eq!(page.read(cx).tab(cx), ProjectTab::Diff);
    });
}

#[gpui::test]
fn every_reading_says_why_it_failed_without_a_server(cx: &mut TestAppContext) {
    let page = opened("flyleaf-api", cx);

    cx.update(|cx| page.update(cx, |page, cx| page.set_tab(ProjectTab::Diff, cx)));
    cx.run_until_parked();

    cx.update(|cx| {
        let page = page.read(cx);

        assert!(page.tree.refusal().is_some());
        assert!(page.env.refusal().is_some());
        assert!(page.branches.refusal().is_some());
    });
}

#[gpui::test]
fn a_new_branch_form_starts_empty_and_a_pick_is_not_a_switch(cx: &mut TestAppContext) {
    let page = opened("flyleaf-api", cx);

    cx.update(|cx| {
        page.update(cx, |page, cx| {
            page.pick_branch("release".into(), cx);
            page.set_creating(true, cx);
            page.type_branch("feat/x".into(), cx);
        });

        let form = &page.read(cx).branch_form;

        assert!(form.creating);
        assert_eq!(form.picked, None);
        assert_eq!(form.name, "feat/x");
        assert!(!page.read(cx).pending.any());
    });
}

#[gpui::test]
fn an_address_is_reached_once_on_the_sidebars_forwards_and_a_refusal_is_kept(
    cx: &mut TestAppContext,
) {
    let page = opened("intranet", cx);

    cx.update(|cx| {
        page.update(cx, |page, cx| {
            page.reach(8081, "server", cx);
            page.reach(8081, "server", cx);
        });

        let reached = Forwards::get(cx).read(cx).list();

        assert_eq!(reached.len(), 1);
        assert_eq!(reached[0].label, "intranet/server");
        assert_eq!(reached[0].remote_port, 8081);
        assert!(page.read(cx).reach_refused.is_none());

        page.update(cx, |page, cx| page.reach(0, "server", cx));

        assert_eq!(
            page.read(cx).reach_refused,
            Some(Refused::Port(ForwardRefusal::PortRange))
        );
    });
}

fn with_git(page: &Entity<ProjectPage>, project: &str, cx: &mut TestAppContext) {
    let git = crate::demo::recording("demo-atelier")
        .and_then(|recording| recording.git.get(project).cloned())
        .unwrap_or_else(|| panic!("no git for {project}"));

    cx.update(|cx| page.update(cx, |page, cx| page.show_git(git, cx)));
}

#[gpui::test]
fn an_editor_first_asks_for_the_include_line_then_opens_the_folder_by_the_ssh_name(
    cx: &mut TestAppContext,
) {
    let page = opened("flyleaf-api", cx);

    with_git(&page, "flyleaf-api", cx);

    cx.update(|cx| {
        assert_eq!(page.read(cx).share_first.as_deref(), Some("~/.ssh/config"));

        page.update(cx, |page, cx| page.pick_editor(EditorId::Vscode, cx));
    });

    assert_eq!(
        cx.update(|cx| page.read(cx).editor_asking),
        Some(EditorId::Vscode)
    );
    assert_eq!(cx.opened_url(), None);

    cx.update(|cx| page.update(cx, |page, cx| page.share_and_open(EditorId::Vscode, cx)));
    testing::settle(&cx.executor());

    assert_eq!(
        cx.opened_url().as_deref(),
        Some("vscode://vscode-remote/ssh-remote+atelier/home/dev/projects/flyleaf/api")
    );

    cx.update(|cx| {
        assert_eq!(page.read(cx).share_first, None);
        assert_eq!(page.read(cx).editor_asking, None);

        page.update(cx, |page, cx| page.pick_editor(EditorId::Jetbrains, cx));

        assert_eq!(page.read(cx).editor_asking, None);
    });

    let opened = cx.opened_url().unwrap_or_default();

    assert!(
        opened.starts_with("jetbrains-gateway://connect#type=ssh&host=atelier&port=22&user=dev"),
        "{opened}"
    );
}

#[gpui::test]
fn the_demo_account_already_holds_the_recorded_names(cx: &mut TestAppContext) {
    let records = cx.update(|cx| {
        testing::app(Locale::En, cx);
        dns::records(cx)
    });
    let exposure = Ok(Some(dns::ServerExposure {
        tunnel_id: dns::DEMO_TUNNEL.into(),
        domain: dns::DEMO_ZONE.into(),
    }));
    let hostnames = [
        "intranet.atelier.example".to_owned(),
        "shop.atelier.example".to_owned(),
    ];

    assert_eq!(
        dns::sync_records(records.as_deref(), exposure, &hostnames),
        Ok(1)
    );
}

#[gpui::test]
fn a_folder_without_a_repository_still_opens_in_an_editor(cx: &mut TestAppContext) {
    let page = opened("vite-starter", cx);
    let mut git = demo::recording("demo-atelier")
        .and_then(|recording| recording.git.get("intranet").cloned())
        .unwrap_or_else(|| panic!("no git for intranet"));

    git.repo = false;
    git.root = String::new();

    cx.update(|cx| {
        let page = page.read(cx);

        assert_eq!(
            Some(page.folder(&git, cx)),
            page.project(cx).map(|project| project.path)
        );
    });
}
