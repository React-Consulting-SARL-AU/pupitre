use std::time::Duration;

use gpui::{
    Animation, AnimationExt, App, DefiniteLength, ElementId, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, relative,
};

use crate::scale::u;
use crate::spinner::WaitingLine;
use crate::status_dot::breathe;
use crate::theme::ActiveTheme;
use crate::tokens::{MOTION_BREATHE, RADIUS_MD, RADIUS_SM, SPACE_GUTTER};

/// A grey shape where a value will land, breathing until it does.
#[derive(IntoElement)]
pub struct Skeleton {
    id: ElementId,
    width: DefiniteLength,
    height: f32,
    round: bool,
}

impl Skeleton {
    pub fn new(id: impl Into<ElementId>, width: impl Into<DefiniteLength>, height: f32) -> Self {
        Self {
            id: id.into(),
            width: width.into(),
            height,
            round: false,
        }
    }

    pub fn round(mut self) -> Self {
        self.round = true;
        self
    }
}

impl RenderOnce for Skeleton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = div()
            .flex_none()
            .w(self.width)
            .h(u(self.height))
            .bg(cx.theme().colors.raised)
            .map(|shape| {
                if self.round {
                    shape.rounded_full()
                } else {
                    shape.rounded(u(RADIUS_SM))
                }
            });

        if cx.reduce_motion() {
            return shape.into_any_element();
        }

        shape
            .with_animation(
                self.id,
                Animation::new(Duration::from_millis(MOTION_BREATHE.millis))
                    .repeat()
                    .with_easing(breathe),
                |shape, delta| shape.opacity(delta),
            )
            .into_any_element()
    }
}

const WIDTHS: [f32; 4] = [0.4, 1. / 3., 0.5, 0.25];

fn frame(cx: &App) -> gpui::Div {
    let theme = cx.theme();

    div()
        .overflow_hidden()
        .rounded(u(RADIUS_MD))
        .border_1()
        .border_color(theme.colors.line)
        .bg(theme.colors.surface)
        .shadow(theme.raised.clone())
}

/// Rows of a list still being read; `label` is what an assistive reader announces meanwhile.
#[derive(IntoElement)]
pub struct SkeletonRows {
    id: ElementId,
    label: SharedString,
    rows: usize,
    framed: bool,
}

impl SkeletonRows {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, rows: usize) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            rows,
            framed: true,
        }
    }

    pub fn framed(mut self, framed: bool) -> Self {
        self.framed = framed;
        self
    }
}

impl RenderOnce for SkeletonRows {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let line = cx.theme().colors.line;
        let id = self.id.clone();
        let rows = (0..self.rows).map(|row| {
            let part =
                |name: &str| ElementId::NamedInteger(format!("{id}-{name}").into(), row as u64);

            div()
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .py(u(14.))
                .when(row + 1 < self.rows, |row| {
                    row.border_b_1().border_color(line)
                })
                .child(Skeleton::new(part("dot"), u(14.), 14.).round())
                .child(Skeleton::new(
                    part("name"),
                    relative(WIDTHS[row % WIDTHS.len()]),
                    14.,
                ))
                .child(div().flex_1())
                .child(Skeleton::new(part("pill"), u(64.), 20.).round())
        });

        let shell = if self.framed { frame(cx) } else { div() };

        shell.id(self.id).aria_label(self.label).children(rows)
    }
}

/// A block of a card still being read: the sentence that says so, and lines holding the room of what comes.
#[derive(IntoElement)]
pub struct SkeletonLines {
    id: ElementId,
    label: SharedString,
    lines: usize,
}

impl SkeletonLines {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, lines: usize) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            lines,
        }
    }
}

impl RenderOnce for SkeletonLines {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let id = self.id.clone();
        let lines = (0..self.lines).map(|line| {
            Skeleton::new(
                ElementId::NamedInteger(format!("{id}-line").into(), line as u64),
                relative(WIDTHS[line % WIDTHS.len()] + 0.3),
                12.,
            )
        });

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(WaitingLine::new(self.id, self.label))
            .children(lines)
    }
}

/// Cards of a page still being read; `label` is what an assistive reader announces meanwhile.
#[derive(IntoElement)]
pub struct SkeletonCards {
    id: ElementId,
    label: SharedString,
    cards: usize,
}

impl SkeletonCards {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, cards: usize) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            cards,
        }
    }
}

impl RenderOnce for SkeletonCards {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id.clone();
        let cards = (0..self.cards).map(|card| {
            let part =
                |name: &str| ElementId::NamedInteger(format!("{id}-{name}").into(), card as u64);

            frame(cx)
                .flex()
                .flex_col()
                .gap_3()
                .p_4()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(Skeleton::new(part("dot"), u(16.), 16.).round())
                        .child(Skeleton::new(part("title"), relative(1. / 3.), 14.)),
                )
                .child(Skeleton::new(part("line"), relative(0.75), 12.))
                .child(Skeleton::new(part("short"), relative(0.5), 12.))
        });

        div()
            .id(self.id)
            .aria_label(self.label)
            .flex()
            .flex_col()
            .gap(u(SPACE_GUTTER))
            .children(cards)
    }
}
