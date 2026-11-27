mod model;
pub(crate) mod process;
pub mod queue;
mod row;
#[cfg(test)]
mod tests;
pub(crate) mod tools;
pub mod weight;

use std::path::PathBuf;
use std::rc::Rc;

use data::transfers::TransferStore;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, Global, InteractiveElement, IntoElement,
    ParentElement, PathPromptOptions, Render, Styled, Window, div, prelude::FluentBuilder, px,
};
use ui::{
    ActiveTheme, ButtonVariant, Callout, CalloutTone, IconButton, IconName, Label, ScrollArea,
    TypeExt,
};

use crate::i18n::{locale, t};
use crate::runtime::Runtime;
use crate::views::transfers::process::System;
use crate::views::transfers::queue::{Deps, Transfers, rsync_candidates};
use crate::views::transfers::row::transfer_row;
use crate::views::transfers::tools::Reach;

const LIST_HEIGHT: f32 = 288.;
const STORE_FILE: &str = "transfers.json";

/// The app's own folder writes `transfers.json`; the Electron folder and the demo are only read for the run.
fn deps(cx: &App) -> Deps {
    let store = Runtime::own_folder(cx).map(|own| TransferStore::open(&own.join(STORE_FILE)));

    Deps {
        spawner: Rc::new(System),
        remote: Rc::new(Runtime::client(cx)),
        resolve: Rc::new(|id, cx| {
            Runtime::ssh_target(cx, id).map(|target| Reach {
                program: Runtime::get(cx).ssh.display().to_string(),
                args: target.args,
            })
        }),
        rsync_candidates: rsync_candidates(),
        store,
    }
}

pub fn queue(cx: &mut App) -> Entity<Transfers> {
    Transfers::get(cx, deps)
}

fn downloads() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Downloads")
}

/// The system's dialog, then every file or folder picked goes into `remote_dir`.
pub fn pick_and_upload(server: String, remote_dir: String, cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: true,
        multiple: true,
        prompt: None,
    });
    let queue = queue(cx);

    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = picked.await {
            queue.update(cx, |queue, cx| {
                queue.upload(&server, &remote_dir, &paths, cx)
            });
        }
    })
    .detach();
}

pub fn drop_and_upload(server: &str, remote_dir: &str, paths: &[PathBuf], cx: &mut App) {
    queue(cx).update(cx, |queue, cx| queue.upload(server, remote_dir, paths, cx));
}

/// Where to save a file, or into which folder to save a folder, then the download.
pub fn pick_and_download(server: String, remote_path: String, folder: bool, cx: &mut App) {
    let queue = queue(cx);
    let name = remote_path_name(&remote_path);
    let download = move |target: Option<PathBuf>, cx: &mut gpui::AsyncApp| {
        if let Some(target) = target {
            queue
                .update(cx, |queue, cx| {
                    queue.download(&server, &remote_path, target, cx)
                })
                .detach();
        }
    };

    if folder {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });

        cx.spawn(async move |cx| {
            let target = picked.await.ok().and_then(Result::ok).flatten();

            download(target.and_then(|paths| paths.into_iter().next()), cx);
        })
        .detach();
    } else {
        let picked = cx.prompt_for_new_path(&downloads(), Some(&name));

        cx.spawn(async move |cx| {
            download(picked.await.ok().and_then(Result::ok).flatten(), cx);
        })
        .detach();
    }
}

fn remote_path_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or_default().to_owned()
}

/// The sidebar's transfers panel (Electron's `TransfersPanel`), above the forwards; nothing while none runs.
pub fn sidebar_panel(cx: &mut App) -> Option<AnyElement> {
    if let Some(panel) = cx.try_global::<Panel>() {
        return Some(panel.0.clone().into_any_element());
    }

    let queue = queue(cx);
    let panel = cx.new(|cx| TransfersPanel::new(queue, cx));

    cx.set_global(Panel(panel.clone()));

    Some(panel.into_any_element())
}

struct Panel(Entity<TransfersPanel>);

impl Global for Panel {}

pub struct TransfersPanel {
    queue: Entity<Transfers>,
    folded: bool,
}

impl TransfersPanel {
    pub fn new(queue: Entity<Transfers>, cx: &mut Context<Self>) -> Self {
        cx.observe(&queue, |_, _, cx| cx.notify()).detach();

        Self {
            queue,
            folded: false,
        }
    }
}

impl Render for TransfersPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let held = self.queue.read(cx);

        if held.transfers.is_empty() && held.problem.is_none() {
            return div().into_any_element();
        }

        let words = &t(cx).transfers;
        let colors = cx.theme().colors;
        let moving = held.moving();
        let folded = self.folded;

        let toggle = IconButton::new(
            "transfers-toggle",
            if folded {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            },
            words.panel_toggle,
        )
        .variant(ButtonVariant::Discreet)
        .glyph(12.)
        .on_click(cx.listener(|this, _, _, cx| {
            this.folded = !this.folded;
            cx.notify();
        }));

        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .pt_2()
            .pb_1()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(Label::new(words.panel))
                    .when(moving > 0, |title| {
                        title.child(
                            div()
                                .font_data()
                                .text_caption()
                                .text_color(colors.ink_3)
                                .child(locale(cx).plural(words.panel_count, moving)),
                        )
                    }),
            )
            .child(toggle);

        let problem = held.problem.as_ref().filter(|_| !folded).map(|failure| {
            let (message, fix) = failure.said(t(cx));
            let queue = self.queue.clone();

            div().px_2().pb_2().child(
                Callout::new(CalloutTone::Danger, message).fix(fix).action(
                    IconButton::new("transfers-problem-dismiss", IconName::X, t(cx).common.hide)
                        .variant(ButtonVariant::Discreet)
                        .glyph(12.)
                        .on_click(move |_, _, cx| {
                            queue.update(cx, |queue, cx| queue.dismiss_problem(cx));
                        }),
                ),
            )
        });

        let rows = held.transfers.iter().enumerate().map(|(index, transfer)| {
            let row = div().child(transfer_row(transfer, &self.queue, cx));

            if index == 0 {
                row
            } else {
                row.border_t_1().border_color(colors.line)
            }
        });

        let list = (!folded).then(|| {
            div().flex().flex_col().max_h(px(LIST_HEIGHT)).child(
                ScrollArea::new("transfers-list")
                    .flex()
                    .flex_col()
                    .children(rows),
            )
        });

        div()
            .mx_2()
            .mt_2()
            .flex()
            .flex_col()
            .rounded_md()
            .border_1()
            .border_color(colors.line)
            .bg(colors.base)
            .debug_selector(|| "transfers-panel".to_owned())
            .child(header)
            .children(problem)
            .children(list)
            .into_any_element()
    }
}
