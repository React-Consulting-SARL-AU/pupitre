use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, ElementId, FontWeight, IntoElement, ParentElement, RenderOnce, SharedString,
    Styled, Window, div, prelude::FluentBuilder, relative,
};

use crate::button::{Button, ButtonSize, ButtonVariant};
use crate::callout::{Callout, CalloutTone};
use crate::focus::child_id;
use crate::icon::IconName;
use crate::scale::u;
use crate::status_dot::{StatusDot, StatusShape, Tone};
use crate::theme::ActiveTheme;
use crate::tokens::RADIUS_MD;
use crate::typography::TypeExt;

type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// Turns a count of milliseconds into words in the screen's language, as the app's `human_ms` does.
type DurationWords = Rc<dyn Fn(u64) -> SharedString>;

/// A refusal of the agent as it said it: its message, its `fix`, and a retry when one makes sense.
#[derive(IntoElement)]
pub struct ErrorNotice {
    id: ElementId,
    message: SharedString,
    fix: Option<SharedString>,
    retry: Option<(SharedString, Act)>,
    retrying: bool,
    dismiss: Option<(SharedString, Act)>,
    bare: bool,
}

impl ErrorNotice {
    pub fn new(id: impl Into<ElementId>, message: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            message: message.into(),
            fix: None,
            retry: None,
            retrying: false,
            dismiss: None,
            bare: false,
        }
    }

    pub fn fix(mut self, fix: Option<impl Into<SharedString>>) -> Self {
        self.fix = fix.map(Into::into);
        self
    }

    pub fn retry(
        mut self,
        label: impl Into<SharedString>,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.retry = Some((label.into(), Rc::new(handler)));
        self
    }

    /// For a replay tracked outside the gesture that started it.
    pub fn retrying(mut self, retrying: bool) -> Self {
        self.retrying = retrying;
        self
    }

    pub fn dismiss(
        mut self,
        label: impl Into<SharedString>,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.dismiss = Some((label.into(), Rc::new(handler)));
        self
    }

    /// Inside a panel, which already draws the frame.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }
}

impl RenderOnce for ErrorNotice {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mut callout = Callout::new(CalloutTone::Danger, self.message).fix(self.fix);

        if let Some((label, retry)) = self.retry {
            callout = callout.action(
                Button::new(child_id(&self.id, "retry"), label)
                    .icon(IconName::RotateCw)
                    .size(ButtonSize::Sm)
                    .loading(self.retrying)
                    .on_click(move |_, window, cx| retry(window, cx)),
            );
        }
        if let Some((label, dismiss)) = self.dismiss {
            callout = callout.dismiss(label, move |window, cx| dismiss(window, cx));
        }
        if self.bare {
            callout = callout.bare();
        }

        callout
    }
}

/// A step that failed: the refusal, and under it the journal that tells what happened, folded.
#[derive(IntoElement)]
pub struct StepFailure {
    id: ElementId,
    notice: ErrorNotice,
    journal: Option<(SharedString, SharedString, AnyElement)>,
}

impl StepFailure {
    pub fn new(id: impl Into<ElementId>, notice: ErrorNotice) -> Self {
        Self {
            id: id.into(),
            notice,
            journal: None,
        }
    }

    /// `show` and `hide` name the button that unfolds and folds the journal.
    pub fn journal(
        mut self,
        show: impl Into<SharedString>,
        hide: impl Into<SharedString>,
        journal: impl IntoElement,
    ) -> Self {
        self.journal = Some((show.into(), hide.into(), journal.into_any_element()));
        self
    }
}

impl RenderOnce for StepFailure {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = window.use_keyed_state(child_id(&self.id, "open"), cx, |_, _| false);
        let shown = *open.read(cx);

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.notice)
            .when_some(self.journal, |failure, (show, hide, journal)| {
                failure.child(
                    div()
                        .child(
                            Button::new(
                                child_id(&self.id, "journal"),
                                if shown { hide } else { show },
                            )
                            .icon(IconName::ScrollText)
                            .size(ButtonSize::Sm)
                            .variant(ButtonVariant::Discreet)
                            .on_click(move |_, _, cx| {
                                open.update(cx, |open, cx| {
                                    *open = !*open;
                                    cx.notify();
                                })
                            }),
                        )
                        .when(shown, |fold| fold.child(div().mt_2().child(journal))),
                )
            })
    }
}

/// How far a phase of waited-for work has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhaseState {
    Done,
    Running,
    Ahead,
}

/// Work the screen waits for, said in a title, with its phases ticking by and, past two seconds, how long.
#[derive(IntoElement)]
pub struct WaitingNotice {
    id: ElementId,
    title: SharedString,
    detail: Option<SharedString>,
    phases: Vec<(SharedString, PhaseState)>,
    words: Option<DurationWords>,
    since: Option<Instant>,
}

const COUNTED_FROM: Duration = Duration::from_secs(2);
const TICK: Duration = Duration::from_millis(100);

impl WaitingNotice {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            detail: None,
            phases: Vec::new(),
            words: None,
            since: None,
        }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn phase(mut self, label: impl Into<SharedString>, state: PhaseState) -> Self {
        self.phases.push((label.into(), state));
        self
    }

    /// Shows the time spent once it passes two seconds, in the words this gives.
    pub fn elapsed(mut self, words: impl Fn(u64) -> SharedString + 'static) -> Self {
        self.words = Some(Rc::new(words));
        self
    }

    /// Counts from this moment instead of from the first draw: a wait left and found again keeps its length.
    pub fn since(mut self, since: Instant) -> Self {
        self.since = Some(since);
        self
    }
}

impl RenderOnce for WaitingNotice {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let elapsed = self
            .words
            .map(|words| (live_elapsed(&self.id, self.since, window, cx), words));

        let phases = self
            .phases
            .into_iter()
            .enumerate()
            .map(|(index, (label, state))| {
                let (shape, ink) = match state {
                    PhaseState::Done => (StatusShape::Filled, colors.ink_3),
                    PhaseState::Running => (StatusShape::Breathing, colors.ink),
                    PhaseState::Ahead => (StatusShape::Empty, colors.ink_4),
                };

                div()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .py_1()
                    .child(StatusDot::new(shape, Tone::Neutral).size(9.).id(
                        ElementId::NamedInteger(format!("{}-phase", self.id).into(), index as u64),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_small()
                            .text_color(ink)
                            .when(state == PhaseState::Running, |line| {
                                line.font_weight(FontWeight::MEDIUM)
                            })
                            .child(label),
                    )
            });
        let phases: Vec<_> = phases.collect();

        div()
            .rounded(u(RADIUS_MD))
            .border_1()
            .border_color(colors.line)
            .bg(colors.surface)
            .shadow(theme.raised.clone())
            .p_4()
            .font_ui()
            .text_control()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div().pt_1().child(
                            StatusDot::new(StatusShape::Breathing, Tone::Neutral)
                                .size(12.)
                                .id(child_id(&self.id, "dot")),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(colors.ink)
                                    .child(self.title),
                            )
                            .when_some(self.detail, |words, detail| {
                                words.child(
                                    div()
                                        .mt_1()
                                        .line_height(relative(1.625))
                                        .text_color(colors.ink_3)
                                        .child(detail),
                                )
                            }),
                    )
                    .when_some(
                        elapsed.filter(|(since, _)| *since >= COUNTED_FROM),
                        |head, (since, words)| {
                            head.child(
                                div()
                                    .flex_none()
                                    .font_data()
                                    .text_small()
                                    .text_color(colors.ink_3)
                                    .child(words(since.as_millis() as u64)),
                            )
                        },
                    ),
            )
            .when(!phases.is_empty(), |notice| {
                notice.child(
                    div()
                        .mt_4()
                        .pt_3()
                        .border_t_1()
                        .border_color(colors.line)
                        .flex()
                        .flex_col()
                        .children(phases),
                )
            })
    }
}

/// The time since this element first showed, drawn again every tenth of a second while it shows.
fn live_elapsed(
    id: &ElementId,
    since: Option<Instant>,
    window: &mut Window,
    cx: &mut App,
) -> Duration {
    let shown = window
        .use_keyed_state(child_id(id, "since"), cx, |_, cx| {
            cx.background_executor().now()
        })
        .read(cx)
        .to_owned();
    let now: Instant = cx.background_executor().now();
    let view = window.current_view();

    // Held in element state: the ticking stops as soon as the element is no longer drawn.
    window.use_keyed_state(child_id(id, "tick"), cx, move |window, cx| {
        window.spawn(cx, async move |cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if cx.update(|_, cx| cx.notify(view)).is_err() {
                    break;
                }
            }
        })
    });

    now.saturating_duration_since(since.unwrap_or(shown))
}

/// Counts from the moment it shows: the agent only gives a step's length once it is over.
#[derive(IntoElement)]
pub struct LiveDuration {
    id: ElementId,
    words: DurationWords,
}

impl LiveDuration {
    pub fn new(id: impl Into<ElementId>, words: impl Fn(u64) -> SharedString + 'static) -> Self {
        Self {
            id: id.into(),
            words: Rc::new(words),
        }
    }
}

impl RenderOnce for LiveDuration {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let since = live_elapsed(&self.id, None, window, cx);

        div().child((self.words)(since.as_millis() as u64))
    }
}
