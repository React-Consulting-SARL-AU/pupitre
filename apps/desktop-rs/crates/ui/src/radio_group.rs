use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, CursorStyle, ElementId, FocusHandle, FontWeight,
    InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, relative, svg,
};

use crate::focus::{child_id, ring};
use crate::icon::IconName;
use crate::label::Label;
use crate::scale::u;
use crate::theme::ActiveTheme;
use crate::tokens::RADIUS_MD;
use crate::typography::TypeExt;

type Change = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;

/// One choice of a [`RadioGroup`]: the value it reports and the words that name it.
pub struct RadioOption {
    value: SharedString,
    label: SharedString,
    detail: Option<SharedString>,
    leading: Option<AnyElement>,
    icon: Option<IconName>,
    note: Option<SharedString>,
}

impl RadioOption {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            detail: None,
            leading: None,
            icon: None,
            note: None,
        }
    }

    /// Drawn between the dot and the name, such as the logo of the thing chosen.
    pub fn leading(mut self, leading: impl IntoElement) -> Self {
        self.leading = Some(leading.into_any_element());
        self
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// The glyph before a card's title.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A caption over a card's sentence, such as "Recommended".
    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }
}

/// How the choices are drawn; the keyboard and the semantics are the same for all three.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Shape {
    /// Electron's `RadioLine`: a dot, the name and a sentence under it, one per line.
    #[default]
    Lines,
    /// Electron's `Segmented`: a row of words in a pill, the chosen one filled.
    Segmented,
    /// Electron's `ModeCards`: cards side by side, an icon, a title, a note and a sentence.
    Cards,
}

/// A controlled single choice: Tab enters on the chosen one, the arrows move the choice.
#[derive(IntoElement)]
pub struct RadioGroup {
    id: ElementId,
    label: SharedString,
    value: SharedString,
    options: Vec<RadioOption>,
    disabled: bool,
    shape: Shape,
    on_change: Option<Change>,
}

/// The narrowest a card gets beside another; narrower, the group wraps it under, whatever the window's width.
const CARD_MIN: f32 = 240.;

impl RadioGroup {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            value: value.into(),
            options: Vec::new(),
            disabled: false,
            shape: Shape::default(),
            on_change: None,
        }
    }

    /// A short choice of words in a pill, as a filter or a unit.
    pub fn segmented(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> Self {
        Self {
            shape: Shape::Segmented,
            ..Self::new(id, label, value)
        }
    }

    /// A choice between ways of working, each told in a card.
    pub fn cards(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> Self {
        Self {
            shape: Shape::Cards,
            ..Self::new(id, label, value)
        }
    }

    pub fn option(mut self, option: RadioOption) -> Self {
        self.options.push(option);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

fn step(from: usize, by: isize, count: usize) -> usize {
    (from as isize + by).rem_euclid(count as isize) as usize
}

impl RenderOnce for RadioGroup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let count = self.options.len();
        let chosen = self
            .options
            .iter()
            .position(|option| option.value == self.value);
        let values: Rc<Vec<SharedString>> = Rc::new(
            self.options
                .iter()
                .map(|option| option.value.clone())
                .collect(),
        );
        let handles: Rc<Vec<FocusHandle>> = Rc::new(
            values
                .iter()
                .map(|value| {
                    window
                        .use_keyed_state(
                            ElementId::from((child_id(&self.id, "radio"), value.clone())),
                            cx,
                            |_, cx| cx.focus_handle(),
                        )
                        .read(cx)
                        .clone()
                })
                .collect(),
        );

        let arrows = self
            .on_change
            .clone()
            .filter(|_| !self.disabled && count > 0);
        let (moved_values, moved_handles) = (values.clone(), handles.clone());

        let shape = self.shape;
        let disabled = self.disabled;
        let share = 0.9 / count.max(1) as f32;

        let lines = self.options.into_iter().enumerate().map(|(index, option)| {
            let checked = chosen == Some(index);
            let entry = checked || (chosen.is_none() && index == 0);
            let focus = handles[index].clone();
            let pick = self.on_change.clone().filter(|_| !disabled);
            let value = option.value.clone();

            let radio = gpui_base::Radio::new((child_id(&self.id, "line"), option.value.clone()))
                .track_focus(&focus)
                .tab_stop(entry && !disabled)
                .checked(checked)
                .disabled(disabled)
                .accessibility_label(option.label.clone())
                .set_position(index + 1, count)
                .when(disabled, |radio| radio.opacity(0.4))
                .when(!disabled, |radio| {
                    radio
                        .cursor(CursorStyle::PointingHand)
                        .focus_visible(|style| style.shadow(ring(&theme)))
                })
                .when_some(pick, |radio, pick| {
                    radio.on_change(move |_, _: &ClickEvent, window, cx| pick(&value, window, cx))
                });

            match shape {
                Shape::Lines => radio
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded(u(RADIUS_MD))
                    .px_2()
                    .py_2()
                    .when(!disabled, |line| {
                        line.hover(|style| style.bg(colors.raised))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(u(16.))
                            .rounded_full()
                            .border_1()
                            .border_color(if checked {
                                colors.inverse
                            } else {
                                colors.line_strong
                            })
                            .when(checked, |dot| {
                                dot.child(div().size(u(8.)).rounded_full().bg(colors.inverse))
                            }),
                    )
                    .children(option.leading)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap(u(2.))
                            .child(
                                div()
                                    .text_control()
                                    .text_color(colors.ink)
                                    .child(option.label),
                            )
                            .when_some(option.detail, |words, detail| {
                                words.child(
                                    div()
                                        .text_small()
                                        .line_height(relative(1.625))
                                        .text_color(colors.ink_3)
                                        .child(detail),
                                )
                            }),
                    ),
                Shape::Segmented => radio
                    .flex()
                    .flex_none()
                    .items_center()
                    .rounded_full()
                    .px(u(10.))
                    .py(u(2.))
                    .text_caption()
                    .whitespace_nowrap()
                    .map(|word| {
                        if checked {
                            word.bg(colors.inverse).text_color(colors.inverse_ink)
                        } else {
                            word.text_color(colors.ink_3).when(!disabled, |word| {
                                word.hover(|style| style.text_color(colors.ink))
                            })
                        }
                    })
                    .child(option.label),
                Shape::Cards => radio
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    // A share a little under 1/n leaves room for the gaps, so n cards fit a row while each keeps its minimum.
                    .flex_grow(1.)
                    .flex_basis(relative(share))
                    .min_w(u(CARD_MIN))
                    .rounded(u(RADIUS_MD))
                    .border_1()
                    .p_4()
                    .text_control()
                    .map(|card| {
                        if checked {
                            card.border_color(colors.ink)
                                .bg(colors.raised)
                                .text_color(colors.ink)
                        } else {
                            card.border_color(colors.line)
                                .bg(colors.base)
                                .text_color(colors.ink_2)
                                .when(!disabled, |card| {
                                    card.hover(|style| style.border_color(colors.line_strong))
                                })
                        }
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.ink)
                            .when_some(option.icon, |title, icon| {
                                title.child(
                                    svg()
                                        .path(icon.path())
                                        .size(u(14.))
                                        .flex_none()
                                        .text_color(colors.ink),
                                )
                            })
                            .child(option.label),
                    )
                    .when_some(option.note, |card, note| card.child(Label::new(note)))
                    .when_some(option.detail, |card, detail| {
                        card.child(
                            div()
                                .text_small()
                                .line_height(relative(1.625))
                                .text_color(colors.ink_3)
                                .child(detail),
                        )
                    }),
            }
        });

        gpui_base::RadioGroup::new(self.id.clone())
            .aria_label(self.label)
            .flex()
            .map(|group| match shape {
                Shape::Lines => group.flex_col().gap_1(),
                Shape::Segmented => group
                    .flex_none()
                    .items_center()
                    .gap(u(2.))
                    .rounded_full()
                    .border_1()
                    .border_color(colors.line)
                    .p(u(2.)),
                Shape::Cards => group.flex_wrap().items_stretch().gap_4(),
            })
            .when_some(arrows, |group, change| {
                group.on_key_down(move |event, window, cx| {
                    let by = match event.keystroke.key.as_str() {
                        "down" | "right" => 1,
                        "up" | "left" => -1,
                        _ => return,
                    };
                    let from = moved_handles
                        .iter()
                        .position(|handle| handle.is_focused(window))
                        .or(chosen)
                        .unwrap_or_default();
                    let to = step(from, by, moved_values.len());

                    window.focus(&moved_handles[to], cx);
                    change(&moved_values[to], window, cx);
                    cx.stop_propagation();
                })
            })
            .children(lines)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Context, Entity, Modifiers, Render, TestAppContext, VisualTestContext, point, px};

    use super::*;
    use crate::testing::{press, rooted};

    struct Host {
        value: SharedString,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let host = cx.entity().downgrade();

            div().size_full().child(
                RadioGroup::new("exposure", "Exposure", self.value.clone())
                    .option(RadioOption::new("local", "Local"))
                    .option(RadioOption::new("gate", "Behind the gate"))
                    .option(RadioOption::new("public", "Public"))
                    .on_change(move |next, _, cx| {
                        let next = next.clone();

                        host.update(cx, |host, cx| {
                            host.value = next;
                            cx.notify();
                        })
                        .ok();
                    }),
            )
        }
    }

    fn host(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        rooted(cx, |_, _| Host {
            value: "gate".into(),
        })
    }

    fn value(host: &Entity<Host>, cx: &mut VisualTestContext) -> String {
        host.read_with(cx, |host, _| host.value.to_string())
    }

    #[test]
    fn the_arrows_wrap_around() {
        assert_eq!(step(0, -1, 3), 2);
        assert_eq!(step(2, 1, 3), 0);
    }

    #[gpui::test]
    fn tab_enters_on_the_chosen_line_and_the_arrows_move_the_choice(cx: &mut TestAppContext) {
        let (host, cx) = host(cx);

        press("tab", cx);
        cx.simulate_keystrokes("down");
        assert_eq!(value(&host, cx), "public");

        cx.simulate_keystrokes("down");
        assert_eq!(value(&host, cx), "local");

        cx.simulate_keystrokes("up");
        assert_eq!(value(&host, cx), "public");
    }

    #[gpui::test]
    fn a_press_on_a_line_chooses_it(cx: &mut TestAppContext) {
        let (host, cx) = host(cx);

        cx.simulate_click(point(px(40.), px(12.)), Modifiers::none());
        cx.run_until_parked();

        assert_eq!(value(&host, cx), "local");
    }
}
