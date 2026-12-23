use gpui::{AnyElement, App, Entity, IntoElement, ParentElement};
use ui::{ActiveTheme, IconName, Tab, TabBar};

use crate::i18n::t;
use crate::views::services::store::ServicesStore;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceTab {
    Overview,
    Configuration,
    Database,
    Routes,
    Logs,
}

impl ServiceTab {
    pub fn slug(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Configuration => "configuration",
            Self::Database => "database",
            Self::Routes => "routes",
            Self::Logs => "logs",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Overview => IconName::LayoutGrid,
            Self::Configuration => IconName::Settings2,
            Self::Database => IconName::Database,
            Self::Routes => IconName::Route,
            Self::Logs => IconName::ScrollText,
        }
    }
}

/// The tab on screen: the one picked if it has something to show, else the first that does.
pub fn current(shown: &[ServiceTab], picked: ServiceTab) -> ServiceTab {
    if shown.contains(&picked) {
        picked
    } else {
        shown.first().copied().unwrap_or(ServiceTab::Overview)
    }
}

pub fn tab_bar(
    shown: &[ServiceTab],
    current: ServiceTab,
    store: &Entity<ServicesStore>,
    cx: &App,
) -> AnyElement {
    let strings = t(cx);
    let words = &strings.services;
    let mut bar = TabBar::new("service-tabs", words.tabs)
        .backdrop(cx.theme().colors.surface)
        .arrow_labels(strings.common.tabs_previous, strings.common.tabs_next);

    if let Some(rank) = shown.iter().position(|tab| *tab == current) {
        bar = bar.selected(rank);
    }

    for &tab in shown {
        let label = match tab {
            ServiceTab::Overview => words.tab_overview,
            ServiceTab::Configuration => words.config_title,
            ServiceTab::Database => words.databases_title,
            ServiceTab::Routes => words.routes_title,
            ServiceTab::Logs => words.journal_title,
        };
        let picker = store.clone();

        bar = bar.child(
            Tab::new(
                gpui::ElementId::Name(format!("service-tab-{}", tab.slug()).into()),
                label,
            )
            .icon(tab.icon())
            .selected(tab == current)
            .on_click(move |_, _, cx| picker.update(cx, |store, cx| store.set_tab(tab, cx))),
        );
    }

    bar.into_any_element()
}
