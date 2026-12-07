use std::collections::BTreeMap;

use gpui::{AnyElement, App, Entity, IntoElement, ParentElement, Styled, div};
use ui::scale::u;
use ui::tokens::SPACE_GUTTER;
use ui::{Callout, CalloutTone, Section};

use super::module_card::module_card;
use super::selection::{Blocked, CategoryGroup};
use super::store::Catalog;
use super::words::{blocked_text, category_name};
use crate::i18n;

pub fn category_section(
    group: &CategoryGroup,
    selected: &[String],
    blocked: &BTreeMap<String, Blocked>,
    columns: u16,
    store: &Entity<Catalog>,
    cx: &App,
) -> AnyElement {
    let locale = i18n::locale(cx);
    let cards = group.modules.iter().map(|module| {
        let reason = blocked.get(&module.id).map(|why| blocked_text(locale, why));

        module_card(module, selected.contains(&module.id), reason, store, cx)
    });

    let words = &locale.strings().catalog;
    let exposure_note = (group.category == "exposure").then(|| {
        Callout::new(CalloutTone::Info, words.exposure_optional)
            .fix(Some(words.exposure_optional_detail))
    });

    Section::new(category_name(locale, group.category))
        .children(exposure_note)
        .child(
            div()
                .grid()
                .grid_cols(columns)
                .gap(u(SPACE_GUTTER))
                .children(cards),
        )
        .into_any_element()
}
