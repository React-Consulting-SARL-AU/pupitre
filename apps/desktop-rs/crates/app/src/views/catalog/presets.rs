use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, relative,
};
use ui::scale::u;
use ui::tokens::SPACE_GUTTER;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, ConfirmDialog, Icon, IconName, Inset, Label,
    Panel, RadioGroup, RadioOption, Section, ServiceLogo, TypeExt,
};

use super::screen::{CatalogScreen, Replacing};
use super::selection::{PresetOffer, dropped_by, preset_offers, with_choice};
use crate::i18n::{self, fill, t};

/// "None" is an answer, not a cancel: cancelling drops the whole preset.
const NONE: &str = "";

impl CatalogScreen {
    fn brings(offer: &PresetOffer, cx: &Context<Self>) -> String {
        let words = &t(cx).catalog;

        if offer.brings_nothing() {
            return words.presets_nothing.to_owned();
        }

        if !offer.adds.is_empty() {
            return offer
                .adds
                .iter()
                .map(|module| module.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
        }

        if offer.choices.is_empty() {
            words.presets_core_only.to_owned()
        } else {
            i18n::locale(cx).plural(words.presets_chooses, offer.choices.len())
        }
    }

    fn pick(&mut self, preset: &str, cx: &mut Context<Self>) {
        let catalog = self.store.read(cx);
        let Some(view) = catalog.view() else {
            return;
        };
        let offers = preset_offers(
            &view.modules,
            &view.presets,
            &catalog.selected,
            &catalog.installed,
            catalog.probe.as_ref(),
        );
        let Some(offer) = offers.iter().find(|offer| offer.preset.id == preset) else {
            return;
        };

        if let Some(first) = offer.choices.first() {
            self.choice = first.id.clone().into();
            self.asking = Some(preset.to_owned());
            cx.notify();
            return;
        }

        self.apply(preset, None, cx);
    }

    /// Asks first when the preset would drop what was ticked, since the values typed for it go too.
    fn apply(&mut self, preset: &str, chosen: Option<String>, cx: &mut Context<Self>) {
        let catalog = self.store.read(cx);
        let Some(view) = catalog.view() else {
            return;
        };
        let Some(found) = view.presets.iter().find(|one| one.id == preset) else {
            return;
        };
        let lost: Vec<String> = dropped_by(
            &view.modules,
            &with_choice(found, chosen.as_deref()),
            &catalog.selected,
            &catalog.installed,
            catalog.probe.as_ref(),
        )
        .iter()
        .map(|module| module.name.clone())
        .collect();

        if lost.is_empty() {
            self.store.update(cx, |store, cx| {
                store.use_preset(preset, chosen.as_deref(), cx)
            });
            return;
        }

        self.replacing = Some(Replacing {
            preset: preset.to_owned(),
            chosen,
            lost,
        });
        cx.notify();
    }

    pub(super) fn presets(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let colors = cx.theme().colors;
        let words = &t(cx).catalog;
        let catalog = self.store.read(cx);
        let view = catalog.view()?;
        let offers = preset_offers(
            &view.modules,
            &view.presets,
            &catalog.selected,
            &catalog.installed,
            catalog.probe.as_ref(),
        );

        if offers.is_empty() {
            return None;
        }

        let cards: Vec<AnyElement> = offers
            .iter()
            .map(|offer| {
                let empty = offer.brings_nothing();
                let id = offer.preset.id.clone();
                let selector = format!("catalog-preset-{id}");
                let (glyph, tint) = if offer.applied {
                    (IconName::Check, colors.ink)
                } else {
                    (IconName::Layers, colors.ink_3)
                };

                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .flex()
                    .when(!empty, |card| {
                        card.cursor_pointer()
                            .on_click(cx.listener(move |screen, _, _, cx| screen.pick(&id, cx)))
                    })
                    .when(empty, |card| card.opacity(0.55))
                    .child(
                        Panel::new()
                            .inset(Inset::Sm)
                            .w_full()
                            .gap_1()
                            .border_color(if offer.applied {
                                colors.line_strong
                            } else {
                                colors.line
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .font_ui()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(colors.ink)
                                    .child(Icon::new(glyph, tint))
                                    .child(offer.preset.name.clone()),
                            )
                            .child(
                                div()
                                    .font_ui()
                                    .text_small()
                                    .line_height(relative(1.625))
                                    .text_color(colors.ink_3)
                                    .child(Self::brings(offer, cx)),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        let choice = self.preset_choice(cx);

        Some(
            Section::new(words.presets_title)
                .child(
                    div()
                        .grid()
                        .grid_cols(3)
                        .gap(u(SPACE_GUTTER))
                        .children(cards),
                )
                .children(choice)
                .into_any_element(),
        )
    }

    fn preset_choice(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let words = &t(cx).catalog;
        let catalog = self.store.read(cx);
        let view = catalog.view()?;
        let asking = self.asking.clone()?;
        let preset = view.presets.iter().find(|one| one.id == asking)?;
        let offers = preset_offers(
            &view.modules,
            &view.presets,
            &catalog.selected,
            &catalog.installed,
            catalog.probe.as_ref(),
        );
        let offer = offers.iter().find(|offer| offer.preset.id == asking)?;
        let title = fill(words.presets_choose_one, &[("preset", &preset.name)]);

        let mut group = RadioGroup::new(
            format!("catalog-choice-{asking}"),
            title.clone(),
            self.choice.clone(),
        )
        .on_change(cx.listener(|screen, value: &SharedString, _, cx| {
            screen.choice = value.clone();
            cx.notify();
        }));

        for module in &offer.choices {
            group = group.option(
                RadioOption::new(module.id.clone(), module.name.clone())
                    .leading(ServiceLogo::new(Some(&module.id), module.name.clone(), 20.))
                    .detail(module.summary.clone()),
            );
        }

        group = group
            .option(RadioOption::new(NONE, words.presets_none).detail(words.presets_none_detail));

        let apply = Button::new("catalog-choice-apply", words.presets_apply)
            .size(ButtonSize::Sm)
            .variant(ButtonVariant::Inverse)
            .on_click(cx.listener(move |screen, _, _, cx| {
                let chosen = (!screen.choice.is_empty()).then(|| screen.choice.to_string());

                screen.asking = None;
                screen.apply(&asking, chosen, cx);
            }));
        let cancel = Button::new("catalog-choice-cancel", t(cx).common.cancel)
            .size(ButtonSize::Sm)
            .variant(ButtonVariant::Discreet)
            .on_click(cx.listener(|screen, _, _, cx| {
                screen.asking = None;
                cx.notify();
            }));

        Some(
            div()
                .mt_3()
                .child(
                    Panel::new()
                        .gap_4()
                        .child(Label::new(title))
                        .child(group)
                        .child(div().flex().gap_2().child(apply).child(cancel)),
                )
                .into_any_element(),
        )
    }

    pub(super) fn preset_dialog(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let words = &t(cx).catalog;
        let replacing = self.replacing.as_ref()?;
        let name = self
            .store
            .read(cx)
            .view()
            .and_then(|view| view.presets.iter().find(|one| one.id == replacing.preset))
            .map_or_else(|| replacing.preset.clone(), |preset| preset.name.clone());
        let question = fill(
            &i18n::locale(cx).plural(words.presets_replace_question, replacing.lost.len()),
            &[("names", &replacing.lost.join(", "))],
        );
        let confirmed = cx.entity().downgrade();
        let cancelled = confirmed.clone();

        Some(
            ConfirmDialog::new(
                "catalog-replace",
                fill(words.presets_replace_title, &[("preset", &name)]),
                question,
                words.presets_apply,
                t(cx).common.cancel,
                true,
            )
            .confirm_variant(ButtonVariant::Inverse)
            .on_confirm(move |_, cx| {
                let _ = confirmed.update(cx, |screen, cx| {
                    if let Some(replacing) = screen.replacing.take() {
                        screen.store.update(cx, |store, cx| {
                            store.use_preset(&replacing.preset, replacing.chosen.as_deref(), cx)
                        });
                    }

                    cx.notify();
                });
            })
            .on_cancel(move |_, cx| {
                let _ = cancelled.update(cx, |screen, cx| {
                    screen.replacing = None;
                    cx.notify();
                });
            })
            .into_any_element(),
        )
    }
}
