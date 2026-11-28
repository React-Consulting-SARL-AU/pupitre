use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Div, ElementId, Entity, EntityId, FocusHandle, Focusable, Hsla, IntoElement,
    ParentElement, RenderOnce, Styled, Subscription, Window, div, prelude::FluentBuilder,
};
use gpui_base::input::{InputEditorStyle, InputEvent, InputState, TextareaState};

use crate::focus::Look;
use crate::scale::u;
use crate::theme::{ActiveTheme, Theme};
use crate::tokens::{Palette, RADIUS_MD};
use crate::typography::TypeExt;

/// Identifiers, paths and hosts read in the data face; sentences in the prose face.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FieldText {
    #[default]
    Data,
    Prose,
}

pub(crate) fn editor_style(theme: &Theme) -> InputEditorStyle {
    let colors = theme.colors;

    InputEditorStyle {
        foreground: colors.ink,
        muted_foreground: colors.ink_4,
        background: colors.sunken,
        border: colors.line_strong,
        selection: colors.frost_soft,
        caret: colors.ink,
        ..InputEditorStyle::default()
    }
}

enum Editor {
    Line(Entity<InputState>),
    Lines(Entity<TextareaState>),
}

type Hook = Rc<dyn Fn(&mut Window, &mut App)>;

/// What the field does on Enter and on losing the focus; refreshed at each frame, heard by one subscription.
#[derive(Default)]
struct Hooks {
    submit: Option<Hook>,
    blur: Option<Hook>,
}

struct Listening {
    hooks: Rc<RefCell<Hooks>>,
    _subscription: Subscription,
}

fn heard(hooks: &Rc<RefCell<Hooks>>, event: &InputEvent, window: &mut Window, cx: &mut App) {
    let hook = match event {
        InputEvent::PressEnter { .. } => hooks.borrow().submit.clone(),
        InputEvent::Blur => hooks.borrow().blur.clone(),
        _ => None,
    };

    if let Some(hook) = hook {
        hook(window, cx);
    }
}

impl Editor {
    fn entity_id(&self) -> EntityId {
        match self {
            Self::Line(state) => state.entity_id(),
            Self::Lines(state) => state.entity_id(),
        }
    }

    fn listen(&self, hooks: Hooks, window: &mut Window, cx: &mut App) {
        let key = ElementId::NamedInteger("text-field-events".into(), self.entity_id().as_u64());
        let listening = window.use_keyed_state(key, cx, |window, cx| {
            let hooks: Rc<RefCell<Hooks>> = Rc::default();
            let heard_by = hooks.clone();
            let subscription = match self {
                Self::Line(state) => window.subscribe(state, cx, move |_, event, window, cx| {
                    heard(&heard_by, event, window, cx)
                }),
                Self::Lines(state) => window.subscribe(state, cx, move |_, event, window, cx| {
                    heard(&heard_by, event, window, cx)
                }),
            };

            Listening {
                hooks,
                _subscription: subscription,
            }
        });

        listening.read(cx).hooks.replace(hooks);
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Self::Line(state) => state.focus_handle(cx),
            Self::Lines(state) => state.focus_handle(cx),
        }
    }

    fn element(&self, theme: &Theme, disabled: bool, cx: &mut App) -> AnyElement {
        let style = editor_style(theme);

        match self {
            Self::Line(state) => {
                state.update(cx, |state, cx| {
                    state.set_editor_style(style);
                    state.set_disabled(disabled, cx);
                });
                gpui_base::Input::new(state).into_any_element()
            }
            Self::Lines(state) => {
                state.update(cx, |state, cx| {
                    state.set_editor_style(style);
                    state.set_disabled(disabled, cx);
                });
                gpui_base::Textarea::new(state).into_any_element()
            }
        }
    }
}

/// A text control on the shared editing engine: one line, or several.
#[derive(IntoElement)]
pub struct TextField {
    editor: Editor,
    text: FieldText,
    prefix: Option<AnyElement>,
    suffix: Option<AnyElement>,
    wrong: bool,
    disabled: bool,
    look: Look,
    hooks: Hooks,
}

impl TextField {
    pub fn line(state: &Entity<InputState>) -> Self {
        Self::on(Editor::Line(state.clone()))
    }

    pub fn lines(state: &Entity<TextareaState>) -> Self {
        Self::on(Editor::Lines(state.clone()))
    }

    fn on(editor: Editor) -> Self {
        Self {
            editor,
            text: FieldText::default(),
            prefix: None,
            suffix: None,
            wrong: false,
            disabled: false,
            look: Look::Live,
            hooks: Hooks::default(),
        }
    }

    /// Enter in a one-line field, or Cmd-Enter in several lines: a form submits on it.
    pub fn on_submit(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.hooks.submit = Some(Rc::new(handler));
        self
    }

    /// The field lost the focus: a draft is checked on it.
    pub fn on_blur(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.hooks.blur = Some(Rc::new(handler));
        self
    }

    pub fn text(mut self, text: FieldText) -> Self {
        self.text = text;
        self
    }

    pub fn prefix(mut self, prefix: impl IntoElement) -> Self {
        self.prefix = Some(prefix.into_any_element());
        self
    }

    pub fn suffix(mut self, suffix: impl IntoElement) -> Self {
        self.suffix = Some(suffix.into_any_element());
        self
    }

    /// Drawn refused; the words saying why belong to the [`crate::Field`] around it.
    pub fn wrong(mut self, wrong: bool) -> Self {
        self.wrong = wrong;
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
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let focus = self.editor.focus_handle(cx);
        let focused = self.look == Look::Focused || focus.contains_focused(window, cx);
        let hovered = self.look == Look::Hover;

        self.editor.listen(self.hooks, window, cx);

        let editor = self.editor.element(&theme, self.disabled, cx);

        field_frame(&colors, self.text, self.wrong, focused, self.disabled)
            .when(hovered && !self.disabled, |frame| frame.bg(colors.raised))
            .when_some(self.prefix, |frame, prefix| {
                frame.child(div().flex_none().text_color(colors.ink_3).child(prefix))
            })
            .child(div().flex_1().min_w_0().child(editor))
            .when_some(self.suffix, |frame, suffix| {
                frame.child(div().flex_none().text_color(colors.ink_3).child(suffix))
            })
    }
}

pub(crate) fn field_border(colors: &Palette, wrong: bool, focused: bool) -> Hsla {
    match (wrong, focused) {
        (true, _) => colors.danger,
        (false, true) => colors.ink,
        (false, false) => colors.line_strong,
    }
}

/// The box every text-like control sits in: one border that says focus or refusal, the sunken ground.
pub(crate) fn field_frame(
    colors: &Palette,
    text: FieldText,
    wrong: bool,
    focused: bool,
    disabled: bool,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .w_full()
        .min_w_0()
        .rounded(u(RADIUS_MD))
        .border_1()
        .border_color(field_border(colors, wrong, focused))
        .bg(colors.sunken)
        .px(u(14.))
        .py_2()
        .text_control()
        .text_color(if disabled { colors.ink_4 } else { colors.ink })
        .map(|frame| match text {
            FieldText::Data => frame.font_data(),
            FieldText::Prose => frame.font_ui(),
        })
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, Context, Render, TestAppContext, VisualTestContext};

    use super::*;

    struct Form {
        name: Entity<InputState>,
        port: Entity<InputState>,
        heard: Vec<&'static str>,
    }

    impl Render for Form {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let (submitted, blurred) = (cx.entity().downgrade(), cx.entity().downgrade());

            div()
                .size_full()
                .child(
                    TextField::line(&self.name)
                        .on_submit(move |_, cx| {
                            submitted
                                .update(cx, |form, _| form.heard.push("submit"))
                                .ok();
                        })
                        .on_blur(move |_, cx| {
                            blurred.update(cx, |form, _| form.heard.push("blur")).ok();
                        }),
                )
                .child(TextField::line(&self.port))
        }
    }

    fn form(cx: &mut TestAppContext) -> (Entity<Form>, &mut VisualTestContext) {
        crate::testing::rooted(cx, |window, cx| Form {
            name: cx.new(|cx| InputState::new(window, cx).placeholder("api")),
            port: cx.new(|cx| InputState::new(window, cx)),
            heard: Vec::new(),
        })
    }

    #[gpui::test]
    fn enter_submits_and_leaving_the_field_is_heard(cx: &mut TestAppContext) {
        let (form, cx) = form(cx);

        form.update_in(cx, |form, window, cx| {
            form.name.update(cx, |name, cx| name.focus(window, cx));
        });
        cx.simulate_input("api");
        cx.simulate_keystrokes("enter");
        let port = form.read_with(cx, |form, cx| form.port.focus_handle(cx));

        cx.update(|window, cx| window.focus(&port, cx));
        cx.run_until_parked();

        assert_eq!(
            form.read_with(cx, |form, _| form.heard.clone()),
            ["submit", "blur"]
        );
    }

    #[gpui::test]
    fn typing_lands_in_the_shared_engine(cx: &mut TestAppContext) {
        let (form, cx) = form(cx);

        form.update_in(cx, |form, window, cx| {
            form.name.update(cx, |name, cx| name.focus(window, cx));
        });
        cx.simulate_input("web-api");
        cx.simulate_keystrokes("backspace backspace backspace backspace");

        assert_eq!(value(&form, cx), "web");

        cx.simulate_keystrokes("secondary-a secondary-x");

        assert_eq!(value(&form, cx), "");
        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some("web".to_owned())
        );

        cx.simulate_keystrokes("secondary-z");

        assert_eq!(value(&form, cx), "web");
    }

    fn value(form: &Entity<Form>, cx: &mut VisualTestContext) -> String {
        form.read_with(cx, |form, cx| form.name.read(cx).value().to_string())
    }
}
