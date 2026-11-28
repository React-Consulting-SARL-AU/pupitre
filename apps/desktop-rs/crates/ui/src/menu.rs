use std::rc::Rc;

use gpui::{
    Anchor, AnyElement, App, Axis, CursorStyle, ElementId, Entity, FocusHandle, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement,
    Pixels, Point, RenderOnce, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Window, anchored, deferred, div, prelude::FluentBuilder, px, svg,
};

use crate::button::{Button, ButtonSize, ButtonVariant};
use crate::focus::child_id;
use crate::glide::wheel_glide;
use crate::icon::IconName;
use crate::icon_button::IconButton;
use crate::label::Label;
use crate::popover::{Popover, floating_card};
use crate::scale::{on, u};
use crate::scroll::scrollbar;
use crate::theme::ActiveTheme;
use crate::tokens::RADIUS_SM;
use crate::typography::TypeExt;

type Pick = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;
type Close = Rc<dyn Fn(&mut Window, &mut App)>;
type OpenChange = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type Opens = Rc<dyn Fn(&MouseDownEvent, &App) -> bool>;

/// One line of a [`Menu`]: what it reports when picked, and how it reads.
pub struct MenuItem {
    value: SharedString,
    label: SharedString,
    detail: Option<SharedString>,
    icon: Option<IconName>,
    leading: Option<AnyElement>,
    current: bool,
    disabled: bool,
    parted: bool,
}

impl MenuItem {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            detail: None,
            icon: None,
            leading: None,
            current: false,
            disabled: false,
            parted: false,
        }
    }

    /// A line drawn above it, setting it apart from the lines before, as a gesture after a list of things.
    pub fn parted(mut self, parted: bool) -> Self {
        self.parted = parted;
        self
    }

    /// A second, data-faced reading after the name, such as a host.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Drawn before the name in place of an icon, such as a status dot.
    pub fn leading(mut self, leading: impl IntoElement) -> Self {
        self.leading = Some(leading.into_any_element());
        self
    }

    /// The line that is already in force: drawn heavier, and picking it does nothing.
    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    fn pickable(&self) -> bool {
        !self.current && !self.disabled
    }
}

/// How a menu shows before it opens.
pub enum MenuTrigger {
    /// A bare glyph whose bubble carries the menu's name.
    Icon(IconName),
    /// A small button with the menu's name and a chevron.
    Button(IconName),
    /// The caller's own element, such as the sidebar's server card.
    Custom(AnyElement),
}

#[derive(Default)]
struct Highlight(Option<usize>);

/// A list of gestures that opens from its trigger; the arrows walk it, Enter picks, Escape closes.
#[derive(IntoElement)]
pub struct Menu {
    id: ElementId,
    label: SharedString,
    trigger: MenuTrigger,
    heading: Option<SharedString>,
    items: Vec<MenuItem>,
    anchor: Anchor,
    on_pick: Option<Pick>,
    open: Option<bool>,
    on_open_change: Option<OpenChange>,
}

impl Menu {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        trigger: MenuTrigger,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            trigger,
            heading: None,
            items: Vec::new(),
            anchor: Anchor::TopLeft,
            on_pick: None,
            open: None,
            on_open_change: None,
        }
    }

    /// Held by the caller, for a trigger that draws itself open.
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

    /// A caption over the lines, for a menu whose trigger does not say what it lists.
    pub fn heading(mut self, heading: impl Into<SharedString>) -> Self {
        self.heading = Some(heading.into());
        self
    }

    pub fn item(mut self, item: MenuItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }

    pub fn on_pick(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }
}

/// The next line the keyboard can land on, wrapping, past the lines that cannot be picked.
fn next(pickable: &[bool], from: Option<usize>, by: isize) -> Option<usize> {
    let count = pickable.len() as isize;
    let start = from.map_or(if by > 0 { -1 } else { count }, |index| index as isize);

    (1..=count)
        .map(|step| (start + by * step).rem_euclid(count) as usize)
        .find(|&index| pickable[index])
}

struct Steering {
    values: Vec<SharedString>,
    pickable: Vec<bool>,
    highlight: Entity<Highlight>,
    scroll: ScrollHandle,
    pick: Option<Pick>,
    close: Close,
}

impl Steering {
    fn on_key(&self, event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
        let at = self.highlight.read(cx).0;
        let moved = match event.keystroke.key.as_str() {
            "down" => next(&self.pickable, at, 1),
            "up" => next(&self.pickable, at, -1),
            "home" => next(&self.pickable, None, 1),
            "end" => next(&self.pickable, None, -1),
            "enter" | "space" => {
                if let (Some(index), Some(pick)) = (at, &self.pick) {
                    let value = self.values[index].clone();

                    (self.close)(window, cx);
                    pick(&value, window, cx);
                }
                cx.stop_propagation();
                return;
            }
            _ => return,
        };

        if let Some(index) = moved {
            self.scroll.scroll_to_item(index);
        }
        self.highlight.update(cx, |highlight, cx| {
            highlight.0 = moved;
            cx.notify();
        });
        cx.stop_propagation();
    }
}

/// What an open menu keeps between frames: where its lines scroll, and which line the keyboard is on.
fn menu_state(
    id: &ElementId,
    window: &mut Window,
    cx: &mut App,
) -> (Entity<Highlight>, ScrollHandle) {
    let highlight =
        window.use_keyed_state(child_id(id, "highlight"), cx, |_, _| Highlight::default());
    let scroll = window
        .use_keyed_state(child_id(id, "scroll"), cx, |_, _| ScrollHandle::new())
        .read(cx)
        .clone();

    (highlight, scroll)
}

/// A menu never runs past the window: taller than it, its lines scroll inside the card.
fn room(window: &Window) -> Pixels {
    window.viewport_size().height - on(2. * WINDOW_MARGIN, window)
}

const WINDOW_MARGIN: f32 = 8.;

impl RenderOnce for Menu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus: FocusHandle = window
            .use_keyed_state(child_id(&self.id, "list-focus"), cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone();
        let (highlight, scroll) = menu_state(&self.id, window, cx);
        let max_height = room(window);

        let trigger = match self.trigger {
            MenuTrigger::Icon(icon) => {
                IconButton::new(child_id(&self.id, "trigger"), icon, self.label.clone())
                    .variant(ButtonVariant::Discreet)
                    .into_any_element()
            }
            MenuTrigger::Button(icon) => {
                Button::new(child_id(&self.id, "trigger"), self.label.clone())
                    .icon(icon)
                    .size(ButtonSize::Sm)
                    .trailing(IconName::ChevronDown)
                    .into_any_element()
            }
            MenuTrigger::Custom(element) => element,
        };

        let lines = Lines {
            id: self.id.clone(),
            heading: self.heading,
            items: self.items,
            highlight,
            scroll,
            max_height,
            pick: self.on_pick,
            focus: focus.clone(),
        };

        Popover::new(self.id, trigger)
            .anchor(self.anchor)
            .focus(&focus)
            .when_some(self.open, Popover::open)
            .when_some(self.on_open_change, |popover, change| {
                popover.on_open_change(move |open, window, cx| change(open, window, cx))
            })
            .content(move |close, window, cx| lines.render(close, window, cx))
    }
}

/// The lines of an open menu, shared by the menu under a trigger and the one under the pointer.
struct Lines {
    id: ElementId,
    heading: Option<SharedString>,
    items: Vec<MenuItem>,
    highlight: Entity<Highlight>,
    scroll: ScrollHandle,
    max_height: Pixels,
    pick: Option<Pick>,
    focus: FocusHandle,
}

impl Lines {
    fn render(self, close: Close, window: &mut Window, cx: &mut App) -> gpui::Div {
        let colors = cx.theme().colors;
        let rem = window.rem_size();
        let Self {
            id,
            heading,
            items,
            highlight,
            scroll,
            max_height,
            pick,
            focus,
        } = self;
        let glide = wheel_glide(&id, scroll.clone(), Axis::Vertical, window, cx);
        let steering = Steering {
            values: items.iter().map(|item| item.value.clone()).collect(),
            pickable: items.iter().map(MenuItem::pickable).collect(),
            highlight: highlight.clone(),
            scroll: scroll.clone(),
            pick: pick.clone(),
            close: close.clone(),
        };
        let at = highlight.read(cx).0;

        let lines = items.into_iter().enumerate().map(|(index, item)| {
            let pickable = item.pickable();
            let hover = highlight.clone();
            let picked = (item.value.clone(), pick.clone(), close.clone());

            let line = div()
                .id(ElementId::from((child_id(&id, "item"), item.value.clone())))
                .debug_selector(move || format!("{MENU}-line-{index}"))
                .flex()
                .items_center()
                .gap_2()
                .rounded(u(RADIUS_SM))
                .px_2()
                .py(u(6.))
                .text_control()
                .text_color(colors.ink_2)
                .when(item.current, |line| {
                    line.font_weight(FontWeight::MEDIUM).text_color(colors.ink)
                })
                .when(item.disabled, |line| line.opacity(0.4))
                .when(pickable && at == Some(index), |line| {
                    line.bg(colors.raised).text_color(colors.ink)
                })
                .when(pickable, |line| {
                    line.cursor(CursorStyle::PointingHand)
                        .on_mouse_move(move |_, _, cx| {
                            if hover.read(cx).0 != Some(index) {
                                hover.update(cx, |highlight, cx| {
                                    highlight.0 = Some(index);
                                    cx.notify();
                                });
                            }
                        })
                        .on_click(move |_, window, cx| {
                            let (value, pick, close) = &picked;

                            close(window, cx);
                            if let Some(pick) = pick {
                                pick(value, window, cx);
                            }
                        })
                })
                .when_some(item.icon, |line, icon| {
                    line.child(
                        svg()
                            .path(icon.path())
                            .size(u(13.))
                            .flex_none()
                            .text_color(colors.ink_3),
                    )
                })
                .children(item.leading)
                .child(div().flex_1().min_w_0().truncate().child(item.label))
                .when_some(item.detail, |line, detail| {
                    line.child(
                        div()
                            .flex_none()
                            .font_data()
                            .text_caption()
                            .text_color(colors.ink_3)
                            .child(detail),
                    )
                });

            div()
                .when(item.parted, |block| {
                    block.child(div().my_1().h(px(1.)).bg(colors.line))
                })
                .child(line)
        });

        let heading =
            heading.map(|heading| div().px_2().pt(u(6.)).pb_1().child(Label::new(heading)));
        let heading_room = if heading.is_some() {
            u(HEADING_ROOM).to_pixels(rem)
        } else {
            px(0.)
        };

        div()
            .debug_selector(|| MENU.into())
            .track_focus(&focus)
            .on_key_down(move |event, window, cx| steering.on_key(event, window, cx))
            .min_w(u(176.))
            .max_h(max_height)
            .flex()
            .flex_col()
            .p_1()
            .font_ui()
            .children(heading)
            .child(
                div()
                    .relative()
                    .min_h_0()
                    .child(
                        div()
                            .id(child_id(&id, "lines"))
                            .max_h(max_height - u(8.).to_pixels(rem) - heading_room)
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .children(lines),
                    )
                    .child(glide)
                    .child(scrollbar(child_id(&id, "bar"), &scroll)),
            )
    }
}

/// The height a heading takes over the lines: its padding and one line of label.
const HEADING_ROOM: f32 = 28.;

#[derive(Default)]
struct Pointed {
    at: Option<Point<Pixels>>,
    before: Option<FocusHandle>,
}

/// The menu a secondary press opens where it landed, over the element it is about.
#[derive(IntoElement)]
pub struct ContextMenu {
    id: ElementId,
    target: AnyElement,
    items: Vec<MenuItem>,
    on_pick: Option<Pick>,
    opens: Option<Opens>,
    fill: bool,
}

impl ContextMenu {
    pub fn new(id: impl Into<ElementId>, target: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            target: target.into_any_element(),
            items: Vec::new(),
            on_pick: None,
            opens: None,
            fill: false,
        }
    }

    /// The target takes the whole of its parent, as a terminal does: without it the menu's wrapper sizes to its content.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// Which secondary presses open the menu, read at the press; the others reach the target untouched.
    pub fn opens_when(mut self, opens: impl Fn(&MouseDownEvent, &App) -> bool + 'static) -> Self {
        self.opens = Some(Rc::new(opens));
        self
    }

    pub fn item(mut self, item: MenuItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn on_pick(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }
}

fn put_away(pointed: &Entity<Pointed>, window: &mut Window, cx: &mut App) {
    let before = pointed.update(cx, |pointed, cx| {
        pointed.at = None;
        cx.notify();
        pointed.before.take()
    });

    if let Some(before) = before {
        window.focus(&before, cx);
    }
}

impl RenderOnce for ContextMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let focus: FocusHandle = window
            .use_keyed_state(child_id(&self.id, "list-focus"), cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone();
        let (highlight, scroll) = menu_state(&self.id, window, cx);
        let max_height = room(window);
        let margin = on(WINDOW_MARGIN, window);
        let pointed =
            window.use_keyed_state(child_id(&self.id, "pointed"), cx, |_, _| Pointed::default());
        let at = pointed.read(cx).at;

        let opener = (pointed.clone(), highlight.clone(), focus.clone());
        let opens = self.opens;
        let closer = pointed.clone();
        let escaper = pointed.clone();
        let close: Close = Rc::new(move |window, cx| put_away(&closer, window, cx));

        let menu = at.map(|at| {
            let lines = Lines {
                id: self.id.clone(),
                heading: None,
                items: self.items,
                highlight,
                scroll,
                max_height,
                pick: self.on_pick,
                focus,
            }
            .render(close.clone(), window, cx);

            deferred(
                anchored()
                    .position(at)
                    .snap_to_window_with_margin(margin)
                    .child(
                        floating_card(&theme)
                            .id(child_id(&self.id, "card"))
                            .occlude()
                            .on_mouse_down_out(move |_, window, cx| close(window, cx))
                            .on_key_down(move |event, window, cx| {
                                if event.keystroke.key == "escape" {
                                    put_away(&escaper, window, cx);
                                    cx.stop_propagation();
                                }
                            })
                            .child(lines),
                    ),
            )
            .with_priority(2)
        });

        div()
            .id(self.id.clone())
            .when(self.fill, |root| root.size_full())
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                if opens.as_ref().is_some_and(|opens| !opens(event, cx)) {
                    return;
                }

                let (pointed, highlight, focus) = &opener;
                let before = window.focused(cx);

                pointed.update(cx, |pointed, cx| {
                    pointed.at = Some(event.position);
                    pointed.before = before;
                    cx.notify();
                });
                highlight.update(cx, |highlight, _| highlight.0 = None);
                window.focus(focus, cx);
                cx.stop_propagation();
            })
            .child(self.target)
            .children(menu)
    }
}

pub(crate) const MENU: &str = "menu";

#[cfg(test)]
mod tests {
    use gpui::{Bounds, Context, Modifiers, Render, TestAppContext, VisualTestContext, point};

    use super::*;
    use crate::testing::{press, rooted};

    struct Host {
        picked: Vec<String>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let host = cx.entity().downgrade();

            div().p_2().child(
                Menu::new(
                    "project-actions",
                    "Project actions",
                    MenuTrigger::Icon(IconName::Settings),
                )
                .item(MenuItem::new("restart", "Restart").icon(IconName::RotateCw))
                .item(MenuItem::new("pull", "Pull").disabled(true))
                .item(MenuItem::new("logs", "Clear the logs").icon(IconName::Eraser))
                .on_pick(move |value, _, cx| {
                    let value = value.to_string();

                    host.update(cx, |host, cx| {
                        host.picked.push(value);
                        cx.notify();
                    })
                    .ok();
                }),
            )
        }
    }

    fn opened(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        let (host, cx) = rooted(cx, |_, _| Host { picked: Vec::new() });

        cx.simulate_click(point(px(20.), px(20.)), Modifiers::none());
        cx.run_until_parked();

        assert!(cx.debug_bounds(MENU).is_some(), "a press opens the menu");
        (host, cx)
    }

    fn picked(host: &Entity<Host>, cx: &mut VisualTestContext) -> Vec<String> {
        host.read_with(cx, |host, _| host.picked.clone())
    }

    #[test]
    fn the_arrows_skip_what_cannot_be_picked_and_wrap() {
        let pickable = [true, false, false, true];

        assert_eq!(next(&pickable, None, 1), Some(0));
        assert_eq!(next(&pickable, Some(0), 1), Some(3));
        assert_eq!(next(&pickable, Some(3), 1), Some(0));
        assert_eq!(next(&pickable, None, -1), Some(3));
        assert_eq!(next(&[false, false], None, 1), None);
    }

    #[gpui::test]
    fn the_arrows_walk_past_a_disabled_line_and_enter_picks(cx: &mut TestAppContext) {
        let (host, cx) = opened(cx);

        press("down", cx);
        press("down", cx);
        press("enter", cx);

        assert_eq!(picked(&host, cx), ["logs"]);
        assert!(cx.debug_bounds(MENU).is_none());
    }

    #[gpui::test]
    fn escape_closes_without_picking(cx: &mut TestAppContext) {
        let (host, cx) = opened(cx);

        press("down", cx);
        press("escape", cx);

        assert!(picked(&host, cx).is_empty());
        assert!(cx.debug_bounds(MENU).is_none());
    }

    #[gpui::test]
    fn a_press_on_a_line_picks_it(cx: &mut TestAppContext) {
        let (host, cx) = opened(cx);
        let menu = cx.debug_bounds(MENU).unwrap_or_default();

        cx.simulate_click(
            menu.origin + point(px(30.), px(4. + 15.)),
            Modifiers::none(),
        );
        cx.run_until_parked();

        assert_eq!(picked(&host, cx), ["restart"]);
    }

    struct Pane {
        picked: Vec<String>,
        option_only: bool,
    }

    impl Render for Pane {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let host = cx.entity().downgrade();

            div().size_full().child(
                ContextMenu::new("row-menu", div().size(u(300.)).child("api"))
                    .when(self.option_only, |menu| {
                        menu.opens_when(|event, _| event.modifiers.alt)
                    })
                    .item(MenuItem::new("open", "Open"))
                    .item(MenuItem::new("copy", "Copy the address"))
                    .on_pick(move |value, _, cx| {
                        let value = value.to_string();

                        host.update(cx, |host, cx| {
                            host.picked.push(value);
                            cx.notify();
                        })
                        .ok();
                    }),
            )
        }
    }

    fn pointed(cx: &mut TestAppContext) -> (Entity<Pane>, &mut VisualTestContext) {
        let (pane, cx) = rooted(cx, |_, _| Pane {
            picked: Vec::new(),
            option_only: false,
        });

        cx.simulate_mouse_down(
            point(px(120.), px(80.)),
            MouseButton::Right,
            Modifiers::none(),
        );
        cx.run_until_parked();
        (pane, cx)
    }

    #[gpui::test]
    fn a_filtered_menu_opens_only_on_the_presses_it_accepts(cx: &mut TestAppContext) {
        let (_, cx) = rooted(cx, |_, _| Pane {
            picked: Vec::new(),
            option_only: true,
        });
        let at = point(px(120.), px(80.));

        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        cx.run_until_parked();

        assert!(cx.debug_bounds(MENU).is_none());

        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::alt());
        cx.run_until_parked();

        assert!(cx.debug_bounds(MENU).is_some());
    }

    #[gpui::test]
    fn a_secondary_press_opens_the_menu_where_it_landed(cx: &mut TestAppContext) {
        let (pane, cx) = pointed(cx);
        let menu = cx.debug_bounds(MENU).unwrap_or_default();

        assert!(menu.origin.x >= px(120.) && menu.origin.y >= px(80.));

        press("up", cx);
        press("enter", cx);

        assert_eq!(pane.read_with(cx, |pane, _| pane.picked.clone()), ["copy"]);
        assert!(cx.debug_bounds(MENU).is_none());
    }

    #[gpui::test]
    fn escape_closes_the_context_menu(cx: &mut TestAppContext) {
        let (_, cx) = pointed(cx);

        press("escape", cx);

        assert!(cx.debug_bounds(MENU).is_none());
    }

    const TALL: (f32, f32) = (720., 560.);

    struct Servers {
        under_trigger: bool,
    }

    impl Render for Servers {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let items = (0..60).map(|index| {
                MenuItem::new(
                    SharedString::from(format!("s{index}")),
                    format!("Server {index}"),
                )
            });

            if self.under_trigger {
                let mut menu =
                    Menu::new("servers", "Servers", MenuTrigger::Button(IconName::Server));

                for item in items {
                    menu = menu.item(item);
                }
                return div().p_4().child(menu).into_any_element();
            }

            let mut menu = ContextMenu::new("servers", div().size_full()).fill();

            for item in items {
                menu = menu.item(item);
            }
            div().size_full().child(menu).into_any_element()
        }
    }

    fn sixty_lines(under_trigger: bool, cx: &mut TestAppContext) -> &mut VisualTestContext {
        let (_, cx) = rooted(cx, move |_, _| Servers { under_trigger });

        crate::testing::at_width(TALL.0, cx);
        cx.simulate_resize(gpui::size(px(TALL.0), px(TALL.1)));
        cx.run_until_parked();

        if under_trigger {
            cx.simulate_click(point(px(40.), px(30.)), Modifiers::none());
        } else {
            cx.simulate_mouse_down(
                point(px(TALL.0 - 30.), px(TALL.1 - 30.)),
                MouseButton::Right,
                Modifiers::none(),
            );
        }
        cx.run_until_parked();
        cx
    }

    fn inside_the_window(cx: &mut VisualTestContext) -> Bounds<Pixels> {
        let menu = cx.debug_bounds(MENU).expect("the menu opens");

        assert!(
            menu.top() >= px(0.) && menu.bottom() <= px(TALL.1),
            "{menu:?} within 560 px"
        );
        assert!(
            menu.left() >= px(0.) && menu.right() <= px(TALL.0),
            "{menu:?} within the width"
        );
        menu
    }

    #[gpui::test]
    fn sixty_lines_under_a_trigger_scroll_inside_the_window(cx: &mut TestAppContext) {
        let cx = sixty_lines(true, cx);
        let menu = inside_the_window(cx);
        let first = cx
            .debug_bounds("menu-line-0")
            .expect("the first line shows");

        crate::testing::wheel(menu.center(), 5., cx);

        let moved = cx.debug_bounds("menu-line-0").unwrap_or_default();

        assert!(
            moved.top() < first.top() - px(1.),
            "five notches scroll the lines"
        );
    }

    #[gpui::test]
    fn sixty_lines_at_the_pointer_keep_the_highlighted_line_in_view(cx: &mut TestAppContext) {
        let cx = sixty_lines(false, cx);
        let menu = inside_the_window(cx);

        press("end", cx);

        let last = cx
            .debug_bounds("menu-line-59")
            .expect("the last line is laid out");

        assert!(
            last.top() >= menu.top() && last.bottom() <= menu.bottom() + px(0.5),
            "End brings the last line into view: {last:?} in {menu:?}"
        );

        press("home", cx);

        let first = cx
            .debug_bounds("menu-line-0")
            .expect("the first line is laid out");

        assert!(first.top() >= menu.top(), "Home brings the first line back");
    }
}
