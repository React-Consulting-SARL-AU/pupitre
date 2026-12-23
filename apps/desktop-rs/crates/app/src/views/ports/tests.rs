use contract::ports::reserved_ports;
use gpui::{Modifiers, TestAppContext};

use super::{ROW, matches, numbers};
use crate::i18n::Locale;
use crate::stores::navigation::{Navigation, View};
use crate::stores::snapshot::Snapshot;
use crate::testing::{draw, shell_window};

#[gpui::test]
fn a_number_finds_its_span_and_words_find_who_holds_it(cx: &mut TestAppContext) {
    let cx = shell_window(Locale::En, cx);

    cx.update(|_, cx| {
        let snapshot = Snapshot::get(cx).read(cx);
        let snapshot = snapshot
            .of(Some("demo-atelier"))
            .unwrap_or_else(|| panic!("no snapshot"));
        let reserved = reserved_ports(&snapshot.projects, &snapshot.services);
        let found = |wanted: &str| {
            reserved
                .ports
                .iter()
                .filter(|one| matches(one, wanted))
                .map(|one| numbers(one.port, one.last()))
                .collect::<Vec<_>>()
        };

        assert_eq!(found("3004"), ["3001–3006"]);
        assert_eq!(found("intranet"), ["3001–3006", "8081"]);
        assert_eq!(found("postgres"), ["5432"]);
        assert_eq!(found("").len(), reserved.ports.len());
        assert!(found("nothing").is_empty());
    });
}

#[gpui::test]
fn a_port_leads_to_the_page_of_what_holds_it(cx: &mut TestAppContext) {
    let cx = shell_window(Locale::En, cx);
    let press = |row: usize, cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::Ports, cx));
        });
        draw(cx);

        let selector: &'static str = Box::leak(format!("{ROW}-{row}").into_boxed_str());
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("no row {row}"));

        cx.simulate_click(
            bounds.origin + gpui::point(bounds.size.height, bounds.size.height / 2.),
            Modifiers::none(),
        );
        draw(cx);
        cx.update(|_, cx| Navigation::get(cx).read(cx).here().clone())
    };

    let project = press(0, cx);
    let service = press(4, cx);

    assert_eq!(
        (project.view, project.selection.as_deref()),
        (View::Project, Some("flyleaf-api"))
    );
    assert_eq!(
        (service.view, service.service.as_deref()),
        (View::Services, Some("db.postgres"))
    );
}
