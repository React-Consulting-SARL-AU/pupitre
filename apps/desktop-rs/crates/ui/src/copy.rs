use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, ClipboardItem, ElementId, Entity, IntoElement, ParentElement, RenderOnce, SharedString,
    Styled, Window, div, prelude::FluentBuilder, relative,
};

use crate::button::{Button, ButtonSize, ButtonVariant};
use crate::focus::child_id;
use crate::icon::IconName;
use crate::icon_button::IconButton;
use crate::label::Label;
use crate::scale::u;
use crate::theme::ActiveTheme;
use crate::tokens::RADIUS_MD;
use crate::typography::TypeExt;

const FEEDBACK: Duration = Duration::from_millis(1600);

/// Remembers a copy for a moment, so the gesture can say it took.
fn copied_state(id: &ElementId, window: &mut Window, cx: &mut App) -> Entity<bool> {
    window.use_keyed_state(child_id(id, "copied"), cx, |_, _| false)
}

fn copy(text: &SharedString, copied: &Entity<bool>, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
    copied.update(cx, |copied, cx| {
        *copied = true;
        cx.notify();
    });

    let copied = copied.downgrade();

    cx.spawn(async move |cx| {
        cx.background_executor().timer(FEEDBACK).await;
        copied
            .update(cx, |copied, cx| {
                *copied = false;
                cx.notify();
            })
            .ok();
    })
    .detach();
}

/// A button that copies a value and says so for a moment, its icon turning to a tick.
#[derive(IntoElement)]
pub struct CopyButton {
    id: ElementId,
    label: SharedString,
    copied_label: SharedString,
    read: Read,
    size: ButtonSize,
    variant: ButtonVariant,
    disabled: bool,
    hint: Option<SharedString>,
}

type Read = Rc<dyn Fn(&App) -> SharedString>;

impl CopyButton {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        copied_label: impl Into<SharedString>,
        text: impl Into<SharedString>,
    ) -> Self {
        let text = text.into();

        Self::reading(id, label, copied_label, move |_| text.clone())
    }

    /// The text is read at the press, for content too large or too live to hold at every frame, as a console.
    pub fn reading(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        copied_label: impl Into<SharedString>,
        read: impl Fn(&App) -> SharedString + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            copied_label: copied_label.into(),
            read: Rc::new(read),
            size: ButtonSize::Sm,
            variant: ButtonVariant::Default,
            disabled: false,
            hint: None,
        }
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl RenderOnce for CopyButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let copied = copied_state(&self.id, window, cx);
        let done = *copied.read(cx);
        let read = self.read;

        Button::new(self.id, if done { self.copied_label } else { self.label })
            .icon(if done {
                IconName::Check
            } else {
                IconName::Copy
            })
            .size(self.size)
            .variant(self.variant)
            .disabled(self.disabled)
            .when_some(self.hint, Button::hint)
            .on_click(move |_, _, cx| {
                let text = read(cx);

                copy(&text, &copied, cx);
            })
    }
}

/// A value to take elsewhere, under its name; it wraps rather than scrolls, so it is read whole before it is trusted.
#[derive(IntoElement)]
pub struct CopyField {
    id: ElementId,
    label: SharedString,
    value: SharedString,
    copy_label: SharedString,
    copied_label: SharedString,
    help: Option<SharedString>,
}

impl CopyField {
    /// `copy_label` names the copy button in its bubble, as "Copy the address".
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
        copy_label: impl Into<SharedString>,
        copied_label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            value: value.into(),
            copy_label: copy_label.into(),
            copied_label: copied_label.into(),
            help: None,
        }
    }

    pub fn help(mut self, help: impl Into<SharedString>) -> Self {
        self.help = Some(help.into());
        self
    }
}

impl RenderOnce for CopyField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        let copied = copied_state(&self.id, window, cx);
        let done = *copied.read(cx);
        let value = self.value.clone();

        div()
            .min_w_0()
            .child(Label::new(self.label))
            .child(
                div()
                    .mt(u(6.))
                    .flex()
                    .items_start()
                    .gap_2()
                    .rounded(u(RADIUS_MD))
                    .border_1()
                    .border_color(colors.line_strong)
                    .bg(colors.sunken)
                    .px_3()
                    .py_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_data()
                            .text_small()
                            .line_height(relative(1.625))
                            .text_color(colors.ink_2)
                            .child(self.value),
                    )
                    .child(
                        IconButton::new(
                            child_id(&self.id, "copy"),
                            if done {
                                IconName::Check
                            } else {
                                IconName::Copy
                            },
                            if done {
                                self.copied_label
                            } else {
                                self.copy_label
                            },
                        )
                        .variant(ButtonVariant::Discreet)
                        .on_click(move |_, _, cx| copy(&value, &copied, cx)),
                    ),
            )
            .when_some(self.help, |field, help| {
                field.child(
                    div()
                        .mt(u(6.))
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(help),
                )
            })
    }
}

/// A count beside a name, in a ring, never coloured.
#[derive(IntoElement)]
pub struct CountPill {
    count: SharedString,
}

impl CountPill {
    pub fn new(count: impl Into<SharedString>) -> Self {
        Self {
            count: count.into(),
        }
    }
}

impl RenderOnce for CountPill {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;

        div()
            .flex()
            .flex_none()
            .items_center()
            .rounded_full()
            .border_1()
            .border_color(colors.line)
            .px(u(6.))
            .py(u(2.))
            .whitespace_nowrap()
            .font_data()
            .text_caption()
            .line_height(relative(1.))
            .text_color(colors.ink_3)
            .child(self.count)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Context, Modifiers, Render, TestAppContext, point, px};

    use super::*;
    use crate::testing::rooted;

    struct Host;

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .p_2()
                .child(CopyButton::new("copy", "Copy", "Copied", "127.0.0.1:3000"))
        }
    }

    #[gpui::test]
    fn a_press_copies_and_the_word_comes_back(cx: &mut TestAppContext) {
        let (_, cx) = rooted(cx, |_, _| Host);

        cx.simulate_click(point(px(20.), px(18.)), Modifiers::none());
        cx.run_until_parked();

        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some("127.0.0.1:3000".to_owned())
        );
    }

    struct Console {
        reads: Rc<std::cell::Cell<usize>>,
    }

    impl Render for Console {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let reads = self.reads.clone();

            div().p_2().child(CopyButton::reading(
                "copy-all",
                "Copy all",
                "Copied",
                move |_| {
                    reads.set(reads.get() + 1);
                    "the whole screen".into()
                },
            ))
        }
    }

    #[gpui::test]
    fn a_reading_copy_reads_its_text_only_at_the_press(cx: &mut TestAppContext) {
        let reads = Rc::new(std::cell::Cell::new(0));
        let counted = reads.clone();
        let (_, cx) = rooted(cx, move |_, _| Console { reads: counted });

        assert_eq!(reads.get(), 0, "drawing reads nothing");

        cx.simulate_click(point(px(20.), px(18.)), Modifiers::none());
        cx.run_until_parked();

        assert_eq!(reads.get(), 1);
        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some("the whole screen".to_owned())
        );
    }
}
