//! Electron's `ConfigConnectionBlock`: the account a service needs, connected from where its questions are asked.
//! The cards and the zones belong to the connections screen; it hands them over through [`provide`].

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Global, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Window, div, relative,
};
use serde_json::Value;
use ui::scale::u;
use ui::tokens::RADIUS_MD;
use ui::{ActiveTheme, Field, FieldText, Select, TypeExt};

use super::screen::ConfigScreen;
use crate::i18n::t;
use crate::views::catalog::manifest::Module;

const CLOUDFLARE: &str = "cloudflare";
const DOMAIN: &str = "domain";

/// What the connections screen gives the configuration of a service that needs an account.
pub trait ConnectionCards {
    /// False for a kind a newer agent names: nothing is drawn rather than a token asked for.
    fn knows(&self, kind: &str) -> bool;
    fn connected(&self, kind: &str, cx: &App) -> bool;
    /// The compact card of the account `module` needs, the bucket's own for a backup.
    fn card(&self, kind: &str, module: &Module, window: &mut Window, cx: &mut App) -> AnyElement;
    /// The names of the connected Cloudflare account's zones, read on the first ask.
    fn zones(&self, cx: &mut App) -> Vec<SharedString>;
}

struct Provided(Rc<dyn ConnectionCards>);

impl Global for Provided {}

pub fn provide(cards: Rc<dyn ConnectionCards>, cx: &mut App) {
    cx.set_global(Provided(cards));
}

fn provided(cx: &App) -> Option<Rc<dyn ConnectionCards>> {
    cx.try_global::<Provided>().map(|held| held.0.clone())
}

impl ConfigScreen {
    pub(super) fn connection_block(
        &mut self,
        module: &Module,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let kind = module.connection.clone()?;
        let cards = provided(cx).filter(|cards| cards.knows(&kind))?;
        let colors = cx.theme().colors;
        let words = &t(cx).config;
        let connected = cards.connected(&kind, cx);
        let picks_zone = kind == CLOUDFLARE && connected;
        let note = |text: &'static str| {
            div()
                .font_ui()
                .text_small()
                .line_height(relative(1.625))
                .child(text)
        };
        let mut block = div()
            .debug_selector({
                let kind = kind.clone();
                move || format!("config-connection-{kind}")
            })
            .flex()
            .flex_col()
            .gap_3()
            .rounded(u(RADIUS_MD))
            .bg(colors.sunken)
            .p_4();

        if !connected {
            block = block.child(note(words.connection_required).text_color(colors.ink_2));
        }

        block = block.child(cards.card(&kind, module, window, cx));

        if picks_zone {
            let zones = cards.zones(cx);

            block = block.child(if zones.is_empty() {
                note(t(cx).connections.zone_none)
                    .text_color(colors.warn)
                    .into_any_element()
            } else {
                self.zone_field(&module.id, &zones, cx)
            });
        }

        Some(block.into_any_element())
    }

    /// The value stays the zone's name, so the manifest's `domain` field still gets a plain domain.
    fn zone_field(
        &mut self,
        module: &str,
        zones: &[SharedString],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let words = &t(cx).connections;
        let held = self
            .store
            .read(cx)
            .values
            .get(module)
            .and_then(|values| values.get(DOMAIN))
            .and_then(Value::as_str)
            .filter(|domain| zones.iter().any(|zone| zone.as_ref() == *domain))
            .unwrap_or_default()
            .to_owned();
        let owner = module.to_owned();
        let mut select = Select::new(
            SharedString::from(format!("config-{module}.zone")),
            words.zone_label,
            held,
        )
        .placeholder(words.zone_pick)
        .text(FieldText::Data)
        .on_change(cx.listener(move |screen, picked: &SharedString, _, cx| {
            let domain = Value::String(picked.to_string());

            screen.store.update(cx, |store, cx| {
                store.set_value(&owner, DOMAIN, domain, cx);
            });
        }));

        for zone in zones {
            select = select.option(zone.clone(), zone.clone());
        }

        div()
            .debug_selector(|| "config-zone".to_owned())
            .child(Field::new(words.zone_label, select).help(words.zone_help))
            .into_any_element()
    }
}
