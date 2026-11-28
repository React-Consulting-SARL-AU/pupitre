use std::path::PathBuf;

use gpui::{
    AppContext, Context, Entity, ExternalPaths, Focusable, IntoElement, ParentElement, Render,
    Styled, Subscription, Window, div, relative,
};
use gpui_base::input::{InputEvent, InputState};
use ui::scale::u;

use crate::i18n::t;
use crate::views::files::editor::FileEditor;
use crate::views::files::list::list;
use crate::views::files::paths::{is_entry_name, parent_of};
use crate::views::files::preview::preview;
use crate::views::files::problem::Problem;
use crate::views::files::store::{Files, Listing, Preview};
use crate::views::transfers::queue::{Landed, Transfers};
use crate::views::transfers::{drop_and_upload, pick_and_download, pick_and_upload};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
}

/// A name being typed: a rename in its row, or a new entry in its dialog; the refusal shows under it.
pub struct Naming {
    pub input: Entity<InputState>,
    pub refusal: Option<Problem>,
    _enter: Subscription,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gesture {
    Renaming(String),
    Removing(String),
    Creating(Kind),
}

/// Electron's `FileBrowser`: the folder on the left, the file on the right, and the gestures between them.
pub struct FileBrowser {
    pub files: Entity<Files>,
    pub server: String,
    pub gesture: Option<Gesture>,
    pub naming: Option<Naming>,
    pub dropping: bool,
    pub editor: Option<Entity<FileEditor>>,
    _observed: [Subscription; 2],
}

impl FileBrowser {
    pub fn new(
        files: Entity<Files>,
        queue: Entity<Transfers>,
        server: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let observed = [
            cx.observe(&files, |_, _, cx| cx.notify()),
            cx.subscribe(&queue, |this, _, landed: &Landed, cx| {
                this.landed(landed, cx);
            }),
        ];

        Self {
            files,
            server,
            gesture: None,
            naming: None,
            dropping: false,
            editor: None,
            _observed: observed,
        }
    }

    fn landed(&mut self, landed: &Landed, cx: &mut Context<Self>) {
        let here = matches!(
            &self.files.read(cx).listing,
            Listing::Read { path, .. } if *path == parent_of(&landed.remote_path)
        );

        if here && landed.server == self.server {
            self.files
                .update(cx, |files, cx| files.refresh(cx).detach());
        }
    }

    pub fn ask(
        &mut self,
        gesture: Gesture,
        initial: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let words = &t(cx).files;
        let placeholder = match gesture {
            Gesture::Creating(Kind::File) => words.new_file_placeholder,
            Gesture::Creating(Kind::Folder) => words.new_folder_placeholder,
            Gesture::Renaming(_) | Gesture::Removing(_) => "",
        };
        let naming = matches!(gesture, Gesture::Renaming(_) | Gesture::Creating(_)).then(|| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));

            input.update(cx, |input, cx| {
                input.set_value(initial.to_owned(), window, cx)
            });
            input.focus_handle(cx).focus(window, cx);

            let enter = cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } => this.submit(cx),
                InputEvent::Change => {
                    if let Some(naming) = this.naming.as_mut() {
                        naming.refusal = None;
                    }

                    cx.notify();
                }
                _ => {}
            });

            Naming {
                input,
                refusal: None,
                _enter: enter,
            }
        });

        self.gesture = Some(gesture);
        self.naming = naming;
        cx.notify();
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.gesture = None;
        self.naming = None;
        self.files.update(cx, |files, cx| files.dismiss(cx));
        cx.notify();
    }

    /// The name typed, trimmed, when it can be sent: a rename must also differ from the current name.
    pub fn wanted(&self, cx: &gpui::App) -> Option<String> {
        let naming = self.naming.as_ref()?;
        let typed = naming.input.read(cx).value().trim().to_owned();
        let same = matches!(&self.gesture, Some(Gesture::Renaming(path)) if crate::views::files::paths::name_of(path) == typed);

        (is_entry_name(&typed) && !same).then_some(typed)
    }

    pub fn submit(&mut self, cx: &mut Context<Self>) {
        let (Some(gesture), Some(name)) = (self.gesture.clone(), self.wanted(cx)) else {
            return;
        };

        let task = self.files.update(cx, |files, cx| match gesture {
            Gesture::Renaming(path) => Some(files.rename(path, &name, cx)),
            Gesture::Creating(Kind::File) => Some(files.make_file(&name, cx)),
            Gesture::Creating(Kind::Folder) => Some(files.make_folder(&name, cx)),
            Gesture::Removing(_) => None,
        });

        let Some(task) = task else {
            return;
        };

        cx.spawn(async move |this, cx| {
            let refusal = task.await;

            let _ = this.update(cx, |this, cx| {
                match refusal {
                    Some(refusal) => {
                        if let Some(naming) = this.naming.as_mut() {
                            naming.refusal = Some(refusal);
                        }
                    }
                    None => {
                        this.gesture = None;
                        this.naming = None;
                    }
                }

                cx.notify();
            });
        })
        .detach();
    }

    pub fn remove(&mut self, path: String, cx: &mut Context<Self>) {
        let recursive = self
            .files
            .read(cx)
            .removal
            .as_ref()
            .is_some_and(|removal| removal.path == path);

        self.files
            .update(cx, |files, cx| files.remove(path.clone(), recursive, cx));
    }

    pub fn upload(&self, dir: String, cx: &mut Context<Self>) {
        pick_and_upload(self.server.clone(), dir, cx);
    }

    pub fn download(&self, path: String, folder: bool, cx: &mut Context<Self>) {
        pick_and_download(self.server.clone(), path, folder, cx);
    }

    pub fn dropped(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        self.dropping = false;

        let Listing::Read { path, .. } = &self.files.read(cx).listing else {
            cx.notify();
            return;
        };

        let dir = path.clone();
        let paths: Vec<PathBuf> = paths.paths().to_vec();

        drop_and_upload(&self.server, &dir, &paths, cx);
        cx.notify();
    }

    /// One editor per file shown: a fresh read replaces its text, an edited buffer is left alone.
    pub fn editor_for(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<FileEditor>> {
        let held = self.files.read(cx);
        let Preview::Text { path, text, .. } = &held.preview else {
            self.editor = None;
            return None;
        };
        let (path, text, edited) = (path.clone(), text.clone(), held.draft.is_some());
        let shown = held.draft.clone().unwrap_or_else(|| text.clone());

        match &self.editor {
            Some(editor) if editor.read(cx).path == path => {
                if !edited {
                    editor.update(cx, |editor, cx| editor.take(&text, window, cx));
                }
            }
            _ => {
                let files = self.files.clone();

                self.editor = Some(cx.new(|cx| FileEditor::new(path, &shown, files, window, cx)));
            }
        }

        self.editor.clone()
    }
}

impl Render for FileBrowser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let left = list(self, window, cx);
        let right = preview(self, window, cx);

        div()
            .flex()
            .size_full()
            .min_h_0()
            .gap_6()
            .px_8()
            .py(u(20.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(relative(0.4))
                    .min_w(u(280.))
                    .min_h_0()
                    .child(left),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(right),
            )
    }
}
