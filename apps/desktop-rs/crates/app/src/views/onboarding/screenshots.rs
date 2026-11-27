use std::sync::Arc;

use contract::schema::{HardenResult, ProbeResult};
use gpui::{AppContext, HeadlessAppContext};
use serde_json::json;

use super::flow::OnboardingFlow;
use super::harden::HardenOutcome;
use super::machine::Step;
use super::store::{Hardening, Inspection, Onboarding};
use crate::i18n::Locale;
use crate::screenshots::{both_themes, open};
use crate::testing;
use crate::views::servers::ServersArea;

fn headless() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    )
}

fn bare_probe() -> ProbeResult {
    serde_json::from_value(json!({
        "os": "ubuntu", "version": "24.04", "arch": "amd64", "ram_mb": 4096,
        "disk_free_gb": 38.5, "sudo": true, "docker": false, "panel": null,
        "agent_version": null, "installed_modules": [], "ports": [],
        "verdict": { "level": "ready", "kind": "bare", "reasons": ["Nothing installed"], "fixes": [] }
    }))
    .unwrap_or_else(|error| panic!("{error}"))
}

fn occupied_probe() -> ProbeResult {
    serde_json::from_value(json!({
        "os": "debian", "version": "12", "arch": "arm64", "ram_mb": 2048,
        "disk_free_gb": 12.0, "sudo": true, "docker": true, "panel": "plesk",
        "agent_version": null, "installed_modules": [], "ports": [{ "port": 80, "process": "nginx" }],
        "verdict": {
            "level": "warning", "kind": "occupied",
            "reasons": ["nginx already listens on port 80", "A Plesk panel manages this machine"],
            "fixes": ["Free port 80, or let Pupitre route through nginx"]
        }
    }))
    .unwrap_or_else(|error| panic!("{error}"))
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_onboarding() {
    let mut cx = headless();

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
    let window = open(&mut cx, 1280., 840., |_, cx| cx.new(OnboardingFlow::new));

    cx.update(|cx| onboarding.update(cx, |onboarding, cx| onboarding.open(cx)));
    both_themes(&mut cx, window, "onboarding-server-pick");

    cx.update(|cx| onboarding.update(cx, |onboarding, cx| onboarding.begin(&server, cx)));
    // The probe of a demo-less fleet is refused at once: let it land before showing the wait.
    testing::settle(cx.background_executor());
    cx.update(|cx| {
        onboarding.update(cx, |onboarding, cx| {
            onboarding.inspection = Inspection::Running {
                server_id: server.clone(),
            };
            cx.notify();
        });
    });
    both_themes(&mut cx, window, "onboarding-inspection-waiting");

    for (probe, name) in [
        (bare_probe(), "onboarding-inspection-bare"),
        (occupied_probe(), "onboarding-inspection-occupied"),
    ] {
        cx.update(|cx| {
            onboarding.update(cx, |onboarding, cx| {
                onboarding.inspection = Inspection::Done {
                    server_id: server.clone(),
                    probe,
                };
                cx.notify();
            });
        });
        both_themes(&mut cx, window, name);
    }

    let outcome = HardenOutcome {
        harden: HardenResult {
            next_user: "dev".into(),
            reason: None,
            root_closed: true,
            root_kept: false,
        },
        user: Some("dev".into()),
        reconnected: true,
        error: None,
    };

    cx.update(|cx| {
        onboarding.update(cx, |onboarding, cx| {
            onboarding.machine.step = Some(Step::Harden);
            onboarding.machine.installed = true;
            onboarding.hardening = Hardening::Done {
                server_id: server.clone(),
                outcome,
            };
            cx.notify();
        });
    });
    both_themes(&mut cx, window, "onboarding-harden-done");

    cx.update(|cx| {
        onboarding.update(cx, |onboarding, cx| {
            onboarding.machine.step = Some(Step::Done);
            cx.notify();
        });
    });
    both_themes(&mut cx, window, "onboarding-done");
}
