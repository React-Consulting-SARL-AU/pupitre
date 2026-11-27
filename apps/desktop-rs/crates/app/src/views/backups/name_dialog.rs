use gpui::{App, Entity, IntoElement, ParentElement, Window};
use gpui_base::input::InputState;
use ui::{Button, ButtonVariant, Dialog, Field, IconName, TextField};

use contract::backup::{BACKUP_NAME_MAX, is_backup_name};

use crate::i18n::{fill, t};
use crate::views::backups::store::BackupsPage;

/// Electron's `BackupsNameDialog`: an optional name, refused under the field, before the run starts.
pub fn name_dialog(
    page: &Entity<BackupsPage>,
    open: bool,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let strings = t(cx);
    let words = &strings.backups;
    let placeholder = words.name_placeholder;
    let input = window.use_keyed_state("backup-name-input", cx, move |window, cx| {
        InputState::new(window, cx).placeholder(placeholder)
    });
    let typed = input.read(cx).value().trim().to_owned();
    let wrong = !typed.is_empty() && !is_backup_name(&typed);

    if !open && !input.read(cx).value().is_empty() {
        input.update(cx, |input, cx| input.set_value("", window, cx));
    }

    let close = {
        let page = page.clone();

        move |_: &mut Window, cx: &mut App| page.update(cx, |page, cx| page.ask_name(false, cx))
    };

    let cancel = {
        let close = close.clone();

        Button::new("backup-name-cancel", strings.common.cancel)
            .variant(ButtonVariant::Discreet)
            .on_click(move |_, window, cx| close(window, cx))
    };

    let confirm = {
        let page = page.clone();

        Button::new("backup-name-confirm", words.name_confirm)
            .icon(IconName::HardDriveUpload)
            .variant(ButtonVariant::Inverse)
            .disabled(wrong)
            .on_click(move |_, _, cx| run(&page, typed.clone(), cx))
    };

    let entered = {
        let page = page.clone();
        let input = input.clone();

        move |_: &mut Window, cx: &mut App| {
            let typed = input.read(cx).value().trim().to_owned();

            run(&page, typed, cx);
        }
    };

    let field = Field::new(
        words.name_label,
        TextField::line(&input).wrong(wrong).on_submit(entered),
    )
    .help(words.name_help)
    .problem(wrong.then(|| fill(words.name_problem, &[("max", &BACKUP_NAME_MAX.to_string())])));

    Dialog::new("backup-name", words.name_title, open)
        .on_close(close)
        .child(field)
        .action(cancel)
        .action(confirm)
}

/// An empty name is no name: the date alone tells the backup apart.
fn run(page: &Entity<BackupsPage>, typed: String, cx: &mut App) {
    if !typed.is_empty() && !is_backup_name(&typed) {
        return;
    }

    page.update(cx, |page, cx| {
        page.run_now((!typed.is_empty()).then_some(typed), cx);
    });
}
