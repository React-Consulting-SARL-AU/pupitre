use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, relative,
};

use crate::details::{Toggle, fold_chevron, fold_state};
use crate::focus::{child_id, ring};
use crate::label::Label;
use crate::scale::u;
use crate::theme::ActiveTheme;
use crate::tokens::RADIUS_SM;
use crate::typography::TypeExt;

/// Electron's `FoldingSection`: a section whose caption folds what it holds; held by the caller or by itself.
#[derive(IntoElement)]
pub struct FoldingSection {
    id: ElementId,
    title: SharedString,
    aside: Option<AnyElement>,
    actions: Vec<AnyElement>,
    open: bool,
    on_toggle: Option<Toggle>,
    children: Vec<AnyElement>,
}

impl FoldingSection {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            aside: None,
            actions: Vec::new(),
            open: false,
            on_toggle: None,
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

    /// The state when the caller holds it through `on_toggle`, else the state it starts in.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for FoldingSection {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for FoldingSection {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let (open, flip) = fold_state(&self.id, self.open, self.on_toggle, window, cx);

        let trigger = gpui_base::Button::new(child_id(&self.id, "caption"))
            .accessibility_label(self.title.clone())
            .aria_expanded(open)
            .flex()
            .flex_none()
            .items_center()
            .justify_start()
            .gap_2()
            .min_h(u(28.))
            .px(u(6.))
            .mx(u(-6.))
            .rounded(u(RADIUS_SM))
            .cursor_pointer()
            .hover(|style| style.bg(colors.raised))
            .focus_visible(|style| style.shadow(ring(&theme)))
            .on_click(move |_: &ClickEvent, window, cx| flip(window, cx))
            .child(fold_chevron(open, 13., colors.ink_3))
            .child(Label::new(self.title))
            .when_some(self.aside, |caption, aside| {
                caption
                    .child(div().text_color(colors.ink_4).child("·"))
                    .child(div().min_w_0().overflow_hidden().child(aside))
            });

        let head = div()
            .flex()
            .flex_wrap()
            .min_h(u(28.))
            .items_center()
            .justify_between()
            .gap_3()
            .child(div().flex().min_w_0().child(trigger))
            .when(!self.actions.is_empty(), |head| {
                head.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .max_w_full()
                        .items_center()
                        .gap_2()
                        .children(self.actions),
                )
            });

        div()
            .id(self.id)
            .flex()
            .flex_col()
            .gap_4()
            .child(head)
            .when(open, |section| {
                section.child(
                    div()
                        .debug_selector(|| FOLDED_BODY.into())
                        .flex()
                        .flex_col()
                        .gap_4()
                        .children(self.children),
                )
            })
    }
}

/// A row of a list panel that unfolds its card under it, as a connection does: a mark, a name,
/// a line on its state, and the chevron at the end.
#[derive(IntoElement)]
pub struct FoldingRow {
    id: ElementId,
    title: SharedString,
    leading: Option<AnyElement>,
    detail: Option<AnyElement>,
    open: bool,
    on_toggle: Option<Toggle>,
    body: Vec<AnyElement>,
}

impl FoldingRow {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            leading: None,
            detail: None,
            open: false,
            on_toggle: None,
            body: Vec::new(),
        }
    }

    pub fn leading(mut self, leading: impl IntoElement) -> Self {
        self.leading = Some(leading.into_any_element());
        self
    }

    /// Under the name, in small words, such as a status dot and who the connection is held by.
    pub fn detail(mut self, detail: impl IntoElement) -> Self {
        self.detail = Some(detail.into_any_element());
        self
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for FoldingRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for FoldingRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let (open, flip) = fold_state(&self.id, self.open, self.on_toggle, window, cx);

        let trigger = gpui_base::Button::new(child_id(&self.id, "line"))
            .accessibility_label(self.title.clone())
            .aria_expanded(open)
            .w_full()
            .flex()
            .items_center()
            .justify_start()
            .gap_3()
            .px_5()
            .py(u(14.))
            .cursor_pointer()
            .hover(|style| style.bg(colors.raised))
            .focus_visible(|style| style.shadow(ring(&theme)))
            .on_click(move |_: &ClickEvent, window, cx| flip(window, cx))
            .children(self.leading.map(|leading| div().flex_none().child(leading)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_control()
                            .text_color(colors.ink)
                            .child(self.title),
                    )
                    .when_some(self.detail, |words, detail| {
                        words.child(
                            div()
                                .mt(u(2.))
                                .flex()
                                .items_center()
                                .gap(u(6.))
                                .min_w_0()
                                .text_small()
                                .text_color(colors.ink_3)
                                .child(detail),
                        )
                    }),
            )
            .child(fold_chevron(open, 14., colors.ink_3));

        div()
            .id(self.id)
            .w_full()
            .flex()
            .flex_col()
            .child(trigger)
            .when(open, |row| {
                row.child(
                    div()
                        .debug_selector(|| FOLDED_BODY.into())
                        .px_5()
                        .pt_1()
                        .pb_5()
                        .line_height(relative(1.5))
                        .children(self.body),
                )
            })
    }
}

pub(crate) const FOLDED_BODY: &str = "folded-body";

#[cfg(test)]
mod tests {
    use gpui::{Context, Modifiers, Render, TestAppContext, point, px};

    use super::*;
    use crate::panel::Panel;
    use crate::testing::{press, rooted};

    struct Sections;

    impl Render for Sections {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().p_4().w(u(480.)).child(
                FoldingSection::new("advanced", "Advanced")
                    .child(div().h(u(40.)).child("Port, user, key")),
            )
        }
    }

    #[gpui::test]
    fn a_folding_section_opens_under_its_caption_by_pointer_and_keyboard(cx: &mut TestAppContext) {
        let (_, cx) = rooted(cx, |_, _| Sections);

        assert!(cx.debug_bounds(FOLDED_BODY).is_none(), "folded at first");

        cx.simulate_click(point(px(30.), px(30.)), Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds(FOLDED_BODY).is_some());

        press("enter", cx);
        assert!(
            cx.debug_bounds(FOLDED_BODY).is_none(),
            "the focused caption folds it again"
        );
    }

    struct Rows;

    impl Render for Rows {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(u(480.)).child(
                Panel::new().list().child(
                    FoldingRow::new("github", "GitHub")
                        .detail(div().child("Held by jordan"))
                        .child(div().h(u(60.)).child("The connection's card")),
                ),
            )
        }
    }

    #[gpui::test]
    fn a_folding_row_unfolds_its_card_under_it(cx: &mut TestAppContext) {
        let (_, cx) = rooted(cx, |_, _| Rows);

        cx.simulate_click(point(px(100.), px(20.)), Modifiers::none());
        cx.run_until_parked();

        let body = cx.debug_bounds(FOLDED_BODY).expect("the card shows");

        assert!(body.top() > px(40.), "under the line, not over it");
    }
}
