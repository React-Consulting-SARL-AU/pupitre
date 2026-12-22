use gpui::{
    AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window, div, prelude::FluentBuilder, relative,
};

use crate::scale::u;
use crate::theme::ActiveTheme;
use crate::typography::TypeExt;

/// A control with its name above, and under it the help and, once refused, why.
#[derive(IntoElement)]
pub struct Field {
    label: SharedString,
    required: bool,
    hint: Option<AnyElement>,
    help: Option<SharedString>,
    problem: Option<SharedString>,
    control: AnyElement,
}

impl Field {
    pub fn new(label: impl Into<SharedString>, control: impl IntoElement) -> Self {
        Self {
            label: label.into(),
            required: false,
            hint: None,
            help: None,
            problem: None,
            control: control.into_any_element(),
        }
    }

    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    /// Sits after the name, for a control that explains the field on demand.
    pub fn hint(mut self, hint: impl IntoElement) -> Self {
        self.hint = Some(hint.into_any_element());
        self
    }

    pub fn help(mut self, help: impl Into<SharedString>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// The control is drawn refused by its own `wrong`; this is the sentence that says why.
    pub fn problem(mut self, problem: Option<impl Into<SharedString>>) -> Self {
        self.problem = problem.map(Into::into);
        self
    }
}

impl RenderOnce for Field {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        let note = |color| {
            div()
                .font_ui()
                .text_small()
                .line_height(relative(1.625))
                .text_color(color)
        };

        let name = div()
            .flex()
            .items_center()
            .gap(u(6.))
            .child(
                div()
                    .flex_none()
                    .font_ui()
                    .text_control()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.ink_2)
                    .child(self.label),
            )
            .when(self.required, |name| {
                name.child(
                    div()
                        .text_caption()
                        .text_color(colors.ink_3)
                        .child(REQUIRED),
                )
            })
            // The hint's target is taller than the name: held in a line of no height, it leaves the name's line
            // as tall as a neighbour's without one, so controls side by side start level.
            .children(
                self.hint
                    .map(|hint| div().flex().items_center().h(u(0.)).child(hint)),
            );

        div()
            .flex()
            .flex_col()
            .gap_2()
            .min_w_0()
            .child(name)
            .child(self.control)
            .when_some(self.help, |field, help| {
                field.child(note(colors.ink_3).child(help))
            })
            .when_some(self.problem, |field, problem| {
                field.child(
                    note(colors.danger)
                        .debug_selector(|| PROBLEM.into())
                        .child(problem),
                )
            })
    }
}

const PROBLEM: &str = "field-problem";
const REQUIRED: &str = "*";

/// The line under a form that says what the mark beside a field's name means.
#[derive(IntoElement)]
pub struct RequiredLegend {
    text: SharedString,
}

impl RequiredLegend {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self { text: text.into() }
    }
}

impl RenderOnce for RequiredLegend {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .flex()
            .gap(u(6.))
            .font_ui()
            .text_small()
            .text_color(cx.theme().colors.ink_3)
            .child(REQUIRED)
            .child(self.text)
    }
}

/// The height of a one-line field, which a control set beside it is centred on.
const FIELD_HEIGHT: f32 = 38.;

/// A small control at the end of a field's line, centred on the field rather than on what is written under it.
pub fn beside_field(control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(u(FIELD_HEIGHT))
        .child(control)
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, Context, Entity, Render, TestAppContext};
    use gpui_base::input::InputState;

    use super::*;
    use crate::text_field::TextField;

    struct Form {
        name: Entity<InputState>,
        problem: Option<&'static str>,
    }

    impl Render for Form {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                Field::new(
                    "Name",
                    TextField::line(&self.name).wrong(self.problem.is_some()),
                )
                .required(true)
                .help("Letters, digits and dashes")
                .problem(self.problem),
            )
        }
    }

    #[gpui::test]
    fn the_refusal_reads_under_the_field_only_while_there_is_one(cx: &mut TestAppContext) {
        cx.update(crate::init);

        let (form, cx) = cx.add_window_view(|window, cx| Form {
            name: cx.new(|cx| InputState::new(window, cx)),
            problem: None,
        });

        cx.run_until_parked();
        assert!(cx.debug_bounds(PROBLEM).is_none());

        form.update(cx, |form, cx| {
            form.problem = Some("Name taken");
            cx.notify();
        });
        cx.run_until_parked();

        assert!(cx.debug_bounds(PROBLEM).is_some());
    }

    const PLAIN: &str = "plain-control";
    const HINTED: &str = "hinted-control";

    struct Pair;

    impl Render for Pair {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .flex()
                .items_start()
                .gap_4()
                .child(Field::new(
                    "Host",
                    div().debug_selector(|| PLAIN.into()).h(u(36.)),
                ))
                .child(
                    Field::new("Port", div().debug_selector(|| HINTED.into()).h(u(36.))).hint(
                        crate::popover::Hint::new(
                            "port-hint",
                            "About the port",
                            "Where it listens.",
                        ),
                    ),
                )
        }
    }

    #[gpui::test]
    fn a_field_with_a_hint_starts_level_with_its_neighbour(cx: &mut TestAppContext) {
        let (_, cx) = crate::testing::rooted(cx, |_, _| Pair);
        let plain = cx.debug_bounds(PLAIN).expect("drawn");
        let hinted = cx.debug_bounds(HINTED).expect("drawn");

        assert_eq!(plain.top(), hinted.top());
    }
}
