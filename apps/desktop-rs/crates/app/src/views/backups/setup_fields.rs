//! Electron's `BackupsFrequencyFields` and `BackupsContentFields`, as the setup draws them: each change goes
//! straight into the draft of `core.backup`.

use std::collections::BTreeSet;

use contract::schema::BackupContentsResult;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, IntoElement, ParentElement, Styled, Subscription,
    Window, div,
};
use gpui_base::input::{InputEvent, InputState};
use serde_json::Value;
use ui::{
    ActiveTheme, Callout, CalloutTone, CheckLine, Field, NumberField, Select, SkeletonRows,
    SwitchLine, TypeExt,
};

use crate::i18n::{fill, locale, t};
use crate::stores::load::Load;
use crate::views::backups::storage_form::grid;
use crate::views::backups::words::{
    INTERVAL_CHOICES, choice_label, database_label, engine_name, engine_of, history, starts_at_hour,
};
use crate::views::catalog::manifest::Module;
use crate::views::config::draft::ModuleDraft;
use crate::views::config::screen::ConfigScreen;
use crate::views::scaffold::refused;

const CUSTOM: &str = "custom";
const EXTRA_PATHS: &str = "extra_paths";
const HOURS_IN_DAY: u64 = 24;

pub fn number_of(value: Option<Value>, fallback: u64) -> u64 {
    match value {
        Some(Value::Number(number)) => number.as_u64().unwrap_or(fallback),
        Some(Value::String(text)) => text.trim().parse().unwrap_or(fallback),
        _ => fallback,
    }
}

fn default_of(module: &Module, key: &str) -> u64 {
    number_of(module.field(key).and_then(|field| field.default.clone()), 0)
}

fn list_of(value: Option<Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items
            .into_iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

/// Ticking an item carries it; unticking leaves it out of every backup from now on.
fn excluding(excluded: &[String], item: &str, carried: bool) -> Value {
    let mut kept: Vec<String> = excluded
        .iter()
        .filter(|one| *one != item)
        .cloned()
        .collect();

    if !carried {
        kept.push(item.to_owned());
    }

    Value::from(kept)
}

fn set(draft: &Entity<ModuleDraft>, key: &'static str, value: Value, cx: &mut App) {
    draft.update(cx, |draft, cx| draft.set_value(key, value, cx));
}

pub type OnCustom = Box<dyn Fn(bool, &mut App)>;

pub struct Frequency<'a> {
    pub draft: &'a Entity<ModuleDraft>,
    pub module: &'a Module,
    pub custom: bool,
    pub hours: &'a Entity<InputState>,
    pub keep: &'a Entity<InputState>,
    pub problem_of: &'a dyn Fn(&str) -> Option<String>,
    pub on_custom: OnCustom,
}

pub fn frequency_fields(frequency: Frequency<'_>, window: &Window, cx: &App) -> AnyElement {
    let strings = t(cx);
    let words = &strings.backups;
    let locale = locale(cx);
    let draft = frequency.draft.read(cx);
    let interval = number_of(
        draft.value("interval_hours", cx),
        default_of(frequency.module, "interval_hours"),
    );
    let hour = number_of(
        draft.value("hour", cx),
        default_of(frequency.module, "hour"),
    );
    let keep = number_of(
        draft.value("keep", cx),
        default_of(frequency.module, "keep"),
    );
    let named = u16::try_from(interval)
        .ok()
        .filter(|interval| INTERVAL_CHOICES.contains(interval));
    let custom = frequency.custom || named.is_none();
    let chosen = if custom {
        CUSTOM.to_owned()
    } else {
        interval.to_string()
    };
    let interval_problem = (frequency.problem_of)("interval_hours");
    let mut fields: Vec<AnyElement> = Vec::new();

    let mut every = Select::new("backup-interval", words.frequency_every, chosen)
        .wrong(!custom && interval_problem.is_some());

    for choice in INTERVAL_CHOICES {
        every = every.option(
            choice.to_string(),
            choice_label(locale, choice).unwrap_or_default(),
        );
    }

    let chooser = frequency.draft.clone();
    let on_custom = frequency.on_custom;

    every = every
        .option(CUSTOM, words.frequency_choice_custom)
        .on_change(move |value, _, cx| {
            let custom = value.as_ref() == CUSTOM;

            on_custom(custom, cx);

            let hours = if custom {
                HOURS_IN_DAY * 2
            } else {
                value.parse().unwrap_or(HOURS_IN_DAY)
            };

            set(&chooser, "interval_hours", Value::from(hours), cx);
        });

    fields.push(
        Field::new(words.frequency_every, every)
            .problem((!custom).then(|| interval_problem.clone()).flatten())
            .into_any_element(),
    );

    if custom {
        fields.push(
            Field::new(
                words.frequency_hours,
                NumberField::new(
                    frequency.hours,
                    fill(strings.common.decrease, &[("label", words.frequency_hours)]),
                    fill(strings.common.increase, &[("label", words.frequency_hours)]),
                )
                .wrong(interval_problem.is_some()),
            )
            .problem(interval_problem)
            .into_any_element(),
        );
    }

    if starts_at_hour(interval) {
        let hour_problem = (frequency.problem_of)("hour");
        let setter = frequency.draft.clone();
        let mut hours = Select::new("backup-hour", words.frequency_hour, hour.to_string())
            .wrong(hour_problem.is_some())
            .on_change(move |value, _, cx| {
                set(
                    &setter,
                    "hour",
                    Value::from(value.parse::<u64>().unwrap_or(0)),
                    cx,
                );
            });

        for one in 0..HOURS_IN_DAY {
            hours = hours.option(one.to_string(), format!("{one:02}:00"));
        }

        fields.push(
            Field::new(words.frequency_hour, hours)
                .help(words.frequency_hour_help)
                .problem(hour_problem)
                .into_any_element(),
        );
    }

    let colors = cx.theme().colors;

    if interval > 0 {
        let keep_problem = (frequency.problem_of)("keep");

        fields.push(
            Field::new(
                words.frequency_keep,
                NumberField::new(
                    frequency.keep,
                    fill(strings.common.decrease, &[("label", words.frequency_keep)]),
                    fill(strings.common.increase, &[("label", words.frequency_keep)]),
                )
                .wrong(keep_problem.is_some()),
            )
            .help(fill(
                words.frequency_keep_help,
                &[("history", &history(locale, interval, keep))],
            ))
            .problem(keep_problem)
            .into_any_element(),
        );
    }

    let manual = (interval == 0).then(|| {
        div()
            .text_small()
            .text_color(colors.ink_3)
            .child(words.frequency_manual)
    });

    div()
        .flex()
        .flex_col()
        .gap_6()
        .child(grid(window, fields))
        .children(manual)
        .into_any_element()
}

fn indented(lines: Vec<AnyElement>, cx: &App) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .border_l_1()
        .border_color(cx.theme().colors.line)
        .pl_4()
        .children(lines)
}

/// Everything goes by default: the lists name what stays out, so a database created later still goes.
pub fn content_fields(
    draft: &Entity<ModuleDraft>,
    module: &Module,
    contents: &Load<BackupContentsResult>,
    problem_of: &dyn Fn(&str) -> Option<String>,
    on_retry: impl Fn(&mut App) + 'static,
    extra_paths: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let words = &t(cx).backups;
    let locale = locale(cx);
    let held = draft.read(cx);
    let carried = |key: &str| held.value(key, cx) != Some(Value::Bool(false));
    let read = contents.ready();
    let mut column: Vec<AnyElement> = Vec::new();

    match contents {
        Load::Loading => column.push(
            SkeletonRows::new("backup-contents-reading", words.contents_title, 3)
                .framed(false)
                .into_any_element(),
        ),
        Load::Refused(error) => column.push(
            refused("backup-contents-refused", error, cx)
                .bare()
                .retry(t(cx).common.retry, move |_, cx| on_retry(cx))
                .into_any_element(),
        ),
        Load::Ready(_) => {}
    }

    if let Some(field) = module.field("databases") {
        let on = carried("databases");
        let excluded = list_of(held.value("exclude_databases", cx));
        let listed: BTreeSet<&str> = read
            .map(|read| read.databases.iter().map(|one| one.item.as_str()).collect())
            .unwrap_or_default();
        let switch = draft.clone();
        let mut lines: Vec<AnyElement> = Vec::new();

        for database in read.map_or(&[][..], |read| read.databases.as_slice()) {
            let draft = draft.clone();
            let item = database.item.clone();
            let excluded_now = excluded.clone();

            lines.push(
                CheckLine::new(
                    format!("backup-database-{item}"),
                    database_label(locale, database.engine, &database.name),
                    !excluded.contains(&item),
                )
                .disabled(!on)
                .on_change(move |next, _, cx| {
                    set(
                        &draft,
                        "exclude_databases",
                        excluding(&excluded_now, &item, next),
                        cx,
                    );
                })
                .into_any_element(),
            );
        }

        // Exclusions of vanished databases stay listed so they still hold if the database returns.
        for item in excluded
            .iter()
            .filter(|item| !listed.contains(item.as_str()))
        {
            let draft = draft.clone();
            let gone = item.clone();
            let excluded_now = excluded.clone();
            let label = item
                .split_once(':')
                .and_then(|(engine, name)| Some(database_label(locale, engine_of(engine)?, name)))
                .unwrap_or_else(|| item.clone());

            lines.push(
                CheckLine::new(format!("backup-database-{item}"), label, false)
                    .detail(words.contents_gone)
                    .disabled(!on)
                    .on_change(move |next, _, cx| {
                        set(
                            &draft,
                            "exclude_databases",
                            excluding(&excluded_now, &gone, next),
                            cx,
                        );
                    })
                    .into_any_element(),
            );
        }

        if let Some(problem) = problem_of("exclude_databases") {
            lines.push(problem_line(problem, cx));
        }

        column.push(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    SwitchLine::new("backup-databases", field.label.clone(), on)
                        .detail(words.contents_databases_detail)
                        .on_change(move |next, _, cx| {
                            set(&switch, "databases", Value::Bool(next), cx)
                        }),
                )
                .child(indented(lines, cx))
                .into_any_element(),
        );

        let unreadable: Vec<&str> = read
            .map(|read| {
                read.unreadable
                    .iter()
                    .map(|engine| engine_name(*engine))
                    .collect()
            })
            .unwrap_or_default();

        if !unreadable.is_empty() {
            column.push(
                Callout::new(
                    CalloutTone::Warn,
                    fill(
                        words.contents_unreadable,
                        &[("engines", &unreadable.join(", "))],
                    ),
                )
                .into_any_element(),
            );
        }
    }

    if let Some(field) = module.field("projects") {
        let on = carried("projects");
        let excluded = list_of(held.value("exclude_projects", cx));
        let listed: BTreeSet<&str> = read
            .map(|read| read.projects.iter().map(|one| one.name.as_str()).collect())
            .unwrap_or_default();
        let switch = draft.clone();
        let mut lines: Vec<AnyElement> = Vec::new();

        for project in read.map_or(&[][..], |read| read.projects.as_slice()) {
            let draft = draft.clone();
            let name = project.name.clone();
            let excluded_now = excluded.clone();
            let mut line = CheckLine::new(
                format!("backup-project-{name}"),
                name.clone(),
                !excluded.contains(&name),
            )
            .disabled(!on);

            if !project.repo {
                line = line.detail(words.contents_no_repo);
            }

            lines.push(
                line.on_change(move |next, _, cx| {
                    set(
                        &draft,
                        "exclude_projects",
                        excluding(&excluded_now, &name, next),
                        cx,
                    );
                })
                .into_any_element(),
            );
        }

        for name in excluded
            .iter()
            .filter(|name| !listed.contains(name.as_str()))
        {
            let draft = draft.clone();
            let gone = name.clone();
            let excluded_now = excluded.clone();

            lines.push(
                CheckLine::new(format!("backup-project-{name}"), name.clone(), false)
                    .detail(words.contents_gone)
                    .disabled(!on)
                    .on_change(move |next, _, cx| {
                        set(
                            &draft,
                            "exclude_projects",
                            excluding(&excluded_now, &gone, next),
                            cx,
                        );
                    })
                    .into_any_element(),
            );
        }

        if let Some(problem) = problem_of("exclude_projects") {
            lines.push(problem_line(problem, cx));
        }

        if let Some(env_only) = module.field("projects_env_only") {
            let draft = draft.clone();
            let mut line = SwitchLine::new(
                "backup-projects-env-only",
                env_only.label.clone(),
                held.value("projects_env_only", cx) == Some(Value::Bool(true)),
            )
            .disabled(!on);

            if let Some(help) = &env_only.help {
                line = line.detail(help.clone());
            }

            lines.push(
                div()
                    .pt_2()
                    .child(line.on_change(move |next, _, cx| {
                        set(&draft, "projects_env_only", Value::Bool(next), cx);
                    }))
                    .into_any_element(),
            );
        }

        column.push(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    SwitchLine::new("backup-projects", field.label.clone(), on)
                        .detail(words.contents_projects_detail)
                        .on_change(move |next, _, cx| {
                            set(&switch, "projects", Value::Bool(next), cx)
                        }),
                )
                .child(indented(lines, cx))
                .into_any_element(),
        );
    }

    if let Some(field) = module.field("home") {
        let draft = draft.clone();
        let mut line = SwitchLine::new("backup-home", field.label.clone(), carried("home"));

        if let Some(help) = &field.help {
            line = line.detail(help.clone());
        }

        column.push(
            line.on_change(move |next, _, cx| set(&draft, "home", Value::Bool(next), cx))
                .into_any_element(),
        );
    }

    column.extend(extra_paths);

    div()
        .flex()
        .flex_col()
        .gap_6()
        .children(column)
        .into_any_element()
}

/// The extra folders are a plain list of paths: the configuration's own field draws them.
pub fn extra_paths_form<V: 'static>(
    draft: &Entity<ModuleDraft>,
    cx: &mut Context<V>,
) -> Entity<ConfigScreen> {
    let answers = draft.read(cx).answers().clone();

    cx.new(|cx| ConfigScreen::embedded(answers, Some(vec![EXTRA_PATHS.to_owned()]), cx))
}

/// A number typed into the frequency fields, written into the draft once it reads as one.
pub fn bound_number<V: 'static>(
    draft: &Entity<ModuleDraft>,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<V>,
) -> (Entity<InputState>, Subscription) {
    let value = number_of(draft.read(cx).value(key, cx), 0);
    let state = cx.new(|cx| {
        let mut state = InputState::new(window, cx);

        state.set_value(value.to_string(), window, cx);
        state
    });
    let draft = draft.clone();
    let subscription = cx.subscribe(&state, move |_, state, event: &InputEvent, cx| {
        if !matches!(event, InputEvent::Change) {
            return;
        }

        let held = draft.read(cx).value(key, cx);

        // Drawing the held number again must not count as a change of it.
        if let Ok(number) = state.read(cx).value().trim().parse::<u64>()
            && held.as_ref().and_then(Value::as_u64) != Some(number)
        {
            draft.update(cx, |draft, cx| {
                draft.set_value(key, Value::from(number), cx)
            });
        }
    });

    (state, subscription)
}

fn problem_line(problem: String, cx: &App) -> AnyElement {
    div()
        .text_small()
        .text_color(cx.theme().colors.danger)
        .child(problem)
        .into_any_element()
}
