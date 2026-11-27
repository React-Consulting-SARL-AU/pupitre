use std::sync::Arc;

use gpui::HeadlessAppContext;

use crate::i18n::Locale;
use crate::screenshots::{both_themes, shell_on};
use crate::stores::navigation::{Navigation, SettingsSection, View};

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
        (SettingsSection::Appearance, "settings-appearance"),
        (SettingsSection::Terminal, "settings-terminal"),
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
