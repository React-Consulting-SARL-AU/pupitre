use gpui::{AnyElement, App, Entity, IntoElement, ParentElement, Styled, div, px, relative};
use ui::tokens::RADIUS_MD;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, CopyButton, IconName, Inset, Label, Panel,
    StatusDot, StatusShape, Tone, TypeExt, WaitingNotice,
};

use crate::i18n::{fill, t};
use crate::stores::account::{AccountArea, SignIn};
use crate::views::scaffold::account_said;

/// Typed by hand into a browser: the data face keeps 0 and O apart.
fn code(value: &str, cx: &App) -> impl IntoElement {
    let strings = t(cx);
    let words = &strings.account;
    let colors = cx.theme().colors;

    div()
        .min_w_0()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(StatusDot::new(StatusShape::Breathing, Tone::Neutral).size(10.))
                .child(Label::new(words.sign_in_code_label)),
        )
        .child(
            div()
                .mt_2()
                .flex()
                .items_center()
                .gap_3()
                .rounded(px(RADIUS_MD))
                .border_1()
                .border_color(colors.line_strong)
                .bg(colors.sunken)
                .px_4()
                .py(px(14.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .font_data()
                        .text_size(px(20.))
                        .text_color(colors.ink)
                        .child(value.to_owned()),
                )
                .child(CopyButton::new(
                    "account-code-copy",
                    fill(strings.common.copy, &[("label", words.sign_in_code_label)]),
                    strings.common.copied,
                    value.to_owned(),
                )),
        )
        .child(
            div()
                .mt_2()
                .text_small()
                .text_color(colors.ink_3)
                .child(words.sign_in_code_help),
        )
}

fn steps(url: &str, cx: &App) -> impl IntoElement {
    let words = &t(cx).account;
    let colors = cx.theme().colors;
    let lines = [
        (
            fill(words.sign_in_step_browser, &[("url", url)]),
            StatusShape::Filled,
        ),
        (words.sign_in_step_approve.to_owned(), StatusShape::Filled),
        (words.sign_in_step_back.to_owned(), StatusShape::Empty),
    ];

    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .border_t_1()
        .border_color(colors.line)
        .pt_4()
        .children(lines.into_iter().map(|(line, shape)| {
            div()
                .flex()
                .gap(px(10.))
                .child(
                    div()
                        .mt_1()
                        .child(StatusDot::new(shape, Tone::Neutral).size(9.)),
                )
                .child(
                    div()
                        .text_small()
                        .line_height(relative(1.625))
                        .text_color(colors.ink_2)
                        .child(line),
                )
        }))
}

/// Electron's `AccountSignInCard`: one gesture, then the code to approve in the browser.
pub fn sign_in(console_url: &str, area: &Entity<AccountArea>, cx: &App) -> AnyElement {
    let strings = t(cx);
    let words = &strings.account;
    let connector = area.clone();
    let connect = move |cx: &mut App| connector.update(cx, |area, cx| area.sign_in(cx));

    match &area.read(cx).sign_in {
        SignIn::Idle => {
            let console = console_url.to_owned();

            Panel::new()
                .inset(Inset::Lg)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("account-sign-in", words.sign_in_connect)
                                .icon(IconName::LogIn)
                                .variant(ButtonVariant::Inverse)
                                .on_click(move |_, _, cx| connect(cx)),
                        )
                        .child(
                            Button::new("account-open-console", words.sign_in_open_console)
                                .icon(IconName::ExternalLink)
                                .variant(ButtonVariant::Discreet)
                                .on_click(move |_, _, cx| cx.open_url(&console)),
                        ),
                )
                .into_any_element()
        }
        SignIn::Failed(error) => {
            let (message, fix) = account_said(strings, error);

            ui::ErrorNotice::new("account-sign-in-refused", message)
                .fix(fix)
                .retry(strings.common.retry, move |_, cx| connect(cx))
                .into_any_element()
        }
        SignIn::Starting => {
            WaitingNotice::new("account-sign-in-starting", words.sign_in_starting_title)
                .detail(words.sign_in_starting_detail)
                .into_any_element()
        }
        SignIn::Code {
            user_code,
            verification_uri,
        }
        | SignIn::Waiting {
            user_code,
            verification_uri,
        } => {
            let reopened = verification_uri.clone();
            let canceller = area.clone();

            Panel::new()
                .inset(Inset::Lg)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_5()
                        .child(code(user_code, cx))
                        .child(steps(verification_uri, cx))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    Button::new(
                                        "account-reopen-browser",
                                        words.sign_in_reopen_browser,
                                    )
                                    .icon(IconName::ExternalLink)
                                    .size(ButtonSize::Sm)
                                    .on_click(move |_, _, cx| cx.open_url(&reopened)),
                                )
                                .child(
                                    Button::new("account-sign-in-cancel", words.sign_in_cancel)
                                        .icon(IconName::X)
                                        .size(ButtonSize::Sm)
                                        .variant(ButtonVariant::Discreet)
                                        .on_click(move |_, _, cx| {
                                            canceller
                                                .update(cx, |area, cx| area.cancel_sign_in(cx));
                                        }),
                                ),
                        ),
                )
                .into_any_element()
        }
    }
}
