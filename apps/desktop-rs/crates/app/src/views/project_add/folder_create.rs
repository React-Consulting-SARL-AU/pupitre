//! Electron's `EntryCreate` for a folder, in the folder browser of Add a project: the name, then `fs.mkdir`.

use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement, Window};
use ui::{IconButton, IconName};

use crate::i18n::t;
use crate::views::files::create_dialog::{EntryAsk, entry_dialog};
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
    let (cancel, submit) = (cx.entity(), cx.entity());

    Some(
        entry_dialog(
            EntryAsk {
                id: "project-new-folder",
                title: words.new_folder_title,
                icon: IconName::FolderPlus,
                input: &input,
                refusal: naming
                    .refusal
                    .as_ref()
                    .map(|refusal| said(strings, refusal).0),
                ready: !wanted.is_empty() && is_entry_name(wanted),
                working: form.making_folder(),
                cancel: Rc::new(move |cx| cancel.update(cx, |form, cx| form.ask_folder(false, cx))),
                submit: Rc::new(move |cx| submit.update(cx, |form, cx| form.make_folder(cx))),
                submits_on_enter: true,
            },
            cx,
        )
        .into_any_element(),
    )
}
