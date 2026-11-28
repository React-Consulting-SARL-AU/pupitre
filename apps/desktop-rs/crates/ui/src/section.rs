use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, Refineable, RenderOnce,
    SharedString, StyleRefinement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::label::Label;
use crate::scale::u;
use crate::theme::ActiveTheme;

/// A titled block of a page: its caption, what qualifies it, and the gestures that concern it alone.
#[derive(IntoElement)]
pub struct Section {
    title: SharedString,
    aside: Option<AnyElement>,
    actions: Vec<AnyElement>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl Section {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            aside: None,
            actions: Vec::new(),
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    pub fn aside(mut self, aside: impl IntoElement) -> Self {
        self.aside = Some(aside.into_any_element());
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }
}

impl Styled for Section {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Section {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Section {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ink_4 = cx.theme().colors.ink_4;
        let caption = div()
            .flex()
            .min_w_0()
            .items_center()
            .gap_2()
            .child(Label::new(self.title))
            .when_some(self.aside, |caption, aside| {
                caption
                    .child(div().text_color(ink_4).child("·"))
                    .child(div().min_w_0().overflow_hidden().child(aside))
            });

        let head = div()
            .debug_selector(|| SECTION_HEAD.into())
            .flex()
            .flex_wrap()
            .min_h(u(28.))
            .items_center()
            .justify_between()
            .gap_3()
            .child(caption)
            .when(!self.actions.is_empty(), |head| {
                head.child(
                    div()
                        .debug_selector(|| SECTION_ACTIONS.into())
                        .flex()
                        .flex_wrap()
                        .max_w_full()
                        .items_center()
                        .gap_2()
                        .children(self.actions),
                )
            });

        let mut section = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(head)
            .children(self.children);

        section.style().refine(&self.style);
        section
    }
}

pub(crate) const SECTION_HEAD: &str = "section-head";
pub(crate) const SECTION_ACTIONS: &str = "section-actions";
