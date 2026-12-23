use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div};
use ui::scale::u;
use ui::{ActiveTheme, Dragged, Panel, Place, Reorderable, Section, TypeExt, Welcome};

use super::{Gallery, row, slot};
use crate::order::{moved, neighbour};

pub(super) const ROWS: [&str; 5] = ["Dashboard", "Services", "Files", "Backups", "Kept in place"];
const REFUSES: &str = "Kept in place";

impl Gallery {
    fn put(&mut self, item: &SharedString, beside: &SharedString, after: bool) {
        self.rows = moved(&self.rows, item, beside, after);
    }

    fn reorderable(
        &self,
        name: &SharedString,
        horizontal: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let list = if horizontal {
            "gallery-tabs"
        } else {
            "gallery-rows"
        };
        let refuses = name.as_ref() == REFUSES;
        let (dropped, stepped) = (name.clone(), name.clone());
        let (dropper, stepper) = (cx.entity().downgrade(), cx.entity().downgrade());
        let held = div()
            .px_3()
            .py_2()
            .rounded(u(ui::tokens::RADIUS_SM))
            .border_1()
            .border_color(colors.line)
            .text_control()
            .text_color(if refuses { colors.ink_3 } else { colors.ink })
            .child(name.clone());
        let row = Reorderable::new(
            SharedString::from(format!("{list}-{name}")),
            Dragged::new(list, name.clone(), name.clone()),
            held,
        )
        .fixed(refuses)
        .welcomes(move |dragged, _| match (dragged.list == list, refuses) {
            (false, _) => Welcome::Ignored,
            (true, false) => Welcome::Taken,
            (true, true) => Welcome::Refused(Some("Nothing lands on this row.".into())),
        })
        .on_step(move |by, _, cx| {
            stepper
                .update(cx, |gallery, cx| {
                    if let Some(beside) = neighbour(&gallery.rows, &stepped, by).cloned() {
                        gallery.put(&stepped, &beside, by > 0);
                    }
                    cx.notify();
                })
                .ok();
        })
        .on_drop(move |dragged, place: Place, _, cx| {
            dropper
                .update(cx, |gallery, cx| {
                    gallery.put(&dragged.key, &dropped, place.is_after());
                    cx.notify();
                })
                .ok();
        });

        if horizontal {
            row.horizontal().into_any_element()
        } else {
            row.into_any_element()
        }
    }

    pub(super) fn lists(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<AnyElement> = self
            .rows
            .iter()
            .map(|name| self.reorderable(name, false, cx))
            .collect();
        let tabs: Vec<AnyElement> = self
            .rows
            .iter()
            .map(|name| self.reorderable(name, true, cx))
            .collect();

        Section::new("Reorderable")
            .child(
                Panel::new()
                    .gap_3()
                    .child(
                        row("rows", cx).child(
                            slot()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .max_w(u(320.))
                                .children(rows),
                        ),
                    )
                    .child(row("tabs", cx).child(slot().flex().flex_wrap().gap_1().children(tabs))),
            )
            .into_any_element()
    }
}
