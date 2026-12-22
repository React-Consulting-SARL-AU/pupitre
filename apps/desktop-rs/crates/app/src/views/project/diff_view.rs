use std::rc::Rc;

use contract::schema::{ProjectWorkingTreeResultFilesItem, ProjectWorkingTreeResultFilesItemStage};
use gpui::{
    AnyElement, App, Context, ElementId, FocusHandle, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, svg,
};
use ui::scale::u;
use ui::{
    ActiveTheme, Callout, CalloutTone, CopyButton, IconButton, IconName, ScrollArea, TypeExt,
    VirtualList, WaitingLine, with_tooltip,
};

use crate::i18n::{Strings, fill, locale, t};
use crate::stores::load::Load;
use crate::views::project::patch::{PatchRow, ReadDiff, RowKind, split_path};
use crate::views::project::store::ProjectPage;
use crate::views::scaffold::refused;

use ProjectWorkingTreeResultFilesItemStage as Stage;

const ORDER: [Stage; 3] = [Stage::Staged, Stage::Unstaged, Stage::Untracked];
const ROW_HEIGHT: f32 = 20.;

type FileChange = ProjectWorkingTreeResultFilesItem;

pub fn drawn_order(files: &[FileChange]) -> Vec<String> {
    ORDER
        .iter()
        .flat_map(|stage| {
            files
                .iter()
                .filter(move |file| file.stage == *stage)
                .map(|file| file.path.clone())
        })
        .collect()
}

/// None when the key does not move the selection.
pub fn path_after_key(key: &str, order: &[String], selected: Option<&str>) -> Option<String> {
    let step: i64 = match key {
        "down" | "j" => 1,
        "up" | "k" => -1,
        _ => return None,
    };
    let last = order.len().checked_sub(1)?;
    let here = selected.and_then(|selected| order.iter().position(|path| path == selected));

    let at = match here {
        None if step > 0 => 0,
        None => last,
        Some(here) => (here as i64 + step).clamp(0, last as i64) as usize,
    };

    order.get(at).cloned()
}

fn stage_look(stage: Stage, strings: &Strings, cx: &App) -> (&'static str, Hsla) {
    let colors = cx.theme().colors;

    match stage {
        Stage::Staged => (strings.project.diff_stage_staged, colors.ok),
        Stage::Unstaged => (strings.project.diff_stage_unstaged, colors.warn),
        Stage::Untracked => (strings.project.diff_stage_untracked, colors.ink_2),
    }
}

/// The icon follows git's letter, not our own reading of it.
fn icon_for(change: &FileChange) -> IconName {
    if change.stage == Stage::Untracked || change.code.contains('A') {
        IconName::Plus
    } else if change.code.contains('D') {
        IconName::Minus
    } else {
        IconName::Ellipsis
    }
}

fn count(added: i64, removed: i64, cx: &App) -> Option<AnyElement> {
    let colors = cx.theme().colors;

    (added > 0 || removed > 0).then(|| {
        div()
            .flex()
            .flex_none()
            .gap_1()
            .font_data()
            .text_caption()
            .when(added > 0, |line| {
                line.child(div().text_color(colors.ok).child(format!("+{added}")))
            })
            .when(removed > 0, |line| {
                line.child(div().text_color(colors.danger).child(format!("−{removed}")))
            })
            .into_any_element()
    })
}

fn centered(content: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .size_full()
        .items_center()
        .justify_center()
        .p_6()
        .child(content)
        .into_any_element()
}

fn quiet(text: &'static str, cx: &App) -> AnyElement {
    centered(
        div()
            .text_control()
            .text_color(cx.theme().colors.ink_3)
            .child(text),
    )
}

// Read-only on purpose: a misclick here would cost work on a machine the reader is not looking at.
pub fn diff_body(
    page: &ProjectPage,
    window: &mut Window,
    cx: &mut Context<ProjectPage>,
) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;

    let tree = match &page.tree {
        Load::Loading => {
            return centered(WaitingLine::new(
                "tree-reading",
                strings.project.diff_reading_tree,
            ));
        }
        Load::Refused(error) => {
            let entity = cx.entity();

            return div()
                .p_4()
                .child(refused("tree-refused", error, cx).retry(
                    strings.common.retry,
                    move |_, cx| {
                        entity.update(cx, |page, cx| page.read_tree(cx));
                    },
                ))
                .into_any_element();
        }
        Load::Ready(tree) => tree,
    };

    if !tree.repo {
        return quiet(strings.project.diff_not_repo, cx);
    }

    let (added, removed) = tree.files.iter().fold((0, 0), |(added, removed), file| {
        (added + file.added.max(0), removed + file.removed.max(0))
    });
    let selected = page.diff.as_ref().map(|(path, _)| path.clone());

    let reload = {
        let entity = cx.entity();

        IconButton::new(
            "tree-reload",
            IconName::RefreshCw,
            strings.project.diff_reload_tree,
        )
        .glyph(12.)
        .loading(page.is_reading("tree"))
        .on_click(move |_, _, cx| entity.update(cx, |page, cx| page.read_tree(cx)))
    };

    let branch = if tree.branch.is_empty() {
        strings.project.diff_detached_head.to_owned()
    } else if tree.upstream.is_empty() {
        tree.branch.clone()
    } else {
        format!("{} → {}", tree.branch, tree.upstream)
    };

    let bar = div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_3()
        .border_b_1()
        .border_color(colors.line)
        .px_4()
        .py_2()
        .font_data()
        .text_small()
        .text_color(colors.ink_3)
        .child(branch)
        .child(if tree.files.is_empty() {
            strings.project.clean.to_owned()
        } else {
            locale(cx).plural(strings.project.file, tree.files.len())
        })
        .children(count(added, removed, cx))
        .child(div().flex_1())
        .child(div().text_caption().child(strings.project.diff_read_only))
        .child(reload);

    let content = if tree.files.is_empty() {
        quiet(strings.project.diff_nothing_changed, cx)
    } else {
        let files = file_list(&tree.files, selected.as_deref(), window, cx);
        let patch = patch_pane(page, &tree.files, cx);

        div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .w(u(272.))
                    .flex_none()
                    .min_h_0()
                    .border_r_1()
                    .border_color(colors.line)
                    .child(files),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .children(patch),
            )
            .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .size_full()
        .child(bar)
        .child(content)
        .into_any_element()
}

fn file_list(
    files: &[FileChange],
    selected: Option<&str>,
    window: &mut Window,
    cx: &mut Context<ProjectPage>,
) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let order = drawn_order(files);
    let focus: FocusHandle = window
        .use_keyed_state("diff-files-focus", cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let held = selected.map(str::to_owned);
    let keyed = cx.entity();

    let mut groups = Vec::new();

    for stage in ORDER {
        let group: Vec<&FileChange> = files.iter().filter(|file| file.stage == stage).collect();

        if group.is_empty() {
            continue;
        }

        let (label, tint) = stage_look(stage, strings, cx);

        groups.push(
            div()
                .border_b_1()
                .border_color(colors.line)
                .bg(colors.base)
                .px_3()
                .py_1()
                .font_data()
                .text_caption()
                .text_color(tint)
                .child(format!("{} · {}", label.to_uppercase(), group.len()))
                .into_any_element(),
        );

        for change in group {
            groups.push(file_row(
                change,
                selected == Some(change.path.as_str()),
                window,
                cx,
            ));
        }
    }

    div()
        .id("diff-files")
        .size_full()
        .track_focus(&focus)
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            let Some(next) = path_after_key(&event.keystroke.key, &order, held.as_deref()) else {
                return;
            };

            if Some(next.as_str()) != held.as_deref() {
                cx.stop_propagation();
                keyed.update(cx, |page, cx| page.read_diff(next, cx));
            }
        })
        .child(ScrollArea::new("diff-files-scroll").child(div().flex().flex_col().children(groups)))
        .into_any_element()
}

fn file_row(
    change: &FileChange,
    active: bool,
    window: &mut Window,
    cx: &mut Context<ProjectPage>,
) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let (dir, name) = split_path(&change.path);
    let (_, tint) = stage_look(change.stage, strings, cx);
    let entity = cx.entity();
    let path = change.path.clone();
    let id = ElementId::Name(format!("diff-file-{}", change.path).into());
    let code = change.code.trim();
    let tip = format!(
        "{} · {}",
        change.path,
        if code.is_empty() {
            change.code.as_str()
        } else {
            code
        }
    );

    let mut title = name.to_owned();

    if let Some(from) = &change.from {
        title.push_str(" ← ");
        title.push_str(split_path(from).1);
    }

    let trailing = if change.binary {
        Some(
            div()
                .flex_none()
                .font_data()
                .text_caption()
                .text_color(colors.ink_3)
                .child(strings.project.diff_binary)
                .into_any_element(),
        )
    } else {
        count(change.added, change.removed, cx)
    };

    let row = div()
        .id(id.clone())
        .flex()
        .w_full()
        .items_center()
        .gap_2()
        .border_b_1()
        .border_color(colors.line)
        .px_3()
        .py_2()
        .cursor_pointer()
        .when(active, |row| row.bg(colors.raised))
        .when(!active, |row| row.hover(|style| style.bg(colors.sunken)))
        .on_click(move |_, _, cx| {
            let path = path.clone();

            entity.update(cx, |page, cx| page.read_diff(path, cx));
        })
        .child(
            svg()
                .path(icon_for(change).path())
                .size(u(12.))
                .flex_none()
                .text_color(tint),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_data()
                .text_small()
                .child(
                    div()
                        .truncate()
                        .text_color(if active { colors.ink } else { colors.ink_2 })
                        .child(title),
                )
                .when(!dir.is_empty(), |cell| {
                    cell.child(
                        div()
                            .truncate()
                            .text_caption()
                            .text_color(colors.ink_3)
                            .child(dir.to_owned()),
                    )
                }),
        )
        .children(trailing);

    with_tooltip(row, &id, tip.into(), window, cx).into_any_element()
}

fn patch_pane(
    page: &ProjectPage,
    files: &[FileChange],
    cx: &mut Context<ProjectPage>,
) -> Vec<AnyElement> {
    let strings = t(cx);
    let colors = cx.theme().colors;

    let Some((path, diff)) = &page.diff else {
        return vec![quiet(strings.project.diff_pick_file, cx)];
    };

    let change = files.iter().find(|file| file.path == *path);
    let read = diff.ready();
    let mut parts = Vec::new();

    if let Some(change) = change {
        let patch = read
            .filter(|read| !read.diff.binary && !read.diff.patch.is_empty())
            .map(|read| read.diff.patch.clone());
        let copy = patch.map(|patch| {
            CopyButton::new(
                "copy-patch",
                strings.project.diff_copy_patch,
                strings.common.copied,
                patch,
            )
            .hint(fill(
                strings.project.diff_copy_patch_hint,
                &[("path", &change.path)],
            ))
        });

        parts.push(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .border_b_1()
                .border_color(colors.line)
                .px_4()
                .py(u(6.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink_2)
                        .child(change.path.clone()),
                )
                .children(
                    (!change.binary)
                        .then(|| count(change.added, change.removed, cx))
                        .flatten(),
                )
                .children(copy)
                .into_any_element(),
        );
    }

    if let Some(read) = read.filter(|read| !read.diff.problem.is_empty()) {
        parts.push(
            div()
                .flex_none()
                .border_b_1()
                .border_color(colors.line)
                .px_4()
                .py_2()
                .child(Callout::new(CalloutTone::Warn, read.diff.problem.clone()))
                .into_any_element(),
        );
    }

    let body = match diff {
        Load::Loading => centered(WaitingLine::new(
            "diff-reading",
            strings.project.diff_reading,
        )),
        Load::Refused(error) => {
            let entity = cx.entity();
            let path = path.clone();

            div()
                .p_4()
                .child(refused("diff-refused", error, cx).retry(
                    strings.common.retry,
                    move |_, cx| {
                        let path = path.clone();

                        entity.update(cx, |page, cx| page.read_diff(path, cx));
                    },
                ))
                .into_any_element()
        }
        Load::Ready(read) if read.diff.binary => quiet(strings.project.diff_binary_file, cx),
        Load::Ready(read) if read.rows.is_empty() => {
            if read.diff.problem.is_empty() {
                quiet(strings.project.diff_no_text_change, cx)
            } else {
                div().into_any_element()
            }
        }
        Load::Ready(read) => patch_rows(read),
    };

    parts.push(div().flex_1().min_h_0().child(body).into_any_element());
    parts
}

/// The sign carries the meaning; the faint tint only groups the lines.
fn patch_rows(read: &ReadDiff) -> AnyElement {
    let rows = Rc::clone(&read.rows);

    VirtualList::new("patch-rows", rows.len(), move |range, _, cx| {
        range
            .filter_map(|index| rows.get(index).map(|row| patch_row(row, cx)))
            .collect()
    })
    .into_any_element()
}

fn patch_row(row: &PatchRow, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;
    let (sign, ink, tint) = match row.kind {
        RowKind::Add => ("+", colors.ok, Some(colors.ok.opacity(0.1))),
        RowKind::Remove => ("−", colors.danger, Some(colors.danger.opacity(0.1))),
        RowKind::Context => (" ", colors.ink_2, None),
        RowKind::Hunk => (" ", colors.ink_3, Some(colors.sunken)),
        RowKind::Meta => (" ", colors.ink_3, None),
    };
    let number = |value: Option<u64>| {
        div()
            .w(u(40.))
            .flex_none()
            .border_r_1()
            .border_color(colors.line)
            .px(u(6.))
            .text_right()
            .text_caption()
            .text_color(colors.ink_3)
            .child(value.map_or_else(String::new, |value| value.to_string()))
    };

    div()
        .flex()
        .w_full()
        .h(u(ROW_HEIGHT))
        .items_center()
        .font_data()
        .text_small()
        .whitespace_nowrap()
        .when_some(tint, |line, tint| line.bg(tint))
        .child(number(row.before))
        .child(number(row.after))
        .child(
            div()
                .w(u(20.))
                .flex_none()
                .text_center()
                .text_color(ink)
                .child(sign),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .pr_4()
                .text_color(ink)
                .child(if row.text.is_empty() {
                    " ".to_owned()
                } else {
                    row.text.clone()
                }),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(path: &str, stage: Stage) -> FileChange {
        FileChange {
            added: 1,
            binary: false,
            code: " M".into(),
            from: None,
            path: path.into(),
            removed: 0,
            stage,
        }
    }

    #[test]
    fn files_are_drawn_by_stage_and_walked_by_the_arrows() {
        let files = vec![
            change("b", Stage::Untracked),
            change("a", Stage::Unstaged),
            change("c", Stage::Staged),
        ];
        let order = drawn_order(&files);

        assert_eq!(order, vec!["c", "a", "b"]);
        assert_eq!(path_after_key("down", &order, None).as_deref(), Some("c"));
        assert_eq!(path_after_key("k", &order, None).as_deref(), Some("b"));
        assert_eq!(path_after_key("j", &order, Some("c")).as_deref(), Some("a"));
        assert_eq!(
            path_after_key("down", &order, Some("b")).as_deref(),
            Some("b")
        );
        assert_eq!(path_after_key("x", &order, Some("b")), None);
        assert_eq!(path_after_key("down", &[], None), None);
    }
}
