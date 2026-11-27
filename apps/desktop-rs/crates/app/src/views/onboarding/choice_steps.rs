use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, SharedString, Subscription, Window,
};

use super::machine::{Event, Step};
use super::store::Onboarding;
use crate::i18n::{fill, t};
use crate::views::catalog::screen::{CatalogEvent, CatalogScreen};
use crate::views::catalog::store::Catalog;
use crate::views::config::screen::{ConfigEvent, ConfigScreen};
use crate::views::install::screen::{InstallEvent, InstallScreen};

/// The catalogue, its configuration and the install of one server, inside the onboarding's frame.
pub struct ChoiceSteps {
    pub server: String,
    onboarding: Entity<Onboarding>,
    catalog: Entity<CatalogScreen>,
    config: Entity<ConfigScreen>,
    install: Entity<InstallScreen>,
    asked: Option<Option<Vec<String>>>,
    _subscriptions: Vec<Subscription>,
}

impl ChoiceSteps {
    pub fn new(
        onboarding: Entity<Onboarding>,
        server: &str,
        server_name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let probe = onboarding.read(cx).probes.get(server).cloned();
        let installed = probe
            .as_ref()
            .map(|probe| probe.installed_modules.clone())
            .unwrap_or_default();

        let name = Some(server_name.clone());
        let catalog = cx.new(|cx| {
            let mut screen = CatalogScreen::new(server, name.clone(), installed, probe, window, cx);

            screen.set_plain();
            screen
        });
        let config = cx.new(|cx| {
            let mut screen = ConfigScreen::new(name.clone(), cx);

            screen.set_back(false);
            screen.set_plain();
            screen
        });
        let install = cx.new(|cx| {
            let mut screen = InstallScreen::new(server, name, cx);

            screen.replay_through_caller();
            screen.set_plain();
            screen
        });

        let subscriptions = vec![
            cx.subscribe(&catalog, |steps, _, event: &CatalogEvent, cx| match event {
                CatalogEvent::Configure => steps
                    .onboarding
                    .update(cx, |onboarding, cx| onboarding.send(Event::Chosen, cx)),
            }),
            cx.subscribe(&config, |steps, _, event: &ConfigEvent, cx| match event {
                ConfigEvent::Install => steps.configured(cx),
                ConfigEvent::Back => {}
            }),
            cx.subscribe(&install, |steps, _, event: &InstallEvent, cx| match event {
                InstallEvent::Continue => steps
                    .onboarding
                    .update(cx, |onboarding, cx| onboarding.send(Event::Installed, cx)),
                InstallEvent::Replay(module) => {
                    let module = module.clone();

                    steps
                        .onboarding
                        .update(cx, |onboarding, cx| onboarding.replay(&module, cx));
                }
            }),
            cx.observe(&onboarding, |_, _, cx| cx.notify()),
        ];

        Self {
            server: server.to_owned(),
            onboarding,
            catalog,
            config,
            install,
            asked: None,
            _subscriptions: subscriptions,
        }
    }

    fn configured(&mut self, cx: &mut Context<Self>) {
        let replaying = self.onboarding.read(cx).machine.replaying.clone();

        self.onboarding
            .update(cx, |onboarding, cx| match replaying {
                Some(module) => onboarding.confirm_replay(&module, cx),
                None => onboarding.configured(cx),
            });
    }

    /// The step on screen; the configuration asks only a replayed or a resumed module when there is one.
    pub fn shown(&mut self, step: Step, cx: &mut Context<Self>) -> AnyElement {
        let machine = self.onboarding.read(cx).machine.clone();
        let words = &t(cx).onboarding;

        match step {
            Step::Catalog => self.catalog.clone().into_any_element(),
            Step::Config => {
                let catalog = Catalog::get(cx);
                let catalog = catalog.read(cx);
                let (only, label, notice) = match (&machine.replaying, machine.remaining.is_empty())
                {
                    (Some(module), _) => (
                        Some(vec![module.clone()]),
                        Some(words.config_replay_submit),
                        Some(fill(
                            words.replay_notice,
                            &[("name", &catalog.name_of(module))],
                        )),
                    ),
                    (None, false) => {
                        let names: Vec<String> = machine
                            .remaining
                            .iter()
                            .map(|module| catalog.name_of(module))
                            .collect();

                        (
                            Some(machine.remaining.clone()),
                            Some(words.config_resume_submit),
                            Some(fill(words.resume_notice, &[("modules", &names.join(", "))])),
                        )
                    }
                    (None, true) => (None, None, None),
                };

                // Setting the modules reopens the first one: only a change of them may do it.
                if self.asked.as_ref() != Some(&only) {
                    self.asked = Some(only.clone());
                    self.config.update(cx, |config, _| {
                        config.set_only(only);
                        config.set_notice(notice.map(SharedString::from));

                        if let Some(label) = label {
                            config.set_submit_label(label);
                        }
                    });
                }

                self.config.clone().into_any_element()
            }
            _ => {
                let wanted = machine.remaining.clone();

                self.install.update(cx, |install, _| {
                    if !wanted.is_empty() {
                        install.set_wanted(wanted);
                    }
                });

                self.install.clone().into_any_element()
            }
        }
    }
}
