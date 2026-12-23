mod charts;
mod machine;
mod project_card;
mod securing;
mod services;
mod stat;
mod store;
#[cfg(test)]
mod tests;

use contract::{Project, ProjectState, SnapshotResult};
use gpui::{AnyElement, App, Entity, IntoElement, ParentElement, Styled, Window, div, px};
use ui::scale::u;
use ui::tokens::SPACE_GUTTER;
use ui::{
    ActiveTheme, Button, ButtonVariant, Callout, CalloutTone, ConfirmButton, EmptyState,
    IconButton, IconName, Panel, Section, TypeExt,
};

use crate::i18n::{Locale, fill, locale, t};
use crate::stores::navigation::{Navigation, View};
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::dashboard::securing::{needs_securing, securing_notice};
use crate::views::project::arrangement::in_order;
use crate::views::scaffold::{Screen, refused};

pub use store::DashboardStore;
use store::{ALL, Action, REBOOT};

/// "3 online of 4 projects · 1 failed", as the header says it; one with nothing to start is counted apart.
pub fn summary(projects: &[Project], locale: Locale) -> String {
    let words = &locale.strings().dashboard;
    let up = projects
        .iter()
        .filter(|project| project.state.is_running())
        .count();
    let broken = projects
        .iter()
        .filter(|project| matches!(project.state, ProjectState::Failed | ProjectState::Down))
        .count();
    let bare = projects.iter().filter(|project| project.is_bare()).count();
    let projects = locale.plural(words.project, projects.len() - bare);
    let up = up.to_string();
    let broken_words = locale.plural(words.broken, broken);
    let values = [
        ("projects", projects.as_str()),
        ("up", up.as_str()),
        ("broken", broken_words.as_str()),
    ];

    let counted = fill(
        if broken > 0 {
            words.panel_summary_broken
        } else {
            words.panel_summary
        },
        &values,
    );

    if bare == 0 {
        return counted;
    }

    format!("{counted} · {}", locale.plural(words.bare, bare))
}

fn go_to(view: View, cx: &mut App) {
    Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(view, cx));
}

fn actions(
    snapshot: &SnapshotResult,
    name: &str,
    store: &Entity<DashboardStore>,
    cx: &App,
) -> Vec<AnyElement> {
    let strings = t(cx);
    let words = &strings.dashboard;
    let projects = &snapshot.projects;
    let held = store.read(cx);
    let busy = held.busy();
    let all_up = projects
        .iter()
        .filter(|project| !project.is_bare())
        .all(|project| project.state.is_running());
    let stoppable = projects.iter().any(|project| project.state.is_stoppable());

    let mut gestures = vec![
        Button::new("dashboard-new-project", words.panel_new_project)
            .icon(IconName::FolderPlus)
            .variant(ButtonVariant::Inverse)
            .on_click(|_, _, cx| go_to(View::ProjectAdd, cx))
            .into_any_element(),
    ];

    if projects.iter().any(|project| !project.is_bare()) {
        let starter = store.clone();
        let stopper = store.clone();

        gestures.push(
            Button::new("dashboard-start-all", words.panel_start_all)
                .icon(IconName::Play)
                .loading(held.is_pending(ALL))
                .disabled(busy || all_up)
                .on_click(move |_, _, cx| {
                    starter.update(cx, |store, cx| store.act(Action::Up, ALL, cx));
                })
                .into_any_element(),
        );
        gestures.push(
            ConfirmButton::new(
                "dashboard-stop-all",
                words.panel_stop_all,
                words.panel_stop_all_question,
                words.panel_stop_all,
                strings.common.cancel,
            )
            .icon(IconName::Square)
            .variant(ButtonVariant::Default)
            .disabled(busy || !stoppable)
            .on_confirm(move |_, cx| {
                stopper.update(cx, |store, cx| store.act(Action::Down, ALL, cx));
            })
            .into_any_element(),
        );
    }

    let rebooter = store.clone();

    gestures.push(
        div()
            .mx_1()
            .h(u(20.))
            .w(px(1.))
            .bg(cx.theme().colors.line)
            .into_any_element(),
    );
    gestures.push(
        ConfirmButton::new(
            "dashboard-reboot",
            words.panel_reboot_server,
            fill(words.panel_reboot_question, &[("name", name)]),
            words.panel_reboot,
            strings.common.cancel,
        )
        .icon(IconName::Power)
        .variant(ButtonVariant::Default)
        .working(held.is_pending(REBOOT))
        .on_confirm(move |_, cx| rebooter.update(cx, |store, cx| store.reboot(cx)))
        .into_any_element(),
    );

    gestures
}

fn projects(snapshot: &SnapshotResult, store: &Entity<DashboardStore>, cx: &App) -> AnyElement {
    let words = &t(cx).dashboard;

    if snapshot.projects.is_empty() {
        return Panel::new()
            .child(
                EmptyState::new(words.panel_no_projects)
                    .icon(IconName::Package)
                    .action(
                        Button::new("dashboard-empty-new-project", words.panel_new_project)
                            .icon(IconName::FolderPlus)
                            .on_click(|_, _, cx| go_to(View::ProjectAdd, cx)),
                    ),
            )
            .into_any_element();
    }

    let groups = in_order(&snapshot.projects, cx)
        .into_iter()
        .map(|(folder, held)| {
            let heading = (!folder.is_empty()).then(|| {
                div()
                    .text_small()
                    .text_color(cx.theme().colors.ink_3)
                    .child(folder)
            });
            let cards = div().grid().grid_cols(2).gap(u(SPACE_GUTTER)).children(
                held.into_iter()
                    .map(|project| project_card::project_card(project, store, cx)),
            );

            div()
                .flex()
                .flex_col()
                .gap_3()
                .children(heading)
                .child(cards)
        });

    div()
        .flex()
        .flex_col()
        .gap(u(SPACE_GUTTER))
        .children(groups)
        .into_any_element()
}

/// Electron's `DashboardPanel`: the machine, its projects, its services, and the gestures on all of them.
pub fn screen(window: &mut Window, cx: &mut App) -> AnyElement {
    let store = DashboardStore::get(cx);
    let strings = t(cx);
    let words = &strings.dashboard;
    let colors = cx.theme().colors;
    let servers = Servers::get(cx).read(cx);
    let active = servers.active().map(str::to_owned);
    let server_name = servers.server().map(|server| server.name.clone());
    let held_server = servers.server().cloned();
    let Some(snapshot) = Snapshot::get(cx).read(cx).of(active.as_deref()).cloned() else {
        return div().into_any_element();
    };
    let history = Snapshot::get(cx)
        .read(cx)
        .history(active.as_deref())
        .cloned()
        .unwrap_or_default();
    let name = server_name.unwrap_or_else(|| snapshot.machine.hostname.clone());
    let machine = &snapshot.machine;
    let running = snapshot
        .projects
        .iter()
        .filter(|project| project.state.is_running())
        .count();
    let projects_ram = snapshot.projects.iter().map(Project::ram_mb).sum();

    let aside = div()
        .font_data()
        .text_small()
        .text_color(colors.ink_3)
        .child(format!(
            "{} {} · {} · {}",
            machine.os,
            machine.version,
            machine.arch.as_str(),
            fill(words.agent_version, &[("version", &machine.agent_version)])
        ));

    let mut screen = Screen::new("dashboard", words.panel_title).eyebrow(name.clone());

    if !snapshot.projects.is_empty() {
        screen = screen.description(summary(&snapshot.projects, locale(cx)));
    }

    for action in actions(&snapshot, &name, &store, cx) {
        screen = screen.action(action);
    }

    if let Some(problem) = store.read(cx).problem() {
        let dismisser = store.clone();

        screen = screen.notice(
            refused("dashboard-problem", problem, cx).dismiss(strings.common.hide, move |_, cx| {
                dismisser.update(cx, |store, cx| store.dismiss(cx))
            }),
        );
    }

    let warnings = store.read(cx).warnings().to_vec();

    if !warnings.is_empty() {
        let dismisser = store.clone();

        screen = screen.notice(
            Callout::new(CalloutTone::Warn, warnings.join("\n")).action(
                IconButton::new("dashboard-warnings-hide", IconName::X, strings.common.hide)
                    .variant(ButtonVariant::Discreet)
                    .glyph(12.)
                    .on_click(move |_, _, cx| {
                        dismisser.update(cx, |store, cx| store.warn(Vec::new(), cx));
                    }),
            ),
        );
    }

    if let Some(server) = held_server.as_ref()
        && let Some(need) = needs_securing(server, machine.sudo)
    {
        screen = screen.notice(securing_notice(need, &server.id, cx));
    }

    let machine_section = Section::new(words.panel_machine)
        .aside(aside)
        .child(machine::machine(
            machine,
            &history,
            projects_ram,
            snapshot.projects.len(),
            running,
            &store,
            cx,
        ));
    let projects_section =
        Section::new(words.panel_projects).child(projects(&snapshot, &store, cx));
    let services_section = Section::new(words.panel_services).child(services::services(
        &snapshot.services,
        window,
        cx,
    ));

    screen
        .child(machine_section)
        .child(projects_section)
        .child(services_section)
        .into_any_element()
}
