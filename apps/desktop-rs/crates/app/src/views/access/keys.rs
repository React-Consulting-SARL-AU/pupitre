use chrono::Datelike;
use contract::Project;
use gpui::{
    AnyElement, App, ElementId, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Window, div, prelude::FluentBuilder, px,
};
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, ConfirmButton, EmptyState, Icon, IconButton,
    IconName, Inset, Label, Menu, MenuItem, MenuTrigger, Panel, Section, SkeletonRows, TypeExt,
};

use crate::i18n::{Locale, Strings, fill, locale, t};
use crate::stores::load::Load;
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::access::create::{CreateKey, copied};
use crate::views::access::store::{
    Access, AccessKey, CopyForm, Gesture, hostnames_opened_by, opens, revoke_key,
};
use crate::views::scaffold::refused;

const HEADER: &str = "header";
const KEY: &str = "key";
const LINK: &str = "link:";

/// The keys of the server, or only those that open `project` when a project's page shows them.
pub fn keys(
    store: &Entity<Access>,
    project: Option<&str>,
    title: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let strings = t(cx);
    let dialog = window.use_keyed_state(
        SharedString::from(format!("access-create-{}", project.unwrap_or_default())),
        cx,
        {
            let project = project.map(str::to_owned);

            move |window, cx| CreateKey::new(project, window, cx)
        },
    );
    let server = Servers::get(cx).read(cx).active().map(str::to_owned);
    let projects: Vec<Project> = Snapshot::get(cx)
        .read(cx)
        .projects(server.as_deref())
        .to_vec();
    let access = store.read(cx);
    let shown: Vec<AccessKey> = access
        .keys
        .ready()
        .map(|keys| {
            keys.iter()
                .filter(|key| project.is_none_or(|project| opens(key, project)))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let ready = access.keys.ready().is_some();
    let creating = dialog.read(cx).is_open();
    let last = match &access.gesture {
        Gesture::Copied { id, .. } | Gesture::Failed { id: Some(id), .. } if !creating => {
            Some(id.clone())
        }
        _ => None,
    };

    let new_key = {
        let dialog = dialog.clone();

        Button::new("access-new", strings.access.keys_new)
            .icon(IconName::Plus)
            .size(ButtonSize::Sm)
            .disabled(!ready)
            .on_click(move |_, window, cx| {
                dialog.update(cx, |dialog, cx| dialog.show(window, cx));
            })
    };
    let mut section = Section::new(title).action(new_key);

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
            .children(
                shown
                    .iter()
                    .map(|key| key_row(store, key, &hostnames_opened_by(key, &projects), cx)),
            )
            .into_any_element(),
    };

    let refusal = access
        .refused
        .as_ref()
        .map(|(_, error)| refused("access-revoke-refused", error, cx));
    let said = last.and_then(|id| copied(&access.gesture, &id, cx));

    section
        .child(body)
        .children(refusal)
        .children(said)
        .child(dialog)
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

/// A key this computer keeps offers its copies; one kept elsewhere says why it cannot.
fn copy_control(
    store: &Entity<Access>,
    key: &AccessKey,
    hostnames: &[String],
    held: bool,
    strings: &Strings,
) -> AnyElement {
    let words = &strings.access;
    let id = key.id.clone();

    if !held {
        return IconButton::new(
            ElementId::Name(format!("access-copy-{id}").into()),
            IconName::Copy,
            words.key_elsewhere,
        )
        .variant(ButtonVariant::Discreet)
        .disabled(true)
        .into_any_element();
    }

    let menu = hostnames.iter().fold(
        Menu::new(
            ElementId::Name(format!("access-copy-{id}").into()),
            fill(words.key_copy, &[("name", &key.name)]),
            MenuTrigger::Icon(IconName::Copy),
        ),
        |menu, hostname| {
            menu.item(
                MenuItem::new(
                    format!("{LINK}{hostname}"),
                    fill(words.key_copy_link, &[("hostname", hostname)]),
                )
                .icon(IconName::Link),
            )
        },
    );
    let store = store.clone();

    menu.item(MenuItem::new(HEADER, words.key_copy_header).icon(IconName::Type))
        .item(MenuItem::new(KEY, words.key_copy_key).icon(IconName::Copy))
        .on_pick(move |choice, _, cx| {
            let (form, hostname) = match choice.as_ref() {
                HEADER => (CopyForm::Header, None),
                KEY => (CopyForm::Key, None),
                link => (CopyForm::Link, link.strip_prefix(LINK).map(str::to_owned)),
            };

            store.update(cx, |access, cx| {
                access.copy(&id, form, hostname.as_deref(), cx);
            });
        })
        .into_any_element()
}

fn key_row(store: &Entity<Access>, key: &AccessKey, hostnames: &[String], cx: &App) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let access = store.read(cx);
    let id = key.id.clone();
    let row = ElementId::Name(format!("access-key-{id}").into());
    let device = access.held.device.as_deref() == Some(id.as_str());
    let held = access.held.held.contains(&id);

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
    .working(access.is_pending(&revoke_key(&id)))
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
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .truncate()
                                .text_control()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(colors.ink)
                                .child(key.name.clone()),
                        )
                        .when(device, |line| {
                            line.child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .gap_1()
                                    .child(Icon::new(IconName::Monitor, colors.ink_3).size(11.))
                                    .child(Label::new(strings.access.key_device)),
                            )
                        }),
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
        .child(copy_control(store, key, hostnames, held, strings))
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
