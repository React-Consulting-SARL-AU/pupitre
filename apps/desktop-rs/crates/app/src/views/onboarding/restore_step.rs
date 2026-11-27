//! Electron's `OnboardingRestoreScreen`: one of the organization's backups, the bucket, the passphrase.

use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString,
    Subscription, Window,
};
use gpui_base::input::{InputEvent, InputState};
use platform::PlatformBackup;
use ui::{
    ActionBar, Button, ButtonVariant, Field, FieldText, IconName, Inset, Panel, RadioGroup,
    RadioOption, Section, SkeletonRows, TextField, WaitingNotice,
};

use super::restoring::SetupPhase;
use super::store::Onboarding;
use crate::format::{dated, weight};
use crate::i18n::{fill, locale, t};
use crate::stores::load::Load;
use crate::views::backups::card::BackupCard;
use crate::views::backups::connection::BackupConnection;
use crate::views::backups::words::counts_label;
use crate::views::install::duration::spoken;
use crate::views::scaffold::{Screen, refused};

pub struct RestoreStep {
    pub server: String,
    server_name: SharedString,
    onboarding: Entity<Onboarding>,
    connection: Entity<BackupConnection>,
    card: Entity<BackupCard>,
    passphrase: Entity<InputState>,
    chosen: Option<String>,
    _observed: Vec<Subscription>,
}

impl RestoreStep {
    pub fn new(
        onboarding: Entity<Onboarding>,
        server: &str,
        server_name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let connection = BackupConnection::get(cx);
        let card = cx.new(|cx| BackupCard::for_server(server, cx));
        let passphrase = cx.new(|cx| InputState::new(window, cx).masked(true));

        Self {
            _observed: vec![
                cx.observe(&onboarding, |_, _, cx| cx.notify()),
                cx.observe(&connection, |_, _, cx| cx.notify()),
                cx.subscribe(&passphrase, |_, _, _: &InputEvent, cx| cx.notify()),
            ],
            server: server.to_owned(),
            server_name,
            onboarding,
            connection,
            card,
            passphrase,
            chosen: None,
        }
    }

    fn label(backup: &PlatformBackup, cx: &Context<Self>) -> String {
        let words = &t(cx).onboarding;
        let date = dated(locale(cx), &backup.declaration.created_at);
        let server = backup.server_name.as_str();

        match backup.declaration.name.as_deref() {
            Some(name) => fill(
                words.restore_backup_label_named,
                &[("date", &date), ("name", name), ("server", server)],
            ),
            None => fill(
                words.restore_backup_label,
                &[("date", &date), ("server", server)],
            ),
        }
    }

    fn backups(
        &self,
        listed: &[PlatformBackup],
        picked: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let picked = picked?;
        let words = &t(cx).onboarding;
        let locale = locale(cx);
        let group = listed.iter().fold(
            RadioGroup::new("restore-backup", words.restore_backups, picked.to_owned()),
            |group, backup| {
                let declaration = &backup.declaration;

                group.option(
                    RadioOption::new(declaration.id.clone(), Self::label(backup, cx)).detail(
                        format!(
                            "{} · {}",
                            weight(locale, declaration.bytes),
                            counts_label(locale, &declaration.counts)
                        ),
                    ),
                )
            },
        );

        Some(
            Panel::new()
                .inset(Inset::Sm)
                .child(
                    group.on_change(cx.listener(|step, picked: &SharedString, _, cx| {
                        step.chosen = Some(picked.to_string());
                        cx.notify();
                    })),
                )
                .into_any_element(),
        )
    }
}

impl Render for RestoreStep {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.onboarding;
        let restore = &self.onboarding.read(cx).restore;
        let listed = restore.backups.ready().cloned().unwrap_or_default();
        let picked = self
            .chosen
            .clone()
            .or_else(|| listed.first().map(|backup| backup.declaration.id.clone()));
        let running = restore.setup == SetupPhase::Running;
        let failed = match &restore.setup {
            SetupPhase::Failed(error) => Some(error.clone()),
            _ => None,
        };
        let reading = matches!(restore.backups, Load::Loading);
        let list_refusal = match &restore.backups {
            Load::Refused(error) => Some(error.clone()),
            _ => None,
        };
        let connected = self.connection.read(cx).view().is_some();
        let typed = self.passphrase.read(cx).value().trim().to_owned();
        let note = if !connected {
            Some(words.restore_needs_connection)
        } else if typed.is_empty() {
            Some(words.restore_needs_passphrase)
        } else {
            None
        };

        let skip = self.onboarding.clone();
        let start = {
            let (onboarding, passphrase, picked) = (
                self.onboarding.clone(),
                self.passphrase.clone(),
                picked.clone(),
            );

            Button::new("onboarding-restore-start", words.restore_start)
                .icon(IconName::ArchiveRestore)
                .variant(ButtonVariant::Inverse)
                .loading(running)
                .disabled(picked.is_none() || !connected || typed.is_empty())
                .on_click(move |_, _, cx| {
                    let Some(backup) = picked.clone() else {
                        return;
                    };
                    let typed = passphrase.read(cx).value().to_string();

                    onboarding.update(cx, |onboarding, cx| {
                        onboarding.restore_from(backup, typed, cx)
                    });
                })
        };
        let mut bar = ActionBar::new()
            .child(
                Button::new("onboarding-restore-skip", words.restore_skip)
                    .variant(ButtonVariant::Discreet)
                    .disabled(running)
                    .on_click(move |_, _, cx| {
                        skip.update(cx, |onboarding, cx| onboarding.skip_restore(cx))
                    }),
            )
            .child(start);

        if let Some(note) = note {
            bar = bar.note(note);
        }

        let mut list = Section::new(words.restore_backups);

        if reading {
            list = list.child(SkeletonRows::new(
                "onboarding-restore-reading",
                words.restore_backups,
                3,
            ));
        }

        if let Some(error) = list_refusal {
            let again = self.onboarding.clone();

            list = list.child(
                refused("onboarding-restore-list-refused", &error, cx).retry(
                    strings.common.retry,
                    move |_, cx| {
                        again.update(cx, |onboarding, cx| onboarding.list_backups(cx));
                    },
                ),
            );
        }

        list = list.children(self.backups(&listed, picked.as_deref(), cx));

        let bucket = (!connected).then(|| {
            Section::new(strings.connections.backup.title)
                .child(Panel::new().inset(Inset::Lg).child(self.card.clone()))
        });
        let passphrase = Section::new(strings.backups.passphrase_label).child(
            Panel::new().inset(Inset::Lg).child(
                Field::new(
                    strings.backups.passphrase_label,
                    TextField::line(&self.passphrase).text(FieldText::Prose),
                )
                .help(words.restore_passphrase_help),
            ),
        );
        let waiting = running.then(|| {
            WaitingNotice::new("onboarding-restore-running", words.restore_running)
                .elapsed(spoken(cx))
        });
        let refusal = failed.map(|error| refused("onboarding-restore-refused", &error, cx));

        Screen::new("onboarding-restore", words.restore_title)
            .column()
            .plain()
            .eyebrow(self.server_name.clone())
            .footer(bar)
            .child(list)
            .children(bucket)
            .child(passphrase)
            .children(waiting)
            .children(refusal)
    }
}
