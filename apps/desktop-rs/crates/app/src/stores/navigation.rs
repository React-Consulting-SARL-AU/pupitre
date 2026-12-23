use std::collections::BTreeMap;

use gpui::{App, AppContext, Context, Entity, EventEmitter, Global};
use serde_json::{Value, json};

use crate::memory::{recall, remember};

/// Every view of Electron's `stores/navigation.ts`, under the same slugs so a remembered one reads back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum View {
    Dashboard,
    Project,
    ProjectAdd,
    Services,
    Activity,
    Files,
    Backups,
    Access,
    Ports,
    Terminals,
    Settings,
    Help,
}

impl View {
    pub const ALL: [Self; 12] = [
        Self::Dashboard,
        Self::Project,
        Self::ProjectAdd,
        Self::Services,
        Self::Activity,
        Self::Files,
        Self::Backups,
        Self::Access,
        Self::Ports,
        Self::Terminals,
        Self::Settings,
        Self::Help,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            Self::Dashboard => "dashboard",
            Self::Project => "project",
            Self::ProjectAdd => "project-add",
            Self::Services => "services",
            Self::Activity => "activity",
            Self::Files => "files",
            Self::Backups => "backups",
            Self::Access => "access",
            Self::Ports => "ports",
            Self::Terminals => "terminals",
            Self::Settings => "settings",
            Self::Help => "help",
        }
    }

    pub fn parse(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|view| view.slug() == slug)
    }

    /// A half-filled form is no place to return to; the terminals settle on the first snapshot.
    fn restored(self) -> bool {
        !matches!(self, Self::ProjectAdd | Self::Terminals)
    }
}

/// Electron's `project-tabs.ts`, same slugs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProjectTab {
    #[default]
    Overview,
    Configuration,
    Logs,
    Diff,
    Files,
    Terminals,
    Agents,
}

impl ProjectTab {
    pub const ALL: [Self; 7] = [
        Self::Overview,
        Self::Configuration,
        Self::Logs,
        Self::Diff,
        Self::Files,
        Self::Terminals,
        Self::Agents,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Configuration => "configuration",
            Self::Logs => "logs",
            Self::Diff => "diff",
            Self::Files => "files",
            Self::Terminals => "terminals",
            Self::Agents => "agents",
        }
    }

    pub fn parse(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tab| tab.slug() == slug)
    }
}

/// Electron's `SettingsSection`, same slugs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    #[default]
    Servers,
    Account,
    Connections,
    Appearance,
    Terminal,
    Ssh,
    Agents,
    Notifications,
    Startup,
    About,
}

/// An entry of the app's own history, not the window's; it lives for one run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub view: View,
    pub selection: Option<String>,
    pub service: Option<String>,
}

impl Location {
    fn same_place(&self, other: &Self) -> bool {
        match (self.view, other.view) {
            (a, b) if a != b => false,
            (View::Project, _) => self.selection == other.selection,
            (View::Services, _) => self.service == other.service,
            _ => true,
        }
    }

    fn within(&self, names: &[String]) -> bool {
        self.view != View::Project
            || self
                .selection
                .as_ref()
                .is_some_and(|selection| names.contains(selection))
    }
}

const HOME: Location = Location {
    view: View::Dashboard,
    selection: None,
    service: None,
};

const VIEW_KEY: &str = "view";
const PROJECT_KEY: &str = "project";
const TABS_KEY: &str = "tabs";

/// Where the reader stands: the view, the project and service in it, the history behind and ahead.
pub struct Navigation {
    history: Vec<Location>,
    cursor: usize,
    project_tabs: BTreeMap<String, ProjectTab>,
    settings_section: SettingsSection,
}

/// The reader went to a view. `anew` tells a press on an entry from a step in the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Went {
    pub view: View,
    pub anew: bool,
}

impl EventEmitter<Went> for Navigation {}

struct Held(Entity<Navigation>);

impl Global for Held {}

impl Navigation {
    pub fn init(cx: &mut App) {
        let navigation = cx.new(|cx| Self::recalled(cx));

        cx.set_global(Held(navigation));
    }

    pub fn get(cx: &App) -> Entity<Self> {
        cx.global::<Held>().0.clone()
    }

    /// Before the shell opens (the import, a menu command) there is no navigation yet.
    pub fn try_get(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<Held>().map(|held| held.0.clone())
    }

    fn recalled(cx: &App) -> Self {
        let view = recall(cx, VIEW_KEY)
            .as_ref()
            .and_then(Value::as_str)
            .and_then(View::parse)
            .filter(|view| view.restored())
            .unwrap_or(View::Dashboard);
        let selection = recall(cx, PROJECT_KEY)
            .as_ref()
            .and_then(Value::as_str)
            .map(str::to_owned);
        let project_tabs = recall(cx, TABS_KEY)
            .as_ref()
            .and_then(Value::as_object)
            .map(|tabs| {
                tabs.iter()
                    .filter_map(|(project, tab)| {
                        Some((project.clone(), ProjectTab::parse(tab.as_str()?)?))
                    })
                    .collect()
            })
            .unwrap_or_default();

        Self {
            history: vec![Location {
                view,
                selection,
                service: None,
            }],
            cursor: 0,
            project_tabs,
            settings_section: SettingsSection::default(),
        }
    }

    pub fn here(&self) -> &Location {
        &self.history[self.cursor]
    }

    pub fn view(&self) -> View {
        self.here().view
    }

    pub fn selection(&self) -> Option<&str> {
        self.here().selection.as_deref()
    }

    pub fn service(&self) -> Option<&str> {
        self.here().service.as_deref()
    }

    pub fn can_go_back(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.cursor + 1 < self.history.len()
    }

    pub fn project_tab(&self, project: &str) -> ProjectTab {
        self.project_tabs.get(project).copied().unwrap_or_default()
    }

    pub fn settings_section(&self) -> SettingsSection {
        self.settings_section
    }

    pub fn go_to(&mut self, view: View, cx: &mut Context<Self>) {
        let selection = self.here().selection.clone();

        self.move_to(
            Location {
                view,
                selection,
                service: None,
            },
            cx,
        );
    }

    pub fn select(&mut self, project: &str, cx: &mut Context<Self>) {
        self.move_to(
            Location {
                view: View::Project,
                selection: Some(project.to_owned()),
                service: None,
            },
            cx,
        );
    }

    pub fn open_service(&mut self, module: &str, cx: &mut Context<Self>) {
        let selection = self.here().selection.clone();

        self.move_to(
            Location {
                view: View::Services,
                selection,
                service: Some(module.to_owned()),
            },
            cx,
        );
    }

    pub fn open_settings(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
        self.settings_section = section;
        self.go_to(View::Settings, cx);
    }

    pub fn set_settings_section(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
        self.settings_section = section;
        cx.notify();
    }

    pub fn set_project_tab(&mut self, project: &str, tab: ProjectTab, cx: &mut Context<Self>) {
        self.project_tabs.insert(project.to_owned(), tab);
        self.persist(cx);
        cx.notify();
    }

    pub fn forget_project_tab(&mut self, project: &str, cx: &mut Context<Self>) {
        if self.project_tabs.remove(project).is_some() {
            self.persist(cx);
            cx.notify();
        }
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        if self.can_go_back() {
            self.cursor -= 1;
            self.persist(cx);
            self.tell(false, cx);
            cx.notify();
        }
    }

    pub fn forward(&mut self, cx: &mut Context<Self>) {
        if self.can_go_forward() {
            self.cursor += 1;
            self.persist(cx);
            self.tell(false, cx);
            cx.notify();
        }
    }

    /// A project gone from the registry leaves the history too, so "back" never lands on nothing.
    pub fn settle(&mut self, names: &[String], cx: &mut Context<Self>) {
        let here = self.here().clone();
        let selection = here
            .selection
            .clone()
            .filter(|selection| names.contains(selection))
            .or_else(|| names.first().cloned());
        let kept = self.history.iter().all(|location| location.within(names));

        if selection == here.selection && kept {
            return;
        }

        let mut history = Vec::with_capacity(self.history.len());
        let mut cursor = 0;

        for (index, location) in self.history.iter().enumerate() {
            if index == self.cursor {
                cursor = history.len();
                history.push(Location {
                    selection: selection.clone(),
                    ..location.clone()
                });
            } else if location.within(names) {
                history.push(location.clone());
            }
        }

        self.history = history;
        self.cursor = cursor;
        cx.notify();
    }

    /// Another server: back home, with no history to walk into the previous one's projects.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.history = vec![HOME];
        self.cursor = 0;
        self.persist(cx);
        cx.notify();
    }

    /// Browser-like: what was ahead is dropped, and moving where one already stands adds no entry.
    fn move_to(&mut self, next: Location, cx: &mut Context<Self>) {
        crate::runtime::crash::note_gesture(format!(
            "went to {}{}",
            next.view.slug(),
            next.selection
                .as_deref()
                .map(|project| format!(" ({project})"))
                .unwrap_or_default()
        ));

        if self.here().same_place(&next) {
            self.history[self.cursor] = next;
        } else {
            self.history.truncate(self.cursor + 1);
            self.history.push(next);
            self.cursor = self.history.len() - 1;
        }

        self.persist(cx);
        self.tell(true, cx);
        cx.notify();
    }

    fn tell(&self, anew: bool, cx: &mut Context<Self>) {
        cx.emit(Went {
            view: self.view(),
            anew,
        });
    }

    fn persist(&self, cx: &mut App) {
        let tabs: serde_json::Map<String, Value> = self
            .project_tabs
            .iter()
            .map(|(project, tab)| (project.clone(), json!(tab.slug())))
            .collect();

        remember(
            cx,
            [
                (VIEW_KEY, json!(self.view().slug())),
                (PROJECT_KEY, json!(self.selection())),
                (TABS_KEY, Value::Object(tabs)),
            ],
        );
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::memory::Memory;

    fn navigation(cx: &mut TestAppContext) -> Entity<Navigation> {
        cx.update(|cx| {
            cx.set_global(Memory::for_the_run());
            Navigation::init(cx);
            Navigation::get(cx)
        })
    }

    #[gpui::test]
    fn back_and_forward_walk_the_history_and_a_new_move_drops_what_was_ahead(
        cx: &mut TestAppContext,
    ) {
        let navigation = navigation(cx);

        navigation.update(cx, |navigation, cx| {
            navigation.select("intranet", cx);
            navigation.go_to(View::Services, cx);
            navigation.go_to(View::Services, cx);
            navigation.back(cx);

            assert_eq!(navigation.view(), View::Project);
            assert!(navigation.can_go_forward());

            navigation.go_to(View::Files, cx);

            assert!(!navigation.can_go_forward());
            assert_eq!(navigation.history.len(), 3);
        });
    }

    #[gpui::test]
    fn a_project_gone_from_the_registry_leaves_the_history(cx: &mut TestAppContext) {
        let navigation = navigation(cx);

        navigation.update(cx, |navigation, cx| {
            navigation.select("gone", cx);
            navigation.go_to(View::Dashboard, cx);
            navigation.select("kept", cx);
            navigation.settle(&["kept".to_owned()], cx);

            assert_eq!(navigation.selection(), Some("kept"));
            assert!(
                navigation
                    .history
                    .iter()
                    .all(|location| location.selection.as_deref() != Some("gone")
                        || location.view != View::Project)
            );
        });
    }

    #[gpui::test]
    fn the_view_and_tabs_come_back_but_never_a_half_filled_form(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Memory::for_the_run());
            remember(
                cx,
                [
                    (VIEW_KEY, json!("project-add")),
                    (PROJECT_KEY, json!("intranet")),
                    (TABS_KEY, json!({ "intranet": "logs", "old": "nonsense" })),
                ],
            );
            Navigation::init(cx);

            let navigation = Navigation::get(cx).read(cx);

            assert_eq!(navigation.view(), View::Dashboard);
            assert_eq!(navigation.selection(), Some("intranet"));
            assert_eq!(navigation.project_tab("intranet"), ProjectTab::Logs);
            assert_eq!(navigation.project_tab("old"), ProjectTab::Overview);
        });
    }
}
