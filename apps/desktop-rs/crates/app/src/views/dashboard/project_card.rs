use contract::{Pkgmgr, Project, ProjectState};
use gpui::{
    AnyElement, App, ElementId, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder,
};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, IconName, Label, Menu, MenuItem, MenuTrigger, Panel,
    ServiceLogo, StatePill, TypeExt,
};

use crate::format::{memory, uptime};
use crate::i18n::{locale, t};
use crate::looks::{process_look, project_look, runtime_module_of, state_word};
use crate::stores::navigation::Navigation;
use crate::views::access::store::open_link;
use crate::views::dashboard::store::{ALL, Action, DashboardStore};

/// An address of a running process published on a hostname: the only ones opened from this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveAddress {
    pub label: String,
    pub hostname: String,
    pub url: String,
}

pub fn live_addresses(project: &Project) -> Vec<LiveAddress> {
    let several = project.processes.len() > 1;

    project
        .processes
        .iter()
        .filter(|process| ProjectState::from(process.state).is_running())
        .flat_map(|process| {
            process.routes.iter().filter_map(move |route| {
                let hostname = route.hostname.clone()?;
                let label = if several {
                    format!("{}/{}", process.id, route.label)
                } else {
                    route.label.clone()
                };

                Some(LiveAddress {
                    label,
                    url: format!("https://{hostname}"),
                    hostname,
                })
            })
        })
        .collect()
}

/// What a card names under the project: the published host, or each process's port, and the branch.
pub fn reach(project: &Project) -> String {
    let main = project.processes.first();
    let shown = if project.is_bare() {
        project.dir.clone()
    } else if project.processes.len() > 1 {
        project
            .processes
            .iter()
            .map(|process| format!("{}:{}", process.id, process.port))
            .collect::<Vec<_>>()
            .join(" · ")
    } else {
        main.and_then(|process| {
            process
                .routes
                .iter()
                .find_map(|route| route.hostname.clone())
        })
        .or_else(|| main.map(|process| format!("{}:{}", process.host, process.port)))
        .unwrap_or_default()
    };

    match &project.branch {
        Some(branch) => format!("{shown} · {branch}"),
        None => shown,
    }
}

fn open(project: &Project, cx: &App) -> Option<AnyElement> {
    let addresses = live_addresses(project);
    let label = t(cx).dashboard.card_open;
    let id = |kind: &str| ElementId::Name(format!("open-{kind}-{}", project.name).into());

    match addresses.as_slice() {
        [] => None,
        [only] => {
            let url = only.url.clone();

            Some(
                Button::new(id("one"), label)
                    .icon(IconName::ExternalLink)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, _, cx| open_link(&url, cx))
                    .into_any_element(),
            )
        }
        several => Some(
            several
                .iter()
                .fold(
                    Menu::new(
                        id("menu"),
                        label,
                        MenuTrigger::Button(IconName::ExternalLink),
                    ),
                    |menu, address| {
                        menu.item(
                            MenuItem::new(address.url.clone(), address.label.clone())
                                .detail(address.hostname.clone()),
                        )
                    },
                )
                .on_pick(|url: &SharedString, _, cx| open_link(url, cx))
                .into_any_element(),
        ),
    }
}

/// Electron's `DashboardProjectCard`.
pub fn project_card(project: &Project, store: &Entity<DashboardStore>, cx: &App) -> AnyElement {
    let words = &t(cx).dashboard;
    let strings = t(cx);
    let colors = cx.theme().colors;
    let locale = locale(cx);
    let held = store.read(cx);
    let busy = held.is_pending(&project.name) || held.is_pending(ALL);
    let stoppable = project.state.is_stoppable();
    let look = project_look(project.state);
    let ram = project.ram_mb();
    let age = project
        .processes
        .iter()
        .filter_map(|process| process.uptime_s)
        .max()
        .unwrap_or_default();
    let usage: Vec<String> = [
        (age > 0).then(|| uptime(locale, Some(age))),
        (ram > 0).then(|| memory(locale, Some(ram))),
    ]
    .into_iter()
    .flatten()
    .collect();

    let name = project.name.clone();
    let title = div()
        .id(ElementId::Name(
            format!("card-open-{}", project.name).into(),
        ))
        .flex_1()
        .min_w_0()
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            Navigation::get(cx).update(cx, |navigation, cx| navigation.select(&name, cx));
        })
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.ink)
                .hover(|style| style.underline())
                .child(project.name.clone()),
        )
        .child(
            div()
                .mt(u(2.))
                .truncate()
                .font_data()
                .text_caption()
                .text_color(colors.ink_3)
                .child(reach(project)),
        );

    let pkgmgr = project
        .processes
        .first()
        .map_or(Pkgmgr::None, |process| process.pkgmgr);

    let head = div()
        .flex()
        .items_start()
        .justify_between()
        .gap_3()
        .child(
            ServiceLogo::new(runtime_module_of(pkgmgr), pkgmgr.as_str(), 20.)
                .fallback(IconName::Package),
        )
        .child(title)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .items_end()
                .gap_1()
                .child(if project.is_bare() {
                    Label::new(strings.state.project_bare).into_any_element()
                } else {
                    StatePill::new(
                        ElementId::Name(format!("card-state-{}", project.name).into()),
                        look.shape,
                        look.tone,
                        state_word(strings, project.state),
                    )
                    .into_any_element()
                })
                .when(!usage.is_empty(), |column| {
                    column.child(
                        div()
                            .font_data()
                            .text_caption()
                            .text_color(colors.ink_3)
                            .child(usage.join(" · ")),
                    )
                }),
        );

    let processes = (project.processes.len() > 1).then(|| {
        div()
            .mt_3()
            .flex()
            .flex_wrap()
            .gap(u(6.))
            .children(project.processes.iter().map(|process| {
                let look = process_look(process.state);

                div()
                    .flex()
                    .items_center()
                    .gap(u(6.))
                    .rounded_full()
                    .border_1()
                    .border_color(colors.line)
                    .px_2()
                    .py(u(2.))
                    .font_data()
                    .text_caption()
                    .text_color(colors.ink_3)
                    .child(div().text_color(colors.ink).child(process.id.clone()))
                    .child(StatePill::new(
                        ElementId::Name(
                            format!("process-state-{}-{}", project.name, process.id).into(),
                        ),
                        look.shape,
                        look.tone,
                        state_word(strings, process.state.into()),
                    ))
            }))
    });

    let first = if stoppable {
        Action::Restart
    } else {
        Action::Up
    };
    let primary = {
        let store = store.clone();
        let name = project.name.clone();

        Button::new(
            ElementId::Name(format!("card-primary-{}", project.name).into()),
            if stoppable {
                words.card_restart
            } else {
                words.card_start
            },
        )
        .icon(if stoppable {
            IconName::RotateCw
        } else {
            IconName::Play
        })
        .size(ButtonSize::Sm)
        .loading(held.is_pending(&project.name))
        .disabled(busy)
        .on_click(move |_, _, cx| store.update(cx, |store, cx| store.act(first, &name, cx)))
    };

    let stop = stoppable.then(|| {
        let store = store.clone();
        let name = project.name.clone();

        Button::new(
            ElementId::Name(format!("card-stop-{}", project.name).into()),
            words.card_stop,
        )
        .icon(IconName::Square)
        .size(ButtonSize::Sm)
        .disabled(busy)
        .on_click(move |_, _, cx| store.update(cx, |store, cx| store.act(Action::Down, &name, cx)))
    });

    let gestures = (!project.is_bare()).then(|| {
        div()
            .mt_3()
            .flex()
            .flex_wrap()
            .gap(u(6.))
            .child(primary)
            .children(stop)
            .children(open(project, cx))
    });

    Panel::new()
        .min_w_0()
        .child(head)
        .children(processes)
        .children(gestures)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    fn project(name: &str) -> Project {
        demo::recording("demo-atelier")
            .and_then(|recording| {
                recording
                    .snapshot
                    .projects
                    .into_iter()
                    .find(|project| project.name == name)
            })
            .unwrap_or_else(|| panic!("no {name} in the recording"))
    }

    #[test]
    fn only_a_running_process_published_on_a_host_is_opened() {
        let addresses = live_addresses(&project("flyleaf-api"));

        assert_eq!(addresses.len(), 1);
        assert_eq!(addresses[0].url, "https://flyleaf-api.atelier.example");
    }

    #[test]
    fn a_project_without_a_process_is_named_by_its_folder() {
        let bare = Project {
            processes: Vec::new(),
            dir: "flyleaf/ui-kit".into(),
            ..project("flyleaf-api")
        };

        assert_eq!(reach(&bare), "flyleaf/ui-kit · main");
        assert!(live_addresses(&bare).is_empty());
    }

    #[test]
    fn a_card_names_the_published_host_and_the_branch() {
        assert_eq!(
            reach(&project("flyleaf-api")),
            "flyleaf-api.atelier.example · main"
        );
    }
}
