use contract::{Pkgmgr, Process, ProjectState};
use gpui::{
    Context, ElementId, FontWeight, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder,
};
use ui::scale::u;
use ui::{ActiveTheme, Button, ButtonSize, Fact, FactList, IconName, StatePill, TypeExt};

use crate::format::{memory, uptime};
use crate::i18n::{fill, locale, t};
use crate::looks::{process_look, state_word};
use crate::views::project::store::{Gesture, ProjectPage};

/// Past this, a process's memory reads in `warn`: it is the one to look at first.
const HEAVY_MB: u64 = 2048;

pub fn process_row(
    page: &ProjectPage,
    process: &Process,
    cx: &mut Context<ProjectPage>,
) -> impl IntoElement + use<> {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let locale = locale(cx);
    let state: ProjectState = process.state.into();
    let look = process_look(process.state);
    let stoppable = state.is_stoppable();
    let waiting = page.busy.is_some();
    let mine = page
        .busy
        .as_ref()
        .filter(|busy| busy.process.as_deref() == Some(process.id.as_str()));
    let id = |name: &str| ElementId::Name(format!("{name}-{}", process.id).into());
    let first = if stoppable {
        Gesture::Restart
    } else {
        Gesture::Start
    };

    let span = process.port_span.unwrap_or(1);
    let place = format!(
        "{}:{}{}{}",
        process.host,
        process.port,
        if span > 1 {
            format!("–{}", process.last_port())
        } else {
            String::new()
        },
        if process.dir == "." {
            String::new()
        } else {
            format!(" · {}", process.dir)
        }
    );

    let console = (process.pkgmgr != Pkgmgr::Service).then(|| {
        let entity = cx.entity();
        let target = process.id.clone();

        Button::new(id("console"), strings.project.header_console)
            .icon(IconName::SquareTerminal)
            .size(ButtonSize::Sm)
            .on_click(move |_, _, cx| entity.update(cx, |page, cx| page.open_console(&target, cx)))
    });

    let primary = {
        let entity = cx.entity();
        let target = process.id.clone();

        Button::new(
            id("primary"),
            if stoppable {
                strings.project.header_restart
            } else {
                strings.project.header_start
            },
        )
        .icon(if stoppable {
            IconName::RotateCw
        } else {
            IconName::Play
        })
        .size(ButtonSize::Sm)
        .loading(mine.is_some_and(|busy| busy.gesture == first))
        .disabled(waiting)
        .on_click(move |_, _, cx| {
            entity.update(cx, |page, cx| page.act(first, Some(target.clone()), cx));
        })
    };

    let stop = stoppable.then(|| {
        let entity = cx.entity();
        let target = process.id.clone();

        Button::new(id("stop"), strings.project.header_stop)
            .icon(IconName::Square)
            .size(ButtonSize::Sm)
            .loading(mine.is_some_and(|busy| busy.gesture == Gesture::Stop))
            .disabled(waiting)
            .on_click(move |_, _, cx| {
                entity.update(cx, |page, cx| {
                    page.act(Gesture::Stop, Some(target.clone()), cx)
                });
            })
    });

    let warning = |text: String| div().text_small().text_color(colors.warn).child(text);

    let install = process.install.clone().unwrap_or_else(|| {
        fill(
            strings.project.overview_derived_from,
            &[("pkgmgr", process.pkgmgr.as_str())],
        )
    });

    let heavy = process.ram_mb.is_some_and(|ram| ram > HEAVY_MB);
    let vitals = div()
        .flex()
        .font_data()
        .text_small()
        .text_color(colors.ink_3)
        .child(uptime(locale, process.uptime_s))
        .when_some(process.pid, |vitals, pid| {
            vitals.child(format!(" · pid {pid}"))
        })
        .when(process.ram_mb.is_some_and(|ram| ram > 0), |vitals| {
            vitals.child(
                div()
                    .when(heavy, |ram| ram.text_color(colors.warn))
                    .child(format!(" · {}", memory(locale, process.ram_mb))),
            )
        });

    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .font_data()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_control()
                        .text_color(colors.ink)
                        .child(process.id.clone()),
                )
                .child(StatePill::new(
                    id("state"),
                    look.shape,
                    look.tone,
                    state_word(strings, state),
                ))
                .child(
                    div()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(place),
                )
                .child(
                    div()
                        .ml_auto()
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .children(console)
                        .child(primary)
                        .children(stop),
                ),
        )
        .when(process.env_changed == Some(true), |row| {
            row.child(warning(strings.project.overview_env_changed.to_owned()))
        })
        .when_some(process.held_by.clone(), |row, holder| {
            row.child(warning(fill(
                strings.project.overview_held_by,
                &[("holder", &holder), ("port", &process.port.to_string())],
            )))
        })
        .child(
            FactList::new()
                .child(Fact::new(
                    strings.project.overview_start_cmd,
                    process.cmd.clone(),
                ))
                .child(Fact::new(strings.project.overview_install_cmd, install)),
        )
        .child(vitals)
}
