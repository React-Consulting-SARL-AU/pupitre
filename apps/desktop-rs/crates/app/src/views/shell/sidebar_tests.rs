use gpui::{Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px};
use serde_json::json;
use terminal::run::TabKind;
use ui::{REORDER_CHIP, REORDER_LINE};

use super::sidebar_pages::{MORE, MORE_SLOT};
use crate::demo;
use crate::i18n::Locale;
use crate::memory::recall;
use crate::stores::navigation::{Navigation, View};
use crate::stores::snapshot::Snapshot;
use crate::testing::{
    draw, hold_over, let_go, pick_in_menu, press, row_bounds, settle, shell_window,
};
use crate::views::terminals::{RenamedIn, Row, Terminals};

const TOP: f32 = 0.2;
const FOOT: f32 = 0.8;

fn on(selector: &str, down: f32, cx: &mut VisualTestContext) -> Point<Pixels> {
    let bounds = row_bounds(selector, cx);

    point(bounds.center().x, bounds.top() + bounds.size.height * down)
}

fn drag(selector: &str, onto: &str, down: f32, cx: &mut VisualTestContext) {
    draw(cx);

    let to = on(onto, down, cx);

    hold_over(selector, to, cx);
    let_go(to, cx);
}

fn remembered(key: &str, cx: &mut VisualTestContext) -> Option<serde_json::Value> {
    cx.update(|_, cx| recall(cx, key))
}

fn view(cx: &mut VisualTestContext) -> View {
    cx.update(|_, cx| Navigation::get(cx).read(cx).view())
}

#[gpui::test]
fn a_page_is_dragged_among_the_others_and_a_click_still_opens_it(cx: &mut TestAppContext) {
    let window = shell_window(Locale::En, cx);

    drag("page-files", "page-dashboard", TOP, window);

    assert_eq!(
        remembered("sidebarPages", window),
        Some(json!({
            "shown": ["files", "dashboard", "services"],
            "more": ["activity", "backups", "access", "ports"]
        }))
    );
    assert_eq!(view(window), View::Dashboard);
    assert!(row_bounds("page-files", window).top() < row_bounds("page-dashboard", window).top());

    let files = row_bounds("page-files", window).center();

    window.simulate_click(files, Modifiers::none());
    assert_eq!(view(window), View::Files);
}

#[gpui::test]
fn a_page_goes_into_more_and_the_page_on_screen_stays_in_sight(cx: &mut TestAppContext) {
    let window = shell_window(Locale::En, cx);

    drag("page-services", MORE, FOOT, window);
    assert!(window.debug_bounds("page-services").is_none());
    assert_eq!(
        remembered("sidebarPages", window),
        Some(json!({
            "shown": ["dashboard", "files"],
            "more": ["activity", "backups", "access", "ports", "services"]
        }))
    );

    drag("page-dashboard", MORE, FOOT, window);
    assert!(window.debug_bounds("page-dashboard").is_some());

    drag("page-access", MORE, TOP, window);
    drag("page-backups", "page-files", TOP, window);
    assert_eq!(
        remembered("sidebarPages", window),
        Some(json!({
            "shown": ["backups", "files", "access"],
            "more": ["activity", "ports", "services", "dashboard"]
        }))
    );
}

#[gpui::test]
fn more_once_emptied_shows_only_as_a_place_to_drop(cx: &mut TestAppContext) {
    let window = shell_window(Locale::En, cx);

    window.update(|_, cx| {
        Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::Activity, cx));
    });

    for page in ["page-activity", "page-backups", "page-access", "page-ports"] {
        pick_in_menu(page, 2, window);
        window.update(|_, cx| {
            Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::Ports, cx));
        });
    }

    draw(window);
    assert!(window.debug_bounds(MORE).is_none());
    assert!(window.debug_bounds(MORE_SLOT).is_none());

    let rows = ["page-access", "sidebar-folder-flyleaf"];
    let before = rows.map(|row| row_bounds(row, window));
    let aside = on("page-dashboard", FOOT, window);

    hold_over("page-files", aside, window);

    let slot = row_bounds(MORE_SLOT, window).center();

    assert_eq!(rows.map(|row| row_bounds(row, window)), before);

    window.simulate_mouse_move(slot, MouseButton::Left, Modifiers::none());
    draw(window);
    let_go(slot, window);

    assert!(window.debug_bounds(MORE).is_some());
    assert!(window.debug_bounds(MORE_SLOT).is_none());
    assert_eq!(
        remembered("sidebarPages", window).map(|pages| pages["more"].clone()),
        Some(json!(["files"]))
    );

    pick_in_menu(MORE, 0, window);
    assert_eq!(remembered("sidebarPages", window), None);
}

/// Six projects: two loose, two in `acme`, one in `beta`, one in `zeta`.
fn sorted(window: &mut VisualTestContext) {
    let mut snapshot = demo::recording("demo-atelier")
        .unwrap_or_else(|| panic!("no recording"))
        .snapshot;
    let model = snapshot.projects[0].clone();

    snapshot.projects = [
        ("one", "one"),
        ("two", "two"),
        ("api", "acme/api"),
        ("web", "acme/web"),
        ("app", "beta/app"),
        ("site", "zeta/site"),
    ]
    .map(|(name, dir)| contract::Project {
        name: name.to_owned(),
        dir: dir.to_owned(),
        ..model.clone()
    })
    .to_vec();

    window.update(|_, cx| {
        Snapshot::get(cx).update(cx, |held, cx| held.show("demo-atelier", snapshot, cx));
    });
}

#[gpui::test]
fn folders_and_projects_are_dragged_within_their_own_list(cx: &mut TestAppContext) {
    let window = shell_window(Locale::En, cx);

    sorted(window);
    drag("project-row-two", "project-row-one", TOP, window);
    drag("project-row-api", "project-row-web", FOOT, window);
    drag("sidebar-folder-zeta", "sidebar-folder-acme", TOP, window);

    assert_eq!(
        remembered("sidebarProjectOrder", window),
        Some(json!({ "demo-atelier": {
            "folders": ["zeta", "acme", "beta"],
            "projects": { "": ["two", "one"], "acme": ["web", "api"] }
        } }))
    );
    assert!(
        row_bounds("sidebar-folder-zeta", window).top()
            < row_bounds("sidebar-folder-acme", window).top()
    );
    assert!(
        remembered("sidebarFoldedFolders", window).is_none(),
        "a drag never folds"
    );

    pick_in_menu("sidebar-folder-zeta", 1, window);
    pick_in_menu("project-row-web", 1, window);
    assert_eq!(
        remembered("sidebarProjectOrder", window),
        Some(json!({ "demo-atelier": {
            "folders": ["acme", "zeta", "beta"],
            "projects": { "": ["two", "one"], "acme": ["api", "web"] }
        } }))
    );
}

#[gpui::test]
fn a_project_held_over_another_folder_is_refused_there(cx: &mut TestAppContext) {
    let window = shell_window(Locale::En, cx);

    sorted(window);
    draw(window);

    for onto in ["project-row-app", "sidebar-folder-beta", "project-row-one"] {
        let to = on(onto, FOOT, window);

        hold_over("project-row-api", to, window);

        assert!(window.debug_bounds(REORDER_LINE).is_none(), "{onto}");
        assert!(
            row_bounds(REORDER_CHIP, window).size.height > px(44.),
            "the chip says why over {onto}"
        );

        let_go(to, window);
        assert_eq!(remembered("sidebarProjectOrder", window), None, "{onto}");
    }
}

#[gpui::test]
fn terminals_are_dragged_and_renamed_in_the_sidebar(cx: &mut TestAppContext) {
    cx.executor().allow_parking();

    let window = shell_window(Locale::En, cx);
    let store = window.update(|_, cx| Terminals::get(cx));
    let ids: Vec<String> = window.update(|_, cx| {
        store.update(cx, |store, cx| {
            (0..3)
                .map(|_| store.open(None, TabKind::Shell, None, cx))
                .collect()
        })
    });
    let row = |id: &str| format!("sidebar-terminal-row-{id}");
    let titles = |window: &mut VisualTestContext| {
        window.update(|_, cx| {
            store
                .read(cx)
                .group(None, Row::Shell)
                .iter()
                .map(|terminal| terminal.title.clone())
                .collect::<Vec<_>>()
        })
    };

    drag(&row(&ids[2]), &row(&ids[0]), TOP, window);
    assert_eq!(titles(window), ["Terminal 3", "Terminal", "Terminal 2"]);

    pick_in_menu(&row(&ids[0]), 2, window);
    assert!(window.update(|_, cx| {
        let store = store.read(cx);

        store.renaming(&ids[0], RenamedIn::Sidebar).is_some()
            && store.renaming(&ids[0], RenamedIn::Tabs).is_none()
    }));

    window.simulate_input("logs");
    press("enter", window);
    settle(&window.executor());
    assert_eq!(titles(window), ["Terminal 3", "logs", "Terminal 2"]);

    pick_in_menu(&row(&ids[0]), 2, window);
    window.simulate_input("given up");
    press("escape", window);
    assert_eq!(titles(window), ["Terminal 3", "logs", "Terminal 2"]);

    let name = row_bounds(&row(&ids[2]), window).center();

    for click_count in [1, 2] {
        window.simulate_event(gpui::MouseDownEvent {
            position: name,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count,
            first_mouse: false,
        });
        window.simulate_event(gpui::MouseUpEvent {
            position: name,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count,
        });
        draw(window);
    }

    window.simulate_input("server");
    press("enter", window);
    assert_eq!(titles(window), ["server", "logs", "Terminal 2"]);
}
