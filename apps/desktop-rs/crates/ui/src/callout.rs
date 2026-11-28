use std::rc::Rc;

use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window, div, prelude::FluentBuilder, relative, svg,
};

use crate::button::ButtonVariant;
use crate::icon::IconName;
use crate::icon_button::IconButton;
use crate::scale::u;
use crate::theme::{ActiveTheme, Theme};
use crate::tokens::{RADIUS_MD, RADIUS_SM};
use crate::typography::TypeExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalloutTone {
    Info,
    Ok,
    Warn,
    Danger,
}

impl CalloutTone {
    /// Each tone has its own glyph so the four stay apart without colour; only the glyph is tinted.
    pub(crate) fn glyph(self, theme: &Theme) -> (IconName, gpui::Hsla) {
        let c = &theme.colors;

        match self {
            Self::Info => (IconName::Info, c.ink_3),
            Self::Ok => (IconName::CircleCheck, c.ok),
            Self::Warn => (IconName::TriangleAlert, c.warn),
            Self::Danger => (IconName::OctagonAlert, c.danger),
        }
    }
}

/// What happened, then the remedy: the agent's `fix` as it wrote it, in a code box when it is a command.
#[derive(IntoElement)]
pub struct Callout {
    tone: CalloutTone,
    message: SharedString,
    fix: Option<SharedString>,
    action: Option<AnyElement>,
    dismiss: Option<(SharedString, Dismiss)>,
    bare: bool,
    body: Vec<AnyElement>,
}

type Dismiss = Rc<dyn Fn(&mut Window, &mut App)>;

/// Under the message and its fix, such as the list of warnings an install left.
impl ParentElement for Callout {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl Callout {
    pub fn new(tone: CalloutTone, message: impl Into<SharedString>) -> Self {
        Self {
            tone,
            message: message.into(),
            fix: None,
            action: None,
            dismiss: None,
            bare: false,
            body: Vec::new(),
        }
    }

    /// A ✕ that puts the notice away; `label` names it in its bubble.
    pub fn dismiss(
        mut self,
        label: impl Into<SharedString>,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.dismiss = Some((label.into(), Rc::new(handler)));
        self
    }

    pub fn fix(mut self, fix: Option<impl Into<SharedString>>) -> Self {
        self.fix = fix.map(Into::into);
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }

    /// Inside a panel, which already draws the frame.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }
}

/// A single line opening in lower case or a path, and not closed like a sentence.
pub(crate) fn looks_like_command(fix: &str) -> bool {
    let line = fix.trim();
    let opens = line.chars().next().is_some_and(|first| {
        first.is_ascii_lowercase() || first.is_ascii_digit() || "_./~$".contains(first)
    });
    let closes_as_sentence = line.ends_with(['.', '!', '?', '…']);

    opens && !line.contains('\n') && !closes_as_sentence
}

impl RenderOnce for Callout {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let (icon, tint) = self.tone.glyph(&theme);
        let dismiss_id = SharedString::from(format!("callout-dismiss-{}", self.message));

        let fix = self.fix.map(|fix| {
            if looks_like_command(&fix) {
                div()
                    .mt_2()
                    .rounded(u(RADIUS_SM))
                    .bg(colors.sunken)
                    .px_2()
                    .py_1()
                    .font_data()
                    .text_small()
                    .text_color(colors.ink_2)
                    .child(fix)
            } else {
                div()
                    .mt_1()
                    .text_small()
                    .line_height(relative(1.625))
                    .text_color(colors.ink_2)
                    .child(fix)
            }
        });

        div()
            .flex()
            .items_start()
            .gap_3()
            .when(!self.bare, |frame| {
                frame
                    .rounded(u(RADIUS_MD))
                    .border_1()
                    .border_color(colors.line)
                    .bg(colors.surface)
                    .shadow(theme.raised.clone())
                    .px(u(14.))
                    .py_3()
            })
            .child(
                svg()
                    .path(icon.path())
                    .size(u(14.))
                    .mt(u(2.))
                    .flex_none()
                    .text_color(tint),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_control()
                            .line_height(relative(1.625))
                            .text_color(colors.ink)
                            .child(self.message),
                    )
                    .children(fix)
                    .when(!self.body.is_empty(), |words| {
                        words.child(
                            div()
                                .debug_selector(|| CALLOUT_BODY.into())
                                .mt_2()
                                .text_small()
                                .line_height(relative(1.625))
                                .text_color(colors.ink_2)
                                .children(self.body),
                        )
                    }),
            )
            .when(self.action.is_some() || self.dismiss.is_some(), |frame| {
                frame.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_1()
                        .children(self.action)
                        .when_some(self.dismiss, |gestures, (label, dismiss)| {
                            gestures.child(
                                IconButton::new(dismiss_id, IconName::X, label)
                                    .variant(ButtonVariant::Discreet)
                                    .on_click(move |_, window, cx| dismiss(window, cx)),
                            )
                        }),
                )
            })
    }
}

const CALLOUT_BODY: &str = "callout-body";

#[cfg(test)]
mod tests {
    use gpui::{Context, Render, TestAppContext, px};

    use super::*;
    use crate::testing::rooted;

    #[test]
    fn a_command_is_told_from_a_sentence() {
        assert!(looks_like_command("sudo -n pupitred migrate"));
        assert!(!looks_like_command(
            "Check that the server answers, then run the command again."
        ));
    }

    struct Warnings;

    impl Render for Warnings {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(u(400.)).child(
                Callout::new(CalloutTone::Warn, "The install finished with two warnings")
                    .child(div().child("· php-gd was compiled without WebP"))
                    .child(div().child("· composer is pinned to 2.7")),
            )
        }
    }

    #[gpui::test]
    fn its_children_sit_under_the_message(cx: &mut TestAppContext) {
        let (_, cx) = rooted(cx, |_, _| Warnings);
        let body = cx
            .debug_bounds(CALLOUT_BODY)
            .expect("the warnings are drawn");

        assert!(body.size.height > px(30.), "two lines under the message");
    }
}
