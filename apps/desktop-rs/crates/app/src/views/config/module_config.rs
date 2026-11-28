use gpui::{
    App, AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    Styled, Subscription, Window, div,
};
use ui::scale::u;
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

/// Electron's `ServiceConfigFooter`: Discard once something changed, Apply when there is something to send.
/// `applicable` enables Apply with nothing changed: a connection to resend.
pub fn foot(draft: &Entity<ModuleDraft>, applicable: bool, cx: &App) -> Div {
    let words = &t(cx).config;
    let colors = cx.theme().colors;
    let held = draft.read(cx);
    let dirty = held.dirty(cx);
    let applying = held.applying(cx);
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
        let discard = draft.clone();

        foot = foot.child(
            Button::new("module-config-discard", words.discard)
                .icon(IconName::Undo2)
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Discreet)
                .disabled(applying)
                .on_click(move |_, _, cx| discard.update(cx, |draft, cx| draft.discard(cx))),
        );
    }

    let apply = draft.clone();

    foot.child(
        Button::new("module-config-apply", words.apply)
            .icon(IconName::RefreshCw)
            .size(ButtonSize::Sm)
            .variant(ButtonVariant::Inverse)
            .disabled(applying || !(dirty || applicable))
            .loading(applying)
            .on_click(move |_, _, cx| apply.update(cx, |draft, cx| draft.reconfigure(cx))),
    )
}

impl Render for ModuleConfig {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.draft.read(cx).state {
            DraftState::Reading => return div().into_any_element(),
            DraftState::Failed(error) => {
                return refused("module-config-refused", error, cx).into_any_element();
            }
            DraftState::Ready => {}
        }

        div()
            .debug_selector(|| "module-config".to_owned())
            .flex()
            .flex_col()
            .gap(u(SPACE_GUTTER))
            .child(self.form.clone())
            .child(foot(&self.draft, false, cx))
            .into_any_element()
    }
}
