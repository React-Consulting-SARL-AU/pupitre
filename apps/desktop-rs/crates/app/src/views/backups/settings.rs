//! Electron's `BackupsSettings`: the Frequency and Content tabs, each on its own fields of the one draft of
//! `core.backup`, so an Apply also sends the other tab's changes.

use gpui::{
    AnyElement, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription, Window,
    div,
};
use gpui_base::input::InputState;
use ui::{ActiveTheme, Inset, Panel, Section, SkeletonRows, TypeExt};

use crate::i18n::{locale, t};
use crate::views::backups::connect::drifts_from;
use crate::views::backups::setup::{CONTENT_FIELDS, FREQUENCY_FIELDS, apply_outcome};
use crate::views::backups::setup_fields::{
    Frequency, bound_number, content_fields, extra_paths_form, frequency_fields, number_of,
};
use crate::views::backups::store::{BackupsPage, Tab};
use crate::views::catalog::manifest::Module;
use crate::views::config::draft::{DraftState, ModuleDraft};
use crate::views::config::module_config::foot;
use crate::views::config::problem::{problem_text, stray_problems};
use crate::views::config::screen::ConfigScreen;
use crate::views::scaffold::refused;

pub struct Settings {
    page: Entity<BackupsPage>,
    draft: Entity<ModuleDraft>,
    module: Module,
    tab: Tab,
    custom: bool,
    hours: Entity<InputState>,
    keep: Entity<InputState>,
    extra_paths: Entity<ConfigScreen>,
    /// The draft's reading the typed numbers were drawn from: a Discard draws them again.
    drawn: u64,
    _observed: Vec<Subscription>,
}

impl Settings {
    /// Made while the page draws: its draft is handed over, never read from it.
    pub fn new(
        page: Entity<BackupsPage>,
        draft: Entity<ModuleDraft>,
        module: Module,
        tab: Tab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (hours, typed_hours) = bound_number(&draft, "interval_hours", window, cx);
        let (keep, typed_keep) = bound_number(&draft, "keep", window, cx);
        let extra_paths = extra_paths_form(&draft, cx);
        let redrawn = cx.observe_in(&draft, window, |settings: &mut Self, draft, window, cx| {
            let revision = draft.read(cx).revision();

            if revision != settings.drawn {
                settings.drawn = revision;
                settings.redraw(window, cx);
            }

            cx.notify();
        });

        Self {
            drawn: draft.read(cx).revision(),
            draft,
            page,
            module,
            tab,
            custom: false,
            hours,
            keep,
            extra_paths,
            // The page draws this pane again on every change of its own: observing it back would loop.
            _observed: vec![redrawn, typed_hours, typed_keep],
        }
    }

    fn redraw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.draft.clone();

        for (state, key) in [(&self.hours, "interval_hours"), (&self.keep, "keep")] {
            let value = number_of(draft.read(cx).value(key, cx), 0).to_string();

            state.update(cx, |state, cx| state.set_value(value, window, cx));
        }

        self.custom = false;
        self.extra_paths = extra_paths_form(&draft, cx);
    }

    fn fields(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let page = self.page.read(cx);
        let answers = page.draft.read(cx).answers().read(cx);
        let shown = answers.shown();
        let locale = locale(cx);
        let problem_of = move |key: &str| {
            shown
                .iter()
                .find(|problem| problem.field == key)
                .map(|problem| problem_text(locale, problem))
        };

        if self.tab == Tab::Frequency {
            let custom = cx.entity();

            return frequency_fields(
                Frequency {
                    draft: &page.draft,
                    module: &self.module,
                    custom: self.custom,
                    hours: &self.hours,
                    keep: &self.keep,
                    problem_of: &problem_of,
                    on_custom: Box::new(move |next, cx| {
                        custom.update(cx, |settings, cx| {
                            settings.custom = next;
                            cx.notify();
                        });
                    }),
                },
                window,
                cx,
            );
        }

        let retry = self.page.clone();

        content_fields(
            &page.draft,
            &self.module,
            &page.contents,
            &problem_of,
            move |cx| retry.update(cx, |page, cx| page.read_contents(cx)),
            Some(self.extra_paths.clone().into_any_element()),
            cx,
        )
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.backups;
        let page = self.page.read(cx);
        let (title, pane): (&str, &[&str]) = match self.tab {
            Tab::Frequency => (words.schedule_title, &FREQUENCY_FIELDS),
            _ => (words.contents_title, &CONTENT_FIELDS),
        };
        let section = Section::new(title);

        match &page.draft.read(cx).state {
            DraftState::Reading => {
                return section
                    .child(SkeletonRows::new("backup-settings-reading", title, 4))
                    .into_any_element();
            }
            DraftState::Failed(error) => {
                return refused("backup-settings-refused", error, cx).into_any_element();
            }
            DraftState::Ready => {}
        }

        let draft = page.draft.clone();
        let answers = draft.read(cx).answers().read(cx);
        let drawn: Vec<String> = pane.iter().map(|key| (*key).to_owned()).collect();
        let stray = stray_problems(locale(cx), &answers.shown(), &drawn, Some(&self.module));
        let drifting = page
            .connection
            .read(cx)
            .view()
            .is_some_and(|view| drifts_from(view, |key| draft.read(cx).value(key, cx)));
        let outcome = apply_outcome(page, cx);
        let fields = self.fields(window, cx);
        let danger = cx.theme().colors.danger;

        section
            .child(
                Panel::new().inset(Inset::Lg).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_6()
                        .child(fields)
                        .children((!stray.is_empty()).then(|| {
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .text_small()
                                .text_color(danger)
                                .children(stray)
                        }))
                        .child(foot(&draft, drifting, cx)),
                ),
            )
            .children(outcome)
            .into_any_element()
    }
}
