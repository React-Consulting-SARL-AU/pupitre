use gpui::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div, px,
};
use ui::tokens::SPACE_GUTTER;
use ui::{ActiveTheme, Button, ButtonSize, ButtonVariant, IconName};

use super::draft::{DraftState, ModuleDraft};
use super::screen::ConfigScreen;
use crate::i18n::t;
use crate::views::scaffold::refused;

/// One installed service's fields inside another page's section, ending on Apply once something changed.
/// The steps and the verdict of an Apply are the embedding page's to draw, from `ModuleDraft::run`.
pub struct ModuleConfig {
    draft: Entity<ModuleDraft>,
    fields: Option<Vec<String>>,
    form: Entity<ConfigScreen>,
    /// The draft's reading the form was drawn from: its typed lines are drawn again once it changes.
    drawn: u64,
    _observed: Subscription,
}

impl ModuleConfig {
    /// `fields`: only these keys, for a page that spreads one service's configuration over several tabs.
    pub fn new(
        draft: Entity<ModuleDraft>,
        fields: Option<Vec<String>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observed = cx.observe(&draft, |config, draft, cx| {
            let revision = draft.read(cx).revision();

            if revision != config.drawn {
                config.drawn = revision;
                config.form = Self::form(&config.draft, config.fields.clone(), cx);
            }

            cx.notify();
        });

        Self {
            form: Self::form(&draft, fields.clone(), cx),
            drawn: draft.read(cx).revision(),
            draft,
            fields,
            _observed: observed,
        }
    }

    fn form(
        draft: &Entity<ModuleDraft>,
        fields: Option<Vec<String>>,
        cx: &mut Context<Self>,
    ) -> Entity<ConfigScreen> {
        let answers = draft.read(cx).answers().clone();

        cx.new(|cx| ConfigScreen::embedded(answers, fields, cx))
    }
}

impl Render for ModuleConfig {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let words = &t(cx).config;
        let colors = cx.theme().colors;
        let draft = self.draft.read(cx);

        match &draft.state {
            DraftState::Reading => return div().into_any_element(),
            DraftState::Failed(error) => {
                return refused("module-config-refused", error, cx).into_any_element();
            }
            DraftState::Ready => {}
        }

        let dirty = draft.dirty(cx);
        let applying = draft.applying(cx);
        let mut foot = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap_2()
            .border_t_1()
            .border_color(colors.line)
            .pt_4();

        if dirty {
            foot = foot.child(
                Button::new("module-config-discard", words.discard)
                    .icon(IconName::Undo2)
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Discreet)
                    .disabled(applying)
                    .on_click(cx.listener(|config, _, _, cx| {
                        config.draft.update(cx, |draft, cx| draft.discard(cx));
                    })),
            );
        }

        foot = foot.child(
            Button::new("module-config-apply", words.apply)
                .icon(IconName::RefreshCw)
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Inverse)
                .disabled(applying || !dirty)
                .loading(applying)
                .on_click(cx.listener(|config, _, _, cx| {
                    config.draft.update(cx, |draft, cx| draft.reconfigure(cx));
                })),
        );

        div()
            .debug_selector(|| "module-config".to_owned())
            .flex()
            .flex_col()
            .gap(px(SPACE_GUTTER))
            .child(self.form.clone())
            .child(foot)
            .into_any_element()
    }
}
