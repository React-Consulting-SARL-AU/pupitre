use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px, svg,
};

use crate::focus::{child_id, ring};
use crate::icon::IconName;
use crate::scale::u;
use crate::status_dot::{StatusDot, StatusShape, Tone};
use crate::theme::ActiveTheme;
use crate::tokens::RADIUS_MD;
use crate::typography::TypeExt;

type Go = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Rail,
    Numbered,
}

/// Where a step stands against the current one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stand {
    Done,
    Current,
    Ahead,
}

/// The steps of a flow and where the reader is in it. Two shapes, as in Electron: the onboarding's rail
/// (dots on a line, top to bottom) and a wizard's numbered row, whose done steps can be gone back to.
#[derive(IntoElement)]
pub struct Steps {
    id: ElementId,
    label: SharedString,
    shape: Shape,
    steps: Vec<SharedString>,
    current: usize,
    under_current: Option<AnyElement>,
    on_go: Option<Go>,
}

impl Steps {
    /// A column of dots joined by a line, as the onboarding's rail.
    pub fn rail(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::shaped(id, label, Shape::Rail)
    }

    /// A row of numbered marks joined by short lines, as a setup wizard's head.
    pub fn numbered(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::shaped(id, label, Shape::Numbered)
    }

    fn shaped(id: impl Into<ElementId>, label: impl Into<SharedString>, shape: Shape) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            shape,
            steps: Vec::new(),
            current: 0,
            under_current: None,
            on_go: None,
        }
    }

    pub fn step(mut self, label: impl Into<SharedString>) -> Self {
        self.steps.push(label.into());
        self
    }

    pub fn current(mut self, index: usize) -> Self {
        self.current = index;
        self
    }

    /// Under the current step of a rail, such as the stages of the server step.
    pub fn under_current(mut self, detail: impl IntoElement) -> Self {
        self.under_current = Some(detail.into_any_element());
        self
    }

    /// A done step of a numbered row becomes a gesture that goes back to it.
    pub fn on_go(mut self, go: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_go = Some(Rc::new(go));
        self
    }

    fn stand(&self, index: usize) -> Stand {
        match index.cmp(&self.current) {
            std::cmp::Ordering::Less => Stand::Done,
            std::cmp::Ordering::Equal => Stand::Current,
            std::cmp::Ordering::Greater => Stand::Ahead,
        }
    }
}

impl RenderOnce for Steps {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        match self.shape {
            Shape::Rail => rail(self, cx).into_any_element(),
            Shape::Numbered => numbered(self, cx).into_any_element(),
        }
    }
}

fn rail(steps: Steps, cx: &App) -> gpui::Stateful<gpui::Div> {
    let colors = cx.theme().colors;
    let last = steps.steps.len().saturating_sub(1);
    let stands: Vec<Stand> = (0..steps.steps.len())
        .map(|index| steps.stand(index))
        .collect();
    let mut under = steps.under_current;
    let mut list = div()
        .id(steps.id.clone())
        .aria_label(steps.label)
        .flex()
        .flex_col();

    for (index, (label, stand)) in steps.steps.into_iter().zip(stands).enumerate() {
        let shape = match stand {
            Stand::Done => StatusShape::Filled,
            Stand::Current => StatusShape::Breathing,
            Stand::Ahead => StatusShape::Empty,
        };
        let current = stand == Stand::Current;

        list = list.child(
            div()
                .debug_selector(move || format!("{STEP}-{index}"))
                .flex()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .pt(u(6.))
                        .child(
                            StatusDot::new(shape, Tone::Neutral)
                                .size(12.)
                                .id(nth(&steps.id, "dot", index)),
                        )
                        .when(index < last, |axis| {
                            axis.child(div().w(u(2.)).flex_1().bg(if stand == Stand::Done {
                                colors.ink_3
                            } else {
                                colors.line
                            }))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .pb_4()
                        .child(
                            div()
                                .text_control()
                                .text_color(if current { colors.ink } else { colors.ink_3 })
                                .when(current, |name| name.font_weight(FontWeight::MEDIUM))
                                .child(label),
                        )
                        .when(current, |words| {
                            words.children(under.take().map(|detail| {
                                div()
                                    .mt_1()
                                    .text_small()
                                    .text_color(colors.ink_2)
                                    .child(detail)
                            }))
                        }),
                ),
        );
    }

    list
}

fn numbered(steps: Steps, cx: &App) -> gpui::Stateful<gpui::Div> {
    let theme = cx.theme().clone();
    let colors = theme.colors;
    let last = steps.steps.len().saturating_sub(1);
    let stands: Vec<Stand> = (0..steps.steps.len())
        .map(|index| steps.stand(index))
        .collect();
    let mut row = div()
        .id(steps.id.clone())
        .aria_label(steps.label)
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_2()
        .gap_y_3();

    for (index, (label, stand)) in steps.steps.into_iter().zip(stands).enumerate() {
        let (border, fill, ink) = match stand {
            Stand::Done => (colors.inverse, Some(colors.inverse), colors.inverse_ink),
            Stand::Current => (colors.ink, None, colors.ink),
            Stand::Ahead => (colors.line, None, colors.ink_4),
        };
        let mark = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(u(24.))
            .rounded_full()
            .border_1()
            .border_color(border)
            .when_some(fill, |mark, fill| mark.bg(fill))
            .font_data()
            .text_caption()
            .text_color(ink)
            .map(|mark| {
                if stand == Stand::Done {
                    mark.child(
                        svg()
                            .path(IconName::Check.path())
                            .size(u(12.))
                            .text_color(ink),
                    )
                } else {
                    mark.child((index + 1).to_string())
                }
            });
        let name = div()
            .text_control()
            .text_color(if stand == Stand::Current {
                colors.ink
            } else {
                colors.ink_3
            })
            .when(stand == Stand::Current, |name| {
                name.font_weight(FontWeight::MEDIUM)
            })
            .child(label.clone());

        let content = match (stand, &steps.on_go) {
            (Stand::Done, Some(go)) => {
                let go = go.clone();

                gpui_base::Button::new(nth(&steps.id, "go", index))
                    .accessibility_label(label)
                    .flex()
                    .items_center()
                    .gap_2()
                    .py(u(2.))
                    .pr_1()
                    .rounded(u(RADIUS_MD))
                    .cursor_pointer()
                    .hover(|style| style.text_color(colors.ink))
                    .focus_visible(|style| style.shadow(ring(&theme)))
                    .on_click(move |_: &ClickEvent, window, cx| go(index, window, cx))
                    .child(mark)
                    .child(name)
                    .into_any_element()
            }
            _ => div()
                .flex()
                .items_center()
                .gap_2()
                .py(u(2.))
                .pr_1()
                .child(mark)
                .child(name)
                .into_any_element(),
        };

        row = row.child(
            div()
                .debug_selector(move || format!("{STEP}-{index}"))
                .flex()
                .items_center()
                .gap_2()
                .child(content)
                .when(index < last, |step| {
                    step.child(div().h(px(1.)).w(u(24.)).bg(if stand == Stand::Done {
                        colors.ink_3
                    } else {
                        colors.line
                    }))
                }),
        );
    }

    row
}

const STEP: &str = "step";

fn nth(id: &ElementId, part: &'static str, index: usize) -> ElementId {
    ElementId::NamedInteger(child_id(id, part).to_string().into(), index as u64)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui::{Context, Modifiers, Render, TestAppContext};

    use super::*;
    use crate::testing::rooted;

    struct Wizard {
        went: Rc<Cell<Option<usize>>>,
    }

    impl Render for Wizard {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let went = self.went.clone();

            div().p_4().w(u(640.)).child(
                Steps::numbered("setup", "Backup setup")
                    .step("Bucket")
                    .step("Passphrase")
                    .step("Frequency")
                    .step("Content")
                    .current(2)
                    .on_go(move |index, _, _| went.set(Some(index))),
            )
        }
    }

    #[gpui::test]
    fn a_done_step_of_a_numbered_row_goes_back_to_it(cx: &mut TestAppContext) {
        let went = Rc::new(Cell::new(None));
        let held = went.clone();
        let (_, cx) = rooted(cx, move |_, _| Wizard { went: held });
        let first = cx.debug_bounds("step-0").expect("drawn");

        cx.simulate_click(
            first.origin + gpui::point(px(12.), px(12.)),
            Modifiers::none(),
        );
        cx.run_until_parked();

        assert_eq!(went.get(), Some(0));
    }

    struct Onboarding;

    impl Render for Onboarding {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(u(240.)).child(
                Steps::rail("onboarding", "Onboarding")
                    .step("Server")
                    .step("Inspection")
                    .step("Hardening")
                    .current(0)
                    .under_current(div().child("Reaching the server")),
            )
        }
    }

    #[gpui::test]
    fn a_rail_stacks_its_steps_with_the_detail_under_the_current_one(cx: &mut TestAppContext) {
        let (_, cx) = rooted(cx, |_, _| Onboarding);
        let first = cx.debug_bounds("step-0").expect("drawn");
        let second = cx.debug_bounds("step-1").expect("drawn");

        assert!(
            second.top() >= first.bottom() - px(0.5),
            "one under the other"
        );
        assert!(
            first.size.height > second.size.height,
            "the detail sits in the current step"
        );
    }
}
