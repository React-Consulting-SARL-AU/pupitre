use std::collections::BTreeMap;

use contract::Project;
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Transformation, div, percentage, prelude::FluentBuilder,
    relative, svg,
};
use serde_json::json;
use ui::scale::u;
use ui::{ActiveTheme, Icon, IconName, StatusDot, StatusShape, TypeExt};

use crate::i18n::t;
use crate::looks::{project_look, state_word};
use crate::memory::{recall, remember};
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::project::folder::folders;

const FOLDED_KEY: &str = "sidebarFoldedFolders";

/// The folders folded in the sidebar, by server.
type Folded = BTreeMap<String, Vec<String>>;

fn remembered(cx: &App) -> Folded {
    recall(cx, FOLDED_KEY)
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

pub fn folded_folders(cx: &App) -> Vec<String> {
    Servers::get(cx)
        .read(cx)
        .active()
        .and_then(|server| remembered(cx).remove(server))
        .unwrap_or_default()
}

/// A folder no project sits in any more is forgotten, so it comes back unfolded.
pub fn toggle_folder(folder: &str, cx: &mut App) {
    let Some(server) = Servers::get(cx).read(cx).active().map(str::to_owned) else {
        return;
    };
    let known = folders(Snapshot::get(cx).read(cx).projects(Some(&server)));
    let mut all = remembered(cx);
    let mut folded = all.remove(&server).unwrap_or_default();

    if folded.iter().any(|held| held == folder) {
        folded.retain(|held| held != folder);
    } else {
        folded.push(folder.to_owned());
    }

    folded.retain(|held| known.contains(held));

    if !folded.is_empty() {
        all.insert(server, folded);
    }

    remember(cx, [(FOLDED_KEY, json!(all))]);
    cx.refresh_windows();
}

/// The project on screen stays listed under a folded folder: the sidebar always says where the reader is.
pub fn listed<'a>(
    held: Vec<&'a Project>,
    folded: bool,
    on_screen: Option<&str>,
) -> Vec<&'a Project> {
    held.into_iter()
        .filter(|project| !folded || on_screen == Some(&project.name))
        .collect()
}

pub fn chevron(open: bool, cx: &App) -> impl IntoElement {
    svg()
        .path(IconName::ChevronRight.path())
        .size(u(13.))
        .flex_none()
        .text_color(cx.theme().colors.ink_4)
        .when(open, |chevron| {
            chevron.with_transformation(Transformation::rotate(percentage(0.25)))
        })
}

pub fn folder_heading(folder: &str, held: &[&Project], folded: bool, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;
    let picked = folder.to_owned();
    let broken = held
        .iter()
        .map(|project| project.state)
        .find(|state| project_look(*state).shape == StatusShape::Struck);

    let hidden = folded.then(|| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .children(broken.map(|state| {
                let look = project_look(state);

                StatusDot::new(look.shape, look.tone)
                    .size(9.)
                    .id(ElementId::Name(format!("folder-dot-{folder}").into()))
                    .label(state_word(t(cx), state))
            }))
            .child(
                div()
                    .font_data()
                    .text_caption()
                    .text_color(colors.ink_3)
                    .child(held.len().to_string()),
            )
    });

    let selector = format!("sidebar-folder-{folder}");

    gpui_base::Button::new(ElementId::Name(selector.clone().into()))
        .debug_selector(move || selector)
        .accessibility_label(folder.to_owned())
        .aria_expanded(!folded)
        .flex()
        .w_full()
        .items_center()
        .justify_start()
        .gap_2()
        .mt_2()
        .py_1()
        .pl_3()
        .pr(u(10.))
        .rounded(u(ui::tokens::RADIUS_SM))
        .line_height(relative(1.5))
        .hover(|style| style.bg(colors.sunken))
        .focus_visible(|style| style.border_1().border_color(colors.ink))
        .on_click(move |_, _, cx| toggle_folder(&picked, cx))
        .child(Icon::new(IconName::Folder, colors.ink_3).size(14.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_small()
                .text_color(colors.ink_3)
                .child(folder.to_owned()),
        )
        .children(hidden)
        .child(chevron(!folded, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext};

    use super::*;
    use crate::i18n::Locale;
    use crate::testing::{app, draw, shell_window, show_recording};

    fn project(name: &str) -> Project {
        serde_json::from_value(json!({
            "name": name, "dir": format!("acme/{name}"), "path": format!("/p/acme/{name}"), "state": "stopped", "processes": []
        }))
        .unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn a_folded_folder_lists_only_the_project_on_screen() {
        let (shop, blog) = (project("shop"), project("blog"));
        let names = |folded, on_screen| {
            listed(vec![&shop, &blog], folded, on_screen)
                .into_iter()
                .map(|project| project.name.as_str())
                .collect::<Vec<_>>()
        };

        assert_eq!(names(false, None), ["shop", "blog"]);
        assert_eq!(names(true, Some("blog")), ["blog"]);
        assert!(names(true, None).is_empty());
    }

    #[gpui::test]
    fn a_folder_folds_on_its_server_alone_and_is_remembered(cx: &mut TestAppContext) {
        cx.update(|cx| {
            app(Locale::En, cx);
            show_recording("demo-atelier", cx);

            remember(
                cx,
                [(
                    FOLDED_KEY,
                    json!({ "demo-atelier": ["gone"], "demo-labo": ["flyleaf"] }),
                )],
            );

            toggle_folder("flyleaf", cx);
            assert_eq!(folded_folders(cx), ["flyleaf"]);
            assert_eq!(
                recall(cx, FOLDED_KEY),
                Some(json!({ "demo-atelier": ["flyleaf"], "demo-labo": ["flyleaf"] }))
            );

            toggle_folder("flyleaf", cx);
            assert!(folded_folders(cx).is_empty());
            assert_eq!(
                recall(cx, FOLDED_KEY),
                Some(json!({ "demo-labo": ["flyleaf"] }))
            );
        });
    }

    #[gpui::test]
    fn a_click_on_the_folder_folds_it_then_unfolds_it(cx: &mut TestAppContext) {
        let window = shell_window(Locale::En, cx);

        for expected in [vec!["flyleaf".to_owned()], Vec::new()] {
            draw(window);

            let heading = window
                .debug_bounds("sidebar-folder-flyleaf")
                .unwrap_or_else(|| panic!("no folder drawn"));

            window.simulate_click(heading.center(), Modifiers::none());
            window.update(|_, cx| assert_eq!(folded_folders(cx), expected));
        }
    }
}
