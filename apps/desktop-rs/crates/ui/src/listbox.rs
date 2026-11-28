use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Anchor, AnyElement, App, Bounds, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Pixels, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, anchored, canvas, deferred, div, point,
    prelude::FluentBuilder, px, svg,
};

use crate::focus::child_id;
use crate::icon::IconName;
use crate::label::Label;
use crate::popover::vertical_side;
use crate::scale::{on, u};
use crate::theme::ActiveTheme;
use crate::tokens::{RADIUS_MD, RADIUS_SM};
use crate::typography::TypeExt;
use crate::virtual_list::VirtualList;

const ROW: f32 = 32.;
const VISIBLE_ROWS: usize = 8;
const PADDING: f32 = 4.;
const GAP: f32 = 4.;

pub(crate) type Pick = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// What a floating list remembers between frames: whether it shows, the row the keyboard is on, its scroll.
pub(crate) struct Popup {
    pub(crate) open: bool,
    pub(crate) highlighted: usize,
    scroll: UniformListScrollHandle,
    anchor: Rc<Cell<Bounds<Pixels>>>,
}

impl Popup {
    pub(crate) fn of(id: &ElementId, window: &mut Window, cx: &mut App) -> Entity<Self> {
        window.use_keyed_state(child_id(id, "popup"), cx, |_, _| Self {
            open: false,
            highlighted: 0,
            scroll: UniformListScrollHandle::new(),
            anchor: Rc::default(),
        })
    }
}

pub(crate) fn set_open(popup: &Entity<Popup>, open: bool, highlighted: usize, cx: &mut App) {
    popup.update(cx, |popup, cx| {
        popup.open = open;
        popup.highlighted = highlighted;
        popup
            .scroll
            .scroll_to_item(highlighted, ScrollStrategy::Nearest);
        cx.notify();
    });
}

/// A line of a floating list: a choice, or the caption of the group of choices under it.
#[derive(Clone)]
pub(crate) enum Row {
    Caption(SharedString),
    Choice(SharedString, SharedString),
}

impl Row {
    pub(crate) fn value(&self) -> Option<&SharedString> {
        match self {
            Self::Caption(_) => None,
            Self::Choice(value, _) => Some(value),
        }
    }
}

/// The first choice at or after `from` going `by`, captions passed over, staying put at either end.
pub(crate) fn landing(rows: &[Row], from: usize, by: isize) -> usize {
    let mut at = from as isize + by;

    while at >= 0 && (at as usize) < rows.len() {
        if rows[at as usize].value().is_some() {
            return at as usize;
        }
        at += by;
    }

    from
}

/// The first choice of the list, past any opening caption.
pub(crate) fn first_choice(rows: &[Row]) -> usize {
    rows.iter()
        .position(|row| row.value().is_some())
        .unwrap_or_default()
}

pub(crate) fn walk(popup: &Entity<Popup>, by: isize, rows: &[Row], cx: &mut App) {
    if rows.is_empty() {
        return;
    }

    let highlighted = landing(rows, popup.read(cx).highlighted, by);

    set_open(popup, true, highlighted, cx);
}

/// A zero-size probe that records where the field sits, so the list opens as wide as it.
pub(crate) fn anchor_probe(popup: &Entity<Popup>, cx: &App) -> AnyElement {
    let anchor = popup.read(cx).anchor.clone();

    canvas(move |bounds, _, _| anchor.set(bounds), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
}

/// The floating, virtualised list of a Select or a Combobox: hover and the keyboard share one highlight.
pub(crate) fn listbox(
    id: &ElementId,
    items: Rc<Vec<Row>>,
    chosen: Option<SharedString>,
    popup: &Entity<Popup>,
    pick: Pick,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme().clone();
    let colors = theme.colors;
    let held = popup.read(cx);
    let highlighted = held.highlighted;
    let field = held.anchor.get();
    let width = field.size.width.max(on(160., window));
    let scroll = held.scroll.clone();
    let count = items.len();
    let rows_height = ROW * count.min(VISIBLE_ROWS) as f32;
    let height = u(rows_height);
    let margin = on(8., window);
    let gap = on(GAP, window);
    let card = on(rows_height + 2. * PADDING, window) + px(1.) * 2.;
    let above = vertical_side(
        Anchor::TopLeft,
        field,
        card,
        gap,
        window.viewport_size().height,
        margin,
    ) == Anchor::BottomLeft;
    let (corner, at) = if above {
        (Anchor::BottomLeft, field.origin - point(px(0.), gap))
    } else {
        (Anchor::TopLeft, field.bottom_left() + point(px(0.), gap))
    };
    let closer = popup.clone();
    let hover = popup.clone();
    let list_id = child_id(id, "list");

    let rows = VirtualList::new(child_id(id, "rows"), count, move |range, _, _| {
        range
            .map(|index| {
                let (value, label) = match items[index].clone() {
                    Row::Choice(value, label) => (value, label),
                    Row::Caption(caption) => {
                        return div()
                            .h(u(ROW))
                            .flex()
                            .items_end()
                            .px(u(10.))
                            .pb_1()
                            .child(Label::new(caption))
                            .into_any_element();
                    }
                };
                let picked = chosen.as_ref() == Some(&value);
                let pick = pick.clone();
                let hover = hover.clone();

                div()
                    .id(ElementId::from((list_id.clone(), value)))
                    .debug_selector(move || format!("{LISTBOX}-row-{index}"))
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(u(ROW))
                    .rounded(u(RADIUS_SM))
                    .px(u(10.))
                    .text_control()
                    .text_color(colors.ink_2)
                    .when(index == highlighted, |row| {
                        row.bg(colors.raised).text_color(colors.ink)
                    })
                    .on_mouse_move(move |_, _, cx| {
                        if hover.read(cx).highlighted != index {
                            hover.update(cx, |popup, cx| {
                                popup.highlighted = index;
                                cx.notify();
                            });
                        }
                    })
                    .on_click(move |_, window, cx| pick(index, window, cx))
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .when(picked, |row| {
                        row.child(
                            svg()
                                .debug_selector(|| CHECK.into())
                                .path(IconName::Check.path())
                                .size(u(13.))
                                .flex_none()
                                .text_color(colors.ink),
                        )
                    })
                    .into_any_element()
            })
            .collect()
    })
    .scroll(&scroll);

    deferred(
        anchored()
            .anchor(corner)
            .position(at)
            .snap_to_window_with_margin(margin)
            .child(
                div()
                    .id(child_id(id, "listbox"))
                    .debug_selector(|| LISTBOX.into())
                    .occlude()
                    .w(width)
                    .rounded(u(RADIUS_MD))
                    .border_1()
                    .border_color(colors.line)
                    .bg(colors.surface)
                    .shadow(theme.overlay.clone())
                    .p(u(PADDING))
                    .font_ui()
                    .on_mouse_down_out(move |_, _, cx| {
                        let highlighted = closer.read(cx).highlighted;

                        set_open(&closer, false, highlighted, cx);
                    })
                    .child(div().h(height).child(rows)),
            ),
    )
    .with_priority(1)
    .into_any_element()
}

pub(crate) const LISTBOX: &str = "listbox";
pub(crate) const CHECK: &str = "listbox-check";
