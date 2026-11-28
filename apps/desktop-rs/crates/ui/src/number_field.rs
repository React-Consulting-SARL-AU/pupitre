use gpui::{
    App, ElementId, Entity, Focusable, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, TextAlign, Window, div, prelude::FluentBuilder, svg,
};
use gpui_base::input::InputState;

use crate::icon::IconName;
use crate::scale::u;
use crate::text_field::field_border;
use crate::theme::ActiveTheme;
use crate::tokens::RADIUS_MD;
use crate::tooltip::PointerBubble;
use crate::typography::TypeExt;

/// A number typed or stepped on the shared editing engine; bounds and step live on the state.
#[derive(IntoElement)]
pub struct NumberField {
    state: Entity<InputState>,
    decrement: SharedString,
    increment: SharedString,
    wrong: bool,
    disabled: bool,
}

impl NumberField {
    pub fn new(
        state: &Entity<InputState>,
        decrement: impl Into<SharedString>,
        increment: impl Into<SharedString>,
    ) -> Self {
        Self {
            state: state.clone(),
            decrement: decrement.into(),
            increment: increment.into(),
            wrong: false,
            disabled: false,
        }
    }

    pub fn wrong(mut self, wrong: bool) -> Self {
        self.wrong = wrong;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for NumberField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        let focused = self.state.focus_handle(cx).contains_focused(window, cx);
        let disabled = self.disabled;

        self.state
            .update(cx, |state, cx| state.set_text_align(TextAlign::Center, cx));

        let border = field_border(&colors, self.wrong, focused);
        let entity = self.state.entity_id();
        let mut stepper = |icon: IconName, label: SharedString| {
            let id = ElementId::NamedInteger(label.clone(), entity.as_u64());
            let bubble = PointerBubble::new(&id, label.clone(), window, cx);

            move |button: gpui_base::Button| {
                bubble
                    .on(button)
                    .accessibility_label(label)
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .w(u(36.))
                    .h_full()
                    .text_color(colors.ink_3)
                    .when(disabled, |button| button.opacity(0.4))
                    .when(!disabled, |button| {
                        button.hover(|style| style.bg(colors.raised).text_color(colors.ink))
                    })
                    .child(
                        svg()
                            .path(icon.path())
                            .size(u(12.))
                            .text_color(colors.ink_3),
                    )
            }
        };
        let decrement = stepper(IconName::Minus, self.decrement);
        let increment = stepper(IconName::Plus, self.increment);

        div()
            .flex()
            .w_full()
            .h(u(36.))
            .overflow_hidden()
            .rounded(u(RADIUS_MD))
            .border_1()
            .border_color(border)
            .bg(colors.sunken)
            .child(
                gpui_base::NumberInput::new(&self.state)
                    .disabled(disabled)
                    .decrement_button(decrement)
                    .increment_button(increment)
                    .input(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .items_center()
                            .border_x_1()
                            .border_color(colors.line_strong)
                            .px_3()
                            .font_data()
                            .text_control()
                            .text_color(if disabled { colors.ink_4 } else { colors.ink })
                            .child(gpui_base::Input::new(&self.state)),
                    )
                    .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui::{
        AppContext, Context, Modifiers, Render, TestAppContext, VisualTestContext, point, px,
    };

    use super::*;

    struct Host {
        port: Entity<InputState>,
    }

    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(
                    div()
                        .w(u(200.))
                        .child(NumberField::new(&self.port, "Lower", "Raise")),
                )
                .child(crate::tooltip::tooltip_layer(window, cx))
        }
    }

    fn host(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        cx.update(crate::init);

        let (host, cx) = cx.add_window_view(|window, cx| {
            let port = cx.new(|cx| {
                let mut state = InputState::new(window, cx);

                state.set_value("3000", window, cx);
                state
            });

            Host { port }
        });

        cx.run_until_parked();
        (host, cx)
    }

    const RAISE: gpui::Point<gpui::Pixels> = point(px(180.), px(18.));

    #[gpui::test]
    fn the_steppers_move_the_value(cx: &mut TestAppContext) {
        let (host, cx) = host(cx);

        cx.simulate_click(RAISE, Modifiers::none());
        cx.run_until_parked();

        let value = host.read_with(cx, |host, cx| host.port.read(cx).value().to_string());

        assert_eq!(value, "3001");
    }

    #[gpui::test]
    fn a_stepper_names_itself_in_a_bubble(cx: &mut TestAppContext) {
        let (_, cx) = host(cx);

        cx.simulate_mouse_move(RAISE, None, Modifiers::none());
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();

        assert!(cx.debug_bounds(crate::tooltip::BUBBLE).is_some());
    }
}
