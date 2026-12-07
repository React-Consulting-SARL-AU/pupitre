use std::rc::Rc;

use gpui::{
    App, ClickEvent, CursorStyle, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, Styled, Window, div, prelude::FluentBuilder, relative, svg,
};
use gpui_base::CheckboxState;

use crate::focus::{Look, ring};
use crate::icon::IconName;
use crate::scale::u;
use crate::theme::{ActiveTheme, Theme};
use crate::tokens::{FONT_CAPTION_SIZE, FONT_CONTROL_SIZE, RADIUS_SM, RADIUS_XS};
use crate::typography::TypeExt;

type Change = Rc<dyn Fn(bool, &mut Window, &mut App)>;

const LINE_HEIGHT: f32 = 1.5;

/// Draws the square on `element`: the box itself, so its focus ring sits on the square,
/// or a plain box inside a line whose ring goes round the whole line.
fn square<E: Styled + ParentElement + IntoElement>(
    element: E,
    checked: bool,
    disabled: bool,
    locked: bool,
    hover: bool,
    theme: &Theme,
) -> E {
    let colors = theme.colors;
    let glyph = if locked {
        Some((IconName::Lock, 10.))
    } else if checked {
        Some((IconName::Check, 11.))
    } else {
        None
    };
    let (fill, edge, ink) = if checked {
        (colors.inverse, colors.inverse, colors.inverse_ink)
    } else {
        (gpui::transparent_black(), colors.line_strong, colors.ink_3)
    };

    element
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(u(16.))
        .rounded(u(RADIUS_XS))
        .border_1()
        .border_color(if hover && !checked {
            colors.ink_3
        } else {
            edge
        })
        .bg(fill)
        .when(disabled && !checked, |square| square.opacity(0.6))
        .when_some(glyph, |square, (icon, size)| {
            square.child(svg().path(icon.path()).size(u(size)).text_color(ink))
        })
}

/// A controlled box; `locked` is a choice the screen holds for the user and shows a padlock.
#[derive(IntoElement)]
pub struct CheckBox {
    id: ElementId,
    label: SharedString,
    checked: bool,
    disabled: bool,
    locked: bool,
    look: Look,
    on_change: Option<Change>,
}

impl CheckBox {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked,
            disabled: false,
            locked: false,
            look: Look::Live,
            on_change: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    pub fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for CheckBox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let off = self.disabled || self.locked;
        let live = !off && self.look == Look::Live;

        let checkbox = gpui_base::Checkbox::new(self.id)
            .checked(self.checked)
            .disabled(off)
            .accessibility_label(self.label);

        square(
            checkbox,
            self.checked,
            self.disabled,
            self.locked,
            self.look == Look::Hover,
            &theme,
        )
        .when(!off, |box_| box_.cursor(CursorStyle::PointingHand))
        .when(self.look == Look::Focused, |box_| box_.shadow(ring(&theme)))
        .when(live, |box_| {
            box_.focus_visible(|style| style.shadow(ring(&theme)))
        })
        .when_some(self.on_change.filter(|_| !off), |box_, handler| {
            box_.on_change(move |next, _: &ClickEvent, window, cx| {
                handler(next == CheckboxState::Checked, window, cx)
            })
        })
    }
}

/// A box with its name on the same line and an optional sentence under it; the whole line toggles.
#[derive(IntoElement)]
pub struct CheckLine {
    id: ElementId,
    label: SharedString,
    detail: Option<SharedString>,
    checked: bool,
    disabled: bool,
    small: bool,
    look: Look,
    on_change: Option<Change>,
}

impl CheckLine {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: None,
            checked,
            disabled: false,
            small: false,
            look: Look::Live,
            on_change: None,
        }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The caption size, for a line inside a dense list.
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    pub fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for CheckLine {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let live = !self.disabled && self.look == Look::Live;
        let group: SharedString = format!("check-line-{}", self.id).into();
        let hover_edge = colors.ink_3;
        let text_size = if self.small {
            FONT_CAPTION_SIZE
        } else {
            FONT_CONTROL_SIZE
        };

        gpui_base::Checkbox::new(self.id)
            .checked(self.checked)
            .disabled(self.disabled)
            .accessibility_label(self.label.clone())
            .group(group.clone())
            .flex()
            .items_start()
            .min_w_0()
            .mx(u(-4.))
            .px_1()
            .rounded(u(RADIUS_SM))
            .font_ui()
            .map(|line| {
                if self.small {
                    line.gap(u(6.)).text_caption().text_color(colors.ink_3)
                } else {
                    line.gap_3().text_control().text_color(colors.ink_2)
                }
            })
            .line_height(relative(LINE_HEIGHT))
            .when(self.disabled, |line| line.opacity(0.6))
            .when(!self.disabled, |line| {
                line.cursor(CursorStyle::PointingHand)
            })
            .when(self.look == Look::Focused, |line| line.shadow(ring(&theme)))
            .when(live, |line| {
                line.focus_visible(|style| style.shadow(ring(&theme)))
            })
            .when_some(
                self.on_change.filter(|_| !self.disabled),
                |line, handler| {
                    line.on_change(move |next, _: &ClickEvent, window, cx| {
                        handler(next == CheckboxState::Checked, window, cx)
                    })
                },
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(u(text_size * LINE_HEIGHT))
                    .child(
                        square(
                            div(),
                            self.checked,
                            self.disabled,
                            false,
                            self.look == Look::Hover,
                            &theme,
                        )
                        .when(live && !self.checked, |square| {
                            square.group_hover(group, move |style| style.border_color(hover_edge))
                        }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(u(2.))
                    .child(self.label)
                    .when_some(self.detail, |words, detail| {
                        words.child(
                            div()
                                .text_small()
                                .line_height(relative(1.625))
                                .text_color(colors.ink_3)
                                .child(detail),
                        )
                    }),
            )
    }
}
