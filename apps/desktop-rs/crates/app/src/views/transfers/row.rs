use data::transfers::{Direction, Status, Tool};
use gpui::{
    AnyElement, App, Entity, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    div, prelude::FluentBuilder, px, relative, svg,
};
use ui::{
    ActiveTheme, ButtonVariant, IconButton, IconName, Progress, StatusDot, StatusShape, Tone,
    TypeExt,
};

use crate::format::uptime;
use crate::i18n::{fill, locale, t};
use crate::views::transfers::model::Transfer;
use crate::views::transfers::queue::Transfers;
use crate::views::transfers::weight::{rate, weight};

fn look(status: Status) -> (StatusShape, Tone) {
    match status {
        Status::Cancelled | Status::Paused => (StatusShape::Empty, Tone::Neutral),
        Status::Done => (StatusShape::Filled, Tone::Ok),
        Status::Failed => (StatusShape::Struck, Tone::Danger),
        Status::Queued => (StatusShape::Ringed, Tone::Neutral),
        Status::Running => (StatusShape::Breathing, Tone::Neutral),
    }
}

fn figures(transfer: &Transfer, cx: &App) -> String {
    let words = &t(cx).transfers;
    let locale = locale(cx);
    let mut figures: Vec<String> = Vec::new();

    let said = match transfer.status {
        Status::Cancelled => Some(words.row_cancelled),
        Status::Done => Some(words.row_done),
        Status::Failed => Some(words.row_failed),
        Status::Paused => Some(words.row_paused),
        Status::Queued => Some(words.row_queued),
        Status::Running => None,
    };

    figures.extend(said.map(str::to_owned));

    if matches!(transfer.status, Status::Running | Status::Paused) {
        let done = weight(locale, transfer.done);

        figures.push(match transfer.total.filter(|total| *total > 0) {
            Some(total) => fill(
                words.row_progress,
                &[("done", &done), ("total", &weight(locale, total))],
            ),
            None => fill(words.row_progress_unknown, &[("done", &done)]),
        });
    }

    if transfer.status == Status::Running {
        figures.extend(
            transfer
                .rate
                .filter(|pace| *pace > 0)
                .map(|pace| rate(locale, pace)),
        );
        figures.extend(transfer.remaining.filter(|left| *left > 0).map(|left| {
            fill(
                words.row_remaining,
                &[("remaining", &uptime(locale, Some(left)))],
            )
        }));
    }

    figures.join(" · ")
}

fn bar(transfer: &Transfer, cx: &App) -> impl IntoElement {
    Progress::new(
        SharedString::from(format!("transfer-progress-{}", transfer.id)),
        fill(t(cx).transfers.row_label, &[("name", &transfer.name)]),
        transfer.percent().map(|percent| percent as f32),
    )
    .running(transfer.status == Status::Running)
}

/// One transfer: its state, its direction, its figures, and the gestures its state allows.
pub fn transfer_row(transfer: &Transfer, queue: &Entity<Transfers>, cx: &App) -> AnyElement {
    let words = &t(cx).transfers;
    let colors = cx.theme().colors;
    let (shape, tone) = look(transfer.status);
    let over = transfer.settled();
    let name = transfer.name.as_str();
    let id: SharedString = transfer.id.clone().into();
    let gesture = |action: &'static str, icon: IconName, label: &str, variant: ButtonVariant| {
        let queue = queue.clone();
        let id = id.clone();

        IconButton::new(
            SharedString::from(format!("transfer-{action}-{id}")),
            icon,
            fill(label, &[("name", name)]),
        )
        .variant(variant)
        .glyph(11.)
        .on_click(move |_, _, cx| {
            queue.update(cx, |queue, cx| match action {
                "pause" => queue.pause(&id, cx),
                "resume" => queue.resume(&id, cx),
                "cancel" => queue.cancel(&id, cx),
                _ => queue.dismiss(&id, cx),
            });
        })
    };

    let actions = if over {
        vec![gesture(
            "dismiss",
            IconName::X,
            words.action_dismiss,
            ButtonVariant::Discreet,
        )]
    } else {
        vec![
            if transfer.status == Status::Paused {
                gesture(
                    "resume",
                    IconName::Play,
                    words.action_resume,
                    ButtonVariant::Discreet,
                )
            } else {
                gesture(
                    "pause",
                    IconName::Pause,
                    words.action_pause,
                    ButtonVariant::Discreet,
                )
            },
            gesture(
                "cancel",
                IconName::X,
                words.action_cancel,
                ButtonVariant::Danger,
            ),
        ]
    };

    let direction = match transfer.direction {
        Direction::Upload => IconName::ArrowUpFromLine,
        Direction::Download => IconName::ArrowDownToLine,
    };

    let said = transfer.error.as_ref().map(|error| error.said(t(cx)));

    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .px_3()
        .py_2()
        .debug_selector(|| format!("transfer-{}", transfer.id))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(StatusDot::new(shape, tone).size(9.))
                .child(
                    svg()
                        .path(direction.path())
                        .size(px(12.))
                        .flex_none()
                        .text_color(colors.ink_3),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink)
                        .child(transfer.name.clone()),
                )
                .children(actions),
        )
        .when(!over, |row| row.child(bar(transfer, cx)))
        .child(
            div()
                .font_data()
                .text_caption()
                .line_height(relative(1.625))
                .text_color(colors.ink_3)
                .child(figures(transfer, cx)),
        )
        .when(transfer.tool == Tool::Scp && !over, |row| {
            row.child(
                div()
                    .text_caption()
                    .line_height(relative(1.625))
                    .text_color(colors.ink_3)
                    .child(words.row_scp),
            )
        })
        .when_some(said, |row, (message, fix)| {
            row.child(
                div()
                    .flex()
                    .flex_col()
                    .text_caption()
                    .line_height(relative(1.625))
                    .text_color(colors.ink_2)
                    .child(message)
                    .when_some(fix, |said, fix| {
                        said.child(div().text_color(colors.ink_3).child(fix))
                    }),
            )
        })
        .into_any_element()
}
