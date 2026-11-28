use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, CursorStyle, ElementId, Entity, Focusable, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, div, prelude::FluentBuilder, svg,
};
use gpui_base::input::{Enter, Escape, InputState, MoveDown, MoveUp};

use crate::combobox::matching;
use crate::dialog::{backdrop, modal};
use crate::focus::child_id;
use crate::icon::IconName;
use crate::kbd::Kbd;
use crate::popover::floating_card;
use crate::scale::u;
use crate::text_field::editor_style;
use crate::theme::ActiveTheme;
use crate::tokens::RADIUS_SM;
use crate::typography::TypeExt;
use crate::virtual_list::VirtualList;

const ROW: f32 = 36.;
const VISIBLE_ROWS: usize = 9;
const WIDTH: f32 = 560.;

type Pick = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;
type Close = Rc<dyn Fn(&mut Window, &mut App)>;
type Run = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// A gesture the palette offers: what it reports when run, its words, and its shortcut if it has one.
#[derive(Clone)]
pub struct Command {
    value: SharedString,
    label: SharedString,
    icon: Option<IconName>,
    shortcut: Option<SharedString>,
}

impl Command {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            icon: None,
            shortcut: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }
}

struct Walk {
    highlighted: Cell<usize>,
    scroll: UniformListScrollHandle,
    seen: std::cell::RefCell<SharedString>,
}

/// A field over a list of gestures: what is typed keeps the gestures whose words hold it, Enter runs one.
#[derive(IntoElement)]
pub struct CommandPalette {
    id: ElementId,
    label: SharedString,
    open: bool,
    query: Entity<InputState>,
    commands: Vec<Command>,
    on_pick: Option<Pick>,
    on_close: Option<Close>,
}

impl CommandPalette {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        open: bool,
        query: &Entity<InputState>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            open,
            query: query.clone(),
            commands: Vec::new(),
            on_pick: None,
            on_close: None,
        }
    }

    pub fn command(mut self, command: Command) -> Self {
        self.commands.push(command);
        self
    }

    pub fn on_pick(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }

    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for CommandPalette {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let input = self.query.focus_handle(cx);
        let modal = modal(&self.id, self.open, Some(input), window, cx);

        if !self.open {
            return div().into_any_element();
        }

        let theme = cx.theme().clone();
        let colors = theme.colors;
        let walk = window
            .use_keyed_state(child_id(&self.id, "walk"), cx, |_, _| {
                Rc::new(Walk {
                    highlighted: Cell::new(0),
                    scroll: UniformListScrollHandle::new(),
                    seen: Default::default(),
                })
            })
            .read(cx)
            .clone();
        let typed = self.query.read(cx).value();

        if walk.seen.replace(typed.clone()) != typed {
            walk.highlighted.set(0);
        }

        self.query
            .update(cx, |query, _| query.set_editor_style(editor_style(&theme)));

        let labels: Vec<(SharedString, SharedString)> = self
            .commands
            .iter()
            .map(|command| (command.value.clone(), command.label.clone()))
            .collect();
        let shown: Rc<Vec<Command>> = Rc::new(
            matching(&labels, &typed, None)
                .into_iter()
                .filter_map(|(value, _)| {
                    self.commands
                        .iter()
                        .find(|command| command.value == value)
                        .cloned()
                })
                .collect(),
        );
        let count = shown.len();
        let highlighted = walk.highlighted.get().min(count.saturating_sub(1));

        let close: Close = self.on_close.clone().unwrap_or_else(|| Rc::new(|_, _| {}));
        let pick: Run = Rc::new({
            let (shown, on_pick, close) = (shown.clone(), self.on_pick.clone(), close.clone());

            move |index, window, cx| {
                let Some(command) = shown.get(index) else {
                    return;
                };

                close(window, cx);
                if let Some(on_pick) = &on_pick {
                    on_pick(&command.value, window, cx);
                }
            }
        });

        let stepper = |by: isize| {
            let walk = walk.clone();

            move |cx: &mut App| {
                if count == 0 {
                    return;
                }

                let next = (walk.highlighted.get() as isize + by).clamp(0, count as isize - 1);

                walk.highlighted.set(next as usize);
                walk.scroll
                    .scroll_to_item(next as usize, ScrollStrategy::Nearest);
                cx.refresh_windows();
            }
        };
        let (up, down) = (stepper(-1), stepper(1));
        let (run, escape) = (pick.clone(), close.clone());

        let rows = {
            let (shown, pick, hover) = (shown.clone(), pick.clone(), walk.clone());
            let row_id = child_id(&self.id, "command");

            VirtualList::new(child_id(&self.id, "rows"), count, move |range, _, cx| {
                let colors = cx.theme().colors;

                range
                    .map(|index| {
                        let command = &shown[index];
                        let (pick, hover) = (pick.clone(), hover.clone());

                        div()
                            .id(ElementId::NamedInteger(
                                row_id.to_string().into(),
                                index as u64,
                            ))
                            .debug_selector(move || format!("{PALETTE}-row-{index}"))
                            .flex()
                            .items_center()
                            .gap_2()
                            .h(u(ROW))
                            .px_3()
                            .rounded(u(RADIUS_SM))
                            .text_control()
                            .text_color(colors.ink_2)
                            .cursor(CursorStyle::PointingHand)
                            .when(index == highlighted, |row| {
                                row.bg(colors.raised).text_color(colors.ink)
                            })
                            .on_mouse_move(move |_, _, cx| {
                                if hover.highlighted.replace(index) != index {
                                    cx.refresh_windows();
                                }
                            })
                            .on_click(move |_, window, cx| pick(index, window, cx))
                            .when_some(command.icon, |row, icon| {
                                row.child(
                                    svg()
                                        .path(icon.path())
                                        .size(u(14.))
                                        .flex_none()
                                        .text_color(colors.ink_3),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(command.label.clone()),
                            )
                            .when_some(command.shortcut.clone(), |row, shortcut| {
                                row.child(Kbd::new(shortcut))
                            })
                            .into_any_element()
                    })
                    .collect()
            })
            .scroll(&walk.scroll)
        };

        let surface = floating_card(&theme)
            .shadow(theme.overlay.clone())
            .debug_selector(|| PALETTE.into())
            .track_focus(&modal.surface)
            .occlude()
            .w(u(WIDTH))
            .flex()
            .flex_col()
            .font_ui()
            .capture_action(move |_: &MoveUp, _, cx| up(cx))
            .capture_action(move |_: &MoveDown, _, cx| down(cx))
            .capture_action(move |_: &Enter, window, cx| {
                run(
                    walk.highlighted.get().min(count.saturating_sub(1)),
                    window,
                    cx,
                )
            })
            .capture_action(move |_: &Escape, window, cx| escape(window, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(colors.line)
                    .text_body()
                    .text_color(colors.ink)
                    .child(
                        svg()
                            .path(IconName::ChevronRight.path())
                            .size(u(14.))
                            .text_color(colors.ink_3),
                    )
                    .child(div().flex_1().child(gpui_base::Input::new(&self.query))),
            )
            .when(count > 0, |surface| {
                surface.child(
                    div()
                        .p_1()
                        .h(u(ROW * count.min(VISIBLE_ROWS) as f32 + 8.))
                        .child(rows),
                )
            });

        let closer = close.clone();

        gpui_base::Dialog::new(cx)
            .focus_handle(modal.trap.clone())
            .accessibility_label(self.label)
            .close_on_escape(false)
            .on_open_change(move |open, _, window, cx| {
                if !open {
                    closer(window, cx);
                }
            })
            .items_start()
            .pt(u(96.))
            .backdrop(backdrop(cx))
            .popup(surface)
            .into_any_element()
    }
}

pub(crate) const PALETTE: &str = "palette";

#[cfg(test)]
mod tests {
    use gpui::{AppContext, Context, Render, TestAppContext, VisualTestContext};

    use super::*;
    use crate::testing::{press, rooted};

    struct Host {
        open: bool,
        query: Entity<InputState>,
        ran: Vec<String>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let (picker, closer) = (cx.entity().downgrade(), cx.entity().downgrade());

            div().size_full().child(
                CommandPalette::new("palette", "Commands", self.open, &self.query)
                    .command(Command::new("restart", "Restart the project").shortcut("⌘R"))
                    .command(Command::new("pull", "Pull the latest commits"))
                    .command(Command::new("logs", "Clear the logs").icon(IconName::Eraser))
                    .on_pick(move |value, _, cx| {
                        let value = value.to_string();

                        picker
                            .update(cx, |host, cx| {
                                host.ran.push(value);
                                cx.notify();
                            })
                            .ok();
                    })
                    .on_close(move |_, cx| {
                        closer
                            .update(cx, |host, cx| {
                                host.open = false;
                                cx.notify();
                            })
                            .ok();
                    }),
            )
        }
    }

    fn opened(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        let (host, cx) = rooted(cx, |window, cx| Host {
            open: true,
            query: cx.new(|cx| InputState::new(window, cx)),
            ran: Vec::new(),
        });

        cx.run_until_parked();
        assert!(cx.debug_bounds(PALETTE).is_some());
        (host, cx)
    }

    fn ran(host: &Entity<Host>, cx: &mut VisualTestContext) -> Vec<String> {
        host.read_with(cx, |host, _| host.ran.clone())
    }

    #[gpui::test]
    fn typing_narrows_the_commands_and_enter_runs_the_first(cx: &mut TestAppContext) {
        let (host, cx) = opened(cx);

        cx.simulate_input("logs");
        press("enter", cx);

        assert_eq!(ran(&host, cx), ["logs"]);
        assert!(cx.debug_bounds(PALETTE).is_none());
    }

    #[gpui::test]
    fn the_arrows_walk_the_commands(cx: &mut TestAppContext) {
        let (host, cx) = opened(cx);

        press("down", cx);
        press("down", cx);
        press("up", cx);
        press("enter", cx);

        assert_eq!(ran(&host, cx), ["pull"]);
    }

    #[gpui::test]
    fn escape_closes_without_running(cx: &mut TestAppContext) {
        let (host, cx) = opened(cx);

        press("escape", cx);

        assert!(ran(&host, cx).is_empty());
        assert!(cx.debug_bounds(PALETTE).is_none());
    }
}
