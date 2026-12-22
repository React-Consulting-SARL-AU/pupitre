use contract::ProjectBranchesResult;
use gpui::{AnyElement, App, Context, IntoElement, ParentElement, Styled, Window, div, relative};
use gpui_base::input::InputAccessibility;
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, FieldText, Icon,
    IconName, Select, SkeletonLines, TextField, TypeExt,
};

use crate::i18n::{fill, locale, t};
use crate::stores::load::Load;
use crate::views::project::fields::bound;
use crate::views::project::store::{CHECKOUT, ProjectPage};
use crate::views::scaffold::refused;

const BRANCH_MAX: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewBranchProblem {
    Invalid,
    Exists,
}

/// An existing name, local or remote, is switched to from the list, not created.
pub fn new_branch_problem(
    name: &str,
    branches: &ProjectBranchesResult,
) -> Option<NewBranchProblem> {
    let mut characters = name.chars();
    let valid = name.len() <= BRANCH_MAX
        && characters
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric())
        && characters.all(|rest| rest.is_ascii_alphanumeric() || "._/-".contains(rest));

    if !valid {
        return Some(NewBranchProblem::Invalid);
    }

    let held = |list: &[String]| list.iter().any(|branch| branch == name);

    (held(&branches.local) || held(&branches.remote)).then_some(NewBranchProblem::Exists)
}

/// Picking is not switching: the switch is its own button so a dirty tree reads the warning first.
pub fn branches(
    page: &ProjectPage,
    folder: &str,
    window: &mut Window,
    cx: &mut Context<ProjectPage>,
) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;

    let branches = match &page.branches {
        Load::Loading => {
            return SkeletonLines::new("branches-reading", strings.project.branches_reading, 1)
                .into_any_element();
        }
        Load::Refused(error) => {
            return refused("branches-refused", error, cx)
                .bare()
                .into_any_element();
        }
        Load::Ready(branches) => branches.clone(),
    };

    if !branches.repo {
        return div()
            .flex()
            .items_start()
            .gap_2()
            .text_color(colors.ink_3)
            .child(
                div()
                    .mt(u(1.))
                    .child(Icon::new(IconName::GitBranchPlus, colors.ink_3).size(13.)),
            )
            .child(
                div()
                    .min_w_0()
                    .child(
                        div()
                            .text_control()
                            .text_color(colors.ink_2)
                            .child(strings.project.branches_no_repo_title),
                    )
                    .child(
                        div()
                            .mt(u(2.))
                            .truncate()
                            .font_data()
                            .text_small()
                            .child(fill(
                                strings.project.branches_not_versioned,
                                &[("folder", folder)],
                            )),
                    ),
            )
            .into_any_element();
    }

    let form = &page.branch_form;
    let switching = page.pending.is(CHECKOUT);
    let remote_only: Vec<&String> = branches
        .remote
        .iter()
        .filter(|name| !branches.local.contains(name))
        .collect();
    let chosen = form
        .picked
        .clone()
        .filter(|picked| *picked != branches.current);

    let mut select = Select::new(
        "project-branch",
        strings.project.overview_branch,
        chosen.clone().unwrap_or_else(|| branches.current.clone()),
    )
    .text(FieldText::Data)
    .disabled(switching || form.creating);

    select = select.group(strings.project.branches_local);

    for name in &branches.local {
        select = select.option(name.clone(), name.clone());
    }

    if !remote_only.is_empty() {
        select = select.group(strings.project.branches_remote);

        for name in &remote_only {
            select = select.option((*name).clone(), (*name).clone());
        }
    }

    let picker = cx.entity();
    let select = select.on_change(move |value, _, cx| {
        let value = value.to_string();

        picker.update(cx, |page, cx| page.pick_branch(value, cx));
    });

    let switch = chosen.clone().map(|branch| {
        let entity = cx.entity();

        Button::new("branch-switch", strings.project.branches_switch)
            .icon(IconName::ArrowRightLeft)
            .size(ButtonSize::Sm)
            .variant(if branches.dirty {
                ButtonVariant::Danger
            } else {
                ButtonVariant::Inverse
            })
            .loading(switching)
            .on_click(move |_, _, cx| {
                let branch = branch.clone();

                entity.update(cx, |page, cx| page.checkout(branch, cx));
            })
    });

    let new = (chosen.is_none() && !form.creating).then(|| {
        let entity = cx.entity();

        Button::new("branch-new", strings.project.branches_new)
            .icon(IconName::GitBranchPlus)
            .size(ButtonSize::Sm)
            .variant(ButtonVariant::Discreet)
            .hint(strings.project.branches_new_hint)
            .disabled(switching)
            .on_click(move |_, _, cx| entity.update(cx, |page, cx| page.set_creating(true, cx)))
    });

    let creating = form
        .creating
        .then(|| create_form(page, &branches, window, cx));

    let warning = match (&chosen, form.creating) {
        (Some(branch), _) if branches.dirty => Some(fill(
            strings.project.branches_dirty_switch,
            &[("branch", branch)],
        )),
        (None, false) if branches.dirty => Some(strings.project.branches_dirty.to_owned()),
        _ => None,
    };

    let mut counts = format!(
        "{} · {}",
        branches.root,
        locale(cx).plural(strings.project.branches_local_count, branches.local.len())
    );

    if !remote_only.is_empty() {
        counts.push_str(" · ");
        counts
            .push_str(&locale(cx).plural(strings.project.branches_remote_count, remote_only.len()));
    }

    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().max_w(u(320.)).child(select))
                .children(switch.map(|switch| div().flex_none().child(switch)))
                .children(new.map(|new| div().flex_none().child(new))),
        )
        .children(creating)
        .children(warning.map(|words| Callout::new(CalloutTone::Warn, words).bare()))
        .children((!branches.dirty).then(|| {
            div()
                .truncate()
                .font_data()
                .text_small()
                .text_color(colors.ink_3)
                .child(counts)
        }))
        .into_any_element()
}

/// Creation rides `project.checkout`, so a dirty tree is refused the same way: the form warns first.
fn create_form(
    page: &ProjectPage,
    branches: &ProjectBranchesResult,
    window: &mut Window,
    cx: &mut Context<ProjectPage>,
) -> impl IntoElement + use<> {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let switching = page.pending.is(CHECKOUT);
    let name = page.branch_form.name.trim().to_owned();
    let problem = (!name.is_empty())
        .then(|| new_branch_problem(&name, branches))
        .flatten();
    let typed = cx.entity();
    let state = bound(
        "branch-new-name",
        &page.branch_form.name,
        strings.project.branches_new_placeholder,
        window,
        cx,
        move |value, cx| typed.update(cx, |page, cx| page.type_branch(value, cx)),
    );
    let label = strings.project.branches_new_name;

    state.update(cx, |state, _| {
        state.set_accessibility(InputAccessibility::new(None).with_label(Some(label.into())));
    });

    let refused = page.branch_form.touched && problem.is_some();
    let problem_words = problem.filter(|_| refused).map(|problem| match problem {
        NewBranchProblem::Invalid => strings.project.branches_invalid_name.to_owned(),
        NewBranchProblem::Exists => fill(strings.project.branches_exists, &[("branch", &name)]),
    });
    let sendable = !name.is_empty() && problem.is_none();

    let create = {
        let entity = cx.entity();
        let name = name.clone();

        Button::new("branch-create", strings.project.branches_create)
            .icon(IconName::GitBranchPlus)
            .size(ButtonSize::Sm)
            .variant(if branches.dirty {
                ButtonVariant::Danger
            } else {
                ButtonVariant::Inverse
            })
            .disabled(!sendable)
            .loading(switching)
            .on_click(move |_, _, cx| {
                let name = name.clone();

                entity.update(cx, |page, cx| page.checkout(name, cx));
            })
    };

    let cancel = {
        let entity = cx.entity();

        Button::new("branch-cancel", strings.common.cancel)
            .size(ButtonSize::Sm)
            .variant(ButtonVariant::Discreet)
            .disabled(switching)
            .on_click(move |_, _, cx| entity.update(cx, |page, cx| page.set_creating(false, cx)))
    };

    let entered = {
        let entity = cx.entity();
        let name = name.clone();

        move |_: &mut Window, cx: &mut App| {
            let name = name.clone();

            entity.update(cx, |page, cx| {
                page.touch_branch(cx);

                if sendable && !page.pending.is(CHECKOUT) {
                    page.checkout(name, cx);
                }
            });
        }
    };
    let left = {
        let entity = cx.entity();

        move |_: &mut Window, cx: &mut App| entity.update(cx, |page, cx| page.touch_branch(cx))
    };

    let field = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div().w(u(320.)).child(
                TextField::line(&state)
                    .text(FieldText::Data)
                    .wrong(refused)
                    .disabled(switching)
                    .on_submit(entered)
                    .on_blur(left),
            ),
        )
        .child(create)
        .child(cancel);

    let dirty = (branches.dirty && sendable).then(|| {
        Callout::new(
            CalloutTone::Warn,
            fill(strings.project.branches_dirty_create, &[("branch", &name)]),
        )
        .bare()
    });

    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(field)
        .child(
            div()
                .font_data()
                .text_caption()
                .text_color(colors.ink_3)
                .child(fill(
                    strings.project.branches_new_from,
                    &[("branch", &branches.current)],
                )),
        )
        .children(problem_words.map(|words| {
            div()
                .text_small()
                .line_height(relative(1.625))
                .text_color(colors.danger)
                .child(words)
        }))
        .children(dirty)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn branches() -> ProjectBranchesResult {
        ProjectBranchesResult {
            current: "main".into(),
            dirty: false,
            local: vec!["main".into()],
            remote: vec!["release/2.4".into()],
            repo: true,
            root: "/home/dev/projects/api".into(),
        }
    }

    #[test]
    fn a_new_branch_is_a_git_name_nobody_holds() {
        assert_eq!(new_branch_problem("feat/x", &branches()), None);
        assert_eq!(
            new_branch_problem("-x", &branches()),
            Some(NewBranchProblem::Invalid)
        );
        assert_eq!(
            new_branch_problem("a b", &branches()),
            Some(NewBranchProblem::Invalid)
        );
        assert_eq!(
            new_branch_problem("main", &branches()),
            Some(NewBranchProblem::Exists)
        );
        assert_eq!(
            new_branch_problem("release/2.4", &branches()),
            Some(NewBranchProblem::Exists)
        );
    }
}
