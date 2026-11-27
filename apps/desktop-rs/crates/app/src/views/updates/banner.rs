use contract::compat::Compatibility;
use contract::schema::{AgentMigrateResult, ConfigRevision, ConfigState};
use gpui::{
    AnyElement, App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled,
    div, px, relative,
};
use platform::{AgentUpdateState, AgentUpgradeOutcome, UpdateError, VersionOrder, owes_migration};
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, Details, ErrorNotice,
    IconButton, IconName, Inset, Panel, StatusDot, StatusShape, Tone, TypeExt,
};

use crate::i18n::{Strings, fill, locale, t};
use crate::stores::navigation::{Navigation, View};
use crate::views::scaffold::said;
use crate::views::updates::store::{AgentUpdate, Phase, announces};

/// The agent's own words, or ours for what the app refused before asking it.
pub fn worded(strings: &Strings, error: &UpdateError) -> (String, Option<String>) {
    let words = &strings.updates;
    let fix = |release: &str, dev: &str| {
        Some(if cfg!(debug_assertions) { dev } else { release }.to_owned())
    };

    match error {
        UpdateError::Agent(error) => {
            let (message, fix) = said(strings, error);

            (message.to_string(), fix.map(|fix| fix.to_string()))
        }
        UpdateError::Probe(failure) => (failure.to_string(), None),
        UpdateError::NoBinary { arch } => (
            fill(words.refused_binary, &[("arch", arch)]),
            fix(words.refused_binary_fix, words.refused_binary_fix_dev),
        ),
        UpdateError::Unsigned { arch, version } => (
            fill(
                words.refused_signature,
                &[("arch", arch), ("version", version)],
            ),
            fix(words.refused_signature_fix, words.refused_signature_fix_dev),
        ),
        UpdateError::Undeclared { module } => {
            (fill(words.refused_undeclared, &[("module", module)]), None)
        }
    }
}

fn refusal(
    id: &'static str,
    error: &UpdateError,
    retry: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let strings = t(cx);
    let (message, fix) = worded(strings, error);

    ErrorNotice::new(id, message)
        .fix(fix)
        .retry(strings.common.retry, move |_, cx| retry(cx))
        .into_any_element()
}

/// Electron's `AgentUpdateFrame`: a ringed dot, what is owed, and where it stands.
fn frame(
    title: &'static str,
    detail: String,
    hide: Option<&Entity<AgentUpdate>>,
    body: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let hide = hide.map(|store| {
        let store = store.clone();

        IconButton::new("agent-update-hide", IconName::X, t(cx).common.hide)
            .variant(ButtonVariant::Discreet)
            .glyph(12.)
            .on_click(move |_, _, cx| store.update(cx, |store, cx| store.hide(cx)))
    });

    Panel::new()
        .inset(Inset::Sm)
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(10.))
                .child(
                    div()
                        .mt(px(4.))
                        .child(StatusDot::new(StatusShape::Ringed, Tone::Warn).size(11.)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(colors.ink)
                                .child(title),
                        )
                        .child(
                            div()
                                .mt(px(2.))
                                .font_data()
                                .text_small()
                                .text_color(colors.ink_3)
                                .child(detail),
                        ),
                )
                .children(hide),
        )
        .children(body)
        .into_any_element()
}

fn button(
    id: &'static str,
    label: &'static str,
    icon: IconName,
    loading: bool,
    act: impl Fn(&mut App) + 'static,
) -> AnyElement {
    div()
        .flex()
        .justify_end()
        .child(
            Button::new(id, label)
                .icon(icon)
                .variant(ButtonVariant::Inverse)
                .loading(loading)
                .on_click(move |_, _, cx| act(cx)),
        )
        .into_any_element()
}

/// Electron's `ConfigMigrationPanel`: never hideable, the agent refuses every command until it migrates.
fn migration_panel(
    store: &Entity<AgentUpdate>,
    config: &ConfigRevision,
    installed: Option<&str>,
    migration: &Phase<Option<AgentMigrateResult>>,
    cx: &App,
) -> AnyElement {
    let words = &t(cx).updates;
    let detail = fill(
        words.config_pending_detail,
        &[
            ("agent", installed.unwrap_or("?")),
            ("expected", &config.expected.to_string()),
            ("revision", &config.revision.to_string()),
        ],
    );

    if config.state == ConfigState::Ahead {
        return frame(
            words.config_ahead_title,
            detail,
            None,
            vec![Callout::new(CalloutTone::Warn, words.config_ahead_body).into_any_element()],
            cx,
        );
    }

    let title = if config.state == ConfigState::Failed {
        words.config_failed_title
    } else {
        words.config_pending_title
    };
    let mut body =
        vec![Callout::new(CalloutTone::Warn, words.config_pending_body).into_any_element()];
    let done = match migration {
        Phase::Done(result) => result.as_ref(),
        _ => None,
    };

    if let Some(failure) = done.and_then(|result| result.failure.as_ref()) {
        body.push(
            Callout::new(
                CalloutTone::Warn,
                fill(
                    words.config_failed_body,
                    &[
                        ("id", &failure.id.to_string()),
                        ("message", &failure.message),
                        ("slug", &failure.slug),
                    ],
                ),
            )
            .into_any_element(),
        );
    }

    if done.and_then(|result| result.restored) == Some(true) {
        body.push(Callout::new(CalloutTone::Info, words.config_restored).into_any_element());
    }

    if let Phase::Failed(error) = migration {
        let store = store.clone();

        body.push(refusal(
            "config-migration-refused",
            error,
            move |cx| store.update(cx, |store, cx| store.migrate_config(cx)),
            cx,
        ));
    }

    let migrate = store.clone();

    body.push(button(
        "config-migrate",
        words.config_migrate_button,
        IconName::ArrowUp,
        migration.running(),
        move |cx| migrate.update(cx, |store, cx| store.migrate_config(cx)),
    ));

    frame(title, detail, None, body, cx)
}

fn upgraded(upgrade: &Phase<AgentUpgradeOutcome>, cx: &App) -> Vec<AnyElement> {
    let words = &t(cx).updates;
    let Phase::Done(outcome) = upgrade else {
        return Vec::new();
    };
    let result = &outcome.upgrade;
    let template = if result.restarting {
        words.agent_upgraded_restarted
    } else {
        words.agent_upgraded
    };
    let mut said = vec![
        Callout::new(
            CalloutTone::Info,
            fill(
                template,
                &[
                    ("previous", &result.previous_version),
                    ("version", &result.version),
                ],
            ),
        )
        .into_any_element(),
    ];

    if let Some(migration) = outcome
        .migration
        .as_ref()
        .filter(|migration| !migration.applied.is_empty())
    {
        said.push(
            Callout::new(
                CalloutTone::Info,
                fill(
                    words.config_migrated,
                    &[("revision", &migration.revision.to_string())],
                ),
            )
            .into_any_element(),
        );
    }

    said
}

fn journal(lines: &[String], cx: &App) -> Option<AnyElement> {
    if lines.is_empty() {
        return None;
    }

    let colors = cx.theme().colors;
    let label = locale(cx).plural(t(cx).install.journal_lines, lines.len());

    Some(
        Details::new("agent-update-journal", label)
            .child(
                div()
                    .debug_selector(|| "agent-update-journal".to_owned())
                    .mt_1()
                    .px_4()
                    .py_3()
                    .rounded(px(ui::tokens::RADIUS_SM))
                    .bg(colors.sunken)
                    .font_data()
                    .text_small()
                    .line_height(relative(1.625))
                    .text_color(colors.ink_3)
                    .child(lines.join("\n")),
            )
            .into_any_element(),
    )
}

/// Electron's `AgentUpdateBanner`, above every screen of the server it reads.
pub fn banner(cx: &mut App) -> Option<AnyElement> {
    let store = AgentUpdate::get(cx);
    let held = store.read(cx);
    let Some(Ok(state)) = held.state.clone() else {
        return None;
    };

    if !announces(&state, held.hidden()) {
        return None;
    }

    let words = &t(cx).updates;
    let AgentUpdateState {
        config,
        floor,
        installed,
        offer,
        order,
        platform,
        verdict,
    } = state;
    let installed = installed.as_deref();

    if let Some(config) = config
        .as_ref()
        .filter(|config| owes_migration(Some(config)))
    {
        return Some(migration_panel(
            &store,
            config,
            installed,
            &held.migration,
            cx,
        ));
    }

    if verdict == Compatibility::AgentTooOld {
        let repair = Button::new("agent-update-repair", words.agent_repair)
            .icon(IconName::Wrench)
            .size(ButtonSize::Sm)
            .on_click(|_, _, cx| {
                Navigation::get(cx)
                    .update(cx, |navigation, cx| navigation.go_to(View::Dashboard, cx));
            });

        return Some(frame(
            words.agent_stale_title,
            fill(
                words.agent_stale_detail,
                &[
                    ("floor", floor.unwrap_or("?")),
                    ("installed", installed.unwrap_or("?")),
                ],
            ),
            Some(&store),
            vec![
                Callout::new(CalloutTone::Info, words.agent_stale_body)
                    .action(repair)
                    .into_any_element(),
            ],
            cx,
        ));
    }

    if order == VersionOrder::Behind {
        return Some(frame(
            words.agent_behind_title,
            fill(
                words.agent_behind_detail,
                &[
                    ("installed", installed.unwrap_or("?")),
                    (
                        "offered",
                        offer
                            .as_ref()
                            .map_or("?", |offer| offer.agent.version.as_str()),
                    ),
                ],
            ),
            Some(&store),
            vec![Callout::new(CalloutTone::Info, words.agent_behind_body).into_any_element()],
            cx,
        ));
    }

    let offer = offer.filter(|_| order == VersionOrder::Ahead)?;
    let signable = offer.agent.signed || platform;
    let colors = cx.theme().colors;
    let mut body: Vec<AnyElement> = Vec::new();

    if !offer.agent.notes.is_empty() {
        body.push(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .border_l_1()
                .border_color(colors.line)
                .pl_3()
                .children(offer.agent.notes.iter().map(|note| {
                    div()
                        .line_height(relative(1.625))
                        .text_color(colors.ink_2)
                        .child(note.clone())
                }))
                .into_any_element(),
        );
    }

    if !signable {
        let fix = if cfg!(debug_assertions) {
            words.agent_unsigned_fix_dev
        } else {
            words.agent_unsigned_fix
        };

        body.push(
            Callout::new(CalloutTone::Warn, words.agent_unsigned_body)
                .fix(Some(fix))
                .into_any_element(),
        );
    }

    if let Phase::Failed(error) = &held.upgrade {
        let store = store.clone();

        body.push(refusal(
            "agent-upgrade-refused",
            error,
            move |cx| store.update(cx, |store, cx| store.upgrade_agent(cx)),
            cx,
        ));
    }

    body.extend(upgraded(&held.upgrade, cx));
    body.extend(journal(&held.journal, cx));

    let upgrade = store.clone();

    body.push(
        div()
            .flex()
            .justify_end()
            .child(
                Button::new("agent-upgrade", words.agent_upgrade_button)
                    .icon(IconName::ArrowUp)
                    .variant(ButtonVariant::Inverse)
                    .disabled(!signable)
                    .loading(held.upgrade.running())
                    .on_click(move |_, _, cx| {
                        upgrade.update(cx, |store, cx| store.upgrade_agent(cx));
                    }),
            )
            .into_any_element(),
    );

    Some(frame(
        words.agent_ahead_title,
        format!(
            "pupitred {} → {} · {}",
            installed.unwrap_or("?"),
            offer.agent.version,
            offer.agent.arch
        ),
        Some(&store),
        body,
        cx,
    ))
}
