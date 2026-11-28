use std::rc::Rc;

use gpui::{
    App, CursorStyle, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, svg,
};
use gpui_base::actions::{SelectDown, SelectUp};

use crate::focus::{Look, child_id};
use crate::icon::IconName;
use crate::listbox::{Pick, Popup, Row, anchor_probe, first_choice, listbox, set_open, walk};
use crate::scale::u;
use crate::text_field::{FieldText, field_frame};
use crate::theme::ActiveTheme;

type Change = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;

/// A controlled choice in a list that floats under the field; the keyboard walks it without leaving the trigger.
#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    label: SharedString,
    value: SharedString,
    options: Vec<Row>,
    placeholder: Option<SharedString>,
    text: FieldText,
    wrong: bool,
    disabled: bool,
    look: Look,
    on_change: Option<Change>,
}

impl Select {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            value: value.into(),
            options: Vec::new(),
            placeholder: None,
            text: FieldText::Prose,
            wrong: false,
            disabled: false,
            look: Look::Live,
            on_change: None,
        }
    }

    pub fn option(
        mut self,
        value: impl Into<SharedString>,
        label: impl Into<SharedString>,
    ) -> Self {
        self.options.push(Row::Choice(value.into(), label.into()));
        self
    }

    /// A caption over the options that follow it, as Base UI's option groups.
    pub fn group(mut self, caption: impl Into<SharedString>) -> Self {
        self.options.push(Row::Caption(caption.into()));
        self
    }

    /// What the field reads while its value names none of the options.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    pub fn text(mut self, text: FieldText) -> Self {
        self.text = text;
        self
    }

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

    pub fn on_change(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

/// The words the closed field reads, and whether they are the placeholder rather than a choice.
fn shown(
    options: &[Row],
    chosen: Option<usize>,
    placeholder: Option<SharedString>,
) -> (SharedString, bool) {
    let label = chosen.and_then(|index| match &options[index] {
        Row::Choice(_, label) => Some(label.clone()),
        Row::Caption(_) => None,
    });

    match (label, placeholder) {
        (Some(label), _) => (label, false),
        (None, Some(placeholder)) => (placeholder, true),
        (None, None) => (SharedString::default(), false),
    }
}

pub(crate) const SHOWN: &str = "select-shown";

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        let popup = Popup::of(&self.id, window, cx);
        let focus: FocusHandle = window
            .use_keyed_state(child_id(&self.id, "focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let open = popup.read(cx).open;
        let chosen = self
            .options
            .iter()
            .position(|row| row.value() == Some(&self.value));
        let start = chosen.unwrap_or_else(|| first_choice(&self.options));
        let (shown, placeholding) = shown(&self.options, chosen, self.placeholder);
        let shown_ink = if placeholding {
            colors.ink_4
        } else {
            colors.ink
        };
        let focused = self.look == Look::Focused || open || focus.is_focused(window);
        let options = Rc::new(self.options);

        let pick: Pick = Rc::new({
            let (popup, options, change) = (popup.clone(), options.clone(), self.on_change.clone());

            move |index, window, cx| {
                let Some(value) = options.get(index).and_then(Row::value) else {
                    return;
                };

                set_open(&popup, false, index, cx);
                if let Some(change) = &change {
                    change(value, window, cx);
                }
            }
        });
        let opener = popup.clone();
        let confirm = (popup.clone(), pick.clone());
        let (up, down) = (
            (popup.clone(), options.clone()),
            (popup.clone(), options.clone()),
        );

        let trigger = field_frame(&colors, self.text, self.wrong, focused, self.disabled)
            .id(child_id(&self.id, "trigger"))
            .relative()
            .justify_between()
            .when(self.look == Look::Hover && !self.disabled, |trigger| {
                trigger.bg(colors.raised)
            })
            .when(!self.disabled, |trigger| {
                trigger
                    .cursor(CursorStyle::PointingHand)
                    .on_click(move |_, _, cx| {
                        let open = !opener.read(cx).open;

                        set_open(&opener, open, start, cx);
                    })
            })
            .child(anchor_probe(&popup, cx))
            .child(
                div()
                    .debug_selector(|| SHOWN.into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(shown_ink)
                    .child(shown),
            )
            .child(
                svg()
                    .path(IconName::ChevronsUpDown.path())
                    .size(u(13.))
                    .flex_none()
                    .text_color(colors.ink_3),
            );

        let list = open.then(|| {
            listbox(
                &self.id,
                options.clone(),
                Some(self.value.clone()),
                &popup,
                pick.clone(),
                window,
                cx,
            )
        });

        let select = gpui_base::Select::new(self.id.clone())
            .open(open)
            .disabled(self.disabled)
            .focus_handle(&focus)
            .accessibility_label(self.label)
            .accessibility_value(self.value.clone())
            .on_open_change(move |open, _, cx| set_open(&popup, open, start, cx))
            .on_confirm(move |window, cx| {
                let (popup, pick) = &confirm;
                let index = popup.read(cx).highlighted;

                pick(index, window, cx);
            })
            .w_full()
            .when(self.disabled, |select| select.opacity(0.6))
            .child(trigger)
            .children(list);

        // The base opens on the first arrow and lets it bubble; only an already open list walks.
        div()
            .w_full()
            .when(open, |frame| {
                frame
                    .on_action(move |_: &SelectUp, _, cx| walk(&up.0, -1, &up.1, cx))
                    .on_action(move |_: &SelectDown, _, cx| walk(&down.0, 1, &down.1, cx))
            })
            .child(select)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Context, Entity, Modifiers, Render, TestAppContext, VisualTestContext, point, px};

    use super::*;
    use crate::listbox::LISTBOX;

    struct Host {
        value: SharedString,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let host = cx.entity().downgrade();

            div().w(u(240.)).child(
                Select::new("runtime", "Runtime", self.value.clone())
                    .option("node", "Node")
                    .option("bun", "Bun")
                    .option("deno", "Deno")
                    .on_change(move |next, _, cx| {
                        let next = next.clone();

                        host.update(cx, |host, cx| {
                            host.value = next;
                            cx.notify();
                        })
                        .ok();
                    }),
            )
        }
    }

    fn open(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        cx.update(crate::init);

        let (host, cx) = cx.add_window_view(|_, _| Host {
            value: "node".into(),
        });

        cx.run_until_parked();
        cx.simulate_click(point(px(40.), px(18.)), Modifiers::none());
        cx.run_until_parked();

        assert!(cx.debug_bounds(LISTBOX).is_some(), "a press opens the list");
        (host, cx)
    }

    fn value(host: &Entity<Host>, cx: &mut VisualTestContext) -> String {
        host.read_with(cx, |host, _| host.value.to_string())
    }

    #[gpui::test]
    fn the_arrows_walk_the_open_list_and_enter_picks(cx: &mut TestAppContext) {
        let (host, cx) = open(cx);

        cx.simulate_keystrokes("down down enter");

        assert_eq!(value(&host, cx), "deno");
        assert!(cx.debug_bounds(LISTBOX).is_none());
    }

    #[test]
    fn an_empty_value_reads_the_placeholder_and_a_chosen_one_its_label() {
        let options = vec![
            Row::Caption("Europe".into()),
            Row::Choice("fsn1".into(), "Falkenstein".into()),
        ];
        let zone = Some(SharedString::from("Choose a zone"));

        assert_eq!(
            shown(&options, None, zone.clone()),
            ("Choose a zone".into(), true)
        );
        assert_eq!(
            shown(&options, Some(1), zone),
            ("Falkenstein".into(), false)
        );
        assert_eq!(
            shown(&options, None, None),
            (SharedString::default(), false)
        );
    }

    #[gpui::test]
    fn escape_closes_the_list_without_picking(cx: &mut TestAppContext) {
        let (host, cx) = open(cx);

        cx.simulate_keystrokes("down escape");

        assert_eq!(value(&host, cx), "node");
        assert!(cx.debug_bounds(LISTBOX).is_none());
    }

    #[gpui::test]
    fn a_press_on_a_line_picks_it(cx: &mut TestAppContext) {
        let (host, cx) = open(cx);
        let list = cx.debug_bounds(LISTBOX).unwrap_or_default();

        cx.simulate_click(
            list.origin + point(px(20.), px(4. + 32. + 16.)),
            Modifiers::none(),
        );
        cx.run_until_parked();

        assert_eq!(value(&host, cx), "bun");
    }
}
