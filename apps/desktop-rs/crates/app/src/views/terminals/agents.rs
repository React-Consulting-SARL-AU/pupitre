use gpui::{AnyElement, App, Entity, IntoElement, ParentElement, Styled, Window, div};
use terminal::run::TabKind;
use ui::{Button, EmptyState, IconName, Section, ServiceLogo, TileButton};

use crate::i18n::t;
use crate::stores::navigation::{Navigation, ProjectTab, View};
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::terminals::store::{Row, Terminals, kind_word};
use crate::views::terminals::tabs::{module_of, tabs};

/// Electron's `xl` breakpoint, where the picker lays three tiles to a row.
const WIDE: f32 = 1280.;

/// An agent module installed on the server: its kind, and how the catalogue names it.
struct Installed {
    kind: TabKind,
    module: String,
    detail: String,
}

fn installed(server: &str, cx: &App) -> Vec<Installed> {
    let Some(snapshot) = Snapshot::get(cx).read(cx).of(Some(server)) else {
        return Vec::new();
    };

    TabKind::ALL
        .into_iter()
        .filter_map(|kind| {
            let module = module_of(kind)?;
            let service = snapshot
                .services
                .iter()
                .find(|service| service.id == module)?;
            let detail = match &service.version {
                Some(version) => format!("{} · {version}", service.name),
                None => service.name.clone(),
            };

            Some(Installed {
                kind,
                module,
                detail,
            })
        })
        .collect()
}

fn none_installed(cx: &App) -> AnyElement {
    let words = &t(cx).project;

    div()
        .flex()
        .size_full()
        .items_center()
        .justify_center()
        .child(
            EmptyState::new(words.agents_none_title)
                .icon(IconName::Bot)
                .detail(words.agents_none_detail)
                .action(
                    Button::new("agents-install", words.agents_none_action)
                        .icon(IconName::Boxes)
                        .on_click(|_, _, cx| {
                            Navigation::get(cx).update(cx, |navigation, cx| {
                                navigation.go_to(View::Services, cx);
                            });
                        }),
                ),
        )
        .into_any_element()
}

fn picker(
    project: &str,
    agents: &[Installed],
    store: &Entity<Terminals>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let strings = t(cx);
    let columns = if window.viewport_size().width >= ui::scale::on(WIDE, window) {
        3
    } else {
        2
    };

    div()
        .size_full()
        .px_8()
        .py_6()
        .child(
            Section::new(strings.project.agents_pick).child(
                div()
                    .grid()
                    .grid_cols(columns)
                    .gap_3()
                    .children(agents.iter().map(|agent| {
                        let word = kind_word(strings, agent.kind);
                        let opener = store.clone();
                        let owner = project.to_owned();
                        let kind = agent.kind;

                        TileButton::new(
                            format!("agent-pick-{}", agent.module),
                            ServiceLogo::new(Some(&agent.module), word, 32.)
                                .fallback(IconName::Bot),
                            word,
                        )
                        .detail(agent.detail.clone())
                        .on_click(move |_, _, cx| {
                            opener.update(cx, |store, cx| {
                                store.open(Some(owner.clone()), kind, None, cx);
                            });
                        })
                    })),
            ),
        )
        .into_any_element()
}

/// Electron's `new-agent` menu command (⌘⇧T): the first agent installed, opened in the project on screen or the server.
pub fn open_first_agent(cx: &mut App) {
    let Some(server) = Servers::get(cx).read(cx).active().map(str::to_owned) else {
        return;
    };
    let Some(kind) = installed(&server, cx).first().map(|agent| agent.kind) else {
        return;
    };
    let navigation = Navigation::get(cx);
    let held = navigation.read(cx);
    let project = (held.view() == View::Project)
        .then(|| held.selection().map(str::to_owned))
        .flatten();

    Terminals::get(cx).update(cx, |store, cx| {
        store.open(project.clone(), kind, None, cx);
    });
    navigation.update(cx, |navigation, cx| match &project {
        Some(project) => navigation.set_project_tab(project, ProjectTab::Agents, cx),
        None => navigation.go_to(View::Terminals, cx),
    });
}

/// A project's Agents tab: the agents installed on the server to start, then their sessions as tabs.
pub fn project_agents(
    server: &str,
    project: &str,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let agents = installed(server, cx);

    if agents.is_empty() {
        return none_installed(cx);
    }

    let store = Terminals::get(cx);

    if store.read(cx).group(Some(project), Row::Agent).is_empty() {
        return picker(project, &agents, &store, window, cx);
    }

    let kinds: Vec<TabKind> = agents.iter().map(|agent| agent.kind).collect();

    tabs(Some(project), Row::Agent, &kinds, &store, window, cx)
}
