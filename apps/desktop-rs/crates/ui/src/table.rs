use std::ops::Range;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, CursorStyle, Div, ElementId, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Transformation,
    Window, div, prelude::FluentBuilder, radians, svg,
};

use crate::focus::{child_id, ring};
use crate::icon::IconName;
use crate::label::Label;
use crate::scale::u;
use crate::theme::ActiveTheme;
use crate::tokens::RADIUS_MD;
use crate::typography::TypeExt;
use crate::virtual_list::VirtualList;

const ROW: f32 = 40.;

type Cells = Rc<dyn Fn(usize, &mut Window, &mut App) -> Vec<AnyElement>>;
type OnSort = Rc<dyn Fn(Sort, &mut Window, &mut App)>;
type OnRow = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Ascending,
    Descending,
}

/// The column a table is ordered by, and which way; the caller orders its rows by it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sort {
    pub column: SharedString,
    pub direction: Direction,
}

impl Sort {
    /// What a press on `column`'s heading asks for: the other way round on the same column, else ascending.
    pub fn after_press(current: Option<&Sort>, column: &SharedString) -> Sort {
        let direction = match current {
            Some(sort) if &sort.column == column && sort.direction == Direction::Ascending => {
                Direction::Descending
            }
            _ => Direction::Ascending,
        };

        Sort {
            column: column.clone(),
            direction,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Width {
    Fixed(f32),
    Fill,
}

/// One column: its heading, how wide, whether it reads as data and can order the rows.
#[derive(Clone)]
pub struct Column {
    key: SharedString,
    title: SharedString,
    width: Width,
    end: bool,
    sortable: bool,
}

impl Column {
    pub fn new(key: impl Into<SharedString>, title: impl Into<SharedString>, width: Width) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            width,
            end: false,
            sortable: false,
        }
    }

    /// Set against the right edge, as figures are.
    pub fn end(mut self) -> Self {
        self.end = true;
        self
    }

    pub fn sortable(mut self) -> Self {
        self.sortable = true;
        self
    }
}

fn cell(column: &Column) -> Div {
    div()
        .flex()
        .items_center()
        .min_w_0()
        .px_3()
        .map(|cell| match column.width {
            Width::Fixed(width) => cell.w(u(width)).flex_none(),
            Width::Fill => cell.flex_1(),
        })
        .when(column.end, |cell| cell.justify_end())
}

/// Rows of one height under a heading line, only those on screen built; the headings order them.
#[derive(IntoElement)]
pub struct Table {
    id: ElementId,
    label: SharedString,
    columns: Rc<Vec<Column>>,
    count: usize,
    cells: Cells,
    sort: Option<Sort>,
    on_sort: Option<OnSort>,
    on_row: Option<OnRow>,
    height: f32,
}

impl Table {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        columns: Vec<Column>,
        count: usize,
        cells: impl Fn(usize, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            columns: Rc::new(columns),
            count,
            cells: Rc::new(cells),
            sort: None,
            on_sort: None,
            on_row: None,
            height: ROW * 8.,
        }
    }

    pub fn sort(mut self, sort: Option<Sort>) -> Self {
        self.sort = sort;
        self
    }

    pub fn on_sort(mut self, handler: impl Fn(Sort, &mut Window, &mut App) + 'static) -> Self {
        self.on_sort = Some(Rc::new(handler));
        self
    }

    pub fn on_row(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_row = Some(Rc::new(handler));
        self
    }

    /// The room the rows get under the headings; past it they scroll.
    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }
}

impl RenderOnce for Table {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors;

        let headings: Vec<AnyElement> = self
            .columns
            .iter()
            .enumerate()
            .map(|(index, column)| {
                let order = self
                    .sort
                    .as_ref()
                    .filter(|sort| sort.column == column.key)
                    .map(|sort| sort.direction);
                let title = Label::new(column.title.clone());
                let heading = cell(column).debug_selector(move || format!("{HEADING}-{index}"));

                match (column.sortable, &self.on_sort) {
                    (true, Some(on_sort)) => {
                        let on_sort = on_sort.clone();
                        let current = self.sort.clone();
                        let key = column.key.clone();

                        heading
                            .child(
                                gpui_base::Button::new(ElementId::from((
                                    child_id(&self.id, "sort"),
                                    column.key.clone(),
                                )))
                                .accessibility_label(column.title.clone())
                                .flex()
                                .items_center()
                                .gap_1()
                                .mx(u(-6.))
                                .px(u(6.))
                                .py_1()
                                .rounded(u(4.))
                                .cursor(CursorStyle::PointingHand)
                                .hover(|style| style.bg(colors.raised))
                                .focus_visible(|style| style.shadow(ring(&theme)))
                                .on_click(move |_: &ClickEvent, window, cx| {
                                    on_sort(Sort::after_press(current.as_ref(), &key), window, cx)
                                })
                                .child(title)
                                .child(
                                    svg()
                                        .path(IconName::ChevronDown.path())
                                        .size(u(12.))
                                        .text_color(if order.is_some() {
                                            colors.ink
                                        } else {
                                            colors.ink_4
                                        })
                                        .when(order == Some(Direction::Ascending), |chevron| {
                                            chevron.with_transformation(Transformation::rotate(
                                                radians(std::f32::consts::PI),
                                            ))
                                        }),
                                ),
                            )
                            .into_any_element()
                    }
                    _ => heading.child(title).into_any_element(),
                }
            })
            .collect();

        let columns = self.columns.clone();
        let cells = self.cells.clone();
        let on_row = self.on_row.clone();
        let row_id = child_id(&self.id, "row");

        let rows = VirtualList::new(
            child_id(&self.id, "rows"),
            self.count,
            move |range: Range<usize>, window, cx| {
                range
                    .map(|index| {
                        let values = cells(index, window, cx);
                        let pick = on_row.clone();

                        div()
                            .id(ElementId::NamedInteger(
                                row_id.to_string().into(),
                                index as u64,
                            ))
                            .flex()
                            .items_center()
                            .w_full()
                            .h(u(ROW))
                            .border_b_1()
                            .border_color(colors.line)
                            .text_control()
                            .text_color(colors.ink)
                            .hover(|style| style.bg(colors.raised))
                            .when_some(pick, |row, pick| {
                                row.cursor(CursorStyle::PointingHand)
                                    .on_click(move |_, window, cx| pick(index, window, cx))
                            })
                            .children(
                                columns
                                    .iter()
                                    .zip(values)
                                    .map(|(column, value)| cell(column).truncate().child(value)),
                            )
                            .into_any_element()
                    })
                    .collect()
            },
        );

        div()
            .id(self.id)
            .aria_label(self.label)
            .debug_selector(|| TABLE.into())
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(u(RADIUS_MD))
            .border_1()
            .border_color(colors.line)
            .bg(colors.surface)
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(u(36.))
                    .border_b_1()
                    .border_color(colors.line)
                    .bg(colors.sunken)
                    .children(headings),
            )
            .child(div().h(u(self.height)).child(rows))
    }
}

pub(crate) const TABLE: &str = "table";
pub(crate) const HEADING: &str = "table-heading";

#[cfg(test)]
mod tests {
    use gpui::{Context, Entity, Modifiers, Render, TestAppContext, VisualTestContext, point, px};

    use super::*;
    use crate::testing::{press, rooted};

    #[test]
    fn a_heading_press_orders_then_reverses() {
        let name = SharedString::from("name");
        let size = SharedString::from("size");
        let first = Sort::after_press(None, &name);
        let second = Sort::after_press(Some(&first), &name);
        let third = Sort::after_press(Some(&second), &name);

        assert_eq!(first.direction, Direction::Ascending);
        assert_eq!(second.direction, Direction::Descending);
        assert_eq!(third.direction, Direction::Ascending);
        assert_eq!(Sort::after_press(Some(&second), &size).column, size);
    }

    struct Host {
        sort: Option<Sort>,
        built: std::rc::Rc<std::cell::Cell<usize>>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let host = cx.entity().downgrade();
            let built = self.built.clone();

            div().size_full().child(
                Table::new(
                    "images",
                    "Images",
                    vec![
                        Column::new("name", "Name", Width::Fill).sortable(),
                        Column::new("size", "Size", Width::Fixed(96.)).end(),
                    ],
                    100_000,
                    move |index, _, _| {
                        built.set(built.get() + 1);
                        vec![
                            format!("image-{index}").into_any_element(),
                            format!("{index} MB").into_any_element(),
                        ]
                    },
                )
                .sort(self.sort.clone())
                .on_sort(move |sort, _, cx| {
                    host.update(cx, |host, cx| {
                        host.sort = Some(sort);
                        cx.notify();
                    })
                    .ok();
                }),
            )
        }
    }

    fn host(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        rooted(cx, |_, _| Host {
            sort: None,
            built: std::rc::Rc::default(),
        })
    }

    #[gpui::test]
    fn only_the_rows_on_screen_are_built(cx: &mut TestAppContext) {
        let (host, cx) = host(cx);
        let built = host.read_with(cx, |host, _| host.built.get());

        assert!(built > 0 && built < 50, "{built} rows built of 100 000");
    }

    #[gpui::test]
    fn a_press_on_a_heading_orders_the_rows(cx: &mut TestAppContext) {
        let (host, cx) = host(cx);

        cx.simulate_click(point(px(30.), px(18.)), Modifiers::none());
        cx.run_until_parked();

        assert_eq!(
            host.read_with(cx, |host, _| host.sort.clone())
                .map(|sort| sort.direction),
            Some(Direction::Ascending)
        );

        press("enter", cx);

        assert_eq!(
            host.read_with(cx, |host, _| host.sort.clone())
                .map(|sort| sort.direction),
            Some(Direction::Descending)
        );
    }
}
