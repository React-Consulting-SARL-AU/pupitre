use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AnyElement, App, AppContext, Axis, Bounds, Context, CursorStyle, Div, ElementId, Entity,
    Global, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseMoveEvent,
    ParentElement, Pixels, PlatformInput, Point, Render, RenderOnce, ScrollHandle, SharedString,
    Stateful, StatefulInteractiveElement, Styled, WeakEntity, Window, div, point,
    prelude::FluentBuilder, px,
};

use crate::icon::{Icon, IconName};
use crate::popover::floating_card;
use crate::scale::{on, u};
use crate::theme::ActiveTheme;
use crate::tokens::RADIUS_SM;
use crate::typography::TypeExt;

/// The line showing where a dragged row lands, and the chip that follows the pointer.
pub const REORDER_LINE: &str = "reorder-line";
pub const REORDER_CHIP: &str = "reorder-chip";

/// How near a scroller's edge a drag scrolls it, and how fast at the very edge, in design pixels a second.
const EDGE: f32 = 36.;
const SPEED: f32 = 900.;

/// What travels under the pointer: a row, by the list it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dragged {
    pub list: SharedString,
    pub key: SharedString,
    pub label: SharedString,
    pub icon: Option<IconName>,
}

impl Dragged {
    pub fn new(
        list: impl Into<SharedString>,
        key: impl Into<SharedString>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            list: list.into(),
            key: key.into(),
            label: label.into(),
            icon: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    fn is(&self, other: &Self) -> bool {
        self.list == other.list && self.key == other.key
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Before,
    After,
    /// Into what the row stands for, such as a folded section.
    Inside,
}

impl Place {
    pub fn is_after(self) -> bool {
        self == Self::After
    }
}

/// What a row answers to a dragged one held over it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Welcome {
    Taken,
    /// It cannot land here; the reason, when there is one to say, reads under the pointer.
    Refused(Option<SharedString>),
    /// Not this row's business: whatever is around it may answer.
    Ignored,
}

struct Landing {
    target: ElementId,
    place: Place,
    refusal: Option<Option<SharedString>>,
}

/// The drag under way. The chip is GPUI's own for as long as the drag lasts, so its handle says whether it does.
#[derive(Default)]
struct Drag {
    dragged: Option<Dragged>,
    chip: Option<WeakEntity<Chip>>,
    landing: Option<Landing>,
    rolling: bool,
}

impl Global for Drag {}

/// The row being dragged, for a list that shows a place to drop only meanwhile.
pub fn dragging(cx: &App) -> Option<&Dragged> {
    let drag = cx.try_global::<Drag>()?;
    let alive = cx.has_active_drag()
        && drag
            .chip
            .as_ref()
            .is_some_and(|chip| chip.upgrade().is_some());

    drag.dragged.as_ref().filter(|_| alive)
}

/// Escape lets go of the row where it was, whatever holds the keyboard.
pub(crate) fn install(cx: &mut App) {
    cx.intercept_keystrokes(|event, window, cx| {
        if event.keystroke.key == "escape" && dragging(cx).is_some() {
            cx.stop_active_drag(window);
            cx.stop_propagation();
        }
    })
    .detach();
}

struct Chip {
    dragged: Dragged,
    grabbed_at: Point<Pixels>,
}

impl Render for Chip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let refusal = cx
            .try_global::<Drag>()
            .and_then(|drag| drag.landing.as_ref())
            .and_then(|landing| landing.refusal.clone());
        let icon = if refusal.is_some() {
            Some(IconName::CircleSlash)
        } else {
            self.dragged.icon
        };

        div().pl(self.grabbed_at.x).pt(self.grabbed_at.y).child(
            floating_card(&theme)
                .debug_selector(|| REORDER_CHIP.into())
                .ml_3()
                .mt_2()
                .px_2()
                .py(u(6.))
                .flex()
                .flex_col()
                .gap_1()
                .font_ui()
                .text_control()
                .text_color(if refusal.is_some() {
                    colors.ink_3
                } else {
                    colors.ink
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .whitespace_nowrap()
                        .children(icon.map(|icon| Icon::new(icon, colors.ink_3).size(14.)))
                        .child(self.dragged.label.clone()),
                )
                .children(
                    refusal
                        .flatten()
                        .map(|reason| div().w(u(220.)).text_small().child(reason)),
                ),
        )
    }
}

fn lift(
    dragged: &Dragged,
    grabbed_at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Chip> {
    let chip = cx.new(|_| Chip {
        dragged: dragged.clone(),
        grabbed_at,
    });

    cx.set_global(Drag {
        dragged: Some(dragged.clone()),
        chip: Some(chip.downgrade()),
        landing: None,
        rolling: false,
    });
    window.defer(cx, |window, cx| {
        cx.set_active_drag_cursor_style(CursorStyle::ClosedHand, window);
    });
    chip
}

fn land(landing: Option<Landing>, window: &mut Window, cx: &mut App) {
    let cursor = match &landing {
        Some(landing) if landing.refusal.is_some() => CursorStyle::OperationNotAllowed,
        _ => CursorStyle::ClosedHand,
    };

    cx.default_global::<Drag>().landing = landing;
    cx.set_active_drag_cursor_style(cursor, window);
}

fn landing_on<'a>(target: &ElementId, cx: &'a App) -> Option<&'a Landing> {
    cx.try_global::<Drag>()?
        .landing
        .as_ref()
        .filter(|landing| &landing.target == target)
}

/// A row that says it holds something keeps its first third for what comes before it.
fn place_at(at: Point<Pixels>, bounds: Bounds<Pixels>, axis: Axis, holds: bool) -> Place {
    let into = match axis {
        Axis::Vertical => (at.y - bounds.top()) / bounds.size.height,
        Axis::Horizontal => (at.x - bounds.left()) / bounds.size.width,
    };

    match holds {
        true if into < 1. / 3. => Place::Before,
        true => Place::Inside,
        false if into < 0.5 => Place::Before,
        false => Place::After,
    }
}

type Welcomes = Rc<dyn Fn(&Dragged, &App) -> Welcome>;
type Drop = Rc<dyn Fn(&Dragged, Place, &mut Window, &mut App)>;
type Step = Rc<dyn Fn(isize, &mut Window, &mut App)>;

/// A row of a list the reader orders: dragged from anywhere on it, or stepped with Alt and the arrows.
/// A press that does not travel stays a click on what it holds.
#[derive(IntoElement)]
pub struct Reorderable {
    id: ElementId,
    item: Dragged,
    child: AnyElement,
    axis: Axis,
    fixed: bool,
    holds: bool,
    welcomes: Option<Welcomes>,
    on_drop: Option<Drop>,
    on_step: Option<Step>,
}

impl Reorderable {
    pub fn new(id: impl Into<ElementId>, item: Dragged, child: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            item,
            child: child.into_any_element(),
            axis: Axis::Vertical,
            fixed: false,
            holds: false,
            welcomes: None,
            on_drop: None,
            on_step: None,
        }
    }

    /// A tab among tabs, stepped with Shift and the arrows.
    pub fn horizontal(mut self) -> Self {
        self.axis = Axis::Horizontal;
        self
    }

    /// Rows land around it and it does not move itself: a heading, a row being renamed.
    pub fn fixed(mut self, fixed: bool) -> Self {
        self.fixed = fixed;
        self
    }

    /// Rows land inside it, or before it on its first third.
    pub fn holds(mut self) -> Self {
        self.holds = true;
        self
    }

    /// Which rows land here; without it, those of the same list.
    pub fn welcomes(mut self, welcomes: impl Fn(&Dragged, &App) -> Welcome + 'static) -> Self {
        self.welcomes = Some(Rc::new(welcomes));
        self
    }

    /// Without it the row is a handle: it moves, and nothing lands on it.
    pub fn on_drop(
        mut self,
        handler: impl Fn(&Dragged, Place, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_drop = Some(Rc::new(handler));
        self
    }

    pub fn on_step(mut self, handler: impl Fn(isize, &mut Window, &mut App) + 'static) -> Self {
        self.on_step = Some(Rc::new(handler));
        self
    }
}

/// -1 or 1 when the key steps a row along `axis`.
fn step_of(event: &KeyDownEvent, axis: Axis) -> Option<isize> {
    let stroke = &event.keystroke;
    let held = stroke.modifiers;

    match (axis, stroke.key.as_str()) {
        (Axis::Vertical, "up") if held.alt && held.number_of_modifiers() == 1 => Some(-1),
        (Axis::Vertical, "down") if held.alt && held.number_of_modifiers() == 1 => Some(1),
        (Axis::Horizontal, "left") if held.shift && held.number_of_modifiers() == 1 => Some(-1),
        (Axis::Horizontal, "right") if held.shift && held.number_of_modifiers() == 1 => Some(1),
        _ => None,
    }
}

/// What a menu shows beside the gesture [`Reorderable`] answers to on the keyboard.
pub fn step_chord(by: isize, axis: Axis) -> &'static str {
    let mac = cfg!(target_os = "macos");

    match (axis, by < 0) {
        (Axis::Vertical, true) if mac => "⌥↑",
        (Axis::Vertical, false) if mac => "⌥↓",
        (Axis::Vertical, true) => "Alt+↑",
        (Axis::Vertical, false) => "Alt+↓",
        (Axis::Horizontal, true) if mac => "⇧←",
        (Axis::Horizontal, false) if mac => "⇧→",
        (Axis::Horizontal, true) => "Shift+←",
        (Axis::Horizontal, false) => "Shift+→",
    }
}

fn line(axis: Axis, place: Place, cx: &App) -> Div {
    let ink = cx.theme().colors.ink;
    let mark = div().debug_selector(|| REORDER_LINE.into()).absolute();

    match (axis, place) {
        (_, Place::Inside) => mark
            .inset_0()
            .rounded(u(RADIUS_SM))
            .border_1()
            .border_color(ink),
        (Axis::Vertical, _) => {
            mark.left_2()
                .right_2()
                .h(u(2.))
                .rounded_full()
                .bg(ink)
                .map(|line| match place {
                    Place::Before => line.top(u(-1.)),
                    _ => line.bottom(u(-1.)),
                })
        }
        (Axis::Horizontal, _) => {
            mark.top_1()
                .bottom_1()
                .w(u(2.))
                .rounded_full()
                .bg(ink)
                .map(|line| match place {
                    Place::Before => line.left(u(-2.)),
                    _ => line.right(u(-2.)),
                })
        }
    }
}

impl RenderOnce for Reorderable {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            item,
            child,
            axis,
            fixed,
            holds,
            welcomes,
            on_drop,
            on_step,
        } = self;
        let lands = on_drop.is_some();
        let moving = dragging(cx).is_some();
        let lifted = moving && lands && dragging(cx).is_some_and(|dragged| dragged.is(&item));
        let mark = landing_on(&id, cx)
            .filter(|landing| moving && landing.refusal.is_none())
            .map(|landing| landing.place)
            .map(|place| line(axis, place, cx));

        let row = div()
            .id(id.clone())
            .relative()
            .when(axis == Axis::Horizontal, |row| row.flex_none())
            .when(lifted, |row| row.opacity(0.4))
            .when(!fixed, |row| row.on_drag(item.clone(), lift))
            .when_some(on_step, |row, step| {
                row.on_key_down(move |event, window, cx| {
                    if let Some(by) = step_of(event, axis) {
                        step(by, window, cx);
                        cx.stop_propagation();
                    }
                })
            })
            .child(child)
            .children(mark);
        let Some(drop) = on_drop else {
            return row;
        };
        let target = id.clone();

        row.on_drag_move::<Dragged>(move |event, window, cx| {
            let dragged = event.drag(cx).clone();
            let at = event.event.position;
            let answer = if !event.bounds.contains(&at) || dragged.is(&item) {
                Welcome::Ignored
            } else {
                match &welcomes {
                    Some(welcomes) => welcomes(&dragged, cx),
                    None if dragged.list == item.list => Welcome::Taken,
                    None => Welcome::Ignored,
                }
            };
            let refusal = match answer {
                Welcome::Ignored => {
                    if landing_on(&target, cx).is_some() {
                        land(None, window, cx);
                    }

                    return;
                }
                Welcome::Taken => None,
                Welcome::Refused(reason) => Some(reason),
            };

            land(
                Some(Landing {
                    target: target.clone(),
                    place: place_at(at, event.bounds, axis, holds),
                    refusal,
                }),
                window,
                cx,
            );
        })
        // GPUI's `on_drop` takes the drag away from the rows around it even when this one ignores it.
        .on_mouse_up(MouseButton::Left, move |_, window, cx| {
            let Some(dragged) = dragging(cx).cloned() else {
                return;
            };
            let Some((place, refused)) =
                landing_on(&id, cx).map(|landing| (landing.place, landing.refusal.is_some()))
            else {
                return;
            };

            cx.stop_active_drag(window);
            cx.stop_propagation();

            if !refused {
                drop(&dragged, place, window, cx);
            }
        })
    }
}

/// Signed, from nothing at `EDGE` from the border to one on it.
fn pull(at: Point<Pixels>, bounds: Bounds<Pixels>, axis: Axis, window: &Window) -> f32 {
    let edge = on(EDGE, window);
    let (at, start, end) = match axis {
        Axis::Vertical => (at.y, bounds.top(), bounds.bottom()),
        Axis::Horizontal => (at.x, bounds.left(), bounds.right()),
    };

    if at < start + edge {
        -((start + edge - at) / edge).min(1.)
    } else if at > end - edge {
        ((at - end + edge) / edge).min(1.)
    } else {
        0.
    }
}

/// The scroller follows a row held near its edges for as long as it stays there.
pub fn scroll_while_dragging(
    scroller: Stateful<Div>,
    handle: &ScrollHandle,
    axis: Axis,
) -> Stateful<Div> {
    let handle = handle.clone();

    scroller.on_drag_move::<Dragged>(move |event, window, cx| {
        let still = !event.bounds.contains(&event.event.position)
            || pull(event.event.position, event.bounds, axis, window) == 0.;

        if still || cx.default_global::<Drag>().rolling {
            return;
        }

        cx.default_global::<Drag>().rolling = true;

        let started = cx.background_executor().now();

        roll(handle.clone(), axis, started, window);
    })
}

fn roll(handle: ScrollHandle, axis: Axis, last: Instant, window: &mut Window) {
    window.on_next_frame(move |window, cx| {
        let at = window.mouse_position();

        // The rows moved under a pointer that did not: they are asked again where it stands.
        if dragging(cx).is_some() {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: at,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: window.modifiers(),
                }),
                cx,
            );
        }

        let now = cx.background_executor().now();
        let elapsed = now.saturating_duration_since(last).as_secs_f32().min(0.05);
        let step = pull(at, handle.bounds(), axis, window) * elapsed * on(SPEED, window);
        let (from, end) = (handle.offset(), handle.max_offset());
        let to = match axis {
            Axis::Vertical => point(from.x, (from.y - step).clamp(-end.y, px(0.))),
            Axis::Horizontal => point((from.x - step).clamp(-end.x, px(0.)), from.y),
        };
        let stuck = to == from && elapsed > 0.;

        if dragging(cx).is_none() || !handle.bounds().contains(&at) || stuck {
            cx.default_global::<Drag>().rolling = false;

            return;
        }

        handle.set_offset(to);
        window.refresh();
        roll(handle, axis, now, window);
    });
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use super::*;
    use crate::testing::{FRAME_MILLIS, frame, press, rooted};

    const ROWS: [&str; 12] = [
        "row-0", "row-1", "row-2", "row-3", "row-4", "row-5", "row-6", "row-7", "row-8", "row-9",
        "row-10", "row-11",
    ];

    /// A scroller 200 px high over twelve rows of 40; `row-11` refuses, `row-10` holds.
    #[derive(Default)]
    struct List {
        scroll: ScrollHandle,
        dropped: Vec<(String, usize, Place)>,
        clicked: Vec<usize>,
        stepped: Vec<isize>,
    }

    impl Render for List {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let rows = ROWS.into_iter().enumerate().map(|(index, name)| {
                let (list, clicks, steps) = (cx.entity(), cx.entity(), cx.entity());

                Reorderable::new(
                    name,
                    Dragged::new("rows", name, name),
                    gpui_base::Button::new(("button", index))
                        .debug_selector(move || name.into())
                        .h(px(40.))
                        .w(px(200.))
                        .on_click(move |_, _, cx| {
                            clicks.update(cx, |list, _| list.clicked.push(index));
                        }),
                )
                .when(index == 10, Reorderable::holds)
                .when(index == 11, |row| {
                    row.welcomes(|_, _| Welcome::Refused(Some("It stays there.".into())))
                })
                .on_step(move |by, _, cx| steps.update(cx, |list, _| list.stepped.push(by)))
                .on_drop(move |dragged, place, _, cx| {
                    let key = dragged.key.to_string();

                    list.update(cx, |list, _| list.dropped.push((key, index, place)));
                })
            });

            div().size_full().child(scroll_while_dragging(
                div()
                    .id("list")
                    .w(px(200.))
                    .h(px(200.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
                &self.scroll,
                Axis::Vertical,
            ))
        }
    }

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    fn drag(from: Point<Pixels>, to: Point<Pixels>, cx: &mut VisualTestContext) {
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(
            point(from.x + px(6.), from.y),
            MouseButton::Left,
            Modifiers::none(),
        );
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    }

    fn release(at: Point<Pixels>, cx: &mut VisualTestContext) {
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    }

    #[gpui::test]
    fn a_row_lands_where_the_line_shows_and_the_list_never_moves(cx: &mut TestAppContext) {
        let (list, cx) = rooted(cx, |_, _| List::default());
        let before = cx.debug_bounds("row-2").expect("the third row is drawn");

        drag(at(50., 20.), at(50., 90.), cx);

        let line = cx.debug_bounds(REORDER_LINE).expect("a line shows");

        assert_eq!(cx.debug_bounds("row-2"), Some(before));
        assert!((line.center().y - before.top()).abs() <= px(1.), "{line:?}");
        assert!(cx.debug_bounds(REORDER_CHIP).is_some());

        cx.simulate_mouse_move(at(50., 115.), MouseButton::Left, Modifiers::none());
        release(at(50., 115.), cx);

        assert_eq!(cx.debug_bounds(REORDER_LINE), None);
        assert_eq!(cx.debug_bounds(REORDER_CHIP), None);
        list.read_with(cx, |list, _| {
            assert_eq!(list.dropped, [("row-0".to_owned(), 2, Place::After)]);
            assert!(list.clicked.is_empty());
        });
    }

    #[gpui::test]
    fn a_press_that_does_not_travel_stays_a_click(cx: &mut TestAppContext) {
        let (list, cx) = rooted(cx, |_, _| List::default());

        cx.simulate_click(at(50., 60.), Modifiers::none());

        list.read_with(cx, |list, _| {
            assert_eq!(list.clicked, [1]);
            assert!(list.dropped.is_empty());
        });
    }

    #[gpui::test]
    fn escape_lets_go_and_the_release_that_follows_does_nothing(cx: &mut TestAppContext) {
        let (list, cx) = rooted(cx, |_, _| List::default());

        drag(at(50., 20.), at(50., 90.), cx);
        press("escape", cx);

        assert_eq!(cx.debug_bounds(REORDER_LINE), None);
        assert!(cx.update(|_, cx| dragging(cx).is_none()));

        release(at(50., 90.), cx);
        list.read_with(cx, |list, _| {
            assert!(list.dropped.is_empty());
            assert!(list.clicked.is_empty());
        });
    }

    #[gpui::test]
    fn a_row_held_at_the_edge_scrolls_the_list_and_lands_on_what_came(cx: &mut TestAppContext) {
        let (list, cx) = rooted(cx, |_, _| List::default());

        drag(at(50., 20.), at(50., 195.), cx);

        for _ in 0..60 {
            frame(FRAME_MILLIS, cx);
        }

        let end = list.read_with(cx, |list, _| list.scroll.max_offset().y);

        assert_eq!(list.read_with(cx, |list, _| -list.scroll.offset().y), end);
        assert_eq!(cx.debug_bounds(REORDER_LINE), None, "the last row refuses");

        cx.simulate_mouse_move(at(50., 145.), MouseButton::Left, Modifiers::none());
        release(at(50., 145.), cx);
        list.read_with(cx, |list, _| {
            assert_eq!(list.dropped, [("row-0".to_owned(), 10, Place::Inside)]);
        });
    }

    #[gpui::test]
    fn alt_and_the_arrows_step_the_row_under_the_keyboard(cx: &mut TestAppContext) {
        let (list, cx) = rooted(cx, |_, _| List::default());

        press("tab", cx);
        press("alt-down", cx);
        press("alt-up", cx);
        press("down", cx);

        list.read_with(cx, |list, _| assert_eq!(list.stepped, [1, -1]));
    }
}
