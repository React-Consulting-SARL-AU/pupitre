//! `cargo test -p pupitre-desktop project_shots -- --ignored` draws the project pages to `target/screenshots`.

use std::sync::Arc;

use contract::ProjectBranchesResult;
use gpui::{Entity, HeadlessAppContext};
use serde_json::json;

use gpui::AppContext;

use crate::demo;
use crate::i18n::Locale;
use crate::screenshots::{both_themes, capture, open, shell_on};
use crate::stores::load::Load;
use crate::stores::navigation::{Navigation, ProjectTab, SettingsSection, View};
use crate::stores::snapshot::Snapshot;
use crate::testing;
use crate::views::install::managed::{Connected, HeldConnection, Tunnels, provide};
use crate::views::project::config::Part;
use crate::views::project::harsh::{harsh, harsh_git};
use crate::views::project::patch::ReadDiff;
use crate::views::project::store::GitReading;
use crate::views::project::{ProjectPage, page};
use crate::views::project_add::ProjectAdd;
use crate::views::project_add::github::Sourced;
use crate::views::project_add::github::fake::{FakeGithub, repo};
use crate::views::project_add::store::SourceKind;
use crate::views::shell::Shell;

fn headless() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    )
}

fn read<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
    serde_json::from_value(value).unwrap_or_else(|error| panic!("{error}"))
}

/// The page with what the demo agent would have answered, so no reading shows a refusal.
fn shown(cx: &mut HeadlessAppContext, project: &str) -> Entity<ProjectPage> {
    let git = demo::recording("demo-atelier")
        .and_then(|recording| recording.git.get(project).cloned())
        .unwrap_or_else(|| panic!("no git for {project}"));

    let page = cx.update(|cx| {
        Navigation::get(cx).update(cx, |navigation, cx| navigation.select(project, cx));

        page(cx).unwrap_or_else(|| panic!("no page for {project}"))
    });

    // The reads the page starts are refused first, with no server: the answers go over them.
    cx.run_until_parked();

    cx.update(|cx| {
        page.update(cx, |page, cx| {
            page.branches = Load::Ready(ProjectBranchesResult {
                current: git.current.clone(),
                dirty: git.dirty,
                local: vec![git.current.clone(), "feat/exports".into()],
                remote: vec!["release/2.4".into()],
                repo: git.repo,
                root: git.root.clone(),
            });
            page.env = Load::Ready(read(json!({
                "path": format!("/home/dev/projects/{project}/.env.local"),
                "keys": ["DATABASE_URL", "REDIS_URL", "SESSION_SECRET", "STRIPE_KEY", "SENTRY_DSN"],
                "template": true,
                "written": false,
            })));
            page.show_git(git, cx);
        });

        page
    })
}

fn tree_and_diff(cx: &mut HeadlessAppContext, page: &Entity<ProjectPage>) {
    cx.update(|cx| page.update(cx, |page, cx| page.set_tab(ProjectTab::Diff, cx)));
    cx.run_until_parked();

    cx.update(|cx| {
        page.update(cx, |page, cx| {
            page.tree = Load::Ready(read(json!({
                "repo": true, "root": "/home/dev/projects/flyleaf/api", "branch": "main", "upstream": "origin/main",
                "ahead": 0, "behind": 0,
                "files": [
                    { "path": "src/routes/invoices.ts", "code": "M ", "stage": "staged", "added": 7, "removed": 2, "binary": false },
                    { "path": "src/db/schema.prisma", "code": " M", "stage": "unstaged", "added": 3, "removed": 1, "binary": false },
                    { "path": "docs/pagination.md", "code": "??", "stage": "untracked", "added": 18, "removed": 0, "binary": false }
                ]
            })));
            page.diff = Some((
                "src/routes/invoices.ts".into(),
                Load::Ready(ReadDiff::new(read(json!({
                    "path": "src/routes/invoices.ts",
                    "binary": false,
                    "problem": "",
                    "patch": "diff --git a/src/routes/invoices.ts b/src/routes/invoices.ts\n--- a/src/routes/invoices.ts\n+++ b/src/routes/invoices.ts\n@@ -12,9 +12,12 @@ export const invoices\n   .get(\"/\", async ({ query }) => {\n-    const page = Number(query.page ?? 1);\n+    const page = Math.max(1, Number(query.page ?? 1));\n+    const size = Math.min(100, Number(query.size ?? 25));\n \n-    return db.invoice.findMany({ skip: (page - 1) * 25, take: 25 });\n+    return db.invoice.findMany({\n+      skip: (page - 1) * size,\n+      take: size,\n+    });\n   })\n"
                })))),
            ));
            cx.notify();
        });
    });
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn project_shots_overview_and_tabs() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::Dashboard);

    shown(&mut cx, "intranet");
    both_themes(&mut cx, window, "project-overview-intranet");

    let page = shown(&mut cx, "flyleaf-api");

    both_themes(&mut cx, window, "project-overview-flyleaf-api");

    tree_and_diff(&mut cx, &page);
    both_themes(&mut cx, window, "project-diff");

    cx.update(|cx| page.update(cx, |page, cx| page.set_tab(ProjectTab::Agents, cx)));
    both_themes(&mut cx, window, "project-agents");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn project_shots_reading() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::Dashboard);
    let page = shown(&mut cx, "intranet");

    cx.update(|cx| {
        page.update(cx, |page, cx| {
            page.git = GitReading::Reading;
            page.branches = Load::Loading;
            page.env = Load::Loading;
            cx.notify();
        });
    });
    both_themes(&mut cx, window, "project-overview-reading");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn project_shots_configuration() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::Fr, View::Dashboard);
    let page = shown(&mut cx, "intranet");

    for (part, name) in [
        (Part::General, "project-config-general"),
        (Part::Processes, "project-config-processes"),
        (Part::Access, "project-config-access"),
    ] {
        cx.update(|cx| {
            page.update(cx, |page, cx| {
                page.open_tab(ProjectTab::Configuration, part, cx)
            })
        });
        both_themes(&mut cx, window, name);
    }

    cx.update(|cx| {
        page.update(cx, |page, cx| {
            page.open_tab(ProjectTab::Configuration, Part::General, cx);

            let config = page
                .config(cx)
                .unwrap_or_else(|| panic!("no configuration"));

            config.update(cx, |config, cx| {
                config.moves = true;
                config.repos = true;
                config.set_folder("acme".into(), cx);
            });
        })
    });
    both_themes(&mut cx, window, "project-config-moved");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn project_shots_add() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::ProjectAdd);

    let form = cx.update(|cx| ProjectAdd::get(cx).unwrap_or_else(|| panic!("no form")));

    cx.update(|cx| {
        form.update(cx, |form, cx| {
            form.show_known(Vec::new(), true, cx);
            form.set_source("https://github.com/flyleaf/site.git".into(), cx);
        });
    });
    both_themes(&mut cx, window, "project-add-source");

    cx.update(|cx| {
        form.update(cx, |form, cx| {
            form.show_detection(
                read(json!({ "processes": [
                    { "id": "web", "dir": ".", "pkgmgr": "bun", "cmd": "bun run dev --port 3000", "port_hint": 3000 },
                    { "id": "worker", "dir": "worker", "pkgmgr": "bun", "cmd": "bun run worker" }
                ]})),
                cx,
            );
        });
    });
    both_themes(&mut cx, window, "project-add-config");

    cx.update(|cx| {
        let projects = Snapshot::get(cx)
            .read(cx)
            .projects(Some("demo-atelier"))
            .to_vec();

        form.update(cx, |form, cx| {
            form.show_known(projects, true, cx);
            form.set_folder("two words".into(), cx);
        });
    });
    both_themes(&mut cx, window, "project-add-subfolder");
}

/// A GitHub account connected on this computer, its token never read by the screen.
struct GithubConnected;

impl Connected for GithubConnected {
    fn held(&self, kind: &str) -> Option<HeldConnection> {
        (kind == "github").then(|| HeldConnection {
            token: "ghp_screenshot_only".into(),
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

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn project_shots_add_sources() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::ProjectAdd);
    let form = cx.update(|cx| {
        provide(Arc::new(GithubConnected), cx);
        cx.set_global(Sourced(Arc::new(FakeGithub::listing(vec![
            repo("flyleaf/api", false),
            repo("flyleaf/site", true),
            repo("flyleaf/billing-worker", true),
            repo("me/notes", false),
        ]))));

        ProjectAdd::get(cx).unwrap_or_else(|| panic!("no form"))
    });

    cx.update(|cx| {
        form.update(cx, |form, cx| {
            form.show_known(Vec::new(), true, cx);
            form.load_repos(true, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|cx| form.update(cx, |form, cx| form.open_repos(true, cx)));
    both_themes(&mut cx, window, "project-add-github");

    cx.update(|cx| {
        form.update(cx, |form, cx| {
            form.pick_repo(repo("flyleaf/site", true), cx)
        });
    });
    both_themes(&mut cx, window, "project-add-github-picked");

    cx.update(|cx| {
        form.update(cx, |form, cx| {
            form.set_kind(SourceKind::Dir, cx);
            form.ask_folder(true, cx);
            form.name_folder("new-site".into(), cx);
        });
    });
    cx.run_until_parked();
    both_themes(&mut cx, window, "project-add-new-folder");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn project_shots_narrow() {
    let mut cx = headless();

    cx.update(|cx| {
        testing::app(Locale::Fr, cx);
        testing::show_recording("demo-atelier", cx);
    });

    let window = open(&mut cx, 940., 840., |_, cx| cx.new(Shell::new));
    let page = shown(&mut cx, "flyleaf-api");

    both_themes(&mut cx, window, "project-overview-940");

    cx.update(|cx| {
        page.update(cx, |page, cx| {
            page.open_tab(ProjectTab::Configuration, Part::Processes, cx)
        })
    });
    both_themes(&mut cx, window, "project-config-940");
}

/// The shell's default sidebar width: the window is sized for the page width wanted beside it.
const SIDEBAR: f32 = 256.;

/// The crowded project, French, from the page 940 px leaves beside the widest sidebar (620 px) upwards; the
/// headless window cannot drag the sidebar, so the window is narrowed by the same amount instead.
#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn project_shots_harsh() {
    for main in [620., 730., 850., 1000.] {
        let mut cx = headless();

        cx.update(|cx| {
            testing::app(Locale::Fr, cx);
            testing::show_recording("demo-atelier", cx);
        });

        let window = open(&mut cx, main + SIDEBAR, 840., |_, cx| cx.new(Shell::new));
        let page = cx.update(harsh);

        cx.run_until_parked();
        cx.update(|cx| harsh_git(&page, cx));
        capture(&mut cx, window, &format!("project-harsh-{main}"));

        cx.update(|cx| page.update(cx, |page, cx| page.set_tab(ProjectTab::Agents, cx)));
        capture(&mut cx, window, &format!("project-harsh-{main}-agents"));
    }
}

/// Every other screen on the crowded fleet, its page as narrow as 940 px leaves it beside the widest sidebar.
#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn project_shots_harsh_screens() {
    let mut cx = headless();

    cx.update(|cx| {
        testing::app(Locale::Fr, cx);
        testing::show_recording("demo-atelier", cx);
    });

    let window = open(&mut cx, 620. + SIDEBAR, 840., |_, cx| cx.new(Shell::new));
    let page = cx.update(harsh);

    cx.run_until_parked();
    cx.update(|cx| harsh_git(&page, cx));

    for view in View::ALL {
        if view == View::Project {
            continue;
        }

        cx.update(|cx| Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(view, cx)));
        capture(&mut cx, window, &format!("harsh-620-{}", view.slug()));
    }

    for section in [
        SettingsSection::Servers,
        SettingsSection::Connections,
        SettingsSection::Agents,
        SettingsSection::Ssh,
        SettingsSection::About,
    ] {
        cx.update(|cx| {
            Navigation::get(cx).update(cx, |navigation, cx| {
                navigation.go_to(View::Settings, cx);
                navigation.set_settings_section(section, cx);
            })
        });
        capture(&mut cx, window, &format!("harsh-620-settings-{section:?}"));
    }
}
