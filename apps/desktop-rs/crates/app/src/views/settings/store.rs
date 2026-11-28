use data::preferences::{Preferences, PreferencesStore};
use gpui::{App, AppContext, Context, Entity, Global};

use crate::memory::{recall, remember};
use crate::runtime::{Runtime, Source};
use crate::views::settings::terminal_choices::{DEFAULT, TerminalChoices};

pub(crate) const PREFERENCES_FILE: &str = "preferences.json";
const TERMINAL_KEY: &str = "terminalSettings";

/// Linux keeps no standard list of applications opened at login.
pub const STARTUP_SUPPORTED: bool = cfg!(any(target_os = "macos", target_os = "windows"));

/// The settings this computer keeps: the preferences file the system side reads, and the terminal choices.
pub struct SettingsStore {
    preferences: Preferences,
    file: Option<PreferencesStore>,
    terminal: TerminalChoices,
}

struct Held(Entity<SettingsStore>);

impl Global for Held {}

impl SettingsStore {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let (preferences, file) = opened(&Runtime::get(cx).source);
        let terminal = TerminalChoices::read(recall(cx, TERMINAL_KEY).as_ref());
        let store = cx.new(|_| Self {
            preferences,
            file,
            terminal,
        });

        cx.set_global(Held(store.clone()));
        store
    }

    pub fn preferences(&self) -> Preferences {
        self.preferences
    }

    pub fn terminal(&self) -> TerminalChoices {
        self.terminal
    }

    /// What was written, never what was asked: a refused write leaves the switch where it was.
    pub fn set_preferences(
        &mut self,
        change: impl FnOnce(&mut Preferences),
        cx: &mut Context<Self>,
    ) {
        match self.file.as_mut() {
            Some(file) => match file.set(change) {
                Ok(written) => self.preferences = written,
                Err(error) => log::warn!("preferences not written: {error}"),
            },
            None => change(&mut self.preferences),
        }

        cx.notify();
    }

    pub fn set_terminal(&mut self, terminal: TerminalChoices, cx: &mut Context<Self>) {
        if terminal == self.terminal {
            return;
        }

        self.terminal = terminal;
        remember(cx, [(TERMINAL_KEY, terminal.value())]);
        cx.notify();
    }

    pub fn reset_terminal(&mut self, cx: &mut Context<Self>) {
        self.set_terminal(DEFAULT, cx);
    }
}

/// Electron's folder is only read: what is switched there holds for the run, like the demo's.
fn opened(source: &Source) -> (Preferences, Option<PreferencesStore>) {
    match source {
        Source::Own(folder) => match PreferencesStore::open(folder.join(PREFERENCES_FILE)) {
            Ok(file) => (file.read(), Some(file)),
            Err(error) => {
                log::warn!("preferences unreadable: {error}");
                (Preferences::default(), None)
            }
        },
        Source::Electron(folder) => (
            PreferencesStore::open(folder.join(PREFERENCES_FILE))
                .map(|file| file.read())
                .unwrap_or_default(),
            None,
        ),
        Source::Demo => (Preferences::default(), None),
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::i18n::Locale;
    use crate::testing;
    use crate::views::settings::terminal_choices::FontFamily;

    #[gpui::test]
    fn the_terminal_choices_are_remembered_under_electrons_key(cx: &mut TestAppContext) {
        let store = cx.update(|cx| {
            testing::app(Locale::En, cx);
            SettingsStore::get(cx)
        });

        store.update(cx, |store, cx| {
            store.set_terminal(
                TerminalChoices {
                    font_family: FontFamily::Menlo,
                    ..store.terminal()
                },
                cx,
            );
        });

        cx.update(|cx| {
            let remembered = TerminalChoices::read(recall(cx, TERMINAL_KEY).as_ref());

            assert_eq!(remembered.font_family, FontFamily::Menlo);
        });

        store.update(cx, |store, cx| store.reset_terminal(cx));
        store.read_with(cx, |store, _| assert_eq!(store.terminal(), DEFAULT));
    }

    #[gpui::test]
    fn a_preference_switched_in_the_demo_holds_for_the_run(cx: &mut TestAppContext) {
        let store = cx.update(|cx| {
            testing::app(Locale::En, cx);
            SettingsStore::get(cx)
        });

        store.update(cx, |store, cx| {
            assert!(store.preferences().notifications);
            store.set_preferences(|preferences| preferences.notifications = false, cx);
        });

        store.read_with(cx, |store, _| assert!(!store.preferences().notifications));
    }

    #[test]
    fn our_own_folder_writes_the_file_electron_wrote() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let (preferences, file) = opened(&Source::Own(folder.path().to_owned()));

        assert!(preferences.notifications);

        let mut file = file.unwrap_or_else(|| panic!("no file"));

        file.set(|preferences| preferences.launch_at_login = true)
            .unwrap_or_else(|error| panic!("{error}"));

        let (reread, _) = opened(&Source::Own(folder.path().to_owned()));

        assert!(reread.launch_at_login);
    }
}
