use std::rc::Rc;

use contract::schema::ProbeResult;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Window, div, px,
};
use gpui_base::input::{InputAccessibility, InputEvent, InputState};
use ui::tokens::SPACE_SECTION;
use ui::{ActionBar, Button, ButtonVariant, EmptyState, IconName, StepFailure, WaitingNotice};

use super::category::category_section;
use super::resources::resources;
use super::search::search;
use super::selection::{by_category, matching, totals};
use super::store::Catalog;
use crate::i18n::{self, t};
use crate::views::install::duration::spoken;
use crate::views::scaffold::{Screen, refused};

/// A whole-thing gesture the embedding flow lays in the header, such as leaving the flow.
pub type Action = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

pub enum CatalogEvent {
    Configure,
}

/// What a preset's application would cost: the preset, its exclusive pick, the modules it would drop.
pub struct Replacing {
    pub preset: String,
    pub chosen: Option<String>,
    pub lost: Vec<String>,
}

/// The catalogue step: presets, search, the categories, and what the choice weighs against the machine.
pub struct CatalogScreen {
    pub(super) server: String,
    server_name: Option<SharedString>,
    pub(super) store: Entity<Catalog>,
    query: Entity<InputState>,
    action: Option<Action>,
    plain: bool,
    pub(super) asking: Option<String>,
    pub(super) choice: SharedString,
    pub(super) replacing: Option<Replacing>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<CatalogEvent> for CatalogScreen {}

/// Two columns of cards on a wide window, as Electron's `lg` breakpoint.
const WIDE: f32 = 1024.;

impl CatalogScreen {
    /// Loads unless this server's catalogue is already held: reloading would drop the selection made under it.
    pub fn new(
        server: &str,
        server_name: Option<SharedString>,
        installed: Vec<String>,
        probe: Option<ProbeResult>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let store = Catalog::get(cx);
        let words = &t(cx).catalog;
        let (placeholder, label) = (words.search_placeholder, words.search_label);
        let query = cx.new(|cx| {
            let mut query = InputState::new(window, cx)
                .placeholder(placeholder)
                .clean_on_escape();

            query.set_accessibility(InputAccessibility::new(None).with_label(Some(label.into())));
            query
        });

        if !store.read(cx).holds(server) {
            store.update(cx, |store, cx| store.load(server, installed, probe, cx));
        }

        let typed = store.read(cx).query.clone();

        query.update(cx, |query, cx| query.set_value(typed, window, cx));

        let subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.subscribe_in(&query, window, |screen, query, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let typed = query.read(cx).value().to_string();

                    screen
                        .store
                        .update(cx, |store, cx| store.set_query(typed, cx));
                }
            }),
        ];

        Self {
            server: server.to_owned(),
            server_name,
            store,
            query,
            action: None,
            plain: false,
            asking: None,
            choice: SharedString::default(),
            replacing: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn set_action(&mut self, action: Action) {
        self.action = Some(action);
    }

    /// Inside the onboarding's frame: the header sits on the page, with no band of its own.
    pub fn set_plain(&mut self) {
        self.plain = true;
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let store = self.store.clone();
        let catalog = store.read(cx);
        let words = &t(cx).catalog;

        if let Some(error) = catalog.catalog.as_ref().and_then(|load| load.refusal()) {
            let server = self.server.clone();
            let installed = catalog.installed.clone();
            let probe = catalog.probe.clone();
            let store = store.clone();

            return vec![
                StepFailure::new(
                    "catalog-failure",
                    refused("catalog-refused", error, cx).retry(
                        words.screen_reload,
                        move |_, cx| {
                            let (installed, probe) = (installed.clone(), probe.clone());

                            store.update(cx, |store, cx| store.load(&server, installed, probe, cx));
                        },
                    ),
                )
                .into_any_element(),
            ];
        }

        let Some(view) = catalog.view() else {
            return vec![
                WaitingNotice::new("catalog-waiting", words.screen_waiting_title)
                    .elapsed(spoken(cx))
                    .into_any_element(),
            ];
        };

        let searching = !catalog.query.trim().is_empty();
        let found = matching(&view.modules, &catalog.query);
        let groups = by_category(&found);
        let blocked = catalog.unreachable();
        let columns = if window.viewport_size().width >= px(WIDE) {
            2
        } else {
            1
        };
        let mut body = Vec::new();

        if !searching {
            body.extend(self.presets(cx));
        }

        body.push(search(&self.query, &catalog.query, found.len(), cx));

        if groups.is_empty() {
            let query = self.query.clone();

            body.push(
                EmptyState::new(i18n::fill(
                    words.search_empty_title,
                    &[("query", catalog.query.trim())],
                ))
                .icon(IconName::SearchX)
                .detail(words.search_empty_detail)
                .action(
                    Button::new("catalog-search-reset", words.search_clear).on_click(
                        move |_, window, cx| {
                            query.update(cx, |query, cx| query.set_value("", window, cx));
                        },
                    ),
                )
                .into_any_element(),
            );
        }

        for group in &groups {
            body.push(category_section(
                group,
                &catalog.selected,
                &blocked,
                columns,
                &store,
                cx,
            ));
        }

        body.push(resources(
            &totals(&view.modules, &catalog.selected),
            catalog.probe.as_ref(),
            &catalog.warnings(),
            cx,
        ));

        body
    }
}

impl Render for CatalogScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.catalog;
        let eyebrow = self
            .server_name
            .clone()
            .unwrap_or_else(|| words.screen_default_server.into());
        let body = self.body(window, cx);
        let ready = self.store.read(cx).view().is_some();
        let count = self.store.read(cx).selected.len();

        let mut screen = Screen::new("catalog", words.screen_title)
            .column()
            .eyebrow(eyebrow)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SPACE_SECTION))
                    .children(body),
            );

        if self.plain {
            screen = screen.plain();
        }

        if let Some(action) = &self.action {
            screen = screen.action(action(window, cx));
        }

        if ready {
            let configure = Button::new(
                "catalog-configure",
                i18n::locale(cx).plural(words.screen_configure, count),
            )
            .icon(IconName::ArrowRight)
            .variant(ButtonVariant::Inverse)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(CatalogEvent::Configure)));

            screen = screen.footer(ActionBar::new().child(configure));
        }

        div()
            .size_full()
            .child(screen)
            .children(self.preset_dialog(cx))
    }
}
