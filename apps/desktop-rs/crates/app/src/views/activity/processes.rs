use contract::schema::ProcessesListResultProcessesItem;
use gpui::{
    AnyElement, App, ElementId, Entity, FontWeight, IntoElement, ParentElement, Styled, div,
    prelude::FluentBuilder, relative,
};
use ui::scale::u;
use ui::{
    ActiveTheme, ButtonSize, ConfirmButton, EmptyState, IconName, Inset, Panel, Section, TypeExt,
};

use crate::format::{decimal, memory};
use crate::i18n::{fill, locale, t};
use crate::views::activity::store::{Activity, kill_key};
use crate::views::scaffold::refused;

const BUSY_CPU: f64 = 50.;
const HEAVY_MB: u64 = 2048;

pub fn processes(store: &Entity<Activity>, cx: &App) -> impl IntoElement {
    let strings = &t(cx).activity;
    let activity = store.read(cx);

    let body: AnyElement = if let Some(problem) = &activity.reading_problem {
        let store = store.clone();

        refused("processes-refused", problem, cx)
            .retry(t(cx).common.retry, move |_, cx| {
                store.update(cx, |activity, cx| activity.reread(cx));
            })
            .into_any_element()
    } else if activity.processes.is_empty() {
        Panel::new()
            .inset(Inset::None)
            .child(EmptyState::new(strings.processes_empty))
            .into_any_element()
    } else {
        let peak = activity
            .processes
            .iter()
            .map(|process| process.cpu)
            .fold(1., f64::max);

        Panel::new()
            .list()
            .children(
                activity
                    .processes
                    .iter()
                    .map(|process| process_row(store, process, peak, cx)),
            )
            .into_any_element()
    };

    Section::new(strings.weighs).child(body)
}

fn process_row(
    store: &Entity<Activity>,
    process: &ProcessesListResultProcessesItem,
    peak: f64,
    cx: &App,
) -> AnyElement {
    let strings = &t(cx).activity;
    let colors = cx.theme().colors;
    let locale = locale(cx);
    let activity = store.read(cx);
    let pid = process.pid;
    let lingering = activity.lingering().contains(&pid);
    let share = (process.cpu / peak).clamp(0.02, 1.) as f32;
    let words = [
        ("command", process.command.as_str()),
        ("pid", &pid.to_string()),
    ];

    let name = div()
        .flex()
        .items_baseline()
        .gap_2()
        .child(
            div()
                .truncate()
                .text_control()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.ink)
                .child(process.command.clone()),
        )
        .when(!process.project.is_empty(), |name| {
            name.child(
                div()
                    .flex_none()
                    .rounded_full()
                    .border_1()
                    .border_color(colors.line_strong)
                    .px(u(6.))
                    .py(u(2.))
                    .font_data()
                    .text_caption()
                    .text_color(colors.ink_2)
                    .child(process.project.clone()),
            )
        });

    let bar = div()
        .mt(u(6.))
        .h(u(3.))
        .rounded_full()
        .overflow_hidden()
        .bg(colors.sunken)
        .child(
            div()
                .h_full()
                .w(relative(share))
                .rounded_full()
                .bg(colors.ink_3),
        );

    let figures = div()
        .flex()
        .flex_col()
        .flex_none()
        .items_end()
        .font_data()
        .text_small()
        .child(
            div()
                .text_color(if process.cpu > BUSY_CPU {
                    colors.warn
                } else {
                    colors.ink_2
                })
                .child(format!("{} %", decimal(locale, process.cpu, 0))),
        )
        .child(
            div()
                .text_color(if process.ram_mb > HEAVY_MB {
                    colors.warn
                } else {
                    colors.ink_3
                })
                .child(memory(locale, Some(process.ram_mb))),
        );

    let (label, question, icon) = if lingering {
        (
            strings.force,
            fill(strings.process_force_question, &words),
            IconName::OctagonX,
        )
    } else {
        (
            strings.stop,
            fill(strings.process_question, &words),
            IconName::X,
        )
    };
    let stopper = store.clone();
    let stop = ConfirmButton::new(
        ElementId::NamedInteger("process-stop".into(), pid as u64),
        label,
        question,
        label,
        t(cx).common.cancel,
    )
    .icon(icon)
    .size(ButtonSize::Sm)
    .working(activity.is_pending(&kill_key(pid)))
    .on_confirm(move |_, cx| {
        stopper.update(cx, |activity, cx| activity.stop(pid, lingering, cx));
    });

    div()
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
        .child(div().flex_1().min_w_0().child(name).child(bar))
        .child(figures)
        .child(stop)
        .into_any_element()
}
