use std::time::SystemTime;

use contract::ProjectGitStatusResult;
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, IconButton, IconName,
    TypeExt, WaitingLine,
};

use crate::format::since;
use crate::i18n::{Locale, Strings, fill, locale, t};
use crate::views::project::store::{GitReading, ProjectPage};
use crate::views::scaffold::said;

/// Below this the words would stack one by one: the gestures wrap under them instead.
const STATE_MIN: f32 = 180.;

/// The only read that leaves the machine: never on a timer, and stamped so an old answer is not taken as live.
pub fn git_state(page: &ProjectPage, cx: &mut Context<ProjectPage>) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let locale = locale(cx);
    let ruled = |content: AnyElement| {
        div()
            .border_t_1()
            .border_color(colors.line)
            .pt_3()
            .child(content)
            .into_any_element()
    };

    match &page.git {
        GitReading::Reading => {
            ruled(WaitingLine::new("git-reading", strings.project.git_querying).into_any_element())
        }
        GitReading::Failed(error) => {
            let (message, fix) = said(strings, error);
            let entity = cx.entity();

            ruled(
                Callout::new(CalloutTone::Danger, message)
                    .fix(fix)
                    .bare()
                    .action(
                        Button::new("git-retry", strings.common.retry)
                            .icon(IconName::RotateCw)
                            .size(ButtonSize::Sm)
                            .on_click(move |_, _, cx| {
                                entity.update(cx, |page, cx| page.read_git(cx));
                            }),
                    )
                    .into_any_element(),
            )
        }
        GitReading::Read { git, .. } if !git.repo => div()
            .font_data()
            .text_small()
            .text_color(colors.ink_3)
            .child(strings.project.git_not_repo)
            .into_any_element(),
        GitReading::Read { git, at } => {
            ruled(state_line(page, git, *at, strings, locale, cx).into_any_element())
        }
    }
}

fn summary(
    git: &ProjectGitStatusResult,
    strings: &Strings,
    locale: Locale,
    cx: &Context<ProjectPage>,
) -> AnyElement {
    let colors = cx.theme().colors;

    if !git.problem.is_empty() {
        return Callout::new(CalloutTone::Warn, git.problem.clone())
            .bare()
            .into_any_element();
    }

    if git.upstream.is_empty() {
        return div()
            .font_data()
            .text_small()
            .text_color(colors.ink_3)
            .child(strings.project.git_no_upstream)
            .into_any_element();
    }

    let commits = |count: u64| locale.plural(strings.project.commit, count as usize);
    let mut words = if git.behind > 0 {
        fill(
            strings.project.git_behind,
            &[("commits", &commits(git.behind))],
        )
    } else {
        fill(
            strings.project.git_up_to_date,
            &[("upstream", &git.upstream)],
        )
    };

    if git.ahead > 0 {
        words.push_str(" · ");
        words.push_str(&fill(
            strings.project.git_ahead,
            &[("commits", &commits(git.ahead))],
        ));
    }

    div()
        .font_data()
        .text_small()
        .text_color(if git.behind > 0 {
            colors.ink
        } else {
            colors.ink_3
        })
        .child(words)
        .into_any_element()
}

fn state_line(
    page: &ProjectPage,
    git: &ProjectGitStatusResult,
    at: SystemTime,
    strings: &Strings,
    locale: Locale,
    cx: &mut Context<ProjectPage>,
) -> impl IntoElement + use<> {
    let colors = cx.theme().colors;
    let mut read = String::new();

    if !git.subject.is_empty() {
        read.push_str(&fill(
            strings.project.git_last_commit,
            &[("subject", &git.subject)],
        ));
        read.push_str(" · ");
    }

    read.push_str(&fill(
        strings.project.git_read_at,
        &[("when", &since(locale, at, SystemTime::now()))],
    ));

    let pull = (git.behind > 0).then(|| {
        let entity = cx.entity();

        Button::new("git-pull", strings.project.git_pull)
            .icon(IconName::Download)
            .size(ButtonSize::Sm)
            .variant(ButtonVariant::Inverse)
            .loading(page.syncing)
            .disabled(page.is_reading("git"))
            .on_click(move |_, _, cx| entity.update(cx, |page, cx| page.sync(cx)))
    });

    let entity = cx.entity();

    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w(u(STATE_MIN))
                .child(summary(git, strings, locale, cx))
                .child(
                    div()
                        .mt_1()
                        .truncate()
                        .font_data()
                        .text_caption()
                        .text_color(colors.ink_3)
                        .child(read),
                ),
        )
        .when_some(pull, |line, pull| line.child(pull))
        .child(
            IconButton::new(
                "git-check",
                IconName::RotateCw,
                strings.project.git_query_label,
            )
            .glyph(12.)
            .loading(page.is_reading("git"))
            .on_click(move |_, _, cx| entity.update(cx, |page, cx| page.read_git(cx))),
        )
}
