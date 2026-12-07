use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use agent_client::{AgentClient, Call, CallError};
use contract::ProjectLogsResult;
use contract::commands::follow_ran_its_course;
use contract::schema::ServiceLogsParams;
use futures::StreamExt;
use futures::channel::mpsc;
use futures::future::{Either, select};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Render, Styled, Task, Window, div};
use ui::scale::u;
use ui::tokens::RADIUS_MD;
use ui::{ActiveTheme, CheckLine, CopyButton, JournalPane, Section, TypeExt, WaitingLine};

use crate::i18n::{fill, locale, t};
use crate::journal::{JournalBuffer, pane_rows};
use crate::views::access::store::open_link;
use crate::views::scaffold::refused;

/// A service looping on an error writes megabytes.
const MAX_LINES: usize = 2000;
const TAIL: i64 = 120;

/// Electron's `ServiceJournal`: the service's journal followed for as long as its page is open.
pub struct ServiceJournal {
    client: Arc<AgentClient>,
    server: String,
    module: String,
    name: String,
    buffer: JournalBuffer,
    written: usize,
    follow: bool,
    ended: Option<CallError>,
    _follow: Option<Task<()>>,
}

impl ServiceJournal {
    pub fn new(
        client: Arc<AgentClient>,
        server: String,
        module: String,
        name: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut journal = Self {
            client,
            server,
            module,
            name,
            buffer: JournalBuffer::new(MAX_LINES),
            written: 0,
            follow: true,
            ended: None,
            _follow: None,
        };

        journal.start(cx);
        journal
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.buffer = JournalBuffer::new(MAX_LINES);
        self.written = 0;
        self.ended = None;
        cx.notify();

        let (sender, mut lines) = mpsc::unbounded::<String>();
        let client = self.client.clone();
        let server = self.server.clone();
        let params = ServiceLogsParams {
            id: self.module.clone(),
            lines: Some(TAIL),
            follow: Some(true),
        };

        self._follow = Some(cx.spawn(async move |this, cx| {
            let call = client.call::<ProjectLogsResult>(
                &server,
                "service.logs",
                params,
                Call::new().on_event(move |event| {
                    if let Some(line) = event.text("line") {
                        let _ = sender.unbounded_send(line.to_owned());
                    }
                }),
            );
            let drain = async {
                while let Some(line) = lines.next().await {
                    if this
                        .update(cx, |journal, cx| journal.take(&line, cx))
                        .is_err()
                    {
                        return;
                    }
                }
            };

            let started = Instant::now();

            match select(Box::pin(call), Box::pin(drain)).await {
                Either::Left((Err(error), _)) => {
                    let _ = this.update(cx, |journal, cx| {
                        journal.ended = Some(error);
                        cx.notify();
                    });
                }
                Either::Left((Ok(_), _)) if follow_ran_its_course(started.elapsed()) => {
                    let _ = this.update(cx, |journal, cx| journal.start(cx));
                }
                Either::Left(_) | Either::Right(_) => {}
            }
        }));
    }

    fn take(&mut self, line: &str, cx: &mut Context<Self>) {
        self.buffer.write(line);
        self.written += 1;
        cx.notify();
    }

    fn set_follow(&mut self, follow: bool, cx: &mut Context<Self>) {
        self.follow = follow;
        cx.notify();
    }
}

impl Render for ServiceJournal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.services;
        let colors = cx.theme().colors;
        let entity = cx.entity();
        let rows = Rc::new(pane_rows(&self.buffer, strings, locale(cx)));
        let count = rows.len();
        let whole: Vec<&str> = self.buffer.rows().map(|row| row.text.as_ref()).collect();

        let follower = entity.clone();
        let actions = div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                CheckLine::new("service-journal-follow", words.journal_follow, self.follow)
                    .small()
                    .on_change(move |checked, _, cx| {
                        follower.update(cx, |journal, cx| journal.set_follow(checked, cx));
                    }),
            )
            .child(
                CopyButton::new(
                    "service-journal-copy",
                    words.journal_copy_all,
                    strings.common.copied,
                    whole.join("\n"),
                )
                .disabled(count == 0),
            );

        let mut section = Section::new(words.journal_title).action(actions);

        if count > 0 {
            section = section.aside(
                div()
                    .font_data()
                    .text_caption()
                    .text_color(colors.ink_3)
                    .child(locale(cx).plural(words.journal_lines, count)),
            );
        }

        if let Some(error) = self.ended.as_ref() {
            let restarter = entity.clone();

            section = section.child(refused("service-journal-refused", error, cx).retry(
                strings.common.retry,
                move |_, cx| {
                    restarter.update(cx, |journal, cx| journal.start(cx));
                },
            ));
        }

        let cut = (self.written > MAX_LINES).then(|| {
            div()
                .pb_2()
                .mb_2()
                .border_b_1()
                .border_color(colors.line)
                .text_caption()
                .text_color(colors.ink_3)
                .child(fill(
                    words.journal_cut,
                    &[("count", &MAX_LINES.to_string())],
                ))
        });

        let body: AnyElement = if count == 0 && self.ended.is_none() {
            WaitingLine::new(
                "service-journal-waiting",
                fill(words.journal_waiting, &[("name", &self.name)]),
            )
            .into_any_element()
        } else {
            let follower = entity.clone();

            JournalPane::new("service-journal-rows", words.journal_title, rows)
                .follow(self.follow)
                .on_follow_change(move |follow, _, cx| {
                    follower.update(cx, |journal, cx| journal.set_follow(follow, cx));
                })
                .on_open(|address, _, cx| open_link(address, cx))
                .into_any_element()
        };

        section.child(
            div()
                .flex()
                .flex_col()
                .h(u(320.))
                .p_3()
                .rounded(u(RADIUS_MD))
                .border_1()
                .border_color(colors.line)
                .bg(colors.sunken)
                .children(cut)
                .child(div().flex_1().min_h_0().child(body)),
        )
    }
}
