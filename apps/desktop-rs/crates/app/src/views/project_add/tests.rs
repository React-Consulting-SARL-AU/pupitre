use gpui::{Entity, TestAppContext};
use serde_json::json;

use crate::i18n::Locale;
use crate::stores::navigation::{Navigation, View};
use crate::stores::snapshot::Snapshot;
use crate::testing;
use crate::views::project::process_card::ProcessForm;
use crate::views::project::processes::Edit;
use crate::views::project_add::ProjectAdd;
use crate::views::project_add::store::{
    Detection, SourceKind, Step, folder_from_source, name_from_source, name_refused,
};

fn form(cx: &mut TestAppContext) -> Entity<ProjectAdd> {
    cx.update(|cx| {
        testing::app(Locale::En, cx);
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
