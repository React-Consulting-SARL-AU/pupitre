use std::rc::Rc;

use gpui::{AnyElement, App, Axis, ElementId, IntoElement, RenderOnce, Window};
use ui::{ContextMenu, IconName, MenuItem, step_chord};

use crate::i18n::t;

const UP: &str = "up";
const DOWN: &str = "down";

type Step = Rc<dyn Fn(isize, &mut App)>;
type Pick = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// "Move up" and "Move down", off at the end of the list.
pub fn step_items(can_rise: bool, can_sink: bool, cx: &App) -> [MenuItem; 2] {
    let words = &t(cx).shell;

    [
        MenuItem::new(UP, words.sidebar_move_up)
            .icon(IconName::ArrowUp)
            .detail(step_chord(-1, Axis::Vertical))
            .disabled(!can_rise),
        MenuItem::new(DOWN, words.sidebar_move_down)
            .icon(IconName::ArrowDown)
            .detail(step_chord(1, Axis::Vertical))
            .disabled(!can_sink),
    ]
}

/// The right-click menu of a sidebar row: what a drag does, and the row's own gestures.
#[derive(IntoElement)]
pub struct RowMenu {
    id: ElementId,
    row: AnyElement,
    items: Vec<MenuItem>,
    on_step: Option<Step>,
    on_pick: Option<Pick>,
}

impl RowMenu {
    pub fn new(id: impl Into<ElementId>, row: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            row: row.into_any_element(),
            items: Vec::new(),
            on_step: None,
            on_pick: None,
        }
    }

    pub fn item(mut self, item: MenuItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn on_step(mut self, handler: impl Fn(isize, &mut App) + 'static) -> Self {
        self.on_step = Some(Rc::new(handler));
        self
    }

    pub fn on_pick(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for RowMenu {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (step, pick) = (self.on_step, self.on_pick);

        self.items
            .into_iter()
            .fold(ContextMenu::new(self.id, self.row), ContextMenu::item)
            .on_pick(move |gesture, window, cx| {
                let by = match gesture.as_ref() {
                    UP => -1,
                    DOWN => 1,
                    other => {
                        if let Some(pick) = &pick {
                            pick(other, window, cx);
                        }

                        return;
                    }
                };

                if let Some(step) = &step {
                    step(by, cx);
                }
            })
    }
}
