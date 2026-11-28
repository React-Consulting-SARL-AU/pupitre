//! The project page at its most crowded: the longest names, a partial state, a dirty tree, every header gesture,
//! the editors, and every tab carrying a count, for the width matrix and the screenshots.

use contract::schema::AgentOpenParamsKind;
use contract::{ProjectGitStatusResult, ProjectState};
use gpui::{App, Entity};
use terminal::run::TabKind;

use crate::demo;
use crate::stores::navigation::Navigation;
use crate::stores::snapshot::Snapshot;
use crate::views::project::{ProjectPage, page};
use crate::views::terminals::{TerminalInfo, Terminals};

const SERVER: &str = "demo-atelier";
pub const NAME: &str = "plateforme-reservation-salles-campus-nord";
pub const BRANCH: &str = "feature/reservation-recurrente-des-salles-de-reunion";
pub const CHANGED: u64 = 3;

fn tab(id: &str, kind: TabKind) -> TerminalInfo {
    TerminalInfo {
        id: id.to_owned(),
        kind,
        title: id.to_owned(),
        project: Some(NAME.to_owned()),
        dir: None,
        session: None,
        dormant: true,
    }
}

/// Selects the crowded project on the atelier's recording and returns its page; its git comes with `harsh_git`,
/// once the page's own reads have been refused.
pub fn harsh(cx: &mut App) -> Entity<ProjectPage> {
    let mut recording = demo::recording(SERVER)
        .unwrap_or_else(|| panic!("no recording of {SERVER}"))
        .snapshot;
    let mut project = recording.projects[1].clone();

    project.name = NAME.to_owned();
    project.dir = format!("/home/dev/projects/{NAME}");
    project.path = project.dir.clone();
    project.branch = Some(BRANCH.to_owned());
    project.state = ProjectState::Partial;
    recording.projects.push(project);

    Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.show(SERVER, recording, cx));
    Terminals::get(cx).update(cx, |terminals, cx| {
        terminals.hold(
            vec![
                tab("shell-1", TabKind::Shell),
                tab("shell-2", TabKind::Shell),
                tab("claude-1", TabKind::Agent(AgentOpenParamsKind::Claude)),
                tab("codex-1", TabKind::Agent(AgentOpenParamsKind::Codex)),
            ],
            cx,
        );
    });
    Navigation::get(cx).update(cx, |navigation, cx| navigation.select(NAME, cx));

    page(cx).unwrap_or_else(|| panic!("no page for {NAME}"))
}

pub fn harsh_git(page: &Entity<ProjectPage>, cx: &mut App) {
    let git = ProjectGitStatusResult {
        repo: true,
        root: format!("/home/dev/projects/{NAME}"),
        current: BRANCH.to_owned(),
        upstream: format!("origin/{BRANCH}"),
        behind: 0,
        ahead: 2,
        dirty: true,
        changed: CHANGED,
        last: 0,
        subject: String::new(),
        problem: String::new(),
    };

    page.update(cx, |page, cx| page.show_git(git, cx));
}

mod tests {
    use gpui::{
        Bounds, Pixels, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px,
        size,
    };

    use super::*;
    use crate::i18n::Locale;
    use crate::stores::navigation::ProjectTab;
    use crate::stores::navigation::{SettingsSection, View};
    use crate::testing::{WIDTHS, draw, settle, shell_window, widest_sidebar, width_matrix};
    use crate::views::project::editors::EDITORS;
    use crate::views::project::overview::{ADDRESS_MIN, ADDRESS_NAME, ADDRESS_ROW};
    use crate::views::project::screen::{BRANCH_PILL, STATE_PILL};
    use crate::views::shell::MAIN_PANEL;

    /// A caption pill on one line stands well under two of its lines.
    const PILL_MAX_HEIGHT: f32 = 30.;

    fn overlap(one: Bounds<Pixels>, other: Bounds<Pixels>) -> bool {
        let shared = one.intersect(&other);

        one.intersects(&other) && shared.size.width > px(0.5) && shared.size.height > px(0.5)
    }

    fn header_problems(at: &str, cx: &mut VisualTestContext) -> Vec<String> {
        let mut bounds = |selector: &'static str| {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{at}: {selector} not drawn"))
        };
        let main = bounds(MAIN_PANEL);
        let heading = bounds(ui::PAGE_HEADING);
        let actions = bounds(ui::PAGE_ACTIONS);
        let state = bounds(STATE_PILL);
        let branch = bounds(BRANCH_PILL);
        let editors = bounds(EDITORS);
        let mut problems = Vec::new();

        if overlap(heading, actions) {
            problems.push(format!("{at}: the actions overlap the title"));
        }

        for (name, pill) in [("state", state), ("branch", branch)] {
            if f32::from(pill.size.height) > PILL_MAX_HEIGHT {
                problems.push(format!("{at}: the {name} pill wraps ({:?})", pill.size));
            }

            if pill.right() > main.right() + px(0.5) {
                problems.push(format!("{at}: the {name} pill runs past the page"));
            }
        }

        if overlap(state, branch) {
            problems.push(format!("{at}: the pills overlap"));
        }

        if editors.right() > actions.right() + px(0.5) || editors.left() < actions.left() - px(0.5)
        {
            problems.push(format!("{at}: the editors leave the actions' row"));
        }

        if actions.right() > main.right() + px(0.5) {
            problems.push(format!("{at}: the actions run past the page"));
        }

        let row = bounds(ADDRESS_ROW);
        let address = bounds(ADDRESS_NAME);
        let room = ADDRESS_MIN.min(f32::from(row.size.width));

        if f32::from(address.size.width) + 0.5 < room {
            problems.push(format!(
                "{at}: the address keeps only {:.0} px beside its gestures",
                f32::from(address.size.width)
            ));
        }

        if address.right() > row.right() + px(0.5) {
            problems.push(format!("{at}: the address runs out of its row"));
        }

        problems
    }

    #[gpui::test]
    fn the_crowded_project_header_wraps_without_overlap_at_every_width(cx: &mut TestAppContext) {
        let window = shell_window(Locale::Fr, cx);
        let page = window.update(|_, cx| harsh(cx));

        settle(&window.executor());
        window.update(|_, cx| harsh_git(&page, cx));

        let mut problems = Vec::new();

        for width in WIDTHS {
            window.simulate_resize(size(px(width), px(840.)));
            draw(window);
            problems.extend(header_problems(&format!("{width} px"), window));
        }

        window.simulate_resize(size(px(WIDTHS[0]), px(840.)));
        widest_sidebar(window);
        problems.extend(header_problems("940 px, widest sidebar", window));

        assert!(problems.is_empty(), "{problems:#?}");
    }

    const SECTIONS: [SettingsSection; 10] = [
        SettingsSection::Servers,
        SettingsSection::Account,
        SettingsSection::Connections,
        SettingsSection::Appearance,
        SettingsSection::Terminal,
        SettingsSection::Ssh,
        SettingsSection::Agents,
        SettingsSection::Notifications,
        SettingsSection::Startup,
        SettingsSection::About,
    ];

    fn every_screen(cx: &mut VisualTestContext) -> Vec<String> {
        let mut problems: Vec<String> = View::ALL
            .into_iter()
            .filter(|view| *view != View::Settings)
            .flat_map(|view| width_matrix(view, cx))
            .collect();

        for section in SECTIONS {
            cx.update(|_, cx| {
                Navigation::get(cx).update(cx, |navigation, cx| {
                    navigation.set_settings_section(section, cx)
                });
            });
            problems.extend(
                width_matrix(View::Settings, cx)
                    .into_iter()
                    .map(|problem| format!("{section:?}: {problem}")),
            );
        }

        problems
    }

    /// The crowded project on the fleet, every screen and settings section, with the sidebar as it opens and
    /// dragged to its widest.
    #[gpui::test]
    fn every_screen_passes_the_width_matrix_on_the_crowded_fleet(cx: &mut TestAppContext) {
        let problems = crowded_matrix(1., cx);

        assert!(problems.is_empty(), "{problems:#?}");
    }

    /// At 125 %, in a window widened by as much, every screen keeps the room it has at 100 %.
    #[gpui::test]
    fn every_screen_passes_the_width_matrix_at_a_zoom_of_125(cx: &mut TestAppContext) {
        let problems = crowded_matrix(1.25, cx);

        assert!(problems.is_empty(), "{problems:#?}");
    }

    fn crowded_matrix(zoom: f32, cx: &mut TestAppContext) -> Vec<String> {
        let window = shell_window(Locale::Fr, cx);
        let page = window.update(|_, cx| harsh(cx));

        window.update(|_, cx| ui::scale::set(zoom, cx));
        settle(&window.executor());
        window.update(|_, cx| harsh_git(&page, cx));

        let mut problems = every_screen(window);

        window.simulate_resize(size(px(WIDTHS[0] * zoom), px(840. * zoom)));
        widest_sidebar(window);
        problems.extend(
            every_screen(window)
                .into_iter()
                .map(|problem| format!("widest sidebar: {problem}")),
        );

        problems
            .into_iter()
            .map(|problem| format!("zoom {zoom}: {problem}"))
            .collect()
    }

    use ui::{TAB_FADE_LEFT as FADE_LEFT, TAB_FADE_RIGHT as FADE_RIGHT, TAB_STRIP};

    fn crowded_at_narrowest(
        cx: &mut TestAppContext,
    ) -> (&mut VisualTestContext, Entity<ProjectPage>) {
        let window = shell_window(Locale::Fr, cx);
        let page = window.update(|_, cx| harsh(cx));

        settle(&window.executor());
        window.update(|_, cx| harsh_git(&page, cx));
        window.simulate_resize(size(px(WIDTHS[0]), px(840.)));
        widest_sidebar(window);

        (window, page)
    }

    #[gpui::test]
    fn a_vertical_wheel_over_the_project_tabs_scrolls_them_sideways(cx: &mut TestAppContext) {
        let (window, _) = crowded_at_narrowest(cx);
        let strip = window
            .debug_bounds(TAB_STRIP)
            .unwrap_or_else(|| panic!("no tab strip drawn"));

        assert!(
            window.debug_bounds(FADE_RIGHT).is_some(),
            "the hidden tabs are signalled"
        );
        assert!(window.debug_bounds(FADE_LEFT).is_none());

        window.simulate_event(ScrollEvent {
            position: strip.center(),
            delta: ScrollDelta::Lines(point(0., -20.)),
            ..ScrollEvent::default()
        });
        draw(window);

        assert!(
            window.debug_bounds(FADE_LEFT).is_some(),
            "the wheel moved the first tabs out of view"
        );
    }

    #[gpui::test]
    fn the_selected_project_tab_is_brought_into_view(cx: &mut TestAppContext) {
        let (window, page) = crowded_at_narrowest(cx);

        window.update(|_, cx| page.update(cx, |page, cx| page.set_tab(ProjectTab::Agents, cx)));
        draw(window);
        draw(window);

        assert!(
            window.debug_bounds(FADE_LEFT).is_some(),
            "the strip scrolled to the last tab"
        );
    }
}
