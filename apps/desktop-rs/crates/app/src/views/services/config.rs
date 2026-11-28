use gpui::{AnyElement, App, Entity, IntoElement, ParentElement, div};
use ui::{Button, ButtonSize, Callout, CalloutTone, IconName, Section};

use crate::i18n::{fill, t};
use crate::stores::navigation::{Navigation, View};
use crate::views::backups::restore_view::progress;
use crate::views::catalog::manifest::Module;
use crate::views::install::managed::BACKUP_MODULE;
use crate::views::install::status::Wording;
use crate::views::install::store::InstallState;
use crate::views::scaffold::refused;
use crate::views::services::store::ServicesStore;

/// What an Apply came to: the server's steps while it works, then its verdict.
fn outcome(store: &Entity<ServicesStore>, name: &str, cx: &App) -> Vec<AnyElement> {
    let Some((draft, _)) = store.read(cx).configuring() else {
        return Vec::new();
    };
    let words = &t(cx).services;
    let run = draft.read(cx).run().read(cx);
    let name_of = |id: &str| id.to_owned();
    let mut shown = Vec::new();

    if !run.modules.is_empty() && !matches!(run.state, InstallState::Idle) {
        shown.push(progress(&run.modules, Wording::Install, &name_of, cx));
    }

    match &run.state {
        InstallState::Done { result, .. } if result.failed.is_empty() => shown.push(
            Callout::new(CalloutTone::Ok, fill(words.config_done, &[("name", name)]))
                .into_any_element(),
        ),
        InstallState::Done { .. } => shown.push(
            Callout::new(
                CalloutTone::Warn,
                fill(words.config_failed, &[("name", name)]),
            )
            .into_any_element(),
        ),
        InstallState::Failed { error, .. } => {
            shown.push(refused("service-config-refused", error, cx).into_any_element());
        }
        InstallState::Idle | InstallState::Running => {}
    }

    shown
}

/// Electron's `ServiceConfig`: the service's own fields, or a word that the backups are set elsewhere.
pub fn config(
    module: &str,
    name: &str,
    manifest: Option<&Module>,
    configured: bool,
    store: &Entity<ServicesStore>,
    cx: &App,
) -> Option<AnyElement> {
    let words = &t(cx).services;

    if module == BACKUP_MODULE {
        return Some(
            Callout::new(CalloutTone::Info, words.backups_elsewhere)
                .action(
                    Button::new("service-backups-open", words.backups_open)
                        .icon(IconName::HardDriveUpload)
                        .size(ButtonSize::Sm)
                        .on_click(|_, _, cx| {
                            Navigation::get(cx)
                                .update(cx, |navigation, cx| navigation.go_to(View::Backups, cx));
                        }),
                )
                .into_any_element(),
        );
    }

    let manifest = manifest?;
    let asks = manifest.fields.iter().any(|field| !field.managed) || manifest.connection.is_some();
    let (_, form) = store.read(cx).configuring()?;

    if !asks {
        return None;
    }

    let unconfigured =
        (!configured).then(|| Callout::new(CalloutTone::Warn, words.config_unconfigured));

    Some(
        Section::new(words.config_title)
            .children(unconfigured)
            .child(div().child(form.clone()))
            .children(outcome(store, name, cx))
            .into_any_element(),
    )
}
