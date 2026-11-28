use std::rc::Rc;
use std::time::Duration;

use gpui::TestAppContext;
use serde_json::{Value, json};

use super::delivery::{Delivery, SendPhase, provide};
use super::demo::DemoMachines;
use super::flow::OnboardingFlow;
use super::machine::{Event, Step};
use super::store::{Inspection, Onboarding};
use crate::i18n::Locale;
use crate::memory::{recall, remember};
use crate::testing::{self, settle};
use crate::views::servers::ServersArea;

const PACE: Duration = Duration::from_millis(100);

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

/// At the agent step of a server, with a demo delivery that takes `PACE` per phase.
fn at_agent_step(cx: &mut TestAppContext) -> (gpui::Entity<Onboarding>, String) {
    let (onboarding, server) = started(cx);

    cx.update(|cx| provide(Rc::new(DemoMachines::paced(PACE)), cx));
    onboarding.update(cx, |onboarding, cx| {
        onboarding.begin(&server, cx);
        onboarding.send(Event::NeedsAgent, cx);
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
    settle(&cx.executor());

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

    settle(&cx.executor());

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
fn the_agent_is_sent_phase_by_phase_then_the_catalogue_opens(cx: &mut TestAppContext) {
    let (onboarding, _) = at_agent_step(cx);

    settle(&cx.executor());
    onboarding.read_with(cx, |onboarding, _| {
        assert_eq!(onboarding.machine.step, Some(Step::Agent));
        assert_eq!(onboarding.delivery, Delivery::Sending(SendPhase::Reading));
    });

    cx.executor().advance_clock(PACE);
    settle(&cx.executor());
    onboarding.read_with(cx, |onboarding, _| {
        assert_eq!(onboarding.delivery, Delivery::Sending(SendPhase::Enrolling));
    });

    cx.executor().advance_clock(PACE * 3);
    settle(&cx.executor());
    onboarding.read_with(cx, |onboarding, _| {
        let Delivery::Sent(delivered) = &onboarding.delivery else {
            panic!("the agent was not sent: {:?}", onboarding.delivery);
        };

        assert!(delivered.enrollment.is_some());
    });

    onboarding.update(cx, |onboarding, cx| onboarding.send(Event::AgentSent, cx));
    onboarding.read_with(cx, |onboarding, _| {
        assert_eq!(onboarding.machine.step, Some(Step::Catalog));
    });
}

#[gpui::test]
fn a_second_press_while_the_agent_travels_sends_nothing_more(cx: &mut TestAppContext) {
    let (onboarding, _) = at_agent_step(cx);

    cx.executor().advance_clock(PACE);
    settle(&cx.executor());
    onboarding.update(cx, |onboarding, cx| onboarding.send_agent(cx));
    onboarding.read_with(cx, |onboarding, _| {
        assert_eq!(onboarding.delivery, Delivery::Sending(SendPhase::Enrolling));
    });
}

#[gpui::test]
fn starting_over_forgets_the_last_delivery(cx: &mut TestAppContext) {
    let (onboarding, server) = at_agent_step(cx);

    cx.executor().advance_clock(PACE * 4);
    settle(&cx.executor());
    onboarding.update(cx, |onboarding, cx| onboarding.begin(&server, cx));

    onboarding.read_with(cx, |onboarding, _| {
        assert_eq!(onboarding.delivery, Delivery::Idle);
    });
}

#[gpui::test]
fn an_added_demo_machine_is_bare_until_its_agent_was_sent(cx: &mut TestAppContext) {
    let machines = DemoMachines::paced(Duration::ZERO);

    assert!(machines.bare("demo-atelier").is_none());
    assert!(
        machines
            .bare("srv-new")
            .is_some_and(|probe| probe.agent_version.is_none())
    );

    let task = cx.update(|cx| {
        use super::delivery::Courier;

        let (phases, _) = futures::channel::mpsc::unbounded();

        machines.send("srv-new", phases, cx)
    });

    settle(&cx.executor());
    cx.executor().advance_clock(Duration::from_millis(1));
    settle(&cx.executor());

    assert!(futures::executor::block_on(task).is_ok());
    assert!(machines.bare("srv-new").is_none());
}

#[gpui::test]
fn the_flow_draws_every_step_it_owns(cx: &mut TestAppContext) {
    let (onboarding, server) = started(cx);
    let (flow, cx) = cx.add_window_view(|_, cx| OnboardingFlow::new(cx));

    for step in [
        Step::Server,
        Step::Inspection,
        Step::Agent,
        Step::Catalog,
        Step::Config,
        Step::Install,
        Step::Harden,
        Step::Done,
    ] {
        onboarding.update(cx, |onboarding, cx| {
            onboarding.begin(&server, cx);
            onboarding.machine.step = Some(step);
            cx.notify();
        });
        settle(&cx.executor());
        flow.update(cx, |_, cx| cx.notify());
        settle(&cx.executor());
    }
}
