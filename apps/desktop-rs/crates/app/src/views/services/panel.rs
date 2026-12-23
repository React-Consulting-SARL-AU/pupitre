use gpui::{AnyElement, App, ElementId, Entity, IntoElement, ParentElement, Styled, Window, div};
use ui::{
    ActiveTheme, Button, ButtonVariant, Callout, CalloutTone, ConfirmButton, Flush, IconName,
    ServiceLogo, SkeletonCards, StatePill, TypeExt, WaitingLine,
};

use crate::format::service_facts;
use crate::i18n::{fill, t};
use crate::looks::{service_look, service_word};
use crate::runtime::Runtime;
use crate::stores::load::Load;
use crate::stores::navigation::{Navigation, View};
use crate::stores::servers::Servers;
use crate::views::catalog::manifest::Module;
use crate::views::catalog::store::Catalog;
use crate::views::scaffold::{Screen, refused};
use crate::views::services::account::account;
use crate::views::services::config::config;
use crate::views::services::credentials::credentials;
use crate::views::services::database::database as database_sections;
use crate::views::services::forward::forward;
use crate::views::services::journal::ServiceJournal;
use crate::views::services::list::category_of;
use crate::views::services::pairing::pairing;
use crate::views::services::removal::{losses_of, removal_button, removal_outcome};
use crate::views::services::routes::routes;
use crate::views::services::store::{Control, ServiceDetail, ServicesStore};
use crate::views::services::tabs::{self, ServiceTab};

fn back(cx: &mut App) {
    Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::Services, cx));
}

/// Electron's `ServiceControls`: start or stop, and a restart that asks first since it cuts whoever is connected.
fn controls(detail: &ServiceDetail, store: &Entity<ServicesStore>, cx: &App) -> Vec<AnyElement> {
    let strings = t(cx);
    let words = &strings.services;
    let held = store.read(cx);
    let working = held.controlling();
    let stopped = matches!(
        detail.state,
        contract::ServiceState::Stopped | contract::ServiceState::Failed
    );
    let (first, label, icon, variant) = if stopped {
        (
            Control::Start,
            words.control_start,
            IconName::Play,
            ButtonVariant::Inverse,
        )
    } else {
        (
            Control::Stop,
            words.control_stop,
            IconName::Square,
            ButtonVariant::Default,
        )
    };
    let starter = store.clone();
    let restarter = store.clone();

    vec![
        Button::new("service-first", label)
            .icon(icon)
            .variant(variant)
            .loading(held.is_pending(first))
            .disabled(working && !held.is_pending(first))
            .on_click(move |_, _, cx| starter.update(cx, |store, cx| store.control(first, cx)))
            .into_any_element(),
        ConfirmButton::new(
            "service-restart",
            words.control_restart,
            fill(words.control_restart_question, &[("name", &detail.name)]),
            words.control_restart_confirm,
            strings.common.cancel,
        )
        .icon(IconName::RotateCw)
        .variant(ButtonVariant::Default)
        .disabled(working)
        .working(held.is_pending(Control::Restart))
        .on_confirm(move |_, cx| {
            restarter.update(cx, |store, cx| store.control(Control::Restart, cx));
        })
        .into_any_element(),
    ]
}

/// Electron's `ServicePanel`: one service's page, read from `service.status` when it opens.
pub fn panel(
    module: &str,
    store: &Entity<ServicesStore>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    store.update(cx, |store, cx| store.show(module, cx));

    let strings = t(cx);
    let words = &strings.services;
    let colors = cx.theme().colors;
    let known = Catalog::get(cx).read(cx).name_of(module);
    let held = store.read(cx);
    let reloader = store.clone();
    let module_id = module.to_owned();
    let name = held
        .detail()
        .ready()
        .map_or(known, |detail| detail.name.clone());

    let mut screen = Screen::new("service", name.clone())
        .eyebrow(words.panel_eyebrow)
        .leading(ServiceLogo::new(Some(module), name.clone(), 32.))
        .action(
            Button::new("service-back", words.panel_back)
                .icon(IconName::ChevronLeft)
                .variant(ButtonVariant::Discreet)
                .flush(Flush::Start)
                .on_click(|_, _, cx| back(cx)),
        )
        .action(
            Button::new("service-reload", words.panel_reload)
                .icon(IconName::RefreshCw)
                .variant(ButtonVariant::Discreet)
                .loading(held.is_reading(cx))
                .on_click(move |_, _, cx| {
                    reloader.update(cx, |store, cx| store.read(&module_id, cx));
                }),
        );

    let detail = match held.detail() {
        Load::Loading => {
            return screen
                .child(WaitingLine::new(
                    "service-reading",
                    words.panel_waiting_title,
                ))
                .child(SkeletonCards::new(
                    "service-skeleton",
                    words.panel_waiting_title,
                    2,
                ))
                .into_any_element();
        }
        Load::Refused(error) => {
            let retrier = store.clone();
            let module_id = module.to_owned();

            return screen
                .child(
                    refused("service-refused", error, cx)
                        .retry(strings.common.retry, move |_, cx| {
                            retrier.update(cx, |store, cx| store.read(&module_id, cx))
                        }),
                )
                .into_any_element();
        }
        Load::Ready(detail) => detail.clone(),
    };

    if detail.unit.is_some() {
        for control in controls(&detail, store, cx) {
            screen = screen.action(control);
        }
    }

    let catalog = Catalog::get(cx);
    let installed: Vec<Module> = catalog.read(cx).modules().to_vec();
    let manifest = catalog.read(cx).module(module).cloned();
    let losses = losses_of(module, &detail.name, manifest.as_ref(), &installed, strings);

    if let Some(removal) = removal_button(&detail.name, &losses, store, window, cx) {
        screen = screen.action(removal);
    }

    let look = service_look(detail.state);
    let facts = service_facts(detail.version.as_deref(), detail.port);
    let named = [Some(detail.id.clone()), detail.unit.clone()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");

    screen = screen
        .meta(StatePill::new(
            "service-state",
            look.shape,
            look.tone,
            service_word(strings, detail.state),
        ))
        .description(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .font_data()
                .text_small()
                .child(facts)
                .children(losses.refusal.clone())
                .child(div().text_color(colors.ink_4).child(named)),
        );

    if let Some(outcome) = removal_outcome(&detail.name, store, cx) {
        screen = screen.notice(outcome);
    }

    if let Some(problem) = store.read(cx).problem() {
        screen = screen.notice(refused("service-problem", problem, cx));
    }

    if detail.unit.is_some() && detail.state == contract::ServiceState::Failed {
        screen = screen.notice(Callout::new(
            CalloutTone::Danger,
            fill(words.control_failed_hint, &[("name", &detail.name)]),
        ));
    }

    let server = Servers::get(cx)
        .read(cx)
        .active()
        .unwrap_or_default()
        .to_owned();
    let database = category_of(module) == "database";

    let overview: Vec<AnyElement> = detail
        .login
        .as_ref()
        .map(|login| account(login, cx))
        .into_iter()
        .chain(credentials(&detail.credentials, database, store, cx))
        .chain(pairing(module, detail.port, &server, store, cx))
        .chain(forward(detail.port, &server, store, cx))
        .collect();
    let configuration = config(
        module,
        &detail.name,
        manifest.as_ref(),
        detail.configured,
        store,
        cx,
    );
    let engine = database_sections(&detail, store, window, cx);
    let served = routes(store, cx);

    let mut pages: Vec<(ServiceTab, Vec<AnyElement>)> = vec![
        (ServiceTab::Overview, overview),
        (
            ServiceTab::Configuration,
            configuration.into_iter().collect(),
        ),
        (ServiceTab::Database, engine),
        (ServiceTab::Routes, served.into_iter().collect()),
    ];

    if detail.unit.is_some() {
        pages.push((ServiceTab::Logs, Vec::new()));
    }

    pages.retain(|(tab, sections)| *tab == ServiceTab::Logs || !sections.is_empty());

    let shown: Vec<ServiceTab> = pages.iter().map(|(tab, _)| *tab).collect();
    let on_screen = tabs::current(&shown, store.read(cx).tab());

    if shown.len() > 1 {
        screen = screen.tabs(tabs::tab_bar(&shown, on_screen, store, cx));
    }

    if on_screen == ServiceTab::Logs {
        let (module, name) = (module.to_owned(), detail.name.clone());
        let journal = window.use_keyed_state(
            ElementId::Name(format!("service-journal-{module}").into()),
            cx,
            move |_, cx| ServiceJournal::new(Runtime::client(cx), server, module, name, cx),
        );

        return screen.child(journal).into_any_element();
    }

    let sections = pages
        .into_iter()
        .find(|(tab, _)| *tab == on_screen)
        .map(|(_, sections)| sections)
        .unwrap_or_default();

    screen.children(sections).into_any_element()
}
