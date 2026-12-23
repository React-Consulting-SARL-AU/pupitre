use contract::Project;
use gpui::{
    AnyElement, App, ElementId, Entity, InteractiveElement, IntoElement, ParentElement, Styled,
    div, prelude::FluentBuilder, svg,
};
use ui::scale::u;
use ui::{
    ActiveTheme, AgentDot, ButtonVariant, Dragged, IconButton, IconName, Label, Logo, MenuItem,
    Reorderable, ScrollArea, StatusDot, TypeExt, Welcome,
};

use crate::format::memory;
use crate::i18n::{fill, locale, t};
use crate::looks::project_look;
use crate::stores::navigation::{Navigation, View};
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::band::window_band;
use crate::views::project::arrangement::{
    in_order, move_folder, move_project, step_folder, step_project,
};
use crate::views::shell::server_switch::server_switch;
use crate::views::shell::sidebar_entry::SidebarEntry;
use crate::views::shell::sidebar_folder::{folded_folders, folder_heading, listed};
use crate::views::shell::sidebar_menu::{RowMenu, step_items};
use crate::views::shell::sidebar_pages::page_entries;
use crate::views::shell::view_title;
use crate::views::terminals::{
    RenamedIn, Row, TerminalInfo, Terminals, group_key, name_field, state_word,
};
use crate::views::{files, forwards, transfers};

/// The server's pages, projects and terminals, drawn once its snapshot is read.
pub const SERVER_GROUPS: &str = "sidebar-server-groups";

/// Held by each row under itself, so a dragged one is never between two rows.
pub const ROW_GAP: f32 = 2.;

pub fn glyph(name: IconName, cx: &App) -> impl IntoElement {
    svg()
        .path(name.path())
        .size(u(14.))
        .flex_none()
        .text_color(cx.theme().colors.ink_3)
}

fn go_to(view: View, cx: &mut App) {
    Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(view, cx));
}

pub fn view_entry(view: View, icon: IconName, here: View, cx: &App) -> AnyElement {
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
        .child(
            div().flex().flex_col().px_2().children(
                entries
                    .into_iter()
                    .map(|entry| div().pb(u(ROW_GAP)).child(entry)),
            ),
        )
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

    let on_screen = selection.as_deref().filter(|_| here == View::Project);
    let folded_folders = folded_folders(cx);

    let groups = in_order(&projects, cx);
    let folders: Vec<String> = groups
        .iter()
        .map(|(folder, _)| folder.clone())
        .filter(|folder| !folder.is_empty())
        .collect();

    for (folder, held) in groups {
        let folded = folded_folders.contains(&folder);
        let names: Vec<&str> = held.iter().map(|project| project.name.as_str()).collect();
        let heading = (!folder.is_empty()).then(|| folder_heading(&folder, &held, folded, cx));
        let rows = listed(held.clone(), folded, on_screen)
            .into_iter()
            .map(|project| {
                let entry = project_entry(project, on_screen == Some(&project.name), cx);

                project_row(&folder, &project.name, &names, entry, cx)
            })
            .collect();

        match heading {
            Some(heading) => {
                project_entries.push(folder_block(&folder, &folders, heading, rows, cx))
            }
            None => project_entries.extend(rows),
        }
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
                page_entries(here, cx),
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
        .child(files::removals_panel(cx))
        .into_any_element()
}

/// Server-level terminals only, shells then agents; a project's terminals live on its page.
fn terminal_entries(here: View, cx: &mut App) -> Vec<AnyElement> {
    let terminals = Terminals::get(cx);
    let held = terminals.read(cx);
    let strings = t(cx);
    let mut entries = Vec::new();

    for row in [Row::Shell, Row::Agent] {
        let front = held.active_in(None, row);
        let list = format!("terminals:{}", group_key(None, row));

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

            let naming = held.renaming(&terminal.id, RenamedIn::Sidebar).cloned();
            let renamed = naming.is_some();
            let (renamer, named) = (terminals.clone(), terminal.id.clone());
            let entry = SidebarEntry::new(
                ElementId::Name(format!("sidebar-terminal-{}", terminal.id).into()),
                terminal.title.clone(),
                active,
            )
            .bullet(glyph(IconName::SquareTerminal, cx))
            .when_some(naming, |entry, input| {
                entry.editing(name_field(&input, &terminals))
            })
            .when_some(dot, |entry, dot| entry.suffix(dot))
            .suffix(close)
            .on_pick(move |_, cx| {
                go_to(View::Terminals, cx);
                opener.update(cx, |terminals, cx| terminals.activate(&opened, cx));
            })
            .on_rename(move |window, cx| {
                renamer.update(cx, |terminals, cx| {
                    terminals.start_rename(&named, RenamedIn::Sidebar, window, cx);
                });
            });

            entries.push(terminal_row(
                &list, terminal, renamed, entry, &terminals, cx,
            ));
        }
    }

    entries
}

fn terminal_row(
    list: &str,
    terminal: &TerminalInfo,
    renamed: bool,
    entry: SidebarEntry,
    store: &Entity<Terminals>,
    cx: &App,
) -> AnyElement {
    const RENAME: &str = "rename";

    let held = store.read(cx);
    let [up, down] = step_items(
        held.can_step(&terminal.id, -1),
        held.can_step(&terminal.id, 1),
        cx,
    );
    let id = terminal.id.clone();
    let selector = format!("sidebar-terminal-row-{id}");
    let (stepper, picker, renamer, dropper) =
        (store.clone(), store.clone(), store.clone(), store.clone());
    let (stepped, picked, named, beside) = (id.clone(), id.clone(), id.clone(), id.clone());
    let menu = RowMenu::new(format!("sidebar-terminal-menu-{id}"), entry)
        .item(up)
        .item(down)
        .item(
            MenuItem::new(RENAME, t(cx).terminals.menu_rename)
                .icon(IconName::Pencil)
                .detail("F2")
                .parted(true),
        )
        .on_step(move |by, cx| picker.update(cx, |store, cx| store.step(&picked, by, cx)))
        .on_pick(move |_, window, cx| {
            renamer.update(cx, |store, cx| {
                store.start_rename(&named, RenamedIn::Sidebar, window, cx);
            });
        });

    Reorderable::new(
        selector.clone(),
        Dragged::new(list.to_owned(), id, terminal.title.clone()).icon(IconName::SquareTerminal),
        div().debug_selector(move || selector).child(menu),
    )
    .fixed(renamed)
    .on_step(move |by, _, cx| stepper.update(cx, |store, cx| store.step(&stepped, by, cx)))
    .on_drop(move |dragged, place, _, cx| {
        dropper.update(cx, |store, cx| {
            store.move_beside(&dragged.key, &beside, place.is_after(), cx);
        });
    })
    .into_any_element()
}

const FOLDERS: &str = "folders";
const PROJECTS: &str = "projects:";

/// A folder takes the folders dragged around it, and tells a project of another one why it cannot come in.
fn folder_block(
    folder: &str,
    folders: &[String],
    heading: AnyElement,
    rows: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let item = Dragged::new(FOLDERS, folder.to_owned(), folder.to_owned()).icon(IconName::Folder);
    let at = folders.iter().position(|held| held == folder);
    let [up, down] = step_items(
        at.is_some_and(|at| at > 0),
        at.is_some_and(|at| at + 1 < folders.len()),
        cx,
    );
    let (stepped, picked, beside) = (folder.to_owned(), folder.to_owned(), folder.to_owned());
    let own_projects = format!("{PROJECTS}{folder}");
    let stays = t(cx).shell.sidebar_project_stays;
    let menu = RowMenu::new(format!("folder-menu-{folder}"), heading)
        .item(up)
        .item(down)
        .on_step(move |by, cx| step_folder(&picked, by, cx));
    let handle = Reorderable::new(format!("folder-handle-{folder}"), item.clone(), menu)
        .on_step(move |by, _, cx| step_folder(&stepped, by, cx));
    let block = div()
        .flex()
        .flex_col()
        .child(div().pb(u(ROW_GAP)).child(handle))
        .children(rows);

    Reorderable::new(format!("folder-block-{folder}"), item, block)
        .fixed(true)
        .welcomes(move |dragged, _| match dragged.list.as_ref() {
            FOLDERS => Welcome::Taken,
            list if list.starts_with(PROJECTS) && list != own_projects => {
                Welcome::Refused(Some(stays.into()))
            }
            _ => Welcome::Ignored,
        })
        .on_drop(move |dragged, place, _, cx| {
            move_folder(&dragged.key, &beside, place.is_after(), cx);
        })
        .into_any_element()
}

fn project_row(
    folder: &str,
    name: &str,
    siblings: &[&str],
    entry: AnyElement,
    cx: &App,
) -> AnyElement {
    let at = siblings.iter().position(|held| *held == name);
    let [up, down] = step_items(
        at.is_some_and(|at| at > 0),
        at.is_some_and(|at| at + 1 < siblings.len()),
        cx,
    );
    let list = format!("{PROJECTS}{folder}");
    let item = Dragged::new(list.clone(), name.to_owned(), name.to_owned());
    let stays = t(cx).shell.sidebar_project_stays;
    let own = (folder.to_owned(), name.to_owned());
    let (stepped, picked) = (own.clone(), own.clone());
    let selector = format!("project-row-{name}");
    let menu = RowMenu::new(format!("project-menu-{name}"), entry)
        .item(up)
        .item(down)
        .on_step(move |by, cx| step_project(&picked.0, &picked.1, by, cx));

    Reorderable::new(
        selector.clone(),
        item,
        div().debug_selector(move || selector).child(menu),
    )
    .welcomes(move |dragged, _| {
        if dragged.list == list {
            Welcome::Taken
        } else if dragged.list.starts_with(PROJECTS) {
            Welcome::Refused(Some(stays.into()))
        } else {
            Welcome::Ignored
        }
    })
    .on_step(move |by, _, cx| step_project(&stepped.0, &stepped.1, by, cx))
    .on_drop(move |dragged, place, _, cx| {
        move_project(&own.0, &dragged.key, &own.1, place.is_after(), cx);
    })
    .into_any_element()
}

fn project_entry(project: &Project, active: bool, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;
    let look = project_look(project.state);
    let ram = project.ram_mb();
    let name = project.name.clone();

    let entry = SidebarEntry::new(
        ElementId::Name(format!("project-{}", project.name).into()),
        project.name.clone(),
        active,
    );
    let entry = if project.is_bare() {
        entry.bullet(glyph(IconName::Folder, cx))
    } else {
        entry.bullet(
            StatusDot::new(look.shape, look.tone)
                .size(9.)
                .id(ElementId::Name(format!("dot-{}", project.name).into())),
        )
    };

    entry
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
