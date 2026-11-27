use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Window, div, px,
};
use ui::tokens::SPACE_SECTION;
use ui::{
    ActionBar, Button, ButtonVariant, Callout, CalloutTone, IconName, LiveDuration, Panel,
    StepFailure, Tone,
};

use super::duration::{human_ms, spoken};
use super::journal::journal;
use super::module_row::module_row;
use super::report::report;
use super::status::Wording;
use super::store::{Install, InstallState};
use crate::i18n::{self, fill, t};
use crate::views::catalog::screen::Action;
use crate::views::catalog::store::Catalog;
use crate::views::scaffold::{Screen, refused};

pub enum InstallEvent {
    Continue,
    /// Only when the embedding flow replays itself: a module that carried a secret must be asked again.
    Replay(String),
}

/// The install step: each module's live steps, the journal, then the verdict and what to do with it.
pub struct InstallScreen {
    server: String,
    server_name: Option<SharedString>,
    /// Overrides the catalogue's selection: a resumed onboarding installs only what the machine still lacks.
    wanted: Option<Vec<String>>,
    replays_through_caller: bool,
    replaying: Option<String>,
    action: Option<Action>,
    plain: bool,
    store: Entity<Install>,
    catalog: Entity<Catalog>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<InstallEvent> for InstallScreen {}

impl InstallScreen {
    pub fn new(server: &str, server_name: Option<SharedString>, cx: &mut Context<Self>) -> Self {
        let store = Install::get(cx);
        let catalog = Catalog::get(cx);
        let subscriptions = vec![
            cx.observe(&store, |screen, store, cx| {
                if !store.read(cx).working() {
                    screen.replaying = None;
                }

                cx.notify();
            }),
            cx.observe(&catalog, |_, _, cx| cx.notify()),
        ];

        Self {
            server: server.to_owned(),
            server_name,
            wanted: None,
            replays_through_caller: false,
            replaying: None,
            action: None,
            plain: false,
            store,
            catalog,
            _subscriptions: subscriptions,
        }
    }

    pub fn set_wanted(&mut self, modules: Vec<String>) {
        self.wanted = Some(modules);
    }

    pub fn replay_through_caller(&mut self) {
        self.replays_through_caller = true;
    }

    pub fn set_action(&mut self, action: Action) {
        self.action = Some(action);
    }

    /// Inside the onboarding's frame: the header sits on the page, with no band of its own.
    pub fn set_plain(&mut self) {
        self.plain = true;
    }

    fn asked(&self, cx: &App) -> Vec<String> {
        self.wanted
            .clone()
            .unwrap_or_else(|| self.catalog.read(cx).selected.clone())
    }

    /// Resumed or empty, the run is read back from the machine rather than started again.
    fn rereads_report(&self, cx: &App) -> bool {
        self.store.read(cx).touched() || self.asked(cx).is_empty()
    }

    fn retry(&mut self, cx: &mut Context<Self>) {
        let server = self.server.clone();

        if self.rereads_report(cx) {
            self.store.update(cx, |store, cx| store.follow(&server, cx));
            return;
        }

        let asked = self.asked(cx);
        let (config, defer) = self.catalog.read_with(cx, |catalog, _| {
            let defer = catalog
                .deferred
                .iter()
                .filter(|one| asked.contains(one))
                .cloned()
                .collect();

            (catalog.config(), defer)
        });

        self.store.update(cx, |store, cx| {
            store.start(&server, asked, config, defer, cx)
        });
    }

    fn replay(&mut self, module: &str, cx: &mut Context<Self>) {
        self.replaying = Some(module.to_owned());

        if self.replays_through_caller {
            cx.emit(InstallEvent::Replay(module.to_owned()));
            return;
        }

        let server = self.server.clone();

        self.store
            .update(cx, |store, cx| store.replay(&server, module, None, cx));
    }

    fn replay_all(&mut self, cx: &mut Context<Self>) {
        let server = self.server.clone();

        self.replaying = Some("*".to_owned());
        self.store
            .update(cx, |store, cx| store.replay_failed(&server, cx));
    }

    fn name_of(&self, module: &str, cx: &App) -> String {
        self.catalog.read(cx).name_of(module)
    }

    fn bar(&self, cx: &mut Context<Self>) -> Option<ActionBar> {
        let InstallState::Done { server, result } = &self.store.read(cx).state else {
            return None;
        };

        if *server != self.server {
            return None;
        }

        let words = &t(cx).install;
        let catalog = self.catalog.read(cx);
        let blocking: Vec<String> = result
            .failed
            .iter()
            .filter(|id| catalog.module(id).is_some_and(|module| module.mandatory))
            .map(|id| catalog.name_of(id))
            .collect();
        let none_carried_secret = result.failed.iter().all(|id| {
            !catalog
                .module(id)
                .is_some_and(|module| module.carries_secret())
        });
        let blocked = !blocking.is_empty();
        let note = if blocked {
            Some(fill(words.blocking, &[("names", &blocking.join(", "))]))
        } else if !result.failed.is_empty() {
            Some(i18n::locale(cx).plural(words.left_failed, result.failed.len()))
        } else {
            None
        };
        let mut bar = ActionBar::new().tone(if blocked { Tone::Danger } else { Tone::Neutral });

        if let Some(note) = note.clone() {
            bar = bar.note(note);
        }

        if none_carried_secret && result.failed.len() > 1 {
            bar = bar.child(
                Button::new(
                    "install-replay-all",
                    fill(
                        words.replay_all,
                        &[("count", &result.failed.len().to_string())],
                    ),
                )
                .icon(IconName::RotateCcw)
                .loading(self.replaying.as_deref() == Some("*"))
                .on_click(cx.listener(|screen, _, _, cx| screen.replay_all(cx))),
            );
        }

        let mut next = Button::new("install-continue", words.continue_)
            .icon(IconName::ArrowRight)
            .variant(ButtonVariant::Inverse)
            .disabled(blocked)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(InstallEvent::Continue)));

        if let Some(note) = note.filter(|_| blocked) {
            next = next.hint(note);
        }

        Some(bar.child(next))
    }

    /// While the run works, its wait counts live, which also redraws the rows' own clocks.
    fn description(&self, cx: &App) -> Option<AnyElement> {
        let store = self.store.read(cx);
        let (done, total) = store.counts();

        if total == 0 {
            return None;
        }

        let locale = i18n::locale(cx);
        let progress = fill(
            &locale.plural(t(cx).install.progress, done),
            &[("total", &total.to_string())],
        );
        let spent = store.elapsed();

        Some(if store.working() {
            div()
                .flex()
                .flex_wrap()
                .child(format!("{progress} · "))
                .child(LiveDuration::new("install-elapsed", spoken(cx)))
                .into_any_element()
        } else if spent > 0 {
            format!("{progress} · {}", human_ms(locale, spent)).into_any_element()
        } else {
            progress.into_any_element()
        })
    }
}

impl Render for InstallScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let words = &t(cx).install;
        let now = Instant::now();
        let store = self.store.read(cx);
        let mut body: Vec<AnyElement> = Vec::new();

        if let InstallState::Failed { server, error } = &store.state
            && *server == self.server
        {
            let label = if self.rereads_report(cx) {
                words.reread_report
            } else {
                words.retry
            };
            let screen = cx.entity();

            body.push(
                StepFailure::new(
                    "install-failure",
                    refused("install-refused", error, cx).retry(label, move |_, cx| {
                        screen.update(cx, |screen, cx| screen.retry(cx))
                    }),
                )
                .into_any_element(),
            );

            if store.secrets_dropped {
                body.push(
                    Callout::new(CalloutTone::Warn, words.secrets_dropped).into_any_element(),
                );
            }
        }

        if !store.modules.is_empty() {
            let rows = store.modules.iter().map(|module| {
                module_row(
                    module,
                    &self.name_of(&module.id, cx),
                    Wording::Install,
                    now,
                    cx,
                )
            });

            body.push(Panel::new().list().children(rows).into_any_element());
        }

        body.extend(journal(&store.log, cx));

        if let InstallState::Done { server, result } = &store.state
            && *server == self.server
        {
            let screen = cx.entity().downgrade();
            let catalog = self.catalog.read(cx);
            let name_of = |id: &str| catalog.name_of(id);

            body.push(report(
                result,
                &store.modules,
                &name_of,
                self.replaying.as_deref(),
                Rc::new(move |module, _, cx| {
                    let _ = screen.update(cx, |screen, cx| screen.replay(module, cx));
                }),
                cx,
            ));
        }

        let eyebrow = self
            .server_name
            .clone()
            .unwrap_or_else(|| words.this_server.into());
        let mut screen = Screen::new("install", words.title)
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

        if let Some(description) = self.description(cx) {
            screen = screen.description(description);
        }

        if let Some(action) = &self.action {
            screen = screen.action(action(window, cx));
        }

        if let Some(bar) = self.bar(cx) {
            screen = screen.footer(bar);
        }

        screen
    }
}
