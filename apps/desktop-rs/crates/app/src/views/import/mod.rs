mod later;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use data::first_launch::{FirstLaunchResult, ImportPlan, KeychainPrompt, run, system_unsealer};
use data::import::{ImportReport, Outcome};
use data::memory::from_local_storage;
use data::secrets::{KeyringSecretStore, StoreSink};
use gpui::{
    App, ClickEvent, Context, EventEmitter, IntoElement, ParentElement, Render, Styled, Window, div,
};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonVariant, Callout, CalloutTone, Fact, Panel, Section, TypeExt,
    tooltip_layer,
};

use crate::i18n::{fill, t};
use crate::memory::remember_all;
use crate::runtime::secrets::secrets_service;
use crate::stores::pending::{Gestures, Pending};
use crate::views::band::window_band;
use crate::views::scaffold::Screen;

pub use later::{LaterImport, later_import, start_later_import};

const RUN: &str = "import";

/// The import is done, or declined: the window moves on to the shell.
pub struct Imported;

/// A first launch beside an Electron folder: take its servers, keys, secrets and window memory, or start empty.
pub struct ImportScreen {
    plan: Arc<ImportPlan>,
    destination: PathBuf,
    outcome: Option<Result<ImportReport, String>>,
    pending: Pending,
}

impl EventEmitter<Imported> for ImportScreen {}

impl Gestures for ImportScreen {
    fn pending(&mut self) -> &mut Pending {
        &mut self.pending
    }
}

impl ImportScreen {
    pub fn new(plan: ImportPlan, destination: PathBuf) -> Self {
        Self {
            plan: Arc::new(plan),
            destination,
            outcome: None,
            pending: Pending::default(),
        }
    }

    pub fn imported(&self) -> bool {
        matches!(self.outcome, Some(Ok(_)))
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        let plan = self.plan.clone();
        let destination = self.destination.clone();
        let work = cx.background_executor().spawn(async move {
            let unsealer = system_unsealer(&plan.source);
            let mut store = KeyringSecretStore::new(secrets_service(&destination));
            let mut sink = StoreSink { store: &mut store };

            run(&plan, &destination, &unsealer, &mut sink)
        });

        self.gesture(RUN, cx, work, |screen, result, cx| {
            screen.outcome = Some(screen.take(result, cx));
        });
    }

    fn take(
        &self,
        result: io::Result<FirstLaunchResult>,
        cx: &mut App,
    ) -> Result<ImportReport, String> {
        let result = result.map_err(|error| error.to_string())?;

        if let Some(storage) = result.local_storage.as_ref() {
            remember_all(cx, from_local_storage(storage));
        }

        Ok(result.report)
    }
}

fn prompt_sentence(prompt: &KeychainPrompt, cx: &App) -> String {
    let strings = &t(cx).import;

    match prompt {
        KeychainPrompt::MacKeychain { item } => fill(strings.prompt_mac, &[("item", item)]),
        KeychainPrompt::SecretService { application } => {
            fill(strings.prompt_linux, &[("application", application)])
        }
    }
}

fn report_rows(report: &ImportReport, cx: &App) -> Panel {
    let strings = &t(cx).import;
    let colors = cx.theme().colors;

    Panel::new()
        .list()
        .children(report.items.iter().map(|item| {
            let said = match &item.outcome {
                Outcome::Taken => strings.taken.to_owned(),
                Outcome::Skipped(reason) => fill(strings.skipped, &[("reason", reason)]),
                Outcome::Failed(reason) => fill(strings.failed, &[("reason", reason)]),
            };

            div()
                .flex()
                .justify_between()
                .gap_4()
                .px_4()
                .py_2()
                .text_small()
                .child(
                    div()
                        .font_data()
                        .text_color(colors.ink)
                        .child(item.name.clone()),
                )
                .child(div().text_color(colors.ink_3).child(said))
        }))
}

impl Render for ImportScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = &t(cx).import;
        let colors = cx.theme().colors;
        let entity = cx.entity();
        let running = self.pending.is(RUN);

        let finish = {
            let entity = entity.clone();

            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                entity.update(cx, |_, cx| cx.emit(Imported));
            }
        };

        let decline = {
            let entity = entity.clone();
            let destination = self.destination.clone();

            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                if let Err(error) = data::first_launch::decline(&destination) {
                    log::warn!("the declined import was not remembered: {error}");
                }

                entity.update(cx, |_, cx| cx.emit(Imported));
            }
        };

        let source = Section::new(strings.source).child(Panel::new().child(Fact::new(
            self.plan.source.app_name,
            self.plan.source.path.display().to_string(),
        )));

        let mut screen = Screen::new("import", strings.title)
            .eyebrow(strings.eyebrow)
            .child(source);

        if let Some(Ok(report)) = &self.outcome {
            screen = screen
                .child(Section::new(strings.report).child(report_rows(report, cx)))
                .child(
                    div().pt(u(8.)).child(
                        Button::new("import-done", strings.done)
                            .variant(ButtonVariant::Inverse)
                            .on_click(finish),
                    ),
                );
        } else {
            if let Some(Err(error)) = &self.outcome {
                screen = screen.notice(Callout::new(CalloutTone::Danger, error.clone()));
            }

            screen = screen
                .children(
                    self.plan
                        .prompt
                        .as_ref()
                        .map(|prompt| Callout::new(CalloutTone::Info, prompt_sentence(prompt, cx))),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .pt(u(8.))
                        .child(
                            Button::new("import-run", strings.run)
                                .variant(ButtonVariant::Inverse)
                                .loading(running)
                                .on_click(move |_, _, cx| {
                                    entity.update(cx, |screen, cx| screen.run(cx));
                                }),
                        )
                        .child(
                            Button::new("import-skip", strings.skip)
                                .disabled(running)
                                .on_click(decline),
                        ),
                );
        }

        div()
            .flex()
            .flex_col()
            .size_full()
            .font_ui()
            .text_color(colors.ink)
            .bg(colors.base)
            .child(window_band())
            .child(div().flex_1().min_h_0().child(screen))
            .child(tooltip_layer(window, cx))
    }
}
