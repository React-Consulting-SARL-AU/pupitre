use contract::{Pkgmgr, Project};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, svg,
};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonVariant, ConfirmButton, IconName, Label, ServiceLogo, StatePill,
    Tab as TabItem, TabBar, TypeExt, with_tooltip,
};

use crate::i18n::t;
use crate::looks::{project_look, runtime_module_of, state_word};
use crate::stores::navigation::ProjectTab;
use crate::stores::snapshot::Snapshot;
use crate::views::project::config_view::config_body;
use crate::views::project::diff_view::diff_body;
use crate::views::project::editors::editors;
use crate::views::project::overview::overview;
use crate::views::project::shortcuts::chord_label;
use crate::views::project::store::{Gesture, GitReading, ProjectPage, REMOVE};
use crate::views::scaffold::{Screen, refused};
use crate::views::terminals::{Row, Terminals, agent_dot};

pub(crate) const STATE_PILL: &str = "project-state-pill";
pub(crate) const BRANCH_PILL: &str = "branch-pill";
const BRANCH_MAX: f32 = 224.;

impl Render for ProjectPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(project) = self.project(cx) else {
            return div().into_any_element();
        };

        let problem = self.problem.as_ref().map(|error| {
            let page = cx.entity();

            refused("project-problem", error, cx).dismiss(t(cx).common.hide, move |_, cx| {
                page.update(cx, |page, cx| page.dismiss_problem(cx));
            })
        });

        let body: AnyElement = match self.tab(cx) {
            ProjectTab::Overview => overview(self, &project, window, cx).into_any_element(),
            ProjectTab::Configuration => config_body(self, window, cx),
            ProjectTab::Logs => {
                crate::views::terminals::project_console(&self.server, &project, window, cx)
            }
            ProjectTab::Diff => diff_body(self, window, cx),
            ProjectTab::Files => crate::views::files::project_files(&self.server, &project, cx),
            ProjectTab::Terminals => {
                crate::views::terminals::project_terminals(&project.name, window, cx)
            }
            ProjectTab::Agents => {
                crate::views::terminals::project_agents(&self.server, &project.name, window, cx)
            }
        };

        let strings = t(cx);
        let look = project_look(project.state);
        let pkgmgr = project
            .processes
            .first()
            .map_or(Pkgmgr::None, |process| process.pkgmgr);
        let leading = ServiceLogo::new(runtime_module_of(pkgmgr), pkgmgr.as_str(), 20.)
            .fallback(IconName::Package);

        let mut screen = Screen::new("project", project.name.clone())
            .leading(leading)
            .eyebrow(strings.project.header_eyebrow)
            .meta(
                div()
                    .debug_selector(|| STATE_PILL.into())
                    .flex_none()
                    .whitespace_nowrap()
                    .child(if project.is_bare() {
                        Label::new(strings.state.project_bare).into_any_element()
                    } else {
                        StatePill::new(
                            "project-state",
                            look.shape,
                            look.tone,
                            state_word(strings, project.state),
                        )
                        .into_any_element()
                    }),
            )
            .action(self.actions(&project, window, cx))
            .tabs(self.tabs(cx))
            .fill();

        if let Some(branch) = self.branch_pill(window, cx) {
            screen = screen.meta(branch);
        }

        if let Some(problem) = problem {
            screen = screen.notice(problem);
        }

        screen.child(body).into_any_element()
    }
}

impl ProjectPage {
    /// The branch and how much changed; it opens the diff.
    fn branch_pill(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let GitReading::Read { git, .. } = &self.git else {
            return None;
        };

        if !git.repo {
            return None;
        }

        let colors = cx.theme().colors;
        let locale = crate::i18n::locale(cx);
        let strings = t(cx);
        let page = cx.entity();
        let changes = if git.changed > 0 {
            div()
                .text_color(colors.warn)
                .child(locale.plural(strings.project.change, git.changed as usize))
        } else {
            div().text_color(colors.ok).child(strings.project.clean)
        };
        let id = gpui::ElementId::Name(BRANCH_PILL.into());
        let tip = format!("{} · {}", git.current, strings.project.header_see_diff);

        let pill = div()
            .id(id.clone())
            .debug_selector(|| BRANCH_PILL.into())
            .flex()
            .min_w_0()
            .max_w_full()
            .whitespace_nowrap()
            .items_center()
            .gap(u(6.))
            .rounded_full()
            .border_1()
            .border_color(colors.line)
            .px_2()
            .py(u(2.))
            .font_data()
            .text_caption()
            .text_color(colors.ink_3)
            .cursor_pointer()
            .hover(|style| {
                style
                    .border_color(colors.line_strong)
                    .text_color(colors.ink)
            })
            .on_click(move |_, _, cx| {
                page.update(cx, |page, cx| page.set_tab(ProjectTab::Diff, cx));
            })
            .child(
                svg()
                    .flex_none()
                    .path(IconName::GitBranch.path())
                    .size(u(10.))
                    .text_color(colors.ink_3),
            )
            .child(
                div()
                    .min_w_0()
                    .max_w(u(BRANCH_MAX))
                    .truncate()
                    .child(git.current.clone()),
            )
            .child(changes.flex_none());

        Some(with_tooltip(pill, &id, tip.into(), window, cx).into_any_element())
    }

    fn actions(
        &self,
        project: &Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let strings = t(cx);
        let stoppable = project.state.is_stoppable();
        let page = cx.entity();
        let busy = self.busy.as_ref().filter(|busy| busy.process.is_none());
        let waiting = self.busy.is_some();
        let first = if stoppable {
            Gesture::Restart
        } else {
            Gesture::Start
        };

        let primary = (!project.is_bare()).then(|| {
            let page = page.clone();

            Button::new(
                "project-primary",
                if stoppable {
                    strings.project.header_restart
                } else {
                    strings.project.header_start
                },
            )
            .icon(if stoppable {
                IconName::RotateCw
            } else {
                IconName::Play
            })
            .variant(ButtonVariant::Inverse)
            .loading(busy.is_some_and(|busy| busy.gesture == first))
            .disabled(waiting)
            .on_click(move |_, _, cx| page.update(cx, |page, cx| page.act(first, None, cx)))
        });

        let stop = stoppable.then(|| {
            let page = page.clone();

            Button::new("project-stop", strings.project.header_stop)
                .icon(IconName::Square)
                .loading(busy.is_some_and(|busy| busy.gesture == Gesture::Stop))
                .disabled(waiting)
                .on_click(move |_, _, cx| {
                    page.update(cx, |page, cx| page.act(Gesture::Stop, None, cx));
                })
        });

        let pull = {
            let page = page.clone();

            Button::new(
                "project-pull",
                if project.is_bare() {
                    strings.project.git_pull_bare
                } else {
                    strings.project.git_pull
                },
            )
            .icon(IconName::RefreshCw)
            .loading(self.syncing)
            .on_click(move |_, _, cx| page.update(cx, |page, cx| page.sync(cx)))
        };

        let remove = ConfirmButton::new(
            "project-remove",
            strings.project.overview_remove_from_registry,
            strings.project.overview_remove_question,
            strings.project.overview_remove,
            strings.common.cancel,
        )
        .icon(IconName::Trash2)
        .working(self.pending.is(REMOVE))
        .on_confirm(move |_, cx| page.update(cx, |page, cx| page.remove(cx)));

        let services = Snapshot::get(cx)
            .read(cx)
            .of(Some(&self.server))
            .map(|snapshot| snapshot.services.clone())
            .unwrap_or_default();
        let editors = editors(self, &services, window, cx);

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .children(primary)
            .children(stop)
            .child(pull)
            .child(remove)
            .children(editors)
    }

    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let strings = t(cx);
        let current = self.tab(cx);
        let changed = match &self.git {
            GitReading::Read { git, .. } => git.changed as usize,
            GitReading::Reading | GitReading::Failed(_) => 0,
        };
        let shown = self.shown_tabs(cx);
        let terminals = Terminals::get(cx).read(cx);
        let shells = terminals.group(Some(&self.name), Row::Shell).len();
        let agents = terminals.group(Some(&self.name), Row::Agent).len();
        let chord = chord_label(cfg!(target_os = "macos"));
        let mut bar = TabBar::new("project-tabs", strings.project.tabs)
            .backdrop(cx.theme().colors.surface)
            .arrow_labels(strings.common.tabs_previous, strings.common.tabs_next);

        if let Some(rank) = shown.iter().position(|tab| *tab == current) {
            bar = bar.selected(rank);
        }

        for (rank, tab) in shown.into_iter().enumerate() {
            let page = cx.entity();
            let (label, icon, count) = match tab {
                ProjectTab::Overview => (strings.project.tab_overview, IconName::LayoutGrid, 0),
                ProjectTab::Configuration => (
                    strings.project_config.tab_configuration,
                    IconName::Settings2,
                    0,
                ),
                ProjectTab::Logs => (strings.project.tab_logs, IconName::ScrollText, 0),
                ProjectTab::Diff => (strings.project.tab_diff, IconName::FileDiff, changed),
                ProjectTab::Files => (strings.project.tab_files, IconName::Files, 0),
                ProjectTab::Terminals => (
                    strings.project.tab_terminals,
                    IconName::SquareTerminal,
                    shells,
                ),
                ProjectTab::Agents => (strings.project.tab_agents, IconName::Bot, agents),
            };

            let row = match tab {
                ProjectTab::Terminals => Some(Row::Shell),
                ProjectTab::Agents => Some(Row::Agent),
                _ => None,
            };
            let dot = row
                .and_then(|row| terminals.dominant(Some(&self.name), row))
                .map(|state| {
                    agent_dot(
                        gpui::ElementId::Name(format!("tab-dot-{}", tab.slug()).into()),
                        state,
                        strings,
                    )
                });
            let mut item = TabItem::new(
                gpui::ElementId::Name(format!("tab-{}", tab.slug()).into()),
                label,
            )
            .icon(icon)
            .count(count)
            .hint(format!("{chord}{}", rank + 1))
            .selected(tab == current)
            .on_click(move |_, _, cx| {
                page.update(cx, |page, cx| page.set_tab(tab, cx));
            });

            if let Some(dot) = dot {
                item = item.trailing(dot);
            }

            bar = bar.child(item);
        }

        bar
    }
}
