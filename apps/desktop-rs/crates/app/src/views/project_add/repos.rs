//! Electron's `project-add-repos.tsx`, `-repo-row` and `-repo-picked`: the account's repositories, searched
//! by name, one picked folding to its summary.

use std::time::SystemTime;

use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use platform::GithubRepo;
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, Field, Icon, IconButton,
    IconName, ScrollArea, TextField, TypeExt, WaitingNotice, beside_field,
};

use crate::format::since;
use crate::i18n::{locale, t};
use crate::stores::navigation::{Navigation, SettingsSection};
use crate::views::project::fields::bound;
use crate::views::project_add::github::{Repos, matching};
use crate::views::project_add::store::ProjectAdd;
use crate::views::scaffold::said;

/// A never-pushed repository has no parsable date: it shows none.
fn pushed_since(stamp: &str, cx: &Context<ProjectAdd>) -> Option<String> {
    let at: SystemTime = chrono::DateTime::parse_from_rfc3339(stamp).ok()?.into();

    Some(since(locale(cx), at, SystemTime::now()))
}

/// The lock says its words to a screen reader, as Electron's `aria-label` does.
fn private_mark(id: ElementId, size: f32, cx: &Context<ProjectAdd>) -> impl IntoElement + use<> {
    div()
        .id(id)
        .flex_none()
        .aria_label(t(cx).project_add.github_private)
        .child(Icon::new(IconName::Lock, cx.theme().colors.ink_3).size(size))
}

fn branch_mark(branch: &str, cx: &Context<ProjectAdd>) -> impl IntoElement + use<> {
    let colors = cx.theme().colors;

    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .font_data()
        .text_caption()
        .text_color(colors.ink_3)
        .child(Icon::new(IconName::GitBranch, colors.ink_3).size(11.))
        .child(branch.to_owned())
}

pub fn repos(form: &ProjectAdd, window: &mut Window, cx: &mut Context<ProjectAdd>) -> AnyElement {
    let strings = t(cx);
    let words = &strings.project_add;

    match &form.repos {
        Repos::Absent => {
            let button = Button::new("github-connect", words.github_connect)
                .icon(IconName::Settings)
                .on_click(|_, _, cx| {
                    Navigation::get(cx).update(cx, |navigation, cx| {
                        navigation.open_settings(SettingsSection::Connections, cx);
                    });
                });

            Callout::new(CalloutTone::Info, words.github_absent)
                .fix(Some(words.github_absent_fix))
                .action(button)
                .bare()
                .into_any_element()
        }
        Repos::Failed(error) => {
            let (message, fix) = said(strings, error);
            let entity = cx.entity();

            Callout::new(CalloutTone::Danger, message)
                .fix(fix)
                .action(
                    Button::new("github-retry", strings.common.retry)
                        .icon(IconName::RefreshCw)
                        .on_click(move |_, _, cx| {
                            entity.update(cx, |form, cx| form.load_repos(true, cx));
                        }),
                )
                .bare()
                .into_any_element()
        }
        Repos::Idle | Repos::Loading => {
            WaitingNotice::new("github-loading", words.github_loading).into_any_element()
        }
        Repos::Ready(all) => {
            let chosen = all.iter().find(|repo| repo.clone_url == form.draft.source);

            match chosen {
                Some(repo) if !form.repos_changing => picked(repo, cx),
                _ => search(form, all, window, cx),
            }
        }
    }
}

fn picked(repo: &GithubRepo, cx: &mut Context<ProjectAdd>) -> AnyElement {
    let words = &t(cx).project_add;
    let colors = cx.theme().colors;
    let entity = cx.entity();
    let pushed = pushed_since(&repo.pushed_at, cx);

    div()
        .id("github-picked")
        .flex()
        .items_center()
        .gap_3()
        .rounded_md()
        .border_1()
        .border_color(colors.line)
        .bg(colors.sunken)
        .px_3()
        .py(u(10.))
        .child(Icon::new(IconName::FolderGit2, colors.ink_3).size(13.))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(u(2.))
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(u(6.))
                        .child(
                            div()
                                .truncate()
                                .font_data()
                                .text_small()
                                .text_color(colors.ink)
                                .child(repo.full_name.clone()),
                        )
                        .when(repo.private, |line| {
                            line.child(private_mark("github-picked-private".into(), 11., cx))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .text_caption()
                        .text_color(colors.ink_3)
                        .when(!repo.default_branch.is_empty(), |line| {
                            line.child(branch_mark(&repo.default_branch, cx))
                        })
                        .children(pushed),
                ),
        )
        .child(
            Button::new("github-change", words.github_change)
                .icon(IconName::ArrowLeftRight)
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Discreet)
                .on_click(move |_, _, cx| entity.update(cx, |form, cx| form.change_repo(cx))),
        )
        .into_any_element()
}

fn search(
    form: &ProjectAdd,
    all: &[GithubRepo],
    window: &mut Window,
    cx: &mut Context<ProjectAdd>,
) -> AnyElement {
    let strings = t(cx);
    let words = &strings.project_add;
    let colors = cx.theme().colors;
    let count = all.len();
    let typed = cx.entity();
    let filter = bound(
        ElementId::Name(format!("github-filter-{count}").into()),
        &form.repo_filter,
        locale(cx).plural(words.github_filter_placeholder, count),
        window,
        cx,
        move |value, cx| typed.update(cx, |form, cx| form.set_repo_filter(value, cx)),
    );
    let shown = matching(all, &form.repo_filter);

    let field = Field::new(
        words.github_filter_label,
        TextField::line(&filter).prefix(Icon::new(IconName::Search, colors.ink_4).size(13.)),
    )
    .required(true);

    let refresh = {
        let entity = cx.entity();

        IconButton::new("github-refresh", IconName::RefreshCw, words.github_refresh)
            .on_click(move |_, _, cx| entity.update(cx, |form, cx| form.load_repos(true, cx)))
    };

    let list = form.repos_open.then(|| {
        let body = if shown.is_empty() {
            div()
                .px_3()
                .py_3()
                .text_small()
                .text_color(colors.ink_3)
                .child(format!(
                    "{} · {}",
                    words.github_empty, words.github_empty_detail
                ))
                .into_any_element()
        } else {
            let mut rows = Vec::with_capacity(shown.len());

            for (index, repo) in shown.iter().enumerate() {
                rows.push(row(index, repo, form, cx));
            }

            div()
                .max_h(u(256.))
                .child(
                    ScrollArea::new("github-repos").child(div().flex().flex_col().children(rows)),
                )
                .into_any_element()
        };

        div()
            .id("github-repos-list")
            .aria_label(words.github_list_label)
            .rounded_md()
            .border_1()
            .border_color(colors.line)
            .bg(colors.sunken)
            .overflow_hidden()
            .child(body)
    });

    let opener = cx.entity();
    let closer = cx.entity();

    div()
        .id("github-search")
        .flex()
        .flex_col()
        .gap_2()
        .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
            opener.update(cx, |form, cx| {
                if !form.repos_open {
                    form.open_repos(true, cx);
                }
            });
        })
        .on_mouse_down_out(move |_, _, cx| {
            closer.update(cx, |form, cx| {
                if form.repos_open {
                    form.open_repos(false, cx);
                }
            });
        })
        .child(
            div()
                .flex()
                .items_end()
                .gap_2()
                .child(div().flex_1().min_w_0().child(field))
                .child(beside_field(refresh)),
        )
        .children(list)
        .into_any_element()
}

fn row(
    index: usize,
    repo: &GithubRepo,
    form: &ProjectAdd,
    cx: &mut Context<ProjectAdd>,
) -> impl IntoElement + use<> {
    let colors = cx.theme().colors;
    let picked = repo.clone_url == form.draft.source;
    let entity = cx.entity();
    let chosen = repo.clone();

    div()
        .id(ElementId::NamedInteger("github-repo".into(), index as u64))
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .py(u(10.))
        .cursor_pointer()
        .when(index > 0, |row| row.border_t_1().border_color(colors.line))
        .when(picked, |row| row.bg(colors.raised))
        .hover(|style| style.bg(colors.raised))
        .on_click(move |_, _, cx| {
            let chosen = chosen.clone();

            entity.update(cx, |form, cx| form.pick_repo(chosen, cx));
        })
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(u(6.))
                .when(repo.private, |line| {
                    line.child(private_mark(
                        ElementId::NamedInteger("github-repo-private".into(), index as u64),
                        12.,
                        cx,
                    ))
                })
                .child(
                    div()
                        .truncate()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink)
                        .child(repo.full_name.clone()),
                ),
        )
        .when(!repo.default_branch.is_empty(), |line| {
            line.child(branch_mark(&repo.default_branch, cx))
        })
        .child(
            div()
                .flex_none()
                .text_caption()
                .text_color(colors.ink_3)
                .children(pushed_since(&repo.pushed_at, cx)),
        )
}
