use gpui::{AnyElement, App, Entity, IntoElement, ParentElement, Styled, Window, div};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonVariant, Callout, CalloutTone, Dialog, IconName, TypeExt,
    WaitingLine,
};

use crate::i18n::{Strings, fill, t};
use crate::stores::navigation::{Navigation, View};
use crate::views::catalog::manifest::Module;
use crate::views::scaffold::said;
use crate::views::services::store::{Removal, ServicesStore};

/// What a removal costs, read off the manifest alone (Electron's `removalOf`); `refusal` when it is not allowed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Losses {
    pub losses: Vec<String>,
    pub refusal: Option<String>,
}

pub fn losses_of(
    id: &str,
    name: &str,
    manifest: Option<&Module>,
    installed: &[Module],
    strings: &Strings,
) -> Losses {
    let words = &strings.services;
    let mut losses = vec![fill(words.removal_base, &[("name", name)])];
    let own = manifest.and_then(|module| match module.category.as_str() {
        "ai" => Some(words.removal_category_ai),
        "database" => Some(words.removal_category_database),
        "editor" => Some(words.removal_category_editor),
        "exposure" => Some(words.removal_category_exposure),
        "runtime" => Some(words.removal_category_runtime),
        "tool" => Some(words.removal_category_tool),
        _ => None,
    });

    losses.extend(own.map(str::to_owned));

    if manifest.is_some_and(Module::carries_secret) {
        losses.push(words.removal_secrets.to_owned());
    }

    let dependents: Vec<&str> = installed
        .iter()
        .filter(|module| module.id != id && module.requires.iter().any(|needed| needed == id))
        .map(|module| module.name.as_str())
        .collect();

    if !dependents.is_empty() {
        losses.push(fill(
            words.removal_dependents,
            &[("names", &dependents.join(", "))],
        ));
    }

    Losses {
        losses,
        refusal: manifest
            .is_some_and(|module| module.mandatory)
            .then(|| words.removal_mandatory.to_owned()),
    }
}

/// The header's gesture and its confirmation, which lists what goes with the service.
pub fn removal_button(
    name: &str,
    losses: &Losses,
    store: &Entity<ServicesStore>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let removing = match store.read(cx).removal() {
        Removal::Idle => false,
        Removal::Running => true,
        Removal::Done { .. } | Removal::Failed(_) => return None,
    };

    if losses.refusal.is_some() {
        return None;
    }

    let words = &t(cx).services;
    let colors = cx.theme().colors;
    let asking = window.use_keyed_state("service-removal-asking", cx, |_, _| false);
    let open = *asking.read(cx);
    let opener = asking.clone();
    let closer = asking.clone();
    let canceller = asking.clone();
    let confirmer = asking;
    let remover = store.clone();

    let dialog = Dialog::new("service-removal", words.removal_button, open)
        .on_close(move |_, cx| {
            closer.update(cx, |asking, cx| {
                *asking = false;
                cx.notify();
            })
        })
        .action(
            Button::new("service-removal-cancel", t(cx).common.cancel)
                .variant(ButtonVariant::Discreet)
                .on_click(move |_, _, cx| {
                    canceller.update(cx, |asking, cx| {
                        *asking = false;
                        cx.notify();
                    })
                }),
        )
        .action(
            Button::new("service-removal-confirm", words.removal_losses_confirm)
                .variant(ButtonVariant::Destructive)
                .on_click(move |_, _, cx| {
                    confirmer.update(cx, |asking, cx| {
                        *asking = false;
                        cx.notify();
                    });
                    remover.update(cx, |store, cx| store.remove(cx));
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .text_control()
                .text_color(colors.ink_2)
                .child(fill(words.removal_losses_intro, &[("name", name)]))
                .children(losses.losses.iter().map(|loss| {
                    div()
                        .flex()
                        .gap_2()
                        .child(div().text_color(colors.ink_4).child("·"))
                        .child(div().flex_1().child(loss.clone()))
                }))
                .child(
                    div()
                        .pt(u(4.))
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(words.removal_losses_note),
                ),
        );

    Some(
        div()
            .child(
                Button::new("service-remove", words.removal_button)
                    .icon(IconName::X)
                    .variant(ButtonVariant::Danger)
                    .loading(removing)
                    .on_click(move |_, _, cx| {
                        opener.update(cx, |asking, cx| {
                            *asking = true;
                            cx.notify();
                        })
                    }),
            )
            .child(dialog)
            .into_any_element(),
    )
}

/// Electron's `ServiceRemovalOutcome`: what the removal left, and the way back to the list.
pub fn removal_outcome(name: &str, store: &Entity<ServicesStore>, cx: &App) -> Option<AnyElement> {
    let words = &t(cx).services;
    let back = || {
        Button::new("service-removal-back", words.removal_outcome_back)
            .icon(IconName::ChevronLeft)
            .on_click(|_, _, cx| {
                Navigation::get(cx)
                    .update(cx, |navigation, cx| navigation.go_to(View::Services, cx));
            })
    };

    match store.read(cx).removal() {
        Removal::Idle => None,
        Removal::Running => Some(
            WaitingLine::new(
                "service-removal-running",
                fill(words.removal_running, &[("name", name)]),
            )
            .into_any_element(),
        ),
        Removal::Done { failed } if failed.is_empty() => Some(
            Callout::new(
                CalloutTone::Ok,
                fill(words.removal_outcome_done, &[("name", name)]),
            )
            .action(back())
            .into_any_element(),
        ),
        Removal::Done { failed } => Some(
            Callout::new(
                CalloutTone::Warn,
                fill(
                    words.removal_outcome_partial,
                    &[("names", &failed.join(", "))],
                ),
            )
            .action(back())
            .into_any_element(),
        ),
        Removal::Failed(error) => {
            let (message, fix) = said(t(cx), error);

            Some(
                Callout::new(CalloutTone::Danger, message)
                    .fix(fix)
                    .action(back())
                    .into_any_element(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;

    fn module(id: &str, category: &str, requires: &[&str], mandatory: bool) -> Module {
        serde_json::from_value(serde_json::json!({
            "id": id, "category": category, "name": id, "summary": "",
            "requires": requires, "mandatory": mandatory
        }))
        .unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn a_removal_names_its_category_and_the_services_that_depend_on_it() {
        let postgres = module("db.postgres", "database", &[], false);
        let app = module("tool.pgadmin", "tool", &["db.postgres"], false);
        let strings = Locale::En.strings();
        let said = losses_of(
            "db.postgres",
            "PostgreSQL",
            Some(&postgres),
            &[postgres.clone(), app],
            strings,
        );

        assert_eq!(said.losses.len(), 3);
        assert!(said.losses[2].contains("tool.pgadmin"));
        assert_eq!(said.refusal, None);
    }

    #[test]
    fn a_mandatory_service_is_never_removed() {
        let core = module("core.base", "core", &[], true);
        let said = losses_of("core.base", "Base", Some(&core), &[], Locale::Fr.strings());

        assert!(said.refusal.is_some());
    }
}
