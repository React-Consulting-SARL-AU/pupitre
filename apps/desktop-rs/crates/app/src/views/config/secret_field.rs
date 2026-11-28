use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Styled, Window, div, prelude::FluentBuilder,
};
use ui::scale::u;
use ui::tokens::RADIUS_SM;
use ui::{ActiveTheme, Button, ButtonSize, ButtonVariant, FieldText, IconName, TextField, TypeExt};

use super::screen::{Binding, ConfigScreen};
use crate::i18n::t;
use crate::views::catalog::manifest::FieldSpec;

impl ConfigScreen {
    /// A secret is typed into the vault and never read back; a generated one is shown once, on demand.
    pub(super) fn secret_field(
        &mut self,
        module: &str,
        field: &FieldSpec,
        key: &str,
        wrong: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let words = &t(cx).config;
        let catalog = self.store.read(cx);
        let mark = catalog
            .secrets
            .get(module)
            .and_then(|marks| marks.get(key))
            .copied()
            .unwrap_or_default();
        let held = catalog
            .held
            .get(module)
            .is_some_and(|keys| keys.iter().any(|one| one == key));
        let name = format!("{module}.{key}");
        let (owner, slot) = (module.to_owned(), key.to_owned());

        let regenerate = |label: &'static str, id: String, cx: &mut Context<Self>| {
            let (owner, slot) = (owner.clone(), slot.clone());

            Button::new(id, label)
                .icon(IconName::RefreshCw)
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Discreet)
                .on_click(cx.listener(move |screen, _, _, cx| {
                    screen.shown.remove(&format!("{owner}.{slot}"));
                    screen
                        .store
                        .update(cx, |store, cx| store.generate(&owner, &slot, cx));
                }))
        };

        if mark.generated {
            let shown = self.shown.get(&name).cloned();
            let reveal = {
                let (owner, slot, name) = (owner.clone(), slot.clone(), name.clone());

                Button::new(format!("config-show-{name}"), words.secret_show_once)
                    .icon(IconName::Eye)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(move |screen, _, _, cx| {
                        let value = screen
                            .store
                            .update(cx, |store, cx| store.reveal(&owner, &slot, cx));

                        if let Some(value) = value {
                            screen.shown.insert(name.clone(), value);
                        }
                    }))
            };

            return div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .font_data()
                                .text_small()
                                .text_color(colors.ink_3)
                                .child(words.secret_generated),
                        )
                        .when(!mark.revealed, |row| row.child(reveal))
                        .child(regenerate(
                            words.secret_regenerate,
                            format!("config-regenerate-{name}"),
                            cx,
                        )),
                )
                .when_some(shown.clone(), |column, value| {
                    column.child(
                        div()
                            .px_2p5()
                            .py_2()
                            .rounded(u(RADIUS_SM))
                            .border_1()
                            .border_color(colors.line_strong)
                            .bg(colors.sunken)
                            .font_data()
                            .text_small()
                            .text_color(colors.ink)
                            .child(value),
                    )
                })
                .when(mark.revealed && shown.is_none(), |column| {
                    column.child(
                        div()
                            .font_ui()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(words.secret_shown),
                    )
                })
                .into_any_element();
        }

        let placeholder = if mark.filled {
            words.secret_saved
        } else if held {
            words.secret_kept
        } else {
            words.secret_paste
        };
        let input = self.input(
            module,
            key,
            Binding::Secret(placeholder.to_owned()),
            String::new(),
            window,
            cx,
        );

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(TextField::line(&input).text(FieldText::Data).wrong(wrong))
            .when(field.generate, |column| {
                column.child(div().child(regenerate(
                    words.secret_generate,
                    format!("config-generate-{name}"),
                    cx,
                )))
            })
            .into_any_element()
    }
}
