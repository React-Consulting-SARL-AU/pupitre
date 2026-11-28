use gpui::{
    AnyElement, App, Entity, InteractiveElement, IntoElement, ParentElement, Styled, div, relative,
};
use ui::scale::u;
use ui::tokens::RADIUS_MD;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Clipped, CopyButton, IconName, Inset, Label,
    Panel, StatusDot, StatusShape, Tone, TypeExt, WaitingNotice,
};

use crate::i18n::t;

const CARD: &str = "account-sign-in-card";
const CODE: &str = "account-code";
const BROWSER_URL: &str = "account-browser-url";
const CODE_SIZE: f32 = 20.;
/// Electron's `tracking-[0.28em]`: the letters stand apart, read one by one.
const CODE_TRACKING: f32 = 0.28;
use crate::stores::account::{AccountArea, SignIn};
use crate::views::scaffold::account_said;

const CODE_GROUP: usize = 4;

/// The console's field shows the code in two groups: it is read here the same way.
fn grouped(code: &str) -> String {
    let letters: Vec<char> = code.chars().collect();

    if letters.len() <= CODE_GROUP {
        return code.to_owned();
    }

    let (first, rest) = letters.split_at(CODE_GROUP);

    format!(
        "{}-{}",
        first.iter().collect::<String>(),
        rest.iter().collect::<String>()
    )
}

/// Typed by hand into a browser: the data face keeps 0 and O apart.
fn code(value: &str, cx: &App) -> impl IntoElement {
    let strings = t(cx);
    let words = &strings.account;
    let colors = cx.theme().colors;
    let value = grouped(value);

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
                .rounded(u(RADIUS_MD))
                .border_1()
                .border_color(colors.line_strong)
                .bg(colors.sunken)
                .px_4()
                .py(u(14.))
                .child(
                    div()
                        .debug_selector(|| CODE.into())
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .gap(u(CODE_SIZE * CODE_TRACKING))
                        .overflow_hidden()
                        .font_data()
                        .text_size(u(CODE_SIZE))
                        .text_color(colors.ink)
                        .children(
                            value
                                .chars()
                                .map(|letter| div().flex_none().child(letter.to_string())),
                        ),
                )
                .child(CopyButton::new(
                    "account-code-copy",
                    words.sign_in_copy_code,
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

/// The sentence keeps its words whole; only the address, carrying the code in its query, gives way.
fn browser_line(url: &str, cx: &App) -> AnyElement {
    let sentence = t(cx).account.sign_in_step_browser;

    let Some((before, after)) = sentence.split_once("{url}") else {
        return sentence.into_any_element();
    };

    div()
        .flex()
        .min_w_0()
        .child(div().flex_none().whitespace_nowrap().child(before))
        .child(
            div()
                .debug_selector(|| BROWSER_URL.into())
                .min_w_0()
                .text_color(cx.theme().colors.ink)
                .child(Clipped::new(BROWSER_URL, url.to_owned())),
        )
        .child(div().flex_none().child(after))
        .into_any_element()
}

fn steps(url: &str, cx: &App) -> impl IntoElement {
    let words = &t(cx).account;
    let colors = cx.theme().colors;
    let lines = [
        (browser_line(url, cx), StatusShape::Filled),
        (
            words.sign_in_step_approve.into_any_element(),
            StatusShape::Filled,
        ),
        (
            words.sign_in_step_back.into_any_element(),
            StatusShape::Empty,
        ),
    ];

    div()
        .flex()
        .flex_col()
        .gap(u(10.))
        .border_t_1()
        .border_color(colors.line)
        .pt_4()
        .children(lines.into_iter().map(|(line, shape)| {
            div()
                .flex()
                .min_w_0()
                .gap(u(10.))
                .child(
                    div()
                        .mt_1()
                        .flex_none()
                        .child(StatusDot::new(shape, Tone::Neutral).size(9.)),
                )
                .child(
                    div()
                        .min_w_0()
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
                        .debug_selector(|| CARD.into())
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

#[cfg(test)]
pub(crate) mod tests {
    use gpui::{TestAppContext, VisualTestContext, px, size};

    use super::*;
    use crate::i18n::Locale;
    use crate::stores::navigation::{Navigation, SettingsSection, View};
    use crate::testing::{draw, shell_window, widest_sidebar};

    const USER_CODE: &str = "J3CFXVKE";
    const URL: &str = "https://app.pupitre.studio/auth/device?user_code=J3CFXVKE";

    fn code_in_hand(cx: &mut App) {
        AccountArea::get(cx).update(cx, |area, cx| {
            area.sign_in = SignIn::Code {
                user_code: USER_CODE.to_owned(),
                verification_uri: URL.to_owned(),
            };
            cx.notify();
        });
    }

    /// The card as the device flow leaves it, a code in hand, on the account page.
    fn show_code(cx: &mut VisualTestContext) {
        cx.update(|_, cx| {
            Navigation::get(cx).update(cx, |navigation, cx| {
                navigation.go_to(View::Settings, cx);
                navigation.set_settings_section(SettingsSection::Account, cx);
            });
        });
        draw(cx);
        cx.update(|_, cx| code_in_hand(cx));
        draw(cx);
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "draws with Metal; run with --ignored"]
    fn screenshots_sign_in_code() {
        use crate::screenshots::{both_themes, headless, shell_narrow};

        let mut cx = headless();
        let window = shell_narrow(&mut cx, Locale::Fr, View::Settings);

        cx.update(|cx| {
            Navigation::get(cx).update(cx, |navigation, cx| {
                navigation.set_settings_section(SettingsSection::Account, cx)
            });
        });
        cx.run_until_parked();
        cx.update(code_in_hand);

        both_themes(&mut cx, window, "narrow-sign-in-code");
    }

    #[gpui::test]
    fn the_code_holds_one_line_and_the_address_stays_inside_the_card_at_the_narrowest_window(
        cx: &mut TestAppContext,
    ) {
        let window = shell_window(Locale::Fr, cx);

        window.simulate_resize(size(px(940.), px(840.)));
        widest_sidebar(window);
        show_code(window);

        let mut bounds = |selector: &'static str| {
            window
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} not drawn"))
        };
        let card = bounds(CARD);
        let code = bounds(CODE);
        let url = bounds(BROWSER_URL);

        assert!(
            f32::from(code.size.height) < CODE_SIZE * 2.,
            "the code wraps: {:?}",
            code.size
        );
        assert!(
            url.right() <= card.right() + px(0.5),
            "the address runs out of the card: {url:?} in {card:?}"
        );
        assert!(
            f32::from(url.size.height) < 2. * 16.,
            "the address wraps: {:?}",
            url.size
        );
    }
}
