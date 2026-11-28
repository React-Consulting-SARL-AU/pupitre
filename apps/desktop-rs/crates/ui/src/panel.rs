use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Refineable,
    RenderOnce, SharedString, StyleRefinement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::clipped::Clipped;
use crate::focus::child_id;
use crate::scale::u;
use crate::theme::ActiveTheme;
use crate::tokens::RADIUS_MD;
use crate::typography::TypeExt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Inset {
    None,
    Sm,
    #[default]
    Md,
    Lg,
}

/// A surface laid on the page by a soft shadow: `md` corners, a line, never a hand-placed card.
#[derive(IntoElement)]
pub struct Panel {
    inset: Inset,
    list: bool,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl Panel {
    pub fn new() -> Self {
        Self {
            inset: Inset::Md,
            list: false,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    pub fn inset(mut self, inset: Inset) -> Self {
        self.inset = inset;
        self
    }

    /// Rows separated by a line, edge to edge.
    pub fn list(mut self) -> Self {
        self.list = true;
        self
    }
}

impl Default for Panel {
    fn default() -> Self {
        Self::new()
    }
}

impl Styled for Panel {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Panel {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Panel {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let line = theme.colors.line;
        let count = self.children.len();
        let mut frame = div()
            .flex()
            .flex_col()
            .rounded(u(RADIUS_MD))
            .border_1()
            .border_color(line)
            .bg(theme.colors.surface)
            .shadow(theme.raised.clone());

        frame = match (self.list, self.inset) {
            (true, _) | (false, Inset::None) => frame.overflow_hidden(),
            (false, Inset::Sm) => frame.px(u(16.)).py(u(14.)),
            (false, Inset::Md) => frame.p(u(20.)),
            (false, Inset::Lg) => frame.p(u(24.)),
        };

        frame.style().refine(&self.style);

        if !self.list {
            return frame.children(self.children);
        }

        frame.children(self.children.into_iter().enumerate().map(|(index, row)| {
            div()
                .when(index + 1 < count, |row| row.border_b_1().border_color(line))
                .child(row)
                .into_any_element()
        }))
    }
}

/// A row of a list panel: a mark, a name with what qualifies it, and the gestures at its end.
/// When the row narrows, the words give way to an ellipsis; the gestures keep their size.
#[derive(IntoElement)]
pub struct ListRow {
    id: ElementId,
    leading: Option<AnyElement>,
    title: SharedString,
    detail: Option<SharedString>,
    trailing: Vec<AnyElement>,
}

impl ListRow {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            leading: None,
            title: title.into(),
            detail: None,
            trailing: Vec::new(),
        }
    }

    pub fn leading(mut self, leading: impl IntoElement) -> Self {
        self.leading = Some(leading.into_any_element());
        self
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing.push(trailing.into_any_element());
        self
    }
}

impl RenderOnce for ListRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;

        div()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py(u(14.))
            .min_w_0()
            .children(self.leading.map(|leading| div().flex_none().child(leading)))
            .child(
                div()
                    .debug_selector(|| ROW_WORDS.into())
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(u(2.))
                    .child(
                        div()
                            .flex()
                            .text_control()
                            .text_color(colors.ink)
                            .child(Clipped::new(child_id(&self.id, "title"), self.title)),
                    )
                    .when_some(self.detail, |words, detail| {
                        words.child(
                            div()
                                .flex()
                                .font_data()
                                .text_small()
                                .text_color(colors.ink_3)
                                .child(Clipped::new(child_id(&self.id, "detail"), detail)),
                        )
                    }),
            )
            .when(!self.trailing.is_empty(), |row| {
                row.child(
                    div()
                        .debug_selector(|| ROW_GESTURES.into())
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .children(self.trailing),
                )
            })
    }
}

pub(crate) const ROW_WORDS: &str = "list-row-words";
pub(crate) const ROW_GESTURES: &str = "list-row-gestures";
