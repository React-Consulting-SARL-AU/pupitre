use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Anchor, AnyElement, App, Bounds, Context, DismissEvent, ElementId, FocusHandle,
    InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder, relative, svg,
};
use gpui_base::PopoverState;

use crate::button::ButtonVariant;
use crate::focus::child_id;
use crate::icon::IconName;
use crate::icon_button::IconButton;
use crate::scale::{on, u};
use crate::theme::{ActiveTheme, Theme};
use crate::tokens::RADIUS_MD;
use crate::typography::TypeExt;

type Content = Box<dyn FnOnce(&mut Window, &mut Context<PopoverState>) -> AnyElement>;
type Open = Rc<dyn Fn(&mut Window, &mut App)>;
type OpenChange = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// The raised card every floating surface sits on: popovers, menus.
pub(crate) fn floating_card(theme: &Theme) -> gpui::Div {
    div()
        .rounded(u(RADIUS_MD))
        .border_1()
        .border_color(theme.colors.line)
        .bg(theme.colors.surface)
        .shadow(theme.raised.clone())
}

/// A card that opens from its trigger and takes the focus; Escape or a press outside closes it.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    trigger: AnyElement,
    content: Option<Content>,
    anchor: Anchor,
    focus: Option<FocusHandle>,
    open: Option<bool>,
    on_open_change: Option<OpenChange>,
    fill: bool,
}

impl Popover {
    pub fn new(id: impl Into<ElementId>, trigger: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            trigger: trigger.into_any_element(),
            content: None,
            anchor: Anchor::TopLeft,
            focus: None,
            open: None,
            on_open_change: None,
            fill: false,
        }
    }

    /// The trigger takes the whole of its parent: without it the popover's wrapper sizes to its content.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    pub fn anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }

    /// Held by the caller, for a screen that must know or decide whether the card shows.
    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }

    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    /// Where the focus lands on opening, for content that listens to the keyboard itself.
    pub fn focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

    /// Built when the card opens; `close` puts it away, as a pick in it does.
    pub fn content<E: IntoElement>(
        mut self,
        content: impl FnOnce(Rc<dyn Fn(&mut Window, &mut App)>, &mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.content = Some(Box::new(move |window, cx| {
            let state = cx.entity().downgrade();
            let close: Open = Rc::new(move |_, cx| {
                state.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
            });

            content(close, window, cx).into_any_element()
        }));
        self
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let trigger = self.trigger;
        let gap = on(GAP, window);
        let margin = on(WINDOW_MARGIN, window);
        let measured = window
            .use_keyed_state(child_id(&self.id, "measured"), cx, |_, _| {
                Rc::new(Cell::new(None::<Measure>))
            })
            .read(cx)
            .clone();
        let preferred = self.anchor;
        let side_for = move |measure: Option<Measure>, viewport: Pixels| {
            measure.map_or(preferred, |(trigger, height)| {
                vertical_side(preferred, trigger, height, gap, viewport, margin)
            })
        };
        let anchor = side_for(measured.get(), window.viewport_size().height);
        let measuring = measured.clone();

        gpui_base::Popover::new(self.id)
            .anchor(anchor)
            .offset(gap)
            .on_position(move |position, trigger| {
                measuring.set(Some((trigger, position.bounds.size.height)));
            })
            .when(self.fill, |popover| popover.size_full())
            .when_some(self.focus, |popover, focus| popover.track_focus(&focus))
            .when_some(self.open, gpui_base::Popover::open)
            .when_some(self.on_open_change, |popover, change| {
                popover.on_open_change(move |open, window, cx| change(*open, window, cx))
            })
            .trigger_with(move |_, _, _| trigger)
            .when_some(self.content, |popover, content| {
                popover.content(move |_, window, cx| {
                    // The card's height is known only once placed, so a card on the wrong side moves a frame later.
                    let resettle = canvas(
                        move |_, window, _| {
                            if side_for(measured.get(), window.viewport_size().height) != anchor {
                                window.request_animation_frame();
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_0();

                    floating_card(&theme)
                        .debug_selector(|| POPOVER.into())
                        .child(content(window, cx))
                        .child(resettle)
                })
            })
    }
}

/// An ⓘ beside a field's name: its bubble names it, its card explains the field and may link further.
#[derive(IntoElement)]
pub struct Hint {
    id: ElementId,
    about: SharedString,
    text: SharedString,
    link: Option<(SharedString, Open)>,
}

impl Hint {
    pub fn new(
        id: impl Into<ElementId>,
        about: impl Into<SharedString>,
        text: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            about: about.into(),
            text: text.into(),
            link: None,
        }
    }

    pub fn link(
        mut self,
        label: impl Into<SharedString>,
        open: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.link = Some((label.into(), Rc::new(open)));
        self
    }
}

impl RenderOnce for Hint {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        let trigger = IconButton::new(child_id(&self.id, "trigger"), IconName::Info, self.about)
            .variant(ButtonVariant::Discreet);
        let link_id = child_id(&self.id, "link");
        let text = self.text;
        let link = self.link;

        Popover::new(self.id, trigger)
            .anchor(Anchor::BottomLeft)
            .content(move |close, _, _| {
                div()
                    .max_w(u(320.))
                    .p(u(14.))
                    .font_ui()
                    .text_small()
                    .line_height(relative(1.625))
                    .text_color(colors.ink_2)
                    .child(text)
                    .when_some(link, |card, (label, open)| {
                        card.child(
                            div()
                                .id(link_id)
                                .mt(u(10.))
                                .flex()
                                .items_center()
                                .gap(u(6.))
                                .cursor_pointer()
                                .text_color(colors.ink)
                                .underline()
                                .on_click(move |_, window, cx| {
                                    open(window, cx);
                                    close(window, cx);
                                })
                                .child(
                                    svg()
                                        .path(IconName::ExternalLink.path())
                                        .size(u(12.))
                                        .text_color(colors.ink),
                                )
                                .child(label),
                        )
                    })
            })
    }
}

pub(crate) const POPOVER: &str = "popover";

const GAP: f32 = 6.;
const WINDOW_MARGIN: f32 = 8.;

/// A trigger's bounds and the height of the card it opened, both in window coordinates.
type Measure = (Bounds<Pixels>, Pixels);

/// The asked side while the card fits there, else the other one when it fits or has more room, as Floating UI flips.
pub(crate) fn vertical_side(
    anchor: Anchor,
    trigger: Bounds<Pixels>,
    height: Pixels,
    gap: Pixels,
    viewport: Pixels,
    margin: Pixels,
) -> Anchor {
    let below = viewport - margin - trigger.bottom() - gap;
    let above = trigger.top() - margin - gap;
    let (asked, other, flipped) = match anchor {
        Anchor::TopLeft => (below, above, Anchor::BottomLeft),
        Anchor::TopCenter => (below, above, Anchor::BottomCenter),
        Anchor::TopRight => (below, above, Anchor::BottomRight),
        Anchor::BottomLeft => (above, below, Anchor::TopLeft),
        Anchor::BottomCenter => (above, below, Anchor::TopCenter),
        Anchor::BottomRight => (above, below, Anchor::TopRight),
        Anchor::LeftCenter | Anchor::RightCenter => return anchor,
    };

    if height <= asked || (height > other && asked >= other) {
        anchor
    } else {
        flipped
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui::{Modifiers, Render, TestAppContext, VisualTestContext, point, px};

    use super::*;
    use crate::testing::{press, rooted};

    struct Host {
        opened: Rc<Cell<usize>>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let opened = self.opened.clone();

            div().p_2().child(
                Hint::new(
                    "hint",
                    "About the port",
                    "The port the dev server listens on.",
                )
                .link("Read more", move |_, _| opened.set(opened.get() + 1)),
            )
        }
    }

    fn shown(cx: &mut TestAppContext) -> (Rc<Cell<usize>>, &mut VisualTestContext) {
        let opened = Rc::new(Cell::new(0));
        let counted = opened.clone();
        let (_, cx) = rooted(cx, move |_, _| Host { opened: counted });

        cx.simulate_click(point(px(20.), px(20.)), Modifiers::none());
        cx.run_until_parked();

        assert!(cx.debug_bounds(POPOVER).is_some(), "a press opens the card");
        (opened, cx)
    }

    #[gpui::test]
    fn escape_puts_the_card_away(cx: &mut TestAppContext) {
        let (_, cx) = shown(cx);

        press("escape", cx);

        assert!(cx.debug_bounds(POPOVER).is_none());
    }

    #[gpui::test]
    fn a_press_outside_puts_the_card_away(cx: &mut TestAppContext) {
        let (_, cx) = shown(cx);

        cx.simulate_click(point(px(600.), px(500.)), Modifiers::none());
        cx.run_until_parked();

        assert!(cx.debug_bounds(POPOVER).is_none());
    }

    #[gpui::test]
    fn the_link_opens_and_closes_the_card(cx: &mut TestAppContext) {
        let (opened, cx) = shown(cx);
        let card = cx.debug_bounds(POPOVER).unwrap_or_default();

        cx.simulate_click(
            point(card.origin.x + px(30.), card.bottom() - px(20.)),
            Modifiers::none(),
        );
        cx.run_until_parked();

        assert_eq!(opened.get(), 1);
        assert!(cx.debug_bounds(POPOVER).is_none());
    }
}
