use gpui::{
    App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder,
};
use ui::scale::u;
use ui::{ActiveTheme, Icon, IconName, TypeExt};

use crate::i18n::t;
use crate::views::files::paths::{crumbs, under};
use crate::views::files::store::Files;

/// The browser's root, the server's or a project's folder, as its first crumb names it.
pub fn root_label(root: &str, cx: &App) -> SharedString {
    if root.is_empty() {
        t(cx).files.root_server.into()
    } else {
        root.rsplit('/').next().unwrap_or(root).to_owned().into()
    }
}

/// The folders walked from the browser's root; each one opens again, the last is where the reader is.
pub fn trail(root: &str, path: &str, files: Entity<Files>, cx: &App) -> impl IntoElement {
    let colors = cx.theme().colors;
    let below = path
        .strip_prefix(root)
        .unwrap_or(path)
        .trim_start_matches('/');
    let walked = crumbs(below);
    let last = walked.len();

    let crumb = |at: usize, label: SharedString, path: String| {
        let files = files.clone();
        let here = at == last;

        div()
            .id(SharedString::from(format!("files-crumb-{at}")))
            .px(u(6.))
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .text_color(if here { colors.ink } else { colors.ink_2 })
            .when(here, |crumb| crumb.font_weight(FontWeight::MEDIUM))
            .when(at > 0, |crumb| crumb.font_data())
            .hover(|style| style.bg(colors.raised).text_color(colors.ink))
            .on_click(move |_, _, cx| {
                files.update(cx, |files, cx| files.browse(path.clone(), cx));
            })
            .child(label)
    };

    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(u(2.))
        .min_w_0()
        .text_small()
        .child(crumb(0, root_label(root, cx), root.to_owned()))
        .children(walked.iter().enumerate().map(|(index, name)| {
            div()
                .flex()
                .items_center()
                .gap(u(2.))
                .child(Icon::new(IconName::ChevronRight, colors.ink_4).size(12.))
                .child(crumb(
                    index + 1,
                    SharedString::from((*name).to_owned()),
                    under(root, &walked[..=index].join("/")),
                ))
        }))
}
