use gpui::{App, AppContext, Context, Entity, Global, Window};
use serde_json::json;
use ui::{Appearance as Painted, Theme};

use crate::i18n::{Locale, set_locale};
use crate::memory::{recall, remember};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn slug(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    fn parse(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.slug() == slug)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LocaleChoice {
    #[default]
    System,
    Chosen(Locale),
}

impl LocaleChoice {
    pub fn slug(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Chosen(locale) => locale.code(),
        }
    }

    fn parse(slug: &str) -> Option<Self> {
        if slug == "system" {
            Some(Self::System)
        } else {
            Locale::parse(slug).map(Self::Chosen)
        }
    }
}

const THEME_KEY: &str = "theme";
const LOCALE_KEY: &str = "locale";

/// The reader's theme and language, both switched live: every window redraws on the next frame.
pub struct Appearance {
    theme: ThemeChoice,
    locale: LocaleChoice,
    system_locale: Locale,
}

struct Held(Entity<Appearance>);

impl Global for Held {}

impl Appearance {
    /// `forced` is `--locale`: it wins over the remembered choice for this run, and is not remembered.
    pub fn init(system_locale: Locale, forced: Option<Locale>, cx: &mut App) {
        let theme = recall(cx, THEME_KEY)
            .and_then(|value| value.as_str().and_then(ThemeChoice::parse))
            .unwrap_or_default();
        let locale = forced.map(LocaleChoice::Chosen).unwrap_or_else(|| {
            recall(cx, LOCALE_KEY)
                .and_then(|value| value.as_str().and_then(LocaleChoice::parse))
                .unwrap_or_default()
        });

        let appearance = cx.new(|_| Self {
            theme,
            locale,
            system_locale,
        });

        set_locale(appearance.read(cx).resolved_locale(), cx);
        cx.set_global(Held(appearance));
    }

    pub fn get(cx: &App) -> Entity<Self> {
        cx.global::<Held>().0.clone()
    }

    pub fn theme(&self) -> ThemeChoice {
        self.theme
    }

    pub fn locale(&self) -> LocaleChoice {
        self.locale
    }

    pub fn resolved_locale(&self) -> Locale {
        match self.locale {
            LocaleChoice::System => self.system_locale,
            LocaleChoice::Chosen(locale) => locale,
        }
    }

    /// Once per window, before its first frame: painted now, then again whenever the system changes.
    pub fn watch(window: &mut Window, cx: &mut App) {
        let theme = Self::get(cx).read(cx).theme;

        paint(theme, window, cx);

        window
            .observe_window_appearance(|window, cx| {
                let theme = Self::get(cx).read(cx).theme;

                paint(theme, window, cx);
            })
            .detach();
    }

    pub fn set_theme(&mut self, theme: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.theme = theme;
        remember(cx, [(THEME_KEY, json!(theme.slug()))]);
        paint(theme, window, cx);
        cx.notify();
    }

    pub fn set_locale(&mut self, locale: LocaleChoice, cx: &mut Context<Self>) {
        self.locale = locale;
        remember(cx, [(LOCALE_KEY, json!(locale.slug()))]);
        set_locale(self.resolved_locale(), cx);
        cx.refresh_windows();
        cx.notify();
    }
}

fn paint(theme: ThemeChoice, window: &Window, cx: &mut App) {
    let painted = match theme {
        ThemeChoice::System => window.appearance().into(),
        ThemeChoice::Light => Painted::Light,
        ThemeChoice::Dark => Painted::Dark,
    };

    Theme::apply(painted, cx);
}
