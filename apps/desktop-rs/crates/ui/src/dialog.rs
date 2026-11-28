use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AnyElement, App, Axis, Div, ElementId, FocusHandle, FontWeight, InteractiveElement,
    IntoElement, ParentElement, RenderOnce, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder, relative,
};

use crate::button::{Button, ButtonVariant};
use crate::focus::child_id;
use crate::glide::wheel_glide;
use crate::scale::{on, u};
use crate::theme::ActiveTheme;
use crate::tokens::RADIUS_LG;
use crate::typography::TypeExt;

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DialogWidth {
    #[default]
    Narrow,
    Wide,
    Large,
}

impl DialogWidth {
    fn pixels(self) -> f32 {
        match self {
            Self::Narrow => 448.,
            Self::Wide => 576.,
            Self::Large => 896.,
        }
    }
}

/// What a modal keeps between frames: the trap's focus, the surface's, and what held the focus before.
pub(crate) struct Modal {
    pub(crate) trap: FocusHandle,
    pub(crate) surface: FocusHandle,
    was_open: Cell<bool>,
    before: RefCell<Option<FocusHandle>>,
}

/// Opening, the focus moves onto the surface, or onto `first` when given; closing, it goes back where it was.
pub(crate) fn modal(
    id: &ElementId,
    open: bool,
    first: Option<FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) -> Rc<Modal> {
    let held = window
        .use_keyed_state(child_id(id, "modal"), cx, |_, cx| {
            Rc::new(Modal {
                trap: cx.focus_handle(),
                surface: cx.focus_handle(),
                was_open: Cell::new(false),
                before: RefCell::default(),
            })
        })
        .read(cx)
        .clone();
    let was_open = held.was_open.replace(open);

    if open && !was_open {
        held.before.replace(window.focused(cx));

        let landing = first.unwrap_or_else(|| held.surface.clone());

        window.defer(cx, move |window, cx| window.focus(&landing, cx));
    }

    if !open
        && was_open
        && let Some(before) = held.before.take()
    {
        window.defer(cx, move |window, cx| window.focus(&before, cx));
    }

    held
}

pub(crate) fn backdrop(cx: &App) -> Div {
    div().size_full().bg(cx.theme().colors.base.opacity(0.6))
}

/// The card a dialog shows: its title, its body, and its actions at its foot.
struct Surface<'a> {
    id: &'a ElementId,
    title: SharedString,
    width: DialogWidth,
    body: Vec<AnyElement>,
    actions: Vec<AnyElement>,
    escape: Option<Handler>,
    focus: &'a FocusHandle,
}

fn surface(card: Surface, window: &mut Window, cx: &mut App) -> AnyElement {
    let Surface {
        id,
        title,
        width,
        body,
        actions,
        escape,
        focus,
    } = card;
    let body = (!body.is_empty()).then(|| {
        let body_id = child_id(id, "body");
        let scroll = window
            .use_keyed_state(child_id(&body_id, "scroll"), cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let glide = wheel_glide(&body_id, scroll.clone(), Axis::Vertical, window, cx);

        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .child(
                div()
                    .id(body_id)
                    .flex()
                    .flex_col()
                    .gap_5()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .children(body),
            )
            .child(glide)
    });
    let theme = cx.theme();
    let colors = theme.colors;
    let room = window.viewport_size();

    // Escape is heard here rather than bound: the base's Dialog bindings would also take Enter from the focused button.
    div()
        .debug_selector(|| DIALOG.into())
        .track_focus(focus)
        .when_some(escape, |surface, escape| {
            surface.on_key_down(move |event, window, cx| {
                if event.keystroke.key == "escape" {
                    escape(window, cx);
                    cx.stop_propagation();
                }
            })
        })
        .occlude()
        .flex()
        .flex_col()
        .gap_5()
        .w(on(width.pixels(), window).min(room.width - on(32., window)))
        .max_h(room.height - on(64., window))
        .rounded(u(RADIUS_LG))
        .border_1()
        .border_color(colors.line)
        .bg(colors.surface)
        .shadow(theme.overlay.clone())
        .p_6()
        .font_ui()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_heading()
                .text_color(colors.ink)
                .child(title),
        )
        .children(body)
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap_2()
                .children(actions),
        )
        .into_any_element()
}

/// A modal over the page: the veil and Escape close it unless it is locked, its actions always do.
#[derive(IntoElement)]
pub struct Dialog {
    id: ElementId,
    title: SharedString,
    open: bool,
    locked: bool,
    width: DialogWidth,
    body: Vec<AnyElement>,
    actions: Vec<AnyElement>,
    on_close: Option<Handler>,
}

impl Dialog {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>, open: bool) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            open,
            locked: false,
            width: DialogWidth::default(),
            body: Vec::new(),
            actions: Vec::new(),
            on_close: None,
        }
    }

    /// For work that must not be interrupted: neither the veil nor Escape closes it.
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    pub fn width(mut self, width: DialogWidth) -> Self {
        self.width = width;
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }

    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for Dialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let modal = modal(&self.id, self.open, None, window, cx);

        if !self.open {
            return div().into_any_element();
        }

        let close = self.on_close.clone();
        let popup = surface(
            Surface {
                id: &self.id,
                title: self.title.clone(),
                width: self.width,
                body: self.body,
                actions: self.actions,
                escape: self.on_close.filter(|_| !self.locked),
                focus: &modal.surface,
            },
            window,
            cx,
        );

        gpui_base::Dialog::new(cx)
            .focus_handle(modal.trap.clone())
            .accessibility_label(self.title)
            .close_on_escape(false)
            .close_on_backdrop_press(!self.locked)
            .on_open_change(move |open, _, window, cx| {
                if let (false, Some(close)) = (open, &close) {
                    close(window, cx);
                }
            })
            .backdrop(backdrop(cx))
            .popup(popup)
            .into_any_element()
    }
}

/// The question a destructive gesture asks first; the answer keeps its spinner until the work ends.
#[derive(IntoElement)]
pub struct ConfirmDialog {
    id: ElementId,
    title: SharedString,
    question: SharedString,
    confirm_label: SharedString,
    cancel_label: SharedString,
    confirm_variant: ButtonVariant,
    open: bool,
    working: bool,
    on_confirm: Option<Handler>,
    on_cancel: Option<Handler>,
}

impl ConfirmDialog {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        question: impl Into<SharedString>,
        confirm_label: impl Into<SharedString>,
        cancel_label: impl Into<SharedString>,
        open: bool,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            question: question.into(),
            confirm_label: confirm_label.into(),
            cancel_label: cancel_label.into(),
            confirm_variant: ButtonVariant::Destructive,
            open,
            working: false,
            on_confirm: None,
            on_cancel: None,
        }
    }

    pub fn confirm_variant(mut self, variant: ButtonVariant) -> Self {
        self.confirm_variant = variant;
        self
    }

    pub fn working(mut self, working: bool) -> Self {
        self.working = working;
        self
    }

    pub fn on_confirm(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_confirm = Some(Rc::new(handler));
        self
    }

    pub fn on_cancel(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ConfirmDialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let modal = modal(&self.id, self.open, None, window, cx);

        if !self.open {
            return div().into_any_element();
        }

        let colors = cx.theme().colors;
        let working = self.working;
        let (cancel, escape, confirm) = (
            self.on_cancel.clone(),
            self.on_cancel.clone(),
            self.on_confirm.clone(),
        );

        let question = div()
            .text_control()
            .line_height(relative(1.625))
            .text_color(colors.ink_2)
            .child(self.question);
        let actions = vec![
            Button::new(child_id(&self.id, "cancel"), self.cancel_label)
                .variant(ButtonVariant::Discreet)
                .disabled(working)
                .on_click(move |_, window, cx| {
                    if let Some(cancel) = &cancel {
                        cancel(window, cx);
                    }
                })
                .into_any_element(),
            Button::new(child_id(&self.id, "confirm"), self.confirm_label)
                .variant(self.confirm_variant)
                .disabled(working)
                .loading(working)
                .on_click(move |_, window, cx| {
                    if let Some(confirm) = &confirm {
                        confirm(window, cx);
                    }
                })
                .into_any_element(),
        ];
        let popup = surface(
            Surface {
                id: &self.id,
                title: self.title.clone(),
                width: DialogWidth::Narrow,
                body: vec![question.into_any_element()],
                actions,
                escape: escape.filter(|_| !working),
                focus: &modal.surface,
            },
            window,
            cx,
        );

        gpui_base::AlertDialog::new(cx)
            .focus_handle(modal.trap.clone())
            .close_on_escape(false)
            .backdrop(backdrop(cx))
            .popup(popup)
            .into_any_element()
    }
}

#[derive(Default)]
struct Asking {
    open: bool,
    answered: bool,
}

/// A button that asks before it acts; the question closes once the work it started is over.
#[derive(IntoElement)]
pub struct ConfirmButton {
    id: ElementId,
    label: SharedString,
    question: SharedString,
    confirm_label: SharedString,
    cancel_label: SharedString,
    variant: ButtonVariant,
    confirm_variant: ButtonVariant,
    icon: Option<crate::icon::IconName>,
    size: crate::button::ButtonSize,
    disabled: bool,
    working: bool,
    on_confirm: Option<Handler>,
}

impl ConfirmButton {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        question: impl Into<SharedString>,
        confirm_label: impl Into<SharedString>,
        cancel_label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            question: question.into(),
            confirm_label: confirm_label.into(),
            cancel_label: cancel_label.into(),
            variant: ButtonVariant::Danger,
            confirm_variant: ButtonVariant::Destructive,
            icon: None,
            size: crate::button::ButtonSize::Md,
            disabled: false,
            working: false,
            on_confirm: None,
        }
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn confirm_variant(mut self, variant: ButtonVariant) -> Self {
        self.confirm_variant = variant;
        self
    }

    pub fn icon(mut self, icon: crate::icon::IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn size(mut self, size: crate::button::ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The work the answer started is still running; the question stays open on its spinner.
    pub fn working(mut self, working: bool) -> Self {
        self.working = working;
        self
    }

    pub fn on_confirm(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_confirm = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ConfirmButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let asking =
            window.use_keyed_state(child_id(&self.id, "asking"), cx, |_, _| Asking::default());
        let Asking { open, answered } = *asking.read(cx);

        if answered && !self.working {
            let asking = asking.clone();

            window.defer(cx, move |_, cx| {
                asking.update(cx, |asking, cx| {
                    *asking = Asking::default();
                    cx.notify();
                });
            });
        }

        let (opener, canceller, answerer) = (asking.clone(), asking.clone(), asking);
        let confirm = self.on_confirm.clone();

        let trigger = Button::new(self.id.clone(), self.label.clone())
            .variant(self.variant)
            .size(self.size)
            .disabled(self.disabled)
            .when_some(self.icon, Button::icon)
            .on_click(move |_, _, cx| {
                opener.update(cx, |asking, cx| {
                    asking.open = true;
                    cx.notify();
                });
            });

        let question = ConfirmDialog::new(
            child_id(&self.id, "question"),
            self.label,
            self.question,
            self.confirm_label,
            self.cancel_label,
            open,
        )
        .confirm_variant(self.confirm_variant)
        .working(self.working || answered)
        .on_cancel(move |_, cx| {
            canceller.update(cx, |asking, cx| {
                *asking = Asking::default();
                cx.notify();
            });
        })
        .on_confirm(move |window, cx| {
            answerer.update(cx, |asking, cx| {
                asking.answered = true;
                cx.notify();
            });
            if let Some(confirm) = &confirm {
                confirm(window, cx);
            }
        });

        div().child(trigger).child(question)
    }
}

pub(crate) const DIALOG: &str = "dialog";

#[cfg(test)]
mod tests {
    use gpui::{Context, Entity, Modifiers, Render, TestAppContext, VisualTestContext, point, px};

    use super::*;
    use crate::testing::{press, rooted};

    #[derive(Default)]
    struct Host {
        confirmed: usize,
        working: bool,
        slow: bool,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let host = cx.entity().downgrade();

            div().size_full().child(
                ConfirmButton::new(
                    "remove",
                    "Remove the project",
                    "The folder stays on the server.",
                    "Remove",
                    "Cancel",
                )
                .working(self.working)
                .on_confirm(move |_, cx| {
                    host.update(cx, |host, cx| {
                        host.confirmed += 1;
                        host.working = host.slow;
                        cx.notify();
                    })
                    .ok();
                }),
            )
        }
    }

    fn asked(slow: bool, cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        let (host, cx) = rooted(cx, move |_, _| Host {
            slow,
            ..Host::default()
        });

        cx.simulate_click(point(px(20.), px(16.)), Modifiers::none());
        cx.run_until_parked();

        assert!(cx.debug_bounds(DIALOG).is_some(), "the press asks");
        (host, cx)
    }

    fn answer(cx: &mut VisualTestContext, tabs: usize) {
        for _ in 0..tabs {
            press("tab", cx);
        }
        press("enter", cx);
    }

    fn confirmed(host: &Entity<Host>, cx: &mut VisualTestContext) -> usize {
        host.read_with(cx, |host, _| host.confirmed)
    }

    #[gpui::test]
    fn cancel_closes_the_question_and_does_nothing(cx: &mut TestAppContext) {
        let (host, cx) = asked(false, cx);

        answer(cx, 1);

        assert!(cx.debug_bounds(DIALOG).is_none());
        assert_eq!(confirmed(&host, cx), 0);
    }

    #[gpui::test]
    fn the_answer_runs_the_work_and_closes(cx: &mut TestAppContext) {
        let (host, cx) = asked(false, cx);

        answer(cx, 2);

        assert_eq!(confirmed(&host, cx), 1);
        assert!(cx.debug_bounds(DIALOG).is_none());
    }

    #[gpui::test]
    fn the_question_waits_for_the_work_and_escape_cannot_interrupt_it(cx: &mut TestAppContext) {
        let (host, cx) = asked(true, cx);

        answer(cx, 2);
        press("escape", cx);

        assert_eq!(confirmed(&host, cx), 1);
        assert!(cx.debug_bounds(DIALOG).is_some());

        host.update(cx, |host, cx| {
            host.working = false;
            cx.notify();
        });
        cx.run_until_parked();

        assert!(cx.debug_bounds(DIALOG).is_none());
    }

    #[gpui::test]
    fn escape_closes_the_question(cx: &mut TestAppContext) {
        let (host, cx) = asked(false, cx);

        press("escape", cx);

        assert!(cx.debug_bounds(DIALOG).is_none());
        assert_eq!(confirmed(&host, cx), 0);
    }

    struct Modal {
        open: bool,
        locked: bool,
    }

    impl Render for Modal {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let host = cx.entity().downgrade();

            div().size_full().child(
                Dialog::new("rename", "Rename the server", self.open)
                    .locked(self.locked)
                    .on_close(move |_, cx| {
                        host.update(cx, |host, cx| {
                            host.open = false;
                            cx.notify();
                        })
                        .ok();
                    })
                    .child(div().child("Body")),
            )
        }
    }

    fn modal_host(locked: bool, cx: &mut TestAppContext) -> &mut VisualTestContext {
        let (_, cx) = rooted(cx, move |_, _| Modal { open: true, locked });

        assert!(cx.debug_bounds(DIALOG).is_some());
        cx
    }

    #[gpui::test]
    fn tab_stays_inside_the_question(cx: &mut TestAppContext) {
        let (host, cx) = asked(false, cx);

        answer(cx, 3);

        assert!(cx.debug_bounds(DIALOG).is_none());
        assert_eq!(confirmed(&host, cx), 0);
    }

    #[gpui::test]
    fn escape_closes_a_dialog(cx: &mut TestAppContext) {
        let cx = modal_host(false, cx);

        press("escape", cx);

        assert!(cx.debug_bounds(DIALOG).is_none());
    }

    #[gpui::test]
    fn a_press_on_the_veil_closes_a_dialog(cx: &mut TestAppContext) {
        let cx = modal_host(false, cx);

        cx.simulate_click(point(px(4.), px(4.)), Modifiers::none());
        cx.run_until_parked();

        assert!(cx.debug_bounds(DIALOG).is_none());
    }

    #[gpui::test]
    fn a_locked_dialog_ignores_escape_and_the_veil(cx: &mut TestAppContext) {
        let cx = modal_host(true, cx);

        press("escape", cx);
        cx.simulate_click(point(px(4.), px(4.)), Modifiers::none());
        cx.run_until_parked();

        assert!(cx.debug_bounds(DIALOG).is_some());
    }
}
