use std::f32::consts::FRAC_PI_2;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Transformation, Window, div,
    prelude::FluentBuilder, radians, relative, svg,
};

use crate::focus::{child_id, ring};
use crate::icon::IconName;
use crate::scale::u;
use crate::theme::ActiveTheme;
use crate::tokens::RADIUS_SM;
use crate::typography::TypeExt;

pub(crate) type Toggle = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// A fold: its line names what it hides, a press shows it; held by the caller or by itself.
#[derive(IntoElement)]
pub struct Details {
    id: ElementId,
    label: SharedString,
    open: bool,
    summary: Option<AnyElement>,
    body: Vec<AnyElement>,
    on_toggle: Option<Toggle>,
}

impl Details {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            open: false,
            summary: None,
            body: Vec::new(),
            on_toggle: None,
        }
    }

    /// The state when the caller holds it through `on_toggle`, else the state it starts in.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// What the fold holds in a word, beside its name, read while it is closed.
    pub fn summary(mut self, summary: impl IntoElement) -> Self {
        self.summary = Some(summary.into_any_element());
        self
    }

    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for Details {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

pub(crate) type Flip = Rc<dyn Fn(&mut Window, &mut App)>;

/// Whether a fold is open, and the gesture that turns it: the caller's when it holds the state, else the fold's own.
pub(crate) fn fold_state(
    id: &ElementId,
    open: bool,
    on_toggle: Option<Toggle>,
    window: &mut Window,
    cx: &mut App,
) -> (bool, Flip) {
    let held = window.use_keyed_state(child_id(id, "open"), cx, |_, _| open);
    let open = match on_toggle {
        Some(_) => open,
        None => *held.read(cx),
    };
    let flip: Flip = Rc::new(move |window, cx| match &on_toggle {
        Some(toggle) => toggle(!open, window, cx),
        None => held.update(cx, |held, cx| {
            *held = !*held;
            cx.notify();
        }),
    });

    (open, flip)
}

/// The chevron of a fold: right while closed, down while open.
pub(crate) fn fold_chevron(open: bool, size: f32, color: gpui::Hsla) -> gpui::Svg {
    svg()
        .path(IconName::ChevronRight.path())
        .size(u(size))
        .flex_none()
        .text_color(color)
        .when(open, |chevron| {
            chevron.with_transformation(Transformation::rotate(radians(FRAC_PI_2)))
        })
}

impl RenderOnce for Details {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let (open, flip) = fold_state(&self.id, self.open, self.on_toggle, window, cx);

        let line = gpui_base::Button::new(child_id(&self.id, "line"))
            .accessibility_label(self.label.clone())
            .aria_expanded(open)
            .flex()
            .items_center()
            .justify_start()
            .gap_1()
            .min_h(u(28.))
            .px(u(6.))
            .ml(u(-6.))
            .rounded(u(RADIUS_SM))
            .text_color(colors.ink_2)
            .cursor_pointer()
            .hover(|style| style.bg(colors.raised).text_color(colors.ink))
            .focus_visible(|style| style.shadow(ring(&theme)))
            .on_click(move |_: &ClickEvent, window, cx| flip(window, cx))
            .child(fold_chevron(open, 13., colors.ink_3))
            .child(self.label)
            .children(self.summary);

        div()
            .id(self.id)
            .flex()
            .flex_col()
            .items_start()
            .font_ui()
            .text_small()
            .line_height(relative(1.625))
            .text_color(colors.ink_3)
            .child(line)
            .when(open, |details| {
                details.child(
                    div()
                        .debug_selector(|| DETAILS_BODY.into())
                        .w_full()
                        .mt_1()
                        .children(self.body),
                )
            })
    }
}

const DETAILS_BODY: &str = "details-body";

#[cfg(test)]
mod tests {
    use gpui::{Context, Entity, Modifiers, Render, TestAppContext, VisualTestContext, point, px};

    use super::*;
    use crate::testing::{press, rooted};

    struct Host {
        held: bool,
        controlled: bool,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let host = cx.entity().downgrade();
            let details = Details::new("journal", "Install journal").child("step 1");
            let details = if self.controlled {
                details.open(self.held).on_toggle(move |open, _, cx| {
                    host.update(cx, |host, cx| {
                        host.held = open;
                        cx.notify();
                    })
                    .ok();
                })
            } else {
                details
            };

            div().p_4().child(details)
        }
    }

    fn host(controlled: bool, cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        rooted(cx, move |_, _| Host {
            held: false,
            controlled,
        })
    }

    fn shown(cx: &mut VisualTestContext) -> bool {
        cx.debug_bounds(DETAILS_BODY).is_some()
    }

    #[gpui::test]
    fn a_press_unfolds_and_folds_on_its_own(cx: &mut TestAppContext) {
        let (_, cx) = host(false, cx);

        assert!(!shown(cx));

        cx.simulate_click(point(px(30.), px(30.)), Modifiers::none());
        cx.run_until_parked();
        assert!(shown(cx));

        cx.simulate_click(point(px(30.), px(30.)), Modifiers::none());
        cx.run_until_parked();
        assert!(!shown(cx));
    }

    #[gpui::test]
    fn the_caller_holds_a_controlled_fold_and_the_keyboard_reaches_it(cx: &mut TestAppContext) {
        let (host, cx) = host(true, cx);

        press("tab", cx);
        press("enter", cx);

        assert!(host.read_with(cx, |host, _| host.held));
        assert!(shown(cx));
    }
}
