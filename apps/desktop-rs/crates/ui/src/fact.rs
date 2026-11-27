use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::label::Label;
use crate::theme::ActiveTheme;
use crate::typography::TypeExt;

/// Below this window width a fact list stacks its facts, as Electron's `sm:` breakpoint does.
const SIDE_BY_SIDE_FROM: f32 = 640.;

/// A datum and its caption: the value in `font-data`, because it is something a person copies or compares;
/// a long value wraps rather than runs past its column.
#[derive(IntoElement)]
pub struct Fact {
    label: SharedString,
    value: AnyElement,
    detail: Option<SharedString>,
    prose: bool,
}

impl Fact {
    pub fn new(label: impl Into<SharedString>, value: impl IntoElement) -> Self {
        Self {
            label: label.into(),
            value: value.into_any_element(),
            detail: None,
            prose: false,
        }
    }

    /// A second, quieter reading under the value.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// A value that is a sentence rather than something to copy.
    pub fn prose(mut self) -> Self {
        self.prose = true;
        self
    }
}

impl RenderOnce for Fact {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;

        div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(Label::new(self.label))
            .child(
                div()
                    .mt_1()
                    .min_w_0()
                    .text_color(colors.ink_2)
                    .map(|value| {
                        if self.prose {
                            value.font_ui().text_control()
                        } else {
                            value.font_data().text_small()
                        }
                    })
                    .child(self.value),
            )
            .when_some(self.detail, |fact, detail| {
                fact.child(
                    div()
                        .mt(px(2.))
                        .font_data()
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(detail),
                )
            })
    }
}

/// Facts side by side, two to a row by default, each taking an equal share; stacked in a narrow window.
#[derive(IntoElement, Default)]
pub struct FactList {
    columns: usize,
    facts: Vec<(AnyElement, bool)>,
}

impl FactList {
    pub fn new() -> Self {
        Self {
            columns: 2,
            facts: Vec::new(),
        }
    }

    pub fn columns(mut self, columns: usize) -> Self {
        self.columns = columns.max(1);
        self
    }

    /// A fact that takes a whole row, such as a path.
    pub fn wide(mut self, fact: impl IntoElement) -> Self {
        self.facts.push((fact.into_any_element(), true));
        self
    }
}

impl ParentElement for FactList {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.facts
            .extend(elements.into_iter().map(|fact| (fact, false)));
    }
}

impl RenderOnce for FactList {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let narrow = window.viewport_size().width < px(SIDE_BY_SIDE_FROM);
        let columns = if narrow { 1 } else { self.columns.max(1) };
        let mut rows: Vec<Vec<AnyElement>> = Vec::new();

        for (fact, wide) in self.facts {
            let full = rows.last().is_none_or(|row| row.len() >= columns);

            if wide {
                rows.push(vec![fact]);
                rows.push(Vec::new());
            } else if full {
                rows.push(vec![fact]);
            } else if let Some(row) = rows.last_mut() {
                row.push(fact);
            }
        }

        let rows = rows
            .into_iter()
            .filter(|row| !row.is_empty())
            .enumerate()
            .map(|(index, row)| {
                div()
                    .debug_selector(move || format!("fact-row-{index}"))
                    .flex()
                    .gap(px(24.))
                    .children(
                        row.into_iter()
                            .map(|fact| div().flex_1().min_w_0().child(fact)),
                    )
            });

        div().flex().flex_col().gap_4().children(rows)
    }
}
