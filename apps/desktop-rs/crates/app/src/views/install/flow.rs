use std::rc::Rc;

use gpui::{
    AppContext, Context, Entity, EventEmitter, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, Window, div,
};
use serde_json::{Map, Value, json};
use ui::{Button, ButtonVariant, Flush, IconName};

use super::screen::{InstallEvent, InstallScreen};
use super::store::Install;
use crate::views::catalog::screen::{Action, CatalogEvent, CatalogScreen};
use crate::views::catalog::store::Catalog;
use crate::views::config::screen::{ConfigEvent, ConfigScreen};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Catalog,
    Config,
    Install,
}

pub enum AddFlowEvent {
    Done,
}

/// The words the services screen gives the flow: leaving it, adding, and asking a secret again.
pub struct AddLabels {
    pub quit: SharedString,
    pub submit: SharedString,
    pub replay: SharedString,
}

/// Electron's `ServicesAddFlow`: the catalogue, its configuration, then the install, on one server.
pub struct AddFlow {
    server: String,
    labels: AddLabels,
    pub step: Step,
    /// A module that carried a secret, asked again before its replay: the vault was emptied after the run.
    replaying: Option<String>,
    catalog: Entity<CatalogScreen>,
    config: Entity<ConfigScreen>,
    install: Entity<InstallScreen>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<AddFlowEvent> for AddFlow {}

impl AddFlow {
    /// `installed` is frozen at entry: the polled snapshot hands a new list every few seconds.
    pub fn new(
        server: &str,
        server_name: Option<SharedString>,
        installed: Vec<String>,
        labels: AddLabels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Install::get(cx).update(cx, |install, cx| install.reset(cx));
        Catalog::get(cx).update(cx, |catalog, cx| {
            catalog.load(server, installed.clone(), None, cx)
        });

        let flow = cx.entity().downgrade();
        let quit_label = labels.quit.clone();
        let quit: Action = Rc::new(move |_, _| {
            let flow = flow.clone();

            Button::new("services-add-quit", quit_label.clone())
                .icon(IconName::X)
                .variant(ButtonVariant::Discreet)
                .flush(Flush::End)
                .on_click(move |_, _, cx| {
                    let _ = flow.update(cx, |_, cx| cx.emit(AddFlowEvent::Done));
                })
                .into_any_element()
        });

        let name = server_name.clone();
        let catalog = cx.new(|cx| {
            let mut screen = CatalogScreen::new(server, name, installed, None, window, cx);

            screen.set_action(quit.clone());
            screen
        });
        let name = server_name.clone();
        let submit = labels.submit.clone();
        let config = cx.new(|cx| {
            let mut screen = ConfigScreen::new(name, cx);

            screen.set_action(quit.clone());
            screen.set_submit_label(submit);
            screen
        });
        let install = cx.new(|cx| {
            let mut screen = InstallScreen::new(server, server_name, cx);

            screen.set_action(quit.clone());
            screen.replay_through_caller();
            screen
        });

        let subscriptions = vec![
            cx.subscribe(&catalog, |flow, _, event: &CatalogEvent, cx| match event {
                CatalogEvent::Configure => flow.go(Step::Config, cx),
            }),
            cx.subscribe(&config, |flow, _, event: &ConfigEvent, cx| match event {
                ConfigEvent::Back => flow.go(Step::Catalog, cx),
                ConfigEvent::Install => flow.install(cx),
            }),
            cx.subscribe(&install, |flow, _, event: &InstallEvent, cx| match event {
                InstallEvent::Continue => cx.emit(AddFlowEvent::Done),
                InstallEvent::Replay(module) => flow.replay(module, cx),
            }),
        ];

        Self {
            server: server.to_owned(),
            labels,
            step: Step::Catalog,
            replaying: None,
            catalog,
            config,
            install,
            _subscriptions: subscriptions,
        }
    }

    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        self.step = step;
        cx.notify();
    }

    fn config_of(module: &str, cx: &mut Context<Self>) -> Map<String, Value> {
        let config = Catalog::get(cx).read(cx).config();
        let values = config.get(module).cloned().unwrap_or_else(|| json!({}));

        Map::from_iter([(module.to_owned(), values)])
    }

    fn install(&mut self, cx: &mut Context<Self>) {
        let server = self.server.clone();
        let install = Install::get(cx);

        self.go(Step::Install, cx);

        let Some(module) = self.replaying.take() else {
            install.update(cx, |install, cx| install.start_chosen(&server, cx));
            return;
        };

        let submit = self.labels.submit.clone();

        self.config.update(cx, |config, _| {
            config.set_only(None);
            config.set_back(true);
            config.set_submit_label(submit);
        });

        let config = Self::config_of(&module, cx);

        install.update(cx, |install, cx| {
            install.replay(&server, &module, Some(config), cx)
        });
    }

    fn replay(&mut self, module: &str, cx: &mut Context<Self>) {
        let carries = Catalog::get(cx)
            .read(cx)
            .module(module)
            .is_some_and(|manifest| manifest.carries_secret());

        if carries {
            let replay = self.labels.replay.clone();

            self.replaying = Some(module.to_owned());
            self.config.update(cx, |config, _| {
                config.set_only(Some(vec![module.to_owned()]));
                config.set_back(false);
                config.set_submit_label(replay);
            });
            self.go(Step::Config, cx);
            return;
        }

        let server = self.server.clone();
        let config = Self::config_of(module, cx);

        Install::get(cx).update(cx, |install, cx| {
            install.replay(&server, module, Some(config), cx)
        });
    }
}

impl Render for AddFlow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let shown = match self.step {
            Step::Catalog => self.catalog.clone().into_any_element(),
            Step::Config => self.config.clone().into_any_element(),
            Step::Install => self.install.clone().into_any_element(),
        };

        div().size_full().child(shown)
    }
}
