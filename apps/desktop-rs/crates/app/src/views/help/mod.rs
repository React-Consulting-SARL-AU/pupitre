//! Electron's `HelpScreen`: reaching the server from this computer's own tools, by its name or its address.

mod parts;
#[cfg(all(test, target_os = "macos"))]
mod screenshots;

use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled, Window,
    div, relative,
};
use ui::{
    ActiveTheme, Button, ButtonSize, Callout, CalloutTone, Fact, FactList, FoldingSection,
    IconName, Inset, Panel, Section, TypeExt,
};

use crate::i18n::{fill, t};
use crate::stores::navigation::{Navigation, SettingsSection};
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::help::parts::{Target, module_line, target_of, terminal_steps};
use crate::views::scaffold::Screen;
use crate::views::settings::ssh::{SshLine, SshSettings};

const CLAUDE: &str = "ai.claude";
const CODEX: &str = "ai.codex";

fn heading(text: impl Into<gpui::SharedString>, cx: &App) -> impl IntoElement {
    div()
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().colors.ink)
        .child(text.into())
}

fn note(text: impl Into<gpui::SharedString>, cx: &App) -> impl IntoElement {
    div()
        .mt_1()
        .text_small()
        .line_height(relative(1.625))
        .text_color(cx.theme().colors.ink_3)
        .child(text.into())
}

fn reach(servers: &[SshLine], shared: bool, cx: &App) -> AnyElement {
    let words = &t(cx).help;
    let state = if shared {
        Callout::new(CalloutTone::Ok, words.reach_shared)
    } else {
        Callout::new(CalloutTone::Warn, words.reach_unshared)
            .fix(Some(words.reach_unshared_fix))
            .action(
                Button::new("help-enable-ssh", words.reach_enable)
                    .icon(IconName::Settings)
                    .size(ButtonSize::Sm)
                    .on_click(|_, _, cx| {
                        Navigation::get(cx).update(cx, |navigation, cx| {
                            navigation.open_settings(SettingsSection::Ssh, cx);
                        });
                    }),
            )
    };
    let body = if servers.is_empty() {
        vec![
            div()
                .text_color(cx.theme().colors.ink_2)
                .child(words.no_server)
                .into_any_element(),
        ]
    } else {
        servers
            .iter()
            .map(|server| {
                let id = server.id.clone();

                div()
                    .debug_selector(move || format!("help-server-{id}"))
                    .child(
                        Panel::new()
                            .inset(Inset::Lg)
                            .child(heading(server.name.clone(), cx))
                            .child(
                                div().mt_4().child(
                                    FactList::new()
                                        .columns(3)
                                        .child(
                                            Fact::new(
                                                words.reach_command,
                                                format!("ssh {}", server.ssh),
                                            )
                                            .detail(words.reach_command_detail),
                                        )
                                        .child(Fact::new(
                                            words.reach_account,
                                            format!(
                                                "{}@{}:{}",
                                                server.user, server.host, server.port
                                            ),
                                        )),
                                ),
                            ),
                    )
                    .into_any_element()
            })
            .collect()
    };

    Section::new(words.reach_title)
        .child(state)
        .children(body)
        .into_any_element()
}

fn claude(target: &Target, installed: bool, cx: &App) -> AnyElement {
    let words = &t(cx).help;
    let server = &target.server;

    FoldingSection::new("help-claude", words.claude_title)
        .child(Panel::new().inset(Inset::Lg).child(module_line(
            CLAUDE,
            &server.name,
            installed,
            cx,
        )))
        .child(
            Panel::new()
                .inset(Inset::Lg)
                .child(heading(words.claude_app, cx))
                .child(note(words.claude_app_detail, cx))
                .child(
                    div().mt_4().child(
                        FactList::new()
                            .child(Fact::new(words.claude_field_name, server.name.clone()).prose())
                            .child(Fact::token(
                                "help-claude-host",
                                words.claude_field_host,
                                target.host.clone(),
                            ))
                            .child(Fact::token(
                                "help-claude-port",
                                words.claude_field_port,
                                server.port.to_string(),
                            )),
                    ),
                ),
        )
        .child(
            Panel::new()
                .inset(Inset::Lg)
                .child(terminal_steps(target, "claude", words.claude_terminal, cx))
                .child(
                    div()
                        .mt_4()
                        .child(Callout::new(CalloutTone::Info, words.claude_login).bare()),
                ),
        )
        .into_any_element()
}

fn codex(target: &Target, installed: bool, cx: &App) -> AnyElement {
    let words = &t(cx).help;

    FoldingSection::new("help-codex", words.codex_title)
        .child(Panel::new().inset(Inset::Lg).child(module_line(
            CODEX,
            &target.server.name,
            installed,
            cx,
        )))
        .child(
            Panel::new()
                .inset(Inset::Lg)
                .child(heading(words.codex_app, cx))
                .child(note(
                    fill(words.codex_app_detail, &[("ssh", &target.server.ssh)]),
                    cx,
                )),
        )
        .child(Panel::new().inset(Inset::Lg).child(terminal_steps(
            target,
            "codex",
            words.codex_terminal,
            cx,
        )))
        .into_any_element()
}

fn editors(target: &Target, cx: &App) -> AnyElement {
    let words = &t(cx).help;
    let server = &target.server;
    let zed_path = if target.project_path.starts_with('/') {
        target.project_path.as_str()
    } else {
        ""
    };

    FoldingSection::new("help-editors", words.editors_title)
        .child(
            Panel::new()
                .inset(Inset::Lg)
                .child(
                    FactList::new()
                        .columns(3)
                        .child(
                            Fact::new(
                                words.editors_vscode,
                                fill(words.editors_vscode_value, &[("ssh", &target.host)]),
                            )
                            .prose(),
                        )
                        .child(Fact::new(
                            words.editors_zed,
                            format!("zed://ssh/{}{zed_path}", target.host),
                        ))
                        .child(
                            Fact::new(
                                words.editors_jetbrains,
                                fill(
                                    words.editors_jetbrains_value,
                                    &[
                                        ("port", &server.port.to_string()),
                                        ("ssh", &target.host),
                                        ("user", &server.user),
                                    ],
                                ),
                            )
                            .prose(),
                        ),
                )
                .child(div().mt_4().child(note(words.editors_buttons, cx))),
        )
        .into_any_element()
}

fn troubles(target: &Target, cx: &App) -> AnyElement {
    let words = &t(cx).help;
    let trouble = |message: &'static str, fix: String| {
        Callout::new(CalloutTone::Warn, message)
            .fix(Some(fix))
            .bare()
    };

    FoldingSection::new("help-troubles", words.troubles_title)
        .child(
            Panel::new().inset(Inset::Lg).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(trouble(
                        words.troubles_password,
                        words.troubles_password_fix.to_owned(),
                    ))
                    .child(trouble(
                        words.troubles_not_found,
                        fill(words.troubles_not_found_fix, &[("ssh", &target.host)]),
                    ))
                    .child(trouble(
                        words.troubles_host_key,
                        words.troubles_host_key_fix.to_owned(),
                    )),
            ),
        )
        .into_any_element()
}

pub fn screen(_: &mut Window, cx: &mut App) -> AnyElement {
    let settings = SshSettings::get(cx);
    let words = &t(cx).help;
    let active = Servers::get(cx).read(cx).active().map(str::to_owned);
    let snapshot = Snapshot::get(cx).read(cx).of(active.as_deref()).cloned();
    let held = settings.read(cx);
    let (servers, shared) = (held.servers.clone(), held.shared());
    let project_path = snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.projects.first())
        .map(|project| project.path.clone());
    let installed = |module: &str| {
        snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.services.iter().any(|service| service.id == module))
    };
    let target = target_of(
        &servers,
        shared,
        active.as_deref(),
        project_path,
        words.project_placeholder,
    );
    let guide = format!("{}{}", platform::SITE_ORIGIN, words.guide_path);
    let mut screen = Screen::new("help", words.title)
        .eyebrow(words.eyebrow)
        .action(
            Button::new("help-guide", words.guide)
                .icon(IconName::ExternalLink)
                .on_click(move |_, _, cx| cx.open_url(&guide)),
        )
        .child(reach(&servers, shared, cx));

    if let Some(target) = target {
        screen = screen
            .child(claude(&target, installed(CLAUDE), cx))
            .child(codex(&target, installed(CODEX), cx))
            .child(editors(&target, cx))
            .child(troubles(&target, cx));
    }

    screen.into_any_element()
}
