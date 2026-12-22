use std::rc::Rc;

use gpui::{
    App, ClickEvent, CursorStyle, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, StyleRefinement, Styled, Window, div,
    prelude::FluentBuilder, relative, svg,
};

use crate::clipped::Clipped;
use crate::focus::{Look, child_id, ring};
use crate::icon::IconName;
use crate::scale::u;
use crate::spinner::{Spinner, held_wait};
use crate::theme::{ActiveTheme, Theme};
use crate::tooltip::with_tooltip;
use crate::typography::TypeExt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    #[default]
    Default,
    Inverse,
    Discreet,
    Danger,
    Destructive,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonSize {
    Sm,
    #[default]
    Md,
}

/// The side on which a discreet button's words line up with what is above and below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flush {
    Start,
    End,
}

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// What each variant looks like at rest, under the pointer and while pressed.
pub(crate) struct Paint {
    pub border: Hsla,
    pub fill: Hsla,
    pub ink: Hsla,
}

pub(crate) struct Paints {
    pub rest: Paint,
    pub hover: Paint,
    pub pressed: Paint,
}

impl ButtonVariant {
    pub(crate) fn paints(self, theme: &Theme) -> Paints {
        let c = &theme.colors;
        let clear = gpui::transparent_black();

        match self {
            Self::Default => Paints {
                rest: Paint {
                    border: c.line_strong,
                    fill: clear,
                    ink: c.ink,
                },
                hover: Paint {
                    border: c.line_strong,
                    fill: c.raised,
                    ink: c.ink,
                },
                pressed: Paint {
                    border: c.line_strong,
                    fill: c.line_strong,
                    ink: c.ink,
                },
            },
            Self::Inverse => Paints {
                rest: Paint {
                    border: c.inverse,
                    fill: c.inverse,
                    ink: c.inverse_ink,
                },
                hover: Paint {
                    border: c.ink_2,
                    fill: c.ink_2,
                    ink: c.inverse_ink,
                },
                pressed: Paint {
                    border: c.ink_3,
                    fill: c.ink_3,
                    ink: c.inverse_ink,
                },
            },
            Self::Discreet => Paints {
                rest: Paint {
                    border: clear,
                    fill: clear,
                    ink: c.ink_2,
                },
                hover: Paint {
                    border: clear,
                    fill: c.raised,
                    ink: c.ink,
                },
                pressed: Paint {
                    border: clear,
                    fill: c.line_strong,
                    ink: c.ink,
                },
            },
            Self::Danger => Paints {
                rest: Paint {
                    border: c.line_strong,
                    fill: clear,
                    ink: c.ink_2,
                },
                hover: Paint {
                    border: c.danger,
                    fill: clear,
                    ink: c.danger,
                },
                pressed: Paint {
                    border: c.danger,
                    fill: c.raised,
                    ink: c.danger,
                },
            },
            Self::Destructive => Paints {
                rest: Paint {
                    border: c.danger,
                    fill: c.danger,
                    ink: c.base,
                },
                hover: Paint {
                    border: c.danger.opacity(0.8),
                    fill: c.danger.opacity(0.8),
                    ink: c.base,
                },
                pressed: Paint {
                    border: c.danger.opacity(0.7),
                    fill: c.danger.opacity(0.7),
                    ink: c.base,
                },
            },
        }
    }
}

pub(crate) fn painted(style: StyleRefinement, paint: &Paint) -> StyleRefinement {
    style
        .border_color(paint.border)
        .bg(paint.fill)
        .text_color(paint.ink)
}

/// A pill with its icon before its label; while its work runs, the spinner takes the icon's place.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    icon: Option<IconName>,
    trailing: Option<IconName>,
    variant: ButtonVariant,
    size: ButtonSize,
    loading: bool,
    disabled: bool,
    hint: Option<SharedString>,
    accessible: Option<SharedString>,
    look: Look,
    flush: Option<Flush>,
    on_click: Option<OnClick>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            trailing: None,
            variant: ButtonVariant::Default,
            size: ButtonSize::Md,
            loading: false,
            disabled: false,
            hint: None,
            accessible: None,
            look: Look::Live,
            flush: None,
            on_click: None,
        }
    }

    /// What assistive readers hear when the visible word leans on its row, as "Delete" for "Delete the backup of 12 May".
    pub fn accessible(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible = Some(label.into());
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// A glyph after the label, such as the chevron of a button that opens a menu.
    pub fn trailing(mut self, icon: IconName) -> Self {
        self.trailing = Some(icon);
        self
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// What the gesture costs or where it leads, for a label that cannot say it all.
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }

    /// For a discreet button at the edge of its column: its padding hangs outside, so its words meet the edge.
    pub fn flush(mut self, side: Flush) -> Self {
        self.flush = Some(side);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let paints = self.variant.paints(&theme);
        let loading = held_wait(&self.id, self.loading, window, cx);
        let blocked = self.disabled || loading;
        let group: SharedString = format!("button-{}", self.id).into();

        let shown = match self.look {
            Look::Hover => &paints.hover,
            Look::Pressed => &paints.pressed,
            Look::Live | Look::Focused => &paints.rest,
        };

        let (gap, x, y, glyph) = match self.size {
            ButtonSize::Sm => (6., 12., 4., 13.),
            ButtonSize::Md => (8., 14., 6., 13.),
        };

        let glyph = if loading {
            Some(
                Spinner::new(child_id(&self.id, "spinner"), shown.ink)
                    .size(glyph + 1.)
                    .into_any_element(),
            )
        } else {
            self.icon.map(|icon| {
                svg()
                    .path(icon.path())
                    .size(u(glyph))
                    .flex_none()
                    .text_color(shown.ink)
                    .when(!blocked && self.look == Look::Live, |icon| {
                        icon.group_hover(group.clone(), |style| style.text_color(paints.hover.ink))
                    })
                    .into_any_element()
            })
        };

        let label = div()
            .flex()
            .min_w_0()
            .child(Clipped::new(
                child_id(&self.id, "label"),
                self.label.clone(),
            ))
            .text_color(shown.ink)
            .when(!blocked && self.look == Look::Live, |label| {
                label.group_hover(group.clone(), |style| style.text_color(paints.hover.ink))
            });

        let base = gpui_base::Button::new(self.id.clone())
            .group(group.clone())
            .disabled(blocked)
            .accessibility_label(self.accessible.unwrap_or_else(|| self.label.clone()))
            .min_w_0()
            .max_w_full()
            .gap(u(gap))
            .px(u(x))
            .py(u(y))
            .rounded_full()
            .border_1()
            .whitespace_nowrap()
            .line_height(relative(1.5))
            .map(|button| match self.size {
                ButtonSize::Sm => button.text_small(),
                ButtonSize::Md => button.text_control(),
            })
            .border_color(shown.border)
            .bg(shown.fill)
            .when(self.disabled && !loading, |button| button.opacity(0.4))
            .when(!blocked, |button| button.cursor(CursorStyle::PointingHand))
            .when(self.look == Look::Focused, |button| {
                button.shadow(ring(&theme))
            })
            .when(!blocked && self.look == Look::Live, |button| {
                button
                    .hover(|style| painted(style, &paints.hover))
                    .active(|style| painted(style, &paints.pressed))
                    .focus_visible(|style| style.shadow(ring(&theme)))
            })
            .when_some(self.on_click.filter(|_| !blocked), |button, handler| {
                button.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .children(glyph)
            .child(label)
            .when_some(self.trailing, |button, trailing| {
                button.child(
                    svg()
                        .path(trailing.path())
                        .size(u(12.))
                        .flex_none()
                        .mr(u(-4.))
                        .text_color(theme.colors.ink_3),
                )
            });

        // Shrinks only past the end of its row, where its label gives way to an ellipsis.
        let wrapper = div()
            .id(child_id(&self.id, "frame"))
            .flex()
            .min_w_0()
            .when_some(self.flush, |frame, side| match side {
                Flush::Start => frame.ml(u(-x)),
                Flush::End => frame.mr(u(-x)),
            })
            .child(base);

        match self.hint {
            Some(hint) => with_tooltip(wrapper, &self.id, hint, window, cx).into_any_element(),
            None => wrapper.into_any_element(),
        }
    }
}
