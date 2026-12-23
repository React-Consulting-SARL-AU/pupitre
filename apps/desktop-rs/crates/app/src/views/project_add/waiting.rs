use gpui::{
    AnyElement, App, Entity, IntoElement, ParentElement, SharedString, Styled, div,
    prelude::FluentBuilder,
};
use ui::{
    ActiveTheme, Button, ButtonSize, IconButton, IconName, Inset, Panel, StatusDot, StatusShape,
    Tone,
};

use crate::i18n::{fill, t};
use crate::stores::navigation::Navigation;
use crate::views::project_add::attempts::Attempts;
use crate::views::project_add::store::{ProjectAdd, Run};

/// The creations left aside on this server, each with the way back to it.
pub fn waiting(attempts: &Entity<Attempts>, others: &[Entity<ProjectAdd>], cx: &App) -> AnyElement {
    let words = &t(cx).project_add;
    let line = cx.theme().colors.line;

    let rows = others.iter().enumerate().map(|(index, form)| {
        let held = form.read(cx);
        let name = if held.draft.name.is_empty() {
            words.aside_unnamed.to_owned()
        } else {
            held.draft.name.clone()
        };
        let (said, back, shape, tone) = match &held.run {
            Run::Running => (
                words.aside_running,
                words.aside_follow,
                StatusShape::Breathing,
                Tone::Neutral,
            ),
            Run::Failed { .. } => (
                words.aside_failed,
                words.aside_see,
                StatusShape::Struck,
                Tone::Danger,
            ),
            Run::Done { .. } => (
                words.aside_done,
                words.aside_open,
                StatusShape::Filled,
                Tone::Neutral,
            ),
            Run::Idle => (
                words.aside_draft,
                words.aside_resume,
                StatusShape::Empty,
                Tone::Neutral,
            ),
        };
        let done = match &held.run {
            Run::Done { name, .. } => Some(name.clone()),
            Run::Idle | Run::Running | Run::Failed { .. } => None,
        };
        let key = |field: &str| SharedString::from(format!("project-add-{field}-{index}"));
        let (resumed, resumer) = (form.clone(), attempts.clone());
        let (dropped, dropper) = (form.clone(), attempts.clone());

        div()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .when(index > 0, |row| row.border_t_1().border_color(line))
            .child(StatusDot::new(shape, tone))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(fill(said, &[("name", &name)])),
            )
            .child(
                Button::new(key("back"), back)
                    .icon(IconName::ArrowRight)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, _, cx| match &done {
                        Some(name) => Navigation::get(cx)
                            .update(cx, |navigation, cx| navigation.select(name, cx)),
                        None => {
                            resumer.update(cx, |attempts, cx| attempts.resume(&resumed, cx));
                        }
                    }),
            )
            .children((!matches!(held.run, Run::Running)).then(|| {
                IconButton::new(
                    key("dismiss"),
                    IconName::X,
                    fill(words.aside_dismiss, &[("name", &name)]),
                )
                .on_click(move |_, _, cx| {
                    dropper.update(cx, |attempts, cx| attempts.dismiss(&dropped, cx));
                })
            }))
    });

    Panel::new()
        .inset(Inset::None)
        .child(div().flex().flex_col().children(rows))
        .into_any_element()
}
