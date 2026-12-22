//! Electron's `BackupsRevertDialog`, `BackupsRevertProgress` and `BackupsExtraChoice`: the passphrase asked and
//! checked here, then the revert's phases, the choice of services the backup does not hold, and its verdict.

use std::collections::BTreeSet;

use gpui::{
    AnyElement, App, AppContext, Context, Entity, IntoElement, ParentElement, Styled, Window, div,
};
use gpui_base::input::{InputEvent, InputState};
use ui::{
    ActiveTheme, Button, ButtonVariant, CheckLine, Dialog, DialogWidth, Field, FieldText, Flush,
    IconName, Inset, Panel, PhaseState, TextField, TypeExt, WaitingNotice,
};

use crate::i18n::{Strings, fill, locale, t};
use crate::views::backups::problem::notice;
use crate::views::backups::restore::Phase;
use crate::views::backups::restore_view::{progress, restore_result};
use crate::views::backups::store::{BackupsPage, Revert};
use crate::views::backups::words::backup_label;
use crate::views::install::duration::spoken;
use crate::views::install::status::Wording;

pub fn phase_label(strings: &Strings, phase: Phase) -> &'static str {
    let words = &strings.backups;

    match phase {
        Phase::Verify => words.revert_phase_verify,
        Phase::Save => words.revert_phase_save,
        Phase::Setup => words.revert_phase_setup,
        Phase::Install => words.revert_phase_install,
        Phase::Extra => words.revert_phase_extra,
        Phase::Data => words.revert_phase_data,
    }
}

/// What the dialog holds while it is open: the passphrase lives only here until it is checked.
struct Asked {
    passphrase: Entity<InputState>,
    save_first: bool,
}

/// Saving the machine first is what lets a revert be undone, hence on by default.
pub fn revert_dialog(
    page: &Entity<BackupsPage>,
    held: &BackupsPage,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let backup = held.asking.as_ref().filter(|_| !held.revert.under_way())?;
    let strings = t(cx);
    let words = &strings.backups;
    let key = format!("backup-revert-{}", backup.declaration.id);
    let asked = window.use_keyed_state(key, cx, |window, cx: &mut Context<Asked>| {
        let passphrase = cx.new(|cx| InputState::new(window, cx).masked(true));

        cx.subscribe(&passphrase, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();

        Asked {
            passphrase,
            save_first: true,
        }
    });
    let typed = asked.read(cx).passphrase.read(cx).value().to_string();
    let save_first = asked.read(cx).save_first;
    let checking = held.revert.verifying();
    let refusal = match &held.revert {
        Revert::Refused { problem, .. } => {
            Some(notice("backup-revert-refused", problem, cx).bare())
        }
        _ => None,
    };

    let close = {
        let page = page.clone();

        move |_: &mut Window, cx: &mut App| {
            page.update(cx, |page, cx| page.ask_revert(None, cx));
        }
    };
    let cancel = {
        let close = close.clone();

        Button::new("backup-revert-cancel", strings.common.cancel)
            .variant(ButtonVariant::Discreet)
            .disabled(checking)
            .on_click(move |_, window, cx| close(window, cx))
    };
    let confirm = {
        let page = page.clone();
        let asked = asked.clone();

        Button::new("backup-revert-confirm", words.revert_confirm)
            .icon(IconName::History)
            .variant(ButtonVariant::Destructive)
            .disabled(typed.trim().is_empty())
            .loading(checking)
            .on_click(move |_, _, cx| {
                let (passphrase, save_first) = {
                    let asked = asked.read(cx);

                    (
                        asked.passphrase.read(cx).value().to_string(),
                        asked.save_first,
                    )
                };

                page.update(cx, |page, cx| page.revert_to(passphrase, save_first, cx));
            })
    };
    let toggled = asked.clone();
    let save = CheckLine::new("backup-save-first", words.revert_save_first, save_first)
        .detail(words.revert_save_first_detail)
        .on_change(move |next, _, cx| {
            toggled.update(cx, |asked, cx| {
                asked.save_first = next;
                cx.notify();
            });
        });
    let passphrase = asked.read(cx).passphrase.clone();
    let field = Field::new(
        words.passphrase_label,
        TextField::line(&passphrase).text(FieldText::Prose),
    )
    .required(true)
    .help(words.revert_passphrase_help);

    Some(
        Dialog::new(
            "backup-revert",
            fill(
                words.revert_title,
                &[("backup", &backup_label(locale(cx), backup))],
            ),
            true,
        )
        .width(DialogWidth::Wide)
        .on_close(close)
        .child(
            div()
                .text_control()
                .text_color(cx.theme().colors.ink_2)
                .child(words.revert_consequence),
        )
        .child(save)
        .child(field)
        .children(refusal)
        .action(cancel)
        .action(confirm)
        .into_any_element(),
    )
}

/// The revert once the passphrase is known good: locked until it ends.
pub fn revert_progress(
    page: &Entity<BackupsPage>,
    held: &BackupsPage,
    cx: &App,
) -> Option<AnyElement> {
    if !held.revert.under_way() {
        return None;
    }

    let strings = t(cx);
    let words = &strings.backups;
    let locale = locale(cx);
    let named = held
        .revert
        .backup()
        .and_then(|id| {
            held.listed()
                .iter()
                .find(|backup| backup.declaration.id == id)
        })
        .map(|backup| backup_label(locale, backup))
        .unwrap_or_default();
    let finished = matches!(held.revert, Revert::Failed { .. } | Revert::Done { .. });
    let name_of = |id: &str| held.name_of(id, cx);
    let dismiss = {
        let page = page.clone();

        move |_: &mut Window, cx: &mut App| page.update(cx, |page, cx| page.dismiss_revert(cx))
    };
    let mut body: Vec<AnyElement> = Vec::new();
    let mut at = None;

    match &held.revert {
        Revert::Running { phase, .. } => {
            let reached = held.phases().iter().position(|one| one == phase);
            let mut waiting =
                WaitingNotice::new("backup-revert-waiting", phase_label(strings, *phase))
                    .elapsed(spoken(cx));

            for (index, one) in held.phases().into_iter().enumerate() {
                let state = match reached {
                    Some(reached) if index < reached => PhaseState::Done,
                    Some(reached) if index == reached => PhaseState::Running,
                    _ => PhaseState::Ahead,
                };

                waiting = waiting.phase(phase_label(strings, one), state);
            }

            body.push(waiting.into_any_element());
            at = Some(*phase);
        }
        Revert::Choosing { extra, .. } => {
            body.push(extra_choice(page, extra, &held.unticked, &name_of, cx));
        }
        Revert::Failed { phase, problem, .. } => {
            body.push(
                div()
                    .text_small()
                    .text_color(cx.theme().colors.ink_3)
                    .child(fill(
                        words.revert_stopped_at,
                        &[("phase", phase_label(strings, *phase))],
                    ))
                    .into_any_element(),
            );
            body.push(notice("backup-revert-failed", problem, cx).into_any_element());
            at = Some(*phase);
        }
        Revert::Done { result, .. } => {
            body.extend(restore_result(
                result,
                fill(words.revert_done, &[("backup", &named)]),
                cx,
            ));
        }
        Revert::Idle | Revert::Refused { .. } => {}
    }

    if at == Some(Phase::Install) {
        let installing = &held.installing.read(cx).modules;

        if !installing.is_empty() {
            body.push(progress(installing, Wording::Install, &name_of, cx));
        }
    } else if !matches!(held.revert, Revert::Choosing { .. }) && !held.steps.is_empty() {
        let wording = if at == Some(Phase::Save) {
            Wording::Backup
        } else {
            Wording::Restore
        };

        body.push(progress(&held.steps, wording, &name_of, cx));
    }

    let mut dialog = Dialog::new(
        "backup-revert-progress",
        fill(words.revert_progress_title, &[("backup", &named)]),
        true,
    )
    .width(DialogWidth::Large)
    .locked(!finished)
    .on_close(dismiss.clone())
    .children(body);

    if finished {
        dialog = dialog.action(
            Button::new("backup-revert-dismiss", words.revert_dismiss)
                .icon(IconName::X)
                .variant(ButtonVariant::Discreet)
                .flush(Flush::End)
                .on_click(move |_, window, cx| dismiss(window, cx)),
        );
    }

    Some(dialog.into_any_element())
}

/// All ticked by default: the backup is the state being returned to.
fn extra_choice(
    page: &Entity<BackupsPage>,
    extra: &[String],
    unticked: &BTreeSet<String>,
    name_of: &dyn Fn(&str) -> String,
    cx: &App,
) -> AnyElement {
    let words = &t(cx).backups;
    let lines: Vec<AnyElement> = extra
        .iter()
        .map(|module| {
            let page = page.clone();
            let module = module.clone();

            CheckLine::new(
                format!("backup-extra-{module}"),
                name_of(&module),
                !unticked.contains(&module),
            )
            .on_change(move |next, _, cx| {
                page.update(cx, |page, cx| page.tick_extra(&module, next, cx));
            })
            .into_any_element()
        })
        .collect();
    let chosen: Vec<String> = extra
        .iter()
        .filter(|module| !unticked.contains(*module))
        .cloned()
        .collect();
    let count = chosen.len();
    let settle = {
        let page = page.clone();

        Button::new(
            "backup-extra-settle",
            locale(cx).plural(words.extra_settle, count),
        )
        .icon(IconName::ArrowRight)
        .variant(ButtonVariant::Inverse)
        .on_click(move |_, _, cx| {
            let chosen = chosen.clone();

            page.update(cx, |page, cx| page.settle_extra(chosen, cx));
        })
    };

    Panel::new()
        .inset(Inset::Lg)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    div()
                        .text_control()
                        .text_color(cx.theme().colors.ink_2)
                        .child(words.extra_question),
                )
                .child(div().flex().flex_col().gap_2().children(lines))
                .child(div().flex().justify_end().child(settle)),
        )
        .into_any_element()
}

impl BackupsPage {
    pub fn tick_extra(&mut self, module: &str, ticked: bool, cx: &mut Context<Self>) {
        if ticked {
            self.unticked.remove(module);
        } else {
            self.unticked.insert(module.to_owned());
        }

        cx.notify();
    }
}
