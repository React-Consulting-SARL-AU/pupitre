use gpui::{
    AnyElement, App, ElementId, Entity, IntoElement, ParentElement, Styled, div,
    prelude::FluentBuilder,
};
use platform::AccountDevice;
use ui::{
    ActiveTheme, ButtonSize, ConfirmButton, CountPill, EmptyState, ErrorNotice, Icon, IconName,
    Panel, Section, SkeletonRows, TypeExt,
};

use crate::i18n::{fill, t};
use crate::stores::account::{AccountArea, Devices};
use crate::views::scaffold::account_said;

fn device_row(
    device: &AccountDevice,
    current: Option<&AccountDevice>,
    area: &Entity<AccountArea>,
    cx: &App,
) -> AnyElement {
    let strings = t(cx);
    let words = &strings.account;
    let colors = cx.theme().colors;
    let own = current.is_some_and(|held| held.id == device.id);
    let revoking = area.read(cx).revoking.clone();

    let end: AnyElement = if own {
        div()
            .text_small()
            .text_color(colors.ink_3)
            .child(words.devices_self)
            .into_any_element()
    } else {
        let (revoker, id) = (area.clone(), device.id.clone());

        ConfirmButton::new(
            ElementId::Name(format!("account-revoke-{}", device.id).into()),
            words.devices_revoke,
            fill(words.devices_revoke_question, &[("name", &device.name)]),
            words.devices_revoke,
            strings.common.cancel,
        )
        .icon(IconName::Trash2)
        .size(ButtonSize::Sm)
        .disabled(revoking.as_ref().is_some_and(|held| *held != device.id))
        .working(revoking.as_deref() == Some(device.id.as_str()))
        .on_confirm(move |_, cx| revoker.update(cx, |area, cx| area.revoke_device(&id, cx)))
        .into_any_element()
    };

    div()
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
        .child(Icon::new(IconName::Laptop, colors.ink_3).size(14.))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .text_control()
                        .text_color(colors.ink)
                        .child(div().truncate().child(device.name.clone()))
                        .when(own, |line| {
                            line.child(CountPill::new(words.devices_this_computer))
                        }),
                )
                .child(
                    div()
                        .truncate()
                        .font_data()
                        .text_caption()
                        .text_color(colors.ink_3)
                        .child(device.fingerprint.clone()),
                ),
        )
        .child(end)
        .into_any_element()
}

/// Electron's `AccountDevices`: the computers this account opens servers from; this one is left out of revoking.
pub fn devices(
    current: Option<&AccountDevice>,
    area: &Entity<AccountArea>,
    cx: &App,
) -> AnyElement {
    let strings = t(cx);
    let words = &strings.account;
    let held = area.read(cx);

    let problem = held.device_problem.as_ref().map(|error| {
        let (message, fix) = account_said(strings, error);

        ErrorNotice::new("account-device-refused", message).fix(fix)
    });

    let body: AnyElement = match &held.devices {
        Devices::Idle | Devices::Reading => {
            SkeletonRows::new("account-devices-reading", words.devices_heading, 2)
                .into_any_element()
        }
        Devices::Failed(error) => {
            let (message, fix) = account_said(strings, error);
            let reader = area.clone();

            ErrorNotice::new("account-devices-refused", message)
                .fix(fix)
                .retry(strings.common.retry, move |_, cx| {
                    reader.update(cx, |area, cx| area.read_devices(cx));
                })
                .into_any_element()
        }
        Devices::Read(listed) if listed.is_empty() => Panel::new()
            .child(EmptyState::new(words.devices_none).icon(IconName::Laptop))
            .into_any_element(),
        Devices::Read(listed) => Panel::new()
            .list()
            .children(
                listed
                    .iter()
                    .map(|device| device_row(device, current, area, cx)),
            )
            .into_any_element(),
    };

    Section::new(words.devices_heading)
        .child(body)
        .children(problem)
        .into_any_element()
}
