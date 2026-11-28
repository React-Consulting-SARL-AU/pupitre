use gpui::{App, IntoElement, ParentElement, Styled, div};
use ui::scale::u;
use ui::{ActiveTheme, Appearance as Painted, Field, Inset, Panel, Section, Select};

use crate::i18n::{Locale, fill, t};
use crate::stores::appearance::{Appearance, LocaleChoice, ThemeChoice};

pub fn appearance(cx: &App) -> impl IntoElement {
    let words = &t(cx).settings;
    let held = Appearance::get(cx).read(cx);
    let shown = match cx.theme().appearance {
        Painted::Light => words.resolved_light,
        Painted::Dark => words.resolved_dark,
    };

    let theme_label = |choice: ThemeChoice| match choice {
        ThemeChoice::System => words.theme_system,
        ThemeChoice::Light => words.theme_light,
        ThemeChoice::Dark => words.theme_dark,
    };
    let theme = ThemeChoice::ALL
        .into_iter()
        .fold(
            Select::new(
                "settings-theme",
                words.appearance_theme_label,
                held.theme().slug(),
            ),
            |select, choice| select.option(choice.slug(), theme_label(choice)),
        )
        .on_change(|picked, window, cx| {
            let Some(choice) = ThemeChoice::ALL
                .into_iter()
                .find(|choice| choice.slug() == picked.as_ref())
            else {
                return;
            };

            Appearance::get(cx).update(cx, |appearance, cx| {
                appearance.set_theme(choice, window, cx);
            });
        });

    let languages = [
        (LocaleChoice::System, words.language_system),
        (LocaleChoice::Chosen(Locale::En), words.language_en),
        (LocaleChoice::Chosen(Locale::Fr), words.language_fr),
    ];
    let language = languages
        .into_iter()
        .fold(
            Select::new(
                "settings-language",
                words.language_label,
                held.locale().slug(),
            ),
            |select, (choice, label)| select.option(choice.slug(), label),
        )
        .on_change(move |picked, _, cx| {
            let Some((choice, _)) = languages
                .into_iter()
                .find(|(choice, _)| choice.slug() == picked.as_ref())
            else {
                return;
            };

            Appearance::get(cx).update(cx, |appearance, cx| appearance.set_locale(choice, cx));
        });

    Section::new(words.section_appearance).child(
        Panel::new().inset(Inset::Lg).child(
            div()
                .grid()
                .grid_cols(2)
                .gap(u(24.))
                .child(
                    Field::new(words.appearance_theme_label, theme)
                        .help(fill(words.appearance_currently, &[("theme", shown)])),
                )
                .child(Field::new(words.language_label, language)),
        ),
    )
}
