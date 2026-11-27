use gpui::TestAppContext;
use serde_json::{Value, json};

use super::flow::OnboardingFlow;
use super::machine::Step;
use super::store::{Inspection, Onboarding};
use crate::i18n::Locale;
use crate::memory::{recall, remember};
use crate::testing;
use crate::views::servers::ServersArea;

fn started(cx: &mut TestAppContext) -> (gpui::Entity<Onboarding>, String) {
    cx.update(|cx| testing::app(Locale::En, cx));

    let onboarding = cx.update(Onboarding::get);
    let server = cx.update(|cx| {
        ServersArea::get(cx)
            .read(cx)
            .servers()
            .first()
            .map(|server| server.id.clone())
            .unwrap_or_default()
    });

    (onboarding, server)
}

#[gpui::test]
fn opening_starts_on_the_choice_of_a_server(cx: &mut TestAppContext) {
    let (onboarding, _) = started(cx);

    onboarding.update(cx, |onboarding, cx| onboarding.open(cx));

    onboarding.read_with(cx, |onboarding, _| {
        assert_eq!(onboarding.machine.step, Some(Step::Server));
        assert!(!onboarding.can_go_back());
    });
}

#[gpui::test]
fn beginning_inspects_the_machine_and_keeps_the_place_on_the_shelf(cx: &mut TestAppContext) {
    let (onboarding, server) = started(cx);

    onboarding.update(cx, |onboarding, cx| onboarding.begin(&server, cx));

    onboarding.read_with(cx, |onboarding, _| {
        assert_eq!(onboarding.machine.step, Some(Step::Inspection));
        assert!(matches!(onboarding.inspection, Inspection::Running { .. }));
    });

    let shelf = cx
        .update(|cx| recall(cx, "onboarding"))
        .unwrap_or(Value::Null);

    assert_eq!(shelf["step"], json!("inspection"));
    assert_eq!(shelf["serverId"], json!(server));
}

#[gpui::test]
fn a_machine_that_cannot_be_reached_says_so_where_it_was_asked(cx: &mut TestAppContext) {
    let (onboarding, server) = started(cx);

    onboarding.update(cx, |onboarding, cx| onboarding.begin(&server, cx));
    cx.run_until_parked();

    onboarding.read_with(cx, |onboarding, _| {
        assert!(matches!(onboarding.inspection, Inspection::Failed { .. }));
        assert_eq!(onboarding.machine.step, Some(Step::Inspection));
    });
}

#[gpui::test]
fn a_server_removed_from_the_list_sends_the_onboarding_back_to_the_choice(cx: &mut TestAppContext) {
    let (onboarding, server) = started(cx);

    onboarding.update(cx, |onboarding, cx| onboarding.begin(&server, cx));

    let area = cx.update(ServersArea::get);

    area.update(cx, |area, cx| area.remove(&server, cx));

    onboarding.read_with(cx, |onboarding, _| {
        assert_eq!(onboarding.machine.step, Some(Step::Server));
        assert_eq!(onboarding.machine.server_id, None);
    });
}

#[gpui::test]
fn closing_a_finished_onboarding_clears_the_shelf(cx: &mut TestAppContext) {
    let (onboarding, server) = started(cx);

    onboarding.update(cx, |onboarding, cx| {
        onboarding.begin(&server, cx);
        onboarding.machine.step = Some(Step::Done);
        onboarding.close(cx);
    });

    assert_eq!(
        cx.update(|cx| recall(cx, "onboarding"))
            .unwrap_or(Value::Null),
        Value::Null
    );
}

#[gpui::test]
fn a_resumption_rereads_the_machine_before_any_screen_acts(cx: &mut TestAppContext) {
    let (onboarding, server) = started(cx);

    cx.update(|cx| {
        remember(
            cx,
            [(
                "onboarding",
                json!({ "serverId": server, "step": "config", "installed": false }),
            )],
        );
    });

    assert!(cx.update(|cx| Onboarding::unfinished(&server, cx)));

    onboarding.update(cx, |onboarding, cx| onboarding.resume(cx));

    onboarding.read_with(cx, |onboarding, _| {
        assert_eq!(onboarding.machine.step, Some(Step::Config));
        assert!(onboarding.recovering);
    });

    cx.run_until_parked();

    // No report came back: the machine is read again from the inspection.
    onboarding.read_with(cx, |onboarding, _| {
        assert!(!onboarding.recovering);
        assert_eq!(onboarding.machine.step, Some(Step::Inspection));
    });
}

#[gpui::test]
fn a_resumption_of_an_unknown_server_forgets_the_shelf(cx: &mut TestAppContext) {
    let (onboarding, _) = started(cx);

    cx.update(|cx| {
        remember(
            cx,
            [(
                "onboarding",
                json!({ "serverId": "gone", "step": "config" }),
            )],
        );
    });

    onboarding.update(cx, |onboarding, cx| onboarding.resume(cx));

    onboarding.read_with(cx, |onboarding, _| {
        assert_eq!(onboarding.machine.step, None)
    });
    assert_eq!(
        cx.update(|cx| recall(cx, "onboarding"))
            .unwrap_or(Value::Null),
        Value::Null
    );
}

#[gpui::test]
fn the_flow_draws_every_step_it_owns(cx: &mut TestAppContext) {
    let (onboarding, server) = started(cx);
    let (flow, cx) = cx.add_window_view(|_, cx| OnboardingFlow::new(cx));

    for step in [
        Step::Server,
        Step::Inspection,
        Step::Harden,
        Step::Done,
        Step::Catalog,
    ] {
        onboarding.update(cx, |onboarding, cx| {
            onboarding.begin(&server, cx);
            onboarding.machine.step = Some(step);
            cx.notify();
        });
        cx.run_until_parked();
        flow.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }
}
