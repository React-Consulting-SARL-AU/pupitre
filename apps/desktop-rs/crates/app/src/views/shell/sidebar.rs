use contract::Project;
use gpui::{
    AnyElement, App, ElementId, Global, InteractiveElement, IntoElement, ParentElement, Styled,
    Transformation, div, percentage, prelude::FluentBuilder, svg,
};
use serde_json::json;
use ui::scale::u;
use ui::{
    ActiveTheme, AgentDot, ButtonVariant, IconButton, IconName, Label, Logo, ScrollArea, StatusDot,
    TypeExt,
};

use crate::format::memory;
use crate::i18n::{fill, locale, t};
use crate::looks::project_look;
use crate::memory::{recall, remember};
use crate::stores::navigation::{Navigation, View};
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::band::window_band;
use crate::views::project::folder::grouped;
use crate::views::shell::server_switch::server_switch;
use crate::views::shell::sidebar_entry::SidebarEntry;
use crate::views::shell::view_title;
use crate::views::terminals::{Row, Terminals, state_word};
use crate::views::{forwards, transfers};

/// The server's less-used pages: folded so the projects stay high; the one on screen keeps it open.
const FOLDED: [View; 3] = [View::Activity, View::Backups, View::Access];
const MORE_KEY: &str = "sidebarMore";

/// The server's pages, projects and terminals, drawn once its snapshot is read.
pub const SERVER_GROUPS: &str = "sidebar-server-groups";

struct MoreOpen(bool);

impl Global for MoreOpen {}

fn more_open(cx: &App) -> bool {
    cx.try_global::<MoreOpen>().map_or_else(
        || recall(cx, MORE_KEY).and_then(|value| value.as_bool()) == Some(true),
        |held| held.0,
    )
}

fn toggle_more(cx: &mut App) {
    let open = !more_open(cx);

    cx.set_global(MoreOpen(open));
    remember(cx, [(MORE_KEY, json!(open))]);
    cx.refresh_windows();
}

fn glyph(name: IconName, cx: &App) -> impl IntoElement {
    svg()
        .path(name.path())
        .size(u(14.))
        .flex_none()
        .text_color(cx.theme().colors.ink_3)
}

fn go_to(view: View, cx: &mut App) {
    Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(view, cx));
}

fn view_entry(view: View, icon: IconName, here: View, cx: &App) -> AnyElement {
    SidebarEntry::new(
        ElementId::Name(format!("view-{}", view.slug()).into()),
        view_title(view, t(cx)),
        here == view,
    )
    .bullet(glyph(icon, cx))
    .on_pick(move |_, cx| go_to(view, cx))
    .into_any_element()
}

fn group(title: &'static str, action: AnyElement, entries: Vec<AnyElement>) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px_3()
                .pt_6()
                .pb_2()
                .child(Label::new(title))
                .child(action),
        )
        .child(div().flex().flex_col().gap(u(2.)).px_2().children(entries))
}

/// Electron's `AppSidebar`: the server switch, the server's pages, its projects, its terminals, then the footer.
pub fn sidebar(cx: &mut App) -> AnyElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let navigation = Navigation::get(cx).read(cx);
    let here = navigation.view();
    let selection = navigation.selection().map(str::to_owned);
    let active = Servers::get(cx).read(cx).active().map(str::to_owned);
    let snapshot = Snapshot::get(cx).read(cx);
    let read = snapshot.of(active.as_deref()).is_some();
    let projects: Vec<Project> = snapshot.projects(active.as_deref()).to_vec();

    let mut project_entries: Vec<AnyElement> = Vec::new();

    if projects.is_empty() {
        project_entries.push(
            div()
                .px_3()
                .py_2()
                .text_small()
                .text_color(colors.ink_3)
                .child(strings.shell.sidebar_no_projects)
                .into_any_element(),
        );
    }

    for (folder, held) in grouped(&projects) {
        if !folder.is_empty() {
            project_entries.push(folder_heading(folder, cx));
        }

        project_entries.extend(held.into_iter().map(|project| {
            let on_screen = here == View::Project && selection.as_deref() == Some(&project.name);

            project_entry(project, on_screen, cx)
        }));
    }

    let add_project = IconButton::new(
        "sidebar-new-project",
        IconName::FolderPlus,
        strings.shell.sidebar_new_project,
    )
    .variant(ButtonVariant::Discreet)
    .glyph(12.)
    .on_click(|_, _, cx| go_to(View::ProjectAdd, cx));

    let new_terminal = IconButton::new(
        "sidebar-new-terminal",
        IconName::Plus,
        strings.shell.sidebar_new_terminal,
    )
    .variant(ButtonVariant::Discreet)
    .glyph(12.)
    .on_click(|_, _, cx| go_to(View::Terminals, cx));

    let footer = div()
        .flex()
        .flex_col()
        .pt_6()
        .children(transfers::sidebar_panel(cx))
        .children(forwards::sidebar_panel(cx))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(u(2.))
                .px_2()
                .pt_4()
                .child(view_entry(View::Help, IconName::CircleHelp, here, cx))
                .child(view_entry(View::Settings, IconName::Settings, here, cx)),
        );

    // Until the server answers, nothing of it is drawn: its pages would open on the connection screen.
    let server_groups = read.then(|| {
        div()
            .debug_selector(|| SERVER_GROUPS.into())
            .flex()
            .flex_col()
            .child(div().pt_2().child(group(
                strings.shell.sidebar_server,
                div().into_any_element(),
                server_entries(here, cx),
            )))
            .child(group(
                strings.shell.sidebar_projects,
                add_project.into_any_element(),
                project_entries,
            ))
            .child(group(
                strings.shell.sidebar_terminals,
                new_terminal.into_any_element(),
                terminal_entries(here, cx),
            ))
    });

    let list = div()
        .flex()
        .flex_col()
        .min_h_full()
        .children(server_groups)
        .child(div().flex_1())
        .child(footer);

    div()
        .flex()
        .flex_col()
        .size_full()
        .bg(colors.surface)
        .border_r_1()
        .border_color(colors.line)
        .child(window_band().justify_end().px_3().child(Logo::new(17.)))
        .child(server_switch(cx))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(ScrollArea::new("sidebar-scroll").pb_4().child(list)),
        )
        .into_any_element()
}

fn server_entries(here: View, cx: &App) -> Vec<AnyElement> {
    let open = more_open(cx) || FOLDED.contains(&here);

    let mut entries = vec![
        view_entry(View::Dashboard, IconName::LayoutDashboard, here, cx),
        view_entry(View::Services, IconName::Boxes, here, cx),
        view_entry(View::Files, IconName::Files, here, cx),
        more_entry(open, cx),
    ];

    if open {
        entries.extend([
            view_entry(View::Activity, IconName::Activity, here, cx),
            view_entry(View::Backups, IconName::DatabaseBackup, here, cx),
            view_entry(View::Access, IconName::KeyRound, here, cx),
        ]);
    }

    entries
}

/// Server-level terminals only, shells then agents; a project's terminals live on its page.
fn terminal_entries(here: View, cx: &mut App) -> Vec<AnyElement> {
    let terminals = Terminals::get(cx);
    let held = terminals.read(cx);
    let strings = t(cx);
    let mut entries = Vec::new();

    for row in [Row::Shell, Row::Agent] {
        let front = held.active_in(None, row);

        for terminal in held.group(None, row) {
            let active = here == View::Terminals && front == Some(terminal.id.as_str());
            let (opened, closed) = (terminal.id.clone(), terminal.id.clone());
            let (opener, closer) = (terminals.clone(), terminals.clone());
            let dot = held.state(&terminal.id).map(|state| {
                AgentDot::new(
                    ElementId::Name(format!("sidebar-agent-{}", terminal.id).into()),
                    state,
                    state_word(strings, state),
                )
            });
            let close = IconButton::new(
                ElementId::Name(format!("sidebar-close-{}", terminal.id).into()),
                IconName::X,
                fill(
                    strings.shell.sidebar_close_terminal,
                    &[("title", &terminal.title)],
                ),
            )
            .variant(ButtonVariant::Discreet)
            .glyph(12.)
            .on_click(move |_, _, cx| {
                go_to(View::Terminals, cx);
                closer.update(cx, |terminals, cx| terminals.ask_close(&closed, cx));
            });

            entries.push(
                SidebarEntry::new(
                    ElementId::Name(format!("sidebar-terminal-{}", terminal.id).into()),
                    terminal.title.clone(),
                    active,
                )
                .bullet(glyph(IconName::SquareTerminal, cx))
                .when_some(dot, |entry, dot| entry.suffix(dot))
                .suffix(close)
                .on_pick(move |_, cx| {
                    go_to(View::Terminals, cx);
                    opener.update(cx, |terminals, cx| terminals.activate(&opened, cx));
                })
                .into_any_element(),
            );
        }
    }

    entries
}

fn more_entry(open: bool, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;
    let chevron = svg()
        .path(IconName::ChevronRight.path())
        .size(u(13.))
        .text_color(colors.ink_4)
        .when(open, |chevron| {
            chevron.with_transformation(Transformation::rotate(percentage(0.25)))
        });

    SidebarEntry::new("sidebar-more", t(cx).shell.sidebar_more, false)
        .bullet(glyph(IconName::Ellipsis, cx))
        .suffix(div().pr_1().child(chevron))
        .on_pick(|_, cx| toggle_more(cx))
        .into_any_element()
}

fn folder_heading(folder: String, cx: &App) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .pt_3()
        .pb_1()
        .child(glyph(IconName::Folder, cx))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_small()
                .text_color(cx.theme().colors.ink_3)
                .child(folder),
        )
        .into_any_element()
}

fn project_entry(project: &Project, active: bool, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;
    let look = project_look(project.state);
    let ram = project.ram_mb();
    let name = project.name.clone();

    SidebarEntry::new(
        ElementId::Name(format!("project-{}", project.name).into()),
        project.name.clone(),
        active,
    )
    .bullet(
        StatusDot::new(look.shape, look.tone)
            .size(9.)
            .id(ElementId::Name(format!("dot-{}", project.name).into())),
    )
    .when(ram > 0, |entry| {
        entry.suffix(
            div()
                .flex_none()
                .font_data()
                .text_caption()
                .text_color(colors.ink_3)
                .child(memory(locale(cx), Some(ram))),
        )
    })
    .on_pick(move |_, cx| {
        Navigation::get(cx).update(cx, |navigation, cx| navigation.select(&name, cx));
    })
    .into_any_element()
}
