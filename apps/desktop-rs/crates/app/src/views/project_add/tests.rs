use std::sync::Arc;

use agent_client::CallError;
use gpui::{App, Entity, TestAppContext};
use serde_json::json;

use crate::i18n::Locale;
use crate::stores::navigation::{Navigation, View};
use crate::stores::snapshot::Snapshot;
use crate::testing;
use crate::views::install::managed::{Connected, HeldConnection, Tunnels, provide};
use crate::views::project::process_card::ProcessForm;
use crate::views::project::processes::{Edit, published_names};
use crate::views::project::web_names::{Affix, ServerNames};
use crate::views::project_add::ProjectAdd;
use crate::views::project_add::github::fake::{FakeGithub, repo};
use crate::views::project_add::github::{Repos, Sourced};
use crate::views::project_add::store::{
    Detection, SourceKind, Step, folder_from_source, name_from_source, name_refused,
};

fn form(cx: &mut TestAppContext) -> Entity<ProjectAdd> {
    form_given(cx, |_| {})
}

/// The form opened after `given` set what this computer holds.
fn form_given(cx: &mut TestAppContext, given: impl FnOnce(&mut App)) -> Entity<ProjectAdd> {
    cx.update(|cx| {
        testing::app(Locale::En, cx);
        given(cx);
        testing::show_recording("demo-atelier", cx);
        Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::ProjectAdd, cx));

        let form = ProjectAdd::get(cx).unwrap_or_else(|| panic!("no form"));
        let projects = Snapshot::get(cx)
            .read(cx)
            .projects(Some("demo-atelier"))
            .to_vec();

        form.update(cx, |form, cx| form.show_known(projects, true, cx));
        form
    })
}

#[test]
fn a_name_and_a_folder_follow_the_source() {
    assert_eq!(
        name_from_source("https://github.com/me/My.Site.git"),
        "my.site"
    );
    assert_eq!(
        name_from_source("git@github.com:me/shop api.git"),
        "shop-api"
    );
    assert_eq!(name_from_source("  "), "");
    assert_eq!(
        folder_from_source("https://github.com/me/site.git", "site"),
        "site"
    );
    assert_eq!(folder_from_source("/clients/acme/", "acme"), "clients/acme");
    assert_eq!(folder_from_source("../up", "up"), "up");
    assert!(name_refused("My Site"));
    assert!(!name_refused("my.site_2"));
    assert!(!name_refused(""));
}

#[gpui::test]
fn a_source_names_the_project_until_the_reader_does(cx: &mut TestAppContext) {
    let form = form(cx);

    cx.update(|cx| {
        form.update(cx, |form, cx| {
            form.set_source("https://github.com/me/site.git".into(), cx)
        });
        assert_eq!(form.read(cx).draft.name, "site");
        assert_eq!(form.read(cx).draft.dir, "site");

        form.update(cx, |form, cx| form.set_name("storefront".into(), cx));
        form.update(cx, |form, cx| {
            form.set_source("https://github.com/me/other.git".into(), cx)
        });
        assert_eq!(form.read(cx).draft.name, "storefront");
    });
}

#[gpui::test]
fn a_detection_fills_the_processes_on_free_ports_and_opens_the_form(cx: &mut TestAppContext) {
    let form = form(cx);

    cx.update(|cx| {
        form.update(cx, |form, cx| {
            form.set_source("https://github.com/me/site.git".into(), cx);
            form.show_detection(
                serde_json::from_value(json!({ "processes": [
                    { "id": "web", "dir": ".", "pkgmgr": "bun", "cmd": "bun run dev --port 3000", "port_hint": 3000 }
                ]}))
                .unwrap_or_else(|error| panic!("{error}")),
                cx,
            );
        });

        let held = form.read(cx);

        assert_eq!(held.step, Step::Config);
        assert!(matches!(held.detection, Detection::Read { .. }));
        assert_eq!(held.draft.processes[0].id, "web");
        assert_ne!(held.draft.processes[0].rows[0].port, 3000, "3000 is held by flyleaf-api");
        assert!(held.ready());
        assert_eq!(held.params().repo.as_deref(), Some("https://github.com/me/site.git"));
    });
}

#[gpui::test]
fn a_project_already_declared_is_refused_as_a_whole(cx: &mut TestAppContext) {
    let form = form(cx);

    cx.update(|cx| {
        form.update(cx, |form, cx| {
            form.set_source("https://github.com/eapc/intranet.git".into(), cx)
        });

        let held = form.read(cx);

        assert_eq!(
            held.declared().map(|project| project.name),
            Some("intranet".to_owned())
        );
        assert!(held.detected);
        assert!(!held.ready());
        assert_eq!(held.draft.processes.len(), 2);
        assert!(held.row_problems(0).iter().all(Option::is_none));
    });
}

#[gpui::test]
fn an_edited_list_is_no_longer_replaced_and_a_folder_reads_in_place(cx: &mut TestAppContext) {
    let form = form(cx);

    cx.update(|cx| {
        form.update(cx, |form, cx| {
            form.set_kind(SourceKind::Dir, cx);
            form.pick_folder("sandbox/new-site".into(), cx);
            form.edit(Edit::AddProcess, cx);
        });

        let held = form.read(cx);

        assert_eq!(held.draft.dir, "sandbox/new-site");
        assert_eq!(held.draft.name, "new-site");
        assert_eq!(held.draft.processes.len(), 2);
        assert_eq!(held.params().repo, None);
    });

    cx.update(|cx| form.update(cx, |form, cx| form.pick_folder("sandbox/other".into(), cx)));
    cx.update(|cx| assert_eq!(form.read(cx).draft.processes.len(), 2));
}

/// A GitHub account connected on this computer, as the connections hand it to the screens.
struct GithubConnected;

impl Connected for GithubConnected {
    fn held(&self, kind: &str) -> Option<HeldConnection> {
        (kind == "github").then(|| HeldConnection {
            token: "ghp_test_only".into(),
            account_id: Some("flyleaf".into()),
            settings: serde_json::Map::new(),
        })
    }

    fn tunnels(&self) -> Option<Box<dyn Tunnels>> {
        None
    }

    fn records(&self) -> Option<Box<dyn crate::views::project::dns::Records>> {
        None
    }

    fn repos(&self, _: &str) -> Result<Vec<platform::GithubRepo>, String> {
        Ok(Vec::new())
    }
}

#[gpui::test]
fn without_a_github_account_the_source_says_so(cx: &mut TestAppContext) {
    let form = form(cx);

    testing::settle(&cx.executor());

    cx.update(|cx| {
        assert_eq!(form.read(cx).draft.kind, SourceKind::Github);
        assert!(matches!(form.read(cx).repos, Repos::Absent));
    });
}

#[gpui::test]
fn the_accounts_repositories_are_read_once_and_a_pick_fills_the_source(cx: &mut TestAppContext) {
    let source = Arc::new(FakeGithub::listing(vec![
        repo("flyleaf/api", false),
        repo("flyleaf/site", true),
    ]));
    let given = source.clone();
    let form = form_given(cx, move |cx| {
        provide(Arc::new(GithubConnected), cx);
        cx.set_global(Sourced(given));
    });

    testing::settle(&cx.executor());

    cx.update(|cx| {
        let Repos::Ready(repos) = &form.read(cx).repos else {
            panic!("the list is not read");
        };

        assert_eq!(repos.len(), 2);

        form.update(cx, |form, cx| {
            form.set_kind(SourceKind::Git, cx);
            form.set_kind(SourceKind::Github, cx);
        });
    });

    testing::settle(&cx.executor());
    assert_eq!(
        source.read_count(),
        1,
        "the kept list serves the same token"
    );

    cx.update(|cx| form.update(cx, |form, cx| form.load_repos(true, cx)));
    testing::settle(&cx.executor());
    assert_eq!(source.read_count(), 2);

    cx.update(|cx| {
        form.update(cx, |form, cx| {
            form.pick_repo(repo("flyleaf/site", true), cx)
        });

        let held = form.read(cx);

        assert_eq!(held.draft.source, "https://github.com/flyleaf/site.git");
        assert_eq!(held.draft.branch, "main");
        assert_eq!(held.draft.name, "site");
        assert!(held.draft.private_repo);
        assert_eq!(
            held.params().repo.as_deref(),
            Some("https://github.com/flyleaf/site.git")
        );
    });
}

#[gpui::test]
fn a_refused_list_carries_githubs_words(cx: &mut TestAppContext) {
    let source = Arc::new(FakeGithub {
        answer: Err("Bad credentials".into()),
        reads: std::sync::Mutex::new(Vec::new()),
    });
    let form = form_given(cx, move |cx| {
        provide(Arc::new(GithubConnected), cx);
        cx.set_global(Sourced(source));
    });

    testing::settle(&cx.executor());

    cx.update(|cx| {
        let Repos::Failed(CallError::Agent(said)) = &form.read(cx).repos else {
            panic!("not refused");
        };

        assert_eq!(said.message, "github refused: Bad credentials.");
    });
}

#[gpui::test]
fn a_new_folder_is_asked_by_name_and_dropped_on_cancel(cx: &mut TestAppContext) {
    let form = form(cx);

    cx.update(|cx| {
        form.update(cx, |form, cx| {
            form.ask_folder(true, cx);
            form.name_folder("new-site".into(), cx);
        });

        assert_eq!(
            form.read(cx)
                .folder_naming
                .as_ref()
                .map(|naming| naming.name.as_str()),
            Some("new-site")
        );

        form.update(cx, |form, cx| form.ask_folder(false, cx));

        assert!(form.read(cx).folder_naming.is_none());
    });
}

#[gpui::test]
fn a_subfolder_groups_the_clone_and_leaves_an_existing_folder_alone(cx: &mut TestAppContext) {
    let form = form(cx);

    cx.update(|cx| {
        form.update(cx, |form, cx| {
            form.set_kind(SourceKind::Git, cx);
            form.set_source("https://github.com/me/site.git".into(), cx);
            form.set_folder("acme/".into(), cx);
            form.show_detection(
                serde_json::from_value(json!({ "processes": [
                    { "id": "web", "dir": ".", "pkgmgr": "bun", "cmd": "bun run dev", "port_hint": 3000 }
                ]}))
                .unwrap_or_else(|error| panic!("{error}")),
                cx,
            );
        });
        assert_eq!(form.read(cx).draft.dir, "acme/site");
        assert_eq!(form.read(cx).params().dir, "acme/site");
        assert!(form.read(cx).ready());
        assert!(form.read(cx).folders().contains(&"flyleaf".to_owned()));

        for refused in ["two words", "flyleaf/api"] {
            form.update(cx, |form, cx| form.set_folder(refused.into(), cx));
            assert!(!form.read(cx).ready(), "{refused}");
        }

        form.update(cx, |form, cx| {
            form.set_kind(SourceKind::Dir, cx);
            form.set_source("clients/site".into(), cx);
        });
        assert_eq!(form.read(cx).draft.dir, "clients/site");
        assert_eq!(form.read(cx).folder_problem(), None);
    });
}

#[gpui::test]
fn a_new_projects_names_carry_the_servers_affixes_until_it_has_its_own(cx: &mut TestAppContext) {
    let form = form(cx);

    cx.update(|cx| {
        form.update(cx, |form, cx| {
            form.set_source("https://github.com/me/shop-dev.git".into(), cx);
            form.edit(Edit::AddProcess, cx);
            form.show_server_names(
                ServerNames {
                    domain: "example.org".into(),
                    naming: Some(contract::naming::Naming::new("", "dev")),
                },
                cx,
            );
        });

        let named = |cx: &App| {
            let held = form.read(cx);

            published_names(&held.draft.processes, true, &held.names())
        };

        assert_eq!(
            named(cx),
            ["shop-dev.example.org", "web-shop-dev.example.org"],
            "the project's own name does not double the suffix"
        );
        assert_eq!(form.read(cx).params().naming, None);

        form.update(cx, |form, cx| {
            form.set_affix(Affix::Suffix, "-qa".into(), cx)
        });
        assert_eq!(
            form.read(cx)
                .params()
                .naming
                .and_then(|naming| naming.suffix),
            Some("qa".to_owned())
        );

        form.update(cx, |form, cx| form.set_affix(Affix::Suffix, "Q".into(), cx));
        assert!(form.read(cx).naming_refused() && !form.read(cx).ready());
    });
}
