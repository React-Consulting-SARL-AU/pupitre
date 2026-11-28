use gpui::{
    AnyElement, App, Entity, InteractiveElement, IntoElement, ParentElement, Styled, div,
    prelude::FluentBuilder,
};
use terminal::run::TabKind;
use ui::scale::u;
use ui::{ActiveTheme, ButtonVariant, IconButton, IconName, TypeExt};

use crate::i18n::t;
use crate::views::terminals::dot::{agent_dot, state_word};
use crate::views::terminals::store::{TerminalInfo, Terminals};

/// Where the session runs, what it is doing, its size, and the whole output to copy.
pub fn status_bar(info: &TerminalInfo, store: &Entity<Terminals>, cx: &App) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let held = store.read(cx);
    let state = held.state(&info.id);
    let place = info
        .project
        .clone()
        .unwrap_or_else(|| strings.terminals.status_server.to_owned());
    let size = held
        .tab(&info.id)
        .map(|tab| tab.read(cx).view().read(cx).screen().size());
    let copied = held.copied(&info.id);
    let (icon, label) = if copied {
        (IconName::Check, strings.common.copied)
    } else {
        (IconName::ClipboardCopy, strings.terminals.status_copy_all)
    };
    let kind = (info.kind != TabKind::Shell).then(|| info.kind.as_str());
    let details: String = kind
        .into_iter()
        .chain(info.dir.as_deref())
        .map(|part| format!(" · {part}"))
        .collect();
    let target = store.clone();
    let id = info.id.clone();

    div()
        .debug_selector(|| "terminal-status".to_owned())
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .border_t_1()
        .border_color(colors.line)
        .bg(colors.surface)
        .px_3()
        .py_1()
        .font_data()
        .text_caption()
        .text_color(colors.ink_3)
        .child(
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_1p5()
                .when_some(state, |row, state| {
                    row.child(agent_dot(
                        format!("terminal-status-state-{}", info.id),
                        state,
                        strings,
                    ))
                    .child(state_word(strings, state))
                }),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex_shrink_0()
                        .max_w(u(160.))
                        .truncate()
                        .text_color(colors.ink_2)
                        .child(place),
                )
                .child(div().min_w_0().truncate().child(details)),
        )
        .when_some(size, |bar, size| {
            bar.child(
                div()
                    .flex_none()
                    .child(format!("{}×{}", size.cols, size.rows)),
            )
        })
        .child(
            IconButton::new(format!("terminal-copy-all-{}", info.id), icon, label)
                .variant(ButtonVariant::Discreet)
                .glyph(12.)
                .on_click(move |_, _, cx| {
                    target.update(cx, |store, cx| store.copy_all(&id, cx));
                }),
        )
        .into_any_element()
}
