use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    App, ElementId, Entity, Focusable, InteractiveElement, IntoElement, MouseButton, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, svg,
};
use gpui_base::input::{Enter, Escape, InputState, MoveDown, MoveUp};

use crate::focus::{Look, child_id};
use crate::icon::IconName;
use crate::listbox::{Pick, Popup, Row, anchor_probe, listbox, set_open, walk};
use crate::scale::u;
use crate::text_field::{FieldText, editor_style, field_frame};
use crate::theme::ActiveTheme;

type Change = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;
type Options = Rc<Vec<Row>>;

/// A choice found by typing: the list under the field keeps the options whose name holds what is typed.
#[derive(IntoElement)]
pub struct Combobox {
    id: ElementId,
    label: SharedString,
    query: Entity<InputState>,
    value: Option<SharedString>,
    options: Vec<(SharedString, SharedString)>,
    text: FieldText,
    wrong: bool,
    disabled: bool,
    look: Look,
    on_change: Option<Change>,
}

impl Combobox {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        query: &Entity<InputState>,
        value: Option<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            query: query.clone(),
            value,
            options: Vec::new(),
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
        self.options.push((value.into(), label.into()));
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

/// Every option while the field shows the chosen name or nothing, else those whose name holds the text.
pub(crate) fn matching(
    options: &[(SharedString, SharedString)],
    query: &str,
    chosen: Option<&SharedString>,
) -> Vec<(SharedString, SharedString)> {
    let query = query.trim().to_lowercase();
    let showing_chosen = options
        .iter()
        .any(|(value, label)| Some(value) == chosen && label.to_lowercase() == query);

    if query.is_empty() || showing_chosen {
        return options.to_vec();
    }

    options
        .iter()
        .filter(|(_, label)| label.to_lowercase().contains(&query))
        .cloned()
        .collect()
}

#[derive(Clone, Copy)]
enum Steer {
    Up,
    Down,
    Pick,
    Close,
}

/// Runs before the text field hears the key; a key the list has no use for goes on to the field.
#[derive(Clone)]
struct Wheel {
    popup: Entity<Popup>,
    items: Options,
    pick: Pick,
}

impl Wheel {
    fn steer(&self, steer: Steer, window: &mut Window, cx: &mut App) {
        let open = self.popup.read(cx).open;
        let count = self.items.len();

        match steer {
            Steer::Up | Steer::Down if open => {
                let by = if matches!(steer, Steer::Down) { 1 } else { -1 };

                walk(&self.popup, by, &self.items, cx);
            }
            Steer::Up | Steer::Down => set_open(&self.popup, true, 0, cx),
            Steer::Pick if open && count > 0 => {
                let index = self.popup.read(cx).highlighted.min(count - 1);

                (self.pick)(index, window, cx);
            }
            Steer::Close if open => set_open(&self.popup, false, 0, cx),
            Steer::Pick | Steer::Close => cx.propagate(),
        }
    }
}

impl RenderOnce for Combobox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let popup = Popup::of(&self.id, window, cx);
        let focus = self.query.focus_handle(cx);
        let focused = self.look == Look::Focused || focus.contains_focused(window, cx);
        let typed = self.query.read(cx).value();
        let seen = window
            .use_keyed_state(child_id(&self.id, "seen"), cx, |_, _| {
                Rc::new(RefCell::new(typed.clone()))
            })
            .read(cx)
            .clone();
        let edited = *seen.borrow() != typed;
        let items: Options = Rc::new(
            matching(&self.options, &typed, self.value.as_ref())
                .into_iter()
                .map(|(value, label)| Row::Choice(value, label))
                .collect(),
        );
        let disabled = self.disabled;

        seen.replace(typed.clone());
        // Typing, pasting and IME all land as a new text, whatever key or none brought it.
        if edited && focused {
            let popup = popup.clone();

            window.defer(cx, move |_, cx| set_open(&popup, true, 0, cx));
        }

        let open = (popup.read(cx).open || edited) && focused && !items.is_empty();

        self.query.update(cx, |query, cx| {
            query.set_editor_style(editor_style(&theme));
            query.set_disabled(disabled, cx);
        });

        let pick: Pick = Rc::new({
            let (popup, query, items, change, seen) = (
                popup.clone(),
                self.query.clone(),
                items.clone(),
                self.on_change.clone(),
                seen.clone(),
            );

            move |index, window, cx| {
                let Some(Row::Choice(value, label)) = items.get(index).cloned() else {
                    return;
                };

                set_open(&popup, false, 0, cx);
                seen.replace(label.clone());
                query.update(cx, |query, cx| query.set_value(label, window, cx));
                if let Some(change) = &change {
                    change(&value, window, cx);
                }
            }
        });
        let wheel = Wheel {
            popup: popup.clone(),
            items: items.clone(),
            pick: pick.clone(),
        };
        let wheels = [wheel.clone(), wheel.clone(), wheel.clone(), wheel];
        let opener = popup.clone();

        let list = open.then(|| {
            listbox(
                &self.id,
                items.clone(),
                self.value.clone(),
                &popup,
                pick,
                window,
                cx,
            )
        });

        let frame = field_frame(&colors, self.text, self.wrong, focused, disabled)
            .relative()
            .when(self.look == Look::Hover && !disabled, |frame| {
                frame.bg(colors.raised)
            })
            .child(anchor_probe(&popup, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(gpui_base::Input::new(&self.query)),
            )
            .child(
                svg()
                    .path(IconName::ChevronsUpDown.path())
                    .size(u(13.))
                    .flex_none()
                    .text_color(colors.ink_3),
            );

        gpui_base::Combobox::new(self.id.clone())
            .open(open)
            .disabled(disabled)
            .w_full()
            .when(disabled, |combobox| combobox.opacity(0.6))
            .child(
                div()
                    .id(child_id(&self.id, "frame"))
                    .w_full()
                    .when(!disabled, |frame| {
                        let [up, down, pick, close] = wheels;

                        frame
                            .capture_action(move |_: &MoveUp, window, cx| {
                                up.steer(Steer::Up, window, cx)
                            })
                            .capture_action(move |_: &MoveDown, window, cx| {
                                down.steer(Steer::Down, window, cx)
                            })
                            .capture_action(move |_: &Enter, window, cx| {
                                pick.steer(Steer::Pick, window, cx)
                            })
                            .capture_action(move |_: &Escape, window, cx| {
                                close.steer(Steer::Close, window, cx)
                            })
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                let open = !opener.read(cx).open;

                                set_open(&opener, open, 0, cx);
                            })
                    })
                    .aria_label(self.label)
                    .child(frame)
                    .children(list),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, Context, Render, TestAppContext, VisualTestContext};

    use super::*;
    use crate::listbox::LISTBOX;

    struct Host {
        query: Entity<InputState>,
        value: Option<SharedString>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let host = cx.entity().downgrade();

            div().w(u(240.)).child(
                Combobox::new("region", "Region", &self.query, self.value.clone())
                    .option("fra", "Frankfurt")
                    .option("par", "Paris")
                    .option("ams", "Amsterdam")
                    .option("waw", "Warsaw")
                    .on_change(move |next, _, cx| {
                        let next = next.clone();

                        host.update(cx, |host, cx| {
                            host.value = Some(next);
                            cx.notify();
                        })
                        .ok();
                    }),
            )
        }
    }

    fn focused(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        cx.update(crate::init);

        let (host, cx) = cx.add_window_view(|window, cx| Host {
            query: cx.new(|cx| InputState::new(window, cx)),
            value: None,
        });

        host.update_in(cx, |host, window, cx| {
            host.query.update(cx, |query, cx| query.focus(window, cx));
        });
        cx.run_until_parked();
        (host, cx)
    }

    fn value(host: &Entity<Host>, cx: &mut VisualTestContext) -> Option<String> {
        host.read_with(cx, |host, _| host.value.as_ref().map(ToString::to_string))
    }

    fn typed(host: &Entity<Host>, cx: &mut VisualTestContext) -> String {
        host.read_with(cx, |host, cx| host.query.read(cx).value().to_string())
    }

    #[test]
    fn typing_keeps_the_options_whose_name_holds_the_text() {
        let options = [
            ("fra".into(), "Frankfurt".into()),
            ("par".into(), "Paris".into()),
            ("ams".into(), "Amsterdam".into()),
        ];
        let chosen = SharedString::from("par");

        let names = |query: &str, chosen: Option<&SharedString>| {
            matching(&options, query, chosen)
                .into_iter()
                .map(|(value, _)| value.to_string())
                .collect::<Vec<_>>()
        };

        assert_eq!(names("AM", None), ["ams"]);
        assert_eq!(names("", None), ["fra", "par", "ams"]);
        assert_eq!(names("paris", Some(&chosen)), ["fra", "par", "ams"]);
        assert!(names("lisbon", None).is_empty());
    }

    #[gpui::test]
    fn typing_filters_and_enter_picks_the_first_match(cx: &mut TestAppContext) {
        let (host, cx) = focused(cx);

        cx.simulate_input("ar");
        assert!(cx.debug_bounds(LISTBOX).is_some());

        cx.simulate_keystrokes("down enter");

        assert_eq!(value(&host, cx).as_deref(), Some("waw"));
        assert_eq!(typed(&host, cx), "Warsaw");
        assert!(cx.debug_bounds(LISTBOX).is_none());
    }

    #[gpui::test]
    fn escape_closes_the_list_and_keeps_the_text(cx: &mut TestAppContext) {
        let (host, cx) = focused(cx);

        cx.simulate_input("pa");
        cx.simulate_keystrokes("escape");

        assert!(cx.debug_bounds(LISTBOX).is_none());
        assert_eq!(typed(&host, cx), "pa");
        assert_eq!(value(&host, cx), None);
    }

    #[gpui::test]
    fn the_arrow_opens_the_whole_list(cx: &mut TestAppContext) {
        let (host, cx) = focused(cx);

        cx.simulate_keystrokes("down");
        assert!(cx.debug_bounds(LISTBOX).is_some());

        cx.simulate_keystrokes("down down enter");

        assert_eq!(value(&host, cx).as_deref(), Some("ams"));
    }
}
