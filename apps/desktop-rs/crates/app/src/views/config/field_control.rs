use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div};
use serde_json::Value;
use ui::{CheckLine, Field, FieldText, Hint, NumberField, Select, TextField};

use super::screen::{Binding, ConfigScreen};
use crate::i18n::{fill, t};
use crate::views::catalog::manifest::{FieldSpec, Kind, Module};
use crate::views::catalog::selection::is_required;

/// A git identity is prose; ports, paths and versions are data.
const PROSE_KEYS: [&str; 1] = ["git_name"];

fn text_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

impl ConfigScreen {
    fn value(&self, module: &str, key: &str, cx: &gpui::App) -> Option<Value> {
        self.store
            .read(cx)
            .values
            .get(module)
            .and_then(|values| values.get(key))
            .cloned()
    }

    fn set(&mut self, module: &str, key: &str, value: Value, cx: &mut Context<Self>) {
        self.store
            .update(cx, |store, cx| store.set_value(module, key, value, cx));
    }

    /// One field of a manifest in its frame: its control by kind, its help, its ⓘ, and its refusal under it.
    pub(super) fn field_control(
        &mut self,
        module: &Module,
        field: &FieldSpec,
        problem: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let words = &t(cx).config;
        let wrong = problem.is_some();
        let control = match field.kind() {
            Kind::Secret => self.secret_field(&module.id, field, &field.key, wrong, window, cx),
            Kind::List => self.list_field(&module.id, field, wrong, window, cx),
            Kind::Versions => self.versions_field(&module.id, field, wrong, cx),
            _ => self.value_control(&module.id, field, wrong, window, cx),
        };

        let mut frame = Field::new(field.label.clone(), control).required(is_required(field));

        if let Some(help) = &field.help {
            frame = frame.help(help.clone());
        }

        if let Some(hint) = &field.hint {
            let mut bubble = Hint::new(
                SharedString::from(format!("config-hint-{}.{}", module.id, field.key)),
                fill(words.hint_about, &[("label", &field.label)]),
                hint.text.clone(),
            );

            if let Some(url) = hint.url.clone() {
                bubble = bubble.link(words.hint_open, move |_, cx| cx.open_url(&url));
            }

            frame = frame.hint(bubble);
        }

        div()
            .min_w_0()
            .child(frame.problem(problem))
            .into_any_element()
    }

    fn value_control(
        &mut self,
        module: &str,
        field: &FieldSpec,
        wrong: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = format!("config-{module}.{}", field.key);
        let text = if PROSE_KEYS.contains(&field.key.as_str()) {
            FieldText::Prose
        } else {
            FieldText::Data
        };
        let value = self.value(module, &field.key, cx);
        let (owner, key) = (module.to_owned(), field.key.clone());

        match field.kind() {
            Kind::Boolean => {
                let screen = cx.entity().downgrade();

                CheckLine::new(
                    SharedString::from(name),
                    field.label.clone(),
                    value == Some(Value::Bool(true)),
                )
                .on_change(move |checked, _, cx| {
                    let _ = screen.update(cx, |screen, cx| {
                        screen.set(&owner, &key, Value::Bool(checked), cx);
                    });
                })
                .into_any_element()
            }
            Kind::Select | Kind::Version => {
                let mut select = Select::new(
                    SharedString::from(name),
                    field.label.clone(),
                    text_of(value.as_ref()),
                )
                .text(text)
                .wrong(wrong)
                .on_change(cx.listener(
                    move |screen, picked: &SharedString, _, cx| {
                        screen.set(&owner, &key, Value::String(picked.to_string()), cx);
                    },
                ));

                for option in &field.options {
                    select = select.option(option.clone(), option.clone());
                }

                select.into_any_element()
            }
            Kind::Number => {
                let input = self.input(
                    module,
                    &field.key,
                    Binding::Number,
                    text_of(value.as_ref()),
                    window,
                    cx,
                );
                let strings = t(cx);

                NumberField::new(
                    &input,
                    fill(strings.common.decrease, &[("label", &field.label)]),
                    fill(strings.common.increase, &[("label", &field.label)]),
                )
                .wrong(wrong)
                .into_any_element()
            }
            _ => {
                let input = self.input(
                    module,
                    &field.key,
                    Binding::Text,
                    text_of(value.as_ref()),
                    window,
                    cx,
                );

                TextField::line(&input)
                    .text(text)
                    .wrong(wrong)
                    .into_any_element()
            }
        }
    }
}
