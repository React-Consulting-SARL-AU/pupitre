use gpui::TestAppContext;

use super::*;
use crate::demo;
use crate::stores::navigation::View;
use crate::testing::{self, shell_window};

#[test]
fn the_summary_counts_what_runs_and_what_failed() {
    let snapshot = demo::recording("demo-atelier")
        .unwrap_or_else(|| panic!("no recording"))
        .snapshot;

    let said = summary(&snapshot.projects, Locale::En);

    assert!(said.contains("online of"), "{said}");
    assert!(said.contains("projects"), "{said}");
}

#[gpui::test]
fn a_refused_gesture_stops_waiting_and_says_why(cx: &mut TestAppContext) {
    cx.update(|cx| {
        testing::app(Locale::En, cx);
        testing::show_recording("demo-atelier", cx);
    });

    let store = cx.update(DashboardStore::get);

    store.update(cx, |store, cx| store.act(Action::Up, "flyleaf-api", cx));

    assert!(store.read_with(cx, |store, _| store.is_pending("flyleaf-api")));

    testing::settle(&cx.executor());

    store.read_with(cx, |store, _| {
        assert!(!store.busy());
        assert!(store.problem().is_some());
    });
}

#[gpui::test]
fn the_dashboard_draws_in_the_shell(cx: &mut TestAppContext) {
    let cx = shell_window(Locale::Fr, cx);

    cx.update(|_, cx| {
        Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::Dashboard, cx));
    });
    testing::settle(&cx.executor());

    assert_eq!(
        cx.update(|_, cx| Navigation::get(cx).read(cx).view()),
        View::Dashboard
    );
}
