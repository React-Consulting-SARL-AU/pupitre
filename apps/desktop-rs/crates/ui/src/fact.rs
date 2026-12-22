use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window, div, prelude::FluentBuilder, relative,
};

use crate::clipped::Clipped;
use crate::label::Label;
use crate::scale::u;
use crate::theme::ActiveTheme;
use crate::typography::TypeExt;

/// The narrowest a fact gets beside another: narrower, the list wraps it under, whatever the window's width,
/// so a caption is never cut inside a word.
const FACT_MIN: f32 = 160.;

/// A datum and its caption: the value in `font-data`, because it is something a person copies or compares;
/// a long value wraps rather than runs past its column.
#[derive(IntoElement)]
pub struct Fact {
    label: SharedString,
    value: AnyElement,
    detail: Option<SharedString>,
    noted: bool,
    prose: bool,
}

impl Fact {
    pub fn new(label: impl Into<SharedString>, value: impl IntoElement) -> Self {
        Self {
            label: label.into(),
            value: value.into_any_element(),
            detail: None,
            noted: false,
            prose: false,
        }
    }

    /// A value that is one token, as an address, a host, a path or a version: on one line, cut with its whole
    /// text in a bubble rather than broken inside.
    pub fn token(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> Self {
        Self::new(label, Clipped::new(id, value))
    }

    /// A second, quieter reading under the value.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// A sentence under the value, set in the interface's face where a `detail` is data.
    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.detail = Some(note.into());
        self.noted = true;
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
                        .mt(u(2.))
                        .map(|line| {
                            if self.noted {
                                line.font_ui()
                            } else {
                                line.font_data()
                            }
                        })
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
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        // A share a little under 1/n leaves room for the gaps: n facts fit a row while each keeps its minimum,
        // and the list's own width, not the window's, decides when they wrap.
        let share = 0.9 / self.columns.max(1) as f32;
        let facts = self
            .facts
            .into_iter()
            .enumerate()
            .map(|(index, (fact, wide))| {
                div()
                    .debug_selector(move || format!("{FACT}-{index}"))
                    .min_w_0()
                    .map(|cell| {
                        if wide {
                            cell.w_full()
                        } else {
                            cell.flex_grow(1.)
                                .flex_basis(relative(share))
                                .min_w(u(FACT_MIN))
                        }
                    })
                    .child(fact)
            });

        div()
            .flex()
            .flex_wrap()
            .gap_x(u(24.))
            .gap_y_4()
            .children(facts)
    }
}

pub(crate) const FACT: &str = "fact";
