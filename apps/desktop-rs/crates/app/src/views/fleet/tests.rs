use std::sync::{Arc, Mutex};

use gpui::TestAppContext;
use platform::{AccountError, FleetServer, OrganizationRef, PlatformError, ServerStatus};

use super::store::{Fleet, FleetState, Granting, Opening, Removal, granted_servers};
use crate::i18n::Locale;
use crate::testing::{self, settle};
use crate::views::servers::ServersArea;

/// The platform as a list and a log of what was erased.
struct Console {
    granted: Mutex<Result<Vec<FleetServer>, AccountError>>,
    erased: Mutex<Vec<String>>,
    refuses_erase: bool,
}

impl Granting for Console {
    fn granted(&self) -> Result<Vec<FleetServer>, AccountError> {
        self.granted
            .lock()
            .map(|granted| granted.clone())
            .unwrap_or(Ok(Vec::new()))
    }

    fn forget(&self, platform_id: &str) -> Result<(), AccountError> {
        if self.refuses_erase {
            return Err(AccountError::Platform(PlatformError::Offline {
                reason: "connection refused".to_owned(),
                local: false,
            }));
        }

        if let Ok(mut erased) = self.erased.lock() {
            erased.push(platform_id.to_owned());
        }

        Ok(())
    }
}

fn granted(id: &str, host: Option<&str>, key_ready: bool) -> FleetServer {
    FleetServer {
        id: id.to_owned(),
        name: format!("Machine {id}"),
        host: host.map(str::to_owned),
        port: 22,
        user: "dev".to_owned(),
        host_fingerprint: None,
        status: ServerStatus::Active,
        key_ready,
        organization: OrganizationRef {
            id: "org_1".to_owned(),
            name: "Studio Lumen".to_owned(),
        },
    }
}

fn console(servers: Vec<FleetServer>, refuses_erase: bool) -> Arc<Console> {
    Arc::new(Console {
        granted: Mutex::new(Ok(servers)),
        erased: Mutex::new(Vec::new()),
        refuses_erase,
    })
}

fn fleet_on(console: Arc<Console>, cx: &mut TestAppContext) -> gpui::Entity<Fleet> {
    cx.update(|cx| testing::app(Locale::En, cx));

    let fleet = cx.update(|cx| Fleet::provide(Some(console), cx));

    fleet.update(cx, |fleet, cx| fleet.read(cx));
    settle(&cx.executor());
    fleet
}

fn adopted(cx: &mut TestAppContext) -> Vec<(String, bool)> {
    cx.update(|cx| {
        granted_servers(&ServersArea::get(cx).read(cx).config)
            .into_iter()
            .map(|(server, grant)| (server.name, grant.pending()))
            .collect()
    })
}

#[gpui::test]
fn a_granted_server_joins_this_computers_list(cx: &mut TestAppContext) {
    let fleet = fleet_on(
        console(vec![granted("srv_a", Some("192.0.2.4"), true)], false),
        cx,
    );

    fleet.read_with(cx, |fleet, _| {
        assert!(matches!(fleet.state, FleetState::Read(_)));
        assert_eq!(fleet.unreachable(), 0);
    });
    assert_eq!(adopted(cx), vec![("Machine srv_a".to_owned(), false)]);
}

#[gpui::test]
fn a_grant_without_an_address_is_counted_not_listed(cx: &mut TestAppContext) {
    let fleet = fleet_on(console(vec![granted("srv_b", None, true)], false), cx);

    fleet.read_with(cx, |fleet, _| assert_eq!(fleet.unreachable(), 1));
    assert!(adopted(cx).is_empty());
}

#[gpui::test]
fn opening_a_server_whose_key_is_pending_waits_then_opens_on_the_next_read(
    cx: &mut TestAppContext,
) {
    let platform = console(vec![granted("srv_c", Some("192.0.2.5"), false)], false);
    let fleet = fleet_on(platform.clone(), cx);
    let id = cx.update(|cx| {
        granted_servers(&ServersArea::get(cx).read(cx).config)
            .first()
            .map(|(server, _)| server.id.clone())
            .unwrap_or_default()
    });

    fleet.update(cx, |fleet, cx| fleet.open(&id, cx));
    fleet.read_with(cx, |fleet, _| {
        assert_eq!(fleet.opening, Opening::Waiting(id.clone()));
    });

    if let Ok(mut held) = platform.granted.lock() {
        *held = Ok(vec![granted("srv_c", Some("192.0.2.5"), true)]);
    }

    fleet.update(cx, |fleet, cx| fleet.read(cx));
    settle(&cx.executor());

    fleet.read_with(cx, |fleet, _| {
        assert_eq!(fleet.opening, Opening::Opened(id.clone()));
    });
    assert!(cx.update(|cx| {
        granted_servers(&ServersArea::get(cx).read(cx).config)
            .iter()
            .any(|(server, grant)| server.id == id && grant.opened)
    }));
}

#[gpui::test]
fn deleting_everywhere_erases_the_platforms_row_before_this_computers(cx: &mut TestAppContext) {
    let platform = console(vec![granted("srv_d", Some("192.0.2.6"), true)], false);
    let fleet = fleet_on(platform.clone(), cx);
    let id = cx.update(|cx| {
        granted_servers(&ServersArea::get(cx).read(cx).config)
            .first()
            .map(|(server, _)| server.id.clone())
            .unwrap_or_default()
    });

    fleet.update(cx, |fleet, cx| fleet.forget(&id, cx));
    fleet.read_with(cx, |fleet, _| {
        assert_eq!(fleet.removal, Removal::Working(id.clone()));
    });
    settle(&cx.executor());

    assert_eq!(
        platform
            .erased
            .lock()
            .map(|erased| erased.clone())
            .unwrap_or_default(),
        vec!["srv_d".to_owned()]
    );
    assert!(cx.update(|cx| ServersArea::get(cx).read(cx).server(&id).is_none()));
}

#[gpui::test]
fn a_refused_erasure_keeps_the_server_and_says_why(cx: &mut TestAppContext) {
    let fleet = fleet_on(
        console(vec![granted("srv_e", Some("192.0.2.7"), true)], true),
        cx,
    );
    let id = cx.update(|cx| {
        granted_servers(&ServersArea::get(cx).read(cx).config)
            .first()
            .map(|(server, _)| server.id.clone())
            .unwrap_or_default()
    });

    fleet.update(cx, |fleet, cx| fleet.forget(&id, cx));
    settle(&cx.executor());

    fleet.read_with(cx, |fleet, _| {
        assert!(matches!(fleet.removal, Removal::Refused { .. }));
    });
    assert!(cx.update(|cx| ServersArea::get(cx).read(cx).server(&id).is_some()));
}
