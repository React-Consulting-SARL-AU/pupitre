use std::time::Duration;

use gpui::{
    AnyElement, Bounds, Context, ElementId, FocusHandle, InteractiveElement, IntoElement,
    Modifiers, ParentElement, Pixels, Render, StatefulInteractiveElement, Styled, TestAppContext,
    VisualTestContext, Window, div, point, prelude::FluentBuilder, px, size,
};

use crate::button::Button;
use crate::dialog::Dialog;
use crate::popover::Popover;
use crate::scale::{self, u};
use crate::scroll::ScrollArea;
use crate::testing::rooted;
use crate::tooltip::{
    BUBBLE, tooltip_layer, with_pointer_tooltip, with_tooltip, with_tooltip_focus,
};

const TRIGGER: &str = "placed-trigger";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Static,
    Absolute,
    Scrolled,
    InPopover,
    InDialog,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Helper {
    Focus,
    HeldFocus,
    Pointer,
}

struct Host {
    spot: Spot,
    helper: Helper,
    focus: FocusHandle,
}

impl Host {
    fn trigger(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = ElementId::from("placed");
        let element = div()
            .id(id.clone())
            .debug_selector(|| TRIGGER.into())
            .w(u(96.))
            .h(u(32.))
            .when(self.spot == Spot::Absolute, |trigger| {
                trigger.absolute().top(u(48.)).left(u(48.))
            });

        match self.helper {
            Helper::Focus => with_tooltip(element, &id, "Retirer du registre".into(), window, cx)
                .into_any_element(),
            Helper::HeldFocus => with_tooltip_focus(
                element,
                &id,
                "Retirer du registre".into(),
                &self.focus,
                window,
                cx,
            )
            .into_any_element(),
            Helper::Pointer => {
                with_pointer_tooltip(element, &id, "Retirer du registre".into(), window, cx)
                    .into_any_element()
            }
        }
    }
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let trigger = self.trigger(window, cx);
        // A popover and a dialog are open beside every trigger, as in the integrator's shot: neither may pull the bubble.
        let neighbours = div().absolute().top(u(48.)).left(u(640.)).child(
            Popover::new("neighbour", Button::new("neighbour-button", "Détails"))
                .content(|_, _, _| div().p_4().child("Le port 3000 est pris par vite."))
                .open(true),
        );
        let body = match self.spot {
            Spot::Static => div().p(u(48.)).child(trigger).into_any_element(),
            Spot::Absolute => div()
                .size_full()
                .relative()
                .child(trigger)
                .into_any_element(),
            Spot::Scrolled => div()
                .h(u(300.))
                .child(
                    ScrollArea::new("scrolled")
                        .child(div().h(u(200.)))
                        .child(div().pl(u(48.)).child(trigger))
                        .child(div().h(u(800.))),
                )
                .into_any_element(),
            Spot::InPopover => div()
                .p(u(48.))
                .child(
                    Popover::new("holder", Button::new("holder-button", "Ouvrir"))
                        .content(move |_, _, _| div().p_4().child("La carte"))
                        .open(true),
                )
                .child(div().mt(u(120.)).pl(u(48.)).child(trigger))
                .into_any_element(),
            Spot::InDialog => Dialog::new("holder-dialog", "Retirer le projet", true)
                .child(trigger)
                .into_any_element(),
        };

        div()
            .size_full()
            .relative()
            .child(body)
            .when(self.spot != Spot::InDialog, |root| root.child(neighbours))
            .child(tooltip_layer(window, cx))
    }
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

/// The trigger hovered, its bubble shown: both bounds, in window coordinates.
fn hovered(
    spot: Spot,
    helper: Helper,
    zoom: f32,
    cx: &mut TestAppContext,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let (_, cx) = rooted(cx, move |_, cx| Host {
        spot,
        helper,
        focus: cx.focus_handle(),
    });

    cx.simulate_resize(size(px(1180. * zoom), px(840. * zoom)));
    cx.update(|_, cx| scale::set(zoom, cx));
    settle(cx);

    if spot == Spot::Scrolled {
        let area = cx.debug_bounds(TRIGGER).unwrap_or_default();

        crate::testing::wheel(area.center(), 2., cx);
        settle(cx);
    }

    let trigger = cx.debug_bounds(TRIGGER).expect("the trigger is drawn");

    cx.simulate_mouse_move(trigger.center(), None, Modifiers::none());
    settle(cx);
    cx.simulate_mouse_move(
        trigger.center() + point(px(1.), px(1.)),
        None,
        Modifiers::none(),
    );
    settle(cx);

    let bubble = cx
        .debug_bounds(BUBBLE)
        .unwrap_or_else(|| panic!("{spot:?} {helper:?} at {zoom}: the bubble opens"));

    (trigger, bubble)
}

/// Under its trigger, a few pixels below it, and across its middle: where Electron's tooltip sits.
fn assert_beside(spot: Spot, helper: Helper, zoom: f32, cx: &mut TestAppContext) {
    let (trigger, bubble) = hovered(spot, helper, zoom, cx);
    let what = format!("{spot:?} {helper:?} at {zoom}: trigger {trigger:?}, bubble {bubble:?}");
    let gap = bubble.top() - trigger.bottom();

    assert!(
        gap >= px(0.) && gap <= px(16.) * zoom,
        "below its trigger — {what}"
    );
    assert!(
        bubble.left() <= trigger.center().x && bubble.right() >= trigger.center().x,
        "across its trigger's middle — {what}"
    );
}

macro_rules! placed {
    ($($name:ident: $spot:expr, $helper:expr;)*) => {
        $(
            #[gpui::test]
            fn $name(cx: &mut TestAppContext) {
                for zoom in [1., 1.25] {
                    assert_beside($spot, $helper, zoom, &mut cx.clone());
                }
            }
        )*
    };
}

placed! {
    static_trigger_with_tooltip: Spot::Static, Helper::Focus;
    static_trigger_with_tooltip_focus: Spot::Static, Helper::HeldFocus;
    static_trigger_with_pointer_tooltip: Spot::Static, Helper::Pointer;
    absolute_trigger_with_tooltip: Spot::Absolute, Helper::Focus;
    absolute_trigger_with_tooltip_focus: Spot::Absolute, Helper::HeldFocus;
    absolute_trigger_with_pointer_tooltip: Spot::Absolute, Helper::Pointer;
    scrolled_trigger_with_tooltip: Spot::Scrolled, Helper::Focus;
    scrolled_trigger_with_tooltip_focus: Spot::Scrolled, Helper::HeldFocus;
    scrolled_trigger_with_pointer_tooltip: Spot::Scrolled, Helper::Pointer;
    trigger_beside_a_popover_with_tooltip: Spot::InPopover, Helper::Focus;
    trigger_beside_a_popover_with_tooltip_focus: Spot::InPopover, Helper::HeldFocus;
    trigger_beside_a_popover_with_pointer_tooltip: Spot::InPopover, Helper::Pointer;
    trigger_in_a_dialog_with_tooltip: Spot::InDialog, Helper::Focus;
    trigger_in_a_dialog_with_tooltip_focus: Spot::InDialog, Helper::HeldFocus;
    trigger_in_a_dialog_with_pointer_tooltip: Spot::InDialog, Helper::Pointer;
}

/// The integrator's overlay shot: an absolute pointer-tooltip trigger beside an open menu, an open popover
/// and a confirm dialog, on a Retina window.
struct Overlays;

impl Render for Overlays {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = ElementId::Name("zoom-tooltip".into());
        let trigger = with_pointer_tooltip(
            div()
                .id(id.clone())
                .debug_selector(|| TRIGGER.into())
                .absolute()
                .top(u(48.))
                .left(u(48.))
                .child(Button::new("zoom-tooltip-button", "Retirer")),
            &id,
            "Retirer du registre".into(),
            window,
            cx,
        );

        div()
            .size_full()
            .relative()
            .child(trigger)
            .child(
                div().absolute().top(u(48.)).left(u(360.)).child(
                    crate::menu::Menu::new(
                        "zoom-menu",
                        "Ouvrir dans",
                        crate::menu::MenuTrigger::Button(crate::icon::IconName::ExternalLink),
                    )
                    .item(crate::menu::MenuItem::new("code", "VS Code"))
                    .open(true),
                ),
            )
            .child(
                div().absolute().top(u(48.)).left(u(640.)).child(
                    Popover::new(
                        "zoom-popover",
                        Button::new("zoom-popover-button", "Détails"),
                    )
                    .content(|_, _, _| div().p_4().child("Le port 3000 est pris par vite."))
                    .open(true),
                ),
            )
            .child(crate::dialog::ConfirmDialog::new(
                "zoom-dialog",
                "Retirer le projet",
                "Le dossier reste sur le serveur.",
                "Retirer",
                "Annuler",
                true,
            ))
            .child(tooltip_layer(window, cx))
    }
}

#[gpui::test]
fn the_shot_bubble_sits_under_its_absolute_trigger(cx: &mut TestAppContext) {
    for zoom in [1., 1.25] {
        let mut test = cx.clone();
        let (_, cx) = rooted(&mut test, |_, _| Overlays);
        let handle = cx.update(|window, _| window.window_handle());

        cx.simulate_window_scale_factor_change(handle, 2.);
        cx.simulate_resize(size(px(1180. * zoom), px(840. * zoom)));
        cx.update(|_, cx| scale::set(zoom, cx));
        settle(cx);

        let trigger = cx.debug_bounds(TRIGGER).expect("drawn");

        cx.simulate_mouse_move(trigger.center(), None, Modifiers::none());
        settle(cx);

        let bubble = cx.debug_bounds(BUBBLE).expect("the bubble opens");

        assert!(
            bubble.left() <= trigger.center().x && bubble.right() >= trigger.center().x,
            "at {zoom}: trigger {trigger:?}, bubble {bubble:?}"
        );
    }
}
