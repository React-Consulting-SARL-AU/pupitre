//! Electron's `BackupPassphraseFields` and `BackupIdentityChoice`: a passphrase typed twice or drawn, never kept;
//! or the organization's identity taken over.

use gpui::{
    AnyElement, App, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div, prelude::FluentBuilder,
};
use gpui_base::input::{InputEvent, InputState};
use ui::{
    ActiveTheme, Button, ButtonSize, Callout, CalloutTone, CheckLine, CopyField, Field, FieldText,
    IconName, Skeleton, SwitchLine, TextField, TypeExt,
};

use crate::i18n::{fill, locale, t};
use crate::views::backups::connect::{
    PASSPHRASE_MIN, PassphraseProblem, draw_passphrase, passphrase_problem, phrase_ready,
    system_random,
};
use crate::views::backups::connection::Identity;
use crate::views::backups::problem::notice;
use crate::views::backups::storage_form::grid;
use crate::views::backups::words::dated;

pub struct PhraseForm {
    passphrase: Entity<InputState>,
    confirm: Entity<InputState>,
    /// The phrase the app drew, while the fields still hold it.
    drawn: Option<String>,
    noted: bool,
    pub attempted: bool,
    drawing: bool,
    _typed: Vec<Subscription>,
}

impl PhraseForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let passphrase = cx.new(|cx| InputState::new(window, cx).masked(true));
        let confirm = cx.new(|cx| InputState::new(window, cx).masked(true));
        let typed = [&passphrase, &confirm]
            .into_iter()
            .map(|state| {
                cx.subscribe(state, |form, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) && !form.drawing {
                        form.drawn = None;
                        form.noted = false;
                    }

                    cx.notify();
                })
            })
            .collect();

        Self {
            passphrase,
            confirm,
            drawn: None,
            noted: false,
            attempted: false,
            drawing: false,
            _typed: typed,
        }
    }

    pub fn passphrase(&self, cx: &App) -> String {
        self.passphrase.read(cx).value().to_string()
    }

    fn confirm(&self, cx: &App) -> String {
        self.confirm.read(cx).value().to_string()
    }

    pub fn ready(&self, cx: &App) -> bool {
        phrase_ready(
            &self.passphrase(cx),
            &self.confirm(cx),
            self.drawn.is_some(),
            self.noted,
        )
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fill("", window, cx);
        self.drawn = None;
        self.noted = false;
        self.attempted = false;
    }

    fn fill(&mut self, phrase: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.drawing = true;

        for state in [&self.passphrase, &self.confirm] {
            state.update(cx, |state, cx| {
                state.set_value(phrase.to_owned(), window, cx)
            });
        }

        self.drawing = false;
    }

    fn draw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let phrase = draw_passphrase(&mut system_random);

        self.fill(&phrase, window, cx);
        self.drawn = Some(phrase);
        self.noted = false;
        cx.notify();
    }
}

impl Render for PhraseForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.backups;
        let colors = cx.theme().colors;
        let min = PASSPHRASE_MIN.to_string();
        let confirm = self.confirm(cx);
        let shown = self.attempted || !confirm.is_empty();
        let problem = shown
            .then(|| passphrase_problem(&self.passphrase(cx), &confirm))
            .flatten();
        let short = (problem == Some(PassphraseProblem::Short))
            .then(|| fill(words.passphrase_short, &[("min", &min)]));
        let mismatch =
            (problem == Some(PassphraseProblem::Mismatch)).then_some(words.passphrase_mismatch);

        let fields = vec![
            Field::new(
                words.passphrase_label,
                TextField::line(&self.passphrase)
                    .text(FieldText::Prose)
                    .wrong(short.is_some()),
            )
            .required(true)
            .help(fill(words.passphrase_help, &[("min", &min)]))
            .problem(short)
            .into_any_element(),
            Field::new(
                words.passphrase_confirm,
                TextField::line(&self.confirm)
                    .text(FieldText::Prose)
                    .wrong(mismatch.is_some()),
            )
            .required(true)
            .problem(mismatch)
            .into_any_element(),
        ];

        let drawer = cx.entity();
        let draw = Button::new("backup-passphrase-draw", words.passphrase_draw)
            .icon(IconName::Dices)
            .size(ButtonSize::Sm)
            .on_click(move |_, window, cx| drawer.update(cx, |form, cx| form.draw(window, cx)));

        let drawn = self.drawn.clone().map(|phrase| {
            let noter = cx.entity();

            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    CopyField::new(
                        "backup-passphrase-drawn",
                        words.passphrase_drawn,
                        phrase,
                        fill(strings.common.copy, &[("label", words.passphrase_drawn)]),
                        strings.common.copied,
                    )
                    .help(words.passphrase_drawn_help),
                )
                .child(
                    CheckLine::new(
                        "backup-passphrase-noted",
                        words.passphrase_noted,
                        self.noted,
                    )
                    .on_change(move |next, _, cx| {
                        noter.update(cx, |form, cx| {
                            form.noted = next;
                            cx.notify();
                        });
                    }),
                )
                .when(self.attempted && !self.noted, |line| {
                    line.child(
                        div()
                            .text_small()
                            .text_color(colors.danger)
                            .child(words.passphrase_noted_missing),
                    )
                })
        });

        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                div()
                    .text_small()
                    .text_color(colors.warn)
                    .child(words.passphrase_lost),
            )
            .child(grid(window, fields))
            .child(div().child(draw))
            .children(drawn)
    }
}

/// Taken over from the organization, or chosen anew: the switch that turns one into the other.
pub fn identity_choice(
    held: bool,
    identity: &Identity,
    renewing: bool,
    on_renew: impl Fn(bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Vec<AnyElement> {
    let strings = t(cx);
    let words = &strings.backups;

    if !held && *identity == Identity::Reading {
        return vec![
            Skeleton::new("backup-identity-reading", gpui::relative(1.), 40.).into_any_element(),
        ];
    }

    let adoptable = match identity {
        Identity::Read(Some(identity)) if !held => Some(identity),
        _ => None,
    };
    let mut shown = Vec::new();

    if let Some(adopted) = adoptable {
        shown.push(
            Callout::new(
                CalloutTone::Info,
                fill(
                    words.passphrase_adopted,
                    &[
                        ("date", &dated(locale(cx), &adopted.created_at)),
                        ("server", &adopted.server_name),
                    ],
                ),
            )
            .into_any_element(),
        );
    }

    if let (false, Identity::Failed(problem)) = (held, identity) {
        shown.push(
            notice("backup-identity-refused", problem, cx)
                .bare()
                .into_any_element(),
        );
    }

    if held || adoptable.is_some() {
        let label = if held {
            words.passphrase_renew
        } else {
            words.passphrase_own
        };

        shown.push(
            SwitchLine::new("backup-passphrase-renew", label, renewing)
                .detail(words.passphrase_renew_detail)
                .on_change(on_renew)
                .into_any_element(),
        );
    }

    shown
}
