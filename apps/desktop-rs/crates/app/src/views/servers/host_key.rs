use data::host_keys::{HostKeyDecision, SystemSsh, host_key, trust_reinstalled};
use data::servers::{Server, ServersStore};
use gpui::{
    AnyElement, App, AppContext, Context, Entity, FontWeight, Global, IntoElement, ParentElement,
    Styled, Task, div, relative,
};
use ui::scale::u;
use ui::{ActiveTheme, Button, ButtonVariant, Icon, IconName, Label, Panel, TypeExt};

use super::phrase::Phrase;
use super::store::ServersArea;
use crate::i18n::{fill, t};
use crate::runtime::sudo::SudoPasswords;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostKeyState {
    Unknown,
    Changed {
        server_id: String,
        expected: String,
        observed: Option<String>,
    },
}

/// The pin of the active server, checked against what it presents; a first contact is pinned silently.
pub struct HostKeys {
    pub state: HostKeyState,
    pub trusting: bool,
    checking: Option<Task<()>>,
}

struct Held(Entity<HostKeys>);

impl Global for Held {}

impl HostKeys {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let keys = cx.new(|_| Self {
            state: HostKeyState::Unknown,
            trusting: false,
            checking: None,
        });

        cx.set_global(Held(keys.clone()));
        keys
    }

    /// `ssh-keyscan` reaches the network: the check runs off the interface thread.
    pub fn check(&mut self, server_id: &str, cx: &mut Context<Self>) {
        let area = ServersArea::get(cx);
        let Some((file, paths)) = area.read(cx).host_file() else {
            return;
        };
        let id = server_id.to_owned();

        self.checking = Some(cx.spawn(async move |this, cx| {
            let asked = id.clone();
            let decision = cx
                .background_executor()
                .spawn(async move {
                    let mut store = ServersStore::open(file).ok()?;

                    host_key(&mut store, &SystemSsh, &paths, &asked).ok()
                })
                .await;

            let _ = this.update(cx, |keys, cx| {
                keys.state = match decision {
                    Some(HostKeyDecision::Changed { expected, observed }) => {
                        HostKeyState::Changed {
                            server_id: id,
                            expected,
                            observed,
                        }
                    }
                    _ => HostKeyState::Unknown,
                };

                area.update(cx, |area, cx| area.reread(cx));
                cx.notify();
            });
        }));
    }

    /// A new host key is a new machine: nothing held for the old one carries over.
    pub fn trust_reinstalled(&mut self, server_id: &str, cx: &mut Context<Self>) {
        let area = ServersArea::get(cx);
        let Some((file, paths)) = area.read(cx).host_file() else {
            return;
        };
        let id = server_id.to_owned();

        SudoPasswords::get(cx).forget(server_id, cx);
        self.trusting = true;
        cx.notify();

        self.checking = Some(cx.spawn(async move |this, cx| {
            let asked = id.clone();
            let trusted = cx
                .background_executor()
                .spawn(async move {
                    let mut store = ServersStore::open(file).map_err(|error| error.to_string())?;

                    trust_reinstalled(&mut store, &SystemSsh, &paths, &asked)
                        .map_err(|error| error.to_string())
                })
                .await;

            if let Err(error) = trusted {
                log::warn!("the new host key of {id} was not trusted: {error}");
            }

            let _ = this.update(cx, |keys, cx| {
                keys.trusting = false;
                keys.state = HostKeyState::Unknown;
                area.update(cx, |area, cx| area.reread(cx));
                cx.notify();
            });
        }));
    }

    /// Dismissing changes nothing on disk: the old fingerprint stays pinned.
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.state = HostKeyState::Unknown;
        cx.notify();
    }
}

fn fingerprint(label: &'static str, value: String, cx: &App) -> gpui::Div {
    div().min_w_0().child(Label::new(label)).child(
        div()
            .mt_1()
            .font_data()
            .text_small()
            .line_height(relative(1.625))
            .text_color(cx.theme().colors.ink_2)
            .child(value),
    )
}

/// No "continue anyway": the app cannot tell a reinstallation from an impostor.
pub fn host_key_alert(servers: &[Server], cx: &mut App) -> Option<AnyElement> {
    let keys = HostKeys::get(cx);
    let HostKeyState::Changed {
        server_id,
        expected,
        observed,
    } = keys.read(cx).state.clone()
    else {
        return None;
    };

    let strings = t(cx);
    let words = &strings.servers;
    let colors = cx.theme().colors;
    let name = servers
        .iter()
        .find(|server| server.id == server_id)
        .map_or_else(|| server_id.clone(), |server| server.name.clone());
    let trusting = keys.read(cx).trusting;
    let (trust, cancel) = (keys.clone(), keys);
    let (said, fix) = Phrase::HostKeyChanged.said(strings);

    Some(
        Panel::new()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .mt(u(2.))
                            .child(Icon::new(IconName::ShieldAlert, colors.danger).size(16.)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(colors.ink)
                                    .child(fill(words.host_key_title, &[("name", &name)])),
                            )
                            .child(
                                div()
                                    .mt(u(6.))
                                    .line_height(relative(1.625))
                                    .text_color(colors.ink_2)
                                    .child(said),
                            )
                            .child(
                                div()
                                    .mt(u(20.))
                                    .grid()
                                    .grid_cols(2)
                                    .gap(u(20.))
                                    .child(fingerprint(words.host_key_expected, expected, cx))
                                    .child(fingerprint(
                                        words.host_key_observed,
                                        observed.unwrap_or_else(|| {
                                            words.host_key_observed_missing.to_owned()
                                        }),
                                        cx,
                                    )),
                            )
                            .children(fix.map(|fix| {
                                div()
                                    .mt(u(20.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .line_height(relative(1.625))
                                    .text_color(colors.ink)
                                    .child(fix)
                            }))
                            .child(
                                div()
                                    .mt(u(20.))
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Button::new(
                                            "servers-host-key-reinstalled",
                                            words.host_key_reinstalled,
                                        )
                                        .variant(ButtonVariant::Danger)
                                        .loading(trusting)
                                        .on_click(
                                            move |_, _, cx| {
                                                trust.update(cx, |keys, cx| {
                                                    keys.trust_reinstalled(&server_id, cx);
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        Button::new(
                                            "servers-host-key-cancel",
                                            strings.common.cancel,
                                        )
                                        .variant(ButtonVariant::Discreet)
                                        .on_click(
                                            move |_, _, cx| {
                                                cancel.update(cx, |keys, cx| keys.dismiss(cx));
                                            },
                                        ),
                                    ),
                            ),
                    ),
            )
            .into_any_element(),
    )
}
