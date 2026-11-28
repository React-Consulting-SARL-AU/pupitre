use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled,
    Window, div, prelude::FluentBuilder, relative,
};
use ui::scale::{on, u};
use ui::tokens::SPACE_GUTTER;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, Details, IconName, Inset,
    Panel, RequiredLegend, ServiceLogo, TypeExt,
};

use super::screen::ConfigScreen;
use crate::i18n::{fill, t};
use crate::views::catalog::selection::{asked, is_required};
use crate::views::catalog::validate::Problem;

/// Two columns of fields once the window is wide, as Electron's `@lg/module` container.
const WIDE: f32 = 1024.;

impl ConfigScreen {
    pub(super) fn module_group(
        &mut self,
        id: &str,
        index: usize,
        total: usize,
        marked: &[Problem],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let strings = t(cx);
        let words = &strings.config;
        let Some(module) = self.store.read(cx).module(id).cloned() else {
            return div().into_any_element();
        };
        let deferred = self.store.read(cx).deferred.iter().any(|one| one == id);
        let problems = self.problems_of(id, marked, cx);
        let problem_of = |key: &str| {
            problems
                .iter()
                .find(|(field, _)| field == key)
                .map(|(_, text)| text.clone())
        };
        let fields: Vec<_> = module
            .fields
            .iter()
            .filter(|field| !field.managed)
            .filter(|field| {
                self.fields
                    .as_ref()
                    .is_none_or(|only| only.contains(&field.key))
            })
            .collect();
        let (asked_now, kept): (Vec<_>, Vec<_>) = fields
            .iter()
            .copied()
            .partition(|field| self.fields.is_some() || asked(field));
        let kept_refused = kept.iter().any(|field| problem_of(&field.key).is_some());
        let advanced_open = self.advanced.contains(id) || kept_refused;
        let asks_required = asked_now.iter().any(|field| is_required(field));
        let keeps_required =
            advanced_open && !asks_required && kept.iter().any(|field| is_required(field));
        let asks_secret = asked_now.iter().any(|field| field.kind == "secret");
        let columns = if window.viewport_size().width >= on(WIDE, window) {
            2
        } else {
            1
        };
        let note = |text: &'static str| {
            div()
                .font_ui()
                .text_small()
                .line_height(relative(1.625))
                .text_color(colors.ink_3)
                .child(text)
        };

        let header = div()
            .flex()
            .items_center()
            .gap_3()
            .child(ServiceLogo::new(Some(&module.id), module.name.clone(), 24.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_ui()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.ink)
                            .child(module.name.clone()),
                    )
                    .child(
                        div()
                            .font_ui()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(module.summary.clone()),
                    ),
            )
            .when(total > 1, |header| {
                header.child(
                    div()
                        .flex_none()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(fill(
                            words.module_position,
                            &[
                                ("index", &(index + 1).to_string()),
                                ("total", &total.to_string()),
                            ],
                        )),
                )
            });

        let mut group = Parts(Vec::new());

        if !self.embedded {
            group = group.child(header);
        }

        if deferred {
            let undo = id.to_owned();

            group = group.child(
                div()
                    .debug_selector(|| "config-deferred".to_owned())
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(Callout::new(CalloutTone::Info, words.later_notice))
                    .child(
                        div().child(
                            Button::new("config-later-undo", words.later_undo)
                                .icon(IconName::Undo2)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(move |screen, _, _, cx| {
                                    screen
                                        .store
                                        .update(cx, |store, cx| store.defer(&undo, false, cx));
                                })),
                        ),
                    ),
            );

            return self.framed(group);
        }

        if let Some(block) = self.connection_block(&module, window, cx) {
            group = group.child(block);
        }

        if fields.is_empty() {
            group = group.child(note(words.module_nothing));
        } else if asked_now.is_empty() {
            group = group.child(note(words.module_defaults));
        }

        if !asked_now.is_empty() {
            let controls: Vec<AnyElement> = asked_now
                .iter()
                .map(|field| self.field_control(&module, field, problem_of(&field.key), window, cx))
                .collect();

            group = group.child(div().grid().grid_cols(columns).gap_6().children(controls));
        }

        if asks_required {
            group = group.child(RequiredLegend::new(strings.common.field_required));
        }

        if asks_secret {
            group = group.child(note(words.secrets_notice));
        }

        if !kept.is_empty() {
            let controls: Vec<AnyElement> = kept
                .iter()
                .map(|field| self.field_control(&module, field, problem_of(&field.key), window, cx))
                .collect();
            let toggled = id.to_owned();
            let screen = cx.entity().downgrade();

            group = group.child(
                div().border_t_1().border_color(colors.line).pt_4().child(
                    Details::new(
                        format!("config-advanced-{id}"),
                        fill(words.advanced, &[("count", &kept.len().to_string())]),
                    )
                    .open(advanced_open)
                    .on_toggle(move |open, _, cx| {
                        let _ = screen.update(cx, |screen, cx| {
                            if open {
                                screen.advanced.insert(toggled.clone());
                            } else {
                                screen.advanced.remove(&toggled);
                            }

                            cx.notify();
                        });
                    })
                    .child(
                        div()
                            .mt_3()
                            .grid()
                            .grid_cols(columns)
                            .gap_6()
                            .children(controls),
                    )
                    .when(keeps_required, |fold| {
                        fold.child(
                            div()
                                .mt_6()
                                .child(RequiredLegend::new(strings.common.field_required)),
                        )
                    }),
                ),
            );
        }

        if !module.mandatory && !self.embedded {
            let later = id.to_owned();

            group = group.child(
                div().border_t_1().border_color(colors.line).pt_4().child(
                    Button::new("config-later", words.later_defer)
                        .icon(IconName::Clock)
                        .size(ButtonSize::Sm)
                        .variant(ButtonVariant::Discreet)
                        .on_click(cx.listener(move |screen, _, _, cx| {
                            screen
                                .store
                                .update(cx, |store, cx| store.defer(&later, true, cx));
                        })),
                ),
            );
        }

        div()
            .debug_selector({
                let id = id.to_owned();
                move || format!("config-group-{id}")
            })
            .child(self.framed(group))
            .into_any_element()
    }

    fn framed(&self, parts: Parts) -> AnyElement {
        if self.embedded {
            return div()
                .flex()
                .flex_col()
                .gap(u(SPACE_GUTTER))
                .children(parts.0)
                .into_any_element();
        }

        parts
            .0
            .into_iter()
            .fold(
                Panel::new().inset(Inset::Lg).gap(u(SPACE_GUTTER)),
                |panel, part| panel.child(part),
            )
            .into_any_element()
    }
}

/// What one group shows, framed as a panel on the configuration step and left bare inside another page's section.
struct Parts(Vec<AnyElement>);

impl Parts {
    fn child(mut self, part: impl IntoElement) -> Self {
        self.0.push(part.into_any_element());
        self
    }
}
