use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div,
    prelude::FluentBuilder,
};
use serde_json::Value;
use ui::{ActiveTheme, CheckLine};

use super::screen::ConfigScreen;
use crate::i18n::{fill, t};
use crate::views::catalog::manifest::FieldSpec;
use crate::views::catalog::selection::default_version;

impl ConfigScreen {
    /// A box per version, the first ticked called the default; unticking the last is refused by the contract.
    pub(super) fn versions_field(
        &mut self,
        module: &str,
        field: &FieldSpec,
        wrong: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let words = &t(cx).config;
        let chosen = self.items(module, &field.key, cx);
        let fallback = default_version(field, &chosen);

        let lines = field.options.iter().map(|version| {
            let label = if Some(version) == fallback.as_ref() {
                fill(words.versions_default, &[("version", version)])
            } else {
                version.clone()
            };
            let screen = cx.entity().downgrade();
            let (owner, key, options, chosen, version) = (
                module.to_owned(),
                field.key.clone(),
                field.options.clone(),
                chosen.clone(),
                version.clone(),
            );

            div().flex().items_center().gap_2().child(
                CheckLine::new(
                    SharedString::from(format!("config-{owner}.{key}.{version}")),
                    label,
                    chosen.contains(&version),
                )
                .small()
                .on_change(move |checked, _, cx| {
                    let next: Vec<Value> = options
                        .iter()
                        .filter(|option| {
                            if **option == version {
                                checked
                            } else {
                                chosen.contains(option)
                            }
                        })
                        .map(|option| Value::String(option.clone()))
                        .collect();

                    let _ = screen.update(cx, |screen, cx| {
                        screen.store.update(cx, |store, cx| {
                            store.set_value(&owner, &key, Value::Array(next), cx)
                        });
                    });
                }),
            )
        });

        div()
            .flex()
            .flex_col()
            .gap_2()
            .text_color(colors.ink)
            .when(wrong, |column| column.text_color(colors.danger))
            .children(lines)
            .into_any_element()
    }
}
