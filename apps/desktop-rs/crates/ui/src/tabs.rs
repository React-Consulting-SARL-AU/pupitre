use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AnyElement, App, Axis, ClickEvent, CursorStyle, ElementId, FocusHandle, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, RenderOnce, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Window, div, linear_color_stop, linear_gradient,
    prelude::FluentBuilder, px, svg,
};

use crate::clipped::Clipped;
use crate::focus::{Look, child_id, ring};
use crate::icon::IconName;
use crate::theme::ActiveTheme;
use crate::tokens::{RADIUS_SM, SPACE_SECTION};
use crate::tooltip::PointerBubble;
use crate::typography::TypeExt;

const FADE: f32 = 24.;
const VERTICAL_WIDTH: f32 = 208.;
const PANE_GAP: f32 = 48.;
const PANE_WIDTH: f32 = 672.;
pub(crate) const PANE: &str = "tabbed-pane";
pub(crate) const TAB_STRIP: &str = "tab-strip";
const TAB_LINE: &str = "tab-line";
const FADE_LEFT: &str = "tab-fade-left";
const FADE_RIGHT: &str = "tab-fade-right";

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
        }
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

/// What a scrolling row remembers: where it scrolls, a focus probe per tab, and what it last brought into view.
struct Strip {
    scroll: ScrollHandle,
    probes: RefCell<Vec<FocusHandle>>,
    shown: Cell<Option<usize>>,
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
        .debug_selector(move || if at_left { FADE_LEFT } else { FADE_RIGHT }.into())
        .absolute()
        .top_0()
        .bottom(px(1.))
        .w(px(FADE))
        .when(at_left, |fade| fade.left_0())
        .when(!at_left, |fade| fade.right_0())
        .bg(linear_gradient(
            angle,
            linear_color_stop(color.opacity(0.), 0.),
            linear_color_stop(color, 1.),
        ))
}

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
                .w(px(VERTICAL_WIDTH))
                .gap(px(2.))
                .children(self.tabs)
                .into_any_element();
        }

        let strip = window
            .use_keyed_state(child_id(&self.id, "strip"), cx, |_, _| {
                Rc::new(Strip {
                    scroll: ScrollHandle::new(),
                    probes: RefCell::default(),
                    shown: Cell::new(None),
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

        let offset = strip.scroll.offset().x;
        let room = strip.scroll.max_offset().x;
        let backdrop = self.backdrop.unwrap_or(colors.base);
        let tabs: Vec<AnyElement> = self
            .tabs
            .into_iter()
            .enumerate()
            .map(|(index, tab)| {
                div()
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
            .w(px(0.))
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
                    .gap(px(2.))
                    .overflow_x_scroll()
                    .track_scroll(&strip.scroll)
                    .children(tabs),
            )
            .child(
                gpui_base::ScrollableMask::vertical_wheel(&strip.scroll)
                    .id(child_id(&self.id, "wheel")),
            )
            .when(offset < px(-0.5), |row| row.child(fade(backdrop, true)))
            .when(offset > -room + px(0.5), |row| {
                row.child(fade(backdrop, false))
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
                .size(px(13.))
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
                .px(px(6.))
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
                        .py_2()
                        .rounded(px(RADIUS_SM))
                        .when(self.selected || self.look == Look::Hover, |tab| {
                            tab.bg(colors.raised)
                        })
                        .when(live, |tab| {
                            tab.hover(|style| style.bg(colors.raised).text_color(colors.ink))
                        })
                } else {
                    tab.flex_none()
                        .py(px(10.))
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
            .gap(px(PANE_GAP))
            .w_full()
            .child(self.tabs)
            .child(
                div()
                    .debug_selector(|| PANE.into())
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(PANE_WIDTH))
                    .gap(px(SPACE_SECTION))
                    .children(self.pane),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Context, Entity, Render, TestAppContext, VisualTestContext};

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

            div().w(px(480.)).child(bar)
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
        assert_eq!(line.size.width, px(208. - 24.));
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
        let fade = cx.debug_bounds(FADE_LEFT);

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
                            .trailing(div().debug_selector(|| AGENTS.into()).size(px(8.))),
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
                .child(div().flex_none().w(px(240.)))
                .child(
                    div()
                        .debug_selector(|| SCREEN.into())
                        .flex()
                        .flex_col()
                        .flex_1()
                        .child(div().flex_none().pt(px(20.)).child(div().px_8().child(bar))),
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
                cx.debug_bounds(FADE_RIGHT).is_some(),
                "the hidden tabs are signalled at {width}"
            );
        }
    }
}
