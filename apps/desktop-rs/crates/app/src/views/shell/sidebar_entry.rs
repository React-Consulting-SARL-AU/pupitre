use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, Styled, Window, div, prelude::FluentBuilder, relative,
};
use ui::scale::u;
use ui::{ActiveTheme, TypeExt};

type Pick = Box<dyn Fn(&mut Window, &mut App) + 'static>;
type Rename = Rc<dyn Fn(&mut Window, &mut App)>;

/// Electron's `SidebarEntry`: a marker on the left when it is the page on screen, a bullet, a name, a suffix.
#[derive(IntoElement)]
pub struct SidebarEntry {
    id: ElementId,
    label: SharedString,
    active: bool,
    bullet: Option<AnyElement>,
    suffix: Vec<AnyElement>,
    on_pick: Option<Pick>,
    on_rename: Option<Rename>,
    editing: Option<AnyElement>,
}

impl SidebarEntry {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, active: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            active,
            bullet: None,
            suffix: Vec::new(),
            on_pick: None,
            on_rename: None,
            editing: None,
        }
    }

    pub fn bullet(mut self, bullet: impl IntoElement) -> Self {
        self.bullet = Some(bullet.into_any_element());
        self
    }

    pub fn suffix(mut self, suffix: impl IntoElement) -> Self {
        self.suffix.push(suffix.into_any_element());
        self
    }

    pub fn on_pick(mut self, pick: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Box::new(pick));
        self
    }

    /// Asked with a double click on the name, or F2.
    pub fn on_rename(mut self, rename: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_rename = Some(Rc::new(rename));
        self
    }

    /// The name being written, in the place of the name.
    pub fn editing(mut self, field: impl IntoElement) -> Self {
        self.editing = Some(field.into_any_element());
        self
    }
}

impl RenderOnce for SidebarEntry {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        let active = self.active;
        let pick = self.on_pick;
        let rename = self.on_rename;
        let keyed = rename.clone();
        let suffix = if self.editing.is_some() {
            Vec::new()
        } else {
            self.suffix
        };

        let bullet = self.bullet;
        let name = if let Some(field) = self.editing {
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(u(10.))
                .pl_3()
                .children(bullet)
                .child(div().flex_1().min_w_0().child(field))
                .into_any_element()
        } else {
            gpui_base::Button::new(self.id.clone())
                .accessibility_label(self.label.clone())
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_start()
                .gap(u(10.))
                .py_2()
                .pl_3()
                .pr_1()
                .text_control()
                .line_height(relative(1.5))
                .text_color(if active { colors.ink } else { colors.ink_2 })
                .when(active, |button| button.font_weight(FontWeight::MEDIUM))
                .focus_visible(|style| style.border_1().border_color(colors.ink))
                .when_some(keyed, |button, rename| {
                    button.on_key_down(move |event, window, cx| {
                        if event.keystroke.key == "f2" {
                            rename(window, cx);
                            cx.stop_propagation();
                        }
                    })
                })
                .on_click(move |event, window, cx| {
                    if event.click_count() >= 2
                        && let Some(rename) = rename.as_ref()
                    {
                        rename(window, cx);
                    } else if let Some(pick) = pick.as_ref() {
                        pick(window, cx);
                    }
                })
                .children(bullet)
                .child(div().flex_1().min_w_0().truncate().child(self.label))
                .into_any_element()
        };

        div()
            .id(self.id)
            .relative()
            .flex()
            .w_full()
            .items_center()
            .gap_2()
            .pr(u(6.))
            .rounded(u(ui::tokens::RADIUS_SM))
            .when(active, |entry| entry.bg(colors.raised))
            .when(!active, |entry| {
                entry.hover(|style| style.bg(colors.sunken))
            })
            .child(
                div()
                    .absolute()
                    .top_2()
                    .bottom_2()
                    .left_0()
                    .w(u(2.))
                    .rounded_full()
                    .when(active, |marker| marker.bg(colors.ink)),
            )
            .child(name)
            .children(suffix)
    }
}
