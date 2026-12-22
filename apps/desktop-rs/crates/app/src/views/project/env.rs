use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, div};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, ConfirmButton, IconName, SkeletonLines, TypeExt,
};

use crate::i18n::{fill, locale, t};
use crate::stores::load::Load;
use crate::views::project::store::{ProjectPage, REGENERATE};
use crate::views::scaffold::refused;

pub const PREVIEW_KEYS: usize = 4;

fn folder_of(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) | None => "/",
        Some(at) => &path[..at],
    }
}

// Only key names cross the channel, never values, so none can show here by accident.
pub fn env_panel(page: &ProjectPage, cx: &mut Context<ProjectPage>) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;

    let env = match &page.env {
        Load::Loading => {
            return SkeletonLines::new("env-reading", strings.project.env_reading, 2)
                .into_any_element();
        }
        Load::Refused(error) => {
            let entity = cx.entity();

            return refused("env-refused", error, cx)
                .retry(strings.common.retry, move |_, cx| {
                    entity.update(cx, |page, cx| page.read_env(false, cx));
                })
                .bare()
                .into_any_element();
        }
        Load::Ready(env) => env.clone(),
    };

    if !env.template && env.keys.is_empty() {
        return div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_control()
                    .text_color(colors.ink_2)
                    .child(strings.project.env_none),
            )
            .child(div().text_small().text_color(colors.ink_3).child(fill(
                strings.project.env_none_how,
                &[("folder", folder_of(&env.path))],
            )))
            .into_any_element();
    }

    let foldable = env.keys.len() > PREVIEW_KEYS;
    let shown = if foldable && !page.env_expanded {
        &env.keys[..PREVIEW_KEYS]
    } else {
        &env.keys[..]
    };
    let hidden = env.keys.len() - shown.len();
    let chip = |text: String| {
        div()
            .rounded_full()
            .border_1()
            .border_color(colors.line)
            .px_2()
            .py(u(2.))
            .font_data()
            .text_caption()
            .text_color(colors.ink_2)
            .child(text)
    };

    let keys = if env.keys.is_empty() {
        div()
            .text_control()
            .text_color(colors.ink_3)
            .child(strings.project.env_no_keys)
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .gap(u(6.))
            .child(
                div()
                    .font_data()
                    .text_caption()
                    .text_color(colors.ink_3)
                    .child(locale(cx).plural(strings.project.env_key_count, env.keys.len())),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(u(6.))
                    .children(shown.iter().map(|key| chip(key.clone())))
                    .children((hidden > 0).then(|| {
                        chip(fill(
                            strings.project.env_more,
                            &[("count", &hidden.to_string())],
                        ))
                        .border_dashed()
                        .text_color(colors.ink_3)
                    })),
            )
            .into_any_element()
    };

    let fold = foldable.then(|| {
        let entity = cx.entity();

        Button::new(
            "env-fold",
            if page.env_expanded {
                strings.project.env_show_less
            } else {
                strings.project.env_show_all
            },
        )
        .icon(if page.env_expanded {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        })
        .size(ButtonSize::Sm)
        .variant(ButtonVariant::Discreet)
        .on_click(move |_, _, cx| entity.update(cx, |page, cx| page.toggle_env(cx)))
    });

    let regenerate = env.template.then(|| {
        let entity = cx.entity();

        ConfirmButton::new(
            "env-regenerate",
            strings.project.env_regenerate,
            strings.project.env_regenerate_question,
            strings.project.env_regenerate,
            strings.common.cancel,
        )
        .icon(IconName::RefreshCw)
        .size(ButtonSize::Sm)
        .variant(ButtonVariant::Default)
        .working(page.pending.is(REGENERATE))
        .on_confirm(move |_, cx| entity.update(cx, |page, cx| page.read_env(true, cx)))
    });

    div()
        .flex()
        .flex_col()
        .gap(u(10.))
        .child(
            div()
                .font_data()
                .text_small()
                .text_color(colors.ink_3)
                .child(env.path.clone()),
        )
        .child(keys)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .children(env.written.then(|| {
                    div()
                        .font_data()
                        .text_caption()
                        .text_color(colors.ink_3)
                        .child(strings.project.env_written_now)
                }))
                .child(div().flex_1())
                .children(fold)
                .children(regenerate),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::folder_of;

    #[test]
    fn the_folder_is_what_holds_the_file() {
        assert_eq!(
            folder_of("/home/dev/projects/api/.env.local"),
            "/home/dev/projects/api"
        );
        assert_eq!(folder_of("/.env"), "/");
    }
}
