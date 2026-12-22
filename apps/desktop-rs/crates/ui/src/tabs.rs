use std::cell::{Cell, RefCell};
use std::rc::Rc;

use std::time::Duration;

use gpui::{
    AnyElement, App, Axis, ClickEvent, CursorStyle, DispatchPhase, ElementId, EntityId,
    FocusHandle, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, Point, RenderOnce, ScrollDelta, ScrollEvent, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Task, Window, canvas, div, linear_color_stop,
    linear_gradient, point, prelude::FluentBuilder, px, relative, svg,
};

use crate::button::ButtonVariant;
use crate::clipped::Clipped;
use crate::focus::{Look, child_id, ring};
use crate::glide::{Glide, ease_out, glide_of};
use crate::icon::IconName;
use crate::icon_button::IconButton;
use crate::scale::{on, u};
use crate::theme::ActiveTheme;
use crate::tokens::{RADIUS_SM, SPACE_SECTION};
use crate::tooltip::PointerBubble;
use crate::typography::TypeExt;

const FADE: f32 = 40.;
/// Electron's `w-52` column; it gives way to a quarter of its row, down to a floor, so a narrow page keeps its content.
const VERTICAL_WIDTH: f32 = 208.;
const VERTICAL_MIN: f32 = 144.;
const VERTICAL_SHARE: f32 = 0.26;
const PANE_GAP: f32 = 48.;
const PANE_WIDTH: f32 = 672.;
pub(crate) const PANE: &str = "tabbed-pane";
const TAB_LINE: &str = "tab-line";

/// A row's scroller and its edge fades, for screens that test their layout by debug bounds.
pub const TAB_STRIP: &str = "tab-strip";
pub const TAB_FADE_LEFT: &str = "tab-fade-left";
pub const TAB_FADE_RIGHT: &str = "tab-fade-right";

/// A row of pages over a line, or a column of them beside a page; the arrows move between them,
/// Enter or Space opens one. A row that does not fit scrolls sideways, fading at the edge that hides tabs.
#[derive(IntoElement)]
pub struct TabBar {
    id: ElementId,
    label: SharedString,
    tabs: Vec<AnyElement>,
    vertical: bool,
    selected: Option<usize>,
    backdrop: Option<Hsla>,
    previous_label: SharedString,
    next_label: SharedString,
}

impl TabBar {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            tabs: Vec::new(),
            vertical: false,
            selected: None,
            backdrop: None,
            previous_label: "Previous tabs".into(),
            next_label: "Next tabs".into(),
        }
    }

    /// The bubbles of the arrows a row that does not fit shows at its ends, in the screen's language.
    pub fn arrow_labels(
        mut self,
        previous: impl Into<SharedString>,
        next: impl Into<SharedString>,
    ) -> Self {
        self.previous_label = previous.into();
        self.next_label = next.into();
        self
    }

    /// A column of pages at the left of their content, as settings are; its tabs are `Tab::vertical`.
    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }

    /// Which tab is selected, so a row that scrolls brings it into view when it changes.
    pub fn selected(mut self, index: usize) -> Self {
        self.selected = Some(index);
        self
    }

    /// The ground the row sits on, which its edge fades melt into; the page's base by default.
    pub fn backdrop(mut self, color: Hsla) -> Self {
        self.backdrop = Some(color);
        self
    }
}

impl ParentElement for TabBar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.tabs.extend(elements);
    }
}

/// What a scrolling row remembers: where it scrolls, a focus probe per tab, what it last brought into view,
/// and the glide an arrow started, held on while the arrow stays pressed.
struct Strip {
    scroll: ScrollHandle,
    probes: RefCell<Vec<FocusHandle>>,
    shown: Cell<Option<usize>>,
    held: Cell<bool>,
    glide: RefCell<Option<Task<()>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Back,
    On,
}

/// Where a press of an arrow takes the row: the first tab hidden on that side lands fully in view, clear of the arrow.
fn paged(scroll: &ScrollHandle, way: Way, fade: Pixels) -> Pixels {
    let offset = scroll.offset().x;
    let viewport = scroll.bounds();
    let edge_left = viewport.left() + fade;
    let edge_right = viewport.right() - fade;
    let tabs = (0..).map_while(|index| scroll.bounds_for_item(index));
    let target = match way {
        Way::On => tabs
            .into_iter()
            .find(|tab| tab.right() + offset > edge_right + px(0.5))
            .map(|tab| edge_left - tab.left()),
        Way::Back => tabs
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .find(|tab| tab.left() + offset < edge_left - px(0.5))
            .map(|tab| edge_right - tab.right()),
    };

    target
        .unwrap_or(offset)
        .clamp(-scroll.max_offset().x, px(0.))
}

impl Strip {
    /// Glides a page that way, then keeps paging while the arrow stays pressed.
    fn page(self: &Rc<Self>, way: Way, view: EntityId, window: &mut Window, cx: &mut App) {
        let fade = on(FADE, window);

        if cx.reduce_motion() {
            let target = paged(&self.scroll, way, fade);

            self.scroll
                .set_offset(point(target, self.scroll.offset().y));
            cx.notify(view);
            return;
        }

        let strip = self.clone();
        let task = window.spawn(cx, async move |cx| {
            let mut wait = HOLD_DELAY;

            loop {
                let from = strip.scroll.offset().x;
                let to = paged(&strip.scroll, way, fade);

                for step in 1..=GLIDE_STEPS {
                    cx.background_executor().timer(GLIDE_STEP).await;

                    let x = from + (to - from) * ease_out(step as f32 / GLIDE_STEPS as f32);

                    strip.scroll.set_offset(point(x, strip.scroll.offset().y));
                    if cx.update(|_, cx| cx.notify(view)).is_err() {
                        return;
                    }
                }

                cx.background_executor().timer(wait).await;
                if !strip.held.get() || (to - from).abs() < px(0.5) {
                    return;
                }
                wait = HOLD_REPEAT;
            }
        });

        self.glide.replace(Some(task));
    }
}

const GLIDE_STEPS: u32 = 12;
const GLIDE_STEP: Duration = Duration::from_millis(15);
const HOLD_DELAY: Duration = Duration::from_millis(350);
const HOLD_REPEAT: Duration = Duration::from_millis(200);

/// A vertical swipe over the row moves it sideways while it can, then leaves the rest to the page.
fn slide(scroll: &ScrollHandle, delta: Point<Pixels>) -> bool {
    if delta.y.abs() <= delta.x.abs() {
        return false;
    }

    let offset = scroll.offset();
    let x = (offset.x + delta.y).clamp(-scroll.max_offset().x, px(0.));

    if (x - offset.x).abs() < px(0.01) {
        return false;
    }
    scroll.set_offset(point(x, offset.y));
    true
}

impl Strip {
    fn probe(&self, index: usize, cx: &mut App) -> FocusHandle {
        let mut probes = self.probes.borrow_mut();

        while probes.len() <= index {
            probes.push(cx.focus_handle());
        }
        probes[index].clone()
    }

    /// The tab to keep in view: the one the keyboard is on, else the selected one.
    fn wanted(&self, selected: Option<usize>, window: &Window, cx: &App) -> Option<usize> {
        self.probes
            .borrow()
            .iter()
            .position(|probe| probe.contains_focused(window, cx))
            .or(selected)
    }
}

fn fade(color: Hsla, at_left: bool) -> gpui::Div {
    let angle = if at_left { 270. } else { 90. };

    div()
        .debug_selector(move || {
            if at_left {
                TAB_FADE_LEFT
            } else {
                TAB_FADE_RIGHT
            }
            .into()
        })
        .absolute()
        .top_0()
        .bottom(px(1.))
        .w(u(FADE))
        .when(at_left, |fade| fade.left_0().justify_start())
        .when(!at_left, |fade| fade.right_0().justify_end())
        .flex()
        .items_center()
        // Solid on the outer half, under the arrow, so the arrow reads on plain ground.
        .bg(linear_gradient(
            angle,
            linear_color_stop(color.opacity(0.), 0.),
            linear_color_stop(color, 0.5),
        ))
}

/// The arrow at one end of a row that hides tabs there: a press glides a page, a held press keeps paging.
fn arrow(
    id: &ElementId,
    way: Way,
    label: SharedString,
    strip: &Rc<Strip>,
    view: EntityId,
) -> gpui::Stateful<gpui::Div> {
    let (part, button, icon, selector) = match way {
        Way::Back => ("back", "back-button", IconName::ChevronLeft, TAB_ARROW_BACK),
        Way::On => ("on", "on-button", IconName::ChevronRight, TAB_ARROW_ON),
    };
    let (press, release, release_out, keyboard) =
        (strip.clone(), strip.clone(), strip.clone(), strip.clone());

    div()
        .id(child_id(id, part))
        .debug_selector(move || selector.into())
        .flex_none()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            press.held.set(true);
            press.page(way, view, window, cx);
            cx.stop_propagation();
        })
        .on_mouse_up(MouseButton::Left, move |_, _, _| release.held.set(false))
        .on_mouse_up_out(MouseButton::Left, move |_, _, _| {
            release_out.held.set(false)
        })
        .child(
            IconButton::new(child_id(id, button), icon, label)
                .variant(ButtonVariant::Default)
                .on_click(move |event, window, cx| {
                    if event.is_keyboard() {
                        keyboard.page(way, view, window, cx);
                    }
                }),
        )
}

/// Hears every scroll over the row before the tabs or the page do: a wheel's notches glide it sideways, a swipe
/// moves it directly.
fn wheel_catcher(
    strip: Rc<Strip>,
    wheel: Rc<Glide>,
    gliding: bool,
    view: EntityId,
) -> impl IntoElement {
    canvas(
        move |_, window, _| {
            if gliding {
                window.request_animation_frame();
            }
        },
        move |bounds, _, window, _| {
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || !bounds.contains(&event.position) {
                    return;
                }

                wheel.wheel(event, Axis::Horizontal, &strip.scroll, window, cx);

                if let ScrollDelta::Pixels(delta) = event.delta
                    && slide(&strip.scroll, delta)
                {
                    cx.notify(view);
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

pub const TAB_ARROW_BACK: &str = "tab-arrow-back";
pub const TAB_ARROW_ON: &str = "tab-arrow-on";

impl RenderOnce for TabBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;

        if self.vertical {
            return gpui_base::Tabs::new(self.id)
                .axis(Axis::Vertical)
                .aria_label(self.label)
                .flex()
                .flex_col()
                .flex_none()
                .w(relative(VERTICAL_SHARE))
                .min_w(u(VERTICAL_MIN))
                .max_w(u(VERTICAL_WIDTH))
                .gap(u(2.))
                .children(self.tabs)
                .into_any_element();
        }

        let strip = window
            .use_keyed_state(child_id(&self.id, "strip"), cx, |_, _| {
                Rc::new(Strip {
                    scroll: ScrollHandle::new(),
                    probes: RefCell::default(),
                    shown: Cell::new(None),
                    held: Cell::new(false),
                    glide: RefCell::default(),
                })
            })
            .read(cx)
            .clone();
        let wanted = strip.wanted(self.selected, window, cx);

        if let Some(index) = wanted
            && strip.shown.replace(wanted) != wanted
        {
            strip.scroll.scroll_to_item(index);
        }

        let wheel = glide_of(&self.id, window, cx);
        let gliding = wheel.advance(&strip.scroll, cx);
        let offset = strip.scroll.offset().x;
        let room = strip.scroll.max_offset().x;
        let view = window.current_view();
        let backdrop = self.backdrop.unwrap_or(colors.base);
        let tabs: Vec<AnyElement> = self
            .tabs
            .into_iter()
            .enumerate()
            .map(|(index, tab)| {
                div()
                    .debug_selector(move || format!("{TAB_STRIP}-tab-{index}"))
                    .flex_none()
                    .track_focus(&strip.probe(index, cx))
                    .child(tab)
                    .into_any_element()
            })
            .collect();

        // The line is drawn under the tabs rather than as a border: a scroller clips what hangs past its edge,
        // so the selected tab's underline could not overlap a border below it.
        // Zero width stretched to the parent: the row asks nothing of an ancestor sized by its content,
        // so a pane that does not clamp its children still leaves the strip to scroll.
        div()
            .relative()
            .w(u(0.))
            .min_w_full()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(1.))
                    .bg(colors.line),
            )
            .child(
                gpui_base::Tabs::new(self.id.clone())
                    .aria_label(self.label)
                    .debug_selector(|| TAB_STRIP.into())
                    .flex()
                    .gap(u(2.))
                    .overflow_x_scroll()
                    .track_scroll(&strip.scroll)
                    .children(tabs),
            )
            .child(wheel_catcher(strip.clone(), wheel, gliding, view))
            .when(offset < px(-0.5), |row| {
                row.child(fade(backdrop, true).child(arrow(
                    &self.id,
                    Way::Back,
                    self.previous_label,
                    &strip,
                    view,
                )))
            })
            .when(offset > -room + px(0.5), |row| {
                row.child(fade(backdrop, false).child(arrow(
                    &self.id,
                    Way::On,
                    self.next_label,
                    &strip,
                    view,
                )))
            })
            .into_any_element()
    }
}

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Tab {
    id: ElementId,
    label: SharedString,
    icon: Option<IconName>,
    count: usize,
    selected: bool,
    vertical: bool,
    look: Look,
    on_click: Option<OnClick>,
    hint: Option<SharedString>,
    trailing: Option<AnyElement>,
}

impl Tab {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            count: 0,
            selected: false,
            vertical: false,
            look: Look::Live,
            on_click: None,
            hint: None,
            trailing: None,
        }
    }

    /// The bubble the tab carries under the pointer, as its keyboard shortcut.
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// After the label and the count, such as the state of the agents behind the tab.
    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn count(mut self, count: usize) -> Self {
        self.count = count;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// The shape of a tab in a `TabBar::vertical` column: a filled line instead of an underline.
    pub fn vertical(mut self) -> Self {
        self.vertical = true;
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

impl RenderOnce for Tab {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let bubble = self
            .hint
            .clone()
            .map(|hint| PointerBubble::new(&self.id, hint, window, cx));
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let group: SharedString = format!("tab-{}", self.id).into();
        let lit = self.selected || self.look == Look::Hover;
        let ink = if lit { colors.ink } else { colors.ink_3 };
        let live = self.look == Look::Live && !self.selected;
        let label_id = child_id(&self.id, "label");

        let icon = self.icon.map(|icon| {
            svg()
                .path(icon.path())
                .size(u(13.))
                .flex_none()
                .text_color(ink)
                .when(live, |icon| {
                    icon.group_hover(group.clone(), |s| s.text_color(colors.ink))
                })
        });

        let count = (self.count > 0).then(|| {
            div()
                .flex_none()
                .rounded_full()
                .bg(colors.sunken)
                .px(u(6.))
                .font_data()
                .text_caption()
                .text_color(colors.ink_3)
                .child(self.count.to_string())
        });

        gpui_base::Tab::new(self.id)
            .selected(self.selected)
            .accessibility_label(self.label.clone())
            .group(group.clone())
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .text_control()
            .whitespace_nowrap()
            .text_color(ink)
            .cursor(CursorStyle::PointingHand)
            .map(|tab| {
                if self.vertical {
                    tab.w_full()
                        .py(u(5.))
                        .rounded(u(RADIUS_SM))
                        .when(self.selected || self.look == Look::Hover, |tab| {
                            tab.bg(colors.raised)
                        })
                        .when(live, |tab| {
                            tab.hover(|style| style.bg(colors.raised).text_color(colors.ink))
                        })
                } else {
                    tab.flex_none()
                        .py(u(10.))
                        .border_b_2()
                        .border_color(if self.selected {
                            colors.ink
                        } else {
                            gpui::transparent_black()
                        })
                        .when(live, |tab| tab.hover(|style| style.text_color(colors.ink)))
                }
            })
            .when(self.selected, |tab| tab.font_weight(FontWeight::MEDIUM))
            .when(self.look == Look::Focused, |tab| tab.shadow(ring(&theme)))
            .focus_visible(|style| style.shadow(ring(&theme)))
            .when_some(self.on_click, |tab, handler| {
                tab.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .map(|tab| {
                if self.vertical {
                    // The base tab centres what it holds, after the caller's styles: a full-width line keeps the words at the left.
                    tab.child(
                        div()
                            .debug_selector(|| TAB_LINE.into())
                            // The base tab is one em high, which cuts the tails of a clipped word.
                            .line_height(relative(1.5))
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .children(icon)
                            .child(Clipped::new(label_id, self.label))
                            .children(count)
                            .children(self.trailing),
                    )
                } else {
                    tab.children(icon)
                        .child(self.label)
                        .children(count)
                        .children(self.trailing)
                }
            })
            .map(|tab| match bubble {
                Some(bubble) => bubble.on(tab),
                None => tab,
            })
    }
}

/// The settings pattern: a `TabBar::vertical` column of pages, and beside it the selected page,
/// no wider than a reading line. Settings, a project's configuration and backups are laid out so.
#[derive(IntoElement)]
pub struct TabbedPane {
    tabs: TabBar,
    pane: Vec<AnyElement>,
}

impl TabbedPane {
    /// `tabs` is drawn as a column whatever it was built as.
    pub fn new(tabs: TabBar) -> Self {
        Self {
            tabs: tabs.vertical(),
            pane: Vec::new(),
        }
    }
}

impl ParentElement for TabbedPane {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.pane.extend(elements);
    }
}

impl RenderOnce for TabbedPane {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .flex()
            .items_start()
            .gap(u(PANE_GAP))
            .w_full()
            .child(self.tabs)
            .child(
                div()
                    .debug_selector(|| PANE.into())
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .max_w(u(PANE_WIDTH))
                    .gap(u(SPACE_SECTION))
                    .children(self.pane),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Context, Entity, Pixels, Render, TestAppContext, VisualTestContext};

    use super::*;
    use crate::testing::{press, rooted};

    const PAGES: [&str; 9] = [
        "Servers",
        "Account",
        "Connections",
        "Appearance",
        "Terminal",
        "SSH",
        "AI agents",
        "Notifications",
        "Start-up",
    ];

    struct Host {
        selected: usize,
        vertical: bool,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut bar = TabBar::new("pages", "Pages").selected(self.selected);

            for (index, page) in PAGES.iter().enumerate() {
                let host = cx.entity().downgrade();
                let tab = Tab::new(ElementId::NamedInteger("page".into(), index as u64), *page)
                    .selected(self.selected == index)
                    .on_click(move |_, _, cx| {
                        host.update(cx, |host, cx| {
                            host.selected = index;
                            cx.notify();
                        })
                        .ok();
                    });

                bar = bar.child(if self.vertical { tab.vertical() } else { tab });
            }

            let bar = if self.vertical { bar.vertical() } else { bar };

            div().w(u(480.)).child(bar)
        }
    }

    fn host(vertical: bool, cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        rooted(cx, move |_, _| Host {
            selected: 2,
            vertical,
        })
    }

    fn selected(host: &Entity<Host>, cx: &mut VisualTestContext) -> usize {
        host.read_with(cx, |host, _| host.selected)
    }

    #[gpui::test]
    fn a_column_of_tabs_walks_with_up_and_down(cx: &mut TestAppContext) {
        let (host, cx) = host(true, cx);

        press("tab", cx);
        press("down", cx);
        press("down", cx);
        press("up", cx);
        press("enter", cx);

        assert_eq!(selected(&host, cx), 3);
    }

    #[gpui::test]
    fn a_column_of_tabs_keeps_its_words_at_the_left(cx: &mut TestAppContext) {
        let (_, cx) = host(true, cx);
        let line = cx
            .debug_bounds(TAB_LINE)
            .expect("a vertical tab lays its words on a line");

        assert_eq!(line.origin.x, px(12.));
        assert_eq!(
            line.size.width,
            px(VERTICAL_MIN - 24.),
            "a 480 px row gives the column its floor"
        );
        assert!(
            line.size.height >= px(19.),
            "the tails of a clipped word stay whole"
        );
    }

    #[gpui::test]
    fn a_row_of_tabs_walks_with_left_and_right(cx: &mut TestAppContext) {
        let (host, cx) = host(false, cx);

        press("tab", cx);
        press("right", cx);
        press("enter", cx);

        assert_eq!(selected(&host, cx), 3);
    }

    #[gpui::test]
    fn a_row_too_long_scrolls_the_selected_tab_into_view(cx: &mut TestAppContext) {
        let (host, cx) = host(false, cx);

        host.update(cx, |host, cx| {
            host.selected = 8;
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();

        let strip = cx.debug_bounds(TAB_STRIP).unwrap_or_default();
        let fade = cx.debug_bounds(TAB_FADE_LEFT);

        assert!(strip.size.width <= px(480.5));
        assert!(
            fade.is_some(),
            "the hidden first tabs are signalled by a fade"
        );
    }

    const AGENTS: &str = "tab-agents";

    struct Hinted;

    impl Render for Hinted {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(
                    TabBar::new("project", "Project").selected(0).child(
                        Tab::new("terminals", "Terminals")
                            .selected(true)
                            .hint("⌘⌥1")
                            .trailing(div().debug_selector(|| AGENTS.into()).size(u(8.))),
                    ),
                )
                .child(crate::tooltip::tooltip_layer(window, cx))
        }
    }

    #[gpui::test]
    fn a_tab_names_its_shortcut_under_the_pointer_and_carries_a_trailing_mark(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = rooted(cx, |_, _| Hinted);
        let strip = cx.debug_bounds(TAB_STRIP).unwrap_or_default();
        let mark = cx.debug_bounds(AGENTS).expect("the trailing mark is drawn");

        assert!(strip.contains(&mark.center()));

        cx.simulate_mouse_move(
            strip.origin + gpui::point(px(30.), px(18.)),
            None,
            gpui::Modifiers::none(),
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();

        assert!(cx.debug_bounds(crate::tooltip::BUBBLE).is_some());
    }

    const SCREEN: &str = "project-screen";

    /// The project page as the shell lays it out: a sidebar beside a pane that does not clamp its content,
    /// the tabs in the screen's band under a gutter.
    struct ProjectPage;

    impl Render for ProjectPage {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut bar = TabBar::new("project-tabs", "Project").selected(0);

            for (index, (label, icon, count)) in [
                ("Overview", IconName::LayoutGrid, 0),
                ("Configuration", IconName::Settings2, 0),
                ("Logs", IconName::ScrollText, 0),
                ("Diff", IconName::FileDiff, 12),
                ("Files", IconName::Files, 0),
                ("Terminals", IconName::SquareTerminal, 3),
                ("Agents", IconName::Bot, 2),
            ]
            .into_iter()
            .enumerate()
            {
                bar = bar.child(
                    Tab::new(ElementId::NamedInteger("tab".into(), index as u64), label)
                        .icon(icon)
                        .count(count)
                        .selected(index == 0),
                );
            }

            div()
                .flex()
                .size_full()
                .child(div().flex_none().w(u(240.)))
                .child(
                    // A page that scrolls down under the band, the hardest place for a sideways row to hear a wheel.
                    div()
                        .id("page")
                        .debug_selector(|| SCREEN.into())
                        .flex()
                        .flex_col()
                        .flex_1()
                        .overflow_y_scroll()
                        .child(div().flex_none().pt(u(20.)).child(div().px_8().child(bar)))
                        .child(div().flex_none().h(u(2000.))),
                )
        }
    }

    #[gpui::test]
    fn the_project_tabs_scroll_in_a_pane_that_does_not_clamp_them(cx: &mut TestAppContext) {
        let (_, cx) = rooted(cx, |_, _| ProjectPage);

        for width in [560., 720., 940.] {
            crate::testing::at_width(width, cx);

            let strip = cx.debug_bounds(TAB_STRIP).unwrap_or_default();
            let screen = cx.debug_bounds(SCREEN).unwrap_or_default();

            assert!(
                strip.right() <= px(width) - px(31.5),
                "the strip {strip:?} ends inside the gutter at {width}, screen {screen:?}"
            );
            assert!(
                cx.debug_bounds(TAB_FADE_RIGHT).is_some(),
                "the hidden tabs are signalled at {width}"
            );
        }
    }

    #[gpui::test]
    fn a_mouse_wheel_notch_scrolls_the_project_tabs_sideways(cx: &mut TestAppContext) {
        let (_, cx) = rooted(cx, |_, _| ProjectPage);

        crate::testing::at_width(940., cx);

        let strip = cx.debug_bounds(TAB_STRIP).unwrap_or_default();

        assert!(
            cx.debug_bounds(TAB_FADE_LEFT).is_none(),
            "nothing hidden at the start"
        );

        crate::testing::wheel(strip.center(), 3., cx);

        assert!(
            cx.debug_bounds(TAB_FADE_LEFT).is_some(),
            "three notches down move the row left, hiding its first tabs"
        );

        crate::testing::wheel(strip.center(), 100., cx);

        assert!(
            cx.debug_bounds(TAB_FADE_RIGHT).is_none(),
            "enough notches reach the last tab"
        );
    }

    #[derive(Clone, Copy, Debug)]
    enum Spot {
        Tab,
        Fade,
        Line,
    }

    fn spot(strip: gpui::Bounds<Pixels>, spot: Spot) -> gpui::Point<Pixels> {
        match spot {
            Spot::Tab => gpui::point(strip.left() + px(40.), strip.center().y),
            Spot::Fade => gpui::point(strip.right() - px(8.), strip.top() + px(4.)),
            Spot::Line => gpui::point(strip.center().x, strip.bottom() - px(1.)),
        }
    }

    #[gpui::test]
    fn vertical_wheels_and_smooth_mice_scroll_the_row_from_anywhere_over_it(
        cx: &mut TestAppContext,
    ) {
        for place in [Spot::Tab, Spot::Fade, Spot::Line] {
            for precise in [false, true] {
                let mut test = cx.clone();
                let (_, cx) = rooted(&mut test, |_, _| ProjectPage);

                crate::testing::at_width(940., cx);

                let strip = cx.debug_bounds(TAB_STRIP).unwrap_or_default();
                let at = spot(strip, place);

                if precise {
                    crate::testing::wheel_pixels(at, 24., cx);
                } else {
                    crate::testing::wheel(at, 1., cx);
                }

                assert!(
                    cx.debug_bounds(TAB_FADE_LEFT).is_some(),
                    "a vertical {} scroll {place:?} moves the row",
                    if precise { "pixel" } else { "notch" }
                );
            }
        }
    }

    const TABS: [&str; 7] = [
        "tab-strip-tab-0",
        "tab-strip-tab-1",
        "tab-strip-tab-2",
        "tab-strip-tab-3",
        "tab-strip-tab-4",
        "tab-strip-tab-5",
        "tab-strip-tab-6",
    ];

    fn glide(cx: &mut VisualTestContext) {
        for _ in 0..6 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(100));
            cx.run_until_parked();
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
    }

    #[gpui::test]
    fn the_arrows_take_no_room_when_every_tab_shows(cx: &mut TestAppContext) {
        let (_, cx) = rooted(cx, |_, _| ProjectPage);

        crate::testing::at_width(1600., cx);

        assert!(cx.debug_bounds(TAB_ARROW_BACK).is_none());
        assert!(cx.debug_bounds(TAB_ARROW_ON).is_none());
    }

    #[gpui::test]
    fn a_press_on_the_arrow_brings_the_cut_tab_fully_into_view(cx: &mut TestAppContext) {
        let (_, cx) = rooted(cx, |_, _| ProjectPage);

        crate::testing::at_width(940., cx);

        let strip = cx.debug_bounds(TAB_STRIP).unwrap_or_default();
        let clear = (strip.left() + px(FADE), strip.right() - px(FADE));

        assert!(
            cx.debug_bounds(TAB_ARROW_BACK).is_none(),
            "nothing hidden at the start"
        );

        let cut = TABS[1..]
            .iter()
            .position(|tab| {
                cx.debug_bounds(tab)
                    .is_some_and(|bounds| bounds.right() > clear.1 + px(0.5))
            })
            .map(|at| TABS[at + 1])
            .expect("a tab is cut at the right");
        let arrow = cx.debug_bounds(TAB_ARROW_ON).expect("the arrow shows");

        cx.simulate_click(arrow.center(), gpui::Modifiers::none());
        glide(cx);

        let shown = cx.debug_bounds(cut).unwrap_or_default();

        assert!(
            shown.left() >= clear.0 - px(0.5) && shown.right() <= clear.1 + px(0.5),
            "{cut} {shown:?} sits clear of both arrows {clear:?}"
        );
        assert!(
            cx.debug_bounds(TAB_ARROW_BACK).is_some(),
            "the way back now shows"
        );
    }

    #[gpui::test]
    fn a_held_arrow_keeps_paging_to_the_end(cx: &mut TestAppContext) {
        let (_, cx) = rooted(cx, |_, _| ProjectPage);

        crate::testing::at_width(560., cx);

        let arrow = cx.debug_bounds(TAB_ARROW_ON).expect("the arrow shows");

        cx.simulate_mouse_down(
            arrow.center(),
            gpui::MouseButton::Left,
            gpui::Modifiers::none(),
        );
        for _ in 0..6 {
            glide(cx);
        }
        cx.simulate_mouse_up(
            arrow.center(),
            gpui::MouseButton::Left,
            gpui::Modifiers::none(),
        );
        cx.run_until_parked();

        assert!(
            cx.debug_bounds(TAB_ARROW_ON).is_none(),
            "held, it reaches the last tab"
        );
    }
}
