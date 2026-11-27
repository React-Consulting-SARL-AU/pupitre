//! Electron's `EntryCreate` for a folder, in the folder browser of Add a project: the name, then `fs.mkdir`.

use gpui::{AnyElement, Context, IntoElement, ParentElement, Window};
use ui::{
    Button, ButtonSize, ButtonVariant, Dialog, Field, FieldText, IconButton, IconName, TextField,
};

use crate::i18n::t;
use crate::views::files::paths::is_entry_name;
use crate::views::project::fields::bound;
use crate::views::project_add::store::ProjectAdd;
use crate::views::scaffold::said;

pub fn new_folder_button(
    form: &ProjectAdd,
    cx: &mut Context<ProjectAdd>,
) -> impl IntoElement + use<> {
    let entity = cx.entity();
    let ready = form
        .folders
        .as_ref()
        .is_some_and(|folders| folders.list.ready().is_some());

    IconButton::new(
        "project-new-folder",
        IconName::FolderPlus,
        t(cx).files.new_folder_title,
    )
    .disabled(!ready)
    .on_click(move |_, _, cx| entity.update(cx, |form, cx| form.ask_folder(true, cx)))
}

pub fn folder_dialog(
    form: &ProjectAdd,
    window: &mut Window,
    cx: &mut Context<ProjectAdd>,
) -> Option<AnyElement> {
    let naming = form.folder_naming.as_ref()?;
    let strings = t(cx);
    let words = &strings.files;
    let typed = cx.entity();
    let input = bound(
        "project-new-folder-name",
        &naming.name,
        words.new_folder_placeholder,
        window,
        cx,
        move |value, cx| typed.update(cx, |form, cx| form.name_folder(value, cx)),
    );
    let wanted = naming.name.trim();
    let problem = match &naming.refusal {
        Some(refusal) => Some(said(strings, refusal).0),
        None if !wanted.is_empty() && !is_entry_name(wanted) => Some(words.name_problem.into()),
        None => None,
    };
    let ready = !wanted.is_empty() && is_entry_name(wanted) && !form.making_folder();
    let (close, cancel, submit, create) = (cx.entity(), cx.entity(), cx.entity(), cx.entity());

    Some(
        Dialog::new("project-new-folder-dialog", words.new_folder_title, true)
            .on_close(move |_, cx| close.update(cx, |form, cx| form.ask_folder(false, cx)))
            .action(
                Button::new("project-new-folder-cancel", strings.common.cancel)
                    .variant(ButtonVariant::Discreet)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, _, cx| {
                        cancel.update(cx, |form, cx| form.ask_folder(false, cx))
                    }),
            )
            .action(
                Button::new("project-new-folder-create", words.new_create)
                    .icon(IconName::FolderPlus)
                    .variant(ButtonVariant::Inverse)
                    .size(ButtonSize::Sm)
                    .disabled(!ready)
                    .loading(form.making_folder())
                    .on_click(move |_, _, cx| create.update(cx, |form, cx| form.make_folder(cx))),
            )
            .child(
                Field::new(
                    words.new_label,
                    TextField::line(&input)
                        .text(FieldText::Data)
                        .wrong(problem.is_some())
                        .on_submit(move |_, cx| submit.update(cx, |form, cx| form.make_folder(cx))),
                )
                .problem(problem),
            )
            .into_any_element(),
    )
}
