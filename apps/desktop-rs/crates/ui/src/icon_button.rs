use std::rc::Rc;

use gpui::{
    App, ClickEvent, CursorStyle, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, svg,
};

use crate::button::{ButtonVariant, Paint, Paints, painted};
use crate::focus::{Look, child_id, ring};
use crate::icon::IconName;
use crate::scale::u;
use crate::service_logo::logo_mark;
use crate::spinner::{Spinner, held_wait};
use crate::theme::{ActiveTheme, Theme};
use crate::tokens::RADIUS_SM;
use crate::tooltip::with_tooltip;

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Quieter than a button's: an icon alone stands beside the thing it acts on, not above it.
fn paints(variant: ButtonVariant, toggled: bool, theme: &Theme) -> Paints {
    let c = &theme.colors;
    let clear = gpui::transparent_black();

    if toggled {
        return Paints {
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
        };
    }

    match variant {
        ButtonVariant::Default => Paints {
            rest: Paint {
                border: c.line,
                fill: clear,
                ink: c.ink_3,
            },
            hover: Paint {
                border: c.line_strong,
                fill: clear,
                ink: c.ink,
            },
            pressed: Paint {
                border: c.line_strong,
                fill: c.raised,
                ink: c.ink,
            },
        },
        ButtonVariant::Discreet => Paints {
            rest: Paint {
                border: clear,
                fill: clear,
                ink: c.ink_4,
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
        ButtonVariant::Danger => Paints {
            rest: Paint {
                border: c.line,
                fill: clear,
                ink: c.ink_4,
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
        ButtonVariant::Inverse | ButtonVariant::Destructive => variant.paints(theme),
    }
}

/// A button that has only an icon carries its words in a bubble, and a target of twenty-eight pixels.
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: IconName,
    logo: Option<SharedString>,
    label: SharedString,
    accessible: Option<SharedString>,
    variant: ButtonVariant,
    glyph: f32,
    loading: bool,
    disabled: bool,
    toggled: bool,
    look: Look,
    on_click: Option<OnClick>,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, icon: IconName, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon,
            logo: None,
            label: label.into(),
            accessible: None,
            variant: ButtonVariant::Default,
            glyph: 13.,
            loading: false,
            disabled: false,
            toggled: false,
            look: Look::Live,
            on_click: None,
        }
    }

    /// A module's logo as the glyph, as an editor's on its open button; `fallback` when the design has none.
    pub fn logo(
        id: impl Into<ElementId>,
        module: impl Into<SharedString>,
        fallback: IconName,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            logo: Some(module.into()),
            glyph: 16.,
            ..Self::new(id, fallback, label)
        }
    }

    /// What assistive readers hear when it says more than the bubble, as "Delete the backup of 12 May".
    pub fn accessible(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible = Some(label.into());
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn glyph(mut self, size: f32) -> Self {
        self.glyph = size;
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

    pub fn toggled(mut self, toggled: bool) -> Self {
        self.toggled = toggled;
        self
    }

    pub fn look(mut self, look: Look) -> Self {
        self.look = look;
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

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let paints = paints(self.variant, self.toggled, &theme);
        let loading = held_wait(&self.id, self.loading, window, cx);
        let blocked = self.disabled || loading;
        let live = !blocked && self.look == Look::Live;
        let group: SharedString = format!("icon-button-{}", self.id).into();

        let shown = match self.look {
            Look::Hover => &paints.hover,
            Look::Pressed => &paints.pressed,
            Look::Live | Look::Focused => &paints.rest,
        };

        let glyph = if loading {
            Spinner::new(child_id(&self.id, "spinner"), shown.ink)
                .size(self.glyph)
                .into_any_element()
        } else {
            self.logo
                .as_deref()
                .and_then(|module| logo_mark(module, self.glyph, shown.ink))
                .unwrap_or_else(|| {
                    svg()
                        .path(self.icon.path())
                        .size(u(self.glyph))
                        .flex_none()
                        .text_color(shown.ink)
                        .when(live, |icon| {
                            icon.group_hover(group.clone(), |style| {
                                style.text_color(paints.hover.ink)
                            })
                        })
                        .into_any_element()
                })
        };

        let button = gpui_base::Button::new(self.id.clone())
            .group(group)
            .disabled(blocked)
            .accessibility_label(self.accessible.unwrap_or_else(|| self.label.clone()))
            .flex_none()
            .min_w(u(28.))
            .min_h(u(28.))
            .p(u(6.))
            .rounded(u(RADIUS_SM))
            .border_1()
            .border_color(shown.border)
            .bg(shown.fill)
            .when(self.disabled && !loading, |button| button.opacity(0.4))
            .when(!blocked, |button| button.cursor(CursorStyle::PointingHand))
            .when(self.look == Look::Focused, |button| {
                button.shadow(ring(&theme))
            })
            .when(live, |button| {
                button
                    .hover(|style| painted(style, &paints.hover))
                    .active(|style| painted(style, &paints.pressed))
                    .focus_visible(|style| style.shadow(ring(&theme)))
            })
            .when_some(self.on_click.filter(|_| !blocked), |button, handler| {
                button.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .child(glyph);

        let trigger = div()
            .id(child_id(&self.id, "frame"))
            .flex_none()
            .child(button);

        with_tooltip(trigger, &self.id, self.label, window, cx)
    }
}
