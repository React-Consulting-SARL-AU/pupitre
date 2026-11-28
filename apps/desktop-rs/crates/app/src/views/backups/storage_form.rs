//! Electron's `BackupStorageFields` and `BackupConnectionAdvanced`: the provider, then the bucket's fields as that
//! provider names them. The secret key lives only in its field until it is sent.

use data::backup::BackupStorage;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div, prelude::FluentBuilder,
};
use gpui_base::input::{InputEvent, InputState};
use ui::{Details, Field, Hint, IconName, RadioGroup, RadioOption, SwitchLine, TextField};

use crate::i18n::{Strings, fill, t};
use crate::views::backups::connect::{
    FieldProblem, Provider, StorageField, StorageProblems, aws_endpoint, provider_of,
    r2_account_of, r2_endpoint, storage_problems, switched_to,
};
use crate::views::catalog::manifest::Module;

/// Where Cloudflare explains its R2 access keys, as Electron's connection descriptor points to it.
const R2_TOKENS: &str = "https://developers.cloudflare.com/r2/api/tokens/";

/// Below this window width the fields stack, as Electron's `sm:` breakpoint does.
const SIDE_BY_SIDE_FROM: f32 = 640.;

fn input(value: &str, masked: bool, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let value = value.to_owned();

    cx.new(move |cx| {
        let mut state = InputState::new(window, cx).masked(masked);

        state.set_value(value, window, cx);
        state
    })
}

pub struct StorageForm {
    module: Module,
    pub provider: Provider,
    r2_account: Entity<InputState>,
    endpoint: Entity<InputState>,
    region: Entity<InputState>,
    bucket: Entity<InputState>,
    access_key_id: Entity<InputState>,
    secret: Entity<InputState>,
    prefix: Entity<InputState>,
    pub path_style: bool,
    advanced: bool,
    /// Problems show once the form was sent; then they follow the typing.
    pub attempted: bool,
    /// The keychain already holds a secret key: an empty field keeps it.
    pub secret_kept: bool,
    _typed: Vec<Subscription>,
}

impl StorageForm {
    pub fn new(
        module: Module,
        start: &BackupStorage,
        secret_kept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let provider = provider_of(&start.endpoint);
        let r2_account = input(&r2_account_of(&start.endpoint), false, window, cx);
        let endpoint = input(&start.endpoint, false, window, cx);
        let region = input(&start.region, false, window, cx);
        let bucket = input(&start.bucket, false, window, cx);
        let access_key_id = input(&start.access_key_id, false, window, cx);
        let secret = input("", true, window, cx);
        let prefix = input(&start.prefix, false, window, cx);
        let typed = [
            &r2_account,
            &endpoint,
            &region,
            &bucket,
            &access_key_id,
            &secret,
            &prefix,
        ]
        .into_iter()
        .map(|state| {
            cx.subscribe(state, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
        })
        .collect();

        Self {
            module,
            provider,
            r2_account,
            endpoint,
            region,
            bucket,
            access_key_id,
            secret,
            prefix,
            path_style: start.path_style,
            advanced: false,
            attempted: false,
            secret_kept,
            _typed: typed,
        }
    }

    fn text(state: &Entity<InputState>, cx: &App) -> String {
        state.read(cx).value().to_string()
    }

    pub fn storage(&self, cx: &App) -> BackupStorage {
        let region = Self::text(&self.region, cx);
        let (endpoint, region) = match self.provider {
            Provider::R2 => (r2_endpoint(&Self::text(&self.r2_account, cx)), region),
            Provider::Aws => (aws_endpoint(&region), region.trim().to_owned()),
            Provider::Other => (Self::text(&self.endpoint, cx), region),
        };

        BackupStorage {
            endpoint,
            region,
            bucket: Self::text(&self.bucket, cx),
            prefix: Self::text(&self.prefix, cx),
            path_style: self.path_style,
            access_key_id: Self::text(&self.access_key_id, cx),
        }
    }

    /// Typed, trimmed; empty keeps the keychain's.
    pub fn secret(&self, cx: &App) -> Option<String> {
        let typed = Self::text(&self.secret, cx).trim().to_owned();

        (!typed.is_empty()).then_some(typed)
    }

    pub fn problems(&self, cx: &App) -> StorageProblems {
        storage_problems(self.provider, &self.storage(cx), &self.module)
    }

    pub fn secret_missing(&self, cx: &App) -> bool {
        !self.secret_kept && self.secret(cx).is_none()
    }

    pub fn ready(&self, cx: &App) -> bool {
        self.problems(cx).is_empty() && !self.secret_missing(cx)
    }

    pub fn clear_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.secret
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    fn choose(&mut self, provider: Provider, window: &mut Window, cx: &mut Context<Self>) {
        let switched = switched_to(provider, &self.storage(cx));

        self.provider = provider;
        self.path_style = switched.path_style;

        for state in [&self.r2_account, &self.endpoint] {
            state.update(cx, |state, cx| state.set_value("", window, cx));
        }

        self.region
            .update(cx, |state, cx| state.set_value(switched.region, window, cx));
        cx.notify();
    }
}

fn said(strings: &Strings, problem: FieldProblem) -> &'static str {
    let words = &strings.backups;

    match problem {
        FieldProblem::Required => words.field_problem_required,
        FieldProblem::Http => words.field_problem_http,
        FieldProblem::Endpoint => words.field_problem_endpoint,
        FieldProblem::Bucket => words.field_problem_bucket,
        FieldProblem::Region => words.field_problem_region,
        FieldProblem::Prefix => words.field_problem_prefix,
        FieldProblem::R2Account => words.field_problem_r2_account,
    }
}

fn text_field(
    label: &'static str,
    state: &Entity<InputState>,
    problem: Option<&'static str>,
) -> Field {
    Field::new(label, TextField::line(state).wrong(problem.is_some()))
        .required(true)
        .problem(problem)
}

pub fn grid(window: &Window, fields: Vec<AnyElement>) -> impl IntoElement {
    let side_by_side = window.viewport_size().width >= ui::scale::on(SIDE_BY_SIDE_FROM, window);

    div()
        .w_full()
        .grid()
        .gap_6()
        .when(side_by_side, |grid| grid.grid_cols(2))
        .when(!side_by_side, |grid| grid.grid_cols(1))
        .children(fields)
}

impl Render for StorageForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.backups;
        let problems = if self.attempted {
            self.problems(cx)
        } else {
            StorageProblems::new()
        };
        let shown =
            |field: StorageField| problems.get(&field).map(|problem| said(strings, *problem));
        let entity = cx.entity();

        let mut cards = RadioGroup::cards(
            "backup-provider",
            words.provider_label,
            self.provider.slug(),
        )
        .on_change(move |slug, window, cx| {
            entity.update(cx, |form, cx| {
                form.choose(Provider::of_slug(slug), window, cx)
            });
        });

        for (provider, icon, title, detail) in [
            (
                Provider::R2,
                IconName::Cloud,
                words.provider_r2_title,
                words.provider_r2_detail,
            ),
            (
                Provider::Aws,
                IconName::CloudCog,
                words.provider_aws_title,
                words.provider_aws_detail,
            ),
            (
                Provider::Other,
                IconName::Server,
                words.provider_other_title,
                words.provider_other_detail,
            ),
        ] {
            cards = cards.option(
                RadioOption::new(provider.slug(), title)
                    .icon(icon)
                    .detail(detail),
            );
        }

        let first = match self.provider {
            Provider::R2 => text_field(
                words.field_r2_account,
                &self.r2_account,
                shown(StorageField::Endpoint),
            )
            .help(words.field_r2_account_help),
            Provider::Aws => text_field(
                words.field_region,
                &self.region,
                shown(StorageField::Region).or(shown(StorageField::Endpoint)),
            )
            .help(words.field_aws_region_help),
            Provider::Other => text_field(
                words.field_endpoint,
                &self.endpoint,
                shown(StorageField::Endpoint),
            )
            .help(words.field_endpoint_help),
        };
        let secret_problem =
            (self.attempted && self.secret_missing(cx)).then_some(words.field_problem_required);
        let token = &strings.connections.backup;
        let hint = Hint::new(
            "backup-secret-hint",
            fill(strings.config.hint_about, &[("label", token.token_label)]),
            token.token_hint,
        )
        .link(strings.config.hint_open, |_, cx| cx.open_url(R2_TOKENS));
        let secret = Field::new(
            token.token_label,
            TextField::line(&self.secret).wrong(secret_problem.is_some()),
        )
        .required(true)
        .hint(hint)
        .help(if self.secret_kept {
            words.field_secret_kept
        } else {
            token.token_help
        })
        .problem(secret_problem);

        let fields = vec![
            first.into_any_element(),
            text_field(
                words.field_bucket,
                &self.bucket,
                shown(StorageField::Bucket),
            )
            .into_any_element(),
            text_field(
                words.field_access_key_id,
                &self.access_key_id,
                shown(StorageField::AccessKeyId),
            )
            .into_any_element(),
            secret.into_any_element(),
        ];

        let other = self.provider == Provider::Other;
        let refused_advanced = shown(StorageField::Prefix).is_some()
            || (other && shown(StorageField::Region).is_some());
        let mut advanced_fields = Vec::new();

        if other {
            advanced_fields.push(
                text_field(
                    words.field_region,
                    &self.region,
                    shown(StorageField::Region),
                )
                .into_any_element(),
            );
        }

        advanced_fields.push(
            text_field(
                words.field_prefix,
                &self.prefix,
                shown(StorageField::Prefix),
            )
            .help(words.field_prefix_help)
            .into_any_element(),
        );

        let path_style = other.then(|| {
            let entity = cx.entity();

            SwitchLine::new("backup-path-style", words.field_path_style, self.path_style)
                .detail(words.field_path_style_detail)
                .on_change(move |next, _, cx| {
                    entity.update(cx, |form, cx| {
                        form.path_style = next;
                        cx.notify();
                    });
                })
        });
        let toggled = cx.entity();
        let advanced = Details::new("backup-advanced", words.advanced)
            .open(self.advanced || refused_advanced)
            .on_toggle(move |open, _, cx| {
                toggled.update(cx, |form, cx| {
                    form.advanced = open;
                    cx.notify();
                });
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .pt_3()
                    .child(grid(window, advanced_fields))
                    .children(path_style),
            );

        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(cards)
            .child(grid(window, fields))
            .child(advanced)
    }
}
