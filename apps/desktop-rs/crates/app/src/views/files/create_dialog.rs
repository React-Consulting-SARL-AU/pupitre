use gpui::{Context, IntoElement, ParentElement};
use ui::{Button, ButtonSize, ButtonVariant, Dialog, Field, IconName, TextField};

use crate::i18n::t;
use crate::views::files::browser::{FileBrowser, Gesture, Kind};
use crate::views::files::paths::is_entry_name;

/// The name of a new file or folder, created in the folder on screen; the agent's refusal shows under it.
pub fn create_dialog(
    browser: &FileBrowser,
    cx: &mut Context<FileBrowser>,
) -> Option<impl IntoElement> {
    let Some(Gesture::Creating(kind)) = browser.gesture else {
        return None;
    };
    let naming = browser.naming.as_ref()?;
    let words = &t(cx).files;
    let (title, icon) = match kind {
        Kind::File => (words.new_file_title, IconName::FilePlus),
        Kind::Folder => (words.new_folder_title, IconName::FolderPlus),
    };
    let typed = naming.input.read(cx).value().trim().to_owned();
    let problem = match &naming.refusal {
        Some(refusal) => Some(refusal.said(t(cx)).0),
        None if !typed.is_empty() && !is_entry_name(&typed) => Some(words.name_problem.into()),
        None => None,
    };
    let ready = browser.wanted(cx).is_some();

    Some(
        Dialog::new("files-create", title, true)
            .on_close({
                let browser = cx.entity();

                move |_, cx| browser.update(cx, |browser, cx| browser.cancel(cx))
            })
            .action(
                Button::new("files-create-cancel", t(cx).common.cancel)
                    .variant(ButtonVariant::Discreet)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
            )
            .action(
                Button::new("files-create-confirm", words.new_create)
                    .icon(icon)
                    .variant(ButtonVariant::Inverse)
                    .size(ButtonSize::Sm)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
            )
            .child(
                Field::new(
                    words.new_label,
                    TextField::line(&naming.input).wrong(problem.is_some()),
                )
                .problem(problem),
            ),
    )
}
