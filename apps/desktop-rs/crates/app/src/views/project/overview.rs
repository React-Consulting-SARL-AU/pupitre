use contract::Project;
use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, div,
};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, Clipped, ConfirmDialog,
    EmptyState, IconButton, IconName, Panel, ScrollArea, Section, TypeExt,
};

use crate::i18n::{fill, t};
use crate::stores::navigation::ProjectTab;
use crate::views::access::store::open_address;
use crate::views::forwards::store::{Forwards, PortForward};
use crate::views::project::address_forward::address_forward;
use crate::views::project::addresses::{AddressLine, address_lines};
use crate::views::project::branches::branches;
use crate::views::project::config::Part;
use crate::views::project::env::env_panel;
use crate::views::project::git_state::git_state;
use crate::views::project::process_row::process_row;
use crate::views::project::store::{ProjectPage, Unguarding, turning};

pub(crate) const ADDRESS_ROW: &str = "address-row";
pub(crate) const ADDRESS_NAME: &str = "address-name";
/// The label and enough of the hostname to read it; below this the row's gestures wrap under it.
pub(crate) const ADDRESS_MIN: f32 = 300.;

pub fn overview(
    page: &ProjectPage,
    project: &Project,
    window: &mut Window,
    cx: &mut Context<ProjectPage>,
) -> impl IntoElement {
    let strings = t(cx);
    let colors = cx.theme().colors;

    let aside = format!(
        "{}{}",
        project.dir,
        project
            .repo
            .as_ref()
            .map_or_else(String::new, |repo| format!(" · {repo}"))
    );

    let rows: Vec<_> = project
        .processes
        .iter()
        .map(|process| process_row(page, process, cx))
        .collect();

    let branch = Section::new(strings.project.overview_branch).child(
        Panel::new().child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(branches(page, &project.dir, window, cx))
                .child(git_state(page, cx)),
        ),
    );

    let env =
        Section::new(strings.project.overview_env).child(Panel::new().child(env_panel(page, cx)));

    ScrollArea::new("overview-scroll").child(
        div()
            .flex()
            .flex_col()
            .gap(u(32.))
            .px_8()
            .py_6()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(u(32.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(u(32.))
                            .flex_1()
                            .min_w_0()
                            .children((!project.is_bare()).then(|| addresses(page, project, cx)))
                            .child(env),
                    )
                    .child(div().flex_1().min_w_0().child(branch)),
            )
            .child(
                Section::new(strings.project.overview_processes)
                    .aside(
                        div()
                            .truncate()
                            .font_data()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(aside),
                    )
                    .child(if project.is_bare() {
                        nothing_to_start(cx)
                    } else {
                        Panel::new().list().children(rows)
                    }),
            ),
    )
}

fn nothing_to_start(cx: &mut Context<ProjectPage>) -> Panel {
    let strings = t(cx);
    let page = cx.entity();

    Panel::new().child(
        EmptyState::new(strings.project.overview_bare)
            .icon(IconName::Folder)
            .action(
                Button::new("overview-add-process", strings.project.overview_add_process)
                    .icon(IconName::Plus)
                    .on_click(move |_, _, cx| {
                        page.update(cx, |page, cx| {
                            page.open_tab(ProjectTab::Configuration, Part::Processes, cx);
                        });
                    }),
            ),
    )
}

fn addresses(
    page: &ProjectPage,
    project: &Project,
    cx: &mut Context<ProjectPage>,
) -> impl IntoElement {
    let strings = t(cx);
    let lines = address_lines(project, strings.project.addresses_main_label);
    let forwards = Forwards::get(cx);
    let reached: Vec<PortForward> = forwards
        .read(cx)
        .list()
        .into_iter()
        .filter(|forward| forward.server_id == page.server)
        .collect();
    let mut rows = Vec::with_capacity(lines.len());

    for (index, line) in lines.iter().enumerate() {
        let forward = reached
            .iter()
            .find(|forward| forward.remote_port == line.port);

        rows.push(address_row(page, index, line, forward.is_none(), cx).into_any_element());

        if let Some(forward) = forward {
            rows.push(address_forward(forward, &forwards, cx).into_any_element());
        }
    }

    let refusal = page.reach_refused.as_ref().map(|refused| {
        let (message, fix) = refused.said(strings);
        let page = cx.entity();

        Callout::new(CalloutTone::Danger, message).fix(fix).action(
            IconButton::new("reach-refused-hide", IconName::X, strings.common.hide)
                .variant(ButtonVariant::Discreet)
                .glyph(12.)
                .on_click(move |_, _, cx| {
                    page.update(cx, |page, cx| page.dismiss_reach(cx));
                }),
        )
    });

    let publish = {
        let entity = cx.entity();

        Button::new("publish-another", strings.project.addresses_publish_another)
            .icon(IconName::Plus)
            .size(ButtonSize::Sm)
            .on_click(move |_, _, cx| {
                entity.update(cx, |page, cx| {
                    page.open_tab(ProjectTab::Configuration, Part::Processes, cx);
                });
            })
    };

    let asking = page.unguarding.clone();
    let working = asking
        .as_ref()
        .is_some_and(|asked| page.pending.is(&turning(&asked.process)));
    let (cancel, confirm) = (cx.entity(), cx.entity());
    let process = asking
        .as_ref()
        .map(|asked| asked.process.clone())
        .unwrap_or_default();
    let hostname = asking
        .as_ref()
        .map(|asked| asked.hostname.clone())
        .unwrap_or_default();

    let dialog = ConfirmDialog::new(
        "unguard",
        fill(
            strings.project.addresses_public_title,
            &[("hostname", &hostname)],
        ),
        fill(
            strings.project.addresses_public_question,
            &[("hostname", &hostname), ("process", &process)],
        ),
        strings.project.addresses_public_confirm,
        strings.common.cancel,
        asking.is_some(),
    )
    .working(working)
    .on_cancel(move |_, cx| cancel.update(cx, |page, cx| page.ask_unguard(None, cx)))
    .on_confirm(move |_, cx| {
        let process = process.clone();

        confirm.update(cx, |page, cx| page.turn_access(process, cx));
    });

    Section::new(strings.project.addresses_title)
        .action(publish)
        .child(Panel::new().child(div().flex().flex_col().gap(u(6.)).children(rows)))
        .children(refusal)
        .child(dialog)
}

fn address_row(
    page: &ProjectPage,
    index: usize,
    line: &AddressLine,
    reachable: bool,
    cx: &mut Context<ProjectPage>,
) -> impl IntoElement {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let shown = line.shown();
    let copied_value = line.url().unwrap_or_else(|| shown.clone());
    let copied_here = page.copied.as_deref() == Some(copied_value.as_str());
    let entity = cx.entity();
    let opened = line.url();
    let id = |name: &str| ElementId::NamedInteger(name.to_owned().into(), index as u64);

    let address = if line.openable() {
        let url = opened.clone().unwrap_or_default();

        div()
            .id(id("address-link"))
            .flex()
            .flex_1()
            .min_w_0()
            .font_data()
            .text_control()
            .text_color(colors.ink)
            .cursor_pointer()
            .hover(|style| style.underline())
            .on_click(move |_, _, cx| open_address(&url, cx))
            .child(Clipped::new(id("address-text"), shown.clone()))
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .font_data()
            .text_control()
            .text_color(colors.ink_3)
            .child(Clipped::new(id("address-text"), shown.clone()))
            .into_any_element()
    };

    let open = line.openable().then(|| {
        let url = opened.clone().unwrap_or_default();

        IconButton::new(
            id("address-open"),
            IconName::ExternalLink,
            fill(strings.project.addresses_open, &[("hostname", &shown)]),
        )
        .variant(ButtonVariant::Discreet)
        .on_click(move |_, _, cx| open_address(&url, cx))
    });

    let copy = {
        let entity = entity.clone();

        IconButton::new(
            id("address-copy"),
            if copied_here {
                IconName::Check
            } else {
                IconName::Copy
            },
            if copied_here {
                strings.project.overview_address_copied
            } else {
                strings.project.overview_copy_address
            },
        )
        .variant(ButtonVariant::Discreet)
        .on_click(move |_, _, cx| {
            let value = copied_value.clone();

            entity.update(cx, |page, cx| page.copy(value, cx));
        })
    };

    let gate = line
        .hostname
        .as_ref()
        .zip(line.guarded)
        .map(|(_, guarded)| {
            let process = line.process.clone();
            let hostname = shown.clone();
            let words = if guarded {
                strings.project.addresses_guarded
            } else {
                strings.project.addresses_public
            };

            IconButton::new(
                id("address-gate"),
                if guarded {
                    IconName::Lock
                } else {
                    IconName::LockOpen
                },
                fill(words, &[("hostname", &shown)]),
            )
            .variant(ButtonVariant::Discreet)
            .loading(page.pending.is(&turning(&line.process)))
            .on_click(move |_, _, cx| {
                let (process, hostname) = (process.clone(), hostname.clone());

                entity.update(cx, |page, cx| {
                    if guarded {
                        page.ask_unguard(Some(Unguarding { hostname, process }), cx);
                    } else {
                        page.turn_access(process, cx);
                    }
                });
            })
        });

    let reacher = cx.entity();
    let reach = reachable.then(|| {
        let entity = reacher;
        let (port, process) = (line.port, line.process.clone());

        IconButton::new(
            id("address-reach"),
            IconName::Cable,
            fill(strings.forwards.reach, &[("port", &port.to_string())]),
        )
        .variant(ButtonVariant::Discreet)
        .on_click(move |_, _, cx| {
            entity.update(cx, |page, cx| page.reach(port, &process, cx));
        })
    });

    let named = div()
        .debug_selector(|| ADDRESS_NAME.into())
        .flex()
        .flex_1()
        .flex_basis(u(ADDRESS_MIN))
        .min_w_0()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(u(80.))
                .flex_none()
                .truncate()
                .font_data()
                .text_caption()
                .text_color(colors.ink_4)
                .child(line.label.to_uppercase()),
        )
        .child(address);

    let gestures = div()
        .flex()
        .flex_none()
        .ml_auto()
        .items_center()
        .gap_2()
        .children(open)
        .child(copy)
        .children(gate)
        .children(reach);

    div()
        .debug_selector(|| ADDRESS_ROW.into())
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(named)
        .child(gestures)
}
