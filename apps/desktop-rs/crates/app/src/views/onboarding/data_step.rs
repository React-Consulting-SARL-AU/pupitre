//! Electron's `OnboardingDataScreen`: the parts of the taken backup brought back, then the projects started.

use std::collections::BTreeSet;

use agent_client::CallError;
use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window, div,
};
use gpui_base::input::{InputEvent, InputState};
use ui::{
    ActionBar, Button, ButtonVariant, CheckLine, Field, FieldText, IconName, Inset, Panel, Section,
    TextField, WaitingNotice,
};

use super::restoring::DataPhase;
use super::store::Onboarding;
use crate::i18n::{locale, t};
use crate::views::backups::restore_flow::PASSPHRASE_NEEDED;
use crate::views::backups::restore_view::{progress, restore_result};
use crate::views::backups::words::{part_key, part_label};
use crate::views::install::duration::spoken;
use crate::views::install::status::Wording;
use crate::views::scaffold::{Screen, refused};

fn asks_passphrase(error: &CallError) -> bool {
    matches!(error, CallError::Agent(error) if error.code == PASSPHRASE_NEEDED)
}

pub struct DataStep {
    pub server: String,
    server_name: SharedString,
    onboarding: Entity<Onboarding>,
    passphrase: Entity<InputState>,
    unticked: BTreeSet<String>,
    _observed: Vec<Subscription>,
}

impl DataStep {
    pub fn new(
        onboarding: Entity<Onboarding>,
        server: &str,
        server_name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let passphrase = cx.new(|cx| InputState::new(window, cx).masked(true));

        Self {
            _observed: vec![
                cx.observe(&onboarding, |_, _, cx| cx.notify()),
                cx.subscribe(&passphrase, |_, _, _: &InputEvent, cx| cx.notify()),
            ],
            server: server.to_owned(),
            server_name,
            onboarding,
            passphrase,
            unticked: BTreeSet::new(),
        }
    }
}

impl Render for DataStep {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.onboarding;
        let onboarding = self.onboarding.read(cx);
        let restore = &onboarding.restore;
        let parts = restore
            .restored
            .as_ref()
            .map(|restored| restored.parts.clone())
            .unwrap_or_default();
        let chosen: Vec<String> = onboarding
            .part_keys()
            .into_iter()
            .filter(|key| !self.unticked.contains(key))
            .collect();
        let running = restore.data == DataPhase::Running;
        let done = matches!(restore.data, DataPhase::Done(_));
        let asks = matches!(&restore.data, DataPhase::Failed(error) if asks_passphrase(error));
        let typed = self.passphrase.read(cx).value().to_string();
        let steps = restore.steps.clone();
        let data = restore.data.clone();

        let bar = if done {
            let next = self.onboarding.clone();

            ActionBar::new().child(
                Button::new("onboarding-data-continue", words.data_continue)
                    .icon(IconName::ArrowRight)
                    .variant(ButtonVariant::Inverse)
                    .on_click(move |_, _, cx| {
                        next.update(cx, |onboarding, cx| onboarding.data_restored(cx))
                    }),
            )
        } else {
            let skip = self.onboarding.clone();
            let bring = self.onboarding.clone();
            let picked = chosen.clone();
            let passphrase = self.passphrase.clone();

            ActionBar::new()
                .child(
                    Button::new("onboarding-data-skip", words.data_skip)
                        .variant(ButtonVariant::Discreet)
                        .disabled(running)
                        .on_click(move |_, _, cx| {
                            skip.update(cx, |onboarding, cx| onboarding.skip_data(cx))
                        }),
                )
                .child(
                    Button::new(
                        "onboarding-data-start",
                        locale(cx).plural(words.data_start, chosen.len()),
                    )
                    .icon(IconName::DatabaseBackup)
                    .variant(ButtonVariant::Inverse)
                    .loading(running)
                    .disabled(chosen.is_empty() || (asks && typed.is_empty()))
                    .on_click(move |_, _, cx| {
                        let typed = asks.then(|| passphrase.read(cx).value().to_string());
                        let parts = picked.clone();

                        bring.update(cx, |onboarding, cx| onboarding.bring_data(parts, typed, cx));
                    }),
                )
        };

        let choice =
            (!done).then(|| {
                Section::new(words.data_parts).child(
                    Panel::new()
                        .inset(Inset::Lg)
                        .child(div().flex().flex_col().gap_2().children(parts.iter().map(
                            |part| {
                                let key = part_key(part).to_owned();
                                let ticked = !self.unticked.contains(&key);
                                let step = cx.entity().downgrade();

                                CheckLine::new(
                                    format!("restore-part-{key}"),
                                    part_label(locale(cx), part),
                                    ticked,
                                )
                                .disabled(running)
                                .on_change(move |next, _, cx| {
                                    let _ = step.update(cx, |step, cx| {
                                        if next {
                                            step.unticked.remove(&key);
                                        } else {
                                            step.unticked.insert(key.clone());
                                        }

                                        cx.notify();
                                    });
                                })
                            },
                        ))),
                )
            });
        let passphrase = asks.then(|| {
            Panel::new().inset(Inset::Lg).child(
                Field::new(
                    strings.backups.passphrase_label,
                    TextField::line(&self.passphrase).text(FieldText::Prose),
                )
                .help(words.data_passphrase_help),
            )
        });
        let waiting = running.then(|| {
            WaitingNotice::new("onboarding-data-running", words.data_running).elapsed(spoken(cx))
        });
        let refusal = match &data {
            DataPhase::Failed(error) if !asks => {
                Some(refused("onboarding-data-refused", error, cx))
            }
            _ => None,
        };
        let result = match &data {
            DataPhase::Done(result) => restore_result(result, words.data_done.to_owned(), cx),
            _ => Vec::new(),
        };
        let backups = strings.backups.title;
        let progress = (!steps.is_empty())
            .then(|| progress(&steps, Wording::Restore, &|_| backups.to_owned(), cx));

        Screen::new("onboarding-data", words.data_title)
            .column()
            .plain()
            .eyebrow(self.server_name.clone())
            .footer(bar)
            .children(choice)
            .children(passphrase)
            .children(waiting)
            .children(refusal)
            .children(result)
            .children(progress)
    }
}
