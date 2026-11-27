use contract::schema::AgentOpenParamsKind;
use contract::{Session, SessionKind};
use gpui::{
    AnyElement, App, ElementId, Entity, IntoElement, ParentElement, Styled, div,
    prelude::FluentBuilder,
};
use ui::{
    ActiveTheme, Button, ButtonSize, ConfirmButton, EmptyState, Icon, IconName, Inset, Panel,
    Section, TypeExt,
};

use crate::format::{memory, uptime};
use crate::i18n::{Strings, fill, locale, t};
use crate::views::activity::attach::{agent_of, is_attached, reattach, reattachable};
use crate::views::activity::store::{Activity, CLEAN, kill_key};

const HEAVY_MB: u64 = 1024;
const HEAVY_TOTAL_MB: u64 = 2048;

pub fn sessions(
    store: &Entity<Activity>,
    sessions: &[Session],
    attached: &[(String, AgentOpenParamsKind)],
    cx: &App,
) -> impl IntoElement {
    let strings = &t(cx).activity;
    let colors = cx.theme().colors;
    let locale = locale(cx);
    let total: u64 = sessions.iter().map(|session| session.ram_mb).sum();

    let mut ordered: Vec<&Session> = sessions.iter().collect();

    ordered.sort_by_key(|session| std::cmp::Reverse(session.ram_mb));

    let section = Section::new(strings.sessions_title);

    if ordered.is_empty() {
        return section.child(
            Panel::new()
                .inset(Inset::None)
                .child(EmptyState::new(strings.sessions_empty)),
        );
    }

    let cleaner = store.clone();
    let clean = ConfirmButton::new(
        "sessions-clean",
        strings.clean_action,
        strings.clean_question,
        strings.stop,
        t(cx).common.cancel,
    )
    .icon(IconName::Trash2)
    .size(ButtonSize::Sm)
    .working(store.read(cx).is_pending(CLEAN))
    .on_confirm(move |_, cx| cleaner.update(cx, |activity, cx| activity.clean_sessions(cx)));

    let aside = div()
        .flex()
        .gap_1()
        .font_data()
        .text_small()
        .text_color(colors.ink_3)
        .child(format!(
            "{} ·",
            locale.plural(strings.session, ordered.len())
        ))
        .child(
            div()
                .when(total > HEAVY_TOTAL_MB, |total| {
                    total.text_color(colors.warn)
                })
                .child(memory(locale, Some(total))),
        );

    section.aside(aside).action(clean).child(
        Panel::new().list().children(
            ordered
                .into_iter()
                .map(|session| session_row(store, session, attached, cx)),
        ),
    )
}

fn kind_of(strings: &Strings, kind: SessionKind) -> (IconName, &'static str) {
    match kind {
        SessionKind::Ide => (IconName::Braces, strings.activity.kind_ide),
        SessionKind::Shell => (IconName::SquareTerminal, strings.activity.kind_shell),
        SessionKind::Claude
        | SessionKind::Codex
        | SessionKind::Cursor
        | SessionKind::Gemini
        | SessionKind::Copilot
        | SessionKind::Opencode
        | SessionKind::Hermes => (IconName::Sparkles, strings.activity.kind_agent),
    }
}

fn session_row(
    store: &Entity<Activity>,
    session: &Session,
    attached: &[(String, AgentOpenParamsKind)],
    cx: &App,
) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let locale = locale(cx);
    let (icon, kind) = kind_of(strings, session.kind);
    let pid = session.pid;

    let mut meta = format!(
        "{kind} · pid {pid} · {}",
        uptime(locale, Some(session.seconds))
    );

    if let Some(project) = &session.project {
        meta.push_str(&format!(" · {project}"));
    }

    if is_attached(attached, session) {
        meta.push_str(&format!(" · {}", strings.activity.session_tab));
    }

    let reattach = session
        .project
        .clone()
        .zip(agent_of(session.kind))
        .filter(|_| reattachable(attached, session))
        .map(|(project, agent)| {
            Button::new(
                ElementId::NamedInteger("session-reattach".into(), pid as u64),
                strings.activity.session_reattach,
            )
            .icon(IconName::PlugZap)
            .size(ButtonSize::Sm)
            .hint(fill(
                strings.activity.session_reattach_hint,
                &[("project", &project)],
            ))
            .on_click(move |_, _, cx| reattach(&project, agent, cx))
        });

    let stopper = store.clone();
    let stop = ConfirmButton::new(
        ElementId::NamedInteger("session-stop".into(), pid as u64),
        strings.activity.stop,
        fill(
            strings.activity.session_question,
            &[("command", &session.command), ("pid", &pid.to_string())],
        ),
        strings.activity.stop,
        strings.common.cancel,
    )
    .icon(IconName::X)
    .size(ButtonSize::Sm)
    .working(store.read(cx).is_pending(&kill_key(pid)))
    .on_confirm(move |_, cx| stopper.update(cx, |activity, cx| activity.stop(pid, false, cx)));

    div()
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
        .child(Icon::new(icon, colors.ink_3).size(14.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_control()
                        .text_color(colors.ink)
                        .child(session.command.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .font_data()
                        .text_caption()
                        .text_color(colors.ink_3)
                        .child(meta),
                ),
        )
        .child(
            div()
                .flex_none()
                .font_data()
                .text_small()
                .text_color(if session.ram_mb > HEAVY_MB {
                    colors.warn
                } else {
                    colors.ink_3
                })
                .child(memory(locale, Some(session.ram_mb))),
        )
        .children(reattach)
        .child(stop)
        .into_any_element()
}
