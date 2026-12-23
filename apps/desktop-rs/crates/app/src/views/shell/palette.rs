use gpui::{AnyElement, App, AppContext, Context, Entity, Global, IntoElement, Window, div};
use gpui_base::input::InputState;
use ui::{Command, CommandPalette, IconName};

use crate::i18n::t;
use crate::looks::project_word;
use crate::stores::navigation::{Navigation, View};
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::project::arrangement::in_order;
use crate::views::shell::view_title;

/// The views the palette offers, in Electron's `AppPalette` order.
const VIEWS: [View; 7] = [
    View::Dashboard,
    View::Services,
    View::Activity,
    View::Files,
    View::Ports,
    View::Help,
    View::Settings,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    View(View),
    Project(String),
    Server(String),
}

impl Target {
    /// What the palette reports when a line is run.
    pub fn value(&self) -> String {
        match self {
            Self::View(view) => format!("view:{}", view.slug()),
            Self::Project(name) => format!("project:{name}"),
            Self::Server(id) => format!("server:{id}"),
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let (kind, rest) = value.split_once(':')?;

        match kind {
            "view" => View::parse(rest).map(Self::View),
            "project" => Some(Self::Project(rest.to_owned())),
            "server" => Some(Self::Server(rest.to_owned())),
            _ => None,
        }
    }
}

/// Every place the palette can go to, from what the stores hold now: views, projects, the other servers.
fn commands(cx: &App) -> Vec<Command> {
    let strings = t(cx);
    let servers = Servers::get(cx).read(cx);
    let active = servers.active().map(str::to_owned);
    let snapshot = Snapshot::get(cx).read(cx);

    let views = VIEWS.into_iter().map(|view| {
        Command::new(Target::View(view).value(), view_title(view, strings))
            .icon(IconName::LayoutDashboard)
    });
    let groups = in_order(snapshot.projects(active.as_deref()), cx);
    let projects = groups.iter().flat_map(|(_, held)| held).map(|project| {
        Command::new(
            Target::Project(project.name.clone()).value(),
            project.name.clone(),
        )
        .icon(IconName::Package)
        .shortcut(project_word(strings, project))
    });
    let others = servers
        .list()
        .iter()
        .filter(|server| active.as_deref() != Some(server.id.as_str()))
        .map(|server| {
            Command::new(
                Target::Server(server.id.clone()).value(),
                server.name.clone(),
            )
            .icon(IconName::ChevronsUpDown)
            .shortcut(server.host.clone())
        });

    views.chain(projects).chain(others).collect()
}

pub fn go(target: &Target, cx: &mut App) {
    match target {
        Target::View(view) => {
            let view = *view;

            Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(view, cx));
        }
        Target::Project(name) => {
            Navigation::get(cx).update(cx, |navigation, cx| navigation.select(name, cx));
        }
        Target::Server(id) => {
            Servers::get(cx).update(cx, |servers, cx| servers.activate(id, cx));
        }
    }
}

/// Electron's `AppPalette`, on `ui::CommandPalette`: ⌘K opens it on an empty field.
pub struct Palette {
    query: Option<Entity<InputState>>,
}

struct Held(Entity<Palette>);

impl Global for Held {}

impl Palette {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let palette = cx.new(|_| Self { query: None });

        cx.set_global(Held(palette.clone()));
        palette
    }

    #[cfg(test)]
    pub fn is_open(&self) -> bool {
        self.query.is_some()
    }

    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = t(cx).shell.palette_placeholder;

        self.query = Some(cx.new(|cx| InputState::new(window, cx).placeholder(placeholder)));
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.query = None;
        cx.notify();
    }
}

/// The palette over the window; nothing while it is closed.
pub fn palette(cx: &mut App) -> AnyElement {
    let palette = Palette::get(cx);
    let Some(query) = palette.read(cx).query.clone() else {
        return div().into_any_element();
    };
    let picker = palette.clone();
    let closer = palette;

    commands(cx)
        .into_iter()
        .fold(
            CommandPalette::new("palette", t(cx).shell.palette_title, true, &query),
            CommandPalette::command,
        )
        .on_pick(move |value, _, cx| {
            picker.update(cx, |palette, cx| palette.close(cx));

            if let Some(target) = Target::parse(value) {
                go(&target, cx);
            }
        })
        .on_close(move |_, cx| closer.update(cx, |palette, cx| palette.close(cx)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_reports_where_it_goes_and_reads_back() {
        for target in [
            Target::View(View::Services),
            Target::Project("flyleaf-api".to_owned()),
            Target::Server("demo-labo".to_owned()),
        ] {
            assert_eq!(Target::parse(&target.value()), Some(target));
        }

        assert_eq!(Target::parse("nowhere"), None);
    }
}
