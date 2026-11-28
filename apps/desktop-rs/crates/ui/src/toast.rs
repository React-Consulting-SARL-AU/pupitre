use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Anchor, AnyElement, App, AppContext, Context, ElementId, Entity, FocusHandle, FontWeight,
    Global, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, Task, Window,
    WindowId, deferred, div, prelude::FluentBuilder, relative, svg,
};
use gpui_base::{ToastManager, ToastMotion, ToastOptions, ToastStack, ToastStackState};

use crate::button::{Button, ButtonSize, ButtonVariant};
use crate::callout::CalloutTone;
use crate::icon::IconName;
use crate::icon_button::IconButton;
use crate::popover::floating_card;
use crate::scale::u;
use crate::theme::ActiveTheme;
use crate::typography::TypeExt;

const STAYS: Duration = Duration::from_secs(5);
const TICK: Duration = Duration::from_millis(50);
const WIDTH: f32 = 360.;
const ABOVE_DIALOGS: usize = 30;

type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// A short word that something happened elsewhere; it leaves by itself unless it carries a gesture.
#[derive(Clone)]
pub struct Toast {
    tone: CalloutTone,
    title: SharedString,
    detail: Option<SharedString>,
    action: Option<(SharedString, Act)>,
    close_label: SharedString,
}

impl Toast {
    /// `close_label` names the ✕ in its bubble, in the screen's language.
    pub fn new(
        tone: CalloutTone,
        title: impl Into<SharedString>,
        close_label: impl Into<SharedString>,
    ) -> Self {
        Self {
            tone,
            title: title.into(),
            detail: None,
            action: None,
            close_label: close_label.into(),
        }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// A gesture offered with the word; such a toast stays until it is used or closed.
    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        act: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.action = Some((label.into(), Rc::new(act)));
        self
    }

    pub fn show(self, window: &mut Window, cx: &mut App) {
        let toasts = Toasts::of(window, cx);

        toasts.update(cx, |toasts, cx| toasts.push(self, window, cx));
    }
}

/// The window's toasts in the order they came, and the clock that ages them.
pub struct Toasts {
    manager: ToastManager<u64, Toast>,
    next: u64,
    stack: ToastStackState,
    focus: FocusHandle,
    clock: Option<Task<()>>,
}

#[derive(Default)]
struct Windows(HashMap<WindowId, Entity<Toasts>>);

impl Global for Windows {}

impl Toasts {
    fn of(window: &Window, cx: &mut App) -> Entity<Self> {
        let id = window.window_handle().window_id();

        if let Some(toasts) = cx.default_global::<Windows>().0.get(&id) {
            return toasts.clone();
        }

        let toasts = cx.new(|cx| Self {
            manager: ToastManager::new(ToastMotion::sonner()),
            next: 0,
            stack: ToastStackState::default(),
            focus: cx.focus_handle(),
            clock: None,
        });

        cx.default_global::<Windows>().0.insert(id, toasts.clone());
        toasts
    }

    fn push(&mut self, toast: Toast, window: &mut Window, cx: &mut Context<Self>) {
        let options = ToastOptions {
            timeout: toast.action.is_none().then_some(STAYS),
        };
        let now = cx.background_executor().now();

        self.next += 1;
        self.manager.push(self.next, toast, options, now);
        self.wind(window, cx);
        cx.notify();
    }

    fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();

        self.manager.dismiss(&id, now);
        cx.notify();
    }

    /// Ages the toasts while some are shown; a pointer over the stack or the focus in it holds the clock.
    fn wind(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.clock.is_some() {
            return;
        }

        self.clock = Some(cx.spawn_in(window, async move |toasts, cx| {
            loop {
                cx.background_executor().timer(TICK).await;

                let kept = toasts.update(cx, |toasts, cx| {
                    let now = cx.background_executor().now();
                    let paused = toasts.stack.is_expanded();
                    let advanced = toasts.manager.advance(now, paused);

                    if advanced.changed {
                        cx.notify();
                    }

                    let empty = toasts.manager.is_empty();

                    if empty {
                        toasts.clock = None;
                    }
                    !empty
                });

                if !matches!(kept, Ok(true)) {
                    break;
                }
            }
        }));
    }
}

fn card(id: u64, toast: &Toast, toasts: &Entity<Toasts>, cx: &App) -> AnyElement {
    let theme = cx.theme().clone();
    let colors = theme.colors;
    let (glyph, tint) = toast.tone.glyph(&theme);
    let closer = toasts.clone();
    let actor = toasts.clone();

    floating_card(&theme)
        .debug_selector(|| TOAST.into())
        .w(u(WIDTH))
        .flex()
        .items_start()
        .gap_3()
        .p(u(14.))
        .font_ui()
        .child(
            svg()
                .path(glyph.path())
                .size(u(15.))
                .mt(u(2.))
                .flex_none()
                .text_color(tint),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_control()
                        .text_color(colors.ink)
                        .child(toast.title.clone()),
                )
                .when_some(toast.detail.clone(), |words, detail| {
                    words.child(
                        div()
                            .text_small()
                            .line_height(relative(1.5))
                            .text_color(colors.ink_2)
                            .child(detail),
                    )
                })
                .when_some(toast.action.clone(), |words, (label, act)| {
                    words.child(
                        div().pt_1().child(
                            Button::new(ElementId::NamedInteger("toast-action".into(), id), label)
                                .size(ButtonSize::Sm)
                                .on_click(move |_, window, cx| {
                                    act(window, cx);
                                    actor.update(cx, |toasts, cx| toasts.dismiss(id, cx));
                                }),
                        ),
                    )
                }),
        )
        .child(
            IconButton::new(
                ElementId::NamedInteger("toast-close".into(), id),
                IconName::X,
                toast.close_label.clone(),
            )
            .variant(ButtonVariant::Discreet)
            .on_click(move |_, _, cx| closer.update(cx, |toasts, cx| toasts.dismiss(id, cx))),
        )
        .into_any_element()
}

/// The window's toasts, in its lower right corner; the root view places it once, beside the tooltip layer.
pub fn toast_layer(window: &mut Window, cx: &mut App) -> AnyElement {
    let toasts = Toasts::of(window, cx);
    let held = toasts.read(cx);
    let mut stack = ToastStack::new("toasts", held.stack.clone())
        .placement(Anchor::BottomRight)
        .focus_handle(held.focus.clone());

    for (id, toast, status) in held.manager.iter() {
        let item = gpui_base::Toast::new(ElementId::NamedInteger("toast".into(), *id))
            .transition_status(status)
            .child(card(*id, toast, &toasts, cx));

        stack = stack.item(ElementId::NamedInteger("toast-item".into(), *id), item);
    }

    // Over a dialog too: a toast may report on what the dialog started.
    deferred(
        div()
            .absolute()
            .bottom(u(16.))
            .right(u(16.))
            .w(u(WIDTH))
            .child(stack),
    )
    .with_priority(ABOVE_DIALOGS)
    .into_any_element()
}

pub(crate) const TOAST: &str = "toast";

#[cfg(test)]
mod tests {
    use gpui::{Render, TestAppContext, VisualTestContext};

    use super::*;
    use crate::tooltip::tooltip_layer;

    struct Host;

    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(toast_layer(window, cx))
                .child(tooltip_layer(window, cx))
        }
    }

    fn host(cx: &mut TestAppContext) -> &mut VisualTestContext {
        cx.update(crate::init);

        let (_, cx) = cx.add_window_view(|_, _| Host);

        cx.run_until_parked();
        cx
    }

    fn settle(by: Duration, cx: &mut VisualTestContext) {
        cx.executor().advance_clock(by);
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_toast_shows_then_leaves_by_itself(cx: &mut TestAppContext) {
        let cx = host(cx);

        cx.update(|window, cx| {
            Toast::new(CalloutTone::Ok, "The project restarted", "Close").show(window, cx)
        });
        settle(Duration::from_millis(500), cx);

        assert!(cx.debug_bounds(TOAST).is_some());

        settle(STAYS + Duration::from_secs(1), cx);

        assert!(cx.debug_bounds(TOAST).is_none());
    }

    #[gpui::test]
    fn a_toast_with_a_gesture_stays_until_closed(cx: &mut TestAppContext) {
        let cx = host(cx);

        cx.update(|window, cx| {
            Toast::new(CalloutTone::Warn, "The tunnel dropped", "Close")
                .action("Reconnect", |_, _| {})
                .show(window, cx)
        });
        settle(STAYS * 3, cx);

        assert!(cx.debug_bounds(TOAST).is_some());

        cx.update(|window, cx| {
            let toasts = Toasts::of(window, cx);
            let id = toasts.read(cx).next;

            toasts.update(cx, |toasts, cx| toasts.dismiss(id, cx));
        });
        settle(Duration::from_secs(1), cx);

        assert!(cx.debug_bounds(TOAST).is_none());
    }
}
