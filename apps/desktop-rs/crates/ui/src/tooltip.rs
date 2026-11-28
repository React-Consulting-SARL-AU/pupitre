use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, App, AppContext, Bounds, Context, ElementId, Entity,
    FocusHandle, Global, InteractiveElement, IntoElement, ParentElement, Pixels, Render,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, WindowId, canvas, div,
    relative,
};
use gpui_base::{Placement, TooltipDefaults, TooltipOverlay, TooltipRequest, TooltipTransition};

use crate::focus::child_id;
use crate::scale::{on, u};
use crate::theme::ActiveTheme;
use crate::tokens::{MOTION_FAST, RADIUS_SM};
use crate::typography::TypeExt;

const OPEN_DELAY: Duration = Duration::from_millis(150);
const GROUP_TIMEOUT: Duration = Duration::from_millis(500);
const SIDE_OFFSET: f32 = 6.;
pub(crate) const BUBBLE: &str = "tooltip-bubble";

pub(crate) fn install_defaults(cx: &mut App) {
    TooltipDefaults::new()
        .with_show_delay(OPEN_DELAY)
        .with_grace_period(GROUP_TIMEOUT)
        .install(cx);
}

struct Trigger {
    bounds: Cell<Bounds<Pixels>>,
    focus: FocusHandle,
    focused: Cell<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Opener {
    Pointer,
    Keyboard,
}

struct Owner {
    trigger: Weak<Trigger>,
    opener: Opener,
}

impl Owner {
    fn is(&self, trigger: &Rc<Trigger>) -> bool {
        Weak::ptr_eq(&self.trigger, &Rc::downgrade(trigger))
    }
}

#[derive(Clone)]
struct Layer {
    overlay: Entity<TooltipOverlay>,
    owner: Rc<RefCell<Option<Owner>>>,
}

impl Layer {
    fn show(
        &self,
        trigger: &Rc<Trigger>,
        opener: Opener,
        label: SharedString,
        window: &mut Window,
        cx: &mut App,
    ) {
        let request = TooltipRequest::new(trigger.bounds.get(), move |_, cx| {
            let words = label.clone();
            cx.new(|_| Words(words)).into()
        })
        .with_placement(Placement::Bottom)
        .with_offset(on(SIDE_OFFSET, window));

        self.owner.replace(Some(Owner {
            trigger: Rc::downgrade(trigger),
            opener,
        }));
        self.overlay
            .update(cx, |overlay, cx| overlay.request_show(request, window, cx));
    }

    fn hide(&self, trigger: &Rc<Trigger>, opener: Opener, window: &mut Window, cx: &mut App) {
        let ours = self
            .owner
            .borrow()
            .as_ref()
            .is_some_and(|owner| owner.is(trigger) && owner.opener == opener);

        if !ours {
            return;
        }

        self.owner.take();
        self.overlay
            .update(cx, |overlay, cx| overlay.request_hide(window, cx));
    }

    fn owned_by(&self, trigger: &Rc<Trigger>) -> bool {
        self.owner
            .borrow()
            .as_ref()
            .is_some_and(|owner| owner.is(trigger))
    }

    fn dismiss(&self, cx: &mut App) {
        self.owner.take();
        self.overlay.update(cx, |overlay, cx| overlay.hide(cx));
    }

    // A trigger that unmounts or moves away under a still pointer never hears the hover end.
    fn dismiss_orphan(&self, window: &mut Window, cx: &mut App) {
        let still_owned = match self.owner.borrow().as_ref() {
            None => return,
            Some(owner) => owner
                .trigger
                .upgrade()
                .is_some_and(|trigger| match owner.opener {
                    Opener::Pointer => trigger.bounds.get().contains(&window.mouse_position()),
                    Opener::Keyboard => trigger.focused.get(),
                }),
        };

        if still_owned {
            window.request_animation_frame();
            return;
        }

        let layer = self.clone();

        window.defer(cx, move |_, cx| layer.dismiss(cx));
    }
}

#[derive(Default)]
struct Layers(HashMap<WindowId, Layer>);

impl Global for Layers {}

/// The window's one bubble; the root view places it once, every trigger in the window asks it.
pub struct TooltipLayer;

impl TooltipLayer {
    fn of(window: &mut Window, cx: &mut App) -> Layer {
        let id = window.window_handle().window_id();

        if let Some(layer) = cx.default_global::<Layers>().0.get(&id) {
            return layer.clone();
        }

        let layer = Layer {
            overlay: cx.new(|_| TooltipOverlay::new().render_with(bubble)),
            owner: Rc::default(),
        };

        cx.default_global::<Layers>().0.insert(id, layer.clone());
        layer
    }
}

pub fn tooltip_layer(window: &mut Window, cx: &mut App) -> AnyElement {
    let layer = TooltipLayer::of(window, cx);
    let watch = layer.clone();

    div()
        .child(layer.overlay)
        .child(
            canvas(
                move |_, window, cx| watch.dismiss_orphan(window, cx),
                |_, _, _, _| {},
            )
            .absolute()
            .size_0(),
        )
        .into_any_element()
}

struct Words(SharedString);

impl Render for Words {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0.clone()
    }
}

fn bubble(
    words: gpui::AnyView,
    transition: TooltipTransition,
    _: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.theme();
    let epoch = match transition {
        TooltipTransition::Enter { epoch } | TooltipTransition::Switch { epoch, .. } => epoch,
    };

    div()
        .debug_selector(|| BUBBLE.into())
        .max_w(u(320.))
        .rounded(u(RADIUS_SM))
        .border_1()
        .border_color(theme.colors.line)
        .bg(theme.colors.surface)
        .shadow(theme.overlay.clone())
        .px_2()
        .py_1()
        .font_ui()
        .text_small()
        .line_height(relative(1.375))
        .text_color(theme.colors.ink_2)
        .child(words)
        .with_animation(
            ElementId::NamedInteger("tooltip".into(), epoch as u64),
            Animation::new(Duration::from_millis(MOTION_FAST.millis)),
            |bubble, delta| bubble.opacity(delta),
        )
        .into_any_element()
}

fn follow_focus(
    layer: &Layer,
    trigger: &Rc<Trigger>,
    label: &SharedString,
    window: &mut Window,
    cx: &mut App,
) {
    let focused = trigger.focus.contains_focused(window, cx);
    let was_focused = trigger.focused.replace(focused);

    if focused == was_focused {
        return;
    }

    let layer = layer.clone();
    let trigger = trigger.clone();
    let label = label.clone();
    let by_keyboard = window.last_input_was_keyboard();

    window.defer(cx, move |window, cx| {
        if !focused {
            layer.hide(&trigger, Opener::Keyboard, window, cx);
        } else if by_keyboard {
            layer.show(&trigger, Opener::Keyboard, label, window, cx);
        }
    });
}

/// Turns a stateful element into a trigger: the bubble opens on hover or keyboard focus, closes on press or Escape.
pub fn with_tooltip(
    element: Stateful<gpui::Div>,
    id: &ElementId,
    label: SharedString,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<gpui::Div> {
    let (layer, trigger) = trigger_of(id, window, cx);
    let focus = trigger.focus.clone();

    bubble_on(element.track_focus(&focus), layer, trigger, label, true)
}

/// The same bubble on a focus handle the caller keeps, for a control the keyboard is moved onto from outside.
pub fn with_tooltip_focus(
    element: Stateful<gpui::Div>,
    id: &ElementId,
    label: SharedString,
    focus: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<gpui::Div> {
    let layer = TooltipLayer::of(window, cx);
    let trigger = window
        .use_keyed_state(child_id(id, "tooltip"), cx, |_, _| {
            Rc::new(Trigger {
                bounds: Cell::default(),
                focus: focus.clone(),
                focused: Cell::new(false),
            })
        })
        .read(cx)
        .clone();

    bubble_on(element.track_focus(focus), layer, trigger, label, true)
}

/// The same bubble for a control that owns its focus, such as a stepper the keyboard never lands on: the pointer alone opens it.
pub fn with_pointer_tooltip<E>(
    element: E,
    id: &ElementId,
    label: SharedString,
    window: &mut Window,
    cx: &mut App,
) -> E
where
    E: StatefulInteractiveElement + ParentElement + Styled,
{
    PointerBubble::new(id, label, window, cx).on(element)
}

/// A pointer bubble prepared while the window is at hand, for an element built later without it.
pub(crate) struct PointerBubble {
    layer: Layer,
    trigger: Rc<Trigger>,
    label: SharedString,
}

impl PointerBubble {
    pub(crate) fn new(
        id: &ElementId,
        label: SharedString,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let (layer, trigger) = trigger_of(id, window, cx);

        Self {
            layer,
            trigger,
            label,
        }
    }

    pub(crate) fn on<E>(self, element: E) -> E
    where
        E: StatefulInteractiveElement + ParentElement + Styled,
    {
        bubble_on(element, self.layer, self.trigger, self.label, false)
    }
}

fn trigger_of(id: &ElementId, window: &mut Window, cx: &mut App) -> (Layer, Rc<Trigger>) {
    let layer = TooltipLayer::of(window, cx);
    let trigger = window
        .use_keyed_state(child_id(id, "tooltip"), cx, |_, cx| {
            Rc::new(Trigger {
                bounds: Cell::default(),
                focus: cx.focus_handle(),
                focused: Cell::new(false),
            })
        })
        .read(cx)
        .clone();

    (layer, trigger)
}

fn bubble_on<E>(
    mut element: E,
    layer: Layer,
    trigger: Rc<Trigger>,
    label: SharedString,
    by_keyboard: bool,
) -> E
where
    E: StatefulInteractiveElement + ParentElement + Styled,
{
    let probe = (layer.clone(), trigger.clone(), label.clone());
    let hovering = (layer.clone(), trigger.clone());
    let escaping = (layer.clone(), trigger.clone());

    // The probe needs a positioned trigger, but forcing `relative` on an absolute one stretches it across its parent.
    if element.style().position.is_none() {
        element = element.relative();
    }

    element
        .child(
            canvas(
                move |bounds, window, cx| {
                    let (layer, trigger, label) = &probe;

                    trigger.bounds.set(bounds);
                    if by_keyboard {
                        follow_focus(layer, trigger, label, window, cx);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .on_hover(move |hovered, window, cx| {
            let (layer, trigger) = &hovering;

            if *hovered {
                layer.show(trigger, Opener::Pointer, label.clone(), window, cx);
            } else {
                layer.hide(trigger, Opener::Pointer, window, cx);
            }
        })
        .on_key_down(move |event, _, cx| {
            let (layer, trigger) = &escaping;

            if event.keystroke.key == "escape" && layer.owned_by(trigger) {
                layer.dismiss(cx);
                cx.stop_propagation();
            }
        })
        .capture_any_mouse_down(move |_, _, cx| layer.dismiss(cx))
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};

    use super::*;

    const POINTER: gpui::Point<Pixels> = point(px(20.), px(20.));

    struct Host {
        mounted: bool,
        button: FocusHandle,
    }

    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let id = ElementId::from("trigger");
            let button = div().size(u(40.)).track_focus(&self.button);
            let trigger = self.mounted.then(|| {
                with_tooltip(
                    div().id(id.clone()).child(button),
                    &id,
                    "Copy".into(),
                    window,
                    cx,
                )
            });

            div()
                .size_full()
                .children(trigger)
                .child(tooltip_layer(window, cx))
        }
    }

    fn mount(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        cx.update(crate::init);

        let (host, cx) = cx.add_window_view(|_, cx| Host {
            mounted: true,
            button: cx.focus_handle(),
        });

        (host, cx)
    }

    fn settle(cx: &mut VisualTestContext) {
        cx.executor().advance_clock(OPEN_DELAY * 2);
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }

    fn open(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        let (host, cx) = mount(cx);

        settle(cx);
        cx.simulate_mouse_move(POINTER, None, Modifiers::none());
        settle(cx);

        assert!(
            cx.debug_bounds(BUBBLE).is_some(),
            "the bubble opens on hover"
        );
        (host, cx)
    }

    fn focus_by_keyboard(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        let (host, cx) = mount(cx);

        cx.simulate_keystrokes("shift");
        host.update_in(cx, |host, window, cx| window.focus(&host.button, cx));
        settle(cx);

        assert!(
            cx.debug_bounds(BUBBLE).is_some(),
            "the bubble opens on keyboard focus"
        );
        (host, cx)
    }

    #[gpui::test]
    fn escape_closes_a_bubble_opened_by_keyboard_focus(cx: &mut TestAppContext) {
        let (_, cx) = focus_by_keyboard(cx);

        cx.simulate_keystrokes("escape");
        settle(cx);

        assert!(cx.debug_bounds(BUBBLE).is_none());
    }

    #[gpui::test]
    fn the_bubble_closes_when_focus_leaves_its_trigger(cx: &mut TestAppContext) {
        let (_, cx) = focus_by_keyboard(cx);

        cx.update(|window, cx| window.blur(cx));
        settle(cx);

        assert!(cx.debug_bounds(BUBBLE).is_none());
    }

    #[gpui::test]
    fn a_pointer_focus_opens_no_bubble(cx: &mut TestAppContext) {
        let (host, cx) = mount(cx);

        cx.simulate_mouse_move(point(px(200.), px(200.)), None, Modifiers::none());
        host.update_in(cx, |host, window, cx| window.focus(&host.button, cx));
        settle(cx);

        assert!(cx.debug_bounds(BUBBLE).is_none());
    }

    #[gpui::test]
    fn escape_closes_a_hovered_bubble(cx: &mut TestAppContext) {
        let (host, cx) = open(cx);

        host.update_in(cx, |host, window, cx| window.focus(&host.button, cx));
        cx.simulate_keystrokes("escape");
        settle(cx);

        assert!(cx.debug_bounds(BUBBLE).is_none());
    }

    #[gpui::test]
    fn the_bubble_closes_when_its_trigger_unmounts_under_a_still_pointer(cx: &mut TestAppContext) {
        let (host, cx) = open(cx);

        host.update(cx, |host, cx| {
            host.mounted = false;
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();

        assert!(cx.debug_bounds(BUBBLE).is_none());
    }

    #[gpui::test]
    fn a_press_on_the_trigger_closes_the_bubble(cx: &mut TestAppContext) {
        let (_, cx) = open(cx);

        cx.simulate_mouse_down(POINTER, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();

        assert!(cx.debug_bounds(BUBBLE).is_none());
    }
}
