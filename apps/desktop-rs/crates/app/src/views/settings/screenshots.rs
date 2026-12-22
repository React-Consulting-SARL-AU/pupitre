use std::sync::Arc;

use gpui::HeadlessAppContext;

use crate::i18n::Locale;
use crate::screenshots::{both_themes, shell_on};
use crate::stores::account::AccountArea;
use crate::stores::navigation::{Navigation, SettingsSection, View};
use crate::views::connections::providers::Settings;
use crate::views::connections::store::ConnectionsStore;
use crate::views::settings::agents::LocalAgents;

fn headless() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    )
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_settings() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::Settings);

    for (section, name) in [
        (SettingsSection::Account, "settings-account"),
        (SettingsSection::Connections, "settings-connections"),
        (SettingsSection::Appearance, "settings-appearance"),
        (SettingsSection::Terminal, "settings-terminal"),
        (SettingsSection::Ssh, "settings-ssh"),
        (SettingsSection::Agents, "settings-agents"),
        (SettingsSection::Notifications, "settings-notifications"),
        (SettingsSection::Startup, "settings-startup"),
        (SettingsSection::About, "settings-about"),
    ] {
        cx.update(|cx| {
            Navigation::get(cx).update(cx, |navigation, cx| {
                navigation.set_settings_section(section, cx);
            });
        });
        both_themes(&mut cx, window, name);
    }
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_settings_account_reading() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::Settings);

    cx.update(|cx| {
        Navigation::get(cx).update(cx, |navigation, cx| {
            navigation.set_settings_section(SettingsSection::Account, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|cx| {
        AccountArea::get(cx).update(cx, |area, cx| {
            area.state = None;
            cx.notify();
        });
    });
    both_themes(&mut cx, window, "settings-account-reading");
}

/// One account connected, a token opening two accounts asking which one, the agents declared.
#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_settings_connected() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::Settings);

    cx.update(|cx| {
        ConnectionsStore::get(cx).update(cx, |store, cx| {
            store.connect("github", "ghp_demo", None, Settings::new(), cx);
            store.connect("cloudflare", "cf_demo", None, Settings::new(), cx);
        });
        LocalAgents::get(cx).update(cx, |agents, cx| agents.set(true, cx));
    });
    cx.run_until_parked();

    for (section, name) in [
        (SettingsSection::Connections, "settings-connections-held"),
        (SettingsSection::Agents, "settings-agents-on"),
    ] {
        cx.update(|cx| {
            Navigation::get(cx).update(cx, |navigation, cx| {
                navigation.set_settings_section(section, cx);
            });
        });
        both_themes(&mut cx, window, name);
    }
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_settings_french() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::Fr, View::Settings);

    cx.update(|cx| {
        Navigation::get(cx).update(cx, |navigation, cx| {
            navigation.set_settings_section(SettingsSection::Terminal, cx);
        });
    });
    both_themes(&mut cx, window, "settings-terminal-fr");
}
