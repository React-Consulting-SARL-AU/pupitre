use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext, Context, Entity, Global, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, Task, Window, div,
    prelude::FluentBuilder, relative,
};
use ui::scale::u;
use ui::{
    ActiveTheme, ButtonVariant, IconButton, IconName, Label, ScrollArea, StatusDot, StatusShape,
    Tone, TypeExt,
};

use crate::i18n::{fill, locale, t};
use crate::runtime::Runtime;
use crate::views::files::removals::{Removal, Removals, Stage};
use crate::views::install::duration::human_ms;

const LIST_HEIGHT: f32 = 150.;
const TICK: Duration = Duration::from_secs(1);

struct Held(Entity<RemovalsPanel>);

impl Global for Held {}

/// What is being deleted on the servers, whatever the page and the server on screen; nothing while nothing is.
pub struct RemovalsPanel {
    removals: Entity<Removals>,
    folded: bool,
    clock: Option<Task<()>>,
    _changed: Subscription,
}

impl RemovalsPanel {
    pub fn get(removals: Entity<Removals>, cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let panel = cx.new(|cx| Self {
            _changed: cx.observe(&removals, |this: &mut Self, _, cx| {
                this.wind(cx);
                cx.notify();
            }),
            removals,
            folded: false,
            clock: None,
        });

        cx.set_global(Held(panel.clone()));
        panel
    }

    fn wind(&mut self, cx: &mut Context<Self>) {
        let counting = |this: &Self, cx: &App| {
            this.removals
                .read(cx)
                .list
                .iter()
                .any(|removal| removal.seen && matches!(removal.stage, Stage::Running))
        };

        if self.clock.is_some() || !counting(self, cx) {
            return;
        }

        self.clock = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;

                let goes_on = this.update(cx, |this, cx| {
                    cx.notify();

                    let counting = counting(this, cx);

                    if !counting {
                        this.clock = None;
                    }

                    counting
                });

                if !goes_on.unwrap_or_default() {
                    return;
                }
            }
        }));
    }
}

/// What the row says under the name, and what to do about a failure.
fn said(removal: &Removal, cx: &App) -> (SharedString, Option<SharedString>) {
    let words = &t(cx).files;
    let name = [("name", removal.name())];

    match &removal.stage {
        Stage::Waiting => (words.removal_waiting.into(), None),
        Stage::Running => {
            let lasted = cx
                .background_executor()
                .now()
                .saturating_duration_since(removal.since);
            let time = human_ms(locale(cx), lasted.as_millis() as u64);

            (fill(words.removal_running, &[("time", &time)]).into(), None)
        }
        Stage::Cut => (words.removal_cut.into(), None),
        Stage::Done { removed } => (
            locale(cx)
                .plural(words.removal_done, (*removed).max(1) as usize)
                .into(),
            None,
        ),
        Stage::Failed(problem) => {
            let (message, fix) = problem.said(t(cx));

            (
                format!("{}: {message}", fill(words.removal_failed, &name)).into(),
                fix,
            )
        }
        Stage::StillThere => (
            fill(words.removal_still_there, &name).into(),
            Some(words.removal_still_there_fix.into()),
        ),
    }
}

fn look(stage: &Stage) -> (StatusShape, Tone) {
    match stage {
        Stage::Waiting => (StatusShape::Ringed, Tone::Neutral),
        Stage::Running => (StatusShape::Breathing, Tone::Neutral),
        Stage::Cut => (StatusShape::Breathing, Tone::Warn),
        Stage::Done { .. } => (StatusShape::Filled, Tone::Ok),
        Stage::Failed(_) | Stage::StillThere => (StatusShape::Struck, Tone::Danger),
    }
}

fn row(removal: &Removal, removals: &Entity<Removals>, cx: &App) -> AnyElement {
    let words = &t(cx).files;
    let colors = cx.theme().colors;
    let (shape, tone) = look(&removal.stage);
    let (said, fix) = said(removal, cx);
    let failed = matches!(removal.stage, Stage::Failed(_) | Stage::StillThere);
    let id = removal.id;
    let server = Runtime::server(cx, &removal.server)
        .map_or_else(|| removal.server.clone(), |held| held.name);

    let gesture = |action: &'static str, icon: IconName, label: &'static str| {
        let removals = removals.clone();

        IconButton::new(format!("removal-{action}-{id}"), icon, label)
            .variant(ButtonVariant::Discreet)
            .glyph(11.)
            .on_click(move |_, _, cx| {
                removals.update(cx, |removals, cx| {
                    if action == "again" {
                        removals.again(id, cx);
                    } else {
                        removals.dismiss(id, cx);
                    }
                });
            })
    };

    div()
        .flex()
        .items_start()
        .gap_2()
        .px_3()
        .py_2()
        .debug_selector(|| format!("removal-{}", removal.path))
        .child(div().pt(u(5.)).child(StatusDot::new(shape, tone).size(8.)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_data()
                        .text_caption()
                        .text_color(colors.ink)
                        .child(removal.path.clone()),
                )
                .child(
                    div()
                        .text_caption()
                        .line_height(relative(1.5))
                        .text_color(if failed { colors.danger } else { colors.ink_3 })
                        .child(said),
                )
                .children(fix.map(|fix| {
                    div()
                        .text_caption()
                        .line_height(relative(1.5))
                        .text_color(colors.ink_3)
                        .child(fix)
                }))
                .child(
                    div()
                        .truncate()
                        .text_caption()
                        .text_color(colors.ink_4)
                        .child(server),
                ),
        )
        .when(failed || matches!(removal.stage, Stage::Cut), |row| {
            row.child(gesture("again", IconName::RotateCw, words.removal_again))
        })
        .when(
            !matches!(removal.stage, Stage::Waiting | Stage::Running),
            |row| row.child(gesture("dismiss", IconName::X, t(cx).common.hide)),
        )
        .into_any_element()
}

/// A failure is told even when it came at once.
fn told(removal: &&Removal) -> bool {
    removal.seen
        || matches!(
            removal.stage,
            Stage::Failed(_) | Stage::StillThere | Stage::Cut
        )
}

impl Render for RemovalsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let held = self.removals.read(cx);
        let words = &t(cx).files;
        let colors = cx.theme().colors;
        let folded = self.folded;

        let mut shown: Vec<&Removal> = held.list.iter().filter(told).collect();

        shown.sort_by_key(|removal| !matches!(removal.stage, Stage::Failed(_) | Stage::StillThere));

        let rows: Vec<AnyElement> = shown
            .into_iter()
            .enumerate()
            .map(|(index, removal)| {
                div()
                    .when(index > 0, |row| row.border_t_1().border_color(colors.line))
                    .child(row(removal, &self.removals, cx))
                    .into_any_element()
            })
            .collect();

        if rows.is_empty() {
            return div().into_any_element();
        }

        let toggle = IconButton::new(
            "removals-toggle",
            if folded {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            },
            words.removals_toggle,
        )
        .variant(ButtonVariant::Discreet)
        .glyph(12.)
        .on_click(cx.listener(|this, _, _, cx| {
            this.folded = !this.folded;
            cx.notify();
        }));

        let count = rows.len();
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
                    .child(Label::new(words.removals))
                    .child(
                        div()
                            .font_data()
                            .text_caption()
                            .text_color(colors.ink_3)
                            .child(count.to_string()),
                    ),
            )
            .child(toggle);

        let list = (!folded).then(|| {
            div().flex().flex_col().max_h(u(LIST_HEIGHT)).child(
                ScrollArea::new("removals-list")
                    .flex()
                    .flex_col()
                    .children(rows),
            )
        });

        div()
            .mx_2()
            .my_2()
            .flex_none()
            .flex()
            .flex_col()
            .rounded_md()
            .border_1()
            .border_color(colors.line)
            .bg(colors.base)
            .debug_selector(|| "removals-panel".to_owned())
            .child(header)
            .children(list)
            .into_any_element()
    }
}
