use std::rc::Rc;

use gpui::{App, Context, ElementId, Entity, IntoElement, ParentElement, SharedString};
use gpui_base::input::InputState;
use ui::{Button, ButtonSize, ButtonVariant, Dialog, Field, FieldText, IconName, TextField};

use crate::i18n::t;
use crate::views::files::browser::{FileBrowser, Gesture, Kind};
use crate::views::files::paths::is_entry_name;

pub type Then = Rc<dyn Fn(&mut App)>;

/// Electron's `EntryCreate`: what one new file or folder is asked of, wherever a list offers to make one.
pub struct EntryAsk<'a> {
    pub id: &'static str,
    pub title: &'static str,
    pub icon: IconName,
    pub input: &'a Entity<InputState>,
    /// The agent's refusal of the last try, in its words.
    pub refusal: Option<SharedString>,
    pub ready: bool,
    pub working: bool,
    pub cancel: Then,
    pub submit: Then,
    /// False when the input already answers Enter itself.
    pub submits_on_enter: bool,
}

/// The name, its refusal under it, and Create once the name is one the folder can hold.
pub fn entry_dialog(ask: EntryAsk<'_>, cx: &App) -> Dialog {
    let strings = t(cx);
    let words = &strings.files;
    let typed = ask.input.read(cx).value().trim().to_owned();
    let problem = ask.refusal.or_else(|| {
        (!typed.is_empty() && !is_entry_name(&typed)).then(|| words.name_problem.into())
    });
    let id = |part: &str| ElementId::Name(format!("{}-{part}", ask.id).into());
    let (closed, cancelled) = (ask.cancel.clone(), ask.cancel);
    let (submitted, entered) = (ask.submit.clone(), ask.submit);
    let mut name = TextField::line(ask.input)
        .text(FieldText::Data)
        .wrong(problem.is_some());

    if ask.submits_on_enter {
        name = name.on_submit(move |_, cx| entered(cx));
    }

    Dialog::new(id("dialog"), ask.title, true)
        .on_close(move |_, cx| closed(cx))
        .action(
            Button::new(id("cancel"), strings.common.cancel)
                .variant(ButtonVariant::Discreet)
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| cancelled(cx)),
        )
        .action(
            Button::new(id("confirm"), words.new_create)
                .icon(ask.icon)
                .variant(ButtonVariant::Inverse)
                .size(ButtonSize::Sm)
                .disabled(!ask.ready || ask.working)
                .loading(ask.working)
                .on_click(move |_, _, cx| submitted(cx)),
        )
        .child(Field::new(words.new_label, name).problem(problem))
}

/// The name of a new file or folder, created in the folder on screen.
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
    let (cancel, submit) = (cx.entity(), cx.entity());

    Some(entry_dialog(
        EntryAsk {
            id: "files-create",
            title,
            icon,
            input: &naming.input,
            refusal: naming.refusal.as_ref().map(|refusal| refusal.said(t(cx)).0),
            ready: browser.wanted(cx).is_some(),
            working: false,
            cancel: Rc::new(move |cx| cancel.update(cx, |browser, cx| browser.cancel(cx))),
            submit: Rc::new(move |cx| submit.update(cx, |browser, cx| browser.submit(cx))),
            submits_on_enter: false,
        },
        cx,
    ))
}
