//! `cargo test -p pupitre-desktop naming_shots -- --ignored` draws the affixes of a name to `target/screenshots`.

use contract::naming::Naming;
use gpui::{AppContext, Entity, HeadlessAppContext};
use serde_json::json;

use crate::i18n::Locale;
use crate::screenshots::{both_themes, headless, open, shell_on};
use crate::stores::navigation::{Navigation, ProjectTab, View};
use crate::testing;
use crate::views::catalog::DEMO_CATALOG;
use crate::views::catalog::manifest::CatalogView;
use crate::views::config::draft::ModuleDraft;
use crate::views::config::module_config::ModuleConfig;
use crate::views::project::config::{Part, ProjectConfig};
use crate::views::project::page;
use crate::views::project::web_names::{Affix, ServerNames};
use crate::views::project_add::ProjectAdd;
use crate::views::project_add::store::SourceKind;
use crate::views::shell::Shell;

fn server(suffix: &str) -> ServerNames {
    ServerNames {
        domain: "atelier.example".into(),
        naming: Some(Naming::new("", suffix)),
    }
}

fn configuration(cx: &mut HeadlessAppContext) -> Entity<ProjectConfig> {
    let config = cx.update(|cx| {
        Navigation::get(cx).update(cx, |navigation, cx| navigation.select("intranet", cx));

        let page = page(cx).unwrap_or_else(|| panic!("no page"));

        page.update(cx, |page, cx| {
            page.open_tab(ProjectTab::Configuration, Part::Processes, cx);
            page.config(cx)
                .unwrap_or_else(|| panic!("no configuration"))
        })
    });

    // The server's own answer is refused first, with no server: this one goes over it.
    cx.run_until_parked();
    config
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn naming_shots_configuration() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::Dashboard);
    let config = configuration(&mut cx);

    cx.update(|cx| {
        config.update(cx, |config, cx| {
            config.server_names = Some(server("dev"));
            cx.notify();
        });
    });
    both_themes(&mut cx, window, "naming-config");

    cx.update(|cx| {
        config.update(cx, |config, cx| {
            config.set_affix(Affix::Suffix, "qa".into(), cx)
        })
    });
    both_themes(&mut cx, window, "naming-config-renames");

    cx.update(|cx| {
        config.update(cx, |config, cx| {
            config.set_affix(Affix::Suffix, "Q A".into(), cx)
        })
    });
    both_themes(&mut cx, window, "naming-config-refused");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn naming_shots_add() {
    let mut cx = headless();

    cx.update(|cx| {
        testing::app(Locale::Fr, cx);
        testing::show_recording("demo-atelier", cx);
        Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::ProjectAdd, cx));
    });

    let window = open(&mut cx, 940., 2250., |_, cx| cx.new(Shell::new));

    cx.run_until_parked();
    cx.update(|cx| {
        let form = ProjectAdd::get(cx).unwrap_or_else(|| panic!("no form"));

        form.update(cx, |form, cx| {
            form.show_known(Vec::new(), true, cx);
            form.show_server_names(server("dev"), cx);
            form.set_kind(SourceKind::Git, cx);
            form.set_source("https://github.com/me/shop.git".into(), cx);
            form.show_detection(
                serde_json::from_value(json!({ "processes": [
                    { "id": "web", "dir": ".", "pkgmgr": "bun", "cmd": "bun run dev --port 3000", "port_hint": 3000 }
                ]}))
                .unwrap_or_else(|error| panic!("{error}")),
                cx,
            );
        });
    });
    both_themes(&mut cx, window, "naming-add");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn naming_shots_server() {
    let mut cx = headless();

    cx.update(|cx| {
        testing::app(Locale::Fr, cx);
        testing::show_recording("demo-atelier", cx);
    });

    let draft = cx.update(|cx| ModuleDraft::open("demo-atelier", "exposure.caddy", true, cx));

    cx.run_until_parked();
    cx.update(|cx| {
        let view = CatalogView::read(serde_json::from_str(DEMO_CATALOG).unwrap_or_default())
            .unwrap_or_else(|error| panic!("{error}"));
        let values = json!({ "domain": "atelier.example", "name_suffix": "dev" });

        draft.update(cx, |draft, cx| {
            draft.adopt_recorded(view, values.as_object().cloned().unwrap_or_default(), cx)
        });
    });

    let window = open(&mut cx, 900., 520., |_, cx| {
        cx.new(|cx| ModuleConfig::new(draft, None, cx))
    });

    both_themes(&mut cx, window, "naming-server");
}
