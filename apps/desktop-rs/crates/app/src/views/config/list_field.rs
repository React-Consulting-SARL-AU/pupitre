use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Styled, Window, div, prelude::FluentBuilder,
};
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, FieldText, Flush, IconButton, IconName,
    TextField, TypeExt, beside_field,
};

use super::screen::{Binding, ConfigScreen};
use crate::i18n::{fill, t};
use crate::views::catalog::manifest::FieldSpec;
use crate::views::catalog::secrets::item_key;

impl ConfigScreen {
    /// One line per value within the manifest's bounds; a secret rank goes to the vault as `<key>.<rank>`.
    pub(super) fn list_field(
        &mut self,
        module: &str,
        field: &FieldSpec,
        wrong: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let words = &t(cx).config;
        let least = field.min.unwrap_or(0).max(i64::from(field.required)) as usize;
        let most = field.max.map(|max| max as usize);
        let values = self.items(module, &field.key, cx);
        let rows = values.len().max(least).max(1);
        let mut items: Vec<String> = values.clone();

        items.resize(rows, String::new());

        let lines: Vec<AnyElement> = (0..rows)
            .map(|index| {
                let key = item_key(&field.key, index);
                let control = if field.secret_items() {
                    self.secret_field(module, field, &key, false, window, cx)
                } else {
                    let input = self.input(
                        module,
                        &key,
                        Binding::Item(index),
                        items[index].clone(),
                        window,
                        cx,
                    );

                    TextField::line(&input)
                        .text(FieldText::Data)
                        .wrong(wrong)
                        .into_any_element()
                };
                let removed = {
                    let (owner, list, items) =
                        (module.to_owned(), field.key.clone(), items.clone());

                    IconButton::new(
                        format!("config-remove-{module}.{key}"),
                        IconName::X,
                        fill(
                            words.list_remove,
                            &[("label", &field.label), ("index", &(index + 1).to_string())],
                        ),
                    )
                    .variant(ButtonVariant::Discreet)
                    .on_click(cx.listener(move |screen, _, _, cx| {
                        let kept = items
                            .iter()
                            .enumerate()
                            .filter(|(at, _)| *at != index)
                            .map(|(_, item)| item.clone())
                            .collect();

                        screen.forget_items(&owner, &list);
                        screen.set_items(&owner, &list, kept, cx);
                    }))
                };

                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(control))
                    .when(rows > least, |line| line.child(beside_field(removed)))
                    .into_any_element()
            })
            .collect();

        let bounds = match (least, most) {
            (0, Some(max)) => fill(words.list_up_to, &[("max", &max.to_string())]),
            (0, None) => fill(words.list_up_to, &[("max", "n")]),
            (min, max) => fill(
                words.list_between,
                &[
                    ("min", &min.to_string()),
                    (
                        "max",
                        &max.map_or_else(|| "n".to_owned(), |max| max.to_string()),
                    ),
                ],
            ),
        };
        let add = {
            let (owner, list, mut grown) = (module.to_owned(), field.key.clone(), items.clone());

            grown.push(String::new());

            Button::new(format!("config-add-{module}.{}", field.key), words.list_add)
                .icon(IconName::Plus)
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Discreet)
                .flush(Flush::Start)
                .on_click(cx.listener(move |screen, _, _, cx| {
                    screen.set_items(&owner, &list, grown.clone(), cx);
                }))
        };

        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(lines)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when(most.is_none_or(|most| rows < most), |row| row.child(add))
                    .child(
                        div()
                            .font_data()
                            .text_caption()
                            .text_color(colors.ink_3)
                            .child(bounds),
                    ),
            )
            .into_any_element()
    }
}
