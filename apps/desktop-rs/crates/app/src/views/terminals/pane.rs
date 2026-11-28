use contract::schema::AgentOpenParamsKind;
use gpui::{
    AnyElement, App, Entity, IntoElement, ParentElement, StyleRefinement, Styled, Window, div,
};
use terminal::run::TabKind;
use terminal::tab::{Status, TerminalTab};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, ErrorNotice, Icon, IconButton, IconName,
    StatusDot, StatusShape, Tone, TypeExt, WaitingNotice,
};

use crate::i18n::{Strings, fill, t};
use crate::views::install::duration::spoken;
use crate::views::terminals::menu::terminal_menu;
use crate::views::terminals::search_bar::search_bar;
use crate::views::terminals::status_bar::status_bar;
use crate::views::terminals::store::{TerminalInfo, Terminals};

/// Cached: a notify elsewhere in the window reuses the terminal's last frame instead of rebuilding its rows.
pub(super) fn painted(tab: &Entity<TerminalTab>, cx: &App) -> AnyElement {
    let view = tab.read(cx).view().clone();

    div()
        .size_full()
        .px_2()
        .py_1()
        .child(view.cached(StyleRefinement::default().size_full()))
        .into_any_element()
}

fn opening_words(strings: &Strings, kind: TabKind) -> &'static str {
    let words = &strings.terminals;

    match kind {
        TabKind::Shell => words.opening_shell,
        TabKind::Agent(agent) => match agent {
            AgentOpenParamsKind::Claude => words.opening_claude,
            AgentOpenParamsKind::Codex => words.opening_codex,
            AgentOpenParamsKind::Cursor => words.opening_cursor,
            AgentOpenParamsKind::Gemini => words.opening_gemini,
            AgentOpenParamsKind::Copilot => words.opening_copilot,
            AgentOpenParamsKind::Opencode => words.opening_opencode,
            AgentOpenParamsKind::Hermes => words.opening_hermes,
        },
    }
}

/// The host is shown, not the address: the reader sees where the browser will go.
fn login_bar(
    info: &TerminalInfo,
    tab: &Entity<TerminalTab>,
    store: &Entity<Terminals>,
    cx: &App,
) -> Option<AnyElement> {
    let host = tab.read(cx).pending_login()?.host.clone();
    let words = &t(cx).terminals;
    let colors = cx.theme().colors;
    let opened = store.read(cx).login_opened(&info.id);
    let (said, label, variant) = if opened {
        (
            words.login_opened,
            words.login_again,
            ButtonVariant::Discreet,
        )
    } else {
        (
            words.login_waiting,
            words.login_open,
            ButtonVariant::Inverse,
        )
    };
    let opener = store.clone();
    let dismisser = store.clone();
    let open_id = info.id.clone();
    let dismiss_id = info.id.clone();

    Some(
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(colors.line)
            .bg(colors.raised)
            .px_3()
            .py_2()
            .child(Icon::new(IconName::LogIn, colors.ink_3).size(14.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_control()
                    .text_color(colors.ink_2)
                    .child(said)
                    .child(div().font_data().text_color(colors.ink).child(host))
                    .flex()
                    .flex_wrap(),
            )
            .child(
                Button::new(format!("terminal-login-open-{}", info.id), label)
                    .icon(IconName::ExternalLink)
                    .size(ButtonSize::Sm)
                    .variant(variant)
                    .on_click(move |_, _, cx| {
                        opener.update(cx, |store, cx| store.open_login(&open_id, cx));
                    }),
            )
            .child(
                IconButton::new(
                    format!("terminal-login-dismiss-{}", info.id),
                    IconName::X,
                    words.login_dismiss,
                )
                .glyph(13.)
                .on_click(move |_, _, cx| {
                    dismisser.update(cx, |store, cx| store.dismiss_login(&dismiss_id, cx));
                }),
            )
            .into_any_element(),
    )
}

fn ended_bar(info: &TerminalInfo, clean: bool, store: &Entity<Terminals>, cx: &App) -> AnyElement {
    let words = &t(cx).terminals;
    let colors = cx.theme().colors;
    let code = if clean { 0 } else { 255 };
    let reopener = store.clone();
    let closer = store.clone();
    let reopen_id = info.id.clone();
    let close_id = info.id.clone();

    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_3()
        .border_t_1()
        .border_color(colors.line)
        .bg(colors.surface)
        .px_3()
        .py_2()
        .child(
            StatusDot::new(
                StatusShape::Struck,
                if clean { Tone::Neutral } else { Tone::Danger },
            )
            .size(11.),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_baseline()
                .gap_2()
                .text_control()
                .child(div().text_color(colors.ink).child(words.ended_title))
                .child(
                    div()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(fill(words.ended_detail, &[("code", &code.to_string())])),
                ),
        )
        .child(
            Button::new(format!("terminal-reopen-{}", info.id), words.ended_reopen)
                .icon(IconName::RotateCw)
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Inverse)
                .on_click(move |_, _, cx| {
                    reopener.update(cx, |store, cx| store.reopen(&reopen_id, cx));
                }),
        )
        .child(
            Button::new(
                format!("terminal-close-ended-{}", info.id),
                words.ended_close_tab,
            )
            .icon(IconName::X)
            .size(ButtonSize::Sm)
            .variant(ButtonVariant::Discreet)
            .on_click(move |_, _, cx| {
                closer.update(cx, |store, cx| store.close(&close_id, true, cx));
            }),
        )
        .into_any_element()
}

fn centred(content: impl IntoElement, cx: &App) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(cx.theme().colors.sunken)
        .p_6()
        .child(div().w_full().max_w(u(448.)).child(content))
        .into_any_element()
}

fn dormant_notice(info: &TerminalInfo, store: &Entity<Terminals>, cx: &App) -> AnyElement {
    let words = &t(cx).terminals;
    let colors = cx.theme().colors;
    let resumer = store.clone();
    let id = info.id.clone();

    centred(
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .text_center()
            .child(Icon::new(IconName::History, colors.ink_3).size(20.))
            .child(
                div()
                    .text_body()
                    .text_color(colors.ink)
                    .child(words.dormant_title),
            )
            .child(
                div()
                    .text_small()
                    .text_color(colors.ink_3)
                    .child(words.dormant_detail),
            )
            .child(
                Button::new(format!("terminal-resume-{}", info.id), words.dormant_resume)
                    .icon(IconName::Play)
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Inverse)
                    .on_click(move |_, _, cx| {
                        resumer.update(cx, |store, cx| store.activate(&id, cx));
                    }),
            ),
        cx,
    )
}

/// One session: its sign-in bar, the painted terminal with what floats over it, and the bars under it.
pub fn pane(
    info: &TerminalInfo,
    store: &Entity<Terminals>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let tab = store.read(cx).tab(&info.id).cloned();
    let view = tab.as_ref().map(|tab| tab.read(cx).view().clone());
    let search = view
        .as_ref()
        .filter(|_| store.read(cx).search_open(&info.id))
        .and_then(|view| search_bar(view, store, window, cx));
    let strings = t(cx);
    let colors = cx.theme().colors;
    let status = tab.as_ref().map(|tab| tab.read(cx).status().clone());
    let at_bottom = view.as_ref().is_none_or(|view| view.read(cx).at_bottom());
    let login = tab.as_ref().and_then(|tab| login_bar(info, tab, store, cx));
    let stage = tab
        .as_ref()
        .map(|tab| terminal_menu(&info.id, tab, store, painted(tab, cx), cx));
    let bottom = view
        .clone()
        .filter(|_| !at_bottom && status == Some(Status::Open))
        .map(|view| {
            div().absolute().right_4().bottom_3().child(
                IconButton::new(
                    format!("terminal-bottom-{}", info.id),
                    IconName::ArrowDown,
                    strings.terminals.scroll_to_bottom,
                )
                .glyph(13.)
                .on_click(move |_, _, cx| view.update(cx, |view, cx| view.scroll_to_bottom(cx))),
            )
        });
    let overlay = match (&status, info.dormant) {
        (_, true) => Some(dormant_notice(info, store, cx)),
        (Some(Status::Opening), _) => Some(centred(
            WaitingNotice::new(
                format!("terminal-opening-{}", info.id),
                strings.terminals.opening,
            )
            .detail(opening_words(strings, info.kind))
            .elapsed(spoken(cx)),
            cx,
        )),
        (Some(Status::Failed { message, fix }), _) => {
            let retrier = store.clone();
            let id = info.id.clone();

            Some(centred(
                ErrorNotice::new(format!("terminal-refused-{}", info.id), message.clone())
                    .fix(fix.clone())
                    .retry(strings.common.retry, move |_, cx| {
                        retrier.update(cx, |store, cx| store.reopen(&id, cx));
                    }),
                cx,
            ))
        }
        _ => None,
    };
    let ended = match status {
        Some(Status::Ended { clean }) => Some(ended_bar(info, clean, store, cx)),
        _ => None,
    };

    div()
        .flex()
        .flex_col()
        .size_full()
        .bg(colors.surface)
        .children(login)
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .bg(colors.sunken)
                .children(stage)
                .children(search)
                .children(bottom)
                .children(overlay),
        )
        .children(ended)
        .child(status_bar(info, store, cx))
        .into_any_element()
}
