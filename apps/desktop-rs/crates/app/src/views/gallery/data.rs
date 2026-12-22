use std::cmp::Ordering;

use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div};
use ui::scale::u;
use ui::{
    ActiveTheme, Column, Details, Direction, Inset, Kbd, Panel, Progress, Section, ServiceLogo,
    SkeletonCards, SkeletonLines, SkeletonRows, Sort, Table, Tone, TypeExt, Width,
};

use super::{Gallery, row};

const IMAGES: [(&str, u32); 8] = [
    ("postgres:17", 431),
    ("node:22-slim", 219),
    ("redis:7", 117),
    ("caddy:2", 49),
    ("mysql:8.4", 603),
    ("python:3.13", 1020),
    ("mongo:8", 822),
    ("busybox", 4),
];

/// The gallery's images in the order the table asks for.
fn ordered(sort: Option<&Sort>) -> Vec<(&'static str, u32)> {
    let mut images = IMAGES.to_vec();

    if let Some(sort) = sort {
        images.sort_by(|left, right| {
            let order: Ordering = match sort.column.as_ref() {
                "size" => left.1.cmp(&right.1),
                _ => left.0.cmp(right.0),
            };

            match sort.direction {
                Direction::Ascending => order,
                Direction::Descending => order.reverse(),
            }
        });
    }

    images
}

impl Gallery {
    pub(super) fn readings(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let gallery = cx.entity().downgrade();
        let toggle = cx.entity().downgrade();
        let images = ordered(self.sort.as_ref());

        let table = Table::new(
            "gallery-table",
            "Images",
            vec![
                Column::new("name", "Image", Width::Fill).sortable(),
                Column::new("size", "Size", Width::Fixed(120.))
                    .end()
                    .sortable(),
            ],
            images.len(),
            move |index, _, _| {
                let (name, size) = images[index];

                vec![
                    div().font_data().child(name).into_any_element(),
                    div()
                        .font_data()
                        .child(format!("{size} MB"))
                        .into_any_element(),
                ]
            },
        )
        .sort(self.sort.clone())
        .on_sort(move |sort, _, cx| {
            gallery
                .update(cx, |gallery, cx| {
                    gallery.sort = Some(sort);
                    cx.notify();
                })
                .ok();
        })
        .height(40. * 5.);

        let logos = [
            Some("db.postgres"),
            Some("ai.cursor"),
            Some("runtime.node"),
            None,
        ];
        let mut logo_line = row("logo", cx);

        for size in [16., 20., 24., 32.] {
            for module in logos {
                logo_line =
                    logo_line.child(ServiceLogo::new(module, module.unwrap_or("none"), size));
            }
        }

        let details = Details::new("gallery-details", "Advanced settings (3)")
            .open(self.details)
            .summary(div().text_color(colors.ink_4).child("· port, user, key"))
            .on_toggle(move |open, _, cx| {
                toggle
                    .update(cx, |gallery, cx| {
                        gallery.details = open;
                        cx.notify();
                    })
                    .ok();
            })
            .child(div().child("Port 22 · user dev · key ~/.pupitre/atelier/id_ed25519"));

        let panel = Panel::new()
            .inset(Inset::Lg)
            .gap_4()
            .child(row("table", cx).child(div().flex_1().child(table)))
            .child(logo_line.flex_wrap())
            .child(row("details", cx).child(details))
            .child(row("details off", cx).child(
                Details::new("gallery-details-self", "Install journal").child("step 1 of 4"),
            ))
            .child(
                row("progress", cx).child(div().w(u(320.)).child(Progress::new(
                    "p0",
                    "Install",
                    Some(0.),
                ))),
            )
            .child(
                row("40 %", cx).child(div().w(u(320.)).child(Progress::new(
                    "p40",
                    "Install",
                    Some(40.),
                ))),
            )
            .child(
                row("done", cx).child(div().w(u(320.)).child(Progress::new(
                    "p100",
                    "Install",
                    Some(100.),
                ))),
            )
            .child(
                row("unknown", cx).child(
                    div()
                        .w(u(320.))
                        .child(Progress::new("pinf", "Install", None)),
                ),
            )
            .child(
                row("failed", cx).child(
                    div()
                        .w(u(320.))
                        .child(Progress::new("pfail", "Install", Some(70.)).tone(Tone::Danger)),
                ),
            )
            .child(
                row("kbd", cx)
                    .child(Kbd::new("⌘K"))
                    .child(Kbd::new("⇧"))
                    .child(Kbd::new("Esc"))
                    .child(Kbd::new("↵")),
            )
            .child(
                row("skeleton", cx).child(div().w(u(480.)).child(SkeletonRows::new(
                    "gallery-rows",
                    "Loading",
                    3,
                ))),
            )
            .child(
                row("lines", cx).child(div().w(u(480.)).child(SkeletonLines::new(
                    "gallery-lines",
                    "Reading the branches",
                    2,
                ))),
            )
            .child(
                row("cards", cx).child(div().w(u(480.)).child(SkeletonCards::new(
                    "gallery-cards",
                    "Loading",
                    2,
                ))),
            );

        Section::new("Table · Logo · Details · Progress · Kbd · Skeleton")
            .child(panel)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_orders_by_the_column_asked_and_back() {
        let by_size = Sort {
            column: "size".into(),
            direction: Direction::Descending,
        };
        let by_name = Sort {
            column: "name".into(),
            direction: Direction::Ascending,
        };

        assert_eq!(ordered(Some(&by_size))[0].0, "python:3.13");
        assert_eq!(ordered(Some(&by_name))[0].0, "busybox");
        assert_eq!(ordered(None)[0].0, "postgres:17");
    }
}
