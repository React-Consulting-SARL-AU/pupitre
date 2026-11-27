use chrono::Datelike;
use gpui::{
    AnyElement, App, ElementId, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Styled, div, px,
};
use ui::{
    ActiveTheme, ButtonSize, ButtonVariant, ConfirmButton, EmptyState, IconButton, IconName, Inset,
    Panel, Section, SkeletonRows, TypeExt,
};

use crate::i18n::{Locale, Strings, fill, locale, t};
use crate::stores::load::Load;
use crate::views::access::store::{Access, AccessKey, opens, revoke_key};
use crate::views::scaffold::refused;

/// The keys of the server, or only those that open `project` when a project's page shows them.
pub fn keys(
    store: &Entity<Access>,
    project: Option<&str>,
    title: &'static str,
    cx: &App,
) -> impl IntoElement {
    let strings = t(cx);
    let access = store.read(cx);

    let shown: Vec<&AccessKey> = access
        .keys
        .ready()
        .map(|keys| {
            keys.iter()
                .filter(|key| project.is_none_or(|project| opens(key, project)))
                .collect()
        })
        .unwrap_or_default();

    let mut section = Section::new(title);

    if !shown.is_empty() {
        section = section.aside(
            div()
                .font_data()
                .text_small()
                .text_color(cx.theme().colors.ink_3)
                .child(shown.len().to_string()),
        );
    }

    let body: AnyElement = match &access.keys {
        Load::Loading => {
            SkeletonRows::new("access-reading", strings.access.keys_reading, 2).into_any_element()
        }
        Load::Refused(error) => {
            let store = store.clone();

            refused("access-refused", error, cx)
                .retry(strings.common.retry, move |_, cx| {
                    store.update(cx, |access, cx| access.reread(cx));
                })
                .into_any_element()
        }
        Load::Ready(_) if shown.is_empty() => Panel::new()
            .inset(Inset::Lg)
            .child(
                EmptyState::new(strings.access.keys_none)
                    .icon(IconName::KeyRound)
                    .detail(strings.access.keys_none_detail),
            )
            .into_any_element(),
        Load::Ready(_) => Panel::new()
            .list()
            .children(shown.iter().map(|key| key_row(store, key, cx)))
            .into_any_element(),
    };

    let refusal = access
        .refused
        .as_ref()
        .map(|(_, error)| refused("access-revoke-refused", error, cx));

    section.child(body).children(refusal)
}

fn scope(strings: &Strings, key: &AccessKey) -> String {
    match key.projects.as_deref() {
        None => strings.access.key_scope_all.to_owned(),
        Some([only]) => fill(strings.access.key_scope_one, &[("name", only)]),
        Some(projects) => fill(
            strings.access.key_scope_many,
            &[("count", &projects.len().to_string())],
        ),
    }
}

/// Electron's `dated`: the day and the time of day, in the reader's language and clock.
pub fn dated(locale: Locale, stamp: &str) -> String {
    let Ok(moment) = chrono::DateTime::parse_from_rfc3339(stamp) else {
        return stamp.to_owned();
    };
    let local = moment.with_timezone(&chrono::Local);
    let month = locale.strings().access.months[local.month0() as usize];

    match locale {
        Locale::En => format!(
            "{month} {}, {}",
            local.format("%-d, %Y"),
            local.format("%-I:%M %p")
        ),
        Locale::Fr => format!(
            "{} {month} {}, {}",
            local.format("%-d"),
            local.format("%Y"),
            local.format("%H:%M")
        ),
    }
}

fn key_row(store: &Entity<Access>, key: &AccessKey, cx: &App) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let id = key.id.clone();
    let row = ElementId::Name(format!("access-key-{id}").into());

    let copy = IconButton::new(
        ElementId::Name(format!("access-copy-{id}").into()),
        IconName::Copy,
        strings.access.key_elsewhere,
    )
    .variant(ButtonVariant::Discreet)
    .disabled(true);

    let revoker = store.clone();
    let revoked = id.clone();
    let revoke = ConfirmButton::new(
        ElementId::Name(format!("access-revoke-{id}").into()),
        strings.access.key_revoke_confirm,
        fill(strings.access.key_revoke_question, &[("name", &key.name)]),
        strings.access.key_revoke_confirm,
        strings.common.cancel,
    )
    .variant(ButtonVariant::Discreet)
    .icon(IconName::Trash2)
    .size(ButtonSize::Sm)
    .working(store.read(cx).is_pending(&revoke_key(&id)))
    .on_confirm(move |_, cx| {
        let id = revoked.clone();

        revoker.update(cx, |access, cx| access.revoke(id, cx));
    });

    div()
        .id(row)
        .flex()
        .items_center()
        .gap_4()
        .px_5()
        .py(px(14.))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .truncate()
                        .text_control()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.ink)
                        .child(key.name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(div().truncate().font_data().child(scope(strings, key)))
                        .child(div().px(px(6.)).text_color(colors.ink_4).child("·"))
                        .child(div().truncate().child(fill(
                            strings.access.key_created,
                            &[("date", &dated(locale(cx), &key.created_at))],
                        ))),
                ),
        )
        .child(copy)
        .child(revoke)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_dated_in_the_readers_language() {
        let english = dated(Locale::En, "2026-11-20T09:30:00Z");
        let french = dated(Locale::Fr, "2026-11-20T09:30:00Z");

        assert!(english.starts_with("Nov 2"), "{english}");
        assert!(english.contains("2026"));
        assert!(french.contains("nov. 2026"), "{french}");
        assert_eq!(dated(Locale::En, "not a date"), "not a date");
    }
}
