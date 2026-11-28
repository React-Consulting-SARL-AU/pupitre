use std::rc::Rc;

use gpui::{
    App, ClickEvent, CursorStyle, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, Styled, Window, div, prelude::FluentBuilder, relative,
};

use crate::focus::{Look, ring};
use crate::scale::u;
use crate::theme::{ActiveTheme, Theme};
use crate::tokens::RADIUS_SM;
use crate::typography::TypeExt;

type Change = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// A controlled on/off control: the screen renders back the value it is handed.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    label: SharedString,
    checked: bool,
    disabled: bool,
    look: Look,
    on_change: Option<Change>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked,
            disabled: false,
            look: Look::Live,
            on_change: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

/// Draws the track and thumb on `element`: the switch itself, so its focus ring sits on the track,
/// or a plain box inside a line whose ring goes round the whole line.
fn track<E: Styled + ParentElement + IntoElement>(
    element: E,
    checked: bool,
    hover: bool,
    theme: &Theme,
) -> E {
    let colors = theme.colors;
    let (fill, edge, thumb) = if checked {
        (colors.inverse, colors.inverse, colors.inverse_ink)
    } else {
        (colors.sunken, colors.line_strong, colors.ink_3)
    };

    element
        .flex()
        .flex_none()
        .items_center()
        .w(u(36.))
        .h(u(20.))
        .p(u(2.))
        .rounded_full()
        .border_1()
        .border_color(if hover && !checked {
            colors.ink_3
        } else {
            edge
        })
        .bg(fill)
        .child(
            div()
                .size(u(14.))
                .rounded_full()
                .bg(thumb)
                .when(checked, |thumb| thumb.ml(u(16.))),
        )
}

impl RenderOnce for Switch {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let live = !self.disabled && self.look == Look::Live;

        let switch = gpui_base::Switch::new(self.id)
            .checked(self.checked)
            .disabled(self.disabled)
            .accessibility_label(self.label);

        track(switch, self.checked, self.look == Look::Hover, &theme)
            .when(self.disabled, |switch| switch.opacity(0.4))
            .when(!self.disabled, |switch| {
                switch.cursor(CursorStyle::PointingHand)
            })
            .when(self.look == Look::Focused, |switch| {
                switch.shadow(ring(&theme))
            })
            .when(live, |switch| {
                switch.focus_visible(|style| style.shadow(ring(&theme)))
            })
            .when_some(
                self.on_change.filter(|_| !self.disabled),
                |switch, handler| {
                    switch.on_change(move |next, _: &ClickEvent, window, cx| {
                        handler(next, window, cx)
                    })
                },
            )
    }
}

/// A setting on its own line: its name and the sentence under it on the left, the switch on the right;
/// the whole line flips it.
#[derive(IntoElement)]
pub struct SwitchLine {
    id: ElementId,
    label: SharedString,
    detail: Option<SharedString>,
    checked: bool,
    disabled: bool,
    look: Look,
    on_change: Option<Change>,
}

impl SwitchLine {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: None,
            checked,
            disabled: false,
            look: Look::Live,
            on_change: None,
        }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for SwitchLine {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let live = !self.disabled && self.look == Look::Live;

        gpui_base::Switch::new(self.id)
            .checked(self.checked)
            .disabled(self.disabled)
            .accessibility_label(self.label.clone())
            .flex()
            .items_start()
            .justify_between()
            .gap_6()
            .w_full()
            .mx(u(-4.))
            .px_1()
            .rounded(u(RADIUS_SM))
            .font_ui()
            .text_control()
            .line_height(relative(1.5))
            .when(self.disabled, |line| line.opacity(0.6))
            .when(!self.disabled, |line| {
                line.cursor(CursorStyle::PointingHand)
            })
            .when(self.look == Look::Focused, |line| line.shadow(ring(&theme)))
            .when(live, |line| {
                line.focus_visible(|style| style.shadow(ring(&theme)))
            })
            .when_some(
                self.on_change.filter(|_| !self.disabled),
                |line, handler| {
                    line.on_change(move |next, _: &ClickEvent, window, cx| {
                        handler(next, window, cx)
                    })
                },
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(u(2.))
                    .child(div().text_color(colors.ink).child(self.label))
                    .when_some(self.detail, |words, detail| {
                        words.child(
                            div()
                                .text_small()
                                .line_height(relative(1.625))
                                .text_color(colors.ink_3)
                                .child(detail),
                        )
                    }),
            )
            .child(div().flex().items_center().min_h(u(21.)).child(track(
                div(),
                self.checked,
                self.look == Look::Hover,
                &theme,
            )))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Context, Entity, Modifiers, Render, TestAppContext, VisualTestContext, point, px};

    use super::*;
    use crate::check_box::{CheckBox, CheckLine};
    use crate::testing::{press, rooted};

    struct Host {
        switch: bool,
        check: bool,
        disabled: bool,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let switched = cx.entity().downgrade();
            let checked = cx.entity().downgrade();

            div()
                .size_full()
                .child(
                    Switch::new("switch", "Start on boot", self.switch)
                        .disabled(self.disabled)
                        .on_change(move |next, _, cx| {
                            switched
                                .update(cx, |host, cx| {
                                    host.switch = next;
                                    cx.notify();
                                })
                                .ok();
                        }),
                )
                .child(
                    CheckBox::new("check", "Keep logs", self.check)
                        .disabled(self.disabled)
                        .on_change(move |next, _, cx| {
                            checked
                                .update(cx, |host, cx| {
                                    host.check = next;
                                    cx.notify();
                                })
                                .ok();
                        }),
                )
        }
    }

    fn host(disabled: bool, cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        rooted(cx, move |_, _| Host {
            switch: false,
            check: false,
            disabled,
        })
    }

    fn click(x: f32, y: f32, cx: &mut VisualTestContext) {
        cx.simulate_click(point(px(x), px(y)), Modifiers::none());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_press_flips_the_switch_and_space_flips_it_back(cx: &mut TestAppContext) {
        let (host, cx) = host(false, cx);

        click(10., 10., cx);
        assert!(host.read_with(cx, |host, _| host.switch));

        press("space", cx);
        assert!(!host.read_with(cx, |host, _| host.switch));
    }

    #[gpui::test]
    fn tab_reaches_the_box_and_enter_ticks_it(cx: &mut TestAppContext) {
        let (host, cx) = host(false, cx);

        press("tab", cx);
        press("tab", cx);
        press("enter", cx);

        assert!(host.read_with(cx, |host, _| host.check && !host.switch));
    }

    #[gpui::test]
    fn a_press_ticks_the_box(cx: &mut TestAppContext) {
        let (host, cx) = host(false, cx);

        click(8., 28., cx);

        assert!(host.read_with(cx, |host, _| host.check));
    }

    #[gpui::test]
    fn a_disabled_control_ignores_the_press(cx: &mut TestAppContext) {
        let (host, cx) = host(true, cx);

        click(10., 10., cx);
        click(8., 28., cx);

        assert!(!host.read_with(cx, |host, _| host.switch || host.check));
    }

    struct Lines {
        boot: bool,
        logs: bool,
    }

    impl Render for Lines {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let (booted, logged) = (cx.entity().downgrade(), cx.entity().downgrade());

            div()
                .w(u(420.))
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    CheckLine::new("boot", "Start on boot", self.boot)
                        .detail("The project comes back by itself after the server restarts.")
                        .on_change(move |next, _, cx| {
                            booted
                                .update(cx, |lines, cx| {
                                    lines.boot = next;
                                    cx.notify();
                                })
                                .ok();
                        }),
                )
                .child(
                    SwitchLine::new("logs", "Keep the logs", self.logs)
                        .detail("Seven days on the server.")
                        .on_change(move |next, _, cx| {
                            logged
                                .update(cx, |lines, cx| {
                                    lines.logs = next;
                                    cx.notify();
                                })
                                .ok();
                        }),
                )
        }
    }

    #[gpui::test]
    fn a_press_on_the_words_toggles_the_line(cx: &mut TestAppContext) {
        let (lines, cx) = rooted(cx, |_, _| Lines {
            boot: false,
            logs: false,
        });

        click(120., 10., cx);
        assert!(lines.read_with(cx, |lines, _| lines.boot));

        press("tab", cx);
        press("space", cx);
        assert!(lines.read_with(cx, |lines, _| lines.logs));
    }
}
